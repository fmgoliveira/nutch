//! The Win32 windows: one island window per monitor and one hidden controller
//! window that hears about display changes.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use nutch_core::geometry::Rect;
use nutch_core::self_update::CHECK_MESSAGE;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::POWERBROADCAST_SETTING;
use windows::Win32::System::SystemServices::{
    GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, GWL_EXSTYLE, GWLP_USERDATA,
    GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId,
    HWND_TOPMOST, IDC_ARROW, IsWindowVisible, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE,
    PBT_POWERSETTINGCHANGE, PostMessageW, RegisterClassW, RegisterShellHookWindow,
    RegisterWindowMessageW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_COPYDATA, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_MOUSEACTIVATE, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETTINGCHANGE,
    WM_TIMECHANGE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, w};

const ISLAND_CLASS: PCWSTR = w!("NutchIsland");
const HIT_CLASS: PCWSTR = w!("NutchHit");
const CONTROLLER_CLASS: PCWSTR = w!("NutchController");
const MENU_CLASS: PCWSTR = w!("NutchMenu");

/// Posted to the controller by an island window whose DPI changed.
const WM_APP_DISPLAYS_CHANGED: u32 = WM_APP;
/// Posted to the controller; `wparam` is 1 while battery saver is on.
pub const WM_APP_BATTERY_SAVER: u32 = WM_APP + 1;
/// Posted to the controller when a system setting may have changed.
pub const WM_APP_SETTINGS_CHANGED: u32 = WM_APP + 2;
/// Posted to the controller; `wparam` is a [`SessionEvent`].
pub const WM_APP_SESSION: u32 = WM_APP + 3;

/// Posted by the mouse hook: a button went down at screen position
/// (`wparam`, `lparam`).
pub const WM_APP_MOUSE_DOWN: u32 = WM_APP + 4;

/// Posted by the window event hooks; see `winevents`.
pub const WM_APP_WIN_EVENT: u32 = WM_APP + 5;

/// Posted when another process may have started a drag; see `gestures`.
pub const WM_APP_GESTURE: u32 = WM_APP + 6;

/// Posted when the shell reports a keyboard language switch.
pub const WM_APP_LANGUAGE: u32 = WM_APP + 7;

/// `HSHELL_LANGUAGE` of the shell hook.
const HSHELL_LANGUAGE: usize = 8;

/// Queued when the icon asks for its menu.
pub const WM_APP_TRAY_MENU: u32 = WM_APP + 11;
/// Sent by the notification icon.
pub const WM_APP_TRAY: u32 = WM_APP + 8;
/// Posted by a second launch, which then exits.
pub const WM_APP_SECOND_LAUNCH: u32 = WM_APP + 9;
/// Posted to the controller when the taskbar was recreated.
pub const WM_APP_TASKBAR: u32 = WM_APP + 10;

/// Posted to the controller when the menu window in `wparam` lost the
/// keyboard or was told to close.
pub const WM_APP_MENU_CLOSE: u32 = WM_APP + 12;
/// Posted to itself by the controller: look for a new Nutch now.
pub const WM_APP_UPDATE_CHECK: u32 = WM_APP + 14;
/// Posted to the controller with the screen position of the pointer, while a
/// tray menu is watched.
pub const WM_APP_POINTER: u32 = WM_APP + 15;

/// What `WM_APP_SESSION` reports.
pub mod session_event {
    pub const LOCKED: usize = 0;
    pub const UNLOCKED: usize = 1;
    pub const DISPLAY_OFF: usize = 2;
    pub const DISPLAY_ON: usize = 3;
}

/// `WM_WTSSESSION_CHANGE` and its lock and unlock codes.
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;

/// Controller timer that collapses a burst of display messages into one rebuild.
pub const REBUILD_TIMER: usize = 1;
const REBUILD_DELAY_MS: u32 = 250;

pub fn register_classes() -> Result<()> {
    // SAFETY: the class structures only reference static strings and the
    // window procedures below.
    unsafe {
        let instance = instance()?;
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        // The hit window is painted black and shown at 1/255 opacity.
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        for (name, proc, background) in [
            (
                ISLAND_CLASS,
                island_proc as unsafe extern "system" fn(_, _, _, _) -> _,
                HBRUSH::default(),
            ),
            (HIT_CLASS, island_proc, black),
            (CONTROLLER_CLASS, controller_proc, HBRUSH::default()),
            (MENU_CLASS, menu_proc, HBRUSH::default()),
        ] {
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                hCursor: cursor,
                hbrBackground: background,
                lpszClassName: name,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(windows::core::Error::from_thread());
            }
        }
    }
    Ok(())
}

fn instance() -> Result<HINSTANCE> {
    // SAFETY: asks for the module of the running executable.
    Ok(unsafe { GetModuleHandleW(None)? }.into())
}

/// An owned window, destroyed on drop.
pub struct Window(HWND);

impl Window {
    /// The hidden top-level window that owns the rebuild timer. It is not a
    /// message-only window because those do not receive `WM_DISPLAYCHANGE`.
    pub fn controller() -> Result<Self> {
        let empty = Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        create(
            CONTROLLER_CLASS,
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            empty,
            None,
        )
    }

    /// A hidden, click-through island window; call [`Window::show`] once its
    /// content exists. It is owned by `hit`, which keeps it just above the hit
    /// window in the z-order. Drop it before `hit`.
    pub fn island(rect: Rect, controller: &Window, hit: &Window) -> Result<Self> {
        let window = create(
            ISLAND_CLASS,
            WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT,
            rect,
            Some(hit.0),
        )?;
        window.remember(controller);
        Ok(window)
    }

    /// The window that catches the mouse for an island; see `input`.
    pub fn hit(rect: Rect, controller: &Window) -> Result<Self> {
        let window = create(
            HIT_CLASS,
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            rect,
            None,
        )?;
        window.remember(controller);
        Ok(window)
    }

    /// The popup menu's window, which takes the keyboard; see `menu`.
    pub fn menu(rect: Rect, controller: &Window) -> Result<Self> {
        let window = create(
            MENU_CLASS,
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            None,
        )?;
        window.remember(controller);
        Ok(window)
    }

    fn remember(&self, controller: &Window) {
        // SAFETY: stores an integer in our own window.
        unsafe { SetWindowLongPtrW(self.0, GWLP_USERDATA, controller.0.0 as isize) };
    }

    pub fn hwnd(&self) -> HWND {
        self.0
    }

    /// Lets `Compositor::CreateHostBackdropBrush` see what is behind us.
    pub fn enable_host_backdrop(&self) -> Result<()> {
        let enabled = BOOL::from(true);
        // SAFETY: the attribute takes a BOOL, passed with its size.
        unsafe {
            DwmSetWindowAttribute(
                self.0,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const enabled).cast(),
                size_of::<BOOL>() as u32,
            )
        }
    }

    /// The one-pixel window along the top edge of a monitor that notices the
    /// pointer while the island is out of the way. Shown with `show`, hidden by
    /// dropping it.
    pub fn edge(rect: Rect) -> Result<Self> {
        let window = create(
            HIT_CLASS,
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            rect,
            None,
        )?;
        // SAFETY: our own layered window; 1/255 is invisible but catches the
        // mouse.
        unsafe { SetLayeredWindowAttributes(window.0, COLORREF(0), 1, LWA_ALPHA)? };
        Ok(window)
    }

    /// Asks for one `WM_MOUSELEAVE` from this window.
    pub fn track_leave(&self) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.0,
            dwHoverTime: 0,
        };
        // SAFETY: the structure is fully initialized.
        if let Err(err) = unsafe { TrackMouseEvent(&mut track) } {
            log::warn!("TrackMouseEvent failed: {err}");
        }
    }

    /// Puts the window back at the top of the always-on-top band, with the
    /// windows it owns. Windows only orders topmost windows by who came last,
    /// so one shown or raised after ours covers it until we do this; and the
    /// flag itself can be taken away by another process.
    ///
    /// While a menu from the tray is up, it goes just under that instead.
    pub fn raise(&self) {
        let after = menus().last().copied().unwrap_or(HWND_TOPMOST);
        // SAFETY: our own window; no size, position or activation change.
        if let Err(err) = unsafe {
            SetWindowPos(
                self.0,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        } {
            log::warn!("SetWindowPos failed: {err}");
        }
    }

    /// Where the window is on the screen.
    pub fn rect(&self) -> Option<Rect> {
        rect_of(self.0)
    }

    /// Whether the window still has the always-on-top flag.
    pub fn is_topmost(&self) -> bool {
        // SAFETY: reads the style of our own window.
        let style = unsafe { GetWindowLongPtrW(self.0, GWL_EXSTYLE) };
        style as u32 & WS_EX_TOPMOST.0 != 0
    }

    pub fn show(&self) {
        // SAFETY: the handle is a live window owned by this value. The result
        // is the previous visibility, not an error.
        let _ = unsafe { ShowWindow(self.0, SW_SHOWNOACTIVATE) };
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and destroyed only here.
        if let Err(err) = unsafe { DestroyWindow(self.0) } {
            log::warn!("DestroyWindow failed: {err}");
        }
    }
}

fn create(
    class: PCWSTR,
    ex_style: WINDOW_EX_STYLE,
    rect: Rect,
    owner: Option<HWND>,
) -> Result<Window> {
    // SAFETY: the class is registered and no creation parameter is passed.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class,
            w!("Nutch"),
            WS_POPUP,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            owner,
            None,
            Some(instance()?),
            None,
        )?
    };
    Ok(Window(hwnd))
}

/// Starts (or restarts) the controller's rebuild countdown.
fn schedule_rebuild(controller: HWND) {
    // SAFETY: a timer on our own window.
    if unsafe { SetTimer(Some(controller), REBUILD_TIMER, REBUILD_DELAY_MS, None) } == 0 {
        log::warn!("SetTimer failed; display change ignored");
    }
}

unsafe extern "system" fn controller_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_DISPLAYCHANGE || message == WM_APP_DISPLAYS_CHANGED {
        schedule_rebuild(hwnd);
        return LRESULT(0);
    }
    if message == WM_SETTINGCHANGE || message == WM_TIMECHANGE {
        post(hwnd, WM_APP_SETTINGS_CHANGED, 0);
    }
    if message == WM_POWERBROADCAST && wparam.0 == PBT_POWERSETTINGCHANGE as usize {
        // SAFETY: for this event the system passes a POWERBROADCAST_SETTING
        // that is valid while the message is being handled.
        let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
        if setting.PowerSetting == GUID_POWER_SAVING_STATUS && setting.DataLength >= 1 {
            post(
                hwnd,
                WM_APP_BATTERY_SAVER,
                usize::from(setting.Data[0] != 0),
            );
        }
        if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE && setting.DataLength >= 1 {
            // 0 off, 1 on, 2 dimmed.
            let event = if setting.Data[0] == 0 {
                session_event::DISPLAY_OFF
            } else {
                session_event::DISPLAY_ON
            };
            post(hwnd, WM_APP_SESSION, event);
        }
        return LRESULT(1);
    }
    if message == CHECK_MESSAGE {
        post(hwnd, WM_APP_UPDATE_CHECK, 0);
        return LRESULT(0);
    }
    // The tray icon's callback is sent, not posted, so it is queued here.
    if message == WM_APP_TRAY {
        let event = lparam.0 as u32 & 0xFFFF;
        if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
            post(hwnd, WM_APP_TRAY_MENU, 0);
        }
        return LRESULT(0);
    }
    if message == WM_COPYDATA {
        // SAFETY: the message being handled is that one.
        let order = unsafe { crate::phone_desk::read(lparam) };
        let known = order.is_some();
        if let Some(order) = order {
            crate::app::order_phone(wparam.0 as isize, order);
        }
        return LRESULT(known.into());
    }
    if message == crate::tray::taskbar_created() {
        post(hwnd, WM_APP_TASKBAR, 0);
    }
    if message == shell_hook_message() && wparam.0 == HSHELL_LANGUAGE {
        post(hwnd, WM_APP_LANGUAGE, 0);
    }
    if message == WM_WTSSESSION_CHANGE {
        match wparam.0 {
            WTS_SESSION_LOCK => post(hwnd, WM_APP_SESSION, session_event::LOCKED),
            WTS_SESSION_UNLOCK => post(hwnd, WM_APP_SESSION, session_event::UNLOCKED),
            _ => {}
        }
    }
    // SAFETY: forwards the message exactly as received.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

thread_local! {
    /// The program of the tray icon last right-clicked, 0 for none.
    static MENU_OF: Cell<u32> = const { Cell::new(0) };
    /// What it had always-on-top before that click, which is no menu.
    static BEFORE: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

/// A tray icon of `process` was right-clicked: what it puts always-on-top
/// from now on is its menu.
pub fn menu_of(process: u32) {
    // Nutch's islands are its own too; its menu is told by its class.
    let own = process == std::process::id();
    MENU_OF.set(if own { 0 } else { process });
    BEFORE.take();
    let there = menus().iter().map(|menu| menu.0 as isize).collect();
    BEFORE.set(there);
}

/// The menus showing, from the top down: system menus, Nutch's, and the
/// new always-on-top windows of the program named by [`menu_of`].
pub fn menus() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: the callback only writes to `found`, which outlives the call.
    let listed = unsafe { EnumWindows(Some(find_menu), LPARAM((&raw mut found) as isize)) };
    if let Err(err) = listed {
        log::debug!("EnumWindows: {err}");
    }
    found
}

unsafe extern "system" fn find_menu(window: HWND, found: LPARAM) -> BOOL {
    // SAFETY: a valid out pointer; a window that has gone answers with
    // nothing.
    let (shown, topmost, owner) = unsafe {
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        (
            IsWindowVisible(window).as_bool(),
            GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0,
            owner,
        )
    };
    if shown && topmost {
        let class = class_of(window);
        let of_program = owner == MENU_OF.get()
            && owner != 0
            && BEFORE.with_borrow(|before| !before.contains(&(window.0 as isize)));
        // The first is the class of the system's menus.
        if of_program || class == "#32768" || class == "NutchMenu" {
            // SAFETY: `found` is the list `menus` passed.
            unsafe { (*(found.0 as *mut Vec<HWND>)).push(window) };
        }
    }
    true.into()
}

pub fn class_of(window: HWND) -> String {
    let mut class = [0u16; 16];
    // SAFETY: a valid buffer.
    let length = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..length])
}

/// Whether a point of the screen is on `window`.
pub fn covers(window: HWND, x: i32, y: i32) -> bool {
    rect_of(window).is_some_and(|at| {
        (at.x..at.x + at.width).contains(&x) && (at.y..at.y + at.height).contains(&y)
    })
}

/// Where the window in front is, if it is always-on-top itself, such as a
/// launcher, a quake-style terminal or a game. Nutch stays below one that
/// reaches it rather than covering the window being used.
pub fn topmost_foreground() -> Option<Rect> {
    // SAFETY: no preconditions; a null handle reads as style 0.
    let front = unsafe { GetForegroundWindow() };
    // SAFETY: as above.
    let style = unsafe { GetWindowLongPtrW(front, GWL_EXSTYLE) };
    if style as u32 & WS_EX_TOPMOST.0 == 0 {
        return None;
    }
    rect_of(front)
}

/// A window's rectangle on the screen.
fn rect_of(window: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    // SAFETY: a valid out pointer; a handle that is gone only fails the call.
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some(Rect {
        x: rect.left,
        y: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    })
}

/// The message the shell hook sends.
fn shell_hook_message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: a static string.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) })
}

/// Has the shell report events, language switches among them, to `controller`.
pub fn watch_shell(controller: HWND) {
    // SAFETY: registers our own window; the registration ends with it.
    if !unsafe { RegisterShellHookWindow(controller) }.as_bool() {
        log::warn!("RegisterShellHookWindow failed");
    }
}

/// Queues a message for the loop, which owns the application state.
fn post(window: HWND, message: u32, wparam: usize) {
    // SAFETY: neither parameter is a pointer.
    if let Err(err) = unsafe { PostMessageW(Some(window), message, WPARAM(wparam), LPARAM(0)) } {
        log::warn!("PostMessageW failed: {err}");
    }
}

/// Asks the loop to rebuild the islands, from any thread.
pub fn request_rebuild(controller: isize) {
    post(HWND(controller as *mut _), WM_APP_DISPLAYS_CHANGED, 0);
}

unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // The low word of `wparam` is 0 when the window stops being active.
    let left = message == WM_ACTIVATE && wparam.0 & 0xFFFF == 0;
    if left || message == WM_CLOSE {
        // SAFETY: reads back the controller handle stored at creation.
        let controller = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        if controller != 0 {
            post(
                HWND(controller as *mut _),
                WM_APP_MENU_CLOSE,
                hwnd.0 as usize,
            );
        }
        return LRESULT(0);
    }
    // SAFETY: forwards the message exactly as received.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

unsafe extern "system" fn island_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DPICHANGED => {
            // The windows are rebuilt at the new scale, so the suggested
            // rectangle in `lparam` is not used.
            // SAFETY: reads back the controller handle stored at creation.
            let controller = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
            if controller != 0 {
                request_rebuild(controller);
            }
            LRESULT(0)
        }
        // SAFETY: forwards the message exactly as received.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
