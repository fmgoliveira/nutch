//! Finds and reads the config file (D23): `--config <path>`, else
//! `NUTCH_CONFIG`, else `%USERPROFILE%\.config\nutch\config.yaml`.
//!
//! Only debug builds read it so far, because only the debug F2 shape uses the
//! value; see `nutch_core::config`.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::PathBuf;

use nutch_core::config;
use nutch_core::shape::Target;

/// The configured activity size. A missing file means the defaults; a broken
/// one is logged and means the defaults too.
pub fn activity_size() -> Target {
    let defaults = || config::activity_size("").expect("an empty config is valid");
    let Some(path) = path(
        std::env::args_os().skip(1),
        std::env::var_os("NUTCH_CONFIG"),
        std::env::var_os("USERPROFILE"),
    ) else {
        return defaults();
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            if err.kind() != ErrorKind::NotFound {
                log::warn!("cannot read {}: {err}", path.display());
            }
            return defaults();
        }
    };
    match config::activity_size(&text) {
        Ok(size) => {
            log::info!("activity size {} x {}", size.width, size.height);
            size
        }
        Err(err) => {
            log::warn!("config error in {}: {err}", path.display());
            defaults()
        }
    }
}

fn path(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> impl Iterator<Item = OsString> {
        list.iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn flag_beats_variable_beats_home() {
        let variable = || Some(OsString::from("env.yaml"));
        let home = || Some(OsString::from("home"));
        assert_eq!(
            path(args(&["--config", "flag.yaml"]), variable(), home()),
            Some(PathBuf::from("flag.yaml"))
        );
        assert_eq!(
            path(args(&[]), variable(), home()),
            Some(PathBuf::from("env.yaml"))
        );
        let expected: PathBuf = ["home", ".config", "nutch", "config.yaml"].iter().collect();
        assert_eq!(path(args(&[]), None, home()), Some(expected));
    }
}
