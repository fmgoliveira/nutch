//! Komorebi workspaces (checked against komorebi 0.1.41).
//!
//! Nutch serves a named pipe and asks komorebi to send its notifications there
//! (`AddSubscriberPipe`). Each notification carries komorebi's whole state,
//! which is mapped as it comes, so no event has to be interpreted. Commands go
//! to komorebi's own Unix socket, one short connection each.
//!
//! Only the documented JSON protocol is spoken; no komorebi code is used.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader};
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nutch_core::config::WindowManager;
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::WorkspaceMonitor;
use nutch_core::workspaces::{self, Command};
use serde::Deserialize;
use windows::Win32::Foundation::ERROR_PIPE_CONNECTED;
use windows::Win32::Networking::WinSock::{
    ADDRESS_FAMILY, AF_UNIX, SD_SEND, SEND_RECV_FLAGS, SOCK_STREAM, SOCKADDR, SOCKADDR_UN, SOCKET,
    WSACleanup, WSADATA, WSAStartup, closesocket, connect, send, shutdown, socket,
};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::core::w;

/// The pipe's name as komorebi is told it, and its full path.
const PIPE: &str = "nutch-komorebi";
const PIPE_PATH: &str = r"\\.\pipe\nutch-komorebi";
/// Room for one notification; komorebi's state is tens of kilobytes.
const PIPE_BUFFER: u32 = 256 * 1024;
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// The longest wait between tries while komorebi has never been seen and its
/// folder does not exist: nothing is lost by finding it a little later.
const NEVER_SEEN_BACKOFF: Duration = Duration::from_secs(120);
/// The wait between komorebi creating its socket and Nutch subscribing.
const SOCKET_SETTLE: Duration = Duration::from_millis(300);

/// Runs workspace commands in komorebi.
#[derive(Clone)]
pub struct Commands(Sender<Command>);

impl Commands {
    pub fn run(&self, command: Command) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(command);
    }
}

/// What the provider's threads share.
#[derive(Default)]
struct Shared {
    stopped: bool,
    /// The last state seen, to turn a click into komorebi's monitor index.
    monitors: Vec<WorkspaceMonitor>,
    /// Komorebi's `mouse_follows_focus`, kept from moving the pointer on a
    /// click or scroll here.
    mouse_follows_focus: bool,
}

pub struct Komorebi {
    shared: Arc<Mutex<Shared>>,
    commands: Option<Receiver<Command>>,
}

impl Komorebi {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            shared: Arc::default(),
            commands: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for Komorebi {
    fn id(&self) -> &'static str {
        "komorebi"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let shared = self.shared.clone();
        thread::Builder::new()
            .name("komorebi".into())
            .spawn(move || listen(&shared, &tx))?;
        if let Some(commands) = self.commands.take() {
            let shared = self.shared.clone();
            thread::Builder::new()
                .name("komorebi-commands".into())
                .spawn(move || send_commands(&shared, &commands))?;
        }
        Ok(())
    }

    /// Notifications are pushed whether or not the dots are on screen.
    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.stopped = true;
        }
        // Komorebi then closes the pipe, which ends a blocked read.
        let _ = request(&subscription("RemoveSubscriberPipe"));
        // A wait for komorebi to connect ends when anyone connects.
        let _ = OpenOptions::new().write(true).open(PIPE_PATH);
    }
}

fn subscription(kind: &str) -> String {
    serde_json::json!({ "type": kind, "content": PIPE }).to_string()
}

/// Keeps a subscription. While komorebi is away it watches komorebi's folder
/// for its socket, with a backoff of 1 to 30 s as the fallback. Where that
/// folder does not exist and komorebi has never been seen, only the backoff
/// runs, growing to 120 s.
fn listen(shared: &Mutex<Shared>, tx: &Sender<Msg>) {
    let stopped = || shared.lock().map_or(true, |shared| shared.stopped);
    let mut backoff = Duration::from_secs(1);
    let mut online = false;
    // Komorebi answered at some point since Nutch started.
    let mut seen = false;
    // One line per outage in the log, not one per try.
    let mut said = false;
    while !stopped() {
        match session(shared, tx, &mut online) {
            Ok(()) => return,
            Err(err) if online || !said => {
                log::info!("komorebi: not reachable ({err}); waiting for it");
                said = true;
            }
            Err(err) => log::debug!("komorebi: {err}"),
        }
        if stopped() {
            return;
        }
        seen |= online;
        if online {
            // It was there until now, so try again soon. Only losing it is
            // said: with `wm: auto` GlazeWM may be the one that answers.
            online = false;
            backoff = Duration::from_secs(1);
            if tx
                .send(Msg::Workspaces(WindowManager::Komorebi, None))
                .is_err()
            {
                return;
            }
        }
        let folder = komorebi_folder();
        if wait_for_socket(folder.as_deref(), backoff) {
            // Komorebi made its socket: try again soon, from 1 s if that fails.
            backoff = Duration::from_secs(1);
        } else {
            let never = !seen && !folder.as_deref().is_some_and(std::path::Path::is_dir);
            let cap = if never {
                NEVER_SEEN_BACKOFF
            } else {
                MAX_BACKOFF
            };
            backoff = (backoff * 2).min(cap);
        }
    }
}

/// `%LOCALAPPDATA%\komorebi`, where komorebi keeps its socket.
fn komorebi_folder() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|base| std::path::Path::new(&base).join("komorebi"))
}

/// Waits up to `timeout` for komorebi to create its socket, which it does as
/// it starts, so the dots come back at once instead of at the next try. True
/// if it did. Without komorebi's folder to watch (komorebi has never run
/// here), it only waits: a busier folder is not watched, so that the island
/// does not wake for files that have nothing to do with it.
fn wait_for_socket(folder: Option<&std::path::Path>, timeout: Duration) -> bool {
    let Some(folder) = folder.filter(|folder| folder.is_dir()) else {
        thread::sleep(timeout);
        return false;
    };
    let (tx, rx) = mpsc::channel();
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Create(_))
            && event
                .paths
                .iter()
                .any(|path| path.file_name().is_some_and(|name| name == "komorebi.sock"))
        {
            let _ = tx.send(());
        }
    });
    let watching = watcher.and_then(|mut watcher| {
        notify::Watcher::watch(&mut watcher, folder, notify::RecursiveMode::NonRecursive)?;
        Ok(watcher)
    });
    let Ok(_watcher) = watching else {
        thread::sleep(timeout);
        return false;
    };
    if rx.recv_timeout(timeout).is_ok() {
        // Give komorebi a moment to listen on the socket it just made.
        thread::sleep(SOCKET_SETTLE);
        return true;
    }
    false
}

#[derive(Deserialize)]
struct Notification {
    state: serde_json::Value,
}

/// One subscription. Returns `Ok` only when the receiver is gone or stopped.
fn session(shared: &Mutex<Shared>, tx: &Sender<Msg>, online: &mut bool) -> Result<()> {
    let pipe = create_pipe()?;
    request(&subscription("AddSubscriberPipe"))?;
    let pipe = accept(pipe)?;
    if shared.lock().map_or(true, |shared| shared.stopped) {
        return Ok(());
    }
    let mut last: Option<Vec<WorkspaceMonitor>> = None;
    let notifications =
        serde_json::Deserializer::from_reader(BufReader::new(pipe)).into_iter::<Notification>();
    for notification in notifications {
        let notification = notification?;
        let monitors = match workspaces::komorebi_monitors(&notification.state) {
            Ok(monitors) => monitors,
            Err(err) => {
                log::warn!("komorebi: unexpected state: {err}");
                continue;
            }
        };
        if !*online {
            log::info!("komorebi: connected");
        }
        *online = true;
        if let Ok(mut shared) = shared.lock() {
            shared.mouse_follows_focus =
                workspaces::komorebi_mouse_follows_focus(&notification.state);
        }
        if last.as_ref() == Some(&monitors) {
            continue;
        }
        {
            let mut shared = shared.lock().map_err(|_| "poisoned")?;
            if shared.stopped {
                return Ok(());
            }
            shared.monitors.clone_from(&monitors);
        }
        if tx
            .send(Msg::Workspaces(
                WindowManager::Komorebi,
                Some(monitors.clone()),
            ))
            .is_err()
        {
            return Ok(());
        }
        last = Some(monitors);
    }
    Err("komorebi closed the pipe".into())
}

/// Serves the pipe komorebi will write to.
fn create_pipe() -> io::Result<File> {
    // SAFETY: the name is static. The handle is given to the returned `File`,
    // which closes it.
    unsafe {
        let handle = CreateNamedPipeW(
            w!("\\\\.\\pipe\\nutch-komorebi"),
            PIPE_ACCESS_INBOUND,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            PIPE_BUFFER,
            0,
            None,
        );
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        Ok(File::from_raw_handle(handle.0 as RawHandle))
    }
}

/// Waits for komorebi to connect.
fn accept(pipe: File) -> io::Result<File> {
    use std::os::windows::io::AsRawHandle;
    let handle = windows::Win32::Foundation::HANDLE(pipe.as_raw_handle());
    // SAFETY: the handle is the pipe's and stays open while `pipe` lives.
    match unsafe { ConnectNamedPipe(handle, None) } {
        Ok(()) => Ok(pipe),
        // It connected before the wait began.
        Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(pipe),
        Err(err) => Err(io::Error::other(err)),
    }
}

fn send_commands(shared: &Mutex<Shared>, commands: &Receiver<Command>) {
    while let Ok(command) = commands.recv() {
        let (monitors, follows) = shared
            .lock()
            .map(|shared| (shared.monitors.clone(), shared.mouse_follows_focus))
            .unwrap_or_default();
        let Some(message) = workspaces::komorebi(&command, &monitors, follows) else {
            continue;
        };
        if let Err(err) = request(&message) {
            log::warn!("komorebi: a workspace command failed: {err}");
        }
    }
}

/// Closes a socket and lets Winsock go when dropped.
struct Socket(SOCKET);

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the socket is open and Winsock was started for it.
        unsafe {
            let _ = closesocket(self.0);
            let _ = WSACleanup();
        }
    }
}

/// Sends one `SocketMessage` to `%LOCALAPPDATA%\komorebi\komorebi.sock`.
fn request(message: &str) -> io::Result<()> {
    let base = std::env::var("LOCALAPPDATA").map_err(io::Error::other)?;
    let path = format!(r"{base}\komorebi\komorebi.sock");
    let mut address = SOCKADDR_UN {
        sun_family: ADDRESS_FAMILY(AF_UNIX),
        sun_path: [0; 108],
    };
    // Room for the terminating zero.
    if path.len() >= address.sun_path.len() {
        return Err(io::Error::other("komorebi's socket path is too long"));
    }
    for (to, from) in address.sun_path.iter_mut().zip(path.bytes()) {
        *to = from as i8;
    }
    // SAFETY: plain Winsock calls on a socket owned by `Socket`; the address
    // outlives the call that reads it.
    unsafe {
        let mut data = WSADATA::default();
        let status = WSAStartup(0x0202, &mut data);
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        let raw = match socket(AF_UNIX as i32, SOCK_STREAM, 0) {
            Ok(raw) => raw,
            Err(err) => {
                let _ = WSACleanup();
                return Err(io::Error::other(err));
            }
        };
        let open = Socket(raw);
        let length = std::mem::size_of::<SOCKADDR_UN>() as i32;
        if connect(
            open.0,
            &address as *const SOCKADDR_UN as *const SOCKADDR,
            length,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut rest = message.as_bytes();
        while !rest.is_empty() {
            let sent = send(open.0, rest, SEND_RECV_FLAGS(0));
            if sent <= 0 {
                return Err(io::Error::last_os_error());
            }
            rest = &rest[sent as usize..];
        }
        let _ = shutdown(open.0, SD_SEND);
    }
    Ok(())
}
