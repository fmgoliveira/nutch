//! The keyboard layout of the window in front. Read when the foreground or the
//! focus changes, when the shell reports a language switch and after a switch
//! key is released (see `keys`); never polled.

use nutch_core::store::{Language, Layout};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, LOCALE_SISO3166CTRYNAME,
    LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
    WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::HSTRING;

/// The layout in front and the installed ones.
pub fn read() -> Option<Language> {
    // The window with the focus, which in packaged apps belongs to another
    // thread than the window in front.
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized out structure; the other calls have no preconditions.
    let current = unsafe {
        let window = match GetGUIThreadInfo(0, &mut gui) {
            Ok(()) if !gui.hwndFocus.0.is_null() => gui.hwndFocus,
            _ => GetForegroundWindow(),
        };
        GetKeyboardLayout(GetWindowThreadProcessId(window, None))
    };
    // Console windows do not tell; the last known layout stays.
    if current.0.is_null() {
        return None;
    }
    let layouts: Vec<Layout> = installed().into_iter().map(describe).collect();
    if layouts.is_empty() {
        return None;
    }
    Some(Language {
        current: current.0 as isize,
        layouts,
    })
}

fn installed() -> Vec<HKL> {
    // SAFETY: the first call counts; the second fills a buffer of that size.
    unsafe {
        let count = GetKeyboardLayoutList(None).max(0) as usize;
        let mut layouts = vec![HKL::default(); count];
        let filled = GetKeyboardLayoutList(Some(&mut layouts)).max(0) as usize;
        layouts.truncate(filled);
        layouts
    }
}

fn describe(layout: HKL) -> Layout {
    // The low word of a layout handle is its language.
    let language = layout.0 as usize as u32 & 0xFFFF;
    let mut name = [0u16; 85];
    // SAFETY: the buffer is the documented maximum length of a locale name.
    let length = unsafe { LCIDToLocaleName(language, Some(&mut name), LOCALE_ALLOW_NEUTRAL_NAMES) };
    let locale = HSTRING::from_wide(&name[..(length.max(1) - 1) as usize]);
    let info = |kind| {
        let mut value = [0u16; 128];
        // SAFETY: a valid locale name and out buffer.
        let length = unsafe { GetLocaleInfoEx(&locale, kind, Some(&mut value)) };
        String::from_utf16_lossy(&value[..(length.max(1) - 1) as usize])
    };
    Layout {
        handle: layout.0 as isize,
        code: info(LOCALE_SISO3166CTRYNAME),
        name: info(LOCALE_SLOCALIZEDDISPLAYNAME),
    }
}

/// Asks the window in front to switch to `layout`.
#[allow(dead_code)] // The Controls view uses this.
pub fn switch(layout: isize) {
    // SAFETY: the parameter is a layout handle, not a pointer.
    let result = unsafe {
        PostMessageW(
            Some(GetForegroundWindow()),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout),
        )
    };
    if let Err(err) = result {
        log::warn!("cannot switch the layout: {err}");
    }
}

/// The window in front, to tell a switch from a change of window.
pub fn foreground() -> HWND {
    // SAFETY: no preconditions.
    unsafe { GetForegroundWindow() }
}
