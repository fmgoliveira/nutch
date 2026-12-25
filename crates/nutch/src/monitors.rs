//! The attached monitors and their DPI.

use nutch_core::geometry::Rect;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

#[derive(Clone, Debug)]
pub struct Monitor {
    /// Such as `\.\DISPLAY1`.
    pub device: String,
    pub primary: bool,
    /// The whole monitor, taskbar included.
    pub rect: Rect,
    pub dpi: u32,
}

pub fn enumerate() -> Vec<Monitor> {
    let mut all = attached();
    // A debug build can keep to one rectangle of the screen, to be looked at
    // beside the Nutch in use.
    if let Some(stage) = stage() {
        all.retain(|monitor| monitor.primary);
        for monitor in &mut all {
            monitor.rect = stage;
        }
    }
    all
}

/// `NUTCH_SECOND=x,y,width,height`, in screen pixels; debug builds only.
pub fn stage() -> Option<Rect> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let wanted = std::env::var("NUTCH_SECOND").ok()?;
    let parts: Vec<i32> = wanted
        .split(',')
        .map_while(|part| part.trim().parse().ok())
        .collect();
    let [x, y, width, height] = parts[..] else {
        return None;
    };
    Some(Rect {
        x,
        y,
        width,
        height,
    })
}

fn attached() -> Vec<Monitor> {
    let mut monitors: Vec<Monitor> = Vec::new();
    // SAFETY: `collect` only runs during this call, while `monitors` is alive
    // and not otherwise borrowed.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&raw mut monitors as isize),
        )
    };
    if !ok.as_bool() {
        log::warn!("EnumDisplayMonitors failed");
    }
    monitors
}

unsafe extern "system" fn collect(
    handle: HMONITOR,
    _dc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the vector passed by `enumerate`.
    let monitors = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };

    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` has its size set, as the call requires.
    if !unsafe { GetMonitorInfoW(handle, (&raw mut info).cast()) }.as_bool() {
        log::warn!("GetMonitorInfoW failed");
        return true.into();
    }

    let (mut dpi, mut dpi_y) = (96, 96);
    // SAFETY: both out pointers are valid for the duration of the call.
    if let Err(err) = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) } {
        log::warn!("GetDpiForMonitor failed: {err}");
    }

    let r = info.monitorInfo.rcMonitor;
    let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(0);
    monitors.push(Monitor {
        device: String::from_utf16_lossy(&info.szDevice[..end]),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        rect: Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        },
        dpi,
    });
    true.into()
}
