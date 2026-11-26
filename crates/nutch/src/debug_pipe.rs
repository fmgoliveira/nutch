//! Debug builds only: `\\.\pipe\nutch-debug` accepts the lines `f1` to `f4`,
//! which act like the debug hotkeys, `open`, which opens every island, `stash`, and `push`, which stands for the
//! pointer reaching the top edge. `tools/perf.ps1 -Animate` uses it.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::windows::io::{FromRawHandle, RawHandle};

use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_HOTKEY};
use windows::core::w;

/// Serves the pipe on its own thread, which sleeps until a client connects.
pub fn serve(controller: HWND) {
    let controller = controller.0 as isize;
    std::thread::spawn(move || {
        while let Some(pipe) = accept() {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                match hotkey_id(&line) {
                    Some(id) => post(controller, id),
                    None => log::warn!("debug pipe: unknown command {line:?}"),
                }
            }
        }
    });
}

/// The hotkey id (see `debug_keys`) a command stands for.
fn hotkey_id(command: &str) -> Option<usize> {
    ["f1", "f2", "f3", "f4", "open", "stash", "push"]
        .iter()
        .position(|name| *name == command.trim())
}

/// Waits for one client.
fn accept() -> Option<File> {
    // SAFETY: the name is static. The handle is given to the returned `File`,
    // which closes it.
    unsafe {
        let handle = CreateNamedPipeW(
            w!("\\\\.\\pipe\\nutch-debug"),
            PIPE_ACCESS_INBOUND,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            256,
            0,
            None,
        );
        if handle.is_invalid() {
            log::warn!("debug pipe: {}", windows::core::Error::from_thread());
            return None;
        }
        let pipe = File::from_raw_handle(handle.0 as RawHandle);
        match ConnectNamedPipe(handle, None) {
            Ok(()) => Some(pipe),
            // The client connected before we started waiting.
            Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => Some(pipe),
            Err(err) => {
                log::warn!("debug pipe: {err}");
                None
            }
        }
    }
}

fn post(controller: isize, id: usize) {
    // SAFETY: neither parameter is a pointer.
    let result = unsafe {
        PostMessageW(
            Some(HWND(controller as *mut _)),
            WM_HOTKEY,
            WPARAM(id),
            LPARAM(0),
        )
    };
    if let Err(err) = result {
        log::warn!("debug pipe: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_commands_to_hotkey_ids() {
        assert_eq!(hotkey_id("f1"), Some(0));
        assert_eq!(hotkey_id("f4\r"), Some(3));
        assert_eq!(hotkey_id("f5"), None);
    }
}
