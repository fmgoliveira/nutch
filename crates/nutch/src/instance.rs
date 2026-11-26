//! One island process per session.

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
use windows::core::w;

use crate::window::WM_APP_SECOND_LAUNCH;

/// Held for as long as this process is the one.
pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: closes the handle this value owns.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// `None` if another Nutch is running, which is then told to open settings.
pub fn claim() -> Option<Instance> {
    // SAFETY: static names; the handle is owned by the returned value.
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\NutchIsland")).ok()?;
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(Instance(mutex));
        }
        let _ = CloseHandle(mutex);
        // The other process may still be starting; then there is no window yet.
        if let Ok(window) = FindWindowW(w!("NutchController"), None) {
            let _ = PostMessageW(Some(window), WM_APP_SECOND_LAUNCH, WPARAM(0), LPARAM(0));
        }
    }
    None
}
