//! A slider: its track, what is filled of it, and the thumb. Whoever draws one
//! keeps the value and says where the pointer is; this only shows it.
//!
//! In a theme of real glass (`color.glass.touch`) the thumb is a clear drop of
//! glass, small under the pointer and full size while held, that shows the track
//! larger through it, stretches along a fast drag and springs back, after
//! Apple's sliders. The bar itself stops at its edges, so that nothing of it
//! shows behind the glass but what the glass shows.
//!
//! Everything follows two numbers in a property set, `filled` and `thumb`, by
//! expressions, so that the parts cannot come apart while they move.

use nutch_core::surface::stretched;
use nutch_core::tokens::{self, Spring};
use nutch_render::anim;
use nutch_render::draw::{Panel, Rim, v2};
use windows::UI::Composition::{CompositionObject, CompositionPropertySet, ContainerVisual};
use windows::core::{HSTRING, Interface, Result};
use windows_numerics::Vector3;

use super::{Ctx, container, place};

/// `docs/DESIGN.md#components`: the slider's track and thumb.
pub const TRACK: f32 = 6.0;
pub const THUMB: f32 = 14.0;
/// How much of the light the body of the glass thumb holds.
const BODY: f32 = 0.14;
/// The size of the glass thumb while only hovered, of its full one.
const RESTING: f32 = 0.72;
/// How small a thumb starts when it appears.
const SEED: f32 = 0.4;
/// How far the bar reaches under the edge of the glass, whose own picture of it
/// is taller and covers its rounded end.
const TUCK: f32 = 4.0;
/// The same for the empty part, which shows through: just enough that no gap is
/// left beside the round edge.
const SEAM: f32 = 1.5;

/// The thumb of a theme of glass.
struct Lens {
    /// Follows the thumb, and grows.
    root: ContainerVisual,
    /// Stretches inside it, so that the two springs do not meet.
    jelly: ContainerVisual,
    width: f32,
    stretch: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Away,
    Hovered,
    Held,
}

pub struct Slider {
    /// Left edge and width of the track, in its container.
    left: f32,
    width: f32,
    /// `filled` and `thumb`: pixels from the left of the track to the end of
    /// what is filled and to the middle of the thumb.
    at: CompositionPropertySet,
    /// The solid thumb of the other themes.
    thumb: Option<Panel>,
    lens: Option<Lens>,
    /// The pixels filled, once something was shown.
    filled: Option<f32>,
    stage: Stage,
    hovered: bool,
}

impl Slider {
    /// Draws one into `parent` with its track from `left`, `width` wide,
    /// around the line `middle`.
    pub fn new(
        ctx: &Ctx,
        parent: &ContainerVisual,
        left: f32,
        middle: f32,
        width: f32,
    ) -> Result<Self> {
        let color = &ctx.tokens.color;
        let children = parent.Children()?;
        let height = ctx.px(TRACK);
        let bar = |color, opacity| -> Result<Panel> {
            let panel = Panel::new(ctx.compositor, width, height, height / 2.0, color, opacity)?;
            place(&panel.visual, left, middle - height / 2.0)?;
            children.InsertAtTop(&panel.visual)?;
            Ok(panel)
        };
        let track = bar(color.track.color, color.track.opacity)?;
        let fill = bar(color.ink.primary, 1.0)?;
        fill.geometry.SetSize(v2(0.0, height))?;
        let at = ctx.compositor.CreatePropertySet()?;
        let side = ctx.px(THUMB);
        at.InsertScalar(&HSTRING::from("filled"), 0.0)?;
        at.InsertScalar(&HSTRING::from("thumb"), side / 2.0)?;
        let values: CompositionObject = at.cast()?;

        let (thumb, lens) = if color.glass.touch.on() {
            let lens = Lens::new(ctx, parent, (left, middle), &values)?;
            // The bar gives way as far as the glass is there. What is empty of it
            // starts almost at the edge: both are translucent and would add up.
            let half = format!("({} * glass.Scale.X * jelly.Scale.X)", lens.width / 2.0);
            let tuck = ctx.px(TUCK);
            let seam = ctx.px(SEAM);
            let names: [(&str, &CompositionObject); 3] = [
                ("at", &values),
                ("glass", &lens.root.cast()?),
                ("jelly", &lens.jelly.cast()?),
            ];
            anim::bind(
                &fill.geometry,
                "Size.X",
                &format!(
                    "Max(Lerp(at.filled, Min(at.filled, at.thumb - {half} + {tuck}), \
                     Min(glass.Opacity * 3, 1)), 0)"
                ),
                &names,
            )?;
            let from = format!(
                "Clamp((at.thumb + {half} - {seam}) * Min(glass.Opacity * 3, 1), 0, {width})"
            );
            anim::bind(&track.geometry, "Offset.X", &from, &names)?;
            anim::bind(
                &track.geometry,
                "Size.X",
                &format!("{width} - {from}"),
                &names,
            )?;
            (None, Some(lens))
        } else {
            anim::bind(&fill.geometry, "Size.X", "at.filled", &[("at", &values)])?;
            let ink = color.ink.primary;
            let thumb = Panel::new(ctx.compositor, side, side, side / 2.0, ink, 1.0)?;
            let visual = &thumb.visual;
            place(visual, left, middle - side / 2.0)?;
            visual.SetCenterPoint(anim::center_point(side / 2.0, side / 2.0))?;
            visual.SetOpacity(0.0)?;
            visual.SetScale(uniform(SEED))?;
            anim::bind(
                visual,
                "Offset.X",
                &format!("{left} + at.thumb - {side} / 2"),
                &[("at", &values)],
            )?;
            children.InsertAtTop(visual)?;
            (Some(thumb), None)
        };
        Ok(Self {
            left,
            width,
            at,
            thumb,
            lens,
            filled: None,
            stage: Stage::Away,
            hovered: false,
        })
    }

    /// Whether the pointer at `x` is on the track, for a press.
    pub fn takes(&self, ctx: &Ctx, x: f32) -> bool {
        let reach = ctx.px(THUMB) / 2.0;
        x >= self.left - reach && x < self.left + self.width + reach
    }

    /// The percent at `x`.
    pub fn value_at(&self, x: f32) -> u8 {
        nutch_core::controls::value_at(x, self.left, self.width)
    }

    /// Shows a percent. It follows a held thumb at once; what moves by itself
    /// glides in a theme of glass.
    pub fn set(&mut self, ctx: &Ctx, percent: u8) -> Result<()> {
        let filled = (f32::from(percent.min(100)) / 100.0 * self.width).round();
        if self.filled == Some(filled) {
            return Ok(());
        }
        let before = self.filled.replace(filled);
        let half = ctx.px(THUMB) / 2.0;
        // At the ends of the track the thumb stops and the fill goes on.
        let thumb = filled.clamp(half, (self.width - half).max(half));
        let held = self.stage == Stage::Held;
        let glides = self.lens.is_some() && !held && before.is_some();
        let spring = ctx.tokens.motion.spring.morph;
        for (name, value) in [("filled", filled), ("thumb", thumb)] {
            if glides {
                anim::spring(&self.at, name, value, spring)?;
            } else {
                anim::stop(&self.at, name)?;
                // As in `jump`: a value equal to the last one set is not sent.
                self.at.InsertScalar(&HSTRING::from(name), value + 1.0)?;
                self.at.InsertScalar(&HSTRING::from(name), value)?;
            }
        }
        if held && let Some(lens) = &mut self.lens {
            lens.stretch(ctx, filled - before.unwrap_or(filled))?;
        }
        Ok(())
    }

    /// The pointer is over the slider, or not.
    pub fn hover(&mut self, over: bool) -> Result<()> {
        self.hovered = over;
        if self.stage == Stage::Held {
            return Ok(());
        }
        self.go(if over { Stage::Hovered } else { Stage::Away })
    }

    /// The thumb is taken. Before [`Slider::set`], so that it follows at once.
    pub fn press(&mut self) -> Result<()> {
        self.go(Stage::Held)
    }

    /// Lets go of it.
    pub fn release(&mut self) -> Result<()> {
        if self.stage != Stage::Held {
            return Ok(());
        }
        let hovered = self.hovered;
        self.go(if hovered { Stage::Hovered } else { Stage::Away })
    }

    /// Grows or shrinks the thumb from whatever it is.
    fn go(&mut self, stage: Stage) -> Result<()> {
        if self.stage == stage {
            return Ok(());
        }
        self.stage = stage;
        let motion = &tokens::get().motion;
        let (visual, hovered): (CompositionObject, f32) = match (&self.lens, &self.thumb) {
            (Some(lens), _) => (lens.root.cast()?, RESTING),
            (None, Some(thumb)) => (thumb.visual.cast()?, 1.0),
            (None, None) => return Ok(()),
        };
        let (opacity, scale) = match stage {
            Stage::Away => (0.0, SEED),
            Stage::Hovered => (1.0, hovered),
            Stage::Held => (1.0, 1.0),
        };
        anim::ease(&visual, "Opacity", None, opacity, 0, motion.duration.fast)?;
        grow(&visual, scale, motion.spring.pop)
    }
}

fn uniform(scale: f32) -> Vector3 {
    Vector3 {
        X: scale,
        Y: scale,
        Z: 1.0,
    }
}

fn grow(visual: &CompositionObject, scale: f32, spring: Spring) -> Result<()> {
    anim::spring(visual, "Scale.X", scale, spring)?;
    anim::spring(visual, "Scale.Y", scale, spring)
}

impl Lens {
    /// The glass over the track that starts at `corner`, its middle line.
    fn new(
        ctx: &Ctx,
        parent: &ContainerVisual,
        corner: (f32, f32),
        at: &CompositionObject,
    ) -> Result<Self> {
        let color = &ctx.tokens.color;
        let touch = &color.glass.touch;
        let (width, height) = (ctx.px(touch.thumb.width), ctx.px(touch.thumb.height));
        let radius = height / 2.0;
        let root = container(ctx.compositor, width, height)?;
        let jelly = container(ctx.compositor, width, height)?;
        let middle = anim::center_point(width / 2.0, height / 2.0);
        root.SetCenterPoint(middle)?;
        jelly.SetCenterPoint(middle)?;
        root.SetOpacity(0.0)?;
        root.SetScale(uniform(SEED))?;
        place(&root, corner.0, corner.1 - height / 2.0)?;
        anim::bind(
            &root,
            "Offset.X",
            &format!("{} + at.thumb - {}", corner.0, width / 2.0),
            &[("at", at)],
        )?;

        // What shows through: the track, larger, cut to the glass.
        let inside = container(ctx.compositor, width, height)?;
        let shape = ctx.compositor.CreateRoundedRectangleGeometry()?;
        shape.SetSize(v2(width, height))?;
        shape.SetCornerRadius(v2(radius, radius))?;
        inside.SetClip(&ctx.compositor.CreateGeometricClipWithGeometry(&shape)?)?;
        let light = color.glass.rim.color;
        let body = Panel::new(ctx.compositor, width, height, radius, light, BODY)?;
        inside.Children()?.InsertAtTop(&body.visual)?;
        let tall = (ctx.px(TRACK) * touch.magnify).round().min(height);
        let top = ((height - tall) / 2.0).round();
        let ink = color.ink.primary;
        let track = (color.track.color, color.track.opacity);
        let rest = Panel::new(ctx.compositor, width, tall, 0.0, track.0, track.1)?;
        place(&rest.visual, 0.0, top)?;
        inside.Children()?.InsertAtTop(&rest.visual)?;
        // Longer than the glass to the left, so that only its rounded end shows.
        let fill = Panel::new(ctx.compositor, 2.0 * width, tall, tall / 2.0, ink, 1.0)?;
        place(&fill.visual, -width, top)?;
        anim::bind(
            &fill.geometry,
            "Size.X",
            &format!(
                "{width} + Clamp({} + (at.filled - at.thumb) * {}, 0, {width}) * \
                 Min(at.filled / {}, 1)",
                // Its round end reaches past the middle by half its height;
                // nothing is left of it at zero.
                (width + tall) / 2.0,
                touch.magnify,
                ctx.px(THUMB) / 2.0
            ),
            &[("at", at)],
        )?;
        inside.Children()?.InsertAtTop(&fill.visual)?;
        let rim = Rim::new(
            ctx.compositor,
            ctx.px(1.0).max(1.0),
            (light, color.glass.rim.opacity.max(0.7)),
        )?;
        rim.set(width, height, radius)?;
        jelly.Children()?.InsertAtTop(&inside)?;
        jelly.Children()?.InsertAtTop(&rim.visual)?;
        root.Children()?.InsertAtTop(&jelly)?;
        parent.Children()?.InsertAtTop(&root)?;
        Ok(Self {
            root,
            jelly,
            width,
            stretch: 0.0,
        })
    }

    /// Longer and thinner after a move of `moved` pixels, and back by itself.
    fn stretch(&mut self, ctx: &Ctx, moved: f32) -> Result<()> {
        let most = ctx.tokens.color.glass.touch.stretch;
        self.stretch = stretched(self.stretch, moved / self.width, most);
        let spring = ctx.tokens.motion.spring.pop;
        anim::spring_from(&self.jelly, "Scale.X", 1.0 + self.stretch, 1.0, spring)?;
        anim::spring_from(
            &self.jelly,
            "Scale.Y",
            1.0 - self.stretch / 2.0,
            1.0,
            spring,
        )
    }
}
