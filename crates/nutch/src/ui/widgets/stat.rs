//! `cpu` and `ram`: the widget's icon and a ring that fills with the use, in
//! the state color past the thresholds.

use nutch_core::stats::{Level, level};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Ring, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`: the diameter of a meter ring.
const RING: f32 = 14.0;
const GAP: f32 = 4.0;

#[derive(Clone, Copy)]
pub enum Kind {
    Cpu,
    Ram,
}

pub struct Stat {
    kind: Kind,
    root: ContainerVisual,
    icon: TextVisual,
    ring: Option<Ring>,
}

impl Stat {
    pub fn new(ctx: &Ctx, kind: Kind) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        Ok(Self {
            kind,
            root,
            icon,
            ring: None,
        })
    }
}

impl Item for Stat {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let (glyph, value) = match self.kind {
            Kind::Cpu => ('\u{EEA1}', ctx.store.stats.cpu.last()),
            Kind::Ram => ('\u{EEA0}', ctx.store.stats.ram.last()),
        };
        // An empty ring until the first reading, so that the island does not
        // change width as it arrives.
        let value = value.unwrap_or(0.0);
        let t = &ctx.tokens;
        let state = &t.color.state;
        let color = match level(value, &t.color.thresholds) {
            Level::Normal => t.color.ink.primary,
            Level::Warn => state.warn,
            Level::Critical => state.crit,
        };
        let side = ctx.px(t.icon.size);
        let diameter = ctx.px(RING);
        let height = side.max(diameter);
        ctx.set_label(
            &mut self.icon,
            &glyph.to_string(),
            TypeToken::Icon,
            ctx.secondary(),
        )?;
        place(self.icon.visual(), 0.0, (height - side) / 2.0)?;
        let ring = match &mut self.ring {
            Some(ring) => ring,
            empty => {
                let track = (t.color.track.color, t.color.track.opacity);
                let ring = Ring::new(
                    ctx.compositor,
                    diameter,
                    ctx.px(t.stroke.meter),
                    track,
                    color,
                )?;
                self.root.Children()?.InsertAtTop(&ring.visual)?;
                empty.insert(ring)
            }
        };
        ring.set(value / 100.0, color)?;
        let x = side + ctx.px(GAP);
        place(&ring.visual, x, (height - diameter) / 2.0)?;
        self.root.SetSize(v2(x + diameter, height))?;
        Ok(x + diameter)
    }
}
