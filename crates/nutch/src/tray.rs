//! The notification area icon and the menus.
//!
//! Menus run their own message loop, so they are shown while the application
//! is not borrowed.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetSystemMetrics, HICON, IMAGE_ICON,
    LR_DEFAULTCOLOR, LR_SHARED, LoadImageW, MF_CHECKED, MF_SEPARATOR, MF_STRING, PostMessageW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};
use windows::core::{PCWSTR, w};

use crate::system;
use crate::window::WM_APP_TRAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Settings,
    TogglePause,
    Reload,
    OpenConfigFolder,
    OpenLogs,
    Quit,
}

/// Which menu to show.
#[derive(Clone, Copy, Debug)]
pub enum Menu {
    /// From the notification area; `paused` checks its item.
    Tray { paused: bool },
    /// From a right-click on the island.
    Island,
}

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

fn items(menu: Menu) -> Vec<Option<(Command, PCWSTR, bool)>> {
    match menu {
        Menu::Island => vec![Some((Command::Settings, w!("Settings"), false))],
        Menu::Tray { paused } => vec![
            Some((Command::Settings, w!("Settings"), false)),
            Some((Command::TogglePause, w!("Pause"), paused)),
            Some((Command::Reload, w!("Reload config"), false)),
            Some((Command::OpenConfigFolder, w!("Open config folder"), false)),
            Some((Command::OpenLogs, w!("Open logs"), false)),
            None,
            Some((Command::Quit, w!("Quit"), false)),
        ],
    }
}

/// Shows a menu at the pointer and waits for the choice.
pub fn show(window: HWND, menu: Menu) -> Option<Command> {
    let items = items(menu);
    // SAFETY: the menu is destroyed before returning; the strings are static.
    unsafe {
        let popup = CreatePopupMenu().ok()?;
        for (index, item) in items.iter().enumerate() {
            let result = match item {
                Some((_, label, checked)) => {
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    // Ids start at 1; 0 means nothing was chosen.
                    AppendMenuW(popup, flags, index + 1, *label)
                }
                None => AppendMenuW(popup, MF_SEPARATOR, 0, None),
            };
            if let Err(err) = result {
                log::warn!("menu: {err}");
            }
        }
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        // Without these two calls the menu does not close on an outside click.
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            window,
            None,
        );
        let _ = PostMessageW(
            Some(window),
            WM_NULL,
            Default::default(),
            Default::default(),
        );
        let _ = DestroyMenu(popup);
        let index = usize::try_from(chosen.0).ok()?.checked_sub(1)?;
        items
            .get(index)
            .copied()
            .flatten()
            .map(|(command, ..)| command)
    }
}
