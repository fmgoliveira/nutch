//! `workspaces`: this monitor's workspaces, from Wyndow, GlazeWM or
//! Komorebi, as dots
//! (the displayed one wide) or by name (the displayed one bright), as
//! `widgets.workspaces.show` says. Click focuses.

use nutch_core::action::Action;
use nutch_core::config::WorkspaceLabels;
use nutch_core::hit::Button;
use nutch_core::store::Workspace;
use nutch_core::text::TypeToken;
use nutch_core::workspaces::{Command, visible};
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use nutch_render::text::TextVisual;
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
    names: Vec<TextVisual>,
    /// How they were drawn last.
    labels: WorkspaceLabels,
    /// The workspaces drawn, with their place on the monitor.
    shown: Vec<(usize, Workspace)>,
    /// Left edge and width of each one drawn, in pixels.
    spans: Vec<(f32, f32)>,
    width: f32,
}

impl Workspaces {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            dots: Vec::new(),
            names: Vec::new(),
            labels: WorkspaceLabels::default(),
            shown: Vec::new(),
            spans: Vec::new(),
            width: 0.0,
        })
    }

    /// The workspaces to show: this monitor's, without the empty ones if
    /// they are hidden. While the window manager is offline there are none,
    /// or the last known ones if they are to stay.
    fn wanted(&self, ctx: &Ctx) -> Vec<(usize, Workspace)> {
        let options = &ctx.config.widgets.workspaces;
        match &ctx.store.workspaces {
            Some(monitors) => monitors
                .iter()
                .find(|m| m.device.eq_ignore_ascii_case(ctx.device))
                .map(|m| {
                    visible(m, options.hide_empty_workspaces)
                        .map(|(index, w)| (index, w.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            None if options.hide_if_offline => Vec::new(),
            None => self.shown.clone(),
        }
    }

    fn draw_dots(&mut self, ctx: &Ctx, wanted: &[(usize, Workspace)]) -> Result<()> {
        let (dot, gap, active) = (ctx.px(DOT), ctx.px(GAP), ctx.px(ACTIVE));
        let track = ctx.tokens.color.track;
        // Dots are reused, so that a change of the displayed one animates.
        let animate = self.labels == WorkspaceLabels::Dots && wanted.len() == self.dots.len();
        if !animate {
            self.root.Children()?.RemoveAll()?;
            self.dots.clear();
            self.names.clear();
            for _ in wanted {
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
        for ((_, workspace), panel) in wanted.iter().zip(&self.dots) {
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
        self.root.SetSize(v2(self.width, dot))
    }

    fn draw_names(&mut self, ctx: &Ctx, wanted: &[(usize, Workspace)]) -> Result<()> {
        let gap = ctx.px(ctx.tokens.space[1]);
        if self.labels != WorkspaceLabels::Names || wanted.len() != self.names.len() {
            self.root.Children()?.RemoveAll()?;
            self.dots.clear();
            self.names.clear();
            for _ in wanted {
                let label = TextVisual::new(ctx.compositor)?;
                self.root.Children()?.InsertAtTop(label.visual())?;
                self.names.push(label);
            }
        }
        let mut x = 0.0;
        let mut height: f32 = 0.0;
        self.spans.clear();
        for ((_, workspace), label) in wanted.iter().zip(&mut self.names) {
            let color = if workspace.displayed {
                ctx.primary()
            } else {
                ctx.secondary()
            };
            ctx.set_label(label, &workspace.name, TypeToken::Compact, color)?;
            let (width, tall) = label.size();
            place(label.visual(), x, 0.0)?;
            self.spans.push((x, width));
            height = height.max(tall);
            x += width + gap;
        }
        self.width = (x - gap).max(0.0);
        self.root.SetSize(v2(self.width, height))
    }
}

impl Item for Workspaces {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let wanted = self.wanted(ctx);
        let labels = ctx.config.widgets.workspaces.show;
        if wanted == self.shown && labels == self.labels {
            return Ok(self.width);
        }
        match labels {
            WorkspaceLabels::Dots => self.draw_dots(ctx, &wanted)?,
            WorkspaceLabels::Names => self.draw_names(ctx, &wanted)?,
        }
        self.labels = labels;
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
        let at = self
            .spans
            .iter()
            .position(|&(left, width)| x >= left - reach && x < left + width + reach)?;
        let (index, workspace) = self.shown.get(at)?;
        Some(Action::Workspace(Command::Focus {
            device: ctx.device.to_owned(),
            index: *index,
            name: workspace.name.clone(),
        }))
    }
}
