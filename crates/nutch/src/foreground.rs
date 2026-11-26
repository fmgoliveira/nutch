//! Facts about the window in front.

use std::collections::HashMap;
use std::sync::Arc;

use nutch_core::fullscreen::WindowInfo;
use nutch_core::geometry::Rect;
use nutch_core::store::{ActiveWindow, Pixels};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};
use windows::core::PWSTR;

use crate::icon;

/// The title, class and executable of the window in front, for the widget.
/// `icons` caches one icon per executable path.
pub fn active(icons: &mut HashMap<String, Option<Arc<Pixels>>>) -> Option<ActiveWindow> {
    // SAFETY: each call accepts any window handle; the buffers are sized by
    // their slices.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() || hwnd == GetShellWindow() {
            return None;
        }
        let mut title = [0u16; 256];
        let length = GetWindowTextW(hwnd, &mut title).max(0) as usize;
        let mut class = [0u16; 64];
        let class_length = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..class_length]);
        if class == "Progman" || class == "WorkerW" || class == "Shell_TrayWnd" {
            return None;
        }
        let path = path_of(hwnd);
        let icon = icons
            .entry(path.clone())
            .or_insert_with(|| icon::of_exe(&path).map(Arc::new))
            .clone();
        Some(ActiveWindow {
            title: String::from_utf16_lossy(&title[..length]),
            exe: path.rsplit('\\').next().unwrap_or_default().to_owned(),
            class,
            handle: hwnd.0 as isize,
            icon,
        })
    }
}

/// The window in front, unless there is none.
pub fn window() -> Option<WindowInfo> {
    // SAFETY: no preconditions.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut info = describe(hwnd)?;
    // SAFETY: no preconditions.
    info.exclusive = unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| {
        state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE
    });
    Some(info)
}

/// A window that is on screen; `None` if it is gone, hidden or minimized.
pub fn describe(hwnd: HWND) -> Option<WindowInfo> {
    // SAFETY: each call accepts any window handle and fails for a stale one;
    // the out pointers are valid.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let mut class = [0u16; 64];
        let length = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        Some(WindowInfo {
            id: hwnd.0 as isize,
            exe: exe_of(hwnd),
            rect: Rect {
                x: r.left,
                y: r.top,
                width: r.right - r.left,
                height: r.bottom - r.top,
            },
            shell: hwnd == GetShellWindow() || class == "Progman" || class == "WorkerW",
            exclusive: false,
        })
    }
}

/// The path of the executable that owns a window; empty if it cannot be read.
pub fn path_of(hwnd: HWND) -> String {
    // SAFETY: valid out pointers; the process handle is closed before return.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return String::new();
        };
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let name = PWSTR(buffer.as_mut_ptr());
        let result = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, name, &mut length);
        let _ = CloseHandle(handle);
        match result {
            Ok(()) => String::from_utf16_lossy(&buffer[..length as usize]),
            Err(_) => String::new(),
        }
    }
}

/// The file name of the executable that owns a window.
pub fn exe_of(hwnd: HWND) -> String {
    let path = path_of(hwnd);
    path.rsplit('\\').next().unwrap_or_default().to_owned()
}
