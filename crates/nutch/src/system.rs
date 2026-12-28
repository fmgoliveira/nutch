//! System state the surface depends on: transparency effects, battery saver and
//! graphics device removal. All of it is event driven.

use nutch_core::config::{Config, ConfigError};
use nutch_core::tokens::{Rgb, Tokens};
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Device4};
use windows::Win32::System::Power::{
    HPOWERNOTIFY, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemServices::GUID_POWER_SAVING_STATUS;
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEONLYONCE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_B,
    VK_LWIN, VK_RETURN,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, w};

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

/// Whether the taskbar is light ("Choose your default Windows mode" for the
/// taskbar and system tray). Dark if unreadable.
pub fn taskbar_is_light() -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the buffer and its size describe one DWORD, and the type is
    // restricted to DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value != 0
}

/// The config's design tokens, with motion reduced if the config or Windows
/// asks for it.
pub fn tokens(config: &Config) -> std::result::Result<Tokens, ConfigError> {
    let mut tokens = config.tokens()?;
    if config.reduces_motion(animations()) {
        tokens.reduce_motion();
    }
    Ok(tokens)
}

/// Whether "Animation effects" is on. On if unreadable.
fn animations() -> bool {
    let mut on = BOOL(1);
    // SAFETY: for this action the system writes one BOOL.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || on.as_bool()
}

/// The Windows accent color, or `None` if it cannot be read.
pub fn accent() -> Option<Rgb> {
    let color = UISettings::new()
        .and_then(|settings| settings.GetColorValue(UIColorType::Accent))
        .inspect_err(|err| log::warn!("no accent color: {err}"))
        .ok()?;
    Some(Rgb(u32::from_be_bytes([0, color.R, color.G, color.B])))
}

/// The day the locale starts its week on, 0 for Monday. Monday if unreadable.
pub fn first_weekday() -> u32 {
    let mut value = [0u16; 2];
    // SAFETY: `LOCALE_RETURN_NUMBER` writes a DWORD, which two UTF-16 units
    // hold; a null name is the user's locale.
    let written = unsafe {
        GetLocaleInfoEx(
            PCWSTR::null(),
            LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER,
            Some(&mut value),
        )
    };
    if written == 0 {
        return 0;
    }
    u32::from(value[0]) | u32::from(value[1]) << 16
}

/// Opens an address such as `ms-settings:network` with the shell.
pub fn open(address: &str) {
    let address = HSTRING::from(address);
    // SAFETY: the strings are valid for the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &address,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        log::warn!("cannot open {address}");
    }
}

/// Runs `identity.ps1` from the install folder, which registers the sparse
/// package (one administrator prompt, to trust its certificate) and starts
/// Nutch again with the identity. A build run from `target` has no script.
pub fn allow_notifications() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("identity.ps1")))
        .filter(|script| script.is_file());
    let Some(script) = script else {
        log::warn!("no identity.ps1 beside nutch.exe: see tools/dev-cert.ps1");
        return;
    };
    let started = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg("-Restart")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(err) = started {
        log::warn!("cannot run {}: {err}", script.display());
    }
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

/// Opens Windows' overflow of notification icons: Win+B puts the focus on its
/// button, and Enter presses it. Only ever in answer to a click.
pub fn open_overflow() {
    let key = |key: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                ..Default::default()
            },
        },
    };
    let focus = [
        key(VK_LWIN, false),
        key(VK_B, false),
        key(VK_B, true),
        key(VK_LWIN, true),
    ];
    let enter = [key(VK_RETURN, false), key(VK_RETURN, true)];
    // SAFETY: complete keyboard inputs, each pressed key released.
    unsafe {
        SendInput(&focus, size_of::<INPUT>() as i32);
    }
    std::thread::spawn(move || {
        // The taskbar takes a moment to take the focus.
        std::thread::sleep(std::time::Duration::from_millis(150));
        // SAFETY: as above.
        unsafe {
            SendInput(&enter, size_of::<INPUT>() as i32);
        }
    });
}

/// Keeps the PC, and with `screen` the display, from going idle while `on`.
/// The request belongs to the calling thread and ends with it, so this is only
/// for the thread that lives as long as Nutch. No power plan is changed.
pub fn keep_awake(on: bool, screen: bool) {
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    let mut state = ES_CONTINUOUS;
    if on {
        state |= ES_SYSTEM_REQUIRED;
        if screen {
            state |= ES_DISPLAY_REQUIRED;
        }
    }
    // SAFETY: takes flags only.
    if unsafe { SetThreadExecutionState(state) }.0 == 0 {
        log::warn!("caffeine: Windows refused the request");
    } else {
        log::info!("caffeine: on={on} screen={}", on && screen);
    }
}

/// Milliseconds since the last key or pointer move.
pub fn idle_ms() -> u64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a structure of the size it says. Both clocks wrap together.
    unsafe {
        if !GetLastInputInfo(&mut last).as_bool() {
            return 0;
        }
        u64::from(GetTickCount().wrapping_sub(last.dwTime))
    }
}

/// Whether Windows says that a fullscreen app or a presentation is on.
pub fn fullscreen() -> bool {
    use windows::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
        SHQueryUserNotificationState,
    };
    let busy = [
        QUNS_BUSY,
        QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    ];
    // SAFETY: no preconditions.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| busy.contains(&state))
}
