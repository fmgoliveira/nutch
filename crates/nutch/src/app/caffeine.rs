//! Whether Caffeine was on, kept as the file `%LOCALAPPDATA%\nutch\caffeine`,
//! written only when it is switched.

use std::path::PathBuf;

fn file() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    Some(base.join("nutch").join("caffeine"))
}

/// Whether it was on when Nutch last ran.
pub fn saved() -> bool {
    file().is_some_and(|path| path.exists())
}

pub fn save(on: bool) {
    let Some(path) = file() else { return };
    let written = if on {
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, []))
    } else {
        match std::fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    };
    if let Err(err) = written {
        log::warn!("caffeine: cannot save: {err}");
    }
}
