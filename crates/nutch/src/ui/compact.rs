//! The compact layer: three slots of widgets. The left and right slots hug the
//! island's sides as it morphs; the center slot stays centered.

use nutch_core::action::Action;
use nutch_core::clock::Tick;
use nutch_core::config::{CompactSlots, Slot as SlotName};
use nutch_core::hit::Button;
use nutch_render::anim;
use windows::UI::Composition::{CompositionObject, ContainerVisual};
use windows::core::{Interface, Result};

use super::touch::{Light, Spot};
use super::widgets::{self, Item};
use super::{Ctx, container, place};

struct Placed {
    item: Box<dyn Item>,
    /// Offset inside its slot and width, in pixels; zero width is hidden.
    x: f32,
    width: f32,
}

struct Slot {
    visual: ContainerVisual,
    items: Vec<Placed>,
    width: f32,
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Center,
    Right,
}

pub struct Compact {
    slots: [Slot; 3],
    height: f32,
    padding: f32,
    gap: f32,
    /// The width the island needs, in device-independent pixels.
    island_width: f32,
    pub light: Light,
    /// Where the pointer is and the island's size, in pixels.
    pointed: Option<((f32, f32), (f32, f32))>,
}

impl Compact {
    pub fn new(
        ctx: &Ctx,
        layer: &ContainerVisual,
        body: &CompositionObject,
        slots: &CompactSlots,
    ) -> Result<Self> {
        let t = &ctx.tokens;
        let height = ctx.px(t.size.compact.height);
        let padding = ctx.px(t.island.padding);
        let build = |names: &[String], side: Side| -> Result<Slot> {
            let visual = container(ctx.compositor, 0.0, height)?;
            let own: CompositionObject = visual.cast()?;
            let x = match side {
                Side::Left => format!("{padding}"),
                Side::Center => "Floor((body.Size.X - own.Size.X) / 2 + 0.5)".to_owned(),
                Side::Right => format!("body.Size.X - own.Size.X - {padding}"),
            };
            // Centered in the visible part, so Peek grows around the content.
            anim::bind(
                &visual,
                "Offset",
                &format!(
                    "Vector3({x}, Floor(Max(0, -body.Offset.Y) + \
                     (body.Size.Y - Max(0, -body.Offset.Y) - own.Size.Y) / 2 + 0.5), 0)"
                ),
                &[("body", body), ("own", &own)],
            )?;
            layer.Children()?.InsertAtTop(&visual)?;
            let mut items = Vec::new();
            for name in names {
                if ctx.config.widgets.hidden.contains(name) {
                    continue;
                }
                let Some(created) = widgets::create(ctx, name) else {
                    continue;
                };
                let item = created.inspect_err(|err| log::warn!("widget {name}: {err}"));
                if let Ok(item) = item {
                    visual.Children()?.InsertAtTop(item.visual())?;
                    items.push(Placed {
                        item,
                        x: 0.0,
                        width: 0.0,
                    });
                }
            }
            Ok(Slot {
                visual,
                items,
                width: 0.0,
            })
        };
        // The call chip joins the slot `widgets.call.slot` names in every
        // profile that does not place it itself, on the side nearest the
        // centre, so the clock stays in sight during a call.
        let mut left = slots.left.clone();
        let mut center = slots.center.clone();
        let mut right = slots.right.clone();
        let listed = |wanted: &str| {
            [&slots.left, &slots.center, &slots.right]
                .iter()
                .any(|slot| slot.iter().any(|name| name == wanted))
        };
        if ctx.config.widgets.call.enabled && !listed("call") {
            let call = "call".to_owned();
            match ctx.config.widgets.call.slot {
                SlotName::Left => left.push(call),
                SlotName::Center => center.push(call),
                SlotName::Right => right.insert(0, call),
            }
        }
        // The timer's chip stands beside the clock too, while a timer runs.
        if ctx.config.widgets.timer.enabled && !listed("timer") {
            center.push("timer".to_owned());
        }
        // The shelf glyph joins the right of every profile that does not
        // place it itself.
        if !listed("shelf") {
            right.push("shelf".to_owned());
        }
        // So do the privacy dots, in the slot `widgets.privacy.slot` names.
        let CompactSlots {
            left,
            center,
            right,
        } = CompactSlots {
            left,
            center,
            right,
        }
        .with_privacy(&ctx.config.widgets.privacy);
        let slots = [
            build(&left, Side::Left)?,
            build(&center, Side::Center)?,
            build(&right, Side::Right)?,
        ];
        // From the visible corner of the island, like the slots.
        let over = container(ctx.compositor, 0.0, 0.0)?;
        anim::bind(
            &over,
            "Offset",
            "Vector3(0, Floor(Max(0, -body.Offset.Y)), 0)",
            &[("body", body)],
        )?;
        layer.Children()?.InsertAtTop(&over)?;
        let mut compact = Self {
            light: Light::new(ctx, &over)?,
            pointed: None,
            slots,
            height,
            padding,
            gap: ctx.px(t.island.compact_gap),
            island_width: t.size.compact.min_width,
        };
        compact.update(ctx)?;
        Ok(compact)
    }

    /// Lets every widget redraw what changed and lays the slots out again.
    /// Returns whether the island needs a different width.
    pub fn update(&mut self, ctx: &Ctx) -> Result<bool> {
        // A widget can take the whole of its slot, as media does the left one.
        for slot in &mut self.slots {
            let takes_over = slot
                .items
                .iter()
                .position(|placed| placed.item.takes_over(ctx));
            let mut x = 0.0;
            for (index, placed) in slot.items.iter_mut().enumerate() {
                let replaced = takes_over.is_some_and(|owner| owner != index);
                let width = if replaced {
                    0.0
                } else {
                    placed.item.update(ctx).unwrap_or_else(|err| {
                        log::warn!("widget update: {err}");
                        0.0
                    })
                };
                let visual = placed.item.visual();
                visual.SetIsVisible(width > 0.0)?;
                if width > 0.0 {
                    if x > 0.0 {
                        x += self.gap;
                    }
                    let item_height = visual.Size()?.Y;
                    place(visual, x, (self.height - item_height) / 2.0)?;
                    placed.x = x;
                    x += width;
                }
                placed.width = width;
            }
            slot.width = x;
            slot.visual
                .SetSize(nutch_render::draw::v2(x, self.height))?;
        }
        let [left, center, right] = [
            self.slots[0].width,
            self.slots[1].width,
            self.slots[2].width,
        ];
        let sides = left.max(right);
        // The center slot is centered on the island, so both sides get the
        // room of the wider one.
        let content = if center > 0.0 {
            center + 2.0 * sides + if sides > 0.0 { 2.0 * self.gap } else { 0.0 }
        } else {
            left + right
                + if left > 0.0 && right > 0.0 {
                    self.gap
                } else {
                    0.0
                }
        };
        let size = &ctx.tokens.size.compact;
        let width = ((content + 2.0 * self.padding) / ctx.scale)
            .ceil()
            .clamp(size.min_width, size.max_width);
        let changed = width != self.island_width;
        self.island_width = width;
        if changed {
            // Everything is about to move away from under the pointer.
            self.unlight();
        } else if let Some((at, size)) = self.pointed {
            self.glide(ctx, at, size);
        }
        Ok(changed)
    }

    /// The fastest any widget needs updating by itself.
    pub fn tick(&self, ctx: &Ctx) -> Option<Tick> {
        self.slots
            .iter()
            .flat_map(|slot| &slot.items)
            .filter_map(|placed| placed.item.tick(ctx))
            .max()
    }

    pub fn island_width(&self) -> f32 {
        self.island_width
    }

    /// Left edge of each slot for an island of `width` pixels.
    fn slot_origin(&self, index: usize, width: f32) -> f32 {
        let own = self.slots[index].width;
        match index {
            0 => self.padding,
            1 => ((width - own) / 2.0).round(),
            _ => width - own - self.padding,
        }
    }

    /// The widget at `x` pixels from the left of an island `width` wide, and
    /// where that is inside the widget.
    fn at(&mut self, x: f32, width: f32) -> Option<(&mut Box<dyn Item>, f32)> {
        let reach = self.gap / 2.0;
        let origins = [0, 1, 2].map(|index| self.slot_origin(index, width));
        for (slot, origin) in self.slots.iter_mut().zip(origins) {
            for placed in &mut slot.items {
                let left = origin + placed.x;
                if placed.width > 0.0 && x >= left - reach && x < left + placed.width + reach {
                    return Some((&mut placed.item, x - left));
                }
            }
        }
        None
    }

    /// The pointer moved to `at`, from the corner of an island of `size`
    /// pixels: a widget with something to click lights up.
    pub fn glide(&mut self, ctx: &Ctx, at: (f32, f32), size: (f32, f32)) {
        if !self.light.on() {
            return;
        }
        self.pointed = Some((at, size));
        let spot = self.touch(ctx, at.0, size);
        self.light.point(spot, at.0, at.1);
    }

    pub fn unlight(&mut self) {
        self.pointed = None;
        self.light.leave();
    }

    fn touch(&mut self, ctx: &Ctx, x: f32, (width, height): (f32, f32)) -> Option<Spot> {
        let (gap, tall) = (self.gap, ctx.px(ctx.tokens.size.hit_min));
        let (item, inside) = self.at(x, width)?;
        if !item.holds_open() {
            return None;
        }
        let own = item.visual().Size().ok()?;
        let corner = (x - inside, ((height - own.Y) / 2.0).round());
        if let Some(part) = item.part(ctx, inside) {
            return part.map(|part| part.spot(corner));
        }
        // Up to the middle of the gaps, and never narrower than it is tall.
        let wide = (own.X + gap).max(tall);
        let rect = (
            corner.0 + (own.X - wide) / 2.0,
            (height - tall) / 2.0,
            wide,
            tall,
        );
        Some(Spot::new(rect, tall / 2.0).with_at(item.visual(), corner))
    }

    /// Whether `x` pixels from the left is on a widget with something to
    /// click.
    pub fn holds_open(&mut self, x: f32, width: f32) -> bool {
        self.at(x, width).is_some_and(|(item, _)| item.holds_open())
    }

    /// The span, in pixels from the left, of the widget at `x` if resting on
    /// it explains it.
    pub fn explained(&mut self, x: f32, width: f32) -> Option<(f32, f32)> {
        let gap = self.gap;
        let (item, inside) = self.at(x, width)?;
        if !item.explains() {
            return None;
        }
        // Wider than what it takes to get there, so that a small move stays.
        let own = item.visual().Size().ok()?.X;
        let left = x - inside;
        Some((left - gap, left + own + gap))
    }

    /// A button released on the explanation, which stands for the widget.
    pub fn click_explained(&mut self, ctx: &Ctx, button: Button) -> Option<Action> {
        self.slots
            .iter_mut()
            .flat_map(|slot| &mut slot.items)
            .find(|placed| placed.item.explains())
            .and_then(|placed| placed.item.click(ctx, button, 0.0))
    }

    /// Whether `x` pixels from the left is on a widget that can be dragged
    /// out.
    pub fn drags(&mut self, x: f32, width: f32) -> bool {
        self.at(x, width).is_some_and(|(item, _)| item.drags())
    }

    /// A button released on the compact island. `None` means no widget wants
    /// it.
    pub fn click(&mut self, ctx: &Ctx, button: Button, x: f32, width: f32) -> Option<Action> {
        let (item, inside) = self.at(x, width)?;
        item.click(ctx, button, inside)
    }
}
