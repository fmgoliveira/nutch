//! `workspaces`: this monitor's workspaces, from Wyndow, GlazeWM or
//! Komorebi, as dots
//! (the displayed one wide) or by name (the displayed one bright), as
//! `widgets.workspaces.show` says. With `mark_occupied`, the ones holding
//! windows are drawn brighter than the empty ones. Click focuses.

use nutch_core::action::Action;
use nutch_core::config::WorkspaceLabels;
use nutch_core::hit::Button;
use nutch_core::store::Workspace;
use nutch_core::text::TypeToken;
use nutch_core::workspaces::{Command, Mark, mark, visible};
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::{Item, Part};
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`, Workspace dots.
const DOT: f32 = 6.0;
const GAP: f32 = 5.0;
const ACTIVE: f32 = 16.0;
/// With `mark_occupied`, an empty workspace's name at this share of the
/// secondary ink's opacity.
const EMPTY_NAME: f32 = 0.5;

pub struct Workspaces {
    root: ContainerVisual,
    dots: Vec<Panel>,
    names: Vec<TextVisual>,
    /// How they were drawn last.
    labels: WorkspaceLabels,
    marked: bool,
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
            marked: false,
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
        let marked = ctx.config.widgets.workspaces.mark_occupied;
        let mut x = 0.0;
        self.spans.clear();
        for ((_, workspace), panel) in wanted.iter().zip(&self.dots) {
            let width = if workspace.displayed { active } else { dot };
            let (color, opacity) = match mark(workspace, marked) {
                Mark::Displayed => ctx.primary(),
                Mark::Occupied => ctx.secondary(),
                Mark::Rest => (track.color, track.opacity),
            };
            panel.set_color(color, opacity)?;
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
        let marked = ctx.config.widgets.workspaces.mark_occupied;
        let mut x = 0.0;
        let mut height: f32 = 0.0;
        self.spans.clear();
        for ((_, workspace), label) in wanted.iter().zip(&mut self.names) {
            let color = match mark(workspace, marked) {
                Mark::Displayed => ctx.primary(),
                // Unmarked, every other name is secondary ink, as before.
                Mark::Occupied => ctx.secondary(),
                Mark::Rest if !marked => ctx.secondary(),
                // Empty, marked: half as strong as the ones with windows.
                Mark::Rest => {
                    let (ink, opacity) = ctx.secondary();
                    (ink, opacity * EMPTY_NAME)
                }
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

impl Workspaces {
    /// The workspace at `x` pixels into the widget.
    fn at(&self, ctx: &Ctx, x: f32) -> Option<usize> {
        let reach = ctx.px(GAP) / 2.0;
        self.spans
            .iter()
            .position(|&(left, width)| x >= left - reach && x < left + width + reach)
    }
}

impl Item for Workspaces {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let wanted = self.wanted(ctx);
        let labels = ctx.config.widgets.workspaces.show;
        let marked = ctx.config.widgets.workspaces.mark_occupied;
        if wanted == self.shown && labels == self.labels && marked == self.marked {
            return Ok(self.width);
        }
        match labels {
            WorkspaceLabels::Dots => self.draw_dots(ctx, &wanted)?,
            WorkspaceLabels::Names => self.draw_names(ctx, &wanted)?,
        }
        self.labels = labels;
        self.marked = marked;
        self.shown = wanted;
        Ok(self.width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn part(&self, ctx: &Ctx, x: f32) -> Option<Option<Part>> {
        let part = |index: usize| {
            let (left, width) = *self.spans.get(index)?;
            let visual: Visual = match self.dots.get(index) {
                Some(dot) => dot.visual.cast().ok()?,
                None => self.names.get(index)?.visual().cast().ok()?,
            };
            let height = self.root.Size().ok()?.Y;
            let reach = ctx.px(GAP) / 2.0;
            Some(Part {
                visual,
                origin: (left, 0.0),
                rect: (
                    left - reach,
                    -reach,
                    width + 2.0 * reach,
                    height + 2.0 * reach,
                ),
            })
        };
        Some(self.at(ctx, x).and_then(part))
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        let at = self.at(ctx, x)?;
        let (index, workspace) = self.shown.get(at)?;
        Some(Action::Workspace(Command::Focus {
            device: ctx.device.to_owned(),
            index: *index,
            name: workspace.name.clone(),
        }))
    }
}
