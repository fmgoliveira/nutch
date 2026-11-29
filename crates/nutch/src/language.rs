//! The keyboard layout of the window in front. Read when the foreground or the
//! focus changes, when the shell reports a language switch and after a switch
//! key is released (see `keys`); never polled.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use nutch_core::store::{Language, Layout};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, LOCALE_SISO3166CTRYNAME,
    LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
    WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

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
        keyboard: keyboard(layout),
    }
}

/// The keyboard's name, as `Keyboard Layouts` in the registry has it ("United
/// Kingdom", "United States-International"). Cached per layout, since the
/// layout is read on many window events. Empty if not found.
fn keyboard(layout: HKL) -> String {
    static NAMES: OnceLock<Mutex<HashMap<isize, String>>> = OnceLock::new();
    let names = NAMES.get_or_init(Mutex::default);
    if let Some(name) = names
        .lock()
        .ok()
        .and_then(|names| names.get(&(layout.0 as isize)).cloned())
    {
        return name;
    }
    let name = keyboard_id(layout)
        .and_then(|id| registry_text(&format!(r"{KEYBOARD_LAYOUTS}\{id}"), w!("Layout Text")))
        .unwrap_or_default();
    if let Ok(mut names) = names.lock() {
        names.insert(layout.0 as isize, name.clone());
    }
    name
}

const KEYBOARD_LAYOUTS: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";

/// The keyboard layout's registry id (KLID), such as `00000809`. The high
/// word of a layout handle is the keyboard: a KLID itself, or `Fxxx` for a
/// variant whose "Layout Id" is `xxx` (`F001` is US-International's).
fn keyboard_id(layout: HKL) -> Option<String> {
    let handle = layout.0 as usize;
    let language = handle & 0xFFFF;
    let keyboard = (handle >> 16) & 0xFFFF;
    if keyboard & 0xF000 != 0xF000 {
        let keyboard = if keyboard == 0 { language } else { keyboard };
        return Some(format!("{keyboard:08X}"));
    }
    let wanted = format!("{:04x}", keyboard & 0x0FFF);
    // SAFETY: the key is opened read-only and closed by `Key`'s drop.
    unsafe {
        let mut root = HKEY::default();
        let path = HSTRING::from(KEYBOARD_LAYOUTS);
        RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, None, KEY_READ, &mut root)
            .ok()
            .ok()?;
        let root = Key(root);
        for index in 0.. {
            let mut name = [0u16; 16];
            let mut length = name.len() as u32;
            if RegEnumKeyExW(
                root.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut length,
                None,
                None,
                None,
                None,
            )
            .is_err()
            {
                return None;
            }
            let id = String::from_utf16_lossy(&name[..length as usize]);
            let value = registry_text(&format!(r"{KEYBOARD_LAYOUTS}\{id}"), w!("Layout Id"));
            if value.is_some_and(|value| value.eq_ignore_ascii_case(&wanted)) {
                return Some(id);
            }
        }
    }
    None
}

/// Closes a registry key when dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key is open and ours.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// A string value under `HKEY_LOCAL_MACHINE`.
fn registry_text(path: &str, value: PCWSTR) -> Option<String> {
    let path = HSTRING::from(path);
    let mut buffer = [0u16; 256];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the buffer and its size in bytes match, and the type is
    // restricted to strings.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &path,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.ok().ok()?;
    let length = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buffer[..length]))
}

/// Asks the window in front to switch to `layout`.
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
