//! Small building blocks of content: filled rounded rectangles, rings and
//! bitmaps. Sizes and positions are physical pixels.

use std::cell::Cell;

use nutch_core::store::Pixels;
use nutch_core::surface::{RIM_LIGHT, rim_direction};
use nutch_core::tokens::{self, Rgb};
use windows::UI::Composition::{
    CompositionColorBrush, CompositionColorGradientStop, CompositionDrawingSurface,
    CompositionEllipseGeometry, CompositionLinearGradientBrush, CompositionMappingMode,
    CompositionPathGeometry, CompositionRadialGradientBrush, CompositionRoundedRectangleGeometry,
    CompositionSpriteShape, CompositionStretch, CompositionStrokeCap, Compositor, ShapeVisual,
    SpriteVisual,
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
    /// Its own color; unused while it is filled with a shared brush.
    pub brush: CompositionColorBrush,
    shape: CompositionSpriteShape,
    /// The light of a piece of glass; see [`Panel::surface`].
    light: Option<Light>,
}

/// What makes a tile glass: a color that eases, and where the theme has them,
/// light falling on its upper half and caught by its edge. Both are shapes of
/// the tile's own visual and geometry, so they follow it wherever it springs.
struct Light {
    /// Each stop with its opacity while the tile shows.
    stops: Vec<(CompositionColorGradientStop, f32)>,
    /// What the tile is filled with, so that nothing starts over for a color
    /// it already has. `None` while a shared brush fills it.
    color: Cell<Option<(Rgb, f32)>>,
    shown: Cell<bool>,
}

/// Along the height of a tile, as (position, share of its opacity).
const SHEEN: [(f32, f32); 3] = [(0.0, 1.0), (0.55, 0.12), (1.0, 0.3)];
const EDGE: [(f32, f32); 4] = [(0.0, 1.0), (0.3, 0.3), (0.75, 0.16), (1.0, 0.5)];

impl Light {
    /// Adds the shapes the theme has over what `visual` has.
    fn new(
        compositor: &Compositor,
        visual: &ShapeVisual,
        geometry: &CompositionRoundedRectangleGeometry,
        color: (Rgb, f32),
    ) -> Result<Self> {
        let tile = tokens::get().color.tile.clone();
        let on = color.1 > 0.0;
        let mut stops = Vec::new();
        let mut gradient = |shares: &[(f32, f32)], most: f32| -> Result<_> {
            // Relative to the shape, so that it stretches along.
            let brush = compositor.CreateLinearGradientBrush()?;
            brush.SetStartPoint(v2(0.0, 0.0))?;
            brush.SetEndPoint(v2(0.0, 1.0))?;
            for &(offset, share) in shares {
                let opacity = most * share;
                let stop = compositor.CreateColorGradientStopWithOffsetAndColor(
                    offset,
                    crate::with_opacity(tile.color, if on { opacity } else { 0.0 }),
                )?;
                brush.ColorStops()?.Append(&stop)?;
                stops.push((stop, opacity));
            }
            Ok(brush)
        };
        if tile.sheen > 0.0 {
            let sheen = compositor.CreateSpriteShapeWithGeometry(geometry)?;
            sheen.SetFillBrush(&gradient(&SHEEN, tile.sheen)?)?;
            visual.Shapes()?.Append(&sheen)?;
        }
        if tile.rim > 0.0 {
            let edge = compositor.CreateSpriteShapeWithGeometry(geometry)?;
            edge.SetStrokeBrush(&gradient(&EDGE, tile.rim)?)?;
            // The visual cuts the outer half of the line off.
            edge.SetStrokeThickness(2.0)?;
            visual.Shapes()?.Append(&edge)?;
        }
        Ok(Self {
            stops,
            color: Cell::new(Some(color)),
            shown: Cell::new(on),
        })
    }

    fn show(&self, on: bool) -> Result<()> {
        if self.shown.replace(on) == on {
            return Ok(());
        }
        let t = tokens::get();
        for (stop, opacity) in &self.stops {
            let color = crate::with_opacity(t.color.tile.color, if on { *opacity } else { 0.0 });
            crate::anim::color_of(stop, color, t.motion.duration.instant)?;
        }
        Ok(())
    }
}

/// The accent, as brushes every accent fill shares, so that a new accent
/// reaches all of them at once.
pub struct Accents {
    pub solid: CompositionColorBrush,
    /// At `accent_tile_opacity`.
    pub soft: CompositionColorBrush,
}

impl Accents {
    pub fn new(compositor: &Compositor) -> Result<Self> {
        Ok(Self {
            solid: compositor.CreateColorBrush()?,
            soft: compositor.CreateColorBrush()?,
        })
    }

    /// Takes the color at once, or eases to it over `ease_ms`.
    pub fn set(&self, color: Rgb, soft: f32, ease_ms: Option<u64>) -> Result<()> {
        for (brush, opacity) in [(&self.solid, 1.0), (&self.soft, soft)] {
            let color = crate::with_opacity(color, opacity);
            match ease_ms {
                Some(ms) => crate::anim::color(brush, color, ms)?,
                None => brush.SetColor(color)?,
            }
        }
        Ok(())
    }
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
            shape,
            light: None,
        })
    }

    /// A tile, card or button: in a theme whose tiles are glass
    /// (`color.tile.sheen` and `rim`) or whose controls answer as glass
    /// (`color.glass.touch`) its color eases; otherwise the same as
    /// [`Panel::new`].
    pub fn surface(
        compositor: &Compositor,
        width: f32,
        height: f32,
        radius: f32,
        color: Rgb,
        opacity: f32,
    ) -> Result<Self> {
        let mut panel = Self::new(compositor, width, height, radius, color, opacity)?;
        let theme = &tokens::get().color;
        if theme.tile.is_glass() || theme.glass.touch.on() {
            let color = (color, opacity);
            panel.light = Some(Light::new(
                compositor,
                &panel.visual,
                &panel.geometry,
                color,
            )?);
        }
        Ok(panel)
    }

    pub fn set_color(&self, color: Rgb, opacity: f32) -> Result<()> {
        if let Some(light) = &self.light {
            let before = light.color.replace(Some((color, opacity)));
            if before == Some((color, opacity)) {
                return Ok(());
            }
            light.show(opacity > 0.0)?;
            self.shape.SetFillBrush(&self.brush)?;
            let to = crate::with_opacity(color, opacity);
            let instant = tokens::get().motion.duration.instant;
            return crate::anim::color(&self.brush, to, instant);
        }
        self.brush.SetColor(crate::with_opacity(color, opacity))?;
        self.shape.SetFillBrush(&self.brush)
    }

    /// Fills it with a shared brush until [`Panel::set_color`].
    pub fn fill_with(&self, brush: &CompositionColorBrush) -> Result<()> {
        if let Some(light) = &self.light {
            light.color.set(None);
            light.show(true)?;
        }
        self.shape.SetFillBrush(brush)
    }

    pub fn set_size(&self, width: f32, height: f32) -> Result<()> {
        self.geometry.SetSize(v2(width, height))?;
        self.visual.SetSize(v2(width, height))
    }
}

/// A rounded rectangle that is only a line, `stroke` wide and inside the box
/// of the given size.
pub fn outline(
    compositor: &Compositor,
    size: (f32, f32),
    radius: f32,
    stroke: f32,
    color: (Rgb, f32),
) -> Result<ShapeVisual> {
    let geometry = compositor.CreateRoundedRectangleGeometry()?;
    let half = stroke / 2.0;
    geometry.SetOffset(v2(half, half))?;
    geometry.SetSize(v2(size.0 - stroke, size.1 - stroke))?;
    geometry.SetCornerRadius(v2(radius - half, radius - half))?;
    let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
    let brush = compositor.CreateColorBrushWithColor(crate::with_opacity(color.0, color.1))?;
    shape.SetStrokeBrush(&brush)?;
    shape.SetStrokeThickness(stroke)?;
    let visual = compositor.CreateShapeVisual()?;
    visual.SetSize(v2(size.0, size.1))?;
    visual.Shapes()?.Append(&shape)?;
    Ok(visual)
}

/// The lit edge of a small piece of glass whose size can change.
pub struct Rim {
    pub visual: ShapeVisual,
    geometry: CompositionRoundedRectangleGeometry,
    light: CompositionLinearGradientBrush,
    stroke: f32,
}

impl Rim {
    pub fn new(compositor: &Compositor, stroke: f32, color: (Rgb, f32)) -> Result<Self> {
        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        let light = compositor.CreateLinearGradientBrush()?;
        light.SetMappingMode(CompositionMappingMode::Absolute)?;
        light.SetStartPoint(v2(0.0, 0.0))?;
        for (offset, share) in RIM_LIGHT {
            light
                .ColorStops()?
                .Append(&compositor.CreateColorGradientStopWithOffsetAndColor(
                    offset,
                    crate::with_opacity(color.0, color.1 * share),
                )?)?;
        }
        let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
        shape.SetStrokeBrush(&light)?;
        shape.SetStrokeThickness(stroke)?;
        let visual = compositor.CreateShapeVisual()?;
        visual.Shapes()?.Append(&shape)?;
        Ok(Self {
            visual,
            geometry,
            light,
            stroke,
        })
    }

    pub fn set(&self, width: f32, height: f32, radius: f32) -> Result<()> {
        let half = self.stroke / 2.0;
        self.visual.SetSize(v2(width, height))?;
        self.geometry.SetOffset(v2(half, half))?;
        self.geometry
            .SetSize(v2(width - self.stroke, height - self.stroke))?;
        let radius = (radius - half).max(0.0);
        self.geometry.SetCornerRadius(v2(radius, radius))?;
        let (x, y) = rim_direction(width, height);
        self.light.SetEndPoint(v2(x, y))
    }
}

/// Light that spreads through a control from a point, inside its shape.
pub struct Glow {
    pub visual: SpriteVisual,
    light: CompositionRadialGradientBrush,
    clip: CompositionRoundedRectangleGeometry,
}

impl Glow {
    pub fn new(compositor: &Compositor, color: Rgb, opacity: f32) -> Result<Self> {
        let light = compositor.CreateRadialGradientBrush()?;
        light.SetMappingMode(CompositionMappingMode::Absolute)?;
        for (offset, share) in [(0.0, 1.0), (0.5, 0.4), (1.0, 0.0)] {
            light
                .ColorStops()?
                .Append(&compositor.CreateColorGradientStopWithOffsetAndColor(
                    offset,
                    crate::with_opacity(color, opacity * share),
                )?)?;
        }
        let clip = compositor.CreateRoundedRectangleGeometry()?;
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetBrush(&light)?;
        visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&clip)?)?;
        Ok(Self {
            visual,
            light,
            clip,
        })
    }

    pub fn set(&self, width: f32, height: f32, radius: f32) -> Result<()> {
        self.visual.SetSize(v2(width, height))?;
        self.clip.SetSize(v2(width, height))?;
        self.clip.SetCornerRadius(v2(radius, radius))
    }

    /// Puts the light at a point, at once: it is under the pointer, not on its
    /// way there.
    pub fn put(&self, x: f32, y: f32) -> Result<()> {
        self.light.SetEllipseCenter(v2(x, y))
    }

    /// Spreads or gathers the light over `ms`, or at once.
    pub fn reach(&self, radius: f32, ms: u64) -> Result<()> {
        for axis in ["EllipseRadius.X", "EllipseRadius.Y"] {
            if ms == 0 {
                crate::anim::snap(&self.light, axis, radius, 0)?;
            } else {
                crate::anim::ease(&self.light, axis, None, radius, 0, ms)?;
            }
        }
        Ok(())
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

/// The share of the ring a sweep covers, and one turn of it.
const SWEEP: f32 = 0.25;
const SWEEP_MS: u64 = 1200;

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

    /// Turns a short arc around the ring, or stops it; [`Ring::set`] then
    /// says what the ring holds again. Under reduced motion the arc stands.
    pub fn sweep(&self, on: bool) -> Result<()> {
        if on {
            self.value.SetTrimEnd(SWEEP)?;
            if !nutch_core::tokens::get().motion.reduced {
                crate::anim::cycle(&self.value, "TrimOffset", &[0.0, 1.0], SWEEP_MS, 0)?;
            }
            return Ok(());
        }
        crate::anim::stop(&self.value, "TrimOffset")?;
        self.value.SetTrimOffset(0.0)
    }

    pub fn set(&self, fraction: f32, color: Rgb) -> Result<()> {
        self.value.SetTrimEnd(fraction.clamp(0.0, 1.0))?;
        self.brush.SetColor(crate::opaque(color))
    }
}

/// A large ring with round ends, lit clockwise from the top, its color
/// running from one end of the circle to the other.
pub struct Dial {
    pub visual: ShapeVisual,
    value: CompositionEllipseGeometry,
    /// The share of the circle the two round ends take.
    ends: f32,
}

impl Dial {
    pub fn new(
        compositor: &Compositor,
        diameter: f32,
        stroke: f32,
        track: (Rgb, f32),
        fill: (Rgb, Rgb),
    ) -> Result<Self> {
        let radius = (diameter - stroke) / 2.0;
        let middle = diameter / 2.0;
        let visual = compositor.CreateShapeVisual()?;
        visual.SetSize(v2(diameter, diameter))?;
        visual.SetCenterPoint(crate::anim::center_point(middle, middle))?;
        let ellipse = || -> Result<_> {
            let geometry = compositor.CreateEllipseGeometry()?;
            geometry.SetCenter(v2(middle, middle))?;
            geometry.SetRadius(v2(radius, radius))?;
            let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
            shape.SetStrokeThickness(stroke)?;
            visual.Shapes()?.Append(&shape)?;
            Ok((geometry, shape))
        };
        let (_, back) = ellipse()?;
        let track = crate::with_opacity(track.0, track.1);
        back.SetStrokeBrush(&compositor.CreateColorBrushWithColor(track)?)?;
        let (value, front) = ellipse()?;
        let color = compositor.CreateLinearGradientBrush()?;
        color.SetMappingMode(CompositionMappingMode::Absolute)?;
        color.SetStartPoint(v2(0.0, 0.0))?;
        color.SetEndPoint(v2(diameter, diameter))?;
        for (offset, stop) in [(0.0, fill.0), (1.0, fill.1)] {
            color.ColorStops()?.Append(
                &compositor
                    .CreateColorGradientStopWithOffsetAndColor(offset, crate::opaque(stop))?,
            )?;
        }
        front.SetStrokeBrush(&color)?;
        front.SetStrokeStartCap(CompositionStrokeCap::Round)?;
        front.SetStrokeEndCap(CompositionStrokeCap::Round)?;
        Ok(Self {
            visual,
            value,
            ends: stroke / (std::f32::consts::TAU * radius),
        })
    }

    /// Closes the circle.
    pub fn fill(&self) -> Result<()> {
        self.value.SetTrimEnd(1.0)
    }

    /// Where the line ends for `fraction`, so that the round ends show a gap
    /// from the first moment.
    fn end(&self, fraction: f32) -> f32 {
        fraction.clamp(0.0, 1.0) * (1.0 - self.ends)
    }

    pub fn set(&self, fraction: f32) -> Result<()> {
        self.value.SetTrimEnd(self.end(fraction))
    }

    /// Empties it from `fraction` in `duration_ms`, all in DWM.
    pub fn drain(&self, fraction: f32, duration_ms: u64) -> Result<()> {
        crate::anim::linear(&self.value, "TrimEnd", self.end(fraction), 0.0, duration_ms)
    }
}

/// A line through samples with a dot on the newest.
pub struct Sparkline {
    pub visual: ShapeVisual,
    line: CompositionPathGeometry,
    dot: CompositionEllipseGeometry,
    /// Room around the line, so that its stroke and dot are not cut off.
    inset: f32,
}

impl Sparkline {
    /// `size` is the box of the samples; the visual is [`Sparkline::inset`]
    /// larger on every side.
    pub fn new(
        compositor: &Compositor,
        size: (f32, f32),
        stroke: f32,
        dot: f32,
        color: Rgb,
    ) -> Result<Self> {
        let inset = (dot / 2.0).max(stroke).ceil();
        let visual = compositor.CreateShapeVisual()?;
        visual.SetSize(v2(size.0 + 2.0 * inset, size.1 + 2.0 * inset))?;
        let brush = compositor.CreateColorBrushWithColor(crate::opaque(color))?;
        let line = compositor.CreatePathGeometry()?;
        let stroked = compositor.CreateSpriteShapeWithGeometry(&line)?;
        stroked.SetStrokeBrush(&brush)?;
        stroked.SetStrokeThickness(stroke)?;
        visual.Shapes()?.Append(&stroked)?;
        let point = compositor.CreateEllipseGeometry()?;
        point.SetRadius(v2(0.0, 0.0))?;
        let filled = compositor.CreateSpriteShapeWithGeometry(&point)?;
        filled.SetFillBrush(&brush)?;
        visual.Shapes()?.Append(&filled)?;
        Ok(Self {
            visual,
            line,
            dot: point,
            inset,
        })
    }

    /// Shows `points`, relative to the box of the samples; the last gets a dot
    /// of `dot` pixels across.
    pub fn set(&self, points: &[(f32, f32)], dot: f32) -> Result<()> {
        let points: Vec<Vector2> = points
            .iter()
            .map(|&(x, y)| v2(x + self.inset, y + self.inset))
            .collect();
        let radius = match points.last() {
            Some(&last) => {
                self.dot.SetCenter(last)?;
                dot / 2.0
            }
            None => 0.0,
        };
        self.dot.SetRadius(v2(radius, radius))?;
        if points.len() > 1 {
            self.line.SetPath(&crate::flare::polyline(&points)?)?;
        }
        // One point is only its dot.
        self.visual.SetIsVisible(!points.is_empty())
    }

    pub fn inset(&self) -> f32 {
        self.inset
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
