//! The Claude view (`docs/DESIGN.md#claude-view`): a card for each Claude Code
//! session and, at the bottom, a tile each for the 5 h and 7 d usage. A click
//! on a card brings its terminal up.

use std::time::Instant;

use chrono::Utc;
use nutch_core::action::Action;
use nutch_core::claude::{Limit, forecast};
use nutch_core::hit::Button;
use nutch_core::sessions::{State, elapsed};
use nutch_core::stats::{Level, level};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Panel, Ring};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::ui::parts::{Bar, glyph};
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, place};

/// The least and the most height of a session's card, and the space between.
const ROW: f32 = 52.0;
const TALLEST: f32 = 68.0;
const BETWEEN: f32 = 8.0;
/// The status circle and the ring around it, as the Controls cards' switch.
const ROUND: f32 = 36.0;
const INSET: f32 = 12.0;
/// The pill the time stands in.
const PILL: f32 = 22.0;
/// A usage tile and the bar at its bottom.
const USAGE: f32 = 60.0;
const THIN: f32 = 4.0;

const NEEDS: char = '\u{E7BA}';
const IDLE: char = '\u{E73E}';

/// The icon of what a session is doing.
fn icon_of(tool: Option<&str>) -> char {
    match tool {
        Some("Bash" | "PowerShell") => '\u{E756}',
        Some("Edit" | "MultiEdit" | "Write" | "NotebookEdit") => '\u{E70F}',
        Some("Read") => '\u{E8A5}',
        Some("Grep" | "Glob") => '\u{E721}',
        Some("WebFetch" | "WebSearch") => '\u{E774}',
        Some("Agent" | "Task") => '\u{E99A}',
        Some(_) => '\u{E90F}',
        // Thinking, before any tool.
        None => '\u{E712}',
    }
}

/// What one row shows.
#[derive(Clone, PartialEq)]
struct Row {
    id: String,
    project: String,
    state: State,
    icon: char,
    line: String,
    since: String,
}

#[derive(Clone, PartialEq)]
struct Shown {
    rows: Vec<Row>,
    /// The 5 h and the 7 d limit, once a figure was fetched.
    usage: Vec<Tile>,
}

/// What one usage tile shows.
#[derive(Clone, PartialEq)]
struct Tile {
    name: &'static str,
    limit: Limit,
    /// When it runs out, where that is before it starts over.
    forecast: Option<String>,
}

pub struct Claude {
    root: ContainerVisual,
    shown: Option<Shown>,
    /// Each card's session, top and surface.
    rows: Vec<(String, f32, Panel)>,
    /// The height of a card, in pixels.
    row: f32,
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
            icon: match session.state {
                State::NeedsYou => NEEDS,
                State::Idle => IDLE,
                State::Working => icon_of(session.tool.as_deref()),
            },
            // The icon says which tool, so a working card says on what.
            line: match session.state {
                State::Working => session
                    .detail
                    .clone()
                    .or_else(|| session.tool.clone())
                    .unwrap_or_else(|| "Working".to_owned()),
                _ => session.line(),
            },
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
        .and_then(|usage| {
            let record = usage.record.as_ref()?;
            let now = Utc::now();
            let tile = |name, limit: &Limit| Tile {
                name,
                limit: limit.clone(),
                forecast: ctx
                    .config
                    .widgets
                    .claude
                    .forecast
                    .then(|| forecast(limit, name, usage.stale, now))
                    .flatten(),
            };
            Some(vec![
                tile("5 h", &record.five_hour),
                tile("7 d", &record.seven_day),
            ])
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
            row: 0.0,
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

    /// One session: its status circle, name, what it is doing and how long
    /// since the prompt.
    fn card(&mut self, ctx: &Ctx, row: &Row, y: f32) -> Result<()> {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let tall = self.row;
        let inset = ctx.px(INSET);
        let children = self.root.Children()?;
        let tile = &t.color.tile;
        let back = Panel::surface(
            ctx.compositor,
            width,
            tall,
            ctx.px(t.radius.island_max - t.island.padding),
            tile.color,
            tile.opacity,
        )?;
        place(&back.visual, padding, y)?;
        children.InsertAtTop(&back.visual)?;
        let middle = |size: f32| y + ((tall - size) / 2.0).round();

        let side = ctx.px(ROUND);
        let left = padding + inset;
        let (fill, opacity, ink) = match row.state {
            // On the warning color the glass reads better than the ink.
            State::NeedsYou => (t.color.state.warn, 1.0, (t.color.glass.tint, 1.0)),
            State::Working => (tile.color, tile.opacity, ctx.primary()),
            State::Idle => (tile.color, tile.opacity, ctx.secondary()),
        };
        let circle = Panel::surface(ctx.compositor, side, side, side / 2.0, fill, opacity)?;
        place(&circle.visual, left, middle(side))?;
        children.InsertAtTop(&circle.visual)?;
        if row.state == State::Working {
            let track = (t.color.track.color, t.color.track.opacity);
            let stroke = ctx.px(t.stroke.meter);
            let ring = Ring::new(ctx.compositor, side, stroke, track, ctx.accent)?;
            ring.sweep(true)?;
            place(&ring.visual, left, middle(side))?;
            children.InsertAtTop(&ring.visual)?;
        }
        let picture = glyph(ctx, row.icon, TypeToken::IconMediaControls, ink)?;
        place(
            picture.visual(),
            left + (side - picture.size().0) / 2.0,
            middle(picture.size().1),
        )?;
        children.InsertAtTop(picture.visual())?;

        // The time, in a pill at the end.
        let mut end = padding + width - inset;
        if !row.since.is_empty() {
            let since = ctx.label(&row.since, TypeToken::Caption, ctx.secondary(), None)?;
            let high = ctx.px(PILL);
            let wide = (since.size().0 + 2.0 * ctx.px(t.space[1])).max(high);
            end -= wide;
            let pill = Panel::surface(
                ctx.compositor,
                wide,
                high,
                high / 2.0,
                tile.color,
                tile.opacity,
            )?;
            place(&pill.visual, end, middle(high))?;
            children.InsertAtTop(&pill.visual)?;
            place(
                since.visual(),
                end + ((wide - since.size().0) / 2.0).round(),
                middle(since.size().1),
            )?;
            children.InsertAtTop(since.visual())?;
        }

        let x = left + side + ctx.px(t.island.gap);
        let room = Some((end - x - ctx.px(t.island.gap)) / ctx.scale);
        let quiet = match row.state {
            State::NeedsYou => (t.color.state.warn, 1.0),
            _ => ctx.secondary(),
        };
        let project = ctx.label(&row.project, TypeToken::Body, ctx.primary(), room)?;
        let line = ctx.label(&row.line, TypeToken::Caption, quiet, room)?;
        let top = middle(project.size().1 + line.size().1);
        place(project.visual(), x, top)?;
        place(line.visual(), x, top + project.size().1)?;
        children.InsertAtTop(project.visual())?;
        children.InsertAtTop(line.visual())?;
        self.rows.push((row.id.clone(), y, back));
        Ok(())
    }

    /// One limit: its name, the figure large and a bar of it, and after the
    /// name when it runs out.
    fn usage(&self, ctx: &Ctx, shown: &Tile, rect: (f32, f32, f32)) -> Result<()> {
        let Tile { name, limit, .. } = shown;
        let t = &ctx.tokens;
        let (left, top, width) = rect;
        let (tall, inset) = (ctx.px(USAGE), ctx.px(INSET));
        let children = self.root.Children()?;
        let tile = &t.color.tile;
        let back = Panel::surface(
            ctx.compositor,
            width,
            tall,
            ctx.px(t.radius.island_max - t.island.padding),
            tile.color,
            tile.opacity,
        )?;
        place(&back.visual, left, top)?;
        children.InsertAtTop(&back.visual)?;
        let color = match level(limit.percent, &t.color.thresholds) {
            Level::Normal => t.color.ink.primary,
            Level::Warn => t.color.state.warn,
            Level::Critical => t.color.state.crit,
        };
        let figure = ctx.label(
            &format!("{:.0}%", limit.percent),
            TypeToken::DisplayMd,
            (color, 1.0),
            None,
        )?;
        let label = ctx.label(name, TypeToken::Caption, ctx.secondary(), None)?;
        let bar_top = top + tall - inset - ctx.px(THIN);
        // The two stand on one line above the bar.
        let base = bar_top - ctx.px(t.space[0]);
        place(
            figure.visual(),
            left + width - inset - figure.size().0,
            base - figure.size().1,
        )?;
        let lower = ((figure.size().1 - label.size().1) / 4.0).round();
        place(label.visual(), left + inset, base - label.size().1 - lower)?;
        children.InsertAtTop(figure.visual())?;
        children.InsertAtTop(label.visual())?;
        if let Some(text) = &shown.forecast {
            let after = inset + label.size().0 + ctx.px(t.space[1]);
            let room = width - after - figure.size().0 - inset - ctx.px(t.space[1]);
            let warn = (t.color.state.warn, 1.0);
            let room = Some(room.max(0.0) / ctx.scale);
            let text = ctx.label(text, TypeToken::Caption, warn, room)?;
            place(text.visual(), left + after, base - text.size().1 - lower)?;
            children.InsertAtTop(text.visual())?;
        }
        let bar = Bar::new(ctx, width - 2.0 * inset, ctx.px(THIN))?;
        bar.fill.set_color(color, 1.0)?;
        bar.set(limit.percent / 100.0)?;
        place(&bar.root, left + inset, bar_top)?;
        children.InsertAtTop(&bar.root)?;
        Ok(())
    }

    fn build(&mut self, ctx: &Ctx, shown: &Shown) -> Result<()> {
        self.root.Children()?.RemoveAll()?;
        self.rows.clear();
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let gap = ctx.px(t.island.gap);
        let below = 2.0 * gap + ctx.px(t.indicator.dot);
        let bottom = ctx.px(self.height) - below;
        // The usage stands at the bottom; the cards share what is above it.
        let usage = if shown.usage.is_empty() {
            0.0
        } else {
            ctx.px(USAGE) + gap
        };
        let count = shown.rows.len().max(1) as f32;
        let between = ctx.px(BETWEEN);
        let room = bottom - padding - usage - (count - 1.0) * between;
        self.row = (room / count).floor().clamp(ctx.px(ROW), ctx.px(TALLEST));
        let mut y = padding;
        for row in &shown.rows {
            self.card(ctx, row, y)?;
            y += self.row + between;
        }
        let tiles = shown.usage.len().max(1) as f32;
        let each = ((width - (tiles - 1.0) * gap) / tiles).floor();
        for (index, tile) in shown.usage.iter().enumerate() {
            let left = padding + index as f32 * (each + gap);
            self.usage(ctx, tile, (left, bottom - ctx.px(USAGE), each))?;
        }
        Ok(())
    }

    fn at(&self, y: f32) -> Option<&str> {
        let tall = self.row;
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
        let usage = if shown.usage.is_empty() {
            0.0
        } else {
            t.island.gap + USAGE
        };
        self.height =
            (t.island.padding + count * ROW + (count - 1.0).max(0.0) * BETWEEN + usage + below)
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

    /// The sweeping rings are in the accent.
    fn restyle(&mut self) {
        self.shown = None;
    }

    fn tiles(&self) -> Vec<Visual> {
        self.root.cast().into_iter().collect()
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32, y: f32) -> Option<Action> {
        let id = self.at(y)?.to_owned();
        (button == Button::Left).then_some(Action::FocusSession(id))
    }

    fn touch(&self, ctx: &Ctx, _x: f32, y: f32) -> Option<Spot> {
        let id = self.at(y)?;
        let (_, top, back) = self.rows.iter().find(|(other, ..)| other == id)?;
        let t = &ctx.tokens;
        let (padding, size) = (ctx.px(t.island.padding), back.visual.Size().ok()?);
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        Some(Spot::new((padding, *top, size.X, size.Y), radius))
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        let side = self.row;
        for (_, top, back) in &self.rows {
            let over = at.is_some_and(|(_, y)| y >= *top && y < top + side);
            let opacity = if over {
                tile.hover_opacity
            } else {
                tile.opacity
            };
            if let Err(err) = back.set_color(tile.color, opacity) {
                log::warn!("claude view: {err}");
            }
        }
    }
}
