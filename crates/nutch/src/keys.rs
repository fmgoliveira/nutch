//! Noticing key releases, with raw input. It is read-only: keys are never
//! hooked, consumed or injected, and nothing about them is kept or logged.
//!
//! Windows reports a layout switch made with Win+Space, Alt+Shift or
//! Ctrl+Shift to nobody but the window that changes, so the releases of those
//! modifiers are when the layout is read again.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::RI_KEY_BREAK;
use windows::core::Result;

/// Sends `WM_INPUT` for every key to `window`, also while it is not in front.
pub fn watch(window: HWND) -> Result<()> {
    let keyboard = RAWINPUTDEVICE {
        // Generic desktop controls, keyboard.
        usUsagePage: 0x01,
        usUsage: 0x06,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: window,
    };
    // SAFETY: one fully set structure, with its size.
    unsafe { RegisterRawInputDevices(&[keyboard], size_of::<RAWINPUTDEVICE>() as u32) }
}

/// The key a `WM_INPUT` message says was released, if it says that.
pub fn released(lparam: LPARAM) -> Option<VIRTUAL_KEY> {
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: the buffer is one `RAWINPUT`, which holds any keyboard report.
    let read = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as *mut _),
            RID_INPUT,
            Some((&raw mut input).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || input.header.dwType != RIM_TYPEKEYBOARD.0 {
        return None;
    }
    // SAFETY: the type says the union holds a keyboard report.
    let keyboard = unsafe { input.data.keyboard };
    (u32::from(keyboard.Flags) & RI_KEY_BREAK != 0).then_some(VIRTUAL_KEY(keyboard.VKey))
}

/// Whether releasing `key` can have completed a layout switch.
pub fn may_switch_layout(key: VIRTUAL_KEY) -> bool {
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].contains(&key)
}
