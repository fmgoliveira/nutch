//! The Claude view (`docs/DESIGN.md#claude-view`): a row for each Claude Code
//! session and the 5 h and 7 d usage under them. A click on a row brings its
//! terminal up.

use std::time::Instant;

use nutch_core::action::Action;
use nutch_core::claude::Limit;
use nutch_core::hit::Button;
use nutch_core::sessions::{State, elapsed};
use nutch_core::stats::{Level, level};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Panel, Ring};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::ui::parts::Bar;
use crate::ui::{Ctx, container, place};

const ROW: f32 = 40.0;
const BETWEEN: f32 = 4.0;
/// The column of the status glyph, and the ring in it.
const STATUS: f32 = 24.0;
const RING: f32 = 14.0;
const DOT: f32 = 6.0;
/// One usage bar with its name and figure.
const USAGE: f32 = 18.0;
const THIN: f32 = 4.0;
/// Room for the name before a bar and the figure after it.
const NAME: f32 = 32.0;
const FIGURE: f32 = 40.0;

/// What one row shows.
#[derive(Clone, PartialEq)]
struct Row {
    id: String,
    project: String,
    state: State,
    line: String,
    since: String,
}

#[derive(Clone, PartialEq)]
struct Shown {
    rows: Vec<Row>,
    /// The 5 h and the 7 d limit, once a figure was fetched.
    usage: Vec<(&'static str, Limit)>,
}

pub struct Claude {
    root: ContainerVisual,
    shown: Option<Shown>,
    /// Each row's session, top and highlight.
    rows: Vec<(String, f32, Panel)>,
    height: f32,
    open: bool,
}

fn wanted(ctx: &Ctx) -> Shown {
    let now = Instant::now();
    let most = usize::from(ctx.config.widgets.claude.sessions.max_rows);
    let rows = ctx
        .store
        .sessions
        .rows()
        .into_iter()
        .take(most)
        .map(|session| Row {
            id: session.id.clone(),
            project: session.project.clone(),
            state: session.state,
            line: session.line(),
            since: session
                .prompted
                .map(|at| elapsed(now.saturating_duration_since(at)))
                .unwrap_or_default(),
        })
        .collect();
    let usage = ctx
        .store
        .claude
        .as_ref()
        .and_then(|usage| usage.record.as_ref())
        .map(|record| {
            vec![
                ("5 h", record.five_hour.clone()),
                ("7 d", record.seven_day.clone()),
            ]
        })
        .unwrap_or_default();
    Shown { rows, usage }
}

impl Claude {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let mut page = Self {
            root,
            shown: None,
            rows: Vec::new(),
            height: size.min_height,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn wipe(&mut self) -> Result<()> {
        self.shown = None;
        self.rows.clear();
        self.root.Children()?.RemoveAll()
    }

    fn build(&mut self, ctx: &Ctx, shown: &Shown) -> Result<()> {
        self.root.Children()?.RemoveAll()?;
        self.rows.clear();
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let (tall, gap) = (ctx.px(ROW), ctx.px(t.island.gap));
        let inset = ctx.px(t.space[1]);
        let status = ctx.px(STATUS);
        let children = self.root.Children()?;
        let mut y = padding;
        for row in &shown.rows {
            let back = Panel::new(
                ctx.compositor,
                width,
                tall,
                ctx.px(t.radius.control),
                t.color.tile.color,
                0.0,
            )?;
            place(&back.visual, padding, y)?;
            children.InsertAtTop(&back.visual)?;
            let middle = |size: f32| y + (tall - size) / 2.0;
            let left = padding + inset;
            match row.state {
                State::Working => {
                    let side = ctx.px(RING);
                    let track = (t.color.track.color, t.color.track.opacity);
                    let ink = t.color.ink.primary;
                    let ring = Ring::new(ctx.compositor, side, ctx.px(t.stroke.meter), track, ink)?;
                    ring.sweep(true)?;
                    place(&ring.visual, left + (status - side) / 2.0, middle(side))?;
                    children.InsertAtTop(&ring.visual)?;
                }
                State::NeedsYou | State::Idle => {
                    let side = ctx.px(DOT);
                    let (color, opacity) = match row.state {
                        State::NeedsYou => (t.color.state.warn, 1.0),
                        _ => ctx.secondary(),
                    };
                    let dot = Panel::new(ctx.compositor, side, side, side / 2.0, color, opacity)?;
                    place(&dot.visual, left + (status - side) / 2.0, middle(side))?;
                    children.InsertAtTop(&dot.visual)?;
                }
            }
            let since = ctx.label(&row.since, TypeToken::Caption, ctx.secondary(), None)?;
            let end = padding + width - inset - since.size().0;
            place(since.visual(), end, middle(since.size().1))?;
            children.InsertAtTop(since.visual())?;
            let x = left + status + inset;
            let room = Some((end - x - gap) / ctx.scale);
            let project = ctx.label(&row.project, TypeToken::Body, ctx.primary(), room)?;
            let line = ctx.label(&row.line, TypeToken::Caption, ctx.secondary(), room)?;
            let top = middle(project.size().1 + line.size().1);
            place(project.visual(), x, top)?;
            place(line.visual(), x, top + project.size().1)?;
            children.InsertAtTop(project.visual())?;
            children.InsertAtTop(line.visual())?;
            self.rows.push((row.id.clone(), y, back));
            y += tall + ctx.px(BETWEEN);
        }
        y += gap - ctx.px(BETWEEN);
        for (name, limit) in &shown.usage {
            let tall = ctx.px(USAGE);
            let label = ctx.label(name, TypeToken::Caption, ctx.secondary(), None)?;
            place(
                label.visual(),
                padding + inset,
                y + (tall - label.size().1) / 2.0,
            )?;
            children.InsertAtTop(label.visual())?;
            let start = padding + inset + ctx.px(NAME);
            let length = width - 2.0 * inset - ctx.px(NAME) - ctx.px(FIGURE);
            let bar = Bar::new(ctx, length, ctx.px(THIN))?;
            let color = match level(limit.percent, &t.color.thresholds) {
                Level::Normal => t.color.ink.primary,
                Level::Warn => t.color.state.warn,
                Level::Critical => t.color.state.crit,
            };
            bar.fill.set_color(color, 1.0)?;
            bar.set(limit.percent / 100.0)?;
            place(&bar.root, start, y + (tall - ctx.px(THIN)) / 2.0)?;
            children.InsertAtTop(&bar.root)?;
            let figure = ctx.label(
                &format!("{:.0}%", limit.percent),
                TypeToken::Caption,
                ctx.primary(),
                None,
            )?;
            place(
                figure.visual(),
                padding + width - inset - figure.size().0,
                y + (tall - figure.size().1) / 2.0,
            )?;
            children.InsertAtTop(figure.visual())?;
            y += tall;
        }
        Ok(())
    }

    fn at(&self, ctx: &Ctx, y: f32) -> Option<&str> {
        let tall = ctx.px(ROW);
        self.rows
            .iter()
            .find(|(_, top, _)| y >= *top && y < top + tall)
            .map(|(id, ..)| id.as_str())
    }
}

impl Page for Claude {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, _ctx: &Ctx) -> f32 {
        self.height
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let shown = wanted(ctx);
        let t = &ctx.tokens;
        let count = shown.rows.len() as f32;
        let below = 2.0 * t.island.gap + t.indicator.dot;
        self.height = (t.island.padding
            + count * ROW
            + (count - 1.0).max(0.0) * BETWEEN
            + t.island.gap
            + shown.usage.len() as f32 * USAGE
            + below)
            .clamp(t.size.expanded.min_height, t.size.expanded.max_height);
        // Drawn only while looked at, so no ring turns unseen.
        if !self.open {
            if self.shown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        }
        if self.shown.as_ref() != Some(&shown) {
            self.build(ctx, &shown)?;
            self.shown = Some(shown);
        }
        Ok(())
    }

    fn tiles(&self) -> Vec<Visual> {
        self.root.cast().into_iter().collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, _x: f32, y: f32) -> Option<Action> {
        let id = self.at(ctx, y)?.to_owned();
        (button == Button::Left).then_some(Action::FocusSession(id))
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        let side = self
            .rows
            .first()
            .and_then(|(.., back)| back.visual.Size().ok())
            .map_or(0.0, |size| size.Y);
        for (_, top, back) in &self.rows {
            let over = at.is_some_and(|(_, y)| y >= *top && y < top + side);
            let opacity = if over { tile.hover_opacity } else { 0.0 };
            if let Err(err) = back.set_color(tile.color, opacity) {
                log::warn!("claude view: {err}");
            }
        }
    }
}
