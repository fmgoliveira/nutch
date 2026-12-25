//! Where the config file is, how it is read and written, and watching it.

use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use notify::{EventKind, RecursiveMode, Watcher as _};

use super::{Config, ConfigError, EXAMPLE, Skipped};

const SCHEMA_NAME: &str = "config.schema.json";
const DEBOUNCE: Duration = Duration::from_millis(200);

/// `--config <path>`, else `NUTCH_CONFIG`, else
/// `%USERPROFILE%\.config\nutch\config.yaml` (D23).
pub fn path() -> Option<PathBuf> {
    resolve(
        std::env::args_os().skip(1),
        std::env::var_os("NUTCH_CONFIG"),
        std::env::var_os("USERPROFILE"),
    )
}

fn resolve(
    mut args: impl Iterator<Item = OsString>,
    variable: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    while let Some(arg) = args.next() {
        if arg == "--config" {
            return args.next().map(PathBuf::from);
        }
    }
    variable.map(PathBuf::from).or_else(|| {
        let mut path = PathBuf::from(home?);
        path.extend([".config", "nutch", "config.yaml"]);
        Some(path)
    })
}

/// Writes the example file if there is no config yet, and the schema next to it.
pub fn prepare(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    if !path.exists() {
        write_atomic(path, EXAMPLE)?;
    }
    let schema = path.with_file_name(SCHEMA_NAME);
    let wanted = Config::schema();
    if fs::read_to_string(&schema).ok().as_deref() != Some(wanted.as_str()) {
        write_atomic(&schema, &wanted)?;
    }
    Ok(())
}

/// Writes through a temporary file and a rename, so a reader never sees half.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

/// Reads and parses the file. A missing file is the defaults.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    match read(path)? {
        Some(text) => Config::parse(&text),
        None => Ok(Config::default()),
    }
}

/// Like [`load`], but leaves out the settings that cannot be used and says
/// which. An error is a file nothing can be read from.
pub fn load_usable(path: &Path) -> Result<(Config, Vec<Skipped>), ConfigError> {
    match read(path)? {
        Some(text) => Config::parse_usable(&text),
        None => Ok((Config::default(), Vec::new())),
    }
}

/// The text of the file, `None` if there is none.
fn read(path: &Path) -> Result<Option<String>, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text.trim_start_matches('\u{feff}').to_owned())),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(ConfigError::new(format!(
            "cannot read {}: {err}",
            path.display()
        ))),
    }
}

/// Copies the file to `config.yaml.bak` beside it, over an older copy.
pub fn back_up(path: &Path) -> io::Result<PathBuf> {
    let mut copy = path.as_os_str().to_owned();
    copy.push(".bak");
    let copy = PathBuf::from(copy);
    fs::copy(path, &copy)?;
    Ok(copy)
}

/// Watches the file and reports each change of meaning: a new config that
/// differs from the last good one, or an error. Stops when dropped.
pub struct Watcher {
    // Dropping the watcher closes the channel, which ends the thread.
    _watcher: notify::RecommendedWatcher,
}

impl Watcher {
    pub fn new(
        path: PathBuf,
        current: Config,
        report: impl FnMut(Result<Config, ConfigError>) + Send + 'static,
    ) -> notify::Result<Self> {
        let (tx, rx) = mpsc::channel::<()>();
        let name = path.file_name().map(|name| name.to_owned());
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                if !matches!(event.kind, EventKind::Access(_))
                    && event
                        .paths
                        .iter()
                        .any(|changed| changed.file_name() == name.as_deref())
                {
                    // The receiver only goes away on shutdown.
                    let _ = tx.send(());
                }
            })?;
        let dir = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        watcher.watch(dir, RecursiveMode::NonRecursive)?;
        std::thread::Builder::new()
            .name("config-watch".into())
            .spawn(move || debounce(rx, path, current, report))
            .map_err(notify::Error::io)?;
        Ok(Self { _watcher: watcher })
    }
}

fn debounce(
    rx: mpsc::Receiver<()>,
    path: PathBuf,
    mut current: Config,
    mut report: impl FnMut(Result<Config, ConfigError>),
) {
    let mut failed: Option<ConfigError> = None;
    while rx.recv().is_ok() {
        loop {
            match rx.recv_timeout(DEBOUNCE) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        // Editors that replace the file leave a moment without it.
        if !path.exists() {
            continue;
        }
        match load(&path) {
            Ok(config) => {
                failed = None;
                if config != current {
                    current = config.clone();
                    report(Ok(config));
                }
            }
            Err(err) => {
                if failed.as_ref() != Some(&err) {
                    failed = Some(err.clone());
                    report(Err(err));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> impl Iterator<Item = OsString> {
        list.iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
            .into_iter()
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nutch-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn flag_beats_variable_beats_home() {
        let variable = || Some(OsString::from("env.yaml"));
        let home = || Some(OsString::from("home"));
        assert_eq!(
            resolve(args(&["--config", "flag.yaml"]), variable(), home()),
            Some(PathBuf::from("flag.yaml"))
        );
        assert_eq!(
            resolve(args(&[]), variable(), home()),
            Some(PathBuf::from("env.yaml"))
        );
        let expected: PathBuf = ["home", ".config", "nutch", "config.yaml"].iter().collect();
        assert_eq!(resolve(args(&[]), None, home()), Some(expected));
    }

    #[test]
    fn the_first_run_writes_the_example_and_the_schema() {
        let dir = TempDir::new("prepare");
        let path = dir.0.join("sub").join("config.yaml");
        prepare(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), EXAMPLE);
        assert!(path.with_file_name(SCHEMA_NAME).exists());
        // An existing file is left alone.
        fs::write(&path, "{}").unwrap();
        prepare(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
    }

    #[test]
    fn one_save_is_one_report_and_only_changes_count() {
        let dir = TempDir::new("watch");
        let path = dir.0.join("config.yaml");
        fs::write(&path, "{}").unwrap();
        let (tx, rx) = mpsc::channel();
        let _watcher = Watcher::new(path.clone(), Config::default(), move |report| {
            tx.send(report).unwrap();
        })
        .unwrap();
        let quiet = Duration::from_millis(800);
        let soon = Duration::from_secs(5);

        write_atomic(&path, "appearance: { shape: notch }").unwrap();
        let changed = rx.recv_timeout(soon).unwrap().unwrap();
        assert_eq!(changed.appearance.shape, super::super::Shape::Notch);
        assert!(rx.recv_timeout(quiet).is_err(), "one report per save");

        // Same meaning, different text.
        fs::write(&path, "# note\nappearance: { shape: notch }\n").unwrap();
        assert!(rx.recv_timeout(quiet).is_err());

        fs::write(&path, "appearance: [").unwrap();
        assert!(rx.recv_timeout(soon).unwrap().is_err());
    }
}
