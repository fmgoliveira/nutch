//! The tray hook (D27): Windows loads this into Explorer, where it copies what
//! applications tell the notification area to Nutch.
//!
//! It runs inside Explorer, so it does as little as can be: it looks at the
//! messages sent to the taskbar, and passes a copy of the tray ones to Nutch's
//! window, waiting a moment at most. It keeps nothing, allocates nothing,
//! cannot panic, and changes no window. Windows removes the hook, and with it
//! this library, when Nutch unhooks or exits however it exits.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CWPSTRUCT, CallNextHookEx, FindWindowW, GetClassNameW, HC_ACTION, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW, WM_COPYDATA,
};
use windows::core::w;

/// What marks the copy as coming from here; Nutch checks it.
pub const MARK: usize = 0x4E54_5259;
/// The `dwData` of a `Shell_NotifyIcon` message.
const TRAY_DATA: usize = 1;
/// Far more than the largest such message.
const LARGEST: u32 = 4096;
/// Explorer waits no longer than this for Nutch.
const PATIENCE_MS: u32 = 100;

/// Whether `window` is a taskbar.
fn is_taskbar(window: HWND) -> bool {
    let mut name = [0u16; 16];
    // SAFETY: a buffer with its length.
    let length = unsafe { GetClassNameW(window, &mut name) };
    let expected = "Shell_TrayWnd".encode_utf16();
    usize::try_from(length)
        .ok()
        .and_then(|length| name.get(..length))
        .is_some_and(|name| name.iter().copied().eq(expected))
}

fn forward(data: &COPYDATASTRUCT) {
    // SAFETY: the name is static. The copy points at the sender's data, which
    // is valid for as long as this message is being handled, and the call
    // returns before that.
    unsafe {
        let Ok(host) = FindWindowW(w!("NutchTrayHost"), None) else {
            return;
        };
        let copy = COPYDATASTRUCT {
            dwData: MARK,
            cbData: data.cbData,
            lpData: data.lpData,
        };
        SendMessageTimeoutW(
            host,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&raw const copy) as isize),
            SMTO_BLOCK | SMTO_ABORTIFHUNG,
            PATIENCE_MS,
            None,
        );
    }
}

/// A `WH_CALLWNDPROC` hook on the taskbar's thread.
///
/// # Safety
/// Only Windows may call it, as such a hook.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn nutch_tray_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this hook `lparam` points at a CWPSTRUCT, and a
        // WM_COPYDATA message at a COPYDATASTRUCT.
        unsafe {
            if let Some(message) = (lparam.0 as *const CWPSTRUCT).as_ref()
                && message.message == WM_COPYDATA
                && let Some(data) = (message.lParam.0 as *const COPYDATASTRUCT).as_ref()
                && data.dwData == TRAY_DATA
                && !data.lpData.is_null()
                && data.cbData <= LARGEST
                && is_taskbar(message.hwnd)
            {
                forward(data);
            }
        }
    }
    // SAFETY: passes the hook chain on, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
