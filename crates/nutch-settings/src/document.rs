//! The config file being edited: loading, noticing outside changes and saving
//! after the edits settle.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nutch_core::config::{Config, file};

/// Edits are written once nothing changed for this long, so dragging a slider
/// does not write on every step.
pub const DEBOUNCE: Duration = Duration::from_millis(300);

const SCHEMA_LINE: &str = "# yaml-language-server: $schema=./config.schema.json\n";

pub struct Document {
    pub path: PathBuf,
    pub config: Config,
    /// What the file held when it was last read or written.
    saved: Config,
    /// When `config` last changed without being written.
    changed: Option<Instant>,
    last_seen: Config,
    pub error: Option<String>,
    /// The file has comments of its own, which saving would drop.
    pub has_comments: bool,
}

/// Whether the file holds comments other than the schema line.
fn comments(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        let own = line.starts_with('#') && !line.contains("yaml-language-server");
        own || (!line.starts_with('#') && line.contains(" #"))
    })
}

fn render(config: &Config) -> Result<String, String> {
    let yaml = serde_yaml_ng::to_string(config).map_err(|err| err.to_string())?;
    Ok(format!("{SCHEMA_LINE}{yaml}"))
}

impl Document {
    pub fn open(path: PathBuf) -> Self {
        let mut document = Document {
            path,
            config: Config::default(),
            saved: Config::default(),
            changed: None,
            last_seen: Config::default(),
            error: None,
            has_comments: false,
        };
        document.reload();
        document
    }

    /// Reads the file again, dropping edits that were not written yet.
    pub fn reload(&mut self) {
        match file::load(&self.path) {
            Ok(config) => {
                self.has_comments =
                    fs::read_to_string(&self.path).is_ok_and(|text| comments(&text));
                self.config = config.clone();
                self.last_seen = config.clone();
                self.saved = config;
                self.changed = None;
                self.error = None;
            }
            // A file that cannot be read is never overwritten.
            Err(err) => self.error = Some(err.to_string()),
        }
    }

    /// Notes edits and writes them once they settle. Returns how long to wait
    /// before calling again, if something is pending.
    pub fn save_when_settled(&mut self, now: Instant) -> Option<Duration> {
        if self.config != self.last_seen {
            self.last_seen = self.config.clone();
            self.changed = Some(now);
        }
        let since = now.saturating_duration_since(self.changed?);
        if since < DEBOUNCE {
            return Some(DEBOUNCE - since);
        }
        self.save();
        None
    }

    /// Writes pending edits. An unusable value keeps them in the window.
    pub fn save(&mut self) {
        self.changed = None;
        if self.config == self.saved {
            return;
        }
        let result = render(&self.config).and_then(|text| {
            Config::parse(&text).map_err(|err| err.to_string())?;
            write(&self.path, &text)
        });
        match result {
            Ok(()) => {
                self.saved = self.config.clone();
                self.has_comments = false;
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    file::write_atomic(path, text).map_err(|err| format!("cannot save: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_comments_other_than_the_schema_line() {
        assert!(!comments(SCHEMA_LINE));
        assert!(comments("# mine\n"));
        assert!(comments("appearance: {} # why\n"));
        assert!(!comments("appearance: { accent: '#102030' }\n"));
    }

    #[test]
    fn writes_after_the_edits_settle() {
        let dir = std::env::temp_dir().join(format!("nutch-settings-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.yaml");
        fs::write(&path, "{}").unwrap();
        let mut document = Document::open(path.clone());
        let start = Instant::now();
        assert_eq!(document.save_when_settled(start), None);

        document.config.appearance.offset_top = 6.0;
        assert_eq!(document.save_when_settled(start), Some(DEBOUNCE));
        document.config.appearance.offset_top = 4.0;
        let later = start + Duration::from_millis(100);
        assert_eq!(document.save_when_settled(later), Some(DEBOUNCE));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
        assert_eq!(document.save_when_settled(later + DEBOUNCE), None);
        assert_eq!(file::load(&path).unwrap(), document.config);

        // A value the island would refuse is not written.
        document.config.behavior.open_hotkey = "A".into();
        document.save();
        assert!(document.error.is_some());
        assert_ne!(file::load(&path).unwrap(), document.config);
        fs::remove_dir_all(dir).unwrap();
    }
}
