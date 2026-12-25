//! "Update all": a terminal that stays open, running the source's own command.
//! Also the day the updates were last summed up, so that it is said once.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use nutch_core::updates::{Package, Source, script};
use windows::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

use crate::system;

pub fn run(source: Source, packages: &[Package]) {
    // Nutch's own has its own way; see `App::update_nutch`.
    if source == Source::Windows {
        system::open("ms-settings:windowsupdate");
        return;
    }
    let refused = nutch_providers::updates::refused_file();
    let refused = refused.as_deref().and_then(std::path::Path::to_str);
    let Some(lines) = script(source, packages, refused) else {
        log::warn!("update all: nothing to run for {}", source.name());
        return;
    };
    // A file, not a command line: Windows limits that to 32767 characters,
    // which a long list of packages passes (os error 206).
    let Some(file) = script_file(source) else {
        log::warn!("update all: LOCALAPPDATA is not set");
        return;
    };
    if let Err(err) = write_script(&file, &lines) {
        log::warn!("update all: cannot write {}: {err}", file.display());
        return;
    }
    let shell = if found("pwsh.exe") {
        "pwsh.exe"
    } else {
        "powershell.exe"
    };
    let file = file.to_string_lossy().into_owned();
    let arguments = [
        "-NoLogo",
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-NoExit",
        "-File",
        file.as_str(),
    ];
    // Windows Terminal where there is one, else a console of its own, else
    // whatever `start` opens.
    let opened = Command::new("wt.exe")
        .arg(shell)
        .args(arguments)
        .spawn()
        .map(|_| "wt.exe")
        .or_else(|err| {
            log::warn!("update all: wt.exe: {err}");
            Command::new(shell)
                .args(arguments)
                .creation_flags(CREATE_NEW_CONSOLE.0)
                .spawn()
                .map(|_| shell)
        })
        .or_else(|err| {
            log::warn!("update all: {shell}: {err}");
            Command::new("cmd.exe")
                .args(["/d", "/c", "start", "", shell])
                .args(arguments)
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
                .map(|_| "cmd.exe start")
        });
    match opened {
        Ok(launcher) => log::info!("update all: {} through {launcher}", source.name()),
        Err(err) => log::warn!("update all: cannot open a terminal: {err}"),
    }
}

fn script_file(source: Source) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("nutch")
            .join("cache")
            .join(format!("update_{}.ps1", source.name().replace(' ', "_"))),
    )
}

/// With a byte order mark, which Windows PowerShell needs to read UTF-8.
fn write_script(file: &std::path::Path, lines: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, format!("\u{feff}{lines}\n"))
}

/// Whether a program is on the search path.
fn found(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

fn stamp() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("nutch")
            .join("cache")
            .join("updates_announced.txt"),
    )
}

/// The day the popup was last shown.
pub fn announced() -> Option<String> {
    std::fs::read_to_string(stamp()?).ok()
}

pub fn remember(day: &str) {
    let Some(path) = stamp() else { return };
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, day));
    if let Err(err) = written {
        log::debug!("cannot note the day: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_file_is_per_source() {
        // SAFETY: only this test touches the variable.
        unsafe { std::env::set_var("LOCALAPPDATA", r"C:\x") };
        let file = script_file(Source::Winget).unwrap();
        assert!(file.ends_with(r"nutch\cache\update_winget.ps1"));
    }
}
