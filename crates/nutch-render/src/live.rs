//! What is behind a window, live and sharp, for glass that bends it.
//!
//! `CreateHostBackdropBrush` hands out a backdrop that Windows has blurred
//! already, so nothing made from it bends crisply. DWM's own pictures of the
//! desktop (what Task View shows) are sharp. They are visuals, drawn by DWM
//! like any window: no frame of the screen ever reaches this process.
//!
//! None of it is documented: a `Compositor` that also is a DirectComposition
//! device, and two exports of dwmapi.dll without a name. The signatures are the
//! ones ADeltaX published. Everything here can fail after a Windows update, and
//! the glass then falls back to the host backdrop.

use std::cell::Cell;
use std::ffi::c_void;

use nutch_core::geometry::Rect;
use windows::UI::Composition::{Compositor, Visual};
use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER, HMODULE, HWND, RECT, SIZE};
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionDesktopDevice, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::DwmUnregisterThumbnail;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{
    BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCSTR, PCWSTR, Result, s, w,
};
use windows_numerics::Vector2;

use crate::graphics;

/// `IInteropCompositorFactoryPartner`; the first three methods after
/// `IUnknown`'s are `IInspectable`'s.
#[windows::core::interface("22118adf-23f1-4801-bcfa-66cbf48cc51b")]
unsafe trait IInteropCompositorFactory: IUnknown {
    fn get_iids(&self, count: *mut u32, iids: *mut *mut GUID) -> HRESULT;
    fn get_runtime_class_name(&self, name: *mut *mut c_void) -> HRESULT;
    fn get_trust_level(&self, level: *mut i32) -> HRESULT;
    fn create_interop_compositor(
        &self,
        rendering: *mut c_void,
        callback: *mut c_void,
        iid: *const GUID,
        instance: *mut *mut c_void,
    ) -> HRESULT;
}

/// `DwmpCreateSharedMultiWindowVisual`, ordinal 163 since Windows 11.
type Create = unsafe extern "system" fn(HWND, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;
const CREATE: usize = 163;

/// `DwmpUpdateSharedMultiWindowVisual`, ordinal 164: the picture, windows to
/// include (ignored), windows to leave out, the part of the screen, the size to
/// show it at, and 1.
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
const UPDATE: usize = 164;

/// `SetWindowCompositionAttribute` of user32.dll.
type SetAttribute = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;
const EXCLUDED_FROM_LIVEPREVIEW: u32 = 13;

#[repr(C)]
struct Attribute {
    which: u32,
    data: *mut c_void,
    size: usize,
}

/// A compositor whose tree can hold [`Pictures`].
pub fn compositor() -> Result<Compositor> {
    let factory = windows::core::factory::<Compositor, IInteropCompositorFactory>()?;
    let rendering = graphics::direct2d()?;
    let mut raw = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the call, which hands over one
    // reference to an object of the interface asked for.
    unsafe {
        factory
            .create_interop_compositor(
                rendering.as_raw(),
                std::ptr::null_mut(),
                &IDCompositionDesktopDevice::IID,
                &mut raw,
            )
            .ok()?;
        if raw.is_null() {
            return Err(E_POINTER.into());
        }
        IDCompositionDesktopDevice::from_raw(raw).cast()
    }
}

/// Whether `compositor` is one of those.
pub fn fits(compositor: &Compositor) -> bool {
    compositor.cast::<IDCompositionDesktopDevice>().is_ok()
}

/// DWM's live picture of a part of the screen without some windows, in as many
/// copies as the lens has rings: a visual has one place in the tree. They are
/// drawn where they stand. Through a `CompositionVisualSurface` one copy would
/// do, but DWM then draws without pause and misses windows that move.
pub struct Pictures {
    without: Vec<HWND>,
    area: Rect,
    nudged: Cell<bool>,
    copies: Vec<Copy>,
}

struct Copy {
    id: isize,
    visual: Visual,
}

impl Pictures {
    /// Everything at `area` of the screen but `without`, whose first window is
    /// the one that shows it. Fails on a compositor not made by [`compositor`].
    pub fn new(
        compositor: &Compositor,
        without: &[HWND],
        area: Rect,
        count: usize,
    ) -> Result<Self> {
        let window = *without.first().ok_or(E_POINTER)?;
        let device: IDCompositionDesktopDevice = compositor.cast()?;
        for window in without {
            exclude(*window)?;
        }
        let copies = (0..count)
            .map(|_| Copy::new(&device, window, without, area))
            .collect::<Result<_>>()?;
        Ok(Self {
            without: without.to_vec(),
            area,
            nudged: Cell::new(false),
            copies,
        })
    }

    /// One visual for each copy, as large as the area.
    pub fn visuals(&self) -> impl ExactSizeIterator<Item = &Visual> {
        self.copies.iter().map(|copy| &copy.visual)
    }

    /// Takes in the windows there are now. DWM fixes the list when it is asked
    /// for, so one opened later is missing from the picture until this.
    pub fn renew(&self) -> Result<()> {
        // A longer list alone is no damage to DWM. Any change to the visual is;
        // this one cannot be seen.
        let nudged = !self.nudged.get();
        self.nudged.set(nudged);
        for copy in &self.copies {
            update(copy.id, &self.without, self.area)?;
            copy.visual.SetOpacity(if nudged { 0.999 } else { 1.0 })?;
        }
        Ok(())
    }

    /// Not drawn while nobody sees it.
    pub fn show(&self, shown: bool) -> Result<()> {
        self.visuals()
            .try_for_each(|visual| visual.SetIsVisible(shown))
    }
}

impl Copy {
    fn new(
        device: &IDCompositionDesktopDevice,
        window: HWND,
        without: &[HWND],
        area: Rect,
    ) -> Result<Self> {
        let mut raw = std::ptr::null_mut();
        let mut id = 0;
        // SAFETY: the export has had this signature since Windows 11, the
        // oldest system Nutch runs on; every pointer is valid for the call, and
        // the visual comes with one reference.
        unsafe {
            let create: Create = std::mem::transmute(export(w!("dwmapi.dll"), ordinal(CREATE))?);
            create(window, device.as_raw(), &mut raw, &mut id).ok()?;
        }
        if raw.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: a COM object, checked above; the rest are plain calls on it.
        let made = unsafe {
            let picture = IUnknown::from_raw(raw);
            update(id, without, area).and_then(|()| {
                let holder = device.CreateVisual()?;
                holder.AddVisual(&picture.cast::<IDCompositionVisual>()?, true, None)?;
                // A plain `Visual`: it is no `ContainerVisual`.
                holder.cast::<Visual>()
            })
        };
        let copy = made.and_then(|visual| {
            visual.SetSize(Vector2 {
                X: area.width as f32,
                Y: area.height as f32,
            })?;
            Ok(visual)
        });
        match copy {
            Ok(visual) => Ok(Self { id, visual }),
            Err(err) => {
                release(id);
                Err(err)
            }
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = self.visual.SetIsVisible(false);
        release(self.id);
    }
}

fn release(id: isize) {
    // SAFETY: a picture's own id, let go once.
    if let Err(err) = unsafe { DwmUnregisterThumbnail(id) } {
        log::debug!("a live picture was gone already: {err}");
    }
}

fn update(id: isize, without: &[HWND], area: Rect) -> Result<()> {
    let from = RECT {
        left: area.x,
        top: area.y,
        right: area.x + area.width,
        bottom: area.y + area.height,
    };
    let size = SIZE {
        cx: area.width,
        cy: area.height,
    };
    // SAFETY: the export has had this signature since Windows 11; the pointers
    // are valid for the call.
    unsafe {
        let update: Update = std::mem::transmute(export(w!("dwmapi.dll"), ordinal(UPDATE))?);
        let (count, none) = (without.len() as u32, std::ptr::null());
        update(id, none, 0, without.as_ptr(), count, &from, &size, 1).ok()
    }
}

/// Keeps a window out of the live pictures of others.
fn exclude(window: HWND) -> Result<()> {
    let mut on = BOOL::from(true);
    let mut attribute = Attribute {
        which: EXCLUDED_FROM_LIVEPREVIEW,
        data: (&raw mut on).cast(),
        size: size_of::<BOOL>(),
    };
    // SAFETY: the export has had this signature since Windows 7, and the
    // attribute takes a BOOL.
    let done = unsafe {
        let set: SetAttribute = std::mem::transmute(export(
            w!("user32.dll"),
            s!("SetWindowCompositionAttribute"),
        )?);
        set(window, &mut attribute)
    };
    done.ok()
}

fn ordinal(number: usize) -> PCSTR {
    PCSTR(number as *const u8)
}

fn export(library: PCWSTR, name: PCSTR) -> Result<unsafe extern "system" fn() -> isize> {
    // SAFETY: a system library, which stays loaded; `name` is a name or an
    // ordinal, as the call takes.
    unsafe {
        let library: HMODULE = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        GetProcAddress(library, name).ok_or_else(|| E_NOTIMPL.into())
    }
}
