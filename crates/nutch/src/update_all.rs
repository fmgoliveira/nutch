//! "Update all": a terminal that stays open, running the source's own command.
//! Also the day the updates were last summed up, so that it is said once.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use nutch_core::updates::{Package, Source, script};
use windows::Win32::System::Threading::CREATE_NEW_CONSOLE;

use crate::system;

pub fn run(source: Source, packages: &[Package]) {
    if source == Source::Windows {
        system::open("ms-settings:windowsupdate");
        return;
    }
    let refused = nutch_providers::updates::refused_file();
    let refused = refused.as_deref().and_then(std::path::Path::to_str);
    let Some(lines) = script(source, packages, refused) else {
        return;
    };
    // Encoded, so that no terminal reads anything into the characters.
    let encoded = base64(
        &lines
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<u8>>(),
    );
    let shell = if found("pwsh.exe") {
        "pwsh.exe"
    } else {
        "powershell.exe"
    };
    let arguments = ["-NoLogo", "-NoExit", "-EncodedCommand", encoded.as_str()];
    // Windows Terminal where there is one, else a console of its own.
    let opened = Command::new("wt.exe")
        .arg(shell)
        .args(arguments)
        .spawn()
        .or_else(|_| {
            Command::new(shell)
                .args(arguments)
                .creation_flags(CREATE_NEW_CONSOLE.0)
                .spawn()
        });
    if let Err(err) = opened {
        log::warn!("cannot open a terminal: {err}");
    }
}

/// Whether a program is on the search path.
fn found(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0u8; 3];
        group[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, group[0], group[1], group[2]]);
        for index in 0..4 {
            if index <= chunk.len() {
                let six = (bits >> (18 - 6 * index)) & 63;
                text.push(char::from(ALPHABET[six as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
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
    fn encodes_like_everyone_else() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"M"), "TQ==");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"w\0i\0"), "dwBpAA==");
    }
}
