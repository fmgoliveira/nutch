//! Facts about the window in front.

use nutch_core::fullscreen::WindowInfo;
use nutch_core::geometry::Rect;
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowRect, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible,
};
use windows::core::PWSTR;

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
