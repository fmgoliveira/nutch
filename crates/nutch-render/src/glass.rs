//! The acrylic brush: the host backdrop, blurred and saturated, under the tint
//! and a tiled noise texture.

use nutch_core::surface::{noise_tile, saturation_matrix};
use nutch_core::tokens;
use windows::Graphics::Effects::IGraphicsEffect;
use windows::UI::Composition::{
    CompositionBrush, CompositionDrawingSurface, CompositionEffectFactoryLoadStatus,
    CompositionEffectSourceParameter, CompositionStretch, Compositor,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Interface, Result, h};

use crate::effect;
use crate::graphics::{self, Graphics};

const NOISE_SIDE: u32 = 128;

/// The shared noise tile, drawn once per graphics device.
pub fn noise_surface(graphics: &Graphics) -> Result<CompositionDrawingSurface> {
    let side = NOISE_SIDE as f32;
    let surface = graphics.surface(side, side)?;
    let pixels = noise_tile(NOISE_SIDE as usize);
    graphics::draw(&surface, |context, offset| {
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let size = D2D_SIZE_U {
            width: NOISE_SIDE,
            height: NOISE_SIDE,
        };
        let target = D2D_RECT_F {
            left: offset.x as f32,
            top: offset.y as f32,
            right: offset.x as f32 + side,
            bottom: offset.y as f32 + side,
        };
        // SAFETY: `pixels` holds `size` BGRA pixels with the stated pitch and
        // outlives the call, which copies them.
        unsafe {
            context.SetDpi(96.0, 96.0);
            let bitmap = context.CreateBitmap(
                size,
                Some(pixels.as_ptr().cast()),
                NOISE_SIDE * 4,
                &properties,
            )?;
            context.DrawBitmap(
                &bitmap,
                Some(&target),
                1.0,
                D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
                None,
            );
        }
        Ok(())
    })?;
    Ok(surface)
}

/// Builds the acrylic brush for a monitor at `scale`. The window must have
/// `DWMWA_USE_HOSTBACKDROPBRUSH` set.
pub fn acrylic(
    compositor: &Compositor,
    noise: &CompositionDrawingSurface,
    scale: f32,
) -> Result<CompositionBrush> {
    let source = |name| -> Result<_> { CompositionEffectSourceParameter::Create(name)?.cast() };

    let glass = tokens::get().color.glass.clone();
    let blurred = effect::gaussian_blur(source(h!("backdrop"))?, glass.blur_radius * scale)?;
    let saturated = effect::color_matrix(blurred, saturation_matrix())?;
    let (r, g, b) = glass.tint.channels();
    let tint = effect::flood([
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        glass.tint_opacity,
    ])?;
    let grain = effect::opacity(effect::tile(source(h!("noise"))?)?, glass.noise_opacity)?;
    let graph: IGraphicsEffect = effect::composite(vec![saturated, tint, grain])?.cast()?;

    let factory = compositor.CreateEffectFactory(&graph)?;
    // `Pending` is normal right after creation; the effect loads on its own.
    let status = factory.LoadStatus()?;
    if status != CompositionEffectFactoryLoadStatus::Success
        && status != CompositionEffectFactoryLoadStatus::Pending
    {
        factory.ExtendedError()?.ok()?;
        return Err(windows::Win32::Foundation::E_FAIL.into());
    }
    let brush = factory.CreateBrush()?;
    brush.SetSourceParameter(h!("backdrop"), &compositor.CreateHostBackdropBrush()?)?;

    let grain_brush = compositor.CreateSurfaceBrushWithSurface(noise)?;
    // One noise texel per screen pixel.
    grain_brush.SetStretch(CompositionStretch::None)?;
    grain_brush.SetHorizontalAlignmentRatio(0.0)?;
    grain_brush.SetVerticalAlignmentRatio(0.0)?;
    brush.SetSourceParameter(h!("noise"), &grain_brush)?;

    brush.cast()
}
