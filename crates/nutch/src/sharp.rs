//! Whether the glass may use `nutch_render::live`, and what it shows there.
//!
//! That part of Windows is undocumented. A call that fails is no trouble: the
//! glass then shows the host backdrop. One that takes the process down would do
//! it again at every start, so a note is kept while the first calls run; if it
//! is still there at the next start, Nutch leaves them alone until Windows'
//! library or Nutch itself has changed.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use nutch_core::geometry::Rect;
use nutch_core::surface::lens_steps;
use nutch_core::tokens;
use nutch_render::live::{self, Pictures};
use windows::UI::Composition::Compositor;
use windows::Win32::Foundation::HWND;

use crate::island_window::IslandWindow;

fn note() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("nutch").join("live_glass.txt"))
}

/// What the calls depend on: this Nutch and this dwmapi.dll.
fn versions() -> Option<String> {
    let system = std::env::var_os("SystemRoot")?;
    let library = std::path::Path::new(&system).join("System32\\dwmapi.dll");
    let file = std::fs::metadata(library).ok()?;
    let changed = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let nutch = env!("CARGO_PKG_VERSION");
    Some(format!("{nutch} {} {}", file.len(), changed.as_secs()))
}

/// It did not work out: the blurred backdrop serves until the next start.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether an island on a compositor for live pictures ended up without one.
pub fn failed(compositor: &Compositor, islands: &[IslandWindow]) -> bool {
    let failed =
        live::fits(compositor) && islands.iter().any(|island| !island.island.has_picture());
    if failed {
        log::warn!("the glass shows the blurred backdrop instead");
        REFUSED.store(true, Ordering::Relaxed);
    }
    failed
}

/// Whether the theme bends what is behind it.
fn wanted() -> bool {
    let glass = &tokens::get().color.glass;
    !REFUSED.load(Ordering::Relaxed) && !glass.opaque && !lens_steps(glass).is_empty()
}

/// The compositor the theme needs, when `now` is not of that kind.
pub fn other_compositor(now: &Compositor) -> Option<Compositor> {
    match (wanted(), live::fits(now)) {
        (true, false) => {
            let (note, versions) = (note()?, versions()?);
            if std::fs::read_to_string(&note).is_ok_and(|text| text == versions) {
                log::warn!("no sharp glass: it ended Nutch the last time it was tried");
                return None;
            }
            // Without a note there would be no way out of a crash.
            std::fs::write(&note, versions)
                .inspect_err(|err| log::warn!("no sharp glass, cannot note it: {err}"))
                .ok()?;
            live::compositor()
                .inspect_err(|err| {
                    log::warn!("no sharp glass: {err}");
                    survived();
                })
                .ok()
        }
        (false, true) => Compositor::new()
            .inspect_err(|err| log::warn!("keeping the compositor: {err}"))
            .ok(),
        _ => None,
    }
}

/// The islands stand: the note can go.
pub fn survived() {
    if let Some(note) = note()
        && note.exists()
        && let Err(err) = std::fs::remove_file(note)
    {
        log::warn!("cannot remove the note about sharp glass: {err}");
    }
}

/// What is on the screen at `area` behind `windows`, for a theme that bends it.
pub fn behind(compositor: &Compositor, windows: &[HWND], area: Rect) -> Option<Pictures> {
    if !wanted() || !live::fits(compositor) {
        return None;
    }
    // One for each ring, and one for the middle.
    let count = lens_steps(&tokens::get().color.glass).len() + 1;
    Pictures::new(compositor, windows, area, count)
        .inspect_err(|err| log::warn!("no live picture, using the blurred backdrop: {err}"))
        .ok()
}
