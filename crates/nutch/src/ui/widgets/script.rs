//! A script widget in a slot: its icon with its text or a ring of its value,
//! or the icon alone. Hidden until the script has something to show.

use nutch_core::config::{Render, Script};
use nutch_core::stats::{Level, level};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Ring, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`: the diameter of a meter ring, and the widest
/// a value gets in the closed island.
const RING: f32 = 14.0;
const GAP: f32 = 4.0;
const WIDEST: f32 = 120.0;

pub struct ScriptItem {
    id: String,
    render: Render,
    root: ContainerVisual,
    icon: TextVisual,
    text: TextVisual,
    ring: Option<Ring>,
}

impl ScriptItem {
    pub fn new(ctx: &Ctx, script: &Script) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let mut text = TextVisual::new(ctx.compositor)?;
        text.set_max_width(Some(ctx.px(WIDEST) as u32));
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(text.visual())?;
        Ok(Self {
            id: script.id.clone(),
            render: script.render,
            root,
            icon,
            text,
            ring: None,
        })
    }
}

impl Item for ScriptItem {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(output) = ctx.store.scripts.get(&self.id) else {
            return Ok(0.0);
        };
        let t = &ctx.tokens;
        let side = ctx.px(t.icon.size);
        let diameter = ctx.px(RING);
        let height = side.max(diameter);

        let text = match self.render {
            Render::Text => output
                .text
                .clone()
                .or_else(|| output.value.map(|value| format!("{value:.0}%")))
                .filter(|text| !text.is_empty()),
            Render::Ring | Render::Icon => None,
        };
        let value = output.value.filter(|_| self.render == Render::Ring);

        let mut width = 0.0;
        self.icon.visual().SetIsVisible(output.icon.is_some())?;
        if let Some(icon) = output.icon {
            let ink = if self.render == Render::Icon {
                ctx.primary()
            } else {
                ctx.secondary()
            };
            ctx.set_label(&mut self.icon, &icon.to_string(), TypeToken::Icon, ink)?;
            place(self.icon.visual(), 0.0, (height - side) / 2.0)?;
            width = side;
        }
        let gap = if width > 0.0 { ctx.px(GAP) } else { 0.0 };

        self.text.visual().SetIsVisible(text.is_some())?;
        if let Some(text) = &text {
            ctx.set_label(&mut self.text, text, TypeToken::Compact, ctx.primary())?;
            let (w, h) = self.text.size();
            place(self.text.visual(), width + gap, (height.max(h) - h) / 2.0)?;
            width += gap + w;
        }

        if let Some(ring) = &self.ring {
            ring.visual.SetIsVisible(value.is_some())?;
        }
        if let Some(value) = value {
            let color = match level(value, &t.color.thresholds) {
                Level::Normal => t.color.ink.primary,
                Level::Warn => t.color.state.warn,
                Level::Critical => t.color.state.crit,
            };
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
            place(&ring.visual, width + gap, (height - diameter) / 2.0)?;
            width += gap + diameter;
        }
        self.root.SetSize(v2(width, height))?;
        Ok(width)
    }
}
