//! The little of Win32 the settings app needs.

use std::time::Instant;

use eframe::CreationContext;
use nutch_core::tokens::Rgb;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, HWND, LPARAM, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmExtendFrameIntoClientArea, DwmGetColorizationColor, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, MONITORINFOF_PRIMARY, PostMessageW, SW_RESTORE,
    SetForegroundWindow, ShowWindow, WM_APP,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("Nutch");

/// `WM_APP_LINK_PHONE` of the island.
const LINK_PHONE: u32 = WM_APP + 13;

/// Asks the island to link a phone. `false` if it is not running.
pub fn link_phone() -> bool {
    // SAFETY: static strings; the island may take the foreground, so that its
    // view can be typed into.
    unsafe {
        FindWindowW(w!("NutchController"), None)
            .and_then(|window| PostMessageW(Some(window), LINK_PHONE, WPARAM(0), LPARAM(0)))
            .is_ok()
    }
}

/// Held while this process is the settings window.
pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: closes the handle this value owns.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// `None` if the window is already open, which is then brought forward.
pub fn claim_instance(title: &str) -> Option<Instance> {
    // SAFETY: static and owned strings; the handle is owned by the result.
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\NutchSettings")).ok()?;
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(Instance(mutex));
        }
        let _ = CloseHandle(mutex);
        if let Ok(window) = FindWindowW(None, &HSTRING::from(title)) {
            let _ = ShowWindow(window, SW_RESTORE);
            let _ = SetForegroundWindow(window);
        }
    }
    None
}

/// Acrylic, the blur the island sits on, behind a dark window.
pub fn apply_backdrop(context: &CreationContext) {
    let Ok(handle) = context.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let window = HWND(handle.hwnd.get() as *mut _);
    let dark = BOOL::from(true);
    let backdrop = DWMSBT_TRANSIENTWINDOW;
    let margins = windows::Win32::UI::Controls::MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    // SAFETY: our own window; each attribute is passed with its size.
    unsafe {
        let results = [
            DwmSetWindowAttribute(
                window,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of_val(&dark) as u32,
            ),
            DwmExtendFrameIntoClientArea(window, &margins),
            DwmSetWindowAttribute(
                window,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw const backdrop).cast(),
                size_of_val(&backdrop) as u32,
            ),
        ];
        for err in results.into_iter().filter_map(Result::err) {
            log::warn!("backdrop: {err}");
        }
    }
}

/// The Windows accent color.
pub fn accent() -> Option<Rgb> {
    let mut color = 0;
    let mut opaque = BOOL::default();
    // SAFETY: valid out pointers.
    unsafe { DwmGetColorizationColor(&mut color, &mut opaque) }.ok()?;
    Some(Rgb(color & 0x00FF_FFFF))
}

pub fn windows_key_down() -> bool {
    [VK_LWIN, VK_RWIN].into_iter().any(|key| {
        // SAFETY: no preconditions.
        let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
        state < 0
    })
}

/// Whether Nutch is set to start with Windows.
pub fn autostart() -> bool {
    // SAFETY: only asks whether the value exists.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

/// Adds or removes the `Run` entry for the island next to this executable.
pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let status = if on {
        let island = std::env::current_exe()?.with_file_name("nutch.exe");
        if !island.exists() {
            return Err(std::io::Error::other("nutch.exe is not next to this app"));
        }
        let command: Vec<u16> = format!("\"{}\"", island.display())
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: the data is a terminated string, passed with its size in
        // bytes.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
        }
    } else {
        // SAFETY: static strings.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) }
    };
    status.ok().map_err(std::io::Error::other)
}

pub struct Monitor {
    pub device: String,
    pub primary: bool,
    pub width: i32,
    pub height: i32,
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _dc: HDC,
        _clip: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        // SAFETY: `data` is the vector passed below.
        let monitors = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `info` has its size set.
        if unsafe { GetMonitorInfoW(handle, (&raw mut info).cast()) }.as_bool() {
            let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(0);
            let r = info.monitorInfo.rcMonitor;
            monitors.push(Monitor {
                device: String::from_utf16_lossy(&info.szDevice[..end]),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                width: r.right - r.left,
                height: r.bottom - r.top,
            });
        }
        true.into()
    }
    let mut found: Vec<Monitor> = Vec::new();
    // SAFETY: `collect` only runs during this call, while `found` is alive.
    let ok =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut found as isize)) };
    if !ok.as_bool() {
        log::warn!("EnumDisplayMonitors failed");
    }
    found
}

#[derive(Clone, Copy)]
pub struct Usage {
    pub private_bytes: usize,
    /// Of all cores, since the previous sample.
    pub cpu_percent: Option<f32>,
}

/// Reads the island process, remembering the last CPU time.
#[derive(Default)]
pub struct Sampler {
    previous: Option<(u32, u64, Instant)>,
}

fn ticks(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

impl Sampler {
    pub fn sample(&mut self) -> Option<Usage> {
        // SAFETY: valid out pointers; the process handle is closed before
        // returning.
        unsafe {
            let window = FindWindowW(w!("NutchController"), None).ok()?;
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
            let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            memory.cb = size;
            let memory_read = GetProcessMemoryInfo(
                handle,
                (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            );
            let (mut created, mut exited) = (FILETIME::default(), FILETIME::default());
            let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
            let times_read =
                GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user);
            let _ = CloseHandle(handle);
            memory_read.ok()?;
            times_read.ok()?;

            let busy = ticks(kernel) + ticks(user);
            let now = Instant::now();
            let cores = std::thread::available_parallelism().map_or(1, usize::from) as f32;
            let cpu_percent = self.previous.and_then(|(previous_process, before, at)| {
                // 100 ns units per second.
                let elapsed = now.duration_since(at).as_secs_f32() * 1.0e7;
                (previous_process == process && elapsed > 0.0)
                    .then(|| busy.saturating_sub(before) as f32 / elapsed / cores * 100.0)
            });
            self.previous = Some((process, busy, now));
            Some(Usage {
                private_bytes: memory.PrivateUsage,
                cpu_percent,
            })
        }
    }
}
