//! Global hotkeys, and the input watched only while an island is expanded: Esc
//! (as a hotkey, because the island never has focus) and clicks elsewhere.

use std::sync::atomic::{AtomicIsize, Ordering};

use nutch_core::hotkey::Hotkey;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, MSLLHOOKSTRUCT, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN,
};

use crate::window::WM_APP_MOUSE_DOWN;

/// Hotkey ids on the controller. Debug keys use 0 to 3.
pub const OPEN: i32 = 10;
pub const STASH: i32 = 11;
pub const ESCAPE: i32 = 12;
pub const MUTE: i32 = 13;

/// Registers `text` as hotkey `id`, replacing what the id had. A combination
/// that is taken or invalid is logged and left unregistered.
pub fn register(window: HWND, id: i32, text: &str) {
    unregister(window, id);
    if crate::monitors::stage().is_some() {
        return;
    }
    match Hotkey::parse(text) {
        Ok(hotkey) => {
            let mut modifiers = MOD_NOREPEAT;
            for (on, flag) in [
                (hotkey.win, MOD_WIN),
                (hotkey.ctrl, MOD_CONTROL),
                (hotkey.alt, MOD_ALT),
                (hotkey.shift, MOD_SHIFT),
            ] {
                if on {
                    modifiers = HOT_KEY_MODIFIERS(modifiers.0 | flag.0);
                }
            }
            // SAFETY: registers a hotkey for our own window.
            let result =
                unsafe { RegisterHotKey(Some(window), id, modifiers, u32::from(hotkey.key)) };
            if let Err(err) = result {
                log::warn!("hotkey {text} unavailable: {err}");
            }
        }
        Err(err) => log::warn!("{err}"),
    }
}

pub fn unregister(window: HWND, id: i32) {
    // SAFETY: our own window. Fails when the id is not registered, which is
    // fine.
    let _ = unsafe { UnregisterHotKey(Some(window), id) };
}

/// The window that mouse-down positions are posted to; 0 while not watching.
static TARGET: AtomicIsize = AtomicIsize::new(0);

/// Esc and outside clicks, for as long as this value lives.
pub struct ExpandedInput {
    window: HWND,
    hook: Option<HHOOK>,
}

impl ExpandedInput {
    pub fn new(window: HWND) -> Self {
        // On a debug stage the keys and the mouse are somebody else's.
        if crate::monitors::stage().is_some() {
            return Self { window, hook: None };
        }
        // SAFETY: registers a hotkey for our own window.
        let escape =
            unsafe { RegisterHotKey(Some(window), ESCAPE, MOD_NOREPEAT, u32::from(VK_ESCAPE.0)) };
        if let Err(err) = escape {
            log::warn!("Esc unavailable: {err}");
        }
        TARGET.store(window.0 as isize, Ordering::Relaxed);
        // SAFETY: the procedure is a static function; the hook is removed in
        // `drop`.
        let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) }
            .inspect_err(|err| log::warn!("cannot watch for outside clicks: {err}"))
            .ok();
        log::debug!("expanded input on");
        Self { window, hook }
    }
}

impl Drop for ExpandedInput {
    fn drop(&mut self) {
        unregister(self.window, ESCAPE);
        TARGET.store(0, Ordering::Relaxed);
        if let Some(hook) = self.hook.take() {
            // SAFETY: removes the hook this value installed.
            if let Err(err) = unsafe { UnhookWindowsHookEx(hook) } {
                log::warn!("UnhookWindowsHookEx failed: {err}");
            }
        }
        log::debug!("expanded input off");
    }
}

/// Only reports where a button went down; the event always goes on.
unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let message = wparam.0 as u32;
    let target = TARGET.load(Ordering::Relaxed);
    if code >= 0
        && target != 0
        && matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN)
    {
        // SAFETY: for this hook `lparam` points to the event, valid for the call.
        let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        // SAFETY: neither parameter is a pointer. A lost message only means
        // the island stays open.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(target as *mut _)),
                WM_APP_MOUSE_DOWN,
                WPARAM(event.pt.x as isize as usize),
                LPARAM(event.pt.y as isize),
            )
        };
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
