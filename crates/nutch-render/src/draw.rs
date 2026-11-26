//! Small building blocks of content: filled rounded rectangles, rings and
//! bitmaps. Sizes and positions are physical pixels.

use nutch_core::store::Pixels;
use nutch_core::tokens::Rgb;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionDrawingSurface, CompositionRoundedRectangleGeometry,
    CompositionStretch, Compositor, ShapeVisual, SpriteVisual,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;
use windows_numerics::Vector2;

use crate::graphics::{self, Graphics};

pub fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// A filled rounded rectangle whose size, color and radius can change.
pub struct Panel {
    pub visual: ShapeVisual,
    pub geometry: CompositionRoundedRectangleGeometry,
    pub brush: CompositionColorBrush,
}

impl Panel {
    pub fn new(
        compositor: &Compositor,
        width: f32,
        height: f32,
        radius: f32,
        color: Rgb,
        opacity: f32,
    ) -> Result<Self> {
        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        geometry.SetSize(v2(width, height))?;
        let radius = radius.min(width.min(height) / 2.0).max(0.0);
        geometry.SetCornerRadius(v2(radius, radius))?;
        let brush = compositor.CreateColorBrushWithColor(crate::with_opacity(color, opacity))?;
        let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
        shape.SetFillBrush(&brush)?;
        let visual = compositor.CreateShapeVisual()?;
        visual.SetSize(v2(width, height))?;
        visual.Shapes()?.Append(&shape)?;
        Ok(Self {
            visual,
            geometry,
            brush,
        })
    }

    pub fn set_color(&self, color: Rgb, opacity: f32) -> Result<()> {
        self.brush.SetColor(crate::with_opacity(color, opacity))
    }

    pub fn set_size(&self, width: f32, height: f32) -> Result<()> {
        self.geometry.SetSize(v2(width, height))?;
        self.visual.SetSize(v2(width, height))
    }
}

/// A solid lightning bolt filling a box of the given size: charging.
pub fn bolt(compositor: &Compositor, width: f32, height: f32, color: Rgb) -> Result<ShapeVisual> {
    // The outline, as fractions of the box.
    const POINTS: [(f32, f32); 6] = [
        (0.66, 0.0),
        (0.08, 0.58),
        (0.46, 0.58),
        (0.34, 1.0),
        (0.92, 0.42),
        (0.54, 0.42),
    ];
    let points = POINTS.map(|(x, y)| v2(x * width, y * height));
    let geometry = compositor.CreatePathGeometryWithPath(&crate::flare::polygon(&points)?)?;
    let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
    shape.SetFillBrush(&compositor.CreateColorBrushWithColor(crate::opaque(color))?)?;
    let visual = compositor.CreateShapeVisual()?;
    visual.SetSize(v2(width, height))?;
    visual.Shapes()?.Append(&shape)?;
    Ok(visual)
}

/// A ring that fills clockwise from the top: a track and the value over it.
pub struct Ring {
    pub visual: ShapeVisual,
    value: windows::UI::Composition::CompositionEllipseGeometry,
    brush: CompositionColorBrush,
}

impl Ring {
    pub fn new(
        compositor: &Compositor,
        diameter: f32,
        stroke: f32,
        track: (Rgb, f32),
        fill: Rgb,
    ) -> Result<Self> {
        let radius = (diameter - stroke) / 2.0;
        let center = v2(diameter / 2.0, diameter / 2.0);
        let visual = compositor.CreateShapeVisual()?;
        visual.SetSize(v2(diameter, diameter))?;
        let ellipse = |brush: &CompositionColorBrush| -> Result<_> {
            let geometry = compositor.CreateEllipseGeometry()?;
            geometry.SetCenter(center)?;
            geometry.SetRadius(v2(radius, radius))?;
            let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
            shape.SetStrokeBrush(brush)?;
            shape.SetStrokeThickness(stroke)?;
            visual.Shapes()?.Append(&shape)?;
            Ok(geometry)
        };
        ellipse(&compositor.CreateColorBrushWithColor(crate::with_opacity(track.0, track.1))?)?;
        let brush = compositor.CreateColorBrushWithColor(crate::opaque(fill))?;
        let value = ellipse(&brush)?;
        Ok(Self {
            visual,
            value,
            brush,
        })
    }

    pub fn set(&self, fraction: f32, color: Rgb) -> Result<()> {
        self.value.SetTrimEnd(fraction.clamp(0.0, 1.0))?;
        self.brush.SetColor(crate::opaque(color))
    }
}

/// A sprite showing a bitmap scaled to a rounded square or rectangle.
pub struct Bitmap {
    pub visual: SpriteVisual,
}

impl Bitmap {
    pub fn new(
        graphics: &Graphics,
        compositor: &Compositor,
        pixels: &Pixels,
        width: f32,
        height: f32,
        radius: f32,
    ) -> Result<Self> {
        let surface = surface_of(graphics, pixels, width, height)?;
        let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetSize(v2(width, height))?;
        visual.SetBrush(&brush)?;
        if radius > 0.0 {
            let geometry = compositor.CreateRoundedRectangleGeometry()?;
            geometry.SetSize(v2(width, height))?;
            geometry.SetCornerRadius(v2(radius, radius))?;
            visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&geometry)?)?;
        }
        Ok(Self { visual })
    }
}

/// Draws the bitmap once, scaled to the surface, so it is resampled well.
fn surface_of(
    graphics: &Graphics,
    pixels: &Pixels,
    width: f32,
    height: f32,
) -> Result<CompositionDrawingSurface> {
    let surface = graphics.surface(width, height)?;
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
        width: pixels.width,
        height: pixels.height,
    };
    if pixels.data.len() < pixels.width as usize * pixels.height as usize * 4 {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    }
    graphics::draw(&surface, |context, offset| {
        let target = D2D_RECT_F {
            left: offset.x as f32,
            top: offset.y as f32,
            right: offset.x as f32 + width,
            bottom: offset.y as f32 + height,
        };
        // SAFETY: `data` holds `size` BGRA pixels (checked above) and outlives
        // the call, which copies them.
        unsafe {
            context.SetDpi(96.0, 96.0);
            context.Clear(None);
            let bitmap = context.CreateBitmap(
                size,
                Some(pixels.data.as_ptr().cast()),
                pixels.width * 4,
                &properties,
            )?;
            context.DrawBitmap(
                &bitmap,
                Some(&target),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        }
        Ok(())
    })?;
    Ok(surface)
}
