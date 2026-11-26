//! The month tile of the Home view, shown while there is no media. Its arrows
//! change the month; the wheel stays page navigation.

use chrono::{Datelike, Local, NaiveDate};
use nutch_core::calendar::{Weekday, grid, headings, month};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Panel, v2};
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use crate::system::first_weekday;
use crate::ui::parts::glyph;
use crate::ui::{Ctx, container, place};

const PREVIOUS: char = '\u{E76B}';
const NEXT: char = '\u{E76C}';
/// `docs/DESIGN.md#components`: tile padding.
const PADDING: f32 = 14.0;
/// The month and the weekday headings, then six weeks.
const ROWS: f32 = 8.0;

/// What the tile was last drawn from.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    today: NaiveDate,
    offset: i32,
    first: Weekday,
}

pub struct Calendar {
    pub root: ContainerVisual,
    offset: i32,
    shown: Option<Shown>,
    /// The arrows' middles on the page.
    arrows: [(f32, f32); 2],
}

impl Calendar {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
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
        // Centers `text` in the cell at `(column, row)`.
        let cell = |text: &str, color, x: f32, y: f32| -> Result<()> {
            let label = ctx.label(text, TypeToken::Caption, color, None)?;
            let (w, h) = label.size();
            place(label.visual(), x + (column - w) / 2.0, y + (row - h) / 2.0)?;
            children.InsertAtTop(label.visual())
        };

        let shown = month(wanted.today, wanted.offset);
        let name = shown.format("%B %Y").to_string();
        let title = ctx.label(&name, TypeToken::Compact, ctx.primary(), None)?;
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
