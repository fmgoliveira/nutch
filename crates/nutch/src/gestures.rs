//! Reading the ghost modifier and noticing drags.
//!
//! The keyboard is only ever read, never hooked or consumed. A drag is a left
//! button held after some other window captured the mouse or started moving:
//! while it is held, and only then, the pointer is checked against the islands.

use std::sync::atomic::{AtomicIsize, Ordering};

use nutch_core::config::Modifier;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_MOVESIZESTART, GetClassNameW, GetCursorPos,
    GetSystemMetrics, GetWindowThreadProcessId, PostMessageW, SM_CXDRAG, SM_CYDRAG, SM_SWAPBUTTON,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WindowFromPoint,
};

use crate::window::WM_APP_GESTURE;

fn down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: no preconditions.
    let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
    state < 0
}

pub fn modifier_down(modifier: Modifier) -> bool {
    down(match modifier {
        Modifier::Alt => VK_MENU,
        Modifier::Ctrl => VK_CONTROL,
        Modifier::Shift => VK_SHIFT,
    })
}

/// Whether the primary mouse button is held.
pub fn primary_button_down() -> bool {
    // `GetAsyncKeyState` reads the physical buttons.
    // SAFETY: no preconditions.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    down(if swapped { VK_RBUTTON } else { VK_LBUTTON })
}

/// The pointer in screen pixels.
pub fn cursor() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    // SAFETY: a valid out pointer.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

/// Whether the pointer has moved far enough from a press to be a drag.
pub fn dragged(from: (i32, i32), to: (i32, i32)) -> bool {
    // SAFETY: no preconditions.
    let (x, y) = unsafe {
        (
            GetSystemMetrics(SM_CXDRAG).max(1),
            GetSystemMetrics(SM_CYDRAG).max(1),
        )
    };
    (to.0 - from.0).abs() >= x || (to.1 - from.1).abs() >= y
}

static TARGET: AtomicIsize = AtomicIsize::new(0);

/// Tells the controller when another process starts something that may be a
/// drag, for as long as this value lives.
pub struct DragWatch(Vec<HWINEVENTHOOK>);

impl DragWatch {
    pub fn new(controller: HWND) -> Self {
        TARGET.store(controller.0 as isize, Ordering::Relaxed);
        let hooks = [EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_MOVESIZESTART]
            .into_iter()
            .filter_map(|event| {
                // SAFETY: the callback is a static function; events arrive on
                // this thread's message loop.
                let hook = unsafe {
                    SetWinEventHook(
                        event,
                        event,
                        None,
                        Some(callback),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    )
                };
                (!hook.is_invalid()).then_some(hook)
            })
            .collect();
        Self(hooks)
    }
}

impl Drop for DragWatch {
    fn drop(&mut self) {
        TARGET.store(0, Ordering::Relaxed);
        for hook in self.0.drain(..) {
            // SAFETY: removes a hook this value installed.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

unsafe extern "system" fn callback(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let target = TARGET.load(Ordering::Relaxed);
    if target != 0 && primary_button_down() {
        // SAFETY: neither parameter is a pointer.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(target as *mut _)),
                WM_APP_GESTURE,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
}

/// Whether the window at a point of the screen is a menu, or belongs to
/// `process`.
pub fn on_menu(x: i32, y: i32, process: u32) -> bool {
    // SAFETY: valid out pointer and buffer; a window that has gone answers
    // with nothing.
    unsafe {
        let window = WindowFromPoint(POINT { x, y });
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        let mut class = [0u16; 8];
        let length = GetClassNameW(window, &mut class).max(0) as usize;
        // The class of the system's menus.
        owner == process || class[..length].iter().copied().eq("#32768".encode_utf16())
    }
}
