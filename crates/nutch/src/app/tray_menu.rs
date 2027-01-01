//! Closes the menu a tray icon of the island opened once the pointer has left
//! both the island and the menu for `behavior.collapse_delay`, or when the
//! island closes. The mouse is only watched while such a menu may be up.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use nutch_core::island::Event;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, HHOOK, KillTimer,
    MSLLHOOKSTRUCT, PostMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL,
    WM_CANCELMODE, WM_KEYDOWN, WM_KEYUP, WM_MOUSEMOVE,
};

use super::App;
use crate::gestures;
use crate::window::{self, WM_APP_POINTER};

pub const TRAY_MENU_TIMER: usize = 16;

/// The window moves are posted to; 0 while not watching.
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// One move in the queue is enough.
static PENDING: AtomicBool = AtomicBool::new(false);

pub struct Watch {
    controller: HWND,
    island: usize,
    hook: Option<HHOOK>,
    /// A menu has shown, so that none left means it is gone.
    seen: bool,
    /// The countdown to closing runs.
    leaving: bool,
}

impl Watch {
    fn new(controller: HWND, island: usize) -> Self {
        TARGET.store(controller.0 as isize, Ordering::Relaxed);
        PENDING.store(false, Ordering::Relaxed);
        // On a debug stage the mouse is somebody else's.
        let hook = if crate::monitors::stage().is_some() {
            None
        } else {
            // SAFETY: the procedure is a static function; the hook is removed
            // in `drop`.
            unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(moved), None, 0) }
                .inspect_err(|err| log::warn!("cannot watch the tray menu: {err}"))
                .ok()
        };
        Self {
            controller,
            island,
            hook,
            seen: false,
            leaving: false,
        }
    }

    pub fn island(&self) -> usize {
        self.island
    }

    fn countdown(&mut self, delay_ms: Option<u128>) {
        if delay_ms.is_some() == self.leaving {
            return;
        }
        self.leaving = delay_ms.is_some();
        // SAFETY: a timer on our own window.
        unsafe {
            match delay_ms {
                Some(delay) => {
                    let delay = delay.clamp(1, u32::MAX.into()) as u32;
                    if SetTimer(Some(self.controller), TRAY_MENU_TIMER, delay, None) == 0 {
                        log::warn!("SetTimer failed");
                    }
                }
                // Fails when it has fired already, which is fine.
                None => {
                    let _ = KillTimer(Some(self.controller), TRAY_MENU_TIMER);
                }
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.countdown(None);
        TARGET.store(0, Ordering::Relaxed);
        if let Some(hook) = self.hook.take() {
            // SAFETY: removes the hook this value installed.
            if let Err(err) = unsafe { UnhookWindowsHookEx(hook) } {
                log::warn!("UnhookWindowsHookEx failed: {err}");
            }
        }
    }
}

unsafe extern "system" fn moved(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let target = TARGET.load(Ordering::Relaxed);
    if code >= 0
        && target != 0
        && wparam.0 as u32 == WM_MOUSEMOVE
        && !PENDING.swap(true, Ordering::Relaxed)
    {
        // SAFETY: for this hook `lparam` points to the event, valid for the call.
        let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        // SAFETY: neither parameter is a pointer.
        let posted = unsafe {
            PostMessageW(
                Some(HWND(target as *mut _)),
                WM_APP_POINTER,
                WPARAM(event.pt.x as isize as usize),
                LPARAM(event.pt.y as isize),
            )
        };
        if posted.is_err() {
            PENDING.store(false, Ordering::Relaxed);
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Asks the program of a menu to put it away. The program itself is left alone.
fn dismiss(menu: HWND) {
    // SAFETY: valid out structure; the messages carry numbers only, and a
    // window that has gone makes them fail harmlessly.
    unsafe {
        let thread = GetWindowThreadProcessId(menu, None);
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let owner = GetGUIThreadInfo(thread, &mut info)
            .ok()
            .map(|()| info.hwndMenuOwner)
            .filter(|owner| !owner.is_invalid());
        let sent = match owner {
            // A system menu: its owner ends it, submenus and all.
            Some(owner) if window::class_of(menu) == "#32768" => {
                PostMessageW(Some(owner), WM_CANCELMODE, WPARAM(0), LPARAM(0))
            }
            // A menu drawn by the program: Esc, to that window only.
            _ => {
                let key = WPARAM(usize::from(VK_ESCAPE.0));
                PostMessageW(Some(menu), WM_KEYDOWN, key, LPARAM(0))
                    .and_then(|()| PostMessageW(Some(menu), WM_KEYUP, key, LPARAM(0)))
            }
        };
        if let Err(err) = sent {
            // Such as one of a program that runs elevated.
            log::debug!("tray menu stays: {err}");
        }
    }
}

impl App {
    /// A tray icon was right-clicked on `island`.
    pub(super) fn watch_tray_menu(&mut self, island: usize) {
        self.tray_menu = None;
        self.tray_menu = Some(Watch::new(self.controller.hwnd(), island));
    }

    /// The pointer moved while a tray menu may be up.
    pub(super) fn tray_menu_pointer(&mut self, x: i32, y: i32) {
        PENDING.store(false, Ordering::Relaxed);
        let Some(watch) = &mut self.tray_menu else {
            return;
        };
        let menus = window::menus();
        if menus.is_empty() && watch.seen {
            self.tray_menu = None;
            return;
        }
        watch.seen |= !menus.is_empty();
        let near = self
            .islands
            .get(watch.island)
            .is_some_and(|w| w.contains(x, y))
            || menus.iter().any(|&menu| window::covers(menu, x, y));
        let delay = self.config.behavior.collapse_delay.as_millis();
        watch.countdown((!near).then(|| delay.into()));
    }

    /// Puts the menu away, and lets the island it held close as usual.
    pub(super) fn close_tray_menu(&mut self) {
        if self.tray_menu.take().is_none() {
            return;
        }
        let menus = window::menus();
        self.close_menu();
        for menu in menus {
            // Nutch's own are closed above.
            if window::class_of(menu) != "NutchMenu" {
                dismiss(menu);
            }
        }
        if let Some(pin) = self.pinned.take_if(|pin| pin.menu_of.is_some()) {
            let over = gestures::cursor().is_some_and(|(x, y)| {
                self.islands
                    .get(pin.island)
                    .is_some_and(|w| w.contains(x, y))
            });
            if !over {
                self.event(pin.island, Event::PointerLeave);
            }
        }
    }
}
