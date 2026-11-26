//! The island's visual tree and its shape springs.
//!
//! ```text
//! root                 fills the window
//! └── body             Size and Offset.Y are sprung; Offset.X follows Size
//!     ├── shadow       LayerVisual whose DropShadow follows the clipped caster
//!     ├── surface      clipped by the sprung rounded rectangle
//!     ├── edges        1 px inset stroke and top highlight
//!     └── content      same clip
//! ```
//!
//! Everything that moves is either a Composition spring or an expression bound
//! to one, so DWM runs the whole morph without the app.

use nutch_core::shape::{self, Layout, Target, Variant};
use nutch_core::tokens::motion::Spring;
use nutch_core::tokens::{Rgb, color};
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::UI::Composition::{
    CompositionAnimation, CompositionBrush, CompositionGeometry, CompositionMappingMode,
    CompositionObject, CompositionRoundedRectangleGeometry, Compositor, ContainerVisual,
    SpringScalarNaturalMotionAnimation, Visual,
};
use windows::core::{HSTRING, Interface, Result, h};
use windows_numerics::{Vector2, Vector3};

pub struct Island {
    root: ContainerVisual,
    body: ContainerVisual,
    clip_geometry: CompositionRoundedRectangleGeometry,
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
            .CreateColorBrushWithColor(crate::opaque(color::GLASS_FALLBACK))?
            .cast()?;

        // Shadow. The caster sits under the surface and is hidden by it.
        let shadow_layer = compositor.CreateLayerVisual()?;
        fill_parent(&shadow_layer.cast()?)?;
        let shadow = compositor.CreateDropShadow()?;
        shadow.SetColor(crate::opaque(color::SHADOW))?;
        shadow.SetOpacity(color::SHADOW_OPACITY)?;
        shadow.SetBlurRadius(color::SHADOW_BLUR * scale)?;
        shadow.SetOffset(Vector3 {
            X: 0.0,
            Y: color::SHADOW_OFFSET_Y * scale,
            Z: 0.0,
        })?;
        shadow_layer.SetShadow(&shadow)?;
        let caster = clipped_sprite(compositor, &clip_geometry, &fill)?;
        shadow_layer.Children()?.InsertAtTop(&caster)?;

        let surface = clipped_sprite(compositor, &clip_geometry, &fill)?;
        let edges = edges(compositor, &clip_geometry, &body, scale)?;

        let content = compositor.CreateContainerVisual()?;
        fill_parent(&content.cast()?)?;
        content.SetClip(&compositor.CreateGeometricClipWithGeometry(&clip_geometry)?)?;

        let children = body.Children()?;
        children.InsertAtTop(&shadow_layer)?;
        children.InsertAtTop(&surface)?;
        children.InsertAtTop(&edges)?;
        children.InsertAtTop(&content)?;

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
            clip_geometry,
            springs,
            canvas_width,
            scale,
            target: std::cell::Cell::new((target, variant)),
        })
    }

    pub fn visual(&self) -> &ContainerVisual {
        &self.root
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
) -> Result<windows::UI::Composition::SpriteVisual> {
    let sprite = compositor.CreateSpriteVisual()?;
    fill_parent(&sprite.cast()?)?;
    sprite.SetBrush(brush)?;
    sprite.SetClip(&compositor.CreateGeometricClipWithGeometry(geometry)?)?;
    Ok(sprite)
}

fn with_opacity(rgb: Rgb, opacity: f32) -> windows::UI::Color {
    let mut color = crate::opaque(rgb);
    color.A = (opacity * 255.0).round() as u8;
    color
}

/// The hairline stroke just inside the edge, plus a highlight that is strongest
/// along the top edge and fades out where the corners turn down.
fn edges(
    compositor: &Compositor,
    clip: &CompositionRoundedRectangleGeometry,
    body: &ContainerVisual,
    scale: f32,
) -> Result<windows::UI::Composition::ShapeVisual> {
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
            .CreateColorBrushWithColor(with_opacity(color::STROKE, color::STROKE_OPACITY))?,
    )?;
    stroke.SetStrokeThickness(thickness)?;
    shapes.Append(&stroke)?;

    let gradient = compositor.CreateLinearGradientBrush()?;
    gradient.SetMappingMode(CompositionMappingMode::Absolute)?;
    gradient.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
    // Fades out over one compact corner radius.
    gradient.SetEndPoint(Vector2 {
        X: 0.0,
        Y: Target::COMPACT.radius * scale,
    })?;
    let stops = gradient.ColorStops()?;
    stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(
        0.0,
        with_opacity(color::HIGHLIGHT, color::HIGHLIGHT_OPACITY),
    )?)?;
    stops.Append(
        &compositor
            .CreateColorGradientStopWithOffsetAndColor(1.0, with_opacity(color::HIGHLIGHT, 0.0))?,
    )?;
    let highlight = compositor.CreateSpriteShapeWithGeometry(&ring(thickness * 1.5)?)?;
    highlight.SetStrokeBrush(&gradient)?;
    highlight.SetStrokeThickness(thickness)?;
    shapes.Append(&highlight)?;

    Ok(visual)
}
