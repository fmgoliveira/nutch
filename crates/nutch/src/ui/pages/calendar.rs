//! The month: a tile of the Home view while there is no player, and the
//! Calendar view. A date panel on the left, the six weeks around the month on
//! the right. Arrows slide the months by; a click on a day shows it in the
//! panel, and one on the month's name goes back to today. The wheel stays page
//! navigation.

use chrono::{Datelike, Local, NaiveDate};
use nutch_core::action::Action;
use nutch_core::calendar::{Weekday, cells, distance, headings, month, months_from};
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_core::tokens::Rgb;
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::system::first_weekday;
use crate::ui::parts::glyph;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, place};

const PREVIOUS: char = '\u{E76B}';
const NEXT: char = '\u{E76C}';
/// The month's name and the weekday headings, then six weeks.
const ROWS: f32 = 8.0;
/// The island height of the Calendar view.
pub const VIEW_HEIGHT: f32 = 320.0;
/// The padding of the tile and the width of the date panel, in the Home tile
/// and in the Calendar view.
const SMALL: (f32, f32) = (10.0, 100.0);
const LARGE: (f32, f32) = (14.0, 176.0);
/// Days of the months around, against the month's own.
const FAINT: f32 = 0.28;

/// What the parts that never slide were drawn from.
#[derive(Clone, Copy, PartialEq)]
struct Frame {
    today: NaiveDate,
    first: Weekday,
    rect: (f32, f32, f32, f32),
}

/// Where the pieces are, inside the tile.
#[derive(Clone, Copy, Default)]
struct Layout {
    padding: f32,
    panel: f32,
    /// The left edge of the grid, and its cells.
    grid: f32,
    column: f32,
    row: f32,
}

pub struct Calendar {
    pub root: ContainerVisual,
    /// The larger type of the Calendar view.
    large: bool,
    /// Drawn on a surface that is already there.
    bare: bool,
    offset: i32,
    selected: Option<NaiveDate>,
    frame: Option<Frame>,
    /// The offset and selection on screen.
    shown: Option<(i32, Option<NaiveDate>)>,
    /// What is on screen is in an accent that is gone.
    stale: bool,
    layout: Layout,
    /// The date panel and the month's name, redrawn on every change.
    side: ContainerVisual,
    title: ContainerVisual,
    /// Clips the sliding months.
    window: ContainerVisual,
    days: Option<ContainerVisual>,
    leaving: Option<ContainerVisual>,
    /// What swells with a pressed control: the surface of the date panel, the
    /// two arrows, and the number and mark of each day.
    dates: Option<Visual>,
    arrows: Vec<Visual>,
    faces: Vec<Vec<Visual>>,
}

/// What a point of the calendar is on.
#[derive(Clone, Copy)]
enum Hit {
    /// The month's name, the way back to today.
    Name,
    Previous,
    Next,
    /// A day, counted from the first cell.
    Day(usize),
}

impl Calendar {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let empty = || container(ctx.compositor, 0.0, 0.0);
        Ok(Self {
            root: empty()?,
            large: false,
            bare: false,
            offset: 0,
            selected: None,
            frame: None,
            shown: None,
            stale: false,
            layout: Layout::default(),
            side: empty()?,
            title: empty()?,
            window: empty()?,
            days: None,
            leaving: None,
            dates: None,
            arrows: Vec::new(),
            faces: Vec::new(),
        })
    }

    /// The large calendar without a surface of its own, to grow out of the
    /// date card.
    pub fn grown(ctx: &Ctx) -> Result<Self> {
        let mut calendar = Self::new(ctx)?;
        calendar.large = true;
        calendar.bare = true;
        Ok(calendar)
    }

    /// Whether `(x, y)` on the page is on the date panel.
    pub fn on_panel(&self, x: f32, y: f32) -> bool {
        let Some(frame) = self.frame else {
            return false;
        };
        let (left, top, _, height) = frame.rect;
        let (padding, panel) = (self.layout.padding, self.layout.panel);
        (left..left + padding + panel).contains(&x) && (top..top + height).contains(&y)
    }

    pub fn restyle(&mut self) {
        self.stale = true;
    }

    /// Back to today, for the next time the tile is seen.
    pub fn reset(&mut self) {
        self.offset = 0;
        self.selected = None;
    }

    /// Draws the tile at `rect`, as (left, top, width, height) on the page, if
    /// anything changed. Another month slides in.
    pub fn update(&mut self, ctx: &Ctx, rect: (f32, f32, f32, f32)) -> Result<()> {
        let frame = Frame {
            today: Local::now().date_naive(),
            first: first_weekday(),
            rect,
        };
        let redrawn = self.frame != Some(frame);
        if redrawn {
            self.draw_frame(ctx, frame)?;
            self.frame = Some(frame);
            self.shown = None;
        }
        let wanted = (self.offset, self.selected);
        if self.shown == Some(wanted) && !self.stale {
            return Ok(());
        }
        let from = self.shown.map(|(offset, _)| offset);
        self.draw_panel(ctx, frame)?;
        self.draw_title(ctx, frame)?;
        self.draw_days(ctx, frame, from)?;
        self.shown = Some(wanted);
        self.stale = false;
        Ok(())
    }

    fn style(&self) -> TypeToken {
        if self.large {
            TypeToken::Body
        } else {
            TypeToken::Caption
        }
    }

    /// The tile, the arrows and the weekday headings.
    fn draw_frame(&mut self, ctx: &Ctx, frame: Frame) -> Result<()> {
        let t = &ctx.tokens;
        let (left, top, width, height) = frame.rect;
        let (padding, panel) = if self.large { LARGE } else { SMALL };
        let (padding, panel) = (ctx.px(padding), ctx.px(panel));
        let gap = ctx.px(t.space[1]);
        let grid = padding + panel + gap;
        let layout = Layout {
            padding,
            panel,
            grid,
            column: ((width - grid - padding) / 7.0).floor(),
            row: ((height - 2.0 * padding) / ROWS).floor(),
        };
        self.layout = layout;
        let children = self.root.Children()?;
        children.RemoveAll()?;
        self.days = None;
        self.leaving = None;
        self.root.SetSize(v2(width, height))?;
        place(&self.root, left, top)?;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = Panel::surface(
            ctx.compositor,
            width,
            height,
            radius,
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        if !self.bare {
            children.InsertAtTop(&back.visual)?;
        }
        let dates = Panel::surface(
            ctx.compositor,
            panel,
            height - 2.0 * padding,
            ctx.px(t.radius.control),
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        place(&dates.visual, padding, padding)?;
        children.InsertAtTop(&dates.visual)?;
        self.dates = dates.visual.cast().ok();
        self.arrows.clear();

        let side = ctx.px(t.icon.size);
        let y = padding + (layout.row - side) / 2.0;
        for (picture, column) in [(PREVIOUS, 5.0), (NEXT, 6.0)] {
            let arrow = glyph(ctx, picture, TypeToken::Icon, ctx.secondary())?;
            let x = grid + column * layout.column + (layout.column - side) / 2.0;
            place(arrow.visual(), x, y)?;
            children.InsertAtTop(arrow.visual())?;
            self.arrows.push(arrow.visual().cast()?);
        }
        for (index, heading) in headings(frame.first).into_iter().enumerate() {
            let label = ctx.label(heading, self.style(), ctx.secondary(), None)?;
            self.center(&label, grid, index, padding + layout.row)?;
            children.InsertAtTop(label.visual())?;
        }

        self.side = container(ctx.compositor, width, height)?;
        self.title = container(ctx.compositor, width, height)?;
        let days = 6.0 * layout.row;
        self.window = container(ctx.compositor, 7.0 * layout.column, days)?;
        self.window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        place(&self.window, grid, padding + 2.0 * layout.row)?;
        children.InsertAtTop(&self.side)?;
        children.InsertAtTop(&self.title)?;
        children.InsertAtTop(&self.window)
    }

    /// Centers `label` in the cell of `column` whose top is `y`, in a grid that
    /// starts at `left`.
    fn center(
        &self,
        label: &nutch_render::text::TextVisual,
        left: f32,
        column: usize,
        y: f32,
    ) -> Result<()> {
        let (w, h) = label.size();
        place(
            label.visual(),
            left + column as f32 * self.layout.column + (self.layout.column - w) / 2.0,
            y + (self.layout.row - h) / 2.0,
        )
    }

    /// The date picked, or today: its weekday, number, month and how far it is.
    fn draw_panel(&self, ctx: &Ctx, frame: Frame) -> Result<()> {
        let children = self.side.Children()?;
        children.RemoveAll()?;
        let layout = self.layout;
        let date = self.selected.unwrap_or(frame.today);
        let inside = layout.padding + ctx.px(ctx.tokens.space[1]);
        let limit = Some((layout.panel - 2.0 * ctx.px(ctx.tokens.space[1])) / ctx.scale);
        let accent = ctx.accent_ink();
        let weekday = date.format("%A").to_string();
        let number = date.day().to_string();
        let name = if self.large {
            date.format("%B %Y").to_string()
        } else {
            date.format("%B").to_string()
        };
        let mut lines = vec![
            (weekday, TypeToken::Body, accent),
            (number, TypeToken::DisplayLg, ctx.primary()),
            (name, self.style(), ctx.secondary()),
        ];
        let far = distance(frame.today, date);
        let mut below = vec![(far, TypeToken::Caption, ctx.primary())];
        if self.large {
            let year = NaiveDate::from_ymd_opt(date.year(), 12, 31).map_or(365, |d| d.ordinal());
            below.push((
                format!("Week {}", date.iso_week().week()),
                TypeToken::Caption,
                ctx.secondary(),
            ));
            below.push((
                format!("Day {} of {year}", date.ordinal()),
                TypeToken::Caption,
                ctx.secondary(),
            ));
        }
        let mut y = layout.padding + ctx.px(ctx.tokens.space[1]);
        for (text, style, color) in lines.drain(..) {
            let label = ctx.label(&text, style, color, limit)?;
            place(label.visual(), inside, y)?;
            y += label.size().1;
            children.InsertAtTop(label.visual())?;
        }
        // The rest sits at the bottom of the panel.
        let (_, _, _, height) = frame.rect;
        let mut bottom = height - layout.padding - ctx.px(ctx.tokens.space[1]);
        for (text, style, color) in below.into_iter().rev() {
            let label = ctx.label(&text, style, color, limit)?;
            bottom -= label.size().1;
            place(label.visual(), inside, bottom)?;
            children.InsertAtTop(label.visual())?;
        }
        Ok(())
    }

    fn draw_title(&self, ctx: &Ctx, frame: Frame) -> Result<()> {
        let children = self.title.Children()?;
        children.RemoveAll()?;
        let shown = month(frame.today, self.offset);
        let style = if self.large {
            TypeToken::Title
        } else {
            TypeToken::Compact
        };
        let text = shown.format("%B %Y").to_string();
        let label = ctx.label(&text, style, ctx.primary(), None)?;
        let layout = self.layout;
        place(
            label.visual(),
            layout.grid + ctx.px(ctx.tokens.space[1]),
            layout.padding + (layout.row - label.size().1) / 2.0,
        )?;
        children.InsertAtTop(label.visual())
    }

    /// The six weeks. `from` is the offset on screen, which another month
    /// slides in past.
    fn draw_days(&mut self, ctx: &Ctx, frame: Frame, from: Option<i32>) -> Result<()> {
        let t = &ctx.tokens;
        let layout = self.layout;
        let (width, height) = (7.0 * layout.column, 6.0 * layout.row);
        let days = container(ctx.compositor, width, height)?;
        let children = days.Children()?;
        let shown = month(frame.today, self.offset);
        let mark = layout.row.min(layout.column);
        let (secondary, primary) = (ctx.secondary(), ctx.primary());
        self.faces.clear();
        for (index, date) in cells(shown, frame.first).into_iter().enumerate() {
            let (column, week) = (index % 7, index / 7);
            let y = week as f32 * layout.row;
            let today = date == frame.today;
            let picked = self.selected == Some(date);
            let mut face = Vec::new();
            if today || picked {
                let fill: (Rgb, f32) = if today {
                    (ctx.accent, 1.0)
                } else {
                    (t.color.track.color, t.color.track.opacity)
                };
                let circle = Panel::new(ctx.compositor, mark, mark, mark / 2.0, fill.0, fill.1)?;
                if today {
                    circle.fill_with(&ctx.accents.solid)?;
                }
                let x = column as f32 * layout.column + (layout.column - mark) / 2.0;
                place(&circle.visual, x, y + (layout.row - mark) / 2.0)?;
                children.InsertAtTop(&circle.visual)?;
                face.push(circle.visual.cast()?);
            }
            let weekend = date.weekday().num_days_from_monday() >= 5;
            let color = if today && t.color.accent_least > 0.0 {
                ctx.over_accent()
            } else if date.month() != shown.month() {
                (secondary.0, FAINT)
            } else if weekend && !today && !picked {
                secondary
            } else {
                primary
            };
            let label = ctx.label(&date.day().to_string(), self.style(), color, None)?;
            self.center(&label, 0.0, column, y)?;
            children.InsertAtTop(label.visual())?;
            face.push(label.visual().cast()?);
            self.faces.push(face);
        }

        let window = self.window.Children()?;
        if let Some(gone) = self.leaving.take() {
            window.Remove(&gone)?;
        }
        let old = self.days.take();
        window.InsertAtTop(&days)?;
        match (old, from) {
            // A later month comes from the right.
            (Some(old), Some(from)) if from != self.offset => {
                let way = if self.offset > from { 1.0 } else { -1.0 };
                let spring = t.motion.spring.page;
                let fade = t.motion.duration.base;
                days.SetOffset(anim::center_point(way * width, 0.0))?;
                anim::spring(&days, "Offset.X", 0.0, spring)?;
                anim::ease(&days, "Opacity", Some(0.0), 1.0, 0, fade)?;
                anim::spring(&old, "Offset.X", -way * width, spring)?;
                anim::ease(&old, "Opacity", None, 0.0, 0, fade)?;
                anim::ease(&self.title, "Opacity", Some(0.0), 1.0, 0, fade)?;
                self.leaving = Some(old);
            }
            (Some(old), _) => window.Remove(&old)?,
            (None, _) => {}
        }
        self.days = Some(days);
        Ok(())
    }

    fn hit(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Hit> {
        let layout = self.layout;
        let (left, top, ..) = self.frame?.rect;
        let (x, y) = (x - left - layout.grid, y - top - layout.padding);
        if x < 0.0 || y < 0.0 || x >= 7.0 * layout.column {
            return None;
        }
        let column = (x / layout.column) as usize;
        let row = (y / layout.row) as usize;
        // The arrows and the name take at least `size.hit_min` of height.
        if y < layout.row.max(ctx.px(ctx.tokens.size.hit_min)) && row == 0 {
            return match column {
                5 => Some(Hit::Previous),
                6 => Some(Hit::Next),
                0..=3 => Some(Hit::Name),
                _ => None,
            };
        }
        let index = row.checked_sub(2)? * 7 + column;
        (index < self.faces.len()).then_some(Hit::Day(index))
    }

    /// The day, arrow or month's name at `(x, y)` on the page. The name only
    /// answers when there is a way back to today.
    pub fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let hit = self.hit(ctx, x, y)?;
        let layout = self.layout;
        let (left, top, ..) = self.frame?.rect;
        let (grid, first) = (left + layout.grid, top + layout.padding);
        // Round, like the mark of today.
        let mark = layout.row.min(layout.column);
        let cell = |column: usize, row: usize| {
            let x = grid + column as f32 * layout.column + (layout.column - mark) / 2.0;
            let y = first + row as f32 * layout.row + (layout.row - mark) / 2.0;
            Spot::new((x, y, mark, mark), mark / 2.0)
        };
        let arrow = |index: usize| {
            let face = self.arrows.get(index)?;
            Some(cell(5 + index, 0).with(face, (left, top)))
        };
        match hit {
            Hit::Previous => arrow(0),
            Hit::Next => arrow(1),
            Hit::Name if self.offset == 0 && self.selected.is_none() => None,
            Hit::Name => {
                let rect = (grid, first, 4.0 * layout.column, layout.row);
                Some(Spot::new(rect, layout.row / 2.0).with(&self.title, (left, top)))
            }
            Hit::Day(index) => {
                let (column, week) = (index % 7, index / 7);
                let weeks = (grid, first + 2.0 * layout.row);
                let faces = self.faces.get(index)?;
                let spot = cell(column, week + 2);
                Some(faces.iter().fold(spot, |spot, face| spot.with(face, weeks)))
            }
        }
    }

    /// The date panel, where it is the way back to the date card.
    pub fn panel_touch(&self, ctx: &Ctx) -> Option<Spot> {
        let (left, top, _, height) = self.frame?.rect;
        let Layout { padding, panel, .. } = self.layout;
        let rect = (left + padding, top + padding, panel, height - 2.0 * padding);
        let radius = ctx.px(ctx.tokens.radius.control);
        let spot = Spot::new(rect, radius).with(&self.side, (left, top));
        Some(
            self.dates
                .iter()
                .fold(spot, |spot, dates| spot.with(dates, (left, top))),
        )
    }

    /// A left click at `(x, y)` on the page. Returns whether anything changed.
    pub fn click(&mut self, ctx: &Ctx, x: f32, y: f32) -> bool {
        let Some((hit, frame)) = self.hit(ctx, x, y).zip(self.frame) else {
            return false;
        };
        match hit {
            Hit::Previous => self.offset -= 1,
            Hit::Next => self.offset += 1,
            Hit::Name => self.reset(),
            Hit::Day(index) => {
                let days = cells(month(frame.today, self.offset), frame.first);
                let Some(&date) = days.get(index) else {
                    return false;
                };
                self.selected = (date != frame.today).then_some(date);
                self.offset = months_from(frame.today, date);
            }
        }
        true
    }
}

/// Today at a glance, under the weather while there is a player.
pub struct DateCard {
    pub root: ContainerVisual,
    shown: Option<(NaiveDate, (f32, f32, f32, f32))>,
}

impl DateCard {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            shown: None,
        })
    }

    pub fn restyle(&mut self) {
        self.shown = None;
    }

    /// Draws the card at `rect` on the page if the day or the place changed.
    pub fn update(&mut self, ctx: &Ctx, rect: (f32, f32, f32, f32)) -> Result<()> {
        let today = Local::now().date_naive();
        if self.shown == Some((today, rect)) {
            return Ok(());
        }
        let t = &ctx.tokens;
        let (left, top, width, height) = rect;
        let children = self.root.Children()?;
        children.RemoveAll()?;
        self.root.SetSize(v2(width, height))?;
        place(&self.root, left, top)?;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = Panel::surface(
            ctx.compositor,
            width,
            height,
            radius,
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        children.InsertAtTop(&back.visual)?;
        let padding = ctx.px(SMALL.0 + t.space[0]);
        let gap = ctx.px(t.island.gap);
        let number = ctx.label(
            &today.day().to_string(),
            TypeToken::DisplayLg,
            ctx.primary(),
            None,
        )?;
        place(number.visual(), padding, (height - number.size().1) / 2.0)?;
        let x = padding + number.size().0 + gap;
        let limit = Some((width - x - padding) / ctx.scale);
        let weekday = ctx.label(
            &today.format("%A").to_string(),
            TypeToken::Body,
            ctx.accent_ink(),
            limit,
        )?;
        let month = ctx.label(
            &today.format("%B %Y").to_string(),
            TypeToken::Caption,
            ctx.secondary(),
            limit,
        )?;
        let y = (height - weekday.size().1 - month.size().1) / 2.0;
        place(weekday.visual(), x, y)?;
        place(month.visual(), x, y + weekday.size().1)?;
        children.InsertAtTop(number.visual())?;
        children.InsertAtTop(weekday.visual())?;
        children.InsertAtTop(month.visual())?;
        self.shown = Some((today, rect));
        Ok(())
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

    /// Where the large calendar goes on a page.
    pub fn rect(ctx: &Ctx) -> (f32, f32, f32, f32) {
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

    fn restyle(&mut self) {
        self.calendar.restyle();
    }

    fn tiles(&self) -> Vec<Visual> {
        self.calendar.root.cast().into_iter().collect()
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        self.calendar.touch(ctx, x, y)
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        (button == Button::Left && self.calendar.click(ctx, x, y)).then_some(Action::Redraw)
    }

    fn rest(&mut self) {
        self.calendar.reset();
    }
}
