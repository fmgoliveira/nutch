//! `battery`: a ring that empties with the charge, or the percentage, with a
//! charging icon while charging, in the state color at the low thresholds.

use nutch_core::config::BatteryStyle;
use nutch_core::power::{Severity, severity};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Ring, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

const CHARGING: char = '\u{E945}';
/// `docs/DESIGN.md#components`: space between an icon and its value, and the
/// diameter of a meter ring.
const GAP: f32 = 8.0;
const RING: f32 = 14.0;

pub struct BatteryItem {
    root: ContainerVisual,
    icon: TextVisual,
    value: TextVisual,
    ring: Option<Ring>,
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
            Severity::Normal => ctx.primary(),
        };
        let side = ctx.px(t.icon.size);
        let ring = ctx.config.widgets.battery.style == BatteryStyle::Ring;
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
        self.icon.visual().SetIsVisible(battery.charging)?;
        if battery.charging {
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
            Some(ring) => place(&ring.visual, x, (height - width) / 2.0)?,
            None => place(self.value.visual(), x, (height - self.value.size().1) / 2.0)?,
        }
        self.root.SetSize(v2(x + width, height))?;
        Ok(x + width)
    }
}
