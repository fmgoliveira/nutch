//! External monitors over DDC/CI, and which monitor is the internal panel.
//!
//! Every DDC call takes tens of milliseconds and a bad monitor can hang it,
//! so all of this runs on the brightness thread.

use nutch_core::brightness::Range;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DestroyPhysicalMonitors,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, GetMonitorBrightness,
    GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SetMonitorBrightness,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::core::BOOL;

fn name(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/// The monitors of the desktop, each with its device name.
pub fn monitors() -> Vec<(String, HMONITOR)> {
    let mut found: Vec<(String, HMONITOR)> = Vec::new();
    // SAFETY: `collect` gets the vector, which outlives the call.
    let ok =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut found as isize)) };
    if !ok.as_bool() {
        log::warn!("cannot list the monitors");
    }
    found
}

unsafe extern "system" fn collect(
    handle: HMONITOR,
    _dc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the vector passed by `monitors`.
    let found = unsafe { &mut *(data.0 as *mut Vec<(String, HMONITOR)>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` has its size set, as the call requires.
    if unsafe { GetMonitorInfoW(handle, (&raw mut info).cast()) }.as_bool() {
        found.push((name(&info.szDevice), handle));
    }
    true.into()
}

/// The device name of the monitor that is built into the machine, if Windows
/// says one of the outputs in use is.
pub fn panel() -> Option<String> {
    let (mut path_count, mut mode_count) = (0, 0);
    // SAFETY: both counts are valid for the call.
    let sized = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if sized != ERROR_SUCCESS {
        log::debug!("cannot read the display paths: {sized:?}");
        return None;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: the arrays have the lengths the counts say.
    let queried = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if queried != ERROR_SUCCESS {
        log::debug!("cannot read the display paths: {queried:?}");
        return None;
    }
    paths.truncate(path_count as usize);
    let internal = paths.iter().find(|path| {
        [
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
        ]
        .contains(&path.targetInfo.outputTechnology)
    })?;
    let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
    source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
    source.header.adapterId = internal.sourceInfo.adapterId;
    source.header.id = internal.sourceInfo.id;
    // SAFETY: the header names the type and size of the struct around it.
    let asked = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) };
    (asked == 0).then(|| name(&source.viewGdiDeviceName))
}

/// The handles of the monitors behind one screen, closed on drop.
struct Physical(Vec<PHYSICAL_MONITOR>);

impl Physical {
    fn of(monitor: HMONITOR) -> Option<Self> {
        let mut count = 0;
        // SAFETY: the count is valid for the call.
        unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) }.ok()?;
        if count == 0 {
            return None;
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        // SAFETY: the slice has the length asked for above.
        unsafe { GetPhysicalMonitorsFromHMONITOR(monitor, &mut monitors) }.ok()?;
        Some(Self(monitors))
    }
}

impl Drop for Physical {
    fn drop(&mut self) {
        // SAFETY: the handles came from `GetPhysicalMonitorsFromHMONITOR`.
        if let Err(err) = unsafe { DestroyPhysicalMonitors(&self.0) } {
            log::debug!("cannot close a monitor: {err}");
        }
    }
}

/// A DDC message gets lost now and then, so each one has a second chance.
fn twice<T>(mut call: impl FnMut() -> Option<T>) -> Option<T> {
    call().or_else(&mut call)
}

/// The range and present value of a screen, if it answers over DDC/CI.
pub fn read(monitor: HMONITOR) -> Option<(Range, u32)> {
    let physical = Physical::of(monitor)?;
    physical.0.iter().find_map(|one| {
        let handle = one.hPhysicalMonitor;
        twice(|| {
            let (mut min, mut now, mut max) = (0, 0, 0);
            // SAFETY: an open handle and three valid out pointers.
            let ok = unsafe { GetMonitorBrightness(handle, &mut min, &mut now, &mut max) };
            (ok != 0).then_some((min, now, max))
        })
        .and_then(|(min, now, max)| Some((Range::new(min, max)?, now)))
    })
}

/// Writes a value, in the monitor's own range. Returns whether it was taken.
pub fn write(monitor: HMONITOR, value: u32) -> bool {
    let Some(physical) = Physical::of(monitor) else {
        return false;
    };
    let mut taken = false;
    for one in &physical.0 {
        let handle = one.hPhysicalMonitor;
        // SAFETY: an open handle.
        taken |=
            twice(|| (unsafe { SetMonitorBrightness(handle, value) } != 0).then_some(())).is_some();
    }
    taken
}
