//! Whether anyone can see the island: the session lock and the display state.

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Power::{
    HPOWERNOTIFY, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
use windows::core::Result;

/// Lock and display notifications, delivered to the controller window.
pub struct SessionWatch {
    window: HWND,
    display: HPOWERNOTIFY,
}

impl SessionWatch {
    pub fn new(window: HWND) -> Result<Self> {
        // SAFETY: registers our own window; both are undone in `drop`.
        unsafe {
            WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION)?;
            let display = RegisterPowerSettingNotification(
                HANDLE(window.0),
                &GUID_CONSOLE_DISPLAY_STATE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )?;
            Ok(Self { window, display })
        }
    }
}

impl Drop for SessionWatch {
    fn drop(&mut self) {
        // SAFETY: undoes `new`.
        unsafe {
            if let Err(err) = WTSUnRegisterSessionNotification(self.window) {
                log::warn!("WTSUnRegisterSessionNotification failed: {err}");
            }
            if let Err(err) = UnregisterPowerSettingNotification(self.display) {
                log::warn!("UnregisterPowerSettingNotification failed: {err}");
            }
        }
    }
}
