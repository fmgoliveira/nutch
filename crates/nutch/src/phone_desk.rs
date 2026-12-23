//! The island's end of linking a phone from the settings app; see
//! `nutch_core::phone_desk`.

use nutch_core::phone_desk::{Desk, LONGEST, MARK, Order};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA};

/// How long the settings app may take to look at it.
const WAIT_MS: u32 = 300;

/// What a `WM_COPYDATA` with this `lparam` orders.
///
/// # Safety
///
/// `lparam` is that of a `WM_COPYDATA` being handled.
pub unsafe fn read(lparam: LPARAM) -> Option<Order> {
    // SAFETY: the system copied the structure and its data for this call.
    let bytes = unsafe {
        let data = (lparam.0 as *const COPYDATASTRUCT).as_ref()?;
        let size = data.cbData as usize;
        if data.dwData != MARK || data.lpData.is_null() || size > LONGEST {
            return None;
        }
        std::slice::from_raw_parts(data.lpData.cast::<u8>(), size)
    };
    serde_json::from_slice(bytes).ok()
}

/// `false` when that window is gone.
pub fn tell(window: isize, desk: &Desk) -> bool {
    let Ok(bytes) = serde_json::to_vec(desk) else {
        return true;
    };
    let data = COPYDATASTRUCT {
        dwData: MARK,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr().cast_mut().cast(),
    };
    // SAFETY: the structure and the bytes live through the call, which is
    // done once it returns.
    let sent = unsafe {
        SendMessageTimeoutW(
            HWND(window as *mut _),
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&raw const data as isize),
            SMTO_ABORTIFHUNG,
            WAIT_MS,
            None,
        )
    };
    sent.0 != 0
}
