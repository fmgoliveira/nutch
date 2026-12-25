//! How a control answers the pointer in a theme of real glass
//! (`color.glass.touch`): light under the pointer, which spreads while the
//! button is down, a lit edge, and a springy swell. A page only says what is
//! under the pointer ([`Page::touch`](super::pages::Page::touch)); this draws
//! over it. Everything moves in DWM, and nothing is drawn while the pointer is
//! elsewhere.

use nutch_core::surface::pressed_scale;
use nutch_core::tokens;
use nutch_render::anim;
use nutch_render::draw::{Glow, Rim};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::{Ctx, container, place};

/// How strong the light is at the pointer when `touch` is at 1.
const LIGHT: f32 = 0.34;
/// A resting light reaches this share of the pressed one.
const GATHERED: f32 = 0.6;

/// A piece of a control that swells with it.
struct Part {
    visual: Visual,
    /// Its own corner on the page.
    origin: (f32, f32),
}

/// The control under the pointer.
pub struct Spot {
    /// Left, top, width and height on the page, in pixels.
    rect: (f32, f32, f32, f32),
    radius: f32,
    parts: Vec<Part>,
}

impl Spot {
    pub fn new(rect: (f32, f32, f32, f32), radius: f32) -> Self {
        let radius = radius.min(rect.2.min(rect.3) / 2.0).max(0.0);
        Self {
            rect,
            radius,
            parts: Vec::new(),
        }
    }

    /// Adds a visual that swells with the control. `parent` is where the
    /// container it sits in has its corner on the page.
    pub fn with<T: Interface>(mut self, visual: &T, parent: (f32, f32)) -> Self {
        if let Ok(visual) = visual.cast::<Visual>()
            && let Ok(offset) = visual.Offset()
        {
            self.parts.push(Part {
                visual,
                origin: (parent.0 + offset.X, parent.1 + offset.Y),
            });
        }
        self
    }

    /// Adds a visual that swells with the control, whose own corner on the
    /// page is `origin`: for one that is on the move.
    pub fn with_at<T: Interface>(mut self, visual: &T, origin: (f32, f32)) -> Self {
        if let Ok(visual) = visual.cast::<Visual>() {
            self.parts.push(Part { visual, origin });
        }
        self
    }

    /// Cuts the spot off at the top and bottom of a list it scrolls in.
    /// `None` when nothing of it is left.
    pub fn within(mut self, top: f32, height: f32) -> Option<Self> {
        let from = self.rect.1.max(top);
        let to = (self.rect.1 + self.rect.3).min(top + height);
        if to <= from {
            return None;
        }
        self.rect.1 = from;
        self.rect.3 = to - from;
        self.radius = self.radius.min(self.rect.3 / 2.0);
        Some(self)
    }

    fn middle(&self) -> (f32, f32) {
        let (left, top, width, height) = self.rect;
        (left + width / 2.0, top + height / 2.0)
    }
}

pub struct Touch {
    /// Where the light and the edge are, over the page.
    root: ContainerVisual,
    glow: Glow,
    rim: Rim,
    spot: Option<Spot>,
    pressed: bool,
    scale: f32,
}

impl Touch {
    /// `None` in a theme whose controls do not answer like this.
    pub fn new(ctx: &Ctx, parent: &ContainerVisual) -> Result<Option<Self>> {
        let glass = &ctx.tokens.color.glass;
        if !glass.touch.on() {
            return Ok(None);
        }
        let root = container(ctx.compositor, 0.0, 0.0)?;
        root.SetOpacity(0.0)?;
        let glow = Glow::new(ctx.compositor, glass.rim.color, LIGHT)?;
        let rim = Rim::new(
            ctx.compositor,
            ctx.px(1.0).max(1.0),
            (glass.rim.color, glass.rim.opacity),
        )?;
        root.Children()?.InsertAtTop(&glow.visual)?;
        root.Children()?.InsertAtTop(&rim.visual)?;
        parent.Children()?.InsertAtTop(&root)?;
        Ok(Some(Self {
            root,
            glow,
            rim,
            spot: None,
            pressed: false,
            scale: ctx.scale,
        }))
    }

    /// The pointer is at `(x, y)` on the page, over `spot` if over anything.
    pub fn point(&mut self, spot: Option<Spot>, x: f32, y: f32) -> Result<()> {
        let Some(spot) = spot else {
            return self.leave();
        };
        let t = tokens::get();
        let same = self
            .spot
            .as_ref()
            .is_some_and(|before| before.rect == spot.rect);
        let (left, top, width, height) = spot.rect;
        self.glow.put(x - left, y - top)?;
        if same {
            // Pieces drawn again since then are the ones to move from now on.
            if !self.pressed {
                self.spot = Some(spot);
            }
            return Ok(());
        }
        self.settle()?;
        place(&self.root, left, top)?;
        self.root.SetSize(nutch_render::draw::v2(width, height))?;
        self.root
            .SetCenterPoint(anim::center_point(width / 2.0, height / 2.0))?;
        self.glow.set(width, height, spot.radius)?;
        self.rim.set(width, height, spot.radius)?;
        let touch = &t.color.glass.touch;
        self.glow.reach(touch.reach * self.scale * GATHERED, 0)?;
        self.spot = Some(spot);
        // From one control to the next the light stays on: starting over from
        // nothing each time reads as a delay.
        self.light(touch.hover)
    }

    /// The button went down on what the pointer is over.
    pub fn press(&mut self) -> Result<()> {
        let Some(spot) = &self.spot else {
            return Ok(());
        };
        self.pressed = true;
        let t = tokens::get();
        let touch = &t.color.glass.touch;
        let (_, _, width, height) = spot.rect;
        let scale = pressed_scale(width, height, touch.grow * self.scale);
        self.swell(scale)?;
        // Through the whole control, however large.
        let reach = (touch.reach * self.scale).max(width.max(height));
        self.glow.reach(reach, t.motion.duration.base)?;
        self.light(touch.press)
    }

    /// The button is up: it springs back, past its size and to rest.
    pub fn release(&mut self) -> Result<()> {
        if !std::mem::take(&mut self.pressed) {
            return Ok(());
        }
        self.swell(1.0)?;
        let t = tokens::get();
        let touch = &t.color.glass.touch;
        let gathered = touch.reach * self.scale * GATHERED;
        self.glow.reach(gathered, t.motion.duration.base)?;
        self.light(touch.hover)
    }

    pub fn leave(&mut self) -> Result<()> {
        if self.spot.is_none() {
            return Ok(());
        }
        self.settle()?;
        self.spot = None;
        self.light(0.0)
    }

    /// Lets go of a control that is still pressed.
    fn settle(&mut self) -> Result<()> {
        if std::mem::take(&mut self.pressed) {
            self.swell(1.0)?;
        }
        Ok(())
    }

    fn swell(&self, scale: f32) -> Result<()> {
        let motion = &tokens::get().motion;
        // Under reduced motion only the light answers.
        let Some(spot) = self.spot.as_ref().filter(|_| !motion.reduced) else {
            return Ok(());
        };
        let spring = motion.spring.morph;
        let (x, y) = spot.middle();
        for part in &spot.parts {
            part.visual
                .SetCenterPoint(anim::center_point(x - part.origin.0, y - part.origin.1))?;
            anim::spring(&part.visual, "Scale.X", scale, spring)?;
            anim::spring(&part.visual, "Scale.Y", scale, spring)?;
        }
        anim::spring(&self.root, "Scale.X", scale, spring)?;
        anim::spring(&self.root, "Scale.Y", scale, spring)
    }

    fn light(&self, to: f32) -> Result<()> {
        let duration = tokens::get().motion.duration.instant;
        anim::ease(&self.root, "Opacity", None, to, 0, duration)
    }
}

/// A [`Touch`] for what is not a page: nothing in the other themes, and a
/// failure is only logged.
pub struct Light(Option<Touch>);

impl Light {
    pub fn new(ctx: &Ctx, parent: &ContainerVisual) -> Result<Self> {
        Touch::new(ctx, parent).map(Self)
    }

    pub fn on(&self) -> bool {
        self.0.is_some()
    }

    pub fn point(&mut self, spot: Option<Spot>, x: f32, y: f32) {
        self.with(|touch| touch.point(spot, x, y));
    }

    pub fn press(&mut self) {
        self.with(Touch::press);
    }

    pub fn release(&mut self) {
        self.with(Touch::release);
    }

    /// Puts the light out until the pointer moves again.
    pub fn leave(&mut self) {
        self.with(Touch::leave);
    }

    fn with(&mut self, act: impl FnOnce(&mut Touch) -> Result<()>) {
        if let Some(touch) = &mut self.0
            && let Err(err) = act(touch)
        {
            log::warn!("touch: {err}");
        }
    }
}
