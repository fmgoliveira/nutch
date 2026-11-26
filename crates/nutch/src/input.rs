//! The hit window: an almost fully transparent window, shaped like the island,
//! that catches the mouse for it. The island window itself is click-through.
//!
//! Why two windows: a window region on the island window also clips what
//! Composition draws (the shadow, and a shrinking morph), and
//! `WM_NCHITTEST` -> `HTTRANSPARENT` only passes the mouse to windows of the
//! same thread.

use nutch_core::hit::{Button, HitShape, Hover, PointerEvent};
use windows::Win32::Foundation::{COLORREF, POINT};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateEllipticRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, HRGN, RGN_DIFF,
    RGN_OR, SetWindowRgn,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, LWA_ALPHA, MSG, SetLayeredWindowAttributes, SetWindowLongPtrW,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WS_EX_TRANSPARENT,
};
use windows::core::Result;

use crate::window::Window;

/// `WM_MOUSELEAVE`, which lives in a feature module of its own.
const WM_MOUSELEAVE: u32 = 0x02A3;

pub struct HitWindow {
    window: Window,
    hover: Hover,
    pointer: (i32, i32),
}

impl HitWindow {
    /// Takes a window made by [`Window::hit`].
    pub fn new(window: Window) -> Result<Self> {
        // SAFETY: sets the opacity of our own layered window. One part in 255
        // is invisible but, unlike zero, still receives the mouse.
        unsafe { SetLayeredWindowAttributes(window.hwnd(), COLORREF(0), 1, LWA_ALPHA)? };
        Ok(Self {
            window,
            hover: Hover::default(),
            pointer: (0, 0),
        })
    }

    /// Where the pointer was last, in window pixels.
    pub fn pointer(&self) -> (i32, i32) {
        self.pointer
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    /// Makes only `shape` catch the mouse.
    pub fn set_shape(&self, shape: HitShape) -> Result<()> {
        let region = region(shape)?;
        // SAFETY: on success the system owns the region; otherwise we free it.
        unsafe {
            if SetWindowRgn(self.window.hwnd(), Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
                return Err(windows::core::Error::from_thread());
            }
        }
        Ok(())
    }

    /// Catches nothing until the shape is set again.
    pub fn clear_shape(&self) {
        // SAFETY: on success the system owns the empty region.
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            if SetWindowRgn(self.window.hwnd(), Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
                log::warn!("SetWindowRgn failed");
            }
        }
    }

    /// Lets the mouse fall through the island entirely (Ghost mode).
    pub fn set_click_through(&self, on: bool) {
        // SAFETY: reads and writes the style of our own window.
        unsafe {
            let style = GetWindowLongPtrW(self.window.hwnd(), GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT.0 as isize;
            let style = if on { style | flag } else { style & !flag };
            SetWindowLongPtrW(self.window.hwnd(), GWL_EXSTYLE, style);
        }
    }

    /// The pointer events a queued message for this window stands for.
    pub fn translate(&mut self, message: &MSG) -> [Option<PointerEvent>; 2] {
        if matches!(
            message.message,
            WM_MOUSEMOVE
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_RBUTTONDOWN
                | WM_RBUTTONUP
                | WM_MBUTTONDOWN
                | WM_MBUTTONUP
        ) {
            let POINT { x, y } = point(message);
            self.pointer = (x, y);
        }
        let one = |event| [Some(event), None];
        match message.message {
            WM_MOUSEMOVE => {
                let entered = self.hover.moved();
                if entered.is_some() {
                    self.track_leave();
                }
                let POINT { x, y } = point(message);
                [entered, Some(PointerEvent::Move { x, y })]
            }
            WM_MOUSELEAVE => [self.hover.left(), None],
            // The high word of wParam is the signed wheel distance.
            WM_MOUSEWHEEL => one(PointerEvent::Wheel {
                delta: i32::from((message.wParam.0 >> 16) as u16 as i16),
            }),
            WM_MOUSEHWHEEL => one(PointerEvent::Swipe {
                delta: i32::from((message.wParam.0 >> 16) as u16 as i16),
            }),
            WM_LBUTTONDOWN => one(PointerEvent::Down(Button::Left)),
            WM_LBUTTONUP => one(PointerEvent::Up(Button::Left)),
            WM_RBUTTONDOWN => one(PointerEvent::Down(Button::Right)),
            WM_RBUTTONUP => one(PointerEvent::Up(Button::Right)),
            WM_MBUTTONDOWN => one(PointerEvent::Down(Button::Middle)),
            WM_MBUTTONUP => one(PointerEvent::Up(Button::Middle)),
            _ => [None, None],
        }
    }

    /// Takes the pointer to be over the island, as after the top edge brought
    /// it back. If it is not, a leave arrives at once.
    pub fn assume_inside(&mut self) {
        if self.hover.moved().is_some() {
            self.track_leave();
        }
    }

    /// Forgets that the pointer was inside, as after ghost mode, which hides
    /// its leaving from the window.
    pub fn forget_hover(&mut self) {
        self.hover.left();
    }

    /// Asks for one `WM_MOUSELEAVE`.
    fn track_leave(&self) {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.window.hwnd(),
            dwHoverTime: 0,
        };
        // SAFETY: the structure is fully initialized.
        if let Err(err) = unsafe { TrackMouseEvent(&mut track) } {
            log::warn!("TrackMouseEvent failed: {err}");
        }
    }
}

/// Client coordinates packed in `lParam`.
fn point(message: &MSG) -> POINT {
    let packed = message.lParam.0;
    POINT {
        x: i32::from(packed as u16 as i16),
        y: i32::from((packed >> 16) as u16 as i16),
    }
}

/// GDI regions made by `CreateRoundRectRgn` stop one pixel short of the right
/// and bottom coordinates they are given, hence the `+ 1`.
fn region(shape: HitShape) -> Result<HRGN> {
    let HitShape {
        left,
        top,
        right,
        bottom,
        radius,
        round_top,
        flare,
    } = shape;
    // SAFETY: plain GDI region calls; every temporary region is deleted.
    unsafe {
        let diameter = 2 * radius;
        let rounded = CreateRoundRectRgn(left, top, right + 1, bottom + 1, diameter, diameter);
        if rounded.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        if !round_top {
            let square_top = CreateRectRgn(left, top, right, (bottom - radius).max(top));
            CombineRgn(Some(rounded), Some(rounded), Some(square_top), RGN_OR);
            let _ = DeleteObject(square_top.into());
        }
        if flare > 0 {
            // A square beside each top corner, minus the quarter circle that
            // makes the flare concave.
            for (square_left, circle_left) in [(left - flare, left - 2 * flare), (right, right)] {
                let corner = CreateRectRgn(square_left, top, square_left + flare, top + flare);
                let circle = CreateEllipticRgn(
                    circle_left,
                    top,
                    circle_left + 2 * flare + 1,
                    top + 2 * flare + 1,
                );
                CombineRgn(Some(corner), Some(corner), Some(circle), RGN_DIFF);
                CombineRgn(Some(rounded), Some(rounded), Some(corner), RGN_OR);
                let _ = DeleteObject(circle.into());
                let _ = DeleteObject(corner.into());
            }
        }
        Ok(rounded)
    }
}
