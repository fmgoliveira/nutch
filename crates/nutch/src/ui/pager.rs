//! The expanded layer: pages side by side, moved by the wheel, and the carousel
//! indicator under them.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use nutch_core::island::Direction;
use nutch_core::tokens;
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use nutch_render::layer::blurred_copy;
use windows::Foundation::TypedEventHandler;
use windows::UI::Composition::{
    CompositionBatchTypes, CompositionObject, ContainerVisual, SpriteVisual,
};
use windows::core::{IInspectable, Result};

use super::pages::{self, Page};
use super::touch::Touch;
use super::{Ctx, center_on, container, jump, place};

struct Slot {
    /// Positioned among the pages; hidden unless current or in motion.
    holder: ContainerVisual,
    page: Box<dyn Page>,
}

pub struct Pager {
    /// Holds the strip and the indicator.
    root: ContainerVisual,
    strip: ContainerVisual,
    slots: Vec<Slot>,
    dots: Vec<Panel>,
    current: usize,
    /// How many pages to the right of the start the strip is.
    position: i32,
    width: f32,
    /// The blurred copies of a page change in flight.
    copies: Vec<SpriteVisual>,
    generation: Arc<AtomicU32>,
    /// How controls answer the pointer in a theme of glass.
    touch: Option<Touch>,
    /// Where the pointer is on the page, while it is there.
    at: Option<(f32, f32)>,
}

impl Pager {
    pub fn new(
        ctx: &Ctx,
        layer: &ContainerVisual,
        body: &CompositionObject,
        views: &[View],
        current: usize,
    ) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let width = ctx.px(size.width);
        let max_height = ctx.px(size.max_height);
        let root = container(ctx.compositor, width, max_height)?;
        center_on(&root, body, 0.0)?;
        layer.Children()?.InsertAtTop(&root)?;
        let strip = container(ctx.compositor, width, max_height)?;
        root.Children()?.InsertAtTop(&strip)?;

        let current = current.min(views.len().saturating_sub(1));
        let mut slots = Vec::with_capacity(views.len());
        for (index, &view) in views.iter().enumerate() {
            let page = pages::create(ctx, view)?;
            let holder = container(ctx.compositor, width, max_height)?;
            holder.Children()?.InsertAtTop(page.visual())?;
            holder.SetIsVisible(index == current)?;
            strip.Children()?.InsertAtTop(&holder)?;
            slots.push(Slot { holder, page });
        }

        let indicator = &ctx.tokens.indicator;
        let track = ctx.tokens.color.track;
        let (dot, active) = (ctx.px(indicator.dot), ctx.px(indicator.dot_active_width));
        let mut dots = Vec::new();
        // A single view needs no indicator.
        if views.len() > 1 {
            for _ in views {
                let panel = Panel::new(
                    ctx.compositor,
                    dot,
                    dot,
                    dot / 2.0,
                    track.color,
                    track.opacity,
                )?;
                // Wide enough for the active dot; the shape sets what shows.
                panel.visual.SetSize(v2(active, dot))?;
                root.Children()?.InsertAtTop(&panel.visual)?;
                dots.push(panel);
            }
        }

        let touch = Touch::new(ctx, &root)?;
        let mut pager = Self {
            root,
            touch,
            at: None,
            strip,
            slots,
            dots,
            current,
            position: 0,
            width,
            copies: Vec::new(),
            generation: Arc::default(),
        };
        // The current page sits where the strip is.
        if let Some(slot) = pager.slots.get(current) {
            place(&slot.holder, 0.0, 0.0)?;
        }
        pager.indicate(ctx, false)?;
        Ok(pager)
    }

    /// The island height of the current view.
    pub fn height(&self, ctx: &Ctx) -> f32 {
        let size = &ctx.tokens.size.expanded;
        self.slots
            .get(self.current)
            .map_or(size.min_height, |slot| {
                slot.page
                    .height(ctx)
                    .clamp(size.min_height, size.max_height)
            })
    }

    /// Takes the pager off its layer, to build another in its place.
    pub fn remove(&mut self) -> Result<()> {
        self.settle()?;
        self.root.Parent()?.Children()?.Remove(&self.root)
    }

    pub fn restyle(&mut self) {
        for slot in &mut self.slots {
            slot.page.restyle();
        }
    }

    /// Tells the pages that nobody sees them.
    pub fn rest(&mut self) {
        for slot in &mut self.slots {
            slot.page.rest();
        }
    }

    pub fn set_open(&mut self, open: bool) {
        for slot in &mut self.slots {
            slot.page.set_open(open);
        }
    }

    pub fn update(&mut self, ctx: &Ctx) -> Result<()> {
        for slot in &mut self.slots {
            slot.page.update(ctx)?;
        }
        self.look_again(ctx);
        self.place_indicator(ctx)
    }

    /// The indicator sits one gap above the bottom of the current view.
    fn place_indicator(&self, ctx: &Ctx) -> Result<()> {
        let indicator = &ctx.tokens.indicator;
        let dot = ctx.px(indicator.dot);
        let y = ctx.px(self.height(ctx)) - ctx.px(ctx.tokens.island.gap) - dot;
        debug_assert!(self.root.Parent().is_ok());
        for panel in &self.dots {
            anim::spring(&panel.visual, "Offset.Y", y, ctx.tokens.motion.spring.page)?;
        }
        Ok(())
    }

    /// The active dot stretches while the old one shrinks.
    fn indicate(&mut self, ctx: &Ctx, animate: bool) -> Result<()> {
        let indicator = &ctx.tokens.indicator;
        let (dot, active, gap) = (
            ctx.px(indicator.dot),
            ctx.px(indicator.dot_active_width),
            ctx.px(indicator.gap),
        );
        let count = self.dots.len();
        if count == 0 {
            return Ok(());
        }
        let total = (count - 1) as f32 * (dot + gap) + active;
        let start = ((self.width - total) / 2.0).round();
        let y = ctx.px(self.height(ctx)) - ctx.px(ctx.tokens.island.gap) - dot;
        let spring = ctx.tokens.motion.spring.page;
        let (ink, track) = (ctx.tokens.color.ink.primary, ctx.tokens.color.track);
        for (index, panel) in self.dots.iter().enumerate() {
            let wide = index == self.current;
            let length = if wide { active } else { dot };
            let x = start
                + index as f32 * (dot + gap)
                + if index > self.current {
                    active - dot
                } else {
                    0.0
                };
            panel.set_color(
                if wide { ink } else { track.color },
                if wide { 1.0 } else { track.opacity },
            )?;
            if animate {
                anim::spring(&panel.geometry, "Size.X", length, spring)?;
                anim::spring(&panel.visual, "Offset.X", x, spring)?;
            } else {
                panel.geometry.SetSize(v2(length, dot))?;
                place(&panel.visual, x, y)?;
            }
        }
        Ok(())
    }

    /// Slides to the neighboring view; the ends wrap around.
    pub fn go(&mut self, ctx: &Ctx, direction: Direction, to: usize) -> Result<()> {
        if to >= self.slots.len() || to == self.current {
            return Ok(());
        }
        self.settle()?;
        self.unlight();
        let from = self.current;
        let step = match direction {
            Direction::Next => 1,
            Direction::Previous => -1,
        };
        // The new page goes beside the old one, whatever its index, so
        // wrapping slides the same way as any other step.
        self.position += step;
        self.current = to;
        place(
            &self.slots[to].holder,
            self.position as f32 * self.width,
            0.0,
        )?;
        self.slots[to].holder.SetIsVisible(true)?;
        anim::spring(
            &self.strip,
            "Offset.X",
            -(self.position as f32) * self.width,
            ctx.tokens.motion.spring.page,
        )?;
        if ctx.tokens.motion.reduced {
            // No slide and no blurred neighbor: the new view fades in.
            self.slots[from].holder.SetIsVisible(false)?;
            let fade = ctx.tokens.motion.content.in_ms;
            anim::ease(&self.slots[to].holder, "Opacity", Some(0.0), 1.0, 0, fade)?;
        } else if let Err(err) = self.dim(ctx, from, to) {
            log::warn!("page change without blur: {err}");
        }
        self.indicate(ctx, true)?;
        self.place_indicator(ctx)
    }

    /// Puts view `to` in front at once, as when the island is about to open
    /// on it.
    pub fn jump(&mut self, ctx: &Ctx, to: usize) -> Result<()> {
        if to >= self.slots.len() || to == self.current {
            return Ok(());
        }
        self.settle()?;
        self.unlight();
        self.current = to;
        place(
            &self.slots[to].holder,
            self.position as f32 * self.width,
            0.0,
        )?;
        let x = -(self.position as f32) * self.width;
        jump(&self.strip, "Offset.X", x, 0.0)?;
        for (index, slot) in self.slots.iter().enumerate() {
            slot.holder.SetIsVisible(index == to)?;
        }
        self.indicate(ctx, false)
    }

    /// While moving, the neighbor is dim and blurred.
    fn dim(&mut self, ctx: &Ctx, from: usize, to: usize) -> Result<()> {
        let neighbor = &ctx.tokens.motion.page_neighbor;
        let (blur, dim) = (neighbor.blur * ctx.scale, neighbor.opacity);
        let duration = ctx.tokens.motion.duration.slow;
        let height = ctx.px(ctx.tokens.size.expanded.max_height);
        let batch = ctx
            .compositor
            .CreateScopedBatch(CompositionBatchTypes::Animation)?;
        let mut moving = Vec::new();
        for (index, blurred, opacity) in [
            (from, (0.0, blur), (1.0, dim)),
            (to, (blur, 0.0), (dim, 1.0)),
        ] {
            let page = self.slots[index].page.visual().clone();
            let (copy, brush) = blurred_copy(&page, (self.width, height), blurred.0)?;
            copy.SetOffset(self.slots[index].holder.Offset()?)?;
            self.strip.Children()?.InsertAtTop(&copy)?;
            anim::ease(&copy, "Opacity", Some(opacity.0), opacity.1, 0, duration)?;
            anim::ease(
                &brush.Properties()?,
                "blur.BlurAmount",
                Some(blurred.0),
                blurred.1,
                0,
                duration,
            )?;
            self.slots[index].holder.SetOpacity(0.0)?;
            self.copies.push(copy.clone());
            moving.push((copy, self.slots[index].holder.clone(), index == to));
        }
        batch.End()?;
        let strip = self.strip.Children()?;
        let generation = self.generation.clone();
        let started = generation.load(Ordering::Relaxed);
        batch.Completed(&TypedEventHandler::<IInspectable, _>::new(move |_, _| {
            if generation.load(Ordering::Relaxed) == started {
                for (copy, holder, arrived) in &moving {
                    strip.Remove(copy)?;
                    holder.SetOpacity(1.0)?;
                    holder.SetIsVisible(*arrived)?;
                }
            }
            Ok(())
        }))?;
        Ok(())
    }

    /// Ends a page change that is still running.
    fn settle(&mut self) -> Result<()> {
        self.generation.fetch_add(1, Ordering::Relaxed);
        let strip = self.strip.Children()?;
        for copy in self.copies.drain(..) {
            // Fails if the finished change already removed it.
            let _ = strip.Remove(&copy);
        }
        for (index, slot) in self.slots.iter().enumerate() {
            slot.holder.SetOpacity(1.0)?;
            slot.holder.SetIsVisible(index == self.current)?;
        }
        Ok(())
    }

    /// The current view's tiles come in one after another.
    pub fn enter(&mut self) -> Result<()> {
        self.settle()?;
        self.unlight();
        let Some(slot) = self.slots.get(self.current) else {
            return Ok(());
        };
        let motion = tokens::get().motion.content.clone();
        for (index, tile) in slot.page.tiles().iter().enumerate().skip(1) {
            anim::ease(
                tile,
                "Opacity",
                Some(0.0),
                1.0,
                motion.in_delay_ms + index as u64 * motion.stagger_ms,
                motion.in_ms,
            )?;
        }
        Ok(())
    }

    pub fn drags(&self, x: f32, y: f32) -> Option<u64> {
        self.slots.get(self.current)?.page.drags(x, y)
    }

    /// A button released at `(x, y)` pixels from the island's corner.
    pub fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button == Button::Left
            && let Some(touch) = &mut self.touch
            && let Err(err) = touch.release()
        {
            log::warn!("touch: {err}");
        }
        self.slots
            .get_mut(self.current)?
            .page
            .click(ctx, button, x, y)
    }

    pub fn press(&mut self, ctx: &Ctx, x: f32, y: f32) -> Option<Action> {
        self.glide(ctx, x, y);
        if let Some(touch) = &mut self.touch
            && let Err(err) = touch.press(ctx)
        {
            log::warn!("touch: {err}");
        }
        self.slots.get_mut(self.current)?.page.press(ctx, x, y)
    }

    pub fn drag(&mut self, ctx: &Ctx, x: f32) -> Option<Action> {
        self.slots.get_mut(self.current)?.page.drag(ctx, x)
    }

    pub fn release(&mut self) {
        if let Some(slot) = self.slots.get_mut(self.current) {
            slot.page.release();
        }
    }

    pub fn typing(&self) -> bool {
        self.slots
            .get(self.current)
            .is_some_and(|slot| slot.page.typing())
    }

    pub fn key(&mut self, ctx: &Ctx, key: char) -> Option<Action> {
        self.slots.get_mut(self.current)?.page.key(ctx, key)
    }

    /// The pointer moved to `(x, y)`: the light goes with it.
    pub fn glide(&mut self, ctx: &Ctx, x: f32, y: f32) {
        self.at = Some((x, y));
        let Some(touch) = &mut self.touch else {
            return;
        };
        let spot = self
            .slots
            .get(self.current)
            .and_then(|slot| slot.page.touch(ctx, x, y));
        if let Err(err) = touch.point(ctx, spot, x, y) {
            log::warn!("touch: {err}");
        }
    }

    /// What is under a resting pointer may have changed.
    fn look_again(&mut self, ctx: &Ctx) {
        if self.touch.is_some()
            && let Some((x, y)) = self.at
        {
            self.glide(ctx, x, y);
        }
    }

    /// Puts the light out until the pointer moves again.
    fn unlight(&mut self) {
        self.at = None;
        if let Some(touch) = &mut self.touch
            && let Err(err) = touch.leave()
        {
            log::warn!("touch: {err}");
        }
    }

    pub fn hover(&mut self, at: Option<(f32, f32)>) {
        if at.is_none() {
            self.unlight();
        }
        if let Some(slot) = self.slots.get_mut(self.current) {
            slot.page.hover(at);
        }
    }

    pub fn wheel(&mut self, ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<Action> {
        let action = self
            .slots
            .get_mut(self.current)?
            .page
            .wheel(ctx, x, y, delta);
        if action.is_some() {
            self.look_again(ctx);
        }
        action
    }
}
