//! The Win32 windows: one island window per monitor and one hidden controller
//! window that hears about display changes.

use nutch_core::geometry::Rect;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, IDC_ARROW,
    LoadCursorW, MA_NOACTIVATE, PostMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer,
    SetWindowLongPtrW, ShowWindow, WINDOW_EX_STYLE, WM_APP, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_MOUSEACTIVATE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

const ISLAND_CLASS: PCWSTR = w!("NutchIsland");
const CONTROLLER_CLASS: PCWSTR = w!("NutchController");

/// Posted to the controller by an island window whose DPI changed.
const WM_APP_DISPLAYS_CHANGED: u32 = WM_APP;
/// Controller timer that collapses a burst of display messages into one rebuild.
pub const REBUILD_TIMER: usize = 1;
const REBUILD_DELAY_MS: u32 = 250;

pub fn register_classes() -> Result<()> {
    // SAFETY: the class structures only reference static strings and the
    // window procedures below.
    unsafe {
        let instance = instance()?;
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        for (name, proc) in [
            (
                ISLAND_CLASS,
                island_proc as unsafe extern "system" fn(_, _, _, _) -> _,
            ),
            (CONTROLLER_CLASS, controller_proc),
        ] {
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                hCursor: cursor,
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
        create(
            CONTROLLER_CLASS,
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
        )
    }

    /// A hidden island window; call [`Window::show`] once its content exists.
    pub fn island(rect: Rect, controller: &Window) -> Result<Self> {
        let window = create(
            ISLAND_CLASS,
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect,
        )?;
        // SAFETY: stores an integer in our own window.
        unsafe { SetWindowLongPtrW(window.0, GWLP_USERDATA, controller.0.0 as isize) };
        Ok(window)
    }

    pub fn hwnd(&self) -> HWND {
        self.0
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

fn create(class: PCWSTR, ex_style: WINDOW_EX_STYLE, rect: Rect) -> Result<Window> {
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
            None,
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
            // SAFETY: reads back the controller handle stored at creation and
            // posts a message without pointers to it.
            unsafe {
                let controller = HWND(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut _);
                if !controller.is_invalid()
                    && let Err(err) = PostMessageW(
                        Some(controller),
                        WM_APP_DISPLAYS_CHANGED,
                        WPARAM(0),
                        LPARAM(0),
                    )
                {
                    log::warn!("PostMessageW failed: {err}");
                }
            }
            LRESULT(0)
        }
        // SAFETY: forwards the message exactly as received.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
