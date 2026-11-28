//! `workspaces`: one dot per GlazeWM workspace of this monitor, the displayed
//! one wide. Click focuses.

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::store::Workspace;
use nutch_core::workspaces::Command;
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`, Workspace dots.
const DOT: f32 = 6.0;
const GAP: f32 = 5.0;
const ACTIVE: f32 = 16.0;

pub struct Workspaces {
    root: ContainerVisual,
    dots: Vec<Panel>,
    shown: Vec<Workspace>,
    /// Left edge and width of each dot, in pixels.
    spans: Vec<(f32, f32)>,
    width: f32,
}

impl Workspaces {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            dots: Vec::new(),
            shown: Vec::new(),
            spans: Vec::new(),
            width: 0.0,
        })
    }

    /// The workspaces to show: this monitor's. While GlazeWM is offline there
    /// are none, or the last known ones if they are to stay.
    fn wanted(&self, ctx: &Ctx) -> Vec<Workspace> {
        match &ctx.store.workspaces {
            Some(monitors) => monitors
                .iter()
                .find(|m| m.device.eq_ignore_ascii_case(ctx.device))
                .map(|m| m.workspaces.clone())
                .unwrap_or_default(),
            None if ctx.config.widgets.workspaces.hide_if_offline => Vec::new(),
            None => self.shown.clone(),
        }
    }
}

impl Item for Workspaces {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let wanted = self.wanted(ctx);
        if wanted == self.shown {
            return Ok(self.width);
        }
        let (dot, gap, active) = (ctx.px(DOT), ctx.px(GAP), ctx.px(ACTIVE));
        let track = ctx.tokens.color.track;
        // Dots are reused, so that a change of the displayed one animates.
        let animate = wanted.len() == self.shown.len();
        if !animate {
            self.root.Children()?.RemoveAll()?;
            self.dots.clear();
            for _ in &wanted {
                let panel = Panel::new(
                    ctx.compositor,
                    dot,
                    dot,
                    dot / 2.0,
                    track.color,
                    track.opacity,
                )?;
                panel.visual.SetSize(v2(active, dot))?;
                self.root.Children()?.InsertAtTop(&panel.visual)?;
                self.dots.push(panel);
            }
        }
        let spring = ctx.tokens.motion.spring.morph;
        let mut x = 0.0;
        self.spans.clear();
        for (workspace, panel) in wanted.iter().zip(&self.dots) {
            let width = if workspace.displayed { active } else { dot };
            if workspace.displayed {
                panel.set_color(ctx.tokens.color.ink.primary, 1.0)?;
            } else {
                panel.set_color(track.color, track.opacity)?;
            }
            if animate {
                anim::spring(&panel.geometry, "Size.X", width, spring)?;
                anim::spring(&panel.visual, "Offset.X", x, spring)?;
            } else {
                panel.geometry.SetSize(v2(width, dot))?;
                place(&panel.visual, x, 0.0)?;
            }
            self.spans.push((x, width));
            x += width + gap;
        }
        self.width = (x - gap).max(0.0);
        self.root.SetSize(v2(self.width, dot))?;
        self.shown = wanted;
        Ok(self.width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        let reach = ctx.px(GAP) / 2.0;
        let index = self
            .spans
            .iter()
            .position(|&(left, width)| x >= left - reach && x < left + width + reach)?;
        let name = self.shown.get(index)?.name.clone();
        Some(Action::Workspace(Command::Focus {
            device: ctx.device.to_owned(),
            index,
            name,
        }))
    }
}
