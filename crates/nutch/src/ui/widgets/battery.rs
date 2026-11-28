//! `battery`: a ring that empties with the charge, or the percentage, in the
//! state color at the low thresholds and green above them (`green: false`
//! keeps the primary ink there). While plugged in a bolt shows inside the ring,
//! or before the percentage.

use nutch_core::config::BatteryStyle;
use nutch_core::power::{Severity, severity};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Ring, bolt, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, ShapeVisual};
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

const CHARGING: char = '\u{E945}';
/// `docs/DESIGN.md#components`: space between an icon and its value, and the
/// diameter of a meter ring.
const GAP: f32 = 8.0;
/// A little larger than other meter rings, to hold the bolt.
const RING: f32 = 16.0;
/// The bolt inside the ring.
const BOLT: (f32, f32) = (7.0, 9.0);

pub struct BatteryItem {
    root: ContainerVisual,
    icon: TextVisual,
    value: TextVisual,
    ring: Option<Ring>,
    /// The bolt in the ring while charging.
    bolt: Option<ShapeVisual>,
}

impl BatteryItem {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let value = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(value.visual())?;
        Ok(Self {
            root,
            icon,
            value,
            ring: None,
            bolt: None,
        })
    }
}

impl Item for BatteryItem {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(battery) = ctx.store.battery else {
            return Ok(0.0);
        };
        let t = &ctx.tokens;
        let state = &t.color.state;
        let (rgb, opacity) = match severity(&battery) {
            Severity::Critical => (state.crit, 1.0),
            Severity::Low => (state.warn, 1.0),
            Severity::Normal if ctx.config.widgets.battery.green => (state.good, 1.0),
            Severity::Normal => ctx.primary(),
        };
        let side = ctx.px(t.icon.size);
        let ring = ctx.config.widgets.battery.style == BatteryStyle::Ring;
        // Plugged in, like YASB's charging icon: Windows reports a battery held
        // below full by a charge limit as not charging, which hid the bolt.
        let plugged = battery.charging || battery.on_ac;
        // The value's size: the ring, or the percentage as text.
        let (width, height) = if ring {
            let diameter = ctx.px(RING);
            if self.ring.is_none() {
                let track = (t.color.track.color, t.color.track.opacity);
                let created =
                    Ring::new(ctx.compositor, diameter, ctx.px(t.stroke.meter), track, rgb)?;
                self.root.Children()?.InsertAtTop(&created.visual)?;
                self.ring = Some(created);
            }
            if let Some(ring) = &self.ring {
                ring.set(f32::from(battery.percent) / 100.0, rgb)?;
            }
            (diameter, diameter)
        } else {
            let text = format!("{}%", battery.percent);
            ctx.set_label(&mut self.value, &text, TypeToken::Compact, (rgb, opacity))?;
            self.value.size()
        };
        self.value.visual().SetIsVisible(!ring)?;

        let height = height.max(side);
        let mut x = 0.0;
        self.icon.visual().SetIsVisible(plugged && !ring)?;
        if plugged && !ring {
            ctx.set_label(
                &mut self.icon,
                &CHARGING.to_string(),
                TypeToken::Icon,
                ctx.secondary(),
            )?;
            place(self.icon.visual(), 0.0, (height - side) / 2.0)?;
            x = side + ctx.px(GAP) / 2.0;
        }
        match &self.ring {
            Some(meter) => {
                let top = (height - width) / 2.0;
                place(&meter.visual, x, top)?;
                if self.bolt.is_none() {
                    let (w, h) = (ctx.px(BOLT.0), ctx.px(BOLT.1));
                    let created = bolt(ctx.compositor, w, h, t.color.ink.primary)?;
                    self.root.Children()?.InsertAtTop(&created)?;
                    self.bolt = Some(created);
                }
                if let Some(mark) = &self.bolt {
                    let size = mark.Size()?;
                    place(
                        mark,
                        x + (width - size.X) / 2.0,
                        top + (width - size.Y) / 2.0,
                    )?;
                    mark.SetIsVisible(plugged)?;
                }
            }
            None => place(self.value.visual(), x, (height - self.value.size().1) / 2.0)?,
        }
        self.root.SetSize(v2(x + width, height))?;
        Ok(x + width)
    }
}
