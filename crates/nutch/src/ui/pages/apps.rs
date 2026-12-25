//! The Apps view: the open app windows, as the taskbar would list them, in
//! rows. This monitor's windows by komorebi workspace (or in one row), one row
//! for each other monitor, and the untiled windows last
//! (`nutch_core::apps::rows`). A click brings a window up, a middle click
//! closes it and a right click opens a menu to close or minimize it; the wheel
//! scrolls what does not fit.

use std::sync::Arc;

use nutch_core::action::Action;
use nutch_core::apps::{Apps as Open, Label, Row, rows};
use nutch_core::config::WindowManager;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_render::anim;
use nutch_render::draw::{Bitmap, Panel, v2};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Page;
use crate::ui::parts::glyph;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, jump, place};

const EMPTY: char = '\u{E7C4}';
/// One notch of the wheel scrolls this far.
const STEP: f32 = 64.0;
const WHEEL_DELTA: f32 = 120.0;

/// One window's cell: its handle, place on the list and background.
struct Cell {
    handle: isize,
    x: f32,
    y: f32,
    back: Panel,
}

pub struct Apps {
    root: ContainerVisual,
    /// Clips the rows; the list moves under it.
    window: ContainerVisual,
    list: ContainerVisual,
    /// The title, which does not scroll.
    fixed: ContainerVisual,
    cells: Vec<Cell>,
    /// What was laid out: the rows and the windows they came from.
    shown: Option<(Vec<Row>, Arc<Open>)>,
    /// The view of the list: top and height, on the page.
    view: (f32, f32),
    content: f32,
    scroll: f32,
    active: Option<isize>,
    height: f32,
    open: bool,
}

/// How many icons fit on one line of a row.
fn per_line(ctx: &Ctx) -> usize {
    let t = &ctx.tokens;
    let inner = ctx.px(t.size.expanded.width)
        - 2.0 * ctx.px(t.island.padding)
        - ctx.px(ctx.tokens.size.apps.label);
    ((inner / ctx.px(ctx.tokens.size.apps.cell)).floor() as usize).max(1)
}

/// The space under the list for the page dots.
fn below(ctx: &Ctx) -> f32 {
    let t = &ctx.tokens;
    2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot)
}

/// The space above row `index`: a little between rows, and a break between
/// this monitor's rows and the rest (other monitors, then untiled windows),
/// made of space only (`docs/DESIGN.md`: no borders inside).
fn gap_before(ctx: &Ctx, rows: &[Row], index: usize) -> f32 {
    let space = &ctx.tokens.space;
    let here = |row: &Row| matches!(row.label, Label::Workspace(_) | Label::ThisMonitor);
    match index {
        0 => 0.0,
        i if here(&rows[i - 1]) && !here(&rows[i]) => ctx.px(space[3]),
        _ => ctx.px(space[0]),
    }
}

/// The height of the rows, in pixels.
fn content(ctx: &Ctx, rows: &[Row]) -> f32 {
    let per_line = per_line(ctx);
    let lines: usize = rows
        .iter()
        .map(|row| row.windows.len().div_ceil(per_line))
        .sum();
    let gaps: f32 = (0..rows.len()).map(|i| gap_before(ctx, rows, i)).sum();
    lines as f32 * ctx.px(ctx.tokens.size.apps.cell) + gaps
}

/// The rows of this island, from the store.
fn wanted(ctx: &Ctx) -> (Vec<Row>, Arc<Open>) {
    let store = ctx.store;
    let komorebi = store.workspaces_wm == Some(WindowManager::Komorebi);
    let workspaces = store.workspaces.as_deref().filter(|_| komorebi);
    let apps = store.apps.clone();
    let rows = rows(&apps, ctx.device, workspaces, &ctx.config.widgets.apps);
    (rows, apps)
}

impl Apps {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let (width, height) = (ctx.px(size.width), ctx.px(size.max_height));
        let root = container(ctx.compositor, width, height)?;
        let fixed = container(ctx.compositor, width, height)?;
        let window = container(ctx.compositor, width, height)?;
        let list = container(ctx.compositor, width, height)?;
        window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        window.Children()?.InsertAtTop(&list)?;
        root.Children()?.InsertAtTop(&window)?;
        root.Children()?.InsertAtTop(&fixed)?;
        let mut page = Self {
            root,
            window,
            list,
            fixed,
            cells: Vec::new(),
            shown: None,
            view: (0.0, 0.0),
            content: 0.0,
            scroll: 0.0,
            active: None,
            height: size.min_height,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    /// Takes everything drawn off the page.
    fn wipe(&mut self) -> Result<()> {
        self.list.Children()?.RemoveAll()?;
        self.fixed.Children()?.RemoveAll()?;
        self.cells.clear();
        self.shown = None;
        Ok(())
    }

    /// The furthest the list can be scrolled.
    fn limit(&self) -> f32 {
        (self.content - self.view.1).max(0.0)
    }

    fn scroll_to(&mut self, ctx: &Ctx, scroll: f32, animate: bool) -> Result<()> {
        self.scroll = scroll.clamp(0.0, self.limit()).round();
        if animate {
            anim::spring(
                &self.list,
                "Offset.Y",
                -self.scroll,
                ctx.tokens.motion.spring.page,
            )
        } else {
            jump(&self.list, "Offset.Y", 0.0, -self.scroll)
        }
    }

    fn build(&mut self, ctx: &Ctx, rows: &[Row], apps: &Open) -> Result<()> {
        self.wipe()?;
        let t = &ctx.tokens;
        let (padding, cell, side) = (
            ctx.px(t.island.padding),
            ctx.px(ctx.tokens.size.apps.cell),
            ctx.px(ctx.tokens.size.apps.icon),
        );
        let width = ctx.px(t.size.expanded.width);
        let header = ctx.px(ctx.tokens.size.apps.header);
        let fixed = self.fixed.Children()?;
        let title = ctx.label("Open apps", TypeToken::Title, ctx.primary(), None)?;
        place(
            title.visual(),
            padding + ctx.px(t.space[0]),
            padding + (header - title.size().1) / 2.0,
        )?;
        fixed.InsertAtTop(title.visual())?;
        let count = apps.windows.len();
        let windows = match count {
            1 => "1 window".to_owned(),
            n => format!("{n} windows"),
        };
        let count = ctx.label(&windows, TypeToken::Caption, ctx.secondary(), None)?;
        place(
            count.visual(),
            width - padding - ctx.px(t.space[0]) - count.size().0,
            padding + (header - count.size().1) / 2.0,
        )?;
        fixed.InsertAtTop(count.visual())?;

        let top = padding + header;
        let shown = ctx.px(t.size.expanded.max_height) - top - below(ctx);
        self.view = (top, shown);
        place(&self.window, 0.0, top)?;
        self.window.SetSize(v2(width, shown))?;
        self.content = content(ctx, rows);
        self.active = apps.active;
        if rows.is_empty() {
            let icon = glyph(ctx, EMPTY, TypeToken::IconToggle, ctx.secondary())?;
            let (w, h) = icon.size();
            place(icon.visual(), (width - w) / 2.0, (cell - h) / 2.0)?;
            self.list.Children()?.InsertAtTop(icon.visual())?;
            return self.scroll_to(ctx, self.scroll, false);
        }
        let list = self.list.Children()?;
        let per_line = per_line(ctx);
        let left = padding + ctx.px(ctx.tokens.size.apps.label);
        let inset = ((cell - side) / 2.0).floor();
        let dim = t.color.ink.secondary.opacity;
        let mut y = 0.0;
        for (index, row) in rows.iter().enumerate() {
            y += gap_before(ctx, rows, index);
            let label = ctx.label(
                &row.label.text(),
                TypeToken::Caption,
                ctx.secondary(),
                Some(ctx.px(t.size.apps.label - t.space[0])),
            )?;
            place(
                label.visual(),
                padding + ctx.px(t.space[0]),
                y + (cell - label.size().1) / 2.0,
            )?;
            list.InsertAtTop(label.visual())?;
            for (index, &handle) in row.windows.iter().enumerate() {
                let Some(window) = apps.windows.iter().find(|w| w.handle == handle) else {
                    continue;
                };
                let x = left + (index % per_line) as f32 * cell;
                let at = y + (index / per_line) as f32 * cell;
                let back = Panel::surface(
                    ctx.compositor,
                    cell,
                    cell,
                    ctx.px(t.radius.control),
                    t.color.tile.color,
                    0.0,
                )?;
                if apps.active == Some(handle) {
                    back.fill_with(&ctx.accents.soft)?;
                }
                place(&back.visual, x, at)?;
                list.InsertAtTop(&back.visual)?;
                if let Some(pixels) = &window.icon {
                    let bitmap =
                        Bitmap::new(ctx.graphics, ctx.compositor, pixels, side, side, 0.0)?;
                    if window.minimized {
                        bitmap.visual.SetOpacity(dim)?;
                    }
                    place(&bitmap.visual, x + inset, at + inset)?;
                    list.InsertAtTop(&bitmap.visual)?;
                }
                self.cells.push(Cell {
                    handle,
                    x,
                    y: at,
                    back,
                });
            }
            y += row.windows.len().div_ceil(per_line) as f32 * cell;
        }
        let scroll = self.scroll;
        self.scroll_to(ctx, scroll, false)
    }

    /// The window under `(x, y)` on the page.
    fn at(&self, ctx: &Ctx, x: f32, y: f32) -> Option<isize> {
        let (top, shown) = self.view;
        if y < top || y >= top + shown {
            return None;
        }
        let y = y - top + self.scroll;
        let cell = ctx.px(ctx.tokens.size.apps.cell);
        self.cells
            .iter()
            .find(|c| x >= c.x && x < c.x + cell && y >= c.y && y < c.y + cell)
            .map(|c| c.handle)
    }
}

impl Page for Apps {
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
        let t = &ctx.tokens;
        let (rows, apps) = wanted(ctx);
        let rows_height = match rows.is_empty() {
            true => ctx.px(ctx.tokens.size.apps.cell),
            false => content(ctx, &rows),
        };
        let total = ctx.px(t.island.padding)
            + ctx.px(ctx.tokens.size.apps.header)
            + rows_height
            + below(ctx);
        self.height =
            (total / ctx.scale).clamp(t.size.expanded.min_height, t.size.expanded.max_height);
        // Drawn only while looked at, so the surfaces cost nothing otherwise.
        if !self.open {
            if self.shown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        }
        let changed = self
            .shown
            .as_ref()
            .is_none_or(|(shown, was)| *shown != rows || **was != *apps);
        if changed {
            self.build(ctx, &rows, &apps)?;
            self.shown = Some((rows, apps));
        }
        Ok(())
    }

    fn restyle(&mut self) {
        // The window in front is filled with the accent's shared brush, which
        // follows by itself.
    }

    fn rest(&mut self) {
        self.hover(None);
    }

    fn tiles(&self) -> Vec<Visual> {
        Vec::new()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        let handle = self.at(ctx, x, y)?;
        let options = &ctx.config.widgets.apps;
        match button {
            Button::Left => Some(Action::FocusWindow(handle)),
            Button::Middle => options
                .middle_click_closes
                .then_some(Action::CloseWindow(handle)),
            Button::Right => options
                .right_click_menu
                .then_some(Action::WindowMenu(handle)),
        }
    }

    /// Scrolls while there is somewhere to scroll to; at the ends the wheel
    /// changes view again.
    fn wheel(&mut self, ctx: &Ctx, _x: f32, _y: f32, delta: i32) -> Option<Action> {
        let wanted = (self.scroll - delta as f32 / WHEEL_DELTA * ctx.px(STEP))
            .clamp(0.0, self.limit())
            .round();
        if wanted == self.scroll {
            return None;
        }
        if let Err(err) = self.scroll_to(ctx, wanted, true) {
            log::warn!("apps: {err}");
        }
        Some(Action::Handled)
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let handle = self.at(ctx, x, y)?;
        let cell = self.cells.iter().find(|cell| cell.handle == handle)?;
        let side = ctx.px(ctx.tokens.size.apps.cell);
        let (top, height) = self.view;
        let rect = (cell.x, top - self.scroll + cell.y, side, side);
        Spot::new(rect, ctx.px(ctx.tokens.radius.control)).within(top, height)
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        let (top, shown) = self.view;
        // The cells are square and do not overlap.
        let side = self
            .cells
            .first()
            .and_then(|cell| cell.back.visual.Size().ok())
            .map_or(0.0, |size| size.X);
        let at = at
            .filter(|(_, y)| *y >= top && *y < top + shown)
            .map(|(x, y)| (x, y - top + self.scroll));
        for cell in &self.cells {
            // The window in front keeps the accent.
            if self.active == Some(cell.handle) {
                continue;
            }
            let over = at.is_some_and(|(x, y)| {
                x >= cell.x && x < cell.x + side && y >= cell.y && y < cell.y + side
            });
            let opacity = if over { tile.hover_opacity } else { 0.0 };
            if let Err(err) = cell.back.set_color(tile.color, opacity) {
                log::warn!("apps: {err}");
            }
        }
    }
}
