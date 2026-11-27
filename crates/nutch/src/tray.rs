//! The notification area icon. Its menu is `crate::menu`.

use std::cell::Cell;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, LoadImageW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON,
};
use windows::core::{PCWSTR, w};

use crate::system;
use crate::window::WM_APP_TRAY;

/// The message the shell sends when the taskbar is (re)created.
pub fn taskbar_created() -> u32 {
    // SAFETY: a static string.
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        ..Default::default()
    }
}

/// The icon, removed when this value is dropped.
pub struct Icon {
    window: HWND,
    /// Whether the icon shown is the one for a light taskbar.
    light: Cell<bool>,
}

impl Icon {
    /// Swaps the icon if the taskbar theme changed.
    pub fn update_theme(&self) {
        let light = system::taskbar_is_light();
        if light == self.light.replace(light) {
            return;
        }
        let mut data = data(self.window);
        data.uFlags = NIF_ICON;
        // SAFETY: a fully set structure; the icon is a shared resource.
        unsafe {
            data.hIcon = app_icon(icon_id(light));
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    pub fn new(window: HWND) -> Self {
        let icon = Self {
            window,
            light: Cell::new(system::taskbar_is_light()),
        };
        icon.add();
        icon
    }

    /// Adds the icon, again after the taskbar restarts.
    pub fn add(&self) {
        let mut data = data(self.window);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_APP_TRAY;
        for (to, from) in data.szTip.iter_mut().zip("Nutch".encode_utf16()) {
            *to = from;
        }
        // SAFETY: a fully set structure. The icon is a shared resource of this
        // executable, so it needs no cleanup.
        unsafe {
            data.hIcon = app_icon(icon_id(self.light.get()));
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                log::debug!("the notification icon was not added");
            }
        }
    }
}

/// The tray icon resource: the dark pill on a light taskbar, else the white one.
fn icon_id(light: bool) -> u16 {
    if light { 3 } else { 2 }
}

/// An icon resource of this executable (see `nutch.rc`) at the small system
/// size, which follows the DPI; empty if it cannot be loaded.
fn app_icon(id: u16) -> HICON {
    // SAFETY: loads a resource of this module; the handle is shared.
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        LoadImageW(
            Some(module.into()),
            PCWSTR(usize::from(id) as *const u16),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR | LR_SHARED,
        )
        .map(|handle| HICON(handle.0))
        .unwrap_or_default()
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: removes the icon added for our window.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data(self.window)) };
    }
}
