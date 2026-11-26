//! The island's visual tree and its shape springs.
//!
//! ```text
//! root                 fills the window
//! ├── shadow           follows the body; draws only a DropShadow, shaped by a
//! │                    visual surface of the same rounded rectangle
//! ├── body             Size and Offset.Y are sprung; Offset.X follows Size
//! │   ├── surface      solid fill, clipped by the sprung rounded rectangle
//! │   ├── acrylic      the same, cross-faded over the solid fill
//! │   ├── edges        1 px inset stroke and top highlight
//! │   └── content      same clip
//! └── flares           the notch's outward top corners; see `flare`
//! ```
//!
//! Everything that moves is either a Composition spring or an expression bound
//! to one, so DWM runs the whole morph without the app.

use nutch_core::shape::{self, Layout, Target, Variant};
use nutch_core::tokens::{self, Spring};
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::UI::Composition::{
    CompositionAnimation, CompositionBrush, CompositionGeometry, CompositionMappingMode,
    CompositionObject, CompositionRoundedRectangleGeometry, Compositor, ContainerVisual,
    SpringScalarNaturalMotionAnimation, SpriteVisual, Visual,
};
use windows::core::{HSTRING, Interface, Result, h};
use windows_numerics::{Vector2, Vector3};

use crate::draw::Panel;
use crate::flare;

pub struct Island {
    root: ContainerVisual,
    body: ContainerVisual,
    content: ContainerVisual,
    /// The bar that shows a push against the screen edge charging.
    charge: Panel,
    clip_geometry: CompositionRoundedRectangleGeometry,
    /// Cross-faded over the solid fill: the body's sprite and the flares'.
    /// Empty when the effect could not be built.
    acrylic: Vec<SpriteVisual>,
    /// `Size.X`, `Size.Y` and `Offset.Y` of the body, then both channels of
    /// the clip's corner radius. Each animation object is reused: restarting it
    /// on the same property keeps the current value and velocity.
    springs: [SpringScalarNaturalMotionAnimation; 5],
    canvas_width: f32,
    scale: f32,
    target: std::cell::Cell<(Target, Variant)>,
}

impl Island {
    /// `canvas_width` is the window width in physical pixels. The island starts
    /// at `target` without animating.
    pub fn new(
        compositor: &Compositor,
        canvas_width: f32,
        scale: f32,
        target: Target,
        variant: Variant,
        acrylic_brush: Option<&CompositionBrush>,
    ) -> Result<Self> {
        let layout = shape::layout(target, variant, canvas_width, scale);

        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;

        let body = compositor.CreateContainerVisual()?;
        body.SetSize(size_of_layout(layout))?;
        body.SetOffset(Vector3 {
            X: (canvas_width - layout.width) / 2.0,
            Y: layout.top,
            Z: 0.0,
        })?;
        root.Children()?.InsertAtTop(&body)?;

        let clip_geometry = compositor.CreateRoundedRectangleGeometry()?;
        clip_geometry.SetSize(size_of_layout(layout))?;
        clip_geometry.SetCornerRadius(uniform(layout.radius))?;
        bind(
            compositor,
            &clip_geometry,
            h!("Size"),
            "body.Size",
            &[("body", &body.cast()?)],
        )?;
        center(compositor, &body, canvas_width)?;

        let fill: CompositionBrush = compositor
            .CreateColorBrushWithColor(crate::opaque(tokens::get().color.glass.fallback))?
            .cast()?;

        root.Children()?
            .InsertAtBottom(&shadow(compositor, &body, &clip_geometry, scale)?)?;

        let surface = clipped_sprite(compositor, &clip_geometry, &fill)?;
        let edges = edges(compositor, &clip_geometry, &body, scale)?;

        let content = compositor.CreateContainerVisual()?;
        fill_parent(&content.cast()?)?;
        content.SetClip(&compositor.CreateGeometricClipWithGeometry(&clip_geometry)?)?;

        let children = body.Children()?;
        children.InsertAtTop(&surface)?;
        let mut acrylic = Vec::new();
        if let Some(brush) = acrylic_brush {
            let sprite = clipped_sprite(compositor, &clip_geometry, brush)?;
            sprite.SetOpacity(0.0)?;
            children.InsertAtTop(&sprite)?;
            acrylic.push(sprite);
        }
        children.InsertAtTop(&edges)?;
        children.InsertAtTop(&content)?;
        let ink = tokens::get().color.ink.primary;
        let charge = Panel::new(compositor, 1.0, 1.0, 100.0, ink, 1.0)?;
        charge.visual.SetOpacity(0.0)?;
        children.InsertAtTop(&charge.visual)?;

        let brushes: Vec<&CompositionBrush> = std::iter::once(&fill).chain(acrylic_brush).collect();
        for side in [flare::Side::Left, flare::Side::Right] {
            let mut flare = flare::add(compositor, &root, &body, &brushes, side, scale)?;
            if acrylic_brush.is_some()
                && let Some(sprite) = flare.fills.pop()
            {
                sprite.SetOpacity(0.0)?;
                acrylic.push(sprite);
            }
        }

        let spring = |property: &HSTRING| -> Result<SpringScalarNaturalMotionAnimation> {
            let animation = compositor.CreateSpringScalarAnimation()?;
            animation.SetTarget(property)?;
            Ok(animation)
        };
        let springs = [
            spring(h!("Size.X"))?,
            spring(h!("Size.Y"))?,
            spring(h!("Offset.Y"))?,
            spring(h!("CornerRadius.X"))?,
            spring(h!("CornerRadius.Y"))?,
        ];

        Ok(Self {
            root,
            body,
            content,
            charge,
            clip_geometry,
            acrylic,
            springs,
            canvas_width,
            scale,
            target: std::cell::Cell::new((target, variant)),
        })
    }

    pub fn compositor(&self) -> Result<Compositor> {
        self.root.Compositor()
    }

    /// Where content goes: the size of the island and clipped to it.
    pub fn content(&self) -> &ContainerVisual {
        &self.content
    }

    /// The animated rectangle, for expressions that follow it.
    pub fn body(&self) -> Result<CompositionObject> {
        self.body.cast()
    }

    /// The shape the island has, or is morphing to.
    pub fn target_layout(&self) -> (Layout, Variant) {
        let (target, variant) = self.target.get();
        let layout = shape::layout(target, variant, self.canvas_width, self.scale);
        (layout, variant)
    }

    /// Whether the island is drawn at all.
    pub fn set_shown(&self, shown: bool) -> Result<()> {
        crate::anim::stop(&self.root, "Opacity")?;
        self.root.SetOpacity(if shown { 1.0 } else { 0.0 })
    }

    /// Fades the whole island to `opacity` (ghost mode, and back).
    pub fn fade(&self, opacity: f32) -> Result<()> {
        let duration = tokens::get().motion.ghost_fade_ms;
        crate::anim::ease(&self.root, "Opacity", None, opacity, 0, duration)
    }

    /// Slides the island above the screen edge, or back.
    pub fn set_stashed(&self, stashed: bool) -> Result<()> {
        let t = tokens::get();
        let (layout, _) = self.target_layout();
        let shadow = &t.color.glass.shadow;
        let away = if stashed {
            -(layout.top.max(0.0) + layout.height + (shadow.offset_y + shadow.blur) * self.scale)
        } else {
            0.0
        };
        if !stashed {
            crate::anim::ease(&self.charge.visual, "Opacity", None, 0.0, 0, 80)?;
            crate::anim::spring(&self.root, "Scale.X", 1.0, t.motion.spring.pop)?;
        }
        crate::anim::spring(&self.root, "Offset.Y", away, t.motion.spring.morph)
    }

    /// While the pointer pushes against the screen edge, the lip of a stashed
    /// island gives way: over `duration_ms` it comes down, stretches past its
    /// width and a bright bar grows in it, so the push can be seen charging.
    /// Without a push it goes back out of sight.
    pub fn press(&self, pressing: bool, duration_ms: u64) -> Result<()> {
        // How much of it shows at the end of the push, its width from start to
        // end, and the bar: its size and distance from the lip's edge.
        const LIP: f32 = 24.0;
        const NARROW: f32 = 0.35;
        const WIDE: f32 = 1.15;
        const BAR: (f32, f32) = (120.0, 5.0);
        const BAR_INSET: f32 = 8.0;
        if !pressing {
            let spring = tokens::get().motion.spring.morph;
            crate::anim::ease(&self.charge.visual, "Opacity", None, 0.0, 0, 80)?;
            crate::anim::spring(&self.root, "Scale.X", 1.0, spring)?;
            return self.set_stashed(true);
        }
        let (layout, _) = self.target_layout();
        self.root.SetCenterPoint(Vector3 {
            X: self.canvas_width / 2.0,
            Y: 0.0,
            Z: 0.0,
        })?;
        let hidden = layout.top.max(0.0) + layout.height;
        let down = (LIP * self.scale).round() - hidden;
        crate::anim::ease(&self.root, "Offset.Y", Some(-hidden), down, 0, duration_ms)?;
        crate::anim::ease(&self.root, "Scale.X", Some(NARROW), WIDE, 0, duration_ms)?;

        let (width, height) = ((BAR.0 * self.scale).round(), (BAR.1 * self.scale).round());
        let y = layout.height - (BAR_INSET * self.scale).round() - height;
        self.charge.set_size(width, height)?;
        self.charge.visual.SetOffset(Vector3 {
            X: ((layout.width - width) / 2.0).round(),
            Y: y,
            Z: 0.0,
        })?;
        self.charge.visual.SetCenterPoint(Vector3 {
            X: width / 2.0,
            Y: height / 2.0,
            Z: 0.0,
        })?;
        self.charge.visual.SetOpacity(1.0)?;
        crate::anim::ease(
            &self.charge.visual,
            "Scale.X",
            Some(0.1),
            1.0,
            0,
            duration_ms,
        )
    }

    pub fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    /// Shows the acrylic or the solid surface. Without an acrylic brush the
    /// surface stays solid.
    pub fn set_acrylic(&self, on: bool, animate: bool) -> Result<()> {
        let Some(first) = self.acrylic.first() else {
            return Ok(());
        };
        let opacity = if on { 1.0 } else { 0.0 };
        if !animate {
            return self
                .acrylic
                .iter()
                .try_for_each(|sprite| sprite.SetOpacity(opacity));
        }
        let compositor = first.Compositor()?;
        let motion = &tokens::get().motion;
        let [x1, y1, x2, y2] = motion.easing.standard;
        let easing = compositor
            .CreateCubicBezierEasingFunction(Vector2 { X: x1, Y: y1 }, Vector2 { X: x2, Y: y2 })?;
        let fade = compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrameWithEasingFunction(1.0, opacity, &easing)?;
        fade.SetDuration(TimeSpan {
            Duration: motion.duration.base as i64 * 10_000,
        })?;
        self.acrylic.iter().try_for_each(|sprite| {
            sprite
                .cast::<CompositionObject>()?
                .StartAnimation(h!("Opacity"), &fade)
        })
    }

    /// Morphs to a new size and radius. Safe to call mid-flight.
    pub fn set_target(&self, target: Target, spring: Spring) -> Result<()> {
        let (_, variant) = self.target.get();
        self.target.set((target, variant));
        self.animate(spring)
    }

    /// Morphs between the pill and the notch.
    pub fn set_variant(&self, variant: Variant, spring: Spring) -> Result<()> {
        let (target, _) = self.target.get();
        self.target.set((target, variant));
        self.animate(spring)
    }

    fn animate(&self, spring: Spring) -> Result<()> {
        let (target, variant) = self.target.get();
        let layout = shape::layout(target, variant, self.canvas_width, self.scale);
        let period = TimeSpan {
            // 100 ns units.
            Duration: (spring.period * 1.0e7).round() as i64,
        };

        let finals = [
            layout.width,
            layout.height,
            layout.top,
            layout.radius,
            layout.radius,
        ];
        for (index, (animation, value)) in self.springs.iter().zip(finals).enumerate() {
            animation.SetDampingRatio(spring.damping)?;
            animation.SetPeriod(period)?;
            let value: IReference<f32> = PropertyValue::CreateSingle(value)?.cast()?;
            animation.SetFinalValue(&value)?;
            let object: CompositionObject = if index < 3 {
                self.body.cast()?
            } else {
                self.clip_geometry.cast()?
            };
            object.StartAnimationGroup(&animation.cast::<CompositionAnimation>()?)?;
        }
        Ok(())
    }
}

fn size_of_layout(layout: Layout) -> Vector2 {
    Vector2 {
        X: layout.width,
        Y: layout.height,
    }
}

fn uniform(value: f32) -> Vector2 {
    Vector2 { X: value, Y: value }
}

/// Binds `property` of `object` to an expression over other objects.
fn bind<T: Interface>(
    compositor: &Compositor,
    object: &T,
    property: &HSTRING,
    expression: &str,
    references: &[(&str, &CompositionObject)],
) -> Result<()> {
    let animation = compositor.CreateExpressionAnimationWithExpression(&expression.into())?;
    for (name, reference) in references {
        animation.SetReferenceParameter(&(*name).into(), *reference)?;
    }
    object
        .cast::<CompositionObject>()?
        .StartAnimation(property, &animation)
}

/// Keeps `body` horizontally centered while its width springs.
fn center(compositor: &Compositor, body: &ContainerVisual, canvas_width: f32) -> Result<()> {
    let expression =
        compositor.CreateExpressionAnimationWithExpression(h!("(canvas - body.Size.X) / 2"))?;
    expression.SetScalarParameter(h!("canvas"), canvas_width)?;
    expression.SetReferenceParameter(h!("body"), body)?;
    body.StartAnimation(h!("Offset.X"), &expression)
}

fn fill_parent(visual: &Visual) -> Result<()> {
    visual.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })
}

fn clipped_sprite(
    compositor: &Compositor,
    geometry: &CompositionRoundedRectangleGeometry,
    brush: &CompositionBrush,
) -> Result<SpriteVisual> {
    let sprite = compositor.CreateSpriteVisual()?;
    fill_parent(&sprite.cast()?)?;
    sprite.SetBrush(brush)?;
    sprite.SetClip(&compositor.CreateGeometricClipWithGeometry(geometry)?)?;
    Ok(sprite)
}

/// A sprite that paints nothing but a drop shadow in the island's shape. It sits
/// outside the body so that no parent bounds cut the blur off.
fn shadow(
    compositor: &Compositor,
    body: &ContainerVisual,
    clip: &CompositionRoundedRectangleGeometry,
    scale: f32,
) -> Result<SpriteVisual> {
    let color = tokens::get().color.glass.clone();
    let body_object: CompositionObject = body.cast()?;
    let follow_body = |object: &CompositionObject, property: &HSTRING, expression: &str| {
        bind(
            compositor,
            object,
            property,
            expression,
            &[("body", &body_object)],
        )
    };

    // The shape, drawn off screen to serve as the shadow's mask.
    let geometry = compositor.CreateRoundedRectangleGeometry()?;
    follow_body(&geometry.cast()?, h!("Size"), "body.Size")?;
    bind(
        compositor,
        &geometry,
        h!("CornerRadius"),
        "clip.CornerRadius",
        &[("clip", &clip.cast()?)],
    )?;
    let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
    shape
        .SetFillBrush(&compositor.CreateColorBrushWithColor(crate::opaque(color.shadow.color))?)?;
    let drawing = compositor.CreateShapeVisual()?;
    drawing.Shapes()?.Append(&shape)?;
    follow_body(&drawing.cast()?, h!("Size"), "body.Size")?;

    let mask = compositor.CreateVisualSurface()?;
    mask.SetSourceVisual(&drawing)?;
    follow_body(&mask.cast()?, h!("SourceSize"), "body.Size")?;

    let shadow = compositor.CreateDropShadow()?;
    shadow.SetColor(crate::opaque(color.shadow.color))?;
    shadow.SetOpacity(color.shadow.opacity)?;
    shadow.SetBlurRadius(color.shadow.blur * scale)?;
    shadow.SetOffset(Vector3 {
        X: 0.0,
        Y: color.shadow.offset_y * scale,
        Z: 0.0,
    })?;
    shadow.SetMask(&compositor.CreateSurfaceBrushWithSurface(&mask)?)?;

    let sprite = compositor.CreateSpriteVisual()?;
    sprite.SetShadow(&shadow)?;
    follow_body(&sprite.cast()?, h!("Size"), "body.Size")?;
    follow_body(&sprite.cast()?, h!("Offset"), "body.Offset")?;
    Ok(sprite)
}

/// The hairline stroke just inside the edge, plus a highlight that is strongest
/// along the top edge and fades out where the corners turn down.
fn edges(
    compositor: &Compositor,
    clip: &CompositionRoundedRectangleGeometry,
    body: &ContainerVisual,
    scale: f32,
) -> Result<windows::UI::Composition::ShapeVisual> {
    let t = tokens::get();
    let color = &t.color.glass;
    let thickness = scale.round().max(1.0);
    let visual = compositor.CreateShapeVisual()?;
    fill_parent(&visual.cast()?)?;
    let shapes = visual.Shapes()?;

    // `inset` is how far the center line of the stroke sits inside the edge.
    let ring = |inset: f32| -> Result<CompositionGeometry> {
        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        geometry.SetOffset(uniform(inset))?;
        let size =
            compositor.CreateExpressionAnimationWithExpression(h!("body.Size - Vector2(d, d)"))?;
        size.SetReferenceParameter(h!("body"), body)?;
        size.SetScalarParameter(h!("d"), 2.0 * inset)?;
        geometry.StartAnimation(h!("Size"), &size)?;
        let radius = compositor
            .CreateExpressionAnimationWithExpression(h!("clip.CornerRadius - Vector2(i, i)"))?;
        radius.SetReferenceParameter(h!("clip"), clip)?;
        radius.SetScalarParameter(h!("i"), inset)?;
        geometry.StartAnimation(h!("CornerRadius"), &radius)?;
        geometry.cast()
    };

    let stroke = compositor.CreateSpriteShapeWithGeometry(&ring(thickness / 2.0)?)?;
    stroke.SetStrokeBrush(
        &compositor
            .CreateColorBrushWithColor(crate::with_opacity(color.stroke, color.stroke_opacity))?,
    )?;
    stroke.SetStrokeThickness(thickness)?;
    shapes.Append(&stroke)?;

    let gradient = compositor.CreateLinearGradientBrush()?;
    gradient.SetMappingMode(CompositionMappingMode::Absolute)?;
    gradient.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
    // Fades out over one compact corner radius.
    gradient.SetEndPoint(Vector2 {
        X: 0.0,
        Y: t.size.compact.height / 2.0 * scale,
    })?;
    let stops = gradient.ColorStops()?;
    stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(
        0.0,
        crate::with_opacity(color.highlight, color.highlight_opacity),
    )?)?;
    stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(
        1.0,
        crate::with_opacity(color.highlight, 0.0),
    )?)?;
    let highlight = compositor.CreateSpriteShapeWithGeometry(&ring(thickness * 1.5)?)?;
    highlight.SetStrokeBrush(&gradient)?;
    highlight.SetStrokeThickness(thickness)?;
    shapes.Append(&highlight)?;

    Ok(visual)
}
