//! `claude`: a ring of the 5-hour or 7-day usage. Right-click switches between
//! them, middle-click fetches again, and a dot warns that the figures are
//! stale. While a Claude Code session works the ring sweeps instead, and the
//! dot also says that one needs you.

use nutch_core::action::Action;
use nutch_core::config::ClaudeRing;
use nutch_core::hit::Button;
use nutch_core::sessions::State;
use nutch_core::stats::{Level, level};
use nutch_render::draw::{Panel, Ring, v2};
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`: the diameter of a meter ring, and of a badge.
const RING: f32 = 14.0;
const BADGE: f32 = 6.0;

pub struct Claude {
    root: ContainerVisual,
    ring: Option<(Ring, Panel)>,
    /// Chosen by right-click; the config's choice until then.
    chosen: Option<ClaudeRing>,
    /// The arc is turning.
    sweeping: bool,
}

impl Claude {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            ring: None,
            chosen: None,
            sweeping: false,
        })
    }
}

impl Item for Claude {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let usage = ctx.store.claude.as_ref();
        let sessions = &ctx.store.sessions;
        if usage.is_none() && sessions.is_empty() {
            return Ok(0.0);
        }
        let working = sessions.any(State::Working);
        let stale = usage.is_some_and(|usage| usage.stale);
        let warned = stale || sessions.any(State::NeedsYou);
        let which = self.chosen.unwrap_or(ctx.config.widgets.claude.ring);
        let percent = usage
            .and_then(|usage| usage.record.as_ref())
            .map_or(0.0, |r| r.ring(which).percent);
        let t = &ctx.tokens;
        let color = match level(percent, &t.color.thresholds) {
            Level::Normal => t.color.ink.primary,
            Level::Warn => t.color.state.warn,
            Level::Critical => t.color.state.crit,
        };
        let diameter = ctx.px(RING);
        let badge = ctx.px(BADGE);
        // The badge reaches a little past the ring's top right.
        let overhang = (badge / 2.0).floor();
        let (ring, dot) = match &mut self.ring {
            Some(parts) => parts,
            empty => {
                let track = (t.color.track.color, t.color.track.opacity);
                let ring = Ring::new(
                    ctx.compositor,
                    diameter,
                    ctx.px(t.stroke.meter),
                    track,
                    color,
                )?;
                let dot = Panel::new(
                    ctx.compositor,
                    badge,
                    badge,
                    badge / 2.0,
                    t.color.state.warn,
                    1.0,
                )?;
                place(&ring.visual, 0.0, overhang)?;
                place(&dot.visual, diameter - badge + overhang, 0.0)?;
                self.root.Children()?.InsertAtTop(&ring.visual)?;
                self.root.Children()?.InsertAtTop(&dot.visual)?;
                empty.insert((ring, dot))
            }
        };
        if working != self.sweeping {
            self.sweeping = working;
            ring.sweep(working)?;
        }
        if !working {
            ring.set(percent / 100.0, color)?;
        }
        dot.visual.SetIsVisible(warned)?;
        let width = if warned {
            diameter + overhang
        } else {
            diameter
        };
        // The ring stays centered on the row.
        self.root.SetSize(v2(width, diameter + 2.0 * overhang))?;
        Ok(width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn click(&mut self, ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        match button {
            Button::Right => {
                let now = self.chosen.unwrap_or(ctx.config.widgets.claude.ring);
                self.chosen = Some(match now {
                    ClaudeRing::FiveHour => ClaudeRing::SevenDay,
                    ClaudeRing::SevenDay => ClaudeRing::FiveHour,
                });
                Some(Action::Redraw)
            }
            Button::Middle => Some(Action::RefreshClaude),
            Button::Left => None,
        }
    }
}
