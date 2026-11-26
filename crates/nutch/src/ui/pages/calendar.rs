//! The month: a tile of the Home view while there is no media, and the
//! Calendar view. Its arrows change the month; the wheel stays page
//! navigation.

use chrono::{Datelike, Local, NaiveDate};
use nutch_core::action::Action;
use nutch_core::calendar::{Weekday, grid, headings, month};
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_render::draw::{Panel, v2};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;

use crate::system::first_weekday;
use crate::ui::parts::glyph;
use crate::ui::{Ctx, container, place};

const PREVIOUS: char = '\u{E76B}';
const NEXT: char = '\u{E76C}';
/// `docs/DESIGN.md#components`: tile padding.
const PADDING: f32 = 14.0;
/// The month and the weekday headings, then six weeks.
const ROWS: f32 = 8.0;
/// The island height of the Calendar view.
const VIEW_HEIGHT: f32 = 320.0;

/// What the tile was last drawn from.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    today: NaiveDate,
    offset: i32,
    first: Weekday,
}

pub struct Calendar {
    pub root: ContainerVisual,
    /// The day numbers in the larger body style.
    large: bool,
    offset: i32,
    shown: Option<Shown>,
    /// The arrows' middles on the page.
    arrows: [(f32, f32); 2],
}

impl Calendar {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            large: false,
            offset: 0,
            shown: None,
            arrows: [(0.0, 0.0); 2],
        })
    }

    /// Back to this month, for the next time the tile is seen.
    pub fn reset(&mut self) {
        self.offset = 0;
    }

    /// Draws the tile at `(left, top)` on the page if anything changed.
    pub fn update(&mut self, ctx: &Ctx, rect: (f32, f32, f32, f32)) -> Result<()> {
        let wanted = Shown {
            today: Local::now().date_naive(),
            offset: self.offset,
            first: first_weekday(),
        };
        if self.shown == Some(wanted) {
            return Ok(());
        }
        let t = &ctx.tokens;
        let (left, top, width, height) = rect;
        let children = self.root.Children()?;
        children.RemoveAll()?;
        self.root.SetSize(v2(width, height))?;
        place(&self.root, left, top)?;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = Panel::new(
            ctx.compositor,
            width,
            height,
            radius,
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        children.InsertAtTop(&back.visual)?;

        let padding = ctx.px(PADDING);
        let row = ((height - 2.0 * padding) / ROWS).floor();
        let column = ((width - 2.0 * padding) / 7.0).floor();
        // The grid is centered in the tile.
        let start = ((width - 7.0 * column) / 2.0).floor();
        let (style, heading) = if self.large {
            (TypeToken::Body, TypeToken::Title)
        } else {
            (TypeToken::Caption, TypeToken::Compact)
        };
        // Centers `text` in the cell at `(column, row)`.
        let cell = |text: &str, color, x: f32, y: f32| -> Result<()> {
            let label = ctx.label(text, style, color, None)?;
            let (w, h) = label.size();
            place(label.visual(), x + (column - w) / 2.0, y + (row - h) / 2.0)?;
            children.InsertAtTop(label.visual())
        };

        let shown = month(wanted.today, wanted.offset);
        let name = shown.format("%B %Y").to_string();
        let title = ctx.label(&name, heading, ctx.primary(), None)?;
        let (w, h) = title.size();
        place(title.visual(), (width - w) / 2.0, padding + (row - h) / 2.0)?;
        children.InsertAtTop(title.visual())?;
        let side = ctx.px(t.icon.size);
        for (index, (picture, x)) in [
            (PREVIOUS, start + (column - side) / 2.0),
            (NEXT, start + 6.0 * column + (column - side) / 2.0),
        ]
        .into_iter()
        .enumerate()
        {
            let y = padding + (row - side) / 2.0;
            let arrow = glyph(ctx, picture, TypeToken::Icon, ctx.secondary())?;
            place(arrow.visual(), x, y)?;
            children.InsertAtTop(arrow.visual())?;
            self.arrows[index] = (left + x + side / 2.0, top + y + side / 2.0);
        }

        for (index, heading) in headings(wanted.first).into_iter().enumerate() {
            let x = start + index as f32 * column;
            cell(heading, ctx.secondary(), x, padding + row)?;
        }

        let (blanks, days) = grid(shown, wanted.first);
        let this_month = wanted.offset == 0;
        for day in 1..=days {
            let at = blanks + day - 1;
            let x = start + (at % 7) as f32 * column;
            let y = padding + (2 + at / 7) as f32 * row;
            if this_month && day == wanted.today.day() {
                let mark = row.min(column);
                let today = Panel::new(
                    ctx.compositor,
                    mark,
                    mark,
                    mark / 2.0,
                    ctx.accent,
                    t.color.accent_tile_opacity,
                )?;
                place(
                    &today.visual,
                    x + (column - mark) / 2.0,
                    y + (row - mark) / 2.0,
                )?;
                // The solid accent, so that today stands out on the glass.
                today.set_color(ctx.accent, 1.0)?;
                children.InsertAtTop(&today.visual)?;
            }
            cell(&day.to_string(), ctx.primary(), x, y)?;
        }
        self.shown = Some(wanted);
        Ok(())
    }

    /// A left click at `(x, y)` on the page. Returns whether the month changed.
    pub fn click(&mut self, ctx: &Ctx, x: f32, y: f32) -> bool {
        let half = ctx.px(ctx.tokens.size.hit_min) / 2.0;
        let hit = self
            .arrows
            .iter()
            .position(|&(cx, cy)| (x - cx).abs() <= half && (y - cy).abs() <= half);
        match hit {
            Some(0) => self.offset -= 1,
            Some(_) => self.offset += 1,
            None => return false,
        }
        true
    }
}

/// The Calendar view: the month over the whole page.
pub struct Month {
    root: ContainerVisual,
    calendar: Calendar,
}

impl Month {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let mut calendar = Calendar::new(ctx)?;
        calendar.large = true;
        root.Children()?.InsertAtTop(&calendar.root)?;
        let mut page = Self { root, calendar };
        page.update(ctx)?;
        Ok(page)
    }

    fn rect(ctx: &Ctx) -> (f32, f32, f32, f32) {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        // The indicator takes a gap, its dots and a gap below the tile.
        let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
        (
            padding,
            padding,
            ctx.px(t.size.expanded.width) - 2.0 * padding,
            ctx.px(VIEW_HEIGHT) - padding - below,
        )
    }
}

impl Page for Month {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, _ctx: &Ctx) -> f32 {
        VIEW_HEIGHT
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        self.calendar.update(ctx, Self::rect(ctx))
    }

    fn tiles(&self) -> Vec<Visual> {
        self.calendar.root.cast().into_iter().collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        (button == Button::Left && self.calendar.click(ctx, x, y)).then_some(Action::Redraw)
    }

    fn rest(&mut self) {
        self.calendar.reset();
    }
}
