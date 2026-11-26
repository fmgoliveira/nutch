//! Size-rotated file logger writing to `%LOCALAPPDATA%\nutch\logs\nutch.log`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use log::{Level, LevelFilter, Log, Metadata, Record};
use windows::Win32::System::SystemInformation::GetLocalTime;

const FILE_NAME: &str = "nutch.log";
const MAX_BYTES: u64 = 1024 * 1024;
/// Rotated files kept next to the current one: `nutch.log.1` .. `nutch.log.3`.
const KEEP: u32 = 3;

struct RotatingFile {
    path: PathBuf,
    /// `None` only if reopening after a rotation failed.
    file: Option<File>,
    len: u64,
    max_bytes: u64,
}

impl RotatingFile {
    fn open(path: PathBuf, max_bytes: u64) -> io::Result<Self> {
        let file = open_append(&path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            path,
            file: Some(file),
            len,
            max_bytes,
        })
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let bytes = line.len() as u64 + 1;
        if self.len > 0 && self.len + bytes > self.max_bytes {
            self.rotate()?;
        }
        if self.file.is_none() {
            self.file = Some(open_append(&self.path)?);
        }
        if let Some(file) = self.file.as_mut() {
            writeln!(file, "{line}")?;
            self.len += bytes;
        }
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Close first: Windows cannot rename a file that this handle holds open.
        self.file = None;
        for index in (1..KEEP).rev() {
            let from = numbered(&self.path, index);
            if from.exists() {
                fs::rename(from, numbered(&self.path, index + 1))?;
            }
        }
        fs::rename(&self.path, numbered(&self.path, 1))?;
        self.len = 0;
        Ok(())
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

fn numbered(path: &Path, index: u32) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

struct FileLogger(Mutex<RotatingFile>);

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // The HTTP crates trace requests with their headers and the position
        // in their address; neither belongs in a log.
        let network = ["ureq", "rustls"]
            .iter()
            .any(|name| metadata.target().starts_with(name));
        metadata.level() <= log::max_level() && (!network || metadata.level() == Level::Error)
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // SAFETY: no preconditions; the structure is returned by value.
        let t = unsafe { GetLocalTime() };
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {:5} {}: {}",
            t.wYear,
            t.wMonth,
            t.wDay,
            t.wHour,
            t.wMinute,
            t.wSecond,
            t.wMilliseconds,
            record.level(),
            record.target(),
            record.args()
        );
        if cfg!(debug_assertions) {
            eprintln!("{line}");
        }
        if let Ok(mut file) = self.0.lock() {
            // There is nowhere to report a failing log write.
            let _ = file.write_line(&line);
        }
    }

    fn flush(&self) {
        if let Ok(mut file) = self.0.lock()
            && let Some(file) = file.file.as_mut()
        {
            let _ = file.flush();
        }
    }
}

/// `%LOCALAPPDATA%\nutch\logs`.
pub fn folder() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("nutch").join("logs"))
}

pub fn init() -> io::Result<()> {
    let dir = folder()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))?;
    fs::create_dir_all(&dir)?;
    let file = RotatingFile::open(dir.join(FILE_NAME), MAX_BYTES)?;
    log::set_boxed_logger(Box::new(FileLogger(Mutex::new(file)))).map_err(io::Error::other)?;
    log::set_max_level(if cfg!(debug_assertions) {
        LevelFilter::Debug
    } else {
        LevelFilter::Info
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn rotates_and_keeps_three_old_files() {
        let dir = TempDir::new("rotate");
        let path = dir.0.join(FILE_NAME);
        // Each line is 10 bytes with its newline, so every file holds one.
        let mut log = RotatingFile::open(path.clone(), 15).unwrap();
        for i in 0..6 {
            log.write_line(&format!("line-000{i}")).unwrap();
        }
        let read = |p: PathBuf| fs::read_to_string(p).unwrap();
        assert_eq!(read(path.clone()), "line-0005\n");
        assert_eq!(read(numbered(&path, 1)), "line-0004\n");
        assert_eq!(read(numbered(&path, 2)), "line-0003\n");
        assert_eq!(read(numbered(&path, 3)), "line-0002\n");
        assert!(!numbered(&path, 4).exists());
    }

    #[test]
    fn appends_to_an_existing_file() {
        let dir = TempDir::new("append");
        let path = dir.0.join(FILE_NAME);
        RotatingFile::open(path.clone(), 100)
            .unwrap()
            .write_line("a")
            .unwrap();
        let mut log = RotatingFile::open(path.clone(), 100).unwrap();
        assert_eq!(log.len, 2);
        log.write_line("b").unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "a\nb\n");
    }
}
