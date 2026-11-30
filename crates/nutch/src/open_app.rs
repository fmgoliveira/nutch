//! Brings up the app a media session belongs to: its window if it has one, else
//! the shell starts it, which also restores a player sitting in the tray.
//!
//! The session only gives an application user model id: sometimes the
//! executable's name (`Spotify.exe`, `MSEdge`), sometimes a packaged app's id,
//! sometimes one the shell alone can resolve (browsers' own).

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, SC_MINIMIZE, SW_RESTORE,
    SetForegroundWindow, ShowWindow, WM_CLOSE, WM_SYSCOMMAND, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PWSTR};

use crate::foreground::path_of;
use crate::system;

/// Shows the app `id` stands for.
pub fn open(id: &str) {
    match window_of(id) {
        Some(window) => bring(window),
        None => system::open(&format!("shell:AppsFolder\\{id}")),
    }
}

/// Brings up the window of the first of `processes` that has one, nearest
/// first: the terminal or editor a Claude Code session runs in. Nothing happens
/// when none has.
pub fn raise(processes: &[u32]) {
    let mut windows: Vec<(u32, HWND)> = Vec::new();
    // SAFETY: the callback only uses the context during this call.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    let window = processes.iter().find_map(|process| {
        windows
            .iter()
            .find(|(owner, _)| owner == process)
            .map(|(_, window)| *window)
    });
    match window {
        Some(window) => bring(window),
        None => log::debug!("no window to bring up"),
    }
}

unsafe extern "system" fn collect(window: HWND, context: LPARAM) -> BOOL {
    // SAFETY: the context is the list `raise` is waiting on.
    let windows = unsafe { &mut *(context.0 as *mut Vec<(u32, HWND)>) };
    if is_main(window) {
        let mut process = 0;
        // SAFETY: a valid out pointer.
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        windows.push((process, window));
    }
    true.into()
}

/// Brings up one window by its handle (the Apps view).
pub fn bring_window(handle: isize) {
    bring(HWND(handle as *mut _));
}

/// Asks a window to close, as its close button would; the app may still ask
/// to save first.
pub fn close_window(handle: isize) {
    // SAFETY: any window handle is accepted; a gone window fails harmlessly.
    if unsafe { PostMessageW(Some(HWND(handle as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) }
        .is_err()
    {
        log::debug!("cannot ask a window to close");
    }
}

/// Minimizes a window the way its minimize button would.
pub fn minimize_window(handle: isize) {
    // SAFETY: as in `close_window`.
    let sent = unsafe {
        PostMessageW(
            Some(HWND(handle as *mut _)),
            WM_SYSCOMMAND,
            WPARAM(SC_MINIMIZE as usize),
            LPARAM(0),
        )
    };
    if sent.is_err() {
        log::debug!("cannot minimize a window");
    }
}

/// Restores a window and gives it the foreground. The click that got here
/// lets us pass it on; both calls fail harmlessly if the window has gone.
fn bring(window: HWND) {
    // SAFETY: any window handle is accepted.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        if !SetForegroundWindow(window).as_bool() {
            log::debug!("cannot bring a window forward");
        }
    }
}

/// The executable the shell's app list gives for `id`, if it has one.
fn target_of(id: &str) -> Option<String> {
    let name = HSTRING::from(format!("shell:AppsFolder\\{id}"));
    // SAFETY: a valid name; the returned string is freed after its copy.
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&name, None).ok()?;
        let path = item.GetString(&PKEY_Link_TargetParsingPath).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.filter(|path| !path.is_empty())
    }
}

/// The id Windows gives a packaged app's process.
fn model_id(window: HWND) -> Option<String> {
    // SAFETY: valid out pointers and a buffer with its length; the handle is
    // closed before return.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let mut buffer = [0u16; 256];
        let mut length = buffer.len() as u32;
        let result =
            GetApplicationUserModelId(handle, &mut length, Some(PWSTR(buffer.as_mut_ptr())));
        let _ = CloseHandle(handle);
        result
            .is_ok()
            .then(|| String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)]))
    }
}

/// Whether `window` is one a user would switch to.
fn is_main(window: HWND) -> bool {
    // SAFETY: each call accepts any window handle.
    unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        IsWindowVisible(window).as_bool()
            && cloaked == 0
            && GetWindowTextLengthW(window) > 0
            && GetWindow(window, GW_OWNER).is_err()
            && GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
    }
}

/// Whether the executable at `path` is what `id` names.
fn named(id: &str, path: &str) -> bool {
    let file = path.rsplit('\\').next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    id.eq_ignore_ascii_case(file) || id.eq_ignore_ascii_case(stem)
}

struct Search<'a> {
    id: &'a str,
    target: Option<String>,
    found: Option<HWND>,
}

unsafe extern "system" fn visit(window: HWND, context: LPARAM) -> BOOL {
    // SAFETY: the context is the `Search` that `window_of` is waiting on.
    let search = unsafe { &mut *(context.0 as *mut Search) };
    if !is_main(window) {
        return true.into();
    }
    let path = path_of(window);
    let matches = named(search.id, &path)
        || search
            .target
            .as_ref()
            .is_some_and(|target| target.eq_ignore_ascii_case(&path))
        || model_id(window).is_some_and(|model| model.eq_ignore_ascii_case(search.id));
    if matches {
        search.found = Some(window);
    }
    // The windows come front to back, so the first is the last used.
    (!matches).into()
}

fn window_of(id: &str) -> Option<HWND> {
    let mut search = Search {
        id,
        target: target_of(id),
        found: None,
    };
    // SAFETY: the callback only uses the context during this call.
    // Stopping early reads as an error, which is fine.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_executable_by_name_or_stem() {
        let path = r"C:\Apps\Spotify.exe";
        assert!(named("Spotify.exe", path));
        assert!(named("spotify", path));
        assert!(!named("Chrome", path));
    }
}
