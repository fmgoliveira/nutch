//! A slider: its track, what is filled of it, and the thumb. Whoever draws one
//! keeps the value and says where the pointer is; this only shows it.
//!
//! In a theme of real glass (`color.glass.touch`) the held thumb lifts into a
//! clear piece of glass that shows the track larger through it, stretches along
//! a fast drag and springs back, after Apple's sliders.

use nutch_core::surface::stretched;
use nutch_core::tokens;
use nutch_render::anim;
use nutch_render::draw::{Panel, Rim, v2};
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::{Ctx, container, jump, place};

/// `docs/DESIGN.md#components`: the slider's track and thumb.
pub const TRACK: f32 = 6.0;
pub const THUMB: f32 = 14.0;
/// How much of the light the body of the glass thumb holds.
const BODY: f32 = 0.16;

/// The thumb while it is held.
struct Lens {
    /// Follows the thumb, and grows out of it.
    root: ContainerVisual,
    /// Stretches inside it, so that the two springs do not meet.
    jelly: ContainerVisual,
    /// The magnified track, which slides past at the ends.
    fill: Panel,
    size: (f32, f32),
    stretch: f32,
}

pub struct Slider {
    /// Left edge, middle line and width of the track, in its container.
    left: f32,
    middle: f32,
    width: f32,
    fill: Panel,
    thumb: Panel,
    lens: Option<Lens>,
    /// The pixels filled, once something was shown.
    filled: Option<f32>,
    held: bool,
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
        bar(color.track.color, color.track.opacity)?;
        let fill = bar(color.ink.primary, 1.0)?;
        fill.geometry.SetSize(v2(0.0, height))?;
        let side = ctx.px(THUMB);
        let ink = color.ink.primary;
        let thumb = Panel::new(ctx.compositor, side, side, side / 2.0, ink, 1.0)?;
        thumb.visual.SetIsVisible(false)?;
        children.InsertAtTop(&thumb.visual)?;
        let lens = color
            .glass
            .touch
            .on()
            .then(|| Lens::new(ctx, parent))
            .transpose()?;
        Ok(Self {
            left,
            middle,
            width,
            fill,
            thumb,
            lens,
            filled: None,
            held: false,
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
        let side = ctx.px(THUMB);
        let x = (self.left + filled - side / 2.0).clamp(self.left, self.left + self.width - side);
        let y = self.middle - side / 2.0;
        let height = ctx.px(TRACK);
        let glides = self.lens.is_some() && !self.held && before.is_some();
        let spring = ctx.tokens.motion.spring.morph;
        if glides {
            anim::spring(&self.fill.geometry, "Size.X", filled, spring)?;
            anim::spring(&self.thumb.visual, "Offset.X", x.round(), spring)?;
        } else {
            anim::stop(&self.fill.geometry, "Size.X")?;
            // As in `jump`: a size equal to the last one set is not sent.
            self.fill.geometry.SetSize(v2(filled + 1.0, height))?;
            self.fill.geometry.SetSize(v2(filled, height))?;
            jump(&self.thumb.visual, "Offset.X", x, y)?;
        }
        if let Some(lens) = &mut self.lens {
            let middle = x + side / 2.0;
            lens.follow(ctx, middle, self.middle, self.left + filled, glides)?;
            if self.held {
                lens.stretch(ctx, filled - before.unwrap_or(filled))?;
            }
        }
        Ok(())
    }

    /// The pointer is over the slider, or not.
    pub fn hover(&mut self, over: bool) -> Result<()> {
        self.hovered = over;
        self.thumb.visual.SetIsVisible(over || self.held)
    }

    /// The thumb is taken. Before [`Slider::set`], so that it follows at once.
    pub fn press(&mut self) -> Result<()> {
        self.held = true;
        self.thumb.visual.SetIsVisible(true)?;
        self.lift(true)
    }

    /// Lets go of it.
    pub fn release(&mut self) -> Result<()> {
        if !std::mem::take(&mut self.held) {
            return Ok(());
        }
        self.thumb.visual.SetIsVisible(self.hovered)?;
        self.lift(false)
    }

    fn lift(&self, up: bool) -> Result<()> {
        let Some(lens) = &self.lens else {
            return Ok(());
        };
        let motion = &tokens::get().motion;
        let (glass, solid) = if up { (1.0, 0.0) } else { (0.0, 1.0) };
        let fade = motion.duration.fast;
        anim::ease(&lens.root, "Opacity", None, glass, 0, fade)?;
        anim::ease(&self.thumb.visual, "Opacity", None, solid, 0, fade)?;
        let side = self.thumb.visual.Size()?.X;
        for (axis, full) in [("Scale.X", lens.size.0), ("Scale.Y", lens.size.1)] {
            let scale = if up { 1.0 } else { side / full };
            anim::spring(&lens.root, axis, scale, motion.spring.pop)?;
        }
        Ok(())
    }
}

impl Lens {
    fn new(ctx: &Ctx, parent: &ContainerVisual) -> Result<Self> {
        let color = &ctx.tokens.color;
        let touch = &color.glass.touch;
        let size = (ctx.px(touch.thumb.width), ctx.px(touch.thumb.height));
        let radius = size.1 / 2.0;
        let root = container(ctx.compositor, size.0, size.1)?;
        let jelly = container(ctx.compositor, size.0, size.1)?;
        let middle = anim::center_point(size.0 / 2.0, size.1 / 2.0);
        root.SetCenterPoint(middle)?;
        jelly.SetCenterPoint(middle)?;
        root.SetOpacity(0.0)?;
        let side = ctx.px(THUMB);
        root.SetScale(windows_numerics::Vector3 {
            X: side / size.0,
            Y: side / size.1,
            Z: 1.0,
        })?;

        // What shows through: the track, larger, cut to the glass.
        let inside = container(ctx.compositor, size.0, size.1)?;
        let shape = ctx.compositor.CreateRoundedRectangleGeometry()?;
        shape.SetSize(v2(size.0, size.1))?;
        shape.SetCornerRadius(v2(radius, radius))?;
        inside.SetClip(&ctx.compositor.CreateGeometricClipWithGeometry(&shape)?)?;
        let light = color.glass.rim.color;
        let body = Panel::new(ctx.compositor, size.0, size.1, radius, light, BODY)?;
        let tall = (ctx.px(TRACK) * touch.magnify).round().min(size.1);
        let fill = Panel::new(ctx.compositor, size.0, tall, 0.0, color.ink.primary, 1.0)?;
        place(&fill.visual, 0.0, (size.1 - tall) / 2.0)?;
        inside.Children()?.InsertAtTop(&body.visual)?;
        inside.Children()?.InsertAtTop(&fill.visual)?;
        let rim = Rim::new(
            ctx.compositor,
            ctx.px(1.0).max(1.0),
            (light, color.glass.rim.opacity),
        )?;
        rim.set(size.0, size.1, radius)?;
        jelly.Children()?.InsertAtTop(&inside)?;
        jelly.Children()?.InsertAtTop(&rim.visual)?;
        root.Children()?.InsertAtTop(&jelly)?;
        parent.Children()?.InsertAtTop(&root)?;
        Ok(Self {
            root,
            jelly,
            fill,
            size,
            stretch: 0.0,
        })
    }

    /// Centers it on the thumb, with the end of the fill at `end`.
    fn follow(&self, ctx: &Ctx, x: f32, y: f32, end: f32, glides: bool) -> Result<()> {
        let left = (x - self.size.0 / 2.0).round();
        if glides {
            let spring = ctx.tokens.motion.spring.morph;
            anim::spring(&self.root, "Offset.X", left, spring)?;
        } else {
            jump(&self.root, "Offset.X", left, y - self.size.1 / 2.0)?;
        }
        // At the ends of the track the thumb stops and the fill goes on.
        let magnify = ctx.tokens.color.glass.touch.magnify;
        let filled = (self.size.0 / 2.0 + (end - x) * magnify).clamp(0.0, self.size.0);
        let height = self.fill.visual.Size()?.Y;
        self.fill.geometry.SetSize(v2(filled, height))
    }

    /// Longer and thinner after a move of `moved` pixels, and back by itself.
    fn stretch(&mut self, ctx: &Ctx, moved: f32) -> Result<()> {
        let most = ctx.tokens.color.glass.touch.stretch;
        self.stretch = stretched(self.stretch, moved / self.size.0, most);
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
