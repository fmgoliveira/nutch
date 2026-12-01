//! Wyndow workspaces over its named pipe (`docs/IPC.md` in
//! github.com/fmgoliveira/wyndow, checked against Wyndow 0.1.0).
//!
//! One line of JSON each way. After any subscribed event the monitors are
//! queried again, so the state is always Wyndow's own. The events that have
//! no state to query (binding mode, presel, pause, scratchpad, config
//! reload) are passed on as they are. A layout switch is seen in the monitors.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nutch_core::config::WindowManager;
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::{Workspace, WorkspaceMonitor};
use nutch_core::workspaces::WyndowEvent;
use serde::Deserialize;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::CancelSynchronousIo;

const PIPE: &str = r"\\.\pipe\wyndow";
const QUERY: &str = r#"{"query":"monitors"}"#;
/// `layout_changed` is what says a workspace gained or lost a tiled window.
const SUBSCRIBE: &str = concat!(
    r#"{"subscribe":["focus_changed","workspace_activated","workspace_deactivated","#,
    r#""workspace_updated","window_managed","window_unmanaged","layout_changed","#,
    r#""binding_mode_changed","paused_changed","scratchpad_toggled","config_reloaded"]}"#,
);
/// Apart, since a Wyndow without this event refuses the whole line it is in.
const SUBSCRIBE_PRESEL: &str = r#"{"subscribe":["presel_changed"]}"#;
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Runs Wyndow commands, such as `focus --workspace 3`.
#[derive(Clone)]
pub struct Commands(Sender<String>);

impl Commands {
    pub fn run(&self, command: impl Into<String>) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(command.into());
    }
}

/// Shared with the reading thread, to stop it.
#[derive(Default)]
struct Link {
    stopped: bool,
    /// The reading thread is on the pipe, so a read may be blocked.
    connected: bool,
}

pub struct Wyndow {
    link: Arc<Mutex<Link>>,
    reader: Option<JoinHandle<()>>,
    commands: Option<Receiver<String>>,
}

impl Wyndow {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            link: Arc::default(),
            reader: None,
            commands: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for Wyndow {
    fn id(&self) -> &'static str {
        "wyndow"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let link = self.link.clone();
        self.reader = Some(
            thread::Builder::new()
                .name("wyndow".into())
                .spawn(move || listen(&link, &tx))?,
        );
        if let Some(commands) = self.commands.take() {
            thread::Builder::new()
                .name("wyndow-commands".into())
                .spawn(move || send_commands(&commands))?;
        }
        Ok(())
    }

    /// Events are pushed whether or not the dots are on screen.
    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let connected = self.link.lock().is_ok_and(|mut link| {
            link.stopped = true;
            link.connected
        });
        let Some(reader) = self.reader.take().filter(|_| connected) else {
            return;
        };
        // Ends the blocked read, so that Wyndow does not keep a client for
        // every config reload. Tried again in case the thread was between
        // reads.
        for _ in 0..20 {
            if reader.is_finished() {
                break;
            }
            // SAFETY: the handle is the thread's and `reader` keeps it open.
            // An error only says that nothing was waiting.
            let _ = unsafe { CancelSynchronousIo(HANDLE(reader.as_raw_handle())) };
            thread::sleep(Duration::from_millis(1));
        }
    }
}

fn connect() -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(PIPE)
}

fn send_line(mut pipe: &File, line: &str) -> io::Result<()> {
    pipe.write_all(format!("{line}\n").as_bytes())
}

/// Keeps a subscribed connection, reconnecting with a backoff of 1 to 30 s.
fn listen(link: &Mutex<Link>, tx: &Sender<Msg>) {
    let stopped = || link.lock().map_or(true, |link| link.stopped);
    let mut backoff = Duration::from_secs(1);
    let mut online = None;
    while !stopped() {
        let result = session(link, tx, &mut online);
        if let Ok(mut link) = link.lock() {
            link.connected = false;
        }
        match result {
            Ok(()) => return,
            Err(err) => log::debug!("wyndow: {err}"),
        }
        if stopped() {
            return;
        }
        if online == Some(true) {
            // It was reachable until now, so try again soon. Only losing it
            // is said: with `wm: auto` another one may be what answers.
            log::info!("wyndow: not reachable; waiting for it");
            backoff = Duration::from_secs(1);
            if tx
                .send(Msg::Workspaces(WindowManager::Wyndow, None))
                .is_err()
            {
                return;
            }
        }
        online = Some(false);
        thread::sleep(backoff);
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

/// One connection. Returns `Ok` only when the receiver is gone or stopped.
fn session(link: &Mutex<Link>, tx: &Sender<Msg>, online: &mut Option<bool>) -> Result<()> {
    let pipe = connect()?;
    {
        let mut link = link.lock().map_err(|_| "poisoned")?;
        if link.stopped {
            return Ok(());
        }
        link.connected = true;
    }
    send_line(&pipe, SUBSCRIBE)?;
    send_line(&pipe, SUBSCRIBE_PRESEL)?;
    send_line(&pipe, QUERY)?;
    // One query at a time: events that arrive meanwhile ask for one more.
    let (mut asked, mut again) = (true, false);
    let mut last: Option<Vec<WorkspaceMonitor>> = None;
    let mut layouts = Layouts::new();
    let mut lines = BufReader::new(&pipe).lines();
    loop {
        if link.lock().map_or(true, |link| link.stopped) {
            return Ok(());
        }
        let line = lines.next().ok_or("wyndow closed the pipe")??;
        match parse(&line)? {
            Incoming::Monitors(monitors, now) => {
                if *online != Some(true) {
                    log::info!("wyndow: connected");
                }
                *online = Some(true);
                for said in switched_layouts(&layouts, &now) {
                    if tx.send(Msg::Wyndow(said)).is_err() {
                        return Ok(());
                    }
                }
                layouts = now;
                if last.as_ref() != Some(&monitors) {
                    let msg = Msg::Workspaces(WindowManager::Wyndow, Some(monitors.clone()));
                    if tx.send(msg).is_err() {
                        return Ok(());
                    }
                    last = Some(monitors);
                }
                asked = again;
                if again {
                    send_line(&pipe, QUERY)?;
                    again = false;
                }
            }
            Incoming::Event(said) => {
                if let Some(said) = said
                    && tx.send(Msg::Wyndow(said)).is_err()
                {
                    return Ok(());
                }
                if asked {
                    again = true;
                } else {
                    send_line(&pipe, QUERY)?;
                    asked = true;
                }
            }
            Incoming::Other => {}
        }
    }
}

fn send_commands(commands: &Receiver<String>) {
    let mut pipe: Option<BufReader<File>> = None;
    while let Ok(command) = commands.recv() {
        let message = serde_json::json!({ "command": command }).to_string();
        // One retry, on a fresh connection, if the old one is dead.
        for _ in 0..2 {
            if pipe.is_none() {
                pipe = connect()
                    .inspect_err(|err| log::debug!("wyndow: {err}"))
                    .ok()
                    .map(BufReader::new);
            }
            let Some(open) = pipe.as_mut() else { break };
            let mut reply = String::new();
            match send_line(open.get_ref(), &message).and_then(|()| open.read_line(&mut reply)) {
                Ok(read) if read > 0 => {
                    log::debug!("wyndow {command}: {}", reply.trim_end());
                    break;
                }
                _ => pipe = None,
            }
        }
    }
}

/// Whether each workspace is scrolling, by name; none from a Wyndow that does
/// not say.
type Layouts = BTreeMap<String, bool>;

/// The workspaces whose layout is not what it was.
fn switched_layouts(before: &Layouts, now: &Layouts) -> Vec<WyndowEvent> {
    now.iter()
        .filter(|&(name, scroll)| before.get(name).is_some_and(|was| was != scroll))
        .map(|(name, &scroll)| WyndowEvent::Layout {
            workspace: name.clone(),
            scroll,
        })
        .collect()
}

enum Incoming {
    Monitors(Vec<WorkspaceMonitor>, Layouts),
    /// A subscribed event: something changed, and what to pass on of it.
    Event(Option<WyndowEvent>),
    /// The reply to the subscription, and refusals.
    Other,
}

#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    event: Option<String>,
    #[serde(default)]
    ok: Option<bool>,
    #[serde(default)]
    data: serde_json::Value,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct Monitors {
    monitors: Vec<Monitor>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Monitor {
    device_name: String,
    #[serde(default)]
    children: Vec<Child>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Child {
    name: String,
    #[serde(default)]
    is_displayed: bool,
    #[serde(default)]
    has_focus: bool,
    /// `tree` or `scroll`.
    #[serde(default)]
    layout: Option<String>,
    #[serde(default)]
    children: Vec<Window>,
}

#[derive(Deserialize)]
struct Window {
    #[serde(default)]
    handle: isize,
}

fn parse(text: &str) -> Result<Incoming> {
    let line: Line = serde_json::from_str(text)?;
    if let Some(event) = line.event {
        return Ok(Incoming::Event(said(&event, &line.data)));
    }
    if line.ok == Some(false) {
        log::warn!("wyndow: {}", line.error.unwrap_or_default());
        return Ok(Incoming::Other);
    }
    if line.data.get("monitors").is_none() {
        return Ok(Incoming::Other);
    }
    let data: Monitors = serde_json::from_value(line.data)?;
    let layouts = data
        .monitors
        .iter()
        .flat_map(|monitor| &monitor.children)
        .filter_map(|child| Some((child.name.clone(), child.layout.as_deref()? == "scroll")))
        .collect();
    let monitors = data
        .monitors
        .into_iter()
        .map(|monitor| WorkspaceMonitor {
            device: monitor.device_name,
            workspaces: monitor
                .children
                .into_iter()
                .map(|child| Workspace {
                    name: child.name,
                    displayed: child.is_displayed,
                    focused: child.has_focus,
                    empty: child.children.is_empty(),
                    windows: child
                        .children
                        .iter()
                        .map(|window| window.handle)
                        .filter(|&handle| handle != 0)
                        .collect(),
                })
                .collect(),
        })
        .collect();
    Ok(Incoming::Monitors(monitors, layouts))
}

/// What an event says by itself; `None` for those the monitors answer, and for
/// data that is not as documented.
fn said(event: &str, data: &serde_json::Value) -> Option<WyndowEvent> {
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let count = |key: &str| data[key].as_array().map_or(0, Vec::len);
    Some(match event {
        "binding_mode_changed" => WyndowEvent::BindingModes(
            data["newBindingModes"]
                .as_array()?
                .iter()
                .filter_map(|mode| text(&mode["displayName"]).or_else(|| text(&mode["name"])))
                .collect(),
        ),
        "presel_changed" => {
            let presel = data.get("presel")?;
            WyndowEvent::Presel(match presel {
                serde_json::Value::Null => None,
                presel => Some(text(&presel["direction"])?),
            })
        }
        "paused_changed" => WyndowEvent::Paused(data["isPaused"].as_bool()?),
        "scratchpad_toggled" => WyndowEvent::Scratchpad {
            name: text(&data["scratchpadName"])?,
            shown: data["isShown"].as_bool()?,
        },
        "config_reloaded" => {
            let reloaded = data["ok"].as_bool()?;
            WyndowEvent::Config {
                reloaded,
                problems: count(if reloaded { "warnings" } else { "errors" }),
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the Wyndow running on this PC; only queries it.
    #[test]
    #[ignore = "needs a running Wyndow"]
    fn talks_to_the_running_wyndow() {
        let (tx, rx) = mpsc::channel();
        let link = Arc::new(Mutex::new(Link::default()));
        let (mut provider, _commands) = Wyndow::new();
        provider.link = link.clone();
        let reader = {
            let link = link.clone();
            thread::spawn(move || listen(&link, &tx))
        };
        let msg = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let Msg::Workspaces(WindowManager::Wyndow, Some(monitors)) = msg else {
            panic!("not workspaces: {msg:?}");
        };
        println!("{monitors:#?}");
        // The read is blocked by now; stopping must end it.
        thread::sleep(Duration::from_millis(200));
        provider.reader = Some(reader);
        provider.stop();
        thread::sleep(Duration::from_millis(200));
        // The channel closes only once the reading thread has gone.
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn reads_the_monitors_reply() {
        let reply = r#"{"ok":true,"data":{"monitors":[
            {"type":"monitor","deviceName":"\\\\.\\DISPLAY1","children":[
              {"type":"workspace","name":"1","displayName":null,"isDisplayed":false,"hasFocus":false,"children":[]},
              {"type":"workspace","name":"3","isDisplayed":true,"hasFocus":true,"layout":"scroll",
               "children":[{"type":"window","handle":197204}]}]}]}}"#;
        let Incoming::Monitors(monitors, layouts) = parse(reply).unwrap() else {
            panic!("not monitors");
        };
        assert_eq!(monitors[0].device, r"\\.\DISPLAY1");
        let names: Vec<_> = monitors[0]
            .workspaces
            .iter()
            .map(|w| (w.name.as_str(), w.displayed, w.empty))
            .collect();
        assert_eq!(names, [("1", false, true), ("3", true, false)]);
        assert_eq!(monitors[0].workspaces[1].windows, [197204]);
        // Only the second says its layout here.
        assert_eq!(layouts, Layouts::from([("3".to_owned(), true)]));
    }

    #[test]
    fn events_and_other_replies_are_told_apart() {
        let event = r#"{"event":"focus_changed","data":{"focusedContainer":{}}}"#;
        assert!(matches!(parse(event), Ok(Incoming::Event(None))));
        assert!(matches!(parse(r#"{"ok":true}"#), Ok(Incoming::Other)));
        let refused = r#"{"ok":false,"error":"unknown event"}"#;
        assert!(matches!(parse(refused), Ok(Incoming::Other)));
        assert!(parse("not json").is_err());
    }

    #[test]
    fn events_with_something_to_say() {
        let read = |line: &str| match parse(line).unwrap() {
            Incoming::Event(said) => said,
            _ => panic!("not an event"),
        };
        let modes = concat!(
            r#"{"event":"binding_mode_changed","data":{"newBindingModes":["#,
            r#"{"name":"resize","displayName":null},{"name":"m","displayName":"Move"}]}}"#,
        );
        assert_eq!(
            read(modes),
            Some(WyndowEvent::BindingModes(vec![
                "resize".into(),
                "Move".into()
            ]))
        );
        assert_eq!(
            read(r#"{"event":"paused_changed","data":{"isPaused":true}}"#),
            Some(WyndowEvent::Paused(true))
        );
        let pad =
            r#"{"event":"scratchpad_toggled","data":{"scratchpadName":"pad","isShown":false}}"#;
        assert_eq!(
            read(pad),
            Some(WyndowEvent::Scratchpad {
                name: "pad".into(),
                shown: false
            })
        );
        assert_eq!(
            read(r#"{"event":"config_reloaded","data":{"ok":false,"errors":["a","b"]}}"#),
            Some(WyndowEvent::Config {
                reloaded: false,
                problems: 2
            })
        );
        assert_eq!(read(r#"{"event":"paused_changed","data":{}}"#), None);
    }

    #[test]
    fn presel_and_layout_switches() {
        let read = |line: &str| match parse(line).unwrap() {
            Incoming::Event(said) => said,
            _ => panic!("not an event"),
        };
        let armed =
            r#"{"event":"presel_changed","data":{"presel":{"handle":7,"direction":"down"}}}"#;
        assert_eq!(read(armed), Some(WyndowEvent::Presel(Some("down".into()))));
        assert_eq!(
            read(r#"{"event":"presel_changed","data":{"presel":null}}"#),
            Some(WyndowEvent::Presel(None))
        );
        let of = |scroll| Layouts::from([("1".to_owned(), scroll)]);
        assert!(switched_layouts(&Layouts::new(), &of(true)).is_empty());
        assert!(switched_layouts(&of(true), &of(true)).is_empty());
        assert_eq!(
            switched_layouts(&of(false), &of(true)),
            [WyndowEvent::Layout {
                workspace: "1".into(),
                scroll: true
            }]
        );
    }

    #[test]
    fn the_subscription_is_one_json_line() {
        let value: serde_json::Value = serde_json::from_str(SUBSCRIBE).unwrap();
        assert_eq!(value["subscribe"].as_array().unwrap().len(), 11);
        assert!(!SUBSCRIBE.contains('\n'));
    }
}
