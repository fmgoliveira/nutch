//! System state the surface depends on: transparency effects, battery saver and
//! graphics device removal. All of it is event driven.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Device4};
use windows::Win32::System::Power::{
    HPOWERNOTIFY, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemServices::GUID_POWER_SAVING_STATUS;
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEONLYONCE,
};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
use windows::core::{Interface, Result, w};

use crate::window;

/// Whether "Transparency effects" is on. A missing value means on.
pub fn transparency() -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the buffer and its size describe one DWORD, and the type is
    // restricted to DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_err() || value != 0
}

/// Battery saver notifications, delivered to a window as `WM_POWERBROADCAST`.
pub struct PowerWatch(HPOWERNOTIFY);

impl PowerWatch {
    pub fn new(window: HWND) -> Result<Self> {
        // SAFETY: the GUID is static and the handle is a window, as the flag says.
        let handle = unsafe {
            RegisterPowerSettingNotification(
                HANDLE(window.0),
                &GUID_POWER_SAVING_STATUS,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )?
        };
        Ok(Self(handle))
    }
}

impl Drop for PowerWatch {
    fn drop(&mut self) {
        // SAFETY: unregisters the handle this value owns.
        if let Err(err) = unsafe { UnregisterPowerSettingNotification(self.0) } {
            log::warn!("UnregisterPowerSettingNotification failed: {err}");
        }
    }
}

/// Requests a rebuild when the Direct3D device is removed (GPU reset, driver
/// update).
pub struct DeviceWatch {
    device: ID3D11Device4,
    event: HANDLE,
    wait: HANDLE,
    cookie: u32,
}

impl DeviceWatch {
    pub fn new(device: &ID3D11Device, controller: isize) -> Result<Self> {
        let device: ID3D11Device4 = device.cast()?;
        // SAFETY: the event and wait handles are owned by the returned value
        // and released in `drop`. The callback only reads its context as an
        // integer, so it has no lifetime requirement.
        unsafe {
            let event = CreateEventW(None, true, false, None)?;
            let cookie = device.RegisterDeviceRemovedEvent(event).inspect_err(|_| {
                let _ = CloseHandle(event);
            })?;
            let mut watch = Self {
                device,
                event,
                wait: HANDLE::default(),
                cookie,
            };
            RegisterWaitForSingleObject(
                &mut watch.wait,
                event,
                Some(device_removed),
                Some(controller as *const _),
                INFINITE,
                WT_EXECUTEONLYONCE,
            )?;
            Ok(watch)
        }
    }
}

unsafe extern "system" fn device_removed(context: *mut core::ffi::c_void, _timed_out: bool) {
    log::warn!("graphics device removed; rebuilding");
    window::request_rebuild(context as isize);
}

impl Drop for DeviceWatch {
    fn drop(&mut self) {
        // SAFETY: releases what `new` acquired. INVALID_HANDLE_VALUE waits for
        // a running callback before returning.
        unsafe {
            if !self.wait.is_invalid() {
                let _ = UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE));
            }
            self.device.UnregisterDeviceRemoved(self.cookie);
            let _ = CloseHandle(self.event);
        }
    }
}
