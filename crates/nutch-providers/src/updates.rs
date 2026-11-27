//! The update check: `winget upgrade`, `scoop status` and the Windows Update
//! agent, each on a thread of its own at its own interval. No process lives
//! between checks. The last answer is kept in the cache, so that a restart
//! does not ask again before its time.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use nutch_core::config::Updates as Settings;
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::updates::{Package, Source, parse_scoop, parse_winget, without};
use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::System::UpdateAgent::{IUpdateSession, UpdateSession};
use windows::core::BSTR;

use crate::http::{read_cache, unix_now, write_cache};
use crate::job::Job;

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

enum Signal {
    Awake(bool),
    Stop,
}

pub struct UpdatesProvider {
    senders: Vec<Sender<Signal>>,
}

impl UpdatesProvider {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            senders: Vec::new(),
        }
    }

    fn all(&self, signal: impl Fn() -> Signal) {
        for sender in &self.senders {
            // A thread without its command has ended.
            let _ = sender.send(signal());
        }
    }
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
    [
        check(
            Source::Winget,
            settings.winget.interval,
            &settings.winget.exclude,
        ),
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
        let job = std::sync::Arc::new(Job::new()?);
        for check in checks(&cfg.widgets.updates) {
            let (signals, receiver) = mpsc::channel();
            self.senders.push(signals);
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
    }
}

/// What a command prints, or why it did not run to its end.
fn output(job: &Job, line: &str) -> Result<String> {
    // Through the command processor, which finds winget's app alias and
    // scoop's shim alike.
    let mut child = Command::new("cmd.exe")
        .args(["/d", "/c"])
        .raw_arg(line)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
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
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // 9009: the command processor does not know the program.
    if status.code() == Some(9009) {
        return Err("not installed".into());
    }
    Ok(text)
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

fn windows_update() -> windows::core::Result<Vec<Package>> {
    // SAFETY: plain COM calls on a thread that initialized COM.
    unsafe {
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL)?;
        let searcher = session.CreateUpdateSearcher()?;
        let result = searcher.Search(&BSTR::from("IsInstalled=0 and Type='Software'"))?;
        let updates = result.Updates()?;
        (0..updates.Count()?)
            .map(|index| {
                Ok(Package {
                    id: String::new(),
                    name: updates.get_Item(index)?.Title()?.to_string(),
                })
            })
            .collect()
    }
}

fn read(source: Source, job: &Job) -> Result<Vec<Package>> {
    match source {
        Source::Winget => winget(job),
        Source::Scoop => scoop(job),
        Source::Windows => Ok(windows_update()?),
    }
}

fn run(check: &Check, tx: &Sender<Msg>, job: &Job, receiver: &Receiver<Signal>) {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    if let Err(err) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() } {
        log::warn!("updates: {err}");
        return;
    }
    let source = check.source;
    let cache = format!("updates_{}.json", source.name().replace(' ', "_"));
    let send = |packages: Vec<Package>| {
        let packages = without(source, packages, &check.exclude);
        tx.send(Msg::Updates(source, packages)).is_ok()
    };
    let mut due = unix_now() + SETTLE;
    if let Some(cached) = read_cache::<Cached>(&cache) {
        due = due.max(cached.checked + check.interval);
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
                    match read(source, job) {
                        Ok(packages) => {
                            log::info!("{}: {} to update", source.name(), packages.len());
                            due = unix_now() + check.interval;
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
            Signal::Stop => return,
        }
    }
}
