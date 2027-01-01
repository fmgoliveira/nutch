//! Nutch's own updates (D57): asks GitHub for the latest release, gets its
//! installer, checks it and starts it.
//!
//! The check of the file is against the SHA-256 GitHub gives over HTTPS, so
//! what runs is what was uploaded to the release. The installer is not signed:
//! nothing here helps if the release itself was put there by someone else.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::self_update::{Attempt, Release, Setup, Version, parse_release, verdict};
use nutch_core::updates::{Package, Source};
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

use crate::http::{self, cache_file, read_cache, unix_now, write_cache};

const CACHE: &str = "nutch_release.json";
const ATTEMPT: &str = "nutch_update.json";
/// A check waits this long after a start.
const SETTLE: u64 = 60;
/// After a failure.
const RETRY: u64 = 3600;
/// No interval is shorter than this.
const SHORTEST: u64 = 3600;

enum Signal {
    Awake(bool),
    Install,
    Check,
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    /// Looks for a new version now and says what it found.
    pub fn check(&self) {
        let _ = self.0.send(Signal::Check);
    }

    /// Starts the installer, which closes Nutch and starts the new one.
    pub fn install(&self) {
        // The thread ends only with the provider.
        let _ = self.0.send(Signal::Install);
    }
}

pub struct SelfUpdate {
    sender: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl SelfUpdate {
    #[allow(clippy::new_without_default)]
    pub fn new() -> (Self, Commands) {
        let (sender, receiver) = mpsc::channel();
        let commands = Commands(sender.clone());
        let receiver = Some(receiver);
        (Self { sender, receiver }, commands)
    }
}

impl Provider for SelfUpdate {
    fn id(&self) -> &'static str {
        "self update"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let settings = &cfg.widgets.updates.nutch;
        let interval = (settings.interval.as_millis() / 1000).max(SHORTEST);
        let auto = settings.auto_install && from_setup();
        let receiver = self.receiver.take().ok_or("started twice")?;
        thread::Builder::new()
            .name("self update".into())
            .spawn(move || run(interval, auto, &tx, &receiver))?;
        Ok(())
    }

    fn set_demand(&mut self, demand: Demand) {
        let _ = self.sender.send(Signal::Awake(demand != Demand::None));
    }

    fn stop(&mut self) {
        let _ = self.sender.send(Signal::Stop);
    }
}

fn current() -> Option<Version> {
    Version::parse(env!("CARGO_PKG_VERSION"))
}

/// Where to download a newer Nutch by hand.
pub fn page() -> Option<&'static str> {
    Some(current()?.page())
}

/// Whether the installer put this Nutch here, so that it can replace it. A copy
/// from the zip or a build of one's own is left alone.
pub fn from_setup() -> bool {
    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let home = PathBuf::from(base).join("Programs").join("nutch");
    let same = |folder: &Path| folder.as_os_str().eq_ignore_ascii_case(home.as_os_str());
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
        .is_some_and(|folder| same(&folder) && folder.join("unins000.exe").is_file())
}

/// Once at each start: the version just updated to, or an update that did not
/// happen.
pub fn outcome() -> Option<std::result::Result<Version, Version>> {
    let attempt = read_cache::<Attempt>(ATTEMPT)?;
    let now = current()?;
    if attempt.version <= now {
        if let Some(folder) = folder() {
            // If it is still in use, the next download clears it.
            let _ = fs::remove_dir_all(folder);
        }
        if let Some(file) = cache_file(ATTEMPT) {
            let _ = fs::remove_file(file);
        }
        return (attempt.version == now && !attempt.failed).then_some(Ok(now));
    }
    if attempt.failed {
        return None;
    }
    write_cache(
        ATTEMPT,
        &Attempt {
            failed: true,
            ..attempt
        },
    );
    Some(Err(attempt.version))
}

#[derive(Serialize, Deserialize)]
struct Cached {
    /// Seconds since 1970.
    checked: u64,
    release: Option<Release>,
}

fn run(interval: u64, auto: bool, tx: &Sender<Msg>, receiver: &Receiver<Signal>) {
    let Some(now) = current() else { return };
    let newer = |release: Option<Release>| release.filter(|release| release.version > now);
    // One that failed is left to a click.
    let failed = read_cache::<Attempt>(ATTEMPT).filter(|attempt| attempt.failed);
    let tries = |release: &Release| {
        auto && release.setup.is_some() && failed.is_none_or(|f| f.version != release.version)
    };
    let send = |release: Option<&Release>| {
        let offered = release.filter(|r| r.setup.is_some() || !from_setup());
        let found = offered.map(|release| Package {
            id: "Nutch".into(),
            name: if !from_setup() {
                "Opens the download page"
            } else if tries(release) {
                "Installs while you are away, or now with a click"
            } else {
                "Installs with a click"
            }
            .into(),
            version: release.version.to_string(),
        });
        tx.send(Msg::Updates(Source::Nutch, found.into_iter().collect()))
            .is_ok()
    };

    // A release stands there for a while before its installer does.
    let pause = |release: &Option<Release>| match release {
        Some(release) if release.setup.is_none() => RETRY,
        _ => interval,
    };
    let mut check = unix_now() + SETTLE;
    let mut release = None;
    if let Some(cached) = read_cache::<Cached>(CACHE) {
        check = check.max(cached.checked + pause(&cached.release));
        release = newer(cached.release);
    }
    if !send(release.as_ref()) {
        return;
    }
    // When to get the installer; `None` once it is there or not wanted.
    let mut fetch = release
        .as_ref()
        .filter(|r| tries(r))
        .map(|_| unix_now() + SETTLE);
    let mut awake = false;
    let mut started = false;
    // Someone waits to hear what the next check finds.
    let mut asked = false;
    let say = |latest: Option<&Release>| {
        let text = verdict(latest, now, from_setup());
        tx.send(Msg::UpdateNote(text)).is_ok()
    };
    loop {
        let signal = if asked {
            Err(RecvTimeoutError::Timeout)
        } else if awake {
            let next = fetch.map_or(check, |fetch| fetch.min(check));
            // The wall clock, since the machine may have slept meanwhile.
            receiver.recv_timeout(Duration::from_secs(next.saturating_sub(unix_now())))
        } else {
            receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match signal {
            Ok(Signal::Awake(now)) => awake = now,
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Signal::Check) => {
                asked = true;
                check = 0;
            }
            Ok(Signal::Install) => {
                let Some(wanted) = release.as_ref().filter(|_| !started) else {
                    continue;
                };
                // The download may take a while.
                let text = format!("Updating to Nutch {}", wanted.version);
                if tx.send(Msg::UpdateNote(text)).is_err() {
                    return;
                }
                match install(wanted) {
                    Ok(()) => started = true,
                    Err(err) => {
                        log::warn!("self update: {err}");
                        let text = format!("Nutch {} could not be installed", wanted.version);
                        if tx.send(Msg::UpdateNote(text)).is_err() {
                            return;
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) if unix_now() >= check => {
                let found =
                    match http::get(now.source(), &[("accept", "application/vnd.github+json")]) {
                        Ok(json) => parse_release(&json, now),
                        Err(err) => {
                            log::info!("self update: {err}");
                            check = unix_now() + RETRY;
                            if std::mem::take(&mut asked) && !say(None) {
                                return;
                            }
                            continue;
                        }
                    };
                if std::mem::take(&mut asked) && !say(found.as_ref()) {
                    return;
                }
                check = unix_now() + pause(&found);
                write_cache(
                    CACHE,
                    &Cached {
                        checked: unix_now(),
                        release: found.clone(),
                    },
                );
                let found = newer(found);
                if found != release {
                    release = found;
                    if let Some(release) = &release {
                        log::info!("self update: {} is there", release.version);
                    }
                    if !send(release.as_ref()) {
                        return;
                    }
                    fetch = release.as_ref().filter(|r| tries(r)).map(|_| unix_now());
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(setup) = release.as_ref().and_then(|r| r.setup.as_ref()) else {
                    fetch = None;
                    continue;
                };
                match ready(setup) {
                    Ok(_) => {
                        fetch = None;
                        if tx.send(Msg::UpdateReady).is_err() {
                            return;
                        }
                    }
                    Err(err) => {
                        log::info!("self update: {err}");
                        fetch = Some(unix_now() + RETRY);
                    }
                }
            }
        }
    }
}

fn folder() -> Option<PathBuf> {
    cache_file("setup")
}

/// The checked installer, got if it is not there yet. While the file returned is
/// open, nobody can change it.
fn ready(setup: &Setup) -> Result<(PathBuf, File)> {
    let folder = folder().ok_or("LOCALAPPDATA is not set")?;
    let name = setup.url.rsplit('/').next().ok_or("no file name")?;
    let path = folder.join(name);
    if let Ok(file) = checked(&path, setup) {
        return Ok((path, file));
    }
    // What is left of an older one goes.
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder)?;
    let part = path.with_extension("part");
    let mut out = File::create(&part)?;
    let copied = http::download(&setup.url, setup.size, &mut out)?;
    out.flush()?;
    drop(out);
    if copied != setup.size {
        return Err(format!("the installer has {copied} of {} bytes", setup.size).into());
    }
    fs::rename(&part, &path)?;
    let file = checked(&path, setup).inspect_err(|_| {
        // Nothing that failed the check stays around.
        let _ = fs::remove_file(&path);
    })?;
    log::info!("self update: {name} is here and checked");
    Ok((path, file))
}

fn checked(path: &Path, setup: &Setup) -> Result<File> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)?;
    let mut hash = Context::new(&SHA256);
    let mut buffer = [0; 16 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            read => hash.update(&buffer[..read]),
        }
    }
    let hex: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if hex != setup.sha256 {
        return Err("the installer is not the one of the release".into());
    }
    Ok(file)
}

fn install(release: &Release) -> Result<()> {
    if !from_setup() {
        return Err("this Nutch did not come from the installer".into());
    }
    let setup = release.setup.as_ref().ok_or("no installer to check")?;
    let (path, _unchanged) = ready(setup)?;
    write_cache(
        ATTEMPT,
        &Attempt {
            version: release.version,
            failed: false,
        },
    );
    let mut log = std::ffi::OsString::from("/LOG=");
    log.push(cache_file("nutch_setup.log").ok_or("LOCALAPPDATA is not set")?);
    // It asks nothing, closes Nutch when it is about to replace it, and starts
    // it again.
    Command::new(&path)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .arg(log)
        .spawn()?;
    log::info!("self update: installing {}", release.version);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without this, a build would never look for a newer one.
    #[test]
    fn this_version_can_be_compared() {
        assert_eq!(current().unwrap().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn only_the_file_of_the_release_passes() {
        let path = std::env::temp_dir().join(format!("nutch-setup-{}", std::process::id()));
        fs::write(&path, "abc").unwrap();
        let mut setup = Setup {
            url: String::new(),
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        };
        let held = checked(&path, &setup).unwrap();
        assert!(fs::write(&path, "abd").is_err(), "held against changes");
        drop(held);
        setup.sha256 = "00".repeat(32);
        assert!(checked(&path, &setup).is_err());
        fs::remove_file(&path).unwrap();
    }
}
