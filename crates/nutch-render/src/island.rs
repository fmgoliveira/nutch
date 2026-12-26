//! The island's visual tree and its shape springs.
//!
//! ```text
//! root                 fills the window
//! ├── shadow           follows the body; draws only a DropShadow, shaped by a
//! │                    visual surface of the same rounded rectangle
//! ├── body             Size and Offset.Y are sprung; Offset.X follows Size
//! │   ├── surface      solid fill, clipped by the sprung rounded rectangle
//! │   ├── acrylic      the same, cross-faded over the solid fill; with a lens,
//! │   │                nested steps of it from the edge in
//! │   ├── tint         a wash of color over either, clear unless set
//! │   ├── edges        1 px inset stroke and top highlight
//! │   └── content      same clip
//! └── flares           the notch's outward top corners; see `flare`
//! ```
//!
//! Everything that moves is either a Composition spring or an expression bound
//! to one, so DWM runs the whole morph without the app.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nutch_core::shape::{self, Layout, Target, Variant};
use nutch_core::surface::lens_rings;
use nutch_core::tokens::{self, Rgb, Spring};
use windows::Foundation::{IReference, PropertyValue, TimeSpan, TypedEventHandler};
use windows::UI::Composition::{
    CompositionAnimation, CompositionBatchTypes, CompositionBrush, CompositionColorBrush,
    CompositionGeometry, CompositionMappingMode, CompositionObject,
    CompositionRoundedRectangleGeometry, CompositionStretch, CompositionVisualSurface, Compositor,
    ContainerVisual, SpringScalarNaturalMotionAnimation, SpriteVisual, Visual,
};
use windows::core::{HSTRING, IInspectable, Interface, Result, h};
use windows_numerics::{Vector2, Vector3};

use crate::flare;
use crate::glass::{LensBrush, Material, Sharp};
use crate::live::Picture;

pub struct Island {
    root: ContainerVisual,
    body: ContainerVisual,
    content: ContainerVisual,
    /// Counts pushes and stashes, so a finished snap-back knows if it is stale.
    pushes: Arc<AtomicU32>,
    /// The curves that hold the push bulge to the screen edge.
    flares: Vec<ContainerVisual>,
    clip_geometry: CompositionRoundedRectangleGeometry,
    /// Cross-faded over the solid fill: the body's sprite and the flares'.
    /// Empty when the effect could not be built.
    /// With a lens, also its steps.
    acrylic: Vec<SpriteVisual>,
    /// What the acrylic shows, if it is not the host backdrop; let go of while
    /// the island is hidden or solid.
    picture: Option<Picture>,
    shown: std::cell::Cell<bool>,
    glassy: std::cell::Cell<bool>,
    tint: CompositionColorBrush,
    /// The hairline stroke.
    stroke: CompositionColorBrush,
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
        mut glass: Option<Material>,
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

        // No shadow, no sprite for DWM to draw.
        if tokens::get().color.glass.shadow.opacity > 0.0 {
            root.Children()?
                .InsertAtBottom(&shadow(compositor, &body, &clip_geometry, scale)?)?;
        }

        let surface = clipped_sprite(compositor, &clip_geometry, &fill)?;
        let (edges, stroke) = edges(compositor, &clip_geometry, &body, scale)?;

        let content = compositor.CreateContainerVisual()?;
        fill_parent(&content.cast()?)?;
        content.SetClip(&compositor.CreateGeometricClipWithGeometry(&clip_geometry)?)?;

        let children = body.Children()?;
        children.InsertAtTop(&surface)?;
        let mut acrylic = Vec::new();
        if let Some(glass) = &mut glass {
            acrylic = match glass_sprites(compositor, &clip_geometry, (&root, &body), glass, scale)
            {
                Ok(sprites) => sprites,
                Err(err) => {
                    log::warn!("the glass has no lens: {err}");
                    // Not shown, so not kept; `has_picture` tells.
                    glass.sharp = None;
                    vec![clipped_sprite(compositor, &clip_geometry, &glass.brush)?]
                }
            };
            for sprite in &acrylic {
                sprite.SetOpacity(0.0)?;
                children.InsertAtTop(sprite)?;
            }
        }
        // One brush for the body and the flares, so they change together.
        let tint = compositor.CreateColorBrushWithColor(windows::UI::Color::default())?;
        let tint_brush: CompositionBrush = tint.cast()?;
        children.InsertAtTop(&clipped_sprite(compositor, &clip_geometry, &tint_brush)?)?;
        children.InsertAtTop(&edges)?;
        children.InsertAtTop(&content)?;

        let brushes: Vec<&CompositionBrush> = std::iter::once(&fill)
            .chain(glass.as_ref().map(|glass| &glass.beside))
            .chain(std::iter::once(&tint_brush))
            .collect();
        let mut flares = Vec::new();
        for side in [flare::Side::Left, flare::Side::Right] {
            let mut flare = flare::add(compositor, &root, &body, &brushes, side, scale)?;
            // The acrylic is the second fill, between the solid and the tint.
            if glass.is_some() && flare.fills.len() > 1 {
                let sprite = flare.fills.remove(1);
                sprite.SetOpacity(0.0)?;
                acrylic.push(sprite);
            }
            flares.push(flare.holder);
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
            pushes: Arc::default(),
            flares,
            clip_geometry,
            acrylic,
            picture: glass
                .as_mut()
                .and_then(|glass| glass.sharp.take())
                .map(|sharp| sharp.picture),
            shown: std::cell::Cell::new(true),
            glassy: std::cell::Cell::new(true),
            tint,
            stroke,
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
        self.shown.set(shown);
        self.need_picture()?;
        crate::anim::stop(&self.root, "Opacity")?;
        self.root.SetOpacity(if shown { 1.0 } else { 0.0 })
    }

    /// Whether it shows a live picture, which has to hear of new windows.
    pub fn has_picture(&self) -> bool {
        self.picture.is_some()
    }

    /// Windows came, went or changed places.
    pub fn renew_picture(&self) -> Result<()> {
        match &self.picture {
            // One nobody sees is renewed when it shows again.
            Some(picture) if self.seen() => picture.renew(),
            _ => Ok(()),
        }
    }

    /// The window in front moved or changed its size.
    pub fn redraw_picture(&self) -> Result<()> {
        match &self.picture {
            Some(picture) if self.seen() => picture.redraw(),
            _ => Ok(()),
        }
    }

    /// Has DWM draw what is behind only while that shows.
    fn need_picture(&self) -> Result<()> {
        match &self.picture {
            Some(picture) => {
                picture.show(self.seen())?;
                self.renew_picture()
            }
            None => Ok(()),
        }
    }

    fn seen(&self) -> bool {
        self.shown.get() && self.glassy.get()
    }

    /// Fades the whole island to `opacity` (ghost mode, and back).
    pub fn fade(&self, opacity: f32) -> Result<()> {
        let duration = tokens::get().motion.ghost_fade_ms;
        crate::anim::ease(&self.root, "Opacity", None, opacity, 0, duration)
    }

    /// Slides the island above the screen edge, or back.
    pub fn set_stashed(&self, stashed: bool) -> Result<()> {
        // A push that is still snapping back must not move it afterwards.
        self.pushes.fetch_add(1, Ordering::Relaxed);
        let (layout, variant) = self.target_layout();
        // Coming out as a pill, the curves shrink away with the springs; a
        // notch is straight, so they go at once.
        if variant == Variant::Notch {
            self.show_flares(false)?;
        }
        let away = if stashed {
            self.stash_offset(layout)
        } else {
            0.0
        };
        let motion = &tokens::get().motion;
        if motion.reduced {
            let fade = motion.reduced_motion.replace_springs_with_fade_ms;
            if stashed {
                // Fades where it is, then moves off the screen.
                crate::anim::dip(&self.root, fade)?;
                return crate::anim::snap(&self.root, "Offset.Y", away, fade);
            }
            crate::anim::snap(&self.root, "Offset.Y", away, 0)?;
            return crate::anim::ease(&self.root, "Opacity", Some(0.0), 1.0, 0, fade);
        }
        crate::anim::spring(&self.root, "Offset.Y", away, motion.spring.morph)
    }

    /// While the pointer pushes against the screen edge, the edge itself gives:
    /// a bulge of the island's glass sags out of it, deeper and wider over
    /// `duration_ms` and ever more reluctantly, held to the edge by the notch's
    /// curved corners. Coming out of the stash, the island's springs then pull
    /// that bulge into its own shape. Without a push it snaps back flat.
    pub fn press(&self, pressing: bool, duration_ms: u64, stashed: bool) -> Result<()> {
        // The bulge: how far it sags, its rounding, its width from start to
        // end, and the easing that gives at once and then resists.
        const DEPTH: f32 = 30.0;
        const RADIUS: f32 = 24.0;
        const WIDTH: (f32, f32) = (90.0, 260.0);
        const RESIST: [f32; 4] = [0.3, 0.5, 0.4, 1.0];
        let started = self.pushes.fetch_add(1, Ordering::Relaxed) + 1;
        let (narrow, wide) = (
            (WIDTH.0 * self.scale).round(),
            (WIDTH.1 * self.scale).round(),
        );
        // As in a notch, the body reaches one radius above the screen edge.
        let radius = (RADIUS * self.scale).round();
        let height = radius + (DEPTH * self.scale).round();
        let body: CompositionObject = self.body.cast()?;
        let clip: CompositionObject = self.clip_geometry.cast()?;

        if pressing {
            self.show_flares(true)?;
            // Back from the stash position: the bulge is drawn at the edge.
            crate::anim::curve(&self.root, "Offset.Y", 0.0, 0.0, RESIST, duration_ms)?;
            for (object, property, from, to) in [
                (&body, "Size.X", narrow, wide),
                (&body, "Size.Y", 0.0, height),
                (&body, "Offset.Y", 0.0, -radius),
                (&clip, "CornerRadius.X", 0.0, radius),
                (&clip, "CornerRadius.Y", 0.0, radius),
            ] {
                crate::anim::curve(object, property, from, to, RESIST, duration_ms)?;
            }
            return Ok(());
        }

        // Let go: the edge springs back, overshooting, and the island returns
        // to the stash once it is flat. A strip returns to its own shape.
        let spring = tokens::get().motion.spring.pop;
        if !stashed {
            self.end_push()?;
            return self.animate(spring);
        }
        let compositor = self.compositor()?;
        let batch = compositor.CreateScopedBatch(CompositionBatchTypes::Animation)?;
        crate::anim::spring(&body, "Size.X", narrow, spring)?;
        crate::anim::spring(&body, "Size.Y", 0.0, spring)?;
        crate::anim::spring(&body, "Offset.Y", 0.0, spring)?;
        batch.End()?;
        let (layout, _) = self.target_layout();
        let away = self.stash_offset(layout);
        let root = self.root.clone();
        let pushes = self.pushes.clone();
        batch.Completed(&TypedEventHandler::<IInspectable, _>::new(move |_, _| {
            // A newer push owns the island now.
            if pushes.load(Ordering::Relaxed) == started {
                root.SetOffset(Vector3 {
                    X: 0.0,
                    Y: away,
                    Z: 0.0,
                })?;
            }
            Ok(())
        }))?;
        Ok(())
    }

    /// Puts away what only a push shows, when it ends other than in the stash.
    /// A pill's curves shrink away with the springs; a notch is straight.
    pub fn end_push(&self) -> Result<()> {
        let (_, variant) = self.target.get();
        if variant == Variant::Notch {
            self.show_flares(false)?;
        }
        Ok(())
    }

    fn show_flares(&self, shown: bool) -> Result<()> {
        self.flares
            .iter()
            .try_for_each(|flare| flare.SetIsVisible(shown))
    }

    /// How far up the whole island goes to be out of sight.
    fn stash_offset(&self, layout: Layout) -> f32 {
        let shadow = &tokens::get().color.glass.shadow;
        -(layout.top.max(0.0) + layout.height + (shadow.offset_y + shadow.blur) * self.scale)
    }

    pub fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    /// Washes the glass with a color, or clears it, easing from what shows.
    pub fn set_tint(&self, color: Option<(Rgb, f32)>) -> Result<()> {
        let color = match color {
            Some((rgb, opacity)) => crate::with_opacity(rgb, opacity),
            None => windows::UI::Color::default(),
        };
        let compositor = self.compositor()?;
        let animation = compositor.CreateColorKeyFrameAnimation()?;
        animation.InsertKeyFrameWithEasingFunction(
            1.0,
            color,
            &crate::anim::standard(&compositor)?,
        )?;
        animation.SetDuration(TimeSpan {
            Duration: tokens::get().motion.duration.slow as i64 * 10_000,
        })?;
        self.tint.StartAnimation(h!("Color"), &animation)
    }

    /// Eases the hairline stroke to a color, or back to its own.
    pub fn set_stroke(&self, color: Option<(Rgb, f32)>) -> Result<()> {
        let glass = &tokens::get().color.glass;
        let (rgb, opacity) = color.unwrap_or((glass.stroke, glass.stroke_opacity));
        let base = tokens::get().motion.duration.base;
        crate::anim::color(&self.stroke, crate::with_opacity(rgb, opacity), base)
    }

    /// Shows the acrylic or the solid surface. Without an acrylic brush the
    /// surface stays solid.
    pub fn set_acrylic(&self, on: bool, animate: bool) -> Result<()> {
        let Some(first) = self.acrylic.first() else {
            return Ok(());
        };
        let opacity = if on { 1.0 } else { 0.0 };
        // While it fades out it still shows; the next change lets go of it.
        self.glassy.set(on || animate);
        self.need_picture()?;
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
        if tokens::get().motion.reduced {
            let body: CompositionObject = self.body.cast()?;
            let clip: CompositionObject = self.clip_geometry.cast()?;
            let properties = [
                (&body, "Size.X"),
                (&body, "Size.Y"),
                (&body, "Offset.Y"),
                (&clip, "CornerRadius.X"),
                (&clip, "CornerRadius.Y"),
            ];
            return properties.into_iter().zip(finals).try_for_each(
                |((object, property), value)| crate::anim::snap(object, property, value, 0),
            );
        }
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
        .inspect_err(|err| log::warn!("{property} = {expression}: {err}"))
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

/// Keeps what the picture gives the glass on the island's own place, wherever
/// that is in the window.
fn follow(
    compositor: &Compositor,
    picture: &Picture,
    root: &ContainerVisual,
    body: &ContainerVisual,
) -> Result<()> {
    let (root, body): (CompositionObject, CompositionObject) = (root.cast()?, body.cast()?);
    let both = [("root", &root), ("body", &body)];
    bind(
        compositor,
        &picture.surface,
        h!("SourceOffset"),
        "Vector2(root.Offset.X + body.Offset.X, root.Offset.Y + body.Offset.Y)",
        &both,
    )?;
    bind(
        compositor,
        &picture.surface,
        h!("SourceSize"),
        "Vector2(Ceil(body.Size.X), Ceil(body.Size.Y))",
        &both[1..],
    )
}

/// The rounded rectangle `inset` pixels inside the body, following it.
fn inset_geometry(
    compositor: &Compositor,
    clip: &CompositionRoundedRectangleGeometry,
    body: &ContainerVisual,
    inset: f32,
) -> Result<CompositionRoundedRectangleGeometry> {
    let geometry = compositor.CreateRoundedRectangleGeometry()?;
    geometry.SetOffset(uniform(inset))?;
    let size = compositor.CreateExpressionAnimationWithExpression(h!(
        "Max(body.Size - Vector2(d, d), Vector2(0, 0))"
    ))?;
    size.SetReferenceParameter(h!("body"), body)?;
    size.SetScalarParameter(h!("d"), 2.0 * inset)?;
    geometry.StartAnimation(h!("Size"), &size)?;
    let radius = compositor.CreateExpressionAnimationWithExpression(h!(
        "Max(clip.CornerRadius - Vector2(i, i), Vector2(0, 0))"
    ))?;
    radius.SetReferenceParameter(h!("clip"), clip)?;
    radius.SetScalarParameter(h!("i"), inset)?;
    geometry.StartAnimation(h!("CornerRadius"), &radius)?;
    Ok(geometry)
}

/// How much of its lens an island has room for: no more than a third of its
/// shorter side, so that a clear middle is left on a thin one.
const ROOM: &str = "Min(Min(body.Size.X, body.Size.Y) / (3 * width), 1)";

/// The rounded rectangle one ring of the lens fills, `inset` pixels inside the
/// body where there is room for all of it.
fn lens_geometry(
    compositor: &Compositor,
    clip: &CompositionRoundedRectangleGeometry,
    body: &ContainerVisual,
    inset: f32,
    width: f32,
) -> Result<CompositionRoundedRectangleGeometry> {
    let geometry = compositor.CreateRoundedRectangleGeometry()?;
    for (property, expression) in [
        (h!("Offset"), format!("Vector2(1, 1) * (i * {ROOM})")),
        (
            h!("Size"),
            format!("Max(body.Size - Vector2(2, 2) * (i * {ROOM}), Vector2(0, 0))"),
        ),
        (
            h!("CornerRadius"),
            format!("Max(clip.CornerRadius - Vector2(1, 1) * (i * {ROOM}), Vector2(0, 0))"),
        ),
    ] {
        let animation = compositor.CreateExpressionAnimationWithExpression(&expression.into())?;
        animation.SetReferenceParameter(h!("body"), body)?;
        animation.SetReferenceParameter(h!("clip"), clip)?;
        animation.SetScalarParameter(h!("i"), inset)?;
        animation.SetScalarParameter(h!("width"), width)?;
        geometry
            .StartAnimation(property, &animation)
            .inspect_err(|err| log::warn!("lens, {property}: {err}"))?;
    }
    Ok(geometry)
}

/// The glass, bottom first: each step of the lens fills the shape a little
/// further in and covers the middle of the one before, and the plain glass
/// covers the rest. What shows of each step is a narrow ring.
fn glass_sprites(
    compositor: &Compositor,
    clip: &CompositionRoundedRectangleGeometry,
    (root, body): (&ContainerVisual, &ContainerVisual),
    glass: &Material,
    scale: f32,
) -> Result<Vec<SpriteVisual>> {
    if let Some(sharp) = &glass.sharp {
        follow(compositor, &sharp.picture, root, body)?;
        return sharp_sprites(compositor, clip, body, sharp, scale);
    }
    if glass.lens.is_empty() {
        return Ok(vec![clipped_sprite(compositor, clip, &glass.brush)?]);
    }
    let width = tokens::get().color.glass.lens.width * scale;
    // Scales the backdrop around the middle, so that what shows at the edge is
    // what lies `pull` pixels further in. Never more than doubled.
    let along = |side: &str| format!("Max(1 - 2 * pull * {ROOM} / Max(body.Size.{side}, 1), 0.5)");
    let (x, y) = (along("X"), along("Y"));
    let bend = format!(
        "Matrix3x2(1 / {x}, 0, 0, 1 / {y}, \
         body.Size.X / 2 * (1 - 1 / {x}), body.Size.Y / 2 * (1 - 1 / {y}))"
    );
    let mut sprites = Vec::with_capacity(glass.lens.len() + 1);
    for LensBrush { brush, step } in &glass.lens {
        let animation = compositor.CreateExpressionAnimationWithExpression(&(&bend).into())?;
        animation.SetReferenceParameter(h!("body"), body)?;
        animation.SetScalarParameter(h!("pull"), step.pull * scale)?;
        animation.SetScalarParameter(h!("width"), width)?;
        brush
            .Properties()?
            .StartAnimation(h!("lens.TransformMatrix"), &animation)?;
        let shape = lens_geometry(compositor, clip, body, step.inset * scale, width)?;
        sprites.push(clipped_sprite(compositor, &shape, &brush.cast()?)?);
    }
    let middle = lens_geometry(compositor, clip, body, width, width)?;
    sprites.push(clipped_sprite(compositor, &middle, &glass.brush)?);
    Ok(sprites)
}

/// The glass over a live picture. The two glasses are drawn once each, off the
/// screen; every ring shows both, scaled around the middle: the soft one, and
/// over it the clear one, which fades away toward the middle.
fn sharp_sprites(
    compositor: &Compositor,
    clip: &CompositionRoundedRectangleGeometry,
    body: &ContainerVisual,
    sharp: &Sharp,
    scale: f32,
) -> Result<Vec<SpriteVisual>> {
    let body_object: CompositionObject = body.cast()?;
    let whole = "Vector2(Ceil(body.Size.X), Ceil(body.Size.Y))";
    let drawn = |brush: &CompositionBrush| -> Result<CompositionVisualSurface> {
        let sprite = compositor.CreateSpriteVisual()?;
        sprite.SetBrush(brush)?;
        let surface = compositor.CreateVisualSurface()?;
        let references = [("body", &body_object)];
        bind(compositor, &sprite, h!("Size"), whole, &references)?;
        bind(compositor, &surface, h!("SourceSize"), whole, &references)?;
        surface.SetSourceVisual(&sprite)?;
        Ok(surface)
    };
    let (soft, clear) = (drawn(&sharp.soft)?, drawn(&sharp.clear)?);
    let glass = &tokens::get().color.glass;
    let width = glass.lens.width * scale;
    let along = |side: &str| format!("Max(1 - 2 * pull * {ROOM} / Max(body.Size.{side}, 1), 0.5)");
    let grown = format!("Vector2(1 / {}, 1 / {})", along("X"), along("Y"));
    let shown = |surface: &CompositionVisualSurface,
                 pull: f32,
                 shape: &CompositionRoundedRectangleGeometry|
     -> Result<SpriteVisual> {
        let brush = compositor.CreateSurfaceBrushWithSurface(surface)?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        if pull > 0.0 {
            for (property, expression) in [
                (
                    h!("CenterPoint"),
                    "Vector2(body.Size.X / 2, body.Size.Y / 2)",
                ),
                (h!("Scale"), &*grown),
            ] {
                let animation =
                    compositor.CreateExpressionAnimationWithExpression(&expression.into())?;
                animation.SetReferenceParameter(h!("body"), body)?;
                animation.SetScalarParameter(h!("pull"), pull)?;
                animation.SetScalarParameter(h!("width"), width)?;
                brush
                    .StartAnimation(property, &animation)
                    .inspect_err(|err| log::warn!("lens, {property}: {err}"))?;
            }
        }
        clipped_sprite(compositor, shape, &brush.cast()?)
    };
    // Rings are plain pictures here: twice as many still cost next to nothing.
    let rings = lens_rings(glass, 2 * glass.lens.steps);
    let count = rings.len() as f32;
    let mut sprites = Vec::with_capacity(rings.len() + 1);
    for (index, ring) in rings.iter().enumerate() {
        let shape = lens_geometry(compositor, clip, body, ring.inset * scale, width)?;
        let pull = ring.pull * scale;
        let holder = shown(&soft, pull, &shape)?;
        let over = shown(&clear, pull, &shape)?;
        over.SetOpacity(1.0 - (index as f32 + 0.5) / count)?;
        holder.Children()?.InsertAtTop(&over)?;
        sprites.push(holder);
    }
    let middle = lens_geometry(compositor, clip, body, width, width)?;
    sprites.push(shown(&soft, 0.0, &middle)?);
    Ok(sprites)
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

/// Light from the upper left on a glass edge: brightest there, faint along the
/// sides and caught again at the lower right.
fn rim_light(
    compositor: &Compositor,
    body: &ContainerVisual,
    color: Rgb,
    opacity: f32,
) -> Result<CompositionBrush> {
    let gradient = compositor.CreateLinearGradientBrush()?;
    gradient.SetMappingMode(CompositionMappingMode::Absolute)?;
    gradient.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
    // Runs so that the other two corners sit exactly halfway, whatever the
    // proportions; a plain diagonal would light both long sides of a wide pill
    // the same.
    let end = compositor.CreateExpressionAnimationWithExpression(h!(
        "Vector2(body.Size.Y, body.Size.X) * (2 * body.Size.X * body.Size.Y / \
            Max(body.Size.X * body.Size.X + body.Size.Y * body.Size.Y, 1))"
    ))?;
    end.SetReferenceParameter(h!("body"), body)?;
    gradient.StartAnimation(h!("EndPoint"), &end)?;
    let stops = gradient.ColorStops()?;
    for (offset, share) in nutch_core::surface::RIM_LIGHT {
        stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(
            offset,
            crate::with_opacity(color, opacity * share),
        )?)?;
    }
    gradient.cast()
}

/// The hairline stroke just inside the edge, plus a highlight that is strongest
/// along the top edge and fades out where the corners turn down.
fn edges(
    compositor: &Compositor,
    clip: &CompositionRoundedRectangleGeometry,
    body: &ContainerVisual,
    scale: f32,
) -> Result<(windows::UI::Composition::ShapeVisual, CompositionColorBrush)> {
    let t = tokens::get();
    let color = &t.color.glass;
    let thickness = scale.round().max(1.0);
    let visual = compositor.CreateShapeVisual()?;
    fill_parent(&visual.cast()?)?;
    let shapes = visual.Shapes()?;

    // `inset` is how far the center line of the stroke sits inside the edge.
    let ring = |inset: f32| -> Result<CompositionGeometry> {
        inset_geometry(compositor, clip, body, inset)?.cast()
    };

    // Under the hairline, so that a muted call still turns the edge red.
    for (width, opacity) in [
        (color.rim.glow_width, color.rim.glow),
        (1.0, color.rim.opacity),
    ] {
        if opacity > 0.0 {
            let width = (width * scale).round().max(1.0);
            let rim = compositor.CreateSpriteShapeWithGeometry(&ring(width / 2.0)?)?;
            rim.SetStrokeBrush(&rim_light(compositor, body, color.rim.color, opacity)?)?;
            rim.SetStrokeThickness(width)?;
            shapes.Append(&rim)?;
        }
    }

    let stroke = compositor.CreateSpriteShapeWithGeometry(&ring(thickness / 2.0)?)?;
    let hairline = compositor
        .CreateColorBrushWithColor(crate::with_opacity(color.stroke, color.stroke_opacity))?;
    stroke.SetStrokeBrush(&hairline)?;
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

    Ok((visual, hairline))
}
