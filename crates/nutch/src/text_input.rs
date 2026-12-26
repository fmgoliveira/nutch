//! The keyboard for a line typed into the island, such as a Wi-Fi password.
//!
//! The island's windows never take the focus, so while a line is typed a small
//! window of its own, off the screen, has it. The characters arrive as
//! `WM_CHAR` on the UI thread; closing hands the focus back.

use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, SetForegroundWindow, WS_EX_TOOLWINDOW,
    WS_POPUP, WS_VISIBLE,
};
use windows::core::{Result, w};

pub struct TextInput {
    window: HWND,
    /// Who had the keyboard before.
    previous: HWND,
}

impl TextInput {
    pub fn new() -> Result<Self> {
        // On a debug stage the keyboard stays where it is.
        let stage = crate::monitors::stage().is_some();
        let style = if stage {
            WS_POPUP
        } else {
            WS_POPUP | WS_VISIBLE
        };
        // SAFETY: a window of a built-in class with static names; it is
        // destroyed on drop. The click that asked for it lets this process
        // take the foreground.
        unsafe {
            let previous = GetForegroundWindow();
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Nutch input"),
                style,
                -32000,
                -32000,
                1,
                1,
                None,
                None,
                None,
                None,
            )?;
            if stage {
                return Ok(Self { window, previous });
            }
            if !SetForegroundWindow(window).as_bool() {
                log::debug!("the input window was not given the foreground");
            }
            let _ = SetFocus(Some(window));
            Ok(Self { window, previous })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.window
    }

    /// Whether some other window has the keyboard now.
    pub fn lost(&self) -> bool {
        if crate::monitors::stage().is_some() {
            return false;
        }
        // SAFETY: no preconditions.
        unsafe { GetForegroundWindow() != self.window }
    }

    /// Closes it and, if it still had the keyboard, hands that back.
    pub fn close(self) {
        if !self.lost() && crate::monitors::stage().is_none() {
            // SAFETY: fails harmlessly if the window has gone since.
            let _ = unsafe { SetForegroundWindow(self.previous) };
        }
    }
}

impl Drop for TextInput {
    fn drop(&mut self) {
        // SAFETY: our own window, destroyed once.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

/// The text on the clipboard, if it holds any.
pub fn clipboard() -> Option<String> {
    // SAFETY: the clipboard is opened and closed here; the data is read only
    // while locked, up to its terminator.
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
            let memory = HGLOBAL(handle.0);
            let start = GlobalLock(memory).cast::<u16>();
            if start.is_null() {
                return None;
            }
            let length = (0..4096).take_while(|&i| *start.add(i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
            let _ = GlobalUnlock(memory);
            Some(text)
        })();
        let _ = CloseClipboard();
        text
    }
}
