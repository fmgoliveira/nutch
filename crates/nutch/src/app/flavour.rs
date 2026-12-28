//! The flavour of Do not disturb picked with a right click, kept in
//! `%LOCALAPPDATA%\nutch\dnd_popups` with the setting it was picked against,
//! so that a later change of `behavior.dnd_popups` wins over it.

use std::path::PathBuf;

fn file() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    Some(base.join("nutch").join("dnd_popups"))
}

fn text(setting: bool, popups: bool) -> String {
    format!("{} {}", u8::from(setting), u8::from(popups))
}

/// The flavour to start with, given what was saved.
fn pick(saved: Option<&str>, setting: bool) -> bool {
    [false, true]
        .into_iter()
        .find(|&popups| saved == Some(text(setting, popups).as_str()))
        .unwrap_or(setting)
}

pub fn load(setting: bool) -> bool {
    let saved = file().and_then(|path| std::fs::read_to_string(path).ok());
    pick(saved.as_deref(), setting)
}

pub fn save(setting: bool, popups: bool) {
    let Some(path) = file() else { return };
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text(setting, popups)));
    if let Err(err) = written {
        log::warn!("do not disturb: cannot save the flavour: {err}");
    }
}

/// The setting changed, so it applies again.
pub fn forget() {
    let Some(path) = file() else { return };
    if let Err(err) = std::fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("do not disturb: cannot forget the flavour: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pick_stays_until_the_setting_changes() {
        assert!(pick(Some(&text(false, true)), false));
        assert!(!pick(Some(&text(true, false)), true));
        // Picked against the other setting.
        assert!(!pick(Some(&text(true, true)), false));
        assert!(pick(None, true));
        assert!(!pick(Some("junk"), false));
    }
}
