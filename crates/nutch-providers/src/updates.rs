//! The update check: `winget upgrade`, `scoop status` and the Windows Update
//! agent, each on a thread of its own at its own interval. No process lives
//! between checks. The last answer is kept in the cache, so that a restart
//! does not ask again before its time.
//!
//! The Windows Update agent is a library that keeps its memory in the process
//! that asked, so Nutch starts itself again as a helper that asks, prints the
//! answer and ends.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use nutch_core::config::Updates as Settings;
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::updates::{
    Package, Source, done_event, parse_scoop, parse_winget, without, without_refused,
};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateEventW, INFINITE, SetEvent, WaitForSingleObject,
};
use windows::Win32::System::UpdateAgent::{IUpdateSession, UpdateSession};
use windows::core::{BSTR, HSTRING};

use crate::http::{cache_file, read_cache, unix_now, write_cache};
use crate::job::Job;

/// The argument that makes Nutch the helper that asks Windows Update.
pub const HELPER_ARG: &str = "--windows-update-helper";

/// A command that takes longer is ended.
const LIMIT: Duration = Duration::from_secs(300);
/// The most read of one command.
const OUTPUT: u64 = 1024 * 1024;
/// Checks wait this long after a start, to stay out of its way.
const SETTLE: u64 = 30;
/// A check that failed is tried again after this.
const RETRY: u64 = 900;
/// No interval is shorter than this.
const SHORTEST: u64 = 300;
/// Looking at pending updates does not ask again within this.
const FRESH: u64 = 60;

enum Signal {
    Awake(bool),
    /// An upgrade ran: ask now.
    Done,
    /// The updates are on screen: ask now if the answer is not fresh.
    Look,
    Stop,
}

#[derive(Clone)]
pub struct Commands(Vec<Sender<Signal>>);

impl Commands {
    /// The pending updates came on screen. They may have been installed some
    /// other way since they were found.
    pub fn look(&self) {
        for sender in &self.0 {
            // A thread without its command has ended.
            let _ = sender.send(Signal::Look);
        }
    }
}

pub struct UpdatesProvider {
    senders: Vec<Sender<Signal>>,
    receivers: Vec<Receiver<Signal>>,
    /// The events "Update all" sets, each with a thread waiting on it.
    events: Vec<isize>,
    stopped: Arc<AtomicBool>,
}

impl UpdatesProvider {
    #[allow(clippy::new_without_default)]
    pub fn new() -> (Self, Commands) {
        let (senders, receivers): (Vec<_>, Vec<_>) = (0..3).map(|_| mpsc::channel()).unzip();
        let commands = Commands(senders.clone());
        let provider = Self {
            senders,
            receivers,
            events: Vec::new(),
            stopped: Arc::default(),
        };
        (provider, commands)
    }

    fn all(&self, signal: impl Fn() -> Signal) {
        for sender in &self.senders {
            // A thread without its command has ended.
            let _ = sender.send(signal());
        }
    }

    /// Passes the end of an upgrade on to the thread of its source.
    fn wait_for_upgrades(&mut self, source: Source, sender: Sender<Signal>) -> Result<()> {
        let name = HSTRING::from(done_event(source));
        // SAFETY: a named auto-reset event; the waiting thread closes it.
        let event = unsafe { CreateEventW(None, false, false, &name)? }.0 as isize;
        let stopped = self.stopped.clone();
        thread::Builder::new()
            .name(format!("upgraded {}", source.name()))
            .spawn(move || {
                let handle = HANDLE(event as *mut _);
                // SAFETY: the handle stays open until this thread closes it.
                while unsafe { WaitForSingleObject(handle, INFINITE) } == WAIT_OBJECT_0 {
                    if stopped.load(Ordering::SeqCst) || sender.send(Signal::Done).is_err() {
                        break;
                    }
                }
                // SAFETY: nobody waits on it any more.
                let _ = unsafe { CloseHandle(handle) };
            })?;
        self.events.push(event);
        Ok(())
    }
}

/// The offers winget refused, which "Update all" appends to.
pub fn refused_file() -> Option<std::path::PathBuf> {
    cache_file("updates_refused.txt")
}

#[derive(Serialize, Deserialize)]
struct Cached {
    /// Seconds since 1970.
    checked: u64,
    packages: Vec<Package>,
}

struct Check {
    source: Source,
    interval: u64,
    exclude: Vec<String>,
}

fn checks(settings: &Settings) -> [Check; 3] {
    let check = |source, interval: nutch_core::duration::Dur, exclude: &[String]| Check {
        source,
        interval: (interval.as_millis() / 1000).max(SHORTEST),
        exclude: exclude.to_vec(),
    };
    // Nutch updates itself; "Update all" would end it halfway through the list.
    let mut winget = settings.winget.exclude.clone();
    if settings.nutch.enabled {
        winget.push(nutch_core::self_update::WINGET_ID.to_owned());
    }
    [
        check(Source::Winget, settings.winget.interval, &winget),
        check(
            Source::Scoop,
            settings.scoop.interval,
            &settings.scoop.exclude,
        ),
        check(
            Source::Windows,
            settings.windows_update.interval,
            &settings.windows_update.exclude,
        ),
    ]
}

impl Provider for UpdatesProvider {
    fn id(&self) -> &'static str {
        "updates"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let job = Arc::new(Job::new()?);
        let receivers = std::mem::take(&mut self.receivers);
        let checks = checks(&cfg.widgets.updates).into_iter().zip(receivers);
        for (index, (check, receiver)) in checks.enumerate() {
            // Windows Update has no command whose end could be told.
            if check.source != Source::Windows {
                self.wait_for_upgrades(check.source, self.senders[index].clone())?;
            }
            let tx = tx.clone();
            let job = job.clone();
            thread::Builder::new()
                .name(format!("updates {}", check.source.name()))
                .spawn(move || run(&check, &tx, &job, &receiver))?;
        }
        Ok(())
    }

    /// While the session is locked or the display off, nothing is started.
    fn set_demand(&mut self, demand: Demand) {
        self.all(|| Signal::Awake(demand != Demand::None));
    }

    fn stop(&mut self) {
        self.all(|| Signal::Stop);
        self.stopped.store(true, Ordering::SeqCst);
        for event in self.events.drain(..) {
            // SAFETY: its thread closes it only after waking up.
            if let Err(err) = unsafe { SetEvent(HANDLE(event as *mut _)) } {
                log::debug!("updates: {err}");
            }
        }
    }
}

/// What a command prints, or why it did not run to its end.
fn output(job: &Job, line: &str) -> Result<String> {
    // Through the command processor, which finds winget's app alias and
    // scoop's shim alike.
    let child = Command::new("cmd.exe")
        .args(["/d", "/c"])
        .raw_arg(line)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    let (text, code) = finish(job, child)?;
    // 9009: the command processor does not know the program.
    if code == Some(9009) {
        return Err("not installed".into());
    }
    Ok(text)
}

/// What a started process prints until it ends, and its exit code.
fn finish(job: &Job, mut child: Child) -> Result<(String, Option<i32>)> {
    job.adopt(&child);
    let stdout = child.stdout.take().ok_or("no output")?;
    let (done, read) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.take(OUTPUT).read_to_end(&mut bytes);
        let _ = done.send(bytes);
    });
    let bytes = read.recv_timeout(LIMIT);
    // It may have exited already.
    let _ = child.kill();
    let status = child.wait()?;
    let bytes = bytes.map_err(|_| "it did not finish")?;
    Ok((String::from_utf8_lossy(&bytes).into_owned(), status.code()))
}

fn winget(job: &Job) -> Result<Vec<Package>> {
    let text = output(
        job,
        "winget upgrade --include-unknown --disable-interactivity",
    )?;
    let found = parse_winget(&text);
    // Without a table it says in words that there is nothing, or that it
    // failed; only the words tell, in the display language.
    if found.is_empty() && text.trim().is_empty() {
        return Err("it said nothing".into());
    }
    Ok(found)
}

fn scoop(job: &Job) -> Result<Vec<Package>> {
    // Fetches what the buckets now offer; upgrades nothing.
    output(job, "scoop update >nul")?;
    Ok(parse_scoop(&output(job, "scoop status")?))
}

/// Asks through the helper.
fn windows_update(job: &Job) -> Result<Vec<Package>> {
    let child = Command::new(std::env::current_exe()?)
        .arg(HELPER_ARG)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    let (text, _) = finish(job, child)?;
    helper_answer(&text)
}

fn helper_answer(text: &str) -> Result<Vec<Package>> {
    let answer: std::result::Result<Vec<Package>, String> =
        serde_json::from_str(text).map_err(|_| "the helper gave no answer")?;
    Ok(answer?)
}

/// The helper: prints the pending Windows updates, or why there is no answer,
/// as one JSON value.
pub fn run_helper() {
    let answer = search_windows_update().map_err(|err| err.to_string());
    if let Ok(json) = serde_json::to_string(&answer) {
        println!("{json}");
    }
}

fn search_windows_update() -> windows::core::Result<Vec<Package>> {
    // SAFETY: plain COM calls, after initializing COM on this thread, whose
    // process ends right after.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL)?;
        let searcher = session.CreateUpdateSearcher()?;
        let result = searcher.Search(&BSTR::from("IsInstalled=0 and Type='Software'"))?;
        let updates = result.Updates()?;
        (0..updates.Count()?)
            .map(|index| {
                Ok(Package {
                    id: String::new(),
                    name: updates.get_Item(index)?.Title()?.to_string(),
                    version: String::new(),
                })
            })
            .collect()
    }
}

fn read(source: Source, job: &Job) -> Result<Vec<Package>> {
    match source {
        // Has a provider of its own.
        Source::Nutch => Ok(Vec::new()),
        Source::Winget => winget(job),
        Source::Scoop => scoop(job),
        Source::Windows => windows_update(job),
    }
}

fn run(check: &Check, tx: &Sender<Msg>, job: &Job, receiver: &Receiver<Signal>) {
    let source = check.source;
    let cache = format!("updates_{}.json", source.name().replace(' ', "_"));
    let send = |packages: Vec<Package>| {
        let mut packages = without(source, packages, &check.exclude);
        // What "Update all" found winget unable to upgrade.
        if source == Source::Winget
            && let Some(refused) = refused_file().and_then(|f| std::fs::read_to_string(f).ok())
        {
            packages = without_refused(packages, &refused);
        }
        tx.send(Msg::Updates(source, packages)).is_ok()
    };
    let mut due = unix_now() + SETTLE;
    // When it was last asked, and whether anything was pending then.
    let (mut asked, mut pending) = (0, false);
    if let Some(cached) = read_cache::<Cached>(&cache) {
        due = due.max(cached.checked + check.interval);
        asked = cached.checked;
        pending = !cached.packages.is_empty();
        if !send(cached.packages) {
            return;
        }
    }
    let mut awake = false;
    loop {
        let signal = if awake {
            // The wall clock, since the machine may have slept meanwhile.
            let wait = due.saturating_sub(unix_now());
            match receiver.recv_timeout(Duration::from_secs(wait)) {
                Ok(signal) => signal,
                Err(RecvTimeoutError::Timeout) => {
                    asked = unix_now();
                    match read(source, job) {
                        Ok(packages) => {
                            log::info!("{}: {} to update", source.name(), packages.len());
                            due = unix_now() + check.interval;
                            pending = !packages.is_empty();
                            write_cache(
                                &cache,
                                &Cached {
                                    checked: unix_now(),
                                    packages: packages.clone(),
                                },
                            );
                            if !send(packages) {
                                return;
                            }
                        }
                        Err(err) => {
                            log::info!("{}: {err}", source.name());
                            due = unix_now() + RETRY.min(check.interval);
                        }
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match receiver.recv() {
                Ok(signal) => signal,
                Err(_) => return,
            }
        };
        match signal {
            Signal::Awake(now) => awake = now,
            Signal::Done => due = unix_now(),
            Signal::Look if pending && unix_now().saturating_sub(asked) >= FRESH => {
                due = unix_now();
            }
            Signal::Look => {}
            Signal::Stop => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_helper_says() {
        let found = helper_answer("{\"Ok\":[{\"id\":\"\",\"name\":\"KB1\",\"version\":\"\"}]}\r\n");
        assert_eq!(found.unwrap()[0].name, "KB1");
        let refused = helper_answer("{\"Err\":\"no network\"}");
        assert_eq!(refused.unwrap_err().to_string(), "no network");
        assert!(helper_answer("").is_err());
    }
}
