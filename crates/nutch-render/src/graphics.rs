//! The Direct3D/Direct2D device behind composition drawing surfaces.

use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::{CompositionDrawingSurface, CompositionGraphicsDevice, Compositor};
use windows::Win32::Foundation::{HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Device, ID2D1DeviceContext,
    ID2D1Factory1,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIDevice3};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorInterop,
};
use windows::core::{Interface, Result};

pub struct Graphics {
    d3d: ID3D11Device,
    d2d: ID2D1Device,
    device: CompositionGraphicsDevice,
}

impl Graphics {
    pub fn new(compositor: &Compositor) -> Result<Self> {
        // The software rasterizer draws these few small surfaces just as well
        // and keeps the vendor's user-mode driver out of the process.
        let d3d =
            create_d3d(D3D_DRIVER_TYPE_WARP).or_else(|_| create_d3d(D3D_DRIVER_TYPE_HARDWARE))?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        // SAFETY: plain factory creation; the DXGI device is valid.
        let d2d = unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            factory.CreateDevice(&dxgi)?
        };
        let interop: ICompositorInterop = compositor.cast()?;
        // SAFETY: the Direct2D device is valid; Composition keeps a reference.
        let device = unsafe { interop.CreateGraphicsDevice(&d2d)? };
        Ok(Self { d3d, d2d, device })
    }

    /// Gives back what Direct2D and the software rasterizer kept from drawing.
    /// They make it again at the next drawing.
    pub fn release_caches(&self) {
        // SAFETY: only drops caches; what is drawn stays.
        unsafe { self.d2d.ClearResources(0) };
        if let Ok(dxgi) = self.d3d.cast::<IDXGIDevice3>() {
            // SAFETY: as above.
            unsafe { dxgi.Trim() };
        }
    }

    /// For watching device removal.
    pub fn d3d(&self) -> &ID3D11Device {
        &self.d3d
    }

    pub fn composition_device(&self) -> &CompositionGraphicsDevice {
        &self.device
    }

    /// A premultiplied BGRA surface of the given size in pixels.
    pub fn surface(&self, width: f32, height: f32) -> Result<CompositionDrawingSurface> {
        self.device.CreateDrawingSurface(
            Size {
                Width: width,
                Height: height,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )
    }
}

fn create_d3d(driver: windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: the only out pointer is valid for the duration of the call.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| windows::Win32::Foundation::E_FAIL.into())
}

/// Redraws a whole surface. `draw` gets the device context and the offset at
/// which the surface's origin sits inside it.
pub fn draw(
    surface: &CompositionDrawingSurface,
    draw: impl FnOnce(&ID2D1DeviceContext, POINT) -> Result<()>,
) -> Result<()> {
    let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
    let mut offset = POINT::default();
    // SAFETY: `offset` is a valid out pointer, and every successful BeginDraw
    // is paired with EndDraw below.
    unsafe {
        let context: ID2D1DeviceContext = interop.BeginDraw(None, &mut offset)?;
        let drawn = draw(&context, offset);
        let ended = interop.EndDraw();
        drawn.and(ended)
    }
}
