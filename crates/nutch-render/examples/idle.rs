//! What keeps DWM busy under a live picture that shows nothing new?
//!
//! Each case shows one picture over a still window of this program for some
//! seconds. Read the 3D use of dwm.exe between a case's two lines, which carry
//! the time in milliseconds since 1970, after a few seconds of settling.
//!
//! ```text
//! cargo run -p nutch-render --example idle -- <x> <y> <seconds> [case]
//! ```

use std::ffi::c_void;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nutch_render::live;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Visual;
use windows::Win32::Foundation::{
    COLORREF, E_NOTIMPL, E_POINTER, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice3, IDCompositionDesktopDevice, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HDC, LineTo,
    MoveToEx, PAINTSTRUCT, PS_SOLID, SelectObject,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_PAINT,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, HRESULT, IUnknown, Interface, PCSTR, PCWSTR, Result, s, w};
use windows_numerics::Vector2;

/// x, y, width and height, in pixels.
type Place = (i32, i32, i32, i32);

const STAGE: (i32, i32) = (980, 640);
/// How far beside itself the glass looks, so that its lines do not meet those
/// around it: a picture that is there can be told from none.
const SHIFT: i32 = 17;
const SMALL: (i32, i32) = (440, 240);
const LARGE: (i32, i32) = (900, 560);

/// The exports of dwmapi.dll, as in `live.rs`: 163, 164 and 147, one window's
/// picture.
type Create = unsafe extern "system" fn(HWND, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;
type Update = unsafe extern "system" fn(
    isize,
    *const HWND,
    u32,
    *const HWND,
    u32,
    *const RECT,
    *const SIZE,
    u32,
) -> HRESULT;
type Thumbnail = unsafe extern "system" fn(
    HWND,
    HWND,
    u32,
    *const DWM_THUMBNAIL_PROPERTIES,
    *mut c_void,
    *mut *mut c_void,
    *mut isize,
) -> HRESULT;
#[repr(C)]
struct Attribute {
    which: u32,
    data: *mut c_void,
    size: usize,
}
type SetAttribute = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;

#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Nothing,
    /// Everything on the screen but the glass, with these flags.
    Screen(u32),
    /// The same, from a place that the glass does not cover.
    Elsewhere,
    /// The same, without `WCA_EXCLUDED_FROM_LIVEPREVIEW`.
    Unmarked,
    /// Only the window behind.
    Window,
}

/// Name, whether through a `Compositor`, size, what it shows.
const CASES: [(&str, bool, (i32, i32), Shows); 12] = [
    ("nothing, compositor", true, LARGE, Shows::Nothing),
    ("screen, plain, small", false, SMALL, Shows::Screen(1)),
    ("screen, plain, large", false, LARGE, Shows::Screen(1)),
    ("screen, compositor, small", true, SMALL, Shows::Screen(1)),
    ("screen, compositor, large", true, LARGE, Shows::Screen(1)),
    ("flags 0, compositor, large", true, LARGE, Shows::Screen(0)),
    ("flags 2, compositor, large", true, LARGE, Shows::Screen(2)),
    (
        "elsewhere, compositor, large",
        true,
        LARGE,
        Shows::Elsewhere,
    ),
    ("unmarked, compositor, large", true, LARGE, Shows::Unmarked),
    ("window, plain, large", false, LARGE, Shows::Window),
    ("window, compositor, large", true, LARGE, Shows::Window),
    ("nothing again, plain", false, LARGE, Shows::Nothing),
];

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let number = |at: usize| args.get(at).and_then(|v| v.parse::<i32>().ok());
    let (x, y) = (number(1).unwrap_or(200), number(2).unwrap_or(320));
    let seconds = number(3).unwrap_or(10).max(1) as u64;

    // SAFETY: called first thing, on the thread that keeps the queue.
    let _queue: DispatcherQueueController = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?
    };
    let style = WINDOW_EX_STYLE(0);
    let back = window(w!("NutchIdleBack"), style, (x, y, STAGE.0, STAGE.1))?;
    // For the case that looks elsewhere.
    let _beside = window(
        w!("NutchIdleBack"),
        style,
        (x + STAGE.0, y, STAGE.0, STAGE.1),
    )?;
    pump(300);
    for (index, (name, composed, size, shows)) in CASES.into_iter().enumerate() {
        if number(4).is_some_and(|only| only != index as i32) {
            continue;
        }
        let place = (x + 40, y + 40, size.0, size.1);
        let style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let over = window(w!("NutchIdleGlass"), style, place)?;
        match glass(composed, shows, back, over, place) {
            Err(err) => println!("{index} {name}: FAILED {err}"),
            Ok(_keep) => {
                println!("{index} {name}: from {}", now());
                pump(seconds * 1000);
                println!("{index} {name}: to {}", now());
            }
        }
        // SAFETY: our own window.
        unsafe { DestroyWindow(over)? };
        pump(1000);
    }
    Ok(())
}

fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis())
}

/// Puts what the case shows into the window `over`; keeps it while the result
/// lives.
fn glass(
    composed: bool,
    shows: Shows,
    back: HWND,
    over: HWND,
    place: Place,
) -> Result<Box<dyn std::any::Any>> {
    let size = Vector2 {
        X: place.2 as f32,
        Y: place.3 as f32,
    };
    // SAFETY: every object is alive during its calls.
    unsafe {
        if !composed {
            let device: IDCompositionDesktopDevice = DCompositionCreateDevice3(None::<&IUnknown>)?;
            let target = device.CreateTargetForHwnd(over, true)?;
            let root = device.CreateVisual()?;
            if let Some(picture) = picture_of(&device, shows, back, over, place)? {
                root.AddVisual(&picture, true, None)?;
            }
            target.SetRoot(&root)?;
            device.Commit()?;
            return Ok(Box::new((device, target, root)));
        }
        let compositor = live::compositor()?;
        let device: IDCompositionDesktopDevice = compositor.cast()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = interop.CreateDesktopWindowTarget(over, true)?;
        let root = compositor.CreateContainerVisual()?;
        root.SetSize(size)?;
        if let Some(picture) = picture_of(&device, shows, back, over, place)? {
            let holder = device.CreateVisual()?;
            holder.AddVisual(&picture, true, None)?;
            let holder: Visual = holder.cast()?;
            holder.SetSize(size)?;
            root.Children()?.InsertAtTop(&holder)?;
        }
        target.SetRoot(&root)?;
        Ok(Box::new((compositor, device, target, root)))
    }
}

/// DWM's live picture for a case.
fn picture_of(
    device: &IDCompositionDesktopDevice,
    shows: Shows,
    back: HWND,
    over: HWND,
    (x, y, width, height): Place,
) -> Result<Option<IDCompositionVisual>> {
    let (flags, x) = match shows {
        Shows::Nothing => return Ok(None),
        Shows::Screen(flags) => (flags, x + SHIFT),
        Shows::Elsewhere => (1, x + STAGE.0 + SHIFT),
        Shows::Unmarked | Shows::Window => (1, x + SHIFT),
    };
    let (mut raw, mut id) = (std::ptr::null_mut(), 0);
    // SAFETY: the signatures ADeltaX published for these exports; every pointer
    // is valid for its call.
    unsafe {
        let dwm = LoadLibraryW(w!("dwmapi.dll"))?;
        let export =
            |number: usize| GetProcAddress(dwm, PCSTR(number as *const u8)).ok_or(E_NOTIMPL);
        if shows == Shows::Window {
            let thumbnail: Thumbnail = std::mem::transmute(export(147)?);
            let whole = RECT {
                left: 0,
                top: 0,
                right: STAGE.0,
                bottom: STAGE.1,
            };
            let properties = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY,
                rcDestination: whole,
                opacity: 255,
                fVisible: true.into(),
                ..Default::default()
            };
            let device = device.as_raw();
            thumbnail(over, back, 2, &properties, device, &mut raw, &mut id).ok()?;
        } else {
            if shows != Shows::Unmarked {
                let user = LoadLibraryW(w!("user32.dll"))?;
                let set = GetProcAddress(user, s!("SetWindowCompositionAttribute"));
                let set: SetAttribute = std::mem::transmute(set.ok_or(E_NOTIMPL)?);
                let mut on = BOOL::from(true);
                let mut attribute = Attribute {
                    which: 13,
                    data: (&raw mut on).cast(),
                    size: size_of::<BOOL>(),
                };
                let _ = set(over, &mut attribute);
            }
            let create: Create = std::mem::transmute(export(163)?);
            let update: Update = std::mem::transmute(export(164)?);
            create(over, device.as_raw(), &mut raw, &mut id).ok()?;
            let from = RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            };
            let size = SIZE {
                cx: width,
                cy: height,
            };
            update(id, std::ptr::null(), 0, &over, 1, &from, &size, flags).ok()?;
        }
        if raw.is_null() {
            return Err(E_POINTER.into());
        }
        Ok(Some(IUnknown::from_raw(raw).cast()?))
    }
}

fn window(class: PCWSTR, style: WINDOW_EX_STYLE, place: Place) -> Result<HWND> {
    // SAFETY: plain window creation; registering a class twice only fails.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        let style = style | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let (x, y, width, height) = place;
        let window = CreateWindowExW(
            style,
            class,
            w!("idle"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(window)
    }
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the system's own arguments.
    unsafe {
        if message == WM_PAINT {
            // The glass has no surface to paint; painting it does nothing.
            let mut paint = PAINTSTRUCT::default();
            lines(BeginPaint(window, &mut paint));
            let _ = EndPaint(window, &paint);
            return LRESULT(0);
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// White with thin black diagonals.
fn lines(dc: HDC) {
    // SAFETY: a device context being painted; every object is deleted.
    unsafe {
        let all = RECT {
            left: 0,
            top: 0,
            right: STAGE.0,
            bottom: STAGE.1,
        };
        let white = CreateSolidBrush(COLORREF(0x00FF_FFFF));
        FillRect(dc, &all, white);
        let _ = DeleteObject(white.into());
        let pen = CreatePen(PS_SOLID, 3, COLORREF(0));
        let before = SelectObject(dc, pen.into());
        for at in (-STAGE.1..STAGE.0).step_by(34) {
            let _ = MoveToEx(dc, at, 0, None);
            let _ = LineTo(dc, at + STAGE.1, STAGE.1);
        }
        SelectObject(dc, before);
        let _ = DeleteObject(pen.into());
    }
}

fn pump(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        let mut message = MSG::default();
        // SAFETY: a valid message structure.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
