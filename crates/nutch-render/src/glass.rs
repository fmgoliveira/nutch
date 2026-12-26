//! The acrylic brush: the host backdrop, blurred and saturated, under the tint
//! and a tiled noise texture. A theme can cap how bright the backdrop gets and
//! bend it at the edge (`color.glass.lens`), for which it takes the sharp picture
//! of `live` where Windows gives one.

use nutch_core::surface::{LensStep, lens_steps, noise_tile, saturation_matrix};
use nutch_core::tokens::{self, Glass};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource};
use windows::UI::Composition::{
    CompositionBrush, CompositionDrawingSurface, CompositionEffectBrush, CompositionEffectFactory,
    CompositionEffectFactoryLoadStatus, CompositionEffectSourceParameter, CompositionStretch,
    Compositor,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{HSTRING, Interface, Result, h};

use crate::effect;
use crate::graphics::{self, Graphics};
use crate::live::Pictures;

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

/// The glass of one window: the brush for its middle and, where the theme has
/// a lens, the brushes for its edge from the outside in.
pub struct Material {
    pub brush: CompositionBrush,
    /// Only over the host backdrop; `sharp` bends by itself.
    pub lens: Vec<LensBrush>,
    /// The plain glass over the host backdrop, for what lies beside the island.
    pub beside: CompositionBrush,
    /// What to show in place of `brush` and `lens` where there is a picture.
    pub sharp: Option<Sharp>,
}

/// The glass over live pictures. The pictures are bent as they lie in the
/// tree; the effects then work on what is drawn below them, once for the lot.
pub struct Sharp {
    pub pictures: Pictures,
    /// Blurs what is below a little more; laid over it [`SOFTER`] times, each
    /// further in, it goes from clear at the edge to frosted in the middle.
    pub soften: CompositionBrush,
    /// The colors of the glass, over everything.
    pub finish: CompositionBrush,
}

/// In how many steps the frost comes in.
pub const SOFTER: usize = 3;

/// One step of the lens. Its `lens.TransformMatrix` pulls the backdrop in.
pub struct LensBrush {
    pub brush: CompositionEffectBrush,
    pub step: LensStep,
}

/// Builds the glass for a monitor at `scale`. The window must have
/// `DWMWA_USE_HOSTBACKDROPBRUSH` set. With `pictures` the glass shows those
/// instead; whoever draws it keeps them in place.
pub fn acrylic(
    compositor: &Compositor,
    noise: &CompositionDrawingSurface,
    scale: f32,
    pictures: Option<Pictures>,
) -> Result<Material> {
    let glass = tokens::get().color.glass.clone();
    let factory = factory(
        compositor,
        &finish(&glass, blurred(&glass, scale)?, glass.ceiling)?,
        &[],
    )?;
    let host = compositor.CreateHostBackdropBrush()?.cast()?;
    let beside: CompositionBrush = connect(compositor, &factory, noise, &host)?.cast()?;
    if let Some(pictures) = pictures {
        let below: CompositionBrush = compositor.CreateBackdropBrush()?.cast()?;
        // Blurs add up as the squares of their deviations.
        let missing = (glass.blur_radius.powi(2) - glass.lens.blur.powi(2)).max(0.0);
        let step = (missing / SOFTER as f32).sqrt();
        let soften: IGraphicsEffect =
            effect::gaussian_blur(source(h!("backdrop"))?, step * scale)?.cast()?;
        let soften = self::factory(compositor, &soften, &[])?.CreateBrush()?;
        soften.SetSourceParameter(h!("backdrop"), &below)?;
        let colors = finish(
            &glass,
            effect::gaussian_blur(source(h!("backdrop"))?, glass.lens.blur * scale)?,
            glass.ceiling,
        )?;
        let colors = self::factory(compositor, &colors, &[])?;
        return Ok(Material {
            brush: beside.clone(),
            lens: Vec::new(),
            beside,
            sharp: Some(Sharp {
                soften: soften.cast()?,
                finish: connect(compositor, &colors, noise, &below)?.cast()?,
                pictures,
            }),
        });
    }
    let lens = lens_steps(&glass)
        .into_iter()
        .map(|step| lens_brush(compositor, noise, &host, scale, &glass, step))
        .collect::<Result<Vec<_>>>()
        // The glass is whole without it, only flat.
        .inspect_err(|err| log::warn!("the glass has no lens: {err}"))
        .unwrap_or_default();
    Ok(Material {
        brush: beside.clone(),
        lens,
        beside,
        sharp: None,
    })
}

fn source(name: &HSTRING) -> Result<IGraphicsEffectSource> {
    CompositionEffectSourceParameter::Create(name)?.cast()
}

fn blurred(glass: &Glass, scale: f32) -> Result<IGraphicsEffectSource> {
    effect::gaussian_blur(source(h!("backdrop"))?, glass.blur_radius * scale)
}

fn lens_brush(
    compositor: &Compositor,
    noise: &CompositionDrawingSurface,
    behind: &CompositionBrush,
    scale: f32,
    glass: &Glass,
    step: LensStep,
) -> Result<LensBrush> {
    let blurred = effect::gaussian_blur(source(h!("backdrop"))?, step.blur * scale)?;
    let bent = effect::animatable_transform(blurred)?.cast()?;
    let factory = factory(
        compositor,
        &finish(glass, bent, step.ceiling)?,
        &["lens.TransformMatrix"],
    )?;
    Ok(LensBrush {
        brush: connect(compositor, &factory, noise, behind)?,
        step,
    })
}

/// What every part of the glass does to the backdrop once it is blurred.
fn finish(glass: &Glass, backdrop: IGraphicsEffectSource, ceiling: f32) -> Result<IGraphicsEffect> {
    let mut color = effect::color_matrix(backdrop, saturation_matrix())?;
    if ceiling < 1.0 || glass.gamma != 1.0 || glass.floor > 0.0 {
        let range = ceiling - glass.floor;
        color = effect::gamma_transfer(color, range, glass.gamma, glass.floor)?;
    }
    let (r, g, b) = glass.tint.channels();
    let tint = effect::flood([
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        glass.tint_opacity,
    ])?;
    let grain = effect::opacity(effect::tile(source(h!("noise"))?)?, glass.noise_opacity)?;
    effect::composite(vec![color, tint, grain])?.cast()
}

fn factory(
    compositor: &Compositor,
    graph: &IGraphicsEffect,
    animatable: &[&str],
) -> Result<CompositionEffectFactory> {
    let factory = if animatable.is_empty() {
        compositor.CreateEffectFactory(graph)?
    } else {
        let names: Vec<HSTRING> = animatable.iter().map(|name| HSTRING::from(*name)).collect();
        compositor.CreateEffectFactoryWithProperties(
            graph,
            &windows_collections::IIterable::<HSTRING>::from(names),
        )?
    };
    // `Pending` is normal right after creation; the effect loads on its own.
    let status = factory.LoadStatus()?;
    if status != CompositionEffectFactoryLoadStatus::Success
        && status != CompositionEffectFactoryLoadStatus::Pending
    {
        factory.ExtendedError()?.ok()?;
        return Err(windows::Win32::Foundation::E_FAIL.into());
    }
    Ok(factory)
}

/// A brush of `factory` over what is `behind` and the noise.
fn connect(
    compositor: &Compositor,
    factory: &CompositionEffectFactory,
    noise: &CompositionDrawingSurface,
    behind: &CompositionBrush,
) -> Result<CompositionEffectBrush> {
    let brush = factory.CreateBrush()?;
    brush.SetSourceParameter(h!("backdrop"), behind)?;

    let grain_brush = compositor.CreateSurfaceBrushWithSurface(noise)?;
    // One noise texel per screen pixel.
    grain_brush.SetStretch(CompositionStretch::None)?;
    grain_brush.SetHorizontalAlignmentRatio(0.0)?;
    grain_brush.SetVerticalAlignmentRatio(0.0)?;
    brush.SetSourceParameter(h!("noise"), &grain_brush)?;
    Ok(brush)
}
