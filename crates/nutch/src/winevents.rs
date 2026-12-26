//! System-wide window events, delivered on the UI thread as controller
//! messages. Location and name changes are only watched in the foreground
//! process, so that nothing else wakes the app.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CLOAKED, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GA_ROOT, GetAncestor,
    GetForegroundWindow, GetWindowThreadProcessId, OBJID_WINDOW, PostMessageW,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

use crate::window::{WM_APP_WIN_EVENT, WM_APP_WINDOWS};

/// What `WM_APP_WIN_EVENT` carries in `wparam`.
pub const FOREGROUND: usize = 0;
pub const MOVED: usize = 1;
pub const RENAMED: usize = 2;
pub const FOCUSED: usize = 3;

static TARGET: AtomicIsize = AtomicIsize::new(0);

pub struct WinEvents {
    global: Vec<HWINEVENTHOOK>,
    process: Vec<HWINEVENTHOOK>,
}

impl WinEvents {
    pub fn new(controller: HWND) -> Self {
        TARGET.store(controller.0 as isize, Ordering::Relaxed);
        let global = [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND]
            .into_iter()
            .filter_map(|event| hook(event, 0))
            .collect();
        let mut events = Self {
            global,
            process: Vec::new(),
        };
        events.follow_foreground();
        events
    }

    /// Moves the per-process hooks to the process that is now in front.
    pub fn follow_foreground(&mut self) {
        unhook(&mut self.process);
        let mut process = 0;
        // SAFETY: a valid out pointer; the handle may be null, which yields 0.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
        if process == 0 {
            return;
        }
        self.process = [
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_NAMECHANGE,
            EVENT_OBJECT_FOCUS,
        ]
        .into_iter()
        .filter_map(|event| hook(event, process))
        .collect();
    }
}

impl Drop for WinEvents {
    fn drop(&mut self) {
        unhook(&mut self.process);
        unhook(&mut self.global);
        TARGET.store(0, Ordering::Relaxed);
    }
}

fn hook(event: u32, process: u32) -> Option<HWINEVENTHOOK> {
    hook_range(event, event, process, callback)
}

type Callback = unsafe extern "system" fn(HWINEVENTHOOK, u32, HWND, i32, i32, u32, u32);

fn hook_range(first: u32, last: u32, process: u32, call: Callback) -> Option<HWINEVENTHOOK> {
    // SAFETY: the callback is a static function; out-of-context events arrive
    // on this thread's message loop.
    let hook = unsafe {
        SetWinEventHook(
            first,
            last,
            None,
            Some(call),
            process,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_invalid() {
        log::warn!("SetWinEventHook {first:#x} failed");
        return None;
    }
    Some(hook)
}

/// Tells the controller, with `WM_APP_WINDOWS`, that top-level windows were
/// shown, hidden or brought forward. Only there while some glass shows a live
/// picture of them.
pub struct WindowWatch {
    hooks: Vec<HWINEVENTHOOK>,
}

/// Whether the message is on its way: a burst of events is one message.
static TOLD: AtomicBool = AtomicBool::new(false);

impl WindowWatch {
    pub fn new() -> Self {
        TOLD.store(false, Ordering::Relaxed);
        let hooks = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ]
        .into_iter()
        .filter_map(|(first, last)| hook_range(first, last, 0, windows_changed))
        .collect();
        Self { hooks }
    }

    /// The message arrived; the next event sends another.
    pub fn heard() {
        TOLD.store(false, Ordering::Relaxed);
    }
}

impl Drop for WindowWatch {
    fn drop(&mut self) {
        unhook(&mut self.hooks);
    }
}

unsafe extern "system" fn windows_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    // SAFETY: a query; null for a window that is gone, which counts.
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if !root.is_invalid() && root != hwnd {
        return;
    }
    let target = TARGET.load(Ordering::Relaxed);
    if target == 0 || TOLD.swap(true, Ordering::Relaxed) {
        return;
    }
    // SAFETY: no parameter is a pointer.
    let sent = unsafe {
        PostMessageW(
            Some(HWND(target as *mut _)),
            WM_APP_WINDOWS,
            WPARAM(0),
            LPARAM(0),
        )
    };
    if sent.is_err() {
        TOLD.store(false, Ordering::Relaxed);
    }
}

fn unhook(hooks: &mut Vec<HWINEVENTHOOK>) {
    for hook in hooks.drain(..) {
        // SAFETY: removes a hook this module installed. Fails if its process
        // is gone, which is fine.
        let _ = unsafe { UnhookWinEvent(hook) };
    }
}

unsafe extern "system" fn callback(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // SAFETY: no preconditions.
    let foreground = unsafe { GetForegroundWindow() };
    let kind = match event {
        EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_MINIMIZEEND => FOREGROUND,
        // Focus moving inside the window in front.
        EVENT_OBJECT_FOCUS => FOCUSED,
        // Only the foreground window itself, not its caret or controls.
        _ if object != OBJID_WINDOW.0 || child != 0 || hwnd != foreground => return,
        EVENT_OBJECT_LOCATIONCHANGE => MOVED,
        EVENT_OBJECT_NAMECHANGE => RENAMED,
        _ => return,
    };
    let target = TARGET.load(Ordering::Relaxed);
    if target == 0 {
        return;
    }
    // SAFETY: neither parameter is a pointer. A lost event is repaired by the
    // next one.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(target as *mut _)),
            WM_APP_WIN_EVENT,
            WPARAM(kind),
            LPARAM(0),
        )
    };
}
