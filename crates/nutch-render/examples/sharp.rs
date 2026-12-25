//! Can glass see an unblurred picture of what is behind it?
//!
//! `CreateHostBackdropBrush` is blurred by Windows before anyone gets it, so
//! nothing made from it can bend crisply. DWM's own live pictures of windows
//! (the ones behind Task View) are sharp, and exported from dwmapi.dll without
//! a name. This tries three ways over a test window of its own, takes a picture
//! of that window only, and prints how much of the test lines is left:
//!
//! ```text
//! cargo run -p nutch-render --example sharp -- <x> <y> <folder> [seconds]
//! ```
//!
//! With `seconds` each way stays up that long with nothing moving behind it, to
//! read the GPU use of dwm.exe meanwhile.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use nutch_render::effect;
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::{
    CompositionBrush, CompositionEffectSourceParameter, CompositionStretch, Compositor,
    ContainerVisual, Visual,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionDesktopDevice, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap,
    CreateCompatibleDC, CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    EndPaint, FillRect, GetDC, GetDIBits, HDC, InvalidateRect, LineTo, MoveToEx, PAINTSTRUCT,
    PS_SOLID, ReleaseDC, SRCCOPY, SelectObject, UpdateWindow,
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
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetWindowLongPtrW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_PAINT, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, HRESULT, Interface, PCSTR, Result, h, w};
use windows_numerics::{Matrix3x2, Vector2, Vector3};

const STAGE: (i32, i32) = (640, 420);
/// The glass, inside the stage.
const GLASS: (i32, i32, i32, i32) = (100, 90, 440, 240);
const RADIUS: f32 = 36.0;
const RINGS: usize = 16;
const EDGE: f32 = 26.0;
const PULL: f32 = 34.0;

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
#[repr(C)]
struct Attribute {
    which: u32,
    data: *mut c_void,
    size: usize,
}
type SetAttribute = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// What the theme does today.
    Host,
    /// One live picture per ring, one effect over all of them.
    Pictures,
    /// One live picture, shared by the rings through a visual surface.
    Surface,
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let number = |at: usize, or: i32| args.get(at).and_then(|v| v.parse().ok()).unwrap_or(or);
    let (x, y) = (number(1, 200), number(2, 320));
    let folder = args.get(3).cloned().unwrap_or_else(|| ".".into());
    let seconds = number(4, 0) as u64;

    // SAFETY: called first thing, on the thread that keeps the queue.
    let _queue: DispatcherQueueController = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?
    };
    let back = window(
        w!("NutchSharpBack"),
        WINDOW_EX_STYLE(0),
        (x, y, STAGE.0, STAGE.1),
    )?;
    pump(300);

    for way in [Way::Host, Way::Pictures, Way::Surface] {
        shift(back, 0);
        match glass(way, x, y) {
            Err(err) => println!("{way:?}: FAILED {err}"),
            Ok((over, _keep)) => {
                pump(700);
                let still = picture(x, y)?;
                save(&still, &format!("{folder}\\{way:?}.bmp"));
                // Is it live: do the lines move with the window behind?
                shift(back, 17);
                pump(200);
                let moved = picture(x, y)?;
                save(&moved, &format!("{folder}\\{way:?}-moved.bmp"));
                println!(
                    "{way:?}: steepest step in the middle {}, at the left edge {}, \
                     change after the lines moved {:.1}",
                    steepest(&still, 200..440),
                    steepest(&still, 102..126),
                    change(&still, &moved)
                );
                if seconds > 0 {
                    println!("{way:?}: still for {seconds} s, read dwm.exe now");
                    pump(seconds * 1000);
                }
                // SAFETY: our own window.
                unsafe { DestroyWindow(over)? };
            }
        }
        pump(200);
    }
    Ok(())
}

/// The glass window over the stage, and what keeps it alive.
fn glass(way: Way, x: i32, y: i32) -> Result<(HWND, Box<dyn std::any::Any>)> {
    let place = (x + GLASS.0, y + GLASS.1, GLASS.2, GLASS.3);
    let over = window(
        w!("NutchSharpGlass"),
        WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT,
        place,
    )?;
    let compositor = Compositor::new()?;
    let interop: ICompositorDesktopInterop = compositor.cast()?;
    // SAFETY: the window outlives the target in `main`.
    let target = unsafe { interop.CreateDesktopWindowTarget(over, true)? };
    let root = compositor.CreateContainerVisual()?;
    let (width, height) = (GLASS.2 as f32, GLASS.3 as f32);
    root.SetSize(v2(width, height))?;
    let outline = compositor.CreateRoundedRectangleGeometry()?;
    outline.SetSize(v2(width, height))?;
    outline.SetCornerRadius(v2(RADIUS, RADIUS))?;
    root.SetClip(&compositor.CreateGeometricClipWithGeometry(&outline)?)?;
    target.SetRoot(&root)?;
    let layers = root.Children()?;

    let effect = compositor.CreateEffectFactory(&finish()?)?;
    match way {
        Way::Host => {
            let on = BOOL::from(true);
            // SAFETY: the attribute takes a BOOL, passed with its size.
            unsafe {
                DwmSetWindowAttribute(
                    over,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    (&raw const on).cast(),
                    size_of::<BOOL>() as u32,
                )?;
            }
            let brush = effect.CreateBrush()?;
            brush.SetSourceParameter(h!("backdrop"), &compositor.CreateHostBackdropBrush()?)?;
            let sprite = compositor.CreateSpriteVisual()?;
            sprite.SetSize(v2(width, height))?;
            sprite.SetBrush(&brush)?;
            layers.InsertAtTop(&sprite)?;
        }
        Way::Pictures | Way::Surface => {
            let shared = if way == Way::Surface {
                let live = live(&compositor, over, place)?;
                let surface = compositor.CreateVisualSurface()?;
                surface.SetSourceVisual(&live)?;
                surface.SetSourceSize(v2(width, height))?;
                Some((live, surface))
            } else {
                None
            };
            for ring in 0..=RINGS {
                let t = ring as f32 / RINGS as f32;
                let inset = EDGE * t;
                // A quarter circle, as at the edge of a thick pane.
                let pull = PULL * (1.0 - (1.0 - (1.0 - t).powi(2)).sqrt());
                let (sx, sy) = (1.0 - 2.0 * pull / width, 1.0 - 2.0 * pull / height);
                let holder = compositor.CreateContainerVisual()?;
                holder.SetSize(v2(width, height))?;
                let shape = compositor.CreateRoundedRectangleGeometry()?;
                shape.SetOffset(v2(inset, inset))?;
                shape.SetSize(v2(width - 2.0 * inset, height - 2.0 * inset))?;
                shape.SetCornerRadius(v2((RADIUS - inset).max(0.0), (RADIUS - inset).max(0.0)))?;
                holder.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
                let inside: Visual = match &shared {
                    None => {
                        let live: Visual = live(&compositor, over, place)?.cast()?;
                        live.SetCenterPoint(Vector3 {
                            X: width / 2.0,
                            Y: height / 2.0,
                            Z: 0.0,
                        })?;
                        live.SetScale(Vector3 {
                            X: 1.0 / sx,
                            Y: 1.0 / sy,
                            Z: 1.0,
                        })?;
                        live
                    }
                    Some((_, surface)) => {
                        let brush = compositor.CreateSurfaceBrushWithSurface(surface)?;
                        brush.SetStretch(CompositionStretch::None)?;
                        brush.SetHorizontalAlignmentRatio(0.0)?;
                        brush.SetVerticalAlignmentRatio(0.0)?;
                        brush.SetTransformMatrix(Matrix3x2 {
                            M11: 1.0 / sx,
                            M12: 0.0,
                            M21: 0.0,
                            M22: 1.0 / sy,
                            M31: width / 2.0 * (1.0 - 1.0 / sx),
                            M32: height / 2.0 * (1.0 - 1.0 / sy),
                        })?;
                        let sprite = compositor.CreateSpriteVisual()?;
                        sprite.SetSize(v2(width, height))?;
                        sprite.SetBrush(&brush)?;
                        sprite.cast()?
                    }
                };
                holder.Children()?.InsertAtTop(&inside)?;
                layers.InsertAtTop(&holder)?;
            }
            let brush = effect.CreateBrush()?;
            brush.SetSourceParameter(h!("backdrop"), &compositor.CreateBackdropBrush()?)?;
            let brush: CompositionBrush = brush.cast()?;
            let sprite = compositor.CreateSpriteVisual()?;
            sprite.SetSize(v2(width, height))?;
            sprite.SetBrush(&brush)?;
            layers.InsertAtTop(&sprite)?;
            return Ok((over, Box::new((compositor, target, root, shared))));
        }
    }
    Ok((over, Box::new((compositor, target, root))))
}

/// A little blur, more color, and brightness between a floor and a ceiling.
fn finish() -> Result<IGraphicsEffect> {
    let backdrop: IGraphicsEffectSource =
        CompositionEffectSourceParameter::Create(h!("backdrop"))?.cast()?;
    let soft = effect::gaussian_blur(backdrop, 1.5)?;
    let color = effect::color_matrix(soft, nutch_core::surface::saturation_matrix())?;
    effect::gamma_transfer(color, 0.33, 0.85, 0.17)?.cast()
}

/// DWM's live picture of everything on the screen at `place` but `over`.
fn live(
    compositor: &Compositor,
    over: HWND,
    place: (i32, i32, i32, i32),
) -> Result<ContainerVisual> {
    // SAFETY: undocumented exports of dwmapi.dll, by ordinal (163 and 164
    // since Windows 11), and one of user32.dll by name; the signatures are the
    // ones ADeltaX published. Every pointer is valid for its call.
    unsafe {
        let dwm = LoadLibraryW(w!("dwmapi.dll"))?;
        let create = GetProcAddress(dwm, PCSTR(163 as *const u8));
        let update = GetProcAddress(dwm, PCSTR(164 as *const u8));
        let (Some(create), Some(update)) = (create, update) else {
            return Err(windows::Win32::Foundation::E_NOTIMPL.into());
        };
        let create: Create = std::mem::transmute(create);
        let update: Update = std::mem::transmute(update);
        let user = LoadLibraryW(w!("user32.dll"))?;
        if let Some(set) = GetProcAddress(user, windows::core::s!("SetWindowCompositionAttribute"))
        {
            let set: SetAttribute = std::mem::transmute(set);
            let mut on = BOOL::from(true);
            // WCA_EXCLUDED_FROM_LIVEPREVIEW
            let mut attribute = Attribute {
                which: 13,
                data: (&raw mut on).cast(),
                size: size_of::<BOOL>(),
            };
            let _ = set(over, &mut attribute);
        }

        let step = |what: &'static str| {
            move |err| {
                println!("  {what}: {err}");
                err
            }
        };
        let device: IDCompositionDesktopDevice = compositor
            .cast()
            .map_err(step("compositor as a DirectComposition device"))?;
        let mut raw = std::ptr::null_mut();
        let mut id = 0;
        create(over, device.as_raw(), &mut raw, &mut id)
            .ok()
            .map_err(step("create the picture"))?;
        let picture = IDCompositionVisual::from_raw(raw);
        let (x, y, width, height) = place;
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
        update(id, std::ptr::null(), 0, &over, 1, &from, &size, 1)
            .ok()
            .map_err(step("update the picture"))?;
        let holder = device.CreateVisual().map_err(step("create a visual"))?;
        holder
            .AddVisual(&picture, true, None)
            .map_err(step("add the picture"))?;
        let holder: ContainerVisual = holder.cast().map_err(step("as a composition visual"))?;
        holder.SetSize(v2(width as f32, height as f32))?;
        Ok(holder)
    }
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn window(
    class: windows::core::PCWSTR,
    style: WINDOW_EX_STYLE,
    (x, y, width, height): (i32, i32, i32, i32),
) -> Result<HWND> {
    // SAFETY: plain window creation; registering a class twice only fails.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        let window = CreateWindowExW(
            style | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("sharp"),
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
        // The glass window has no surface to paint; painting it does nothing.
        if message == WM_PAINT {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(window, &mut paint);
            lines(dc, GetWindowLongPtrW(window, GWLP_USERDATA) as i32);
            let _ = EndPaint(window, &paint);
            return LRESULT(0);
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// White with thin black diagonals and a few blocks of color.
unsafe fn lines(dc: HDC, shift: i32) {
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
        for (at, color) in [0x0030_60FFu32, 0x00FF_8020, 0x0060_C040]
            .into_iter()
            .enumerate()
        {
            let left = 60 + at as i32 * 200 + shift;
            let block = RECT {
                left,
                top: 60,
                right: left + 90,
                bottom: 360,
            };
            let brush = CreateSolidBrush(COLORREF(color));
            FillRect(dc, &block, brush);
            let _ = DeleteObject(brush.into());
        }
        let pen = CreatePen(PS_SOLID, 3, COLORREF(0));
        let before = SelectObject(dc, pen.into());
        for at in (-500..700).step_by(34) {
            let _ = MoveToEx(dc, at + shift, 0, None);
            let _ = LineTo(dc, at + shift + STAGE.1, STAGE.1);
        }
        SelectObject(dc, before);
        let _ = DeleteObject(pen.into());
    }
}

/// Redraws the test window with its lines `by` pixels to the right.
fn shift(back: HWND, by: i32) {
    // SAFETY: our own window.
    unsafe {
        SetWindowLongPtrW(back, GWLP_USERDATA, by as isize);
        let _ = InvalidateRect(Some(back), None, false);
        let _ = UpdateWindow(back);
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

/// The stage as it is on the screen, BGRA, top row first.
fn picture(x: i32, y: i32) -> Result<Vec<u8>> {
    let (width, height) = STAGE;
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    // SAFETY: the buffer has the size the header describes; all is released.
    unsafe {
        DwmFlush()?;
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, width, height, Some(screen), x, y, SRCCOPY);
        SelectObject(memory, before);
        let mut info = BITMAPINFO {
            bmiHeader: header(),
            ..Default::default()
        };
        GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied?;
    }
    Ok(pixels)
}

fn header() -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: STAGE.0,
        biHeight: -STAGE.1,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    }
}

fn save(pixels: &[u8], path: &str) {
    let head = header();
    // SAFETY: a plain structure without padding, read as bytes.
    let head =
        unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head)) };
    let offset = 14 + head.len() as u32;
    let mut file = b"BM".to_vec();
    file.extend((offset + pixels.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(offset.to_le_bytes());
    file.extend(head);
    file.extend(pixels);
    if let Err(err) = std::fs::write(path, file) {
        println!("cannot write {path}: {err}");
    }
}

fn green(pixels: &[u8], x: i32, y: i32) -> i32 {
    i32::from(pixels[((y * STAGE.0 + x) * 4 + 1) as usize])
}

/// The largest difference between neighbors along the middle of the glass: high
/// where lines are sharp, close to zero where they are blurred away.
fn steepest(pixels: &[u8], columns: std::ops::Range<i32>) -> i32 {
    let row = GLASS.1 + GLASS.3 / 2;
    columns
        .map(|x| (green(pixels, x + 1, row) - green(pixels, x, row)).abs())
        .max()
        .unwrap_or(0)
}

/// How much the glass changed on average.
fn change(before: &[u8], after: &[u8]) -> f32 {
    let mut sum = 0;
    for y in GLASS.1..GLASS.1 + GLASS.3 {
        for x in GLASS.0..GLASS.0 + GLASS.2 {
            sum += (green(before, x, y) - green(after, x, y)).abs();
        }
    }
    sum as f32 / (GLASS.2 * GLASS.3) as f32
}
