//! Claude Code's `settings.json`: where it is, and putting Nutch's hooks in it
//! and taking them out (D27).

use std::path::{Path, PathBuf};

use nutch_core::claude_hooks;
use serde_json::Value;

const BACKUP: &str = "settings.json.nutch-backup";

pub fn path() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".claude")))
        .map(|folder| folder.join("settings.json"))
}

/// The settings, an empty object where there is no file.
fn read(path: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|err| format!("{} is not JSON: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok(Value::Object(Default::default()))
        }
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

/// Writes through a temporary file beside it.
fn write(path: &Path, settings: &Value) -> Result<(), String> {
    let fail = |err: std::io::Error| format!("cannot write {}: {err}", path.display());
    let mut text = serde_json::to_string_pretty(settings).map_err(|err| err.to_string())?;
    text.push('\n');
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(fail)?;
    }
    let temporary = path.with_extension("json.nutch-new");
    std::fs::write(&temporary, text).map_err(fail)?;
    std::fs::rename(&temporary, path).map_err(fail)
}

pub fn connected() -> bool {
    path()
        .and_then(|path| read(&path).ok())
        .is_some_and(|settings| claude_hooks::connected(&settings))
}

/// Adds Nutch's hooks, keeping a copy of the file as it was.
pub fn connect(port: u16) -> Result<(), String> {
    let path = path().ok_or("Claude Code's folder is not known")?;
    connect_at(&path, port)
}

fn connect_at(path: &Path, port: u16) -> Result<(), String> {
    let mut settings = read(path)?;
    claude_hooks::connect(&mut settings, port)?;
    if path.exists() {
        std::fs::copy(path, path.with_file_name(BACKUP))
            .map_err(|err| format!("cannot back up {}: {err}", path.display()))?;
    }
    write(path, &settings)
}

pub fn disconnect() -> Result<(), String> {
    let path = path().ok_or("Claude Code's folder is not known")?;
    disconnect_at(&path)
}

fn disconnect_at(path: &Path) -> Result<(), String> {
    let mut settings = read(path)?;
    if !claude_hooks::connected(&settings) {
        return Ok(());
    }
    claude_hooks::disconnect(&mut settings);
    write(path, &settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connecting_backs_up_and_disconnecting_restores() {
        let folder = std::env::temp_dir().join(format!("nutch-claude-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        let before = "{\n  \"model\": \"x\"\n}\n";
        std::fs::write(&path, before).unwrap();
        connect_at(&path, 18923).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("/claude"));
        assert_eq!(
            std::fs::read_to_string(folder.join(BACKUP)).unwrap(),
            before
        );
        disconnect_at(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        std::fs::write(&path, "not json").unwrap();
        assert!(connect_at(&path, 18923).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
