//! New screenshots, from the folder Windows saves them in (D53). The folder is
//! watched, so nothing runs until a file comes into it.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;

use notify::event::{ModifyKind, RenameMode};
use notify::{EventKind, RecursiveMode, Watcher as _};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::screenshots::Pending;
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Screenshots, KF_FLAG_CREATE, SHGetKnownFolderPath};

use crate::icon_helper;

enum Signal {
    Arrived(PathBuf),
    Renaming(PathBuf),
    Renamed(PathBuf),
    Stop,
}

/// Watches the folder for new pictures.
pub struct ScreenshotsProvider {
    /// The largest side of the picture for the popup, in pixels.
    side: u32,
    signals: Option<Sender<Signal>>,
}

impl ScreenshotsProvider {
    pub fn new(side: u32) -> Self {
        Self {
            side,
            signals: None,
        }
    }
}

impl Provider for ScreenshotsProvider {
    fn id(&self) -> &'static str {
        "screenshots"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let (signals, receiver) = mpsc::channel();
        self.signals = Some(signals.clone());
        let chosen = cfg.widgets.screenshots.folder.trim().to_owned();
        let side = self.side;
        thread::Builder::new()
            .name("screenshots".into())
            .spawn(move || {
                if let Err(err) = run(&chosen, side, &tx, signals, &receiver) {
                    log::warn!("screenshots: {err}");
                }
            })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        if let Some(signals) = self.signals.take() {
            // The thread may have ended already.
            let _ = signals.send(Signal::Stop);
        }
    }
}

/// The folder that was chosen, or Windows' own.
fn folder(chosen: &str) -> Result<PathBuf> {
    if !chosen.is_empty() {
        return Ok(PathBuf::from(chosen));
    }
    // Windows makes the folder with the first screenshot, which would be too
    // late to watch it.
    // SAFETY: the string is freed once, after it was copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_CREATE, None)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(text?))
    }
}

fn run(
    chosen: &str,
    side: u32,
    tx: &Sender<Msg>,
    signals: Sender<Signal>,
    receiver: &Receiver<Signal>,
) -> Result<()> {
    let folder = folder(chosen).map_err(|err| format!("no Screenshots folder: {err}"))?;
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        let signal = match event.kind {
            EventKind::Create(_) => Signal::Arrived,
            EventKind::Modify(ModifyKind::Name(RenameMode::From)) => Signal::Renaming,
            EventKind::Modify(ModifyKind::Name(RenameMode::To)) => Signal::Renamed,
            _ => return,
        };
        for path in event.paths {
            // The receiver only goes away on shutdown.
            let _ = signals.send(signal(path));
        }
    })?;
    // Fails when the folder is missing: said once, and nothing is watched.
    watcher.watch(&folder, RecursiveMode::NonRecursive)?;

    let mut pending = Pending::default();
    loop {
        let signal = match pending.next() {
            Some((path, wait)) => match receiver.recv_timeout(wait) {
                Ok(signal) => signal,
                Err(RecvTimeoutError::Timeout) => {
                    let readable = written(path);
                    if let Some(path) = pending.looked(readable)
                        && !show(&path, side, tx)
                    {
                        return Ok(());
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            },
            None => receiver.recv()?,
        };
        match signal {
            Signal::Arrived(path) => pending.arrived(path),
            Signal::Renaming(path) => pending.renaming(path),
            Signal::Renamed(path) => pending.renamed(path),
            Signal::Stop => return Ok(()),
        }
    }
}

/// Whether nobody is writing the file any more: opening it without sharing it
/// with writers fails as long as one has it open.
fn written(path: &Path) -> bool {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)
        .and_then(|file| file.metadata())
        .is_ok_and(|file| file.is_file() && file.len() > 0)
}

/// Sends the screenshot with its picture, which a helper process makes. False
/// once nobody listens.
fn show(path: &Path, side: u32, tx: &Sender<Msg>) -> bool {
    let Some(path) = path.to_str() else {
        return true;
    };
    let picture = icon_helper::Shell::default()
        .thumbnail(path, side)
        .inspect_err(|err| log::debug!("screenshots: no picture: {err}"))
        .ok()
        .map(Arc::new);
    tx.send(Msg::Screenshot(path.to_owned(), picture)).is_ok()
}
