//! A control grown over the whole view: a header and a scrolling list. It
//! springs out of the tile or slider it belongs to, as the System tiles do.
//! It only draws what it is given and says what was clicked. A text or a
//! notification of the phone opens as such a sheet too.

use std::sync::Arc;

use nutch_core::controls::wheeled;
use nutch_core::mixer::keep_order;
use nutch_core::store::Pixels;
use nutch_core::text::TypeToken;
use nutch_core::tray::Key;
use nutch_render::anim;
use nutch_render::draw::{Bitmap, Panel, v2};
use nutch_render::layer::Layer;
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::detail::{Rect, spring_to, surface};
use crate::ui::parts::glyph;
use crate::ui::slider::{self, Slider};
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, jump, place};

const HEADER: f32 = 40.0;
const SECTION: f32 = 26.0;
const ROW: f32 = 48.0;
/// The one in use stands taller.
const FEATURED: f32 = 60.0;
const ROW_GAP: f32 = 4.0;
/// A round button of the header, and the circle behind a row's icon.
const ROUND: f32 = 32.0;
const PILL: f32 = 28.0;
const BUTTON: f32 = 30.0;
/// A tray icon with its name under it.
const CELL: f32 = 68.0;
const CELL_COLUMNS: usize = 6;
const CELL_ICON: f32 = 24.0;
const CELL_TOP: f32 = 12.0;
/// A line of text pills.
const PILLS: f32 = 34.0;
/// The most lines of a text shown whole.
const WORDS_LINES: u32 = 8;
const WORDS_PADDING: f32 = 8.0;
/// How much of the width a text message may take.
const WORDS_WIDTH: f32 = 0.8;
/// The on/off switch.
const SWITCH: (f32, f32) = (40.0, 20.0);
const KNOB: f32 = 14.0;
/// One notch of the wheel moves this far.
const STEP: f32 = 56.0;
const WHEEL_DELTA: f32 = 120.0;
/// Where the slider of a level runs, from the top of its row.
const LEVEL_LINE: f32 = 35.0;
const INSET: f32 = 10.0;

const BACK: char = '\u{E72B}';
const GEAR: char = '\u{E713}';
const REFRESH: char = '\u{E72C}';
const SUBMIT: char = '\u{E73E}';

/// The buttons a row can carry, named by an icon. Some are drawn as words.
pub const CONNECT: char = '\u{E71B}';
pub const DISCONNECT: char = '\u{E711}';
pub const PAIR: char = '\u{E710}';
pub const YES: char = '\u{E73E}';
pub const NO: char = '\u{E8BB}';
pub const REMOVE: char = '\u{E74D}';
pub const LOCKED: char = '\u{E72E}';
pub const SILENCE: char = '\u{E74F}';

pub fn word_of(button: char) -> Option<&'static str> {
    match button {
        CONNECT => Some("Connect"),
        DISCONNECT => Some("Disconnect"),
        PAIR => Some("Pair"),
        YES => Some("Yes"),
        NO => Some("No"),
        SILENCE => Some("Silence"),
        _ => None,
    }
}

/// One entry of a grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub key: Key,
    pub image: Option<Arc<Pixels>>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A quiet heading.
    Section(String),
    Item {
        key: String,
        icon: char,
        title: String,
        caption: String,
        /// The one in use.
        lit: bool,
        /// At the end, in order.
        buttons: Vec<char>,
    },
    /// Up to six icons side by side.
    Cells(Vec<Cell>),
    /// What is being typed, with a button that sends it.
    Field { shown: String, hint: String },
    /// A line of explanation.
    Note(String),
    /// Words to click, each with its key.
    Pills(Vec<(String, String)>),
    /// A text shown whole, at the right if it is one's own.
    Words { text: String, own: bool },
    /// A named volume: a slider, and its icon mutes it.
    Level {
        key: String,
        icon: char,
        title: String,
        percent: u8,
        muted: bool,
    },
}

/// A list of cells, six to a row.
pub fn grid(cells: Vec<Cell>) -> Vec<Row> {
    cells
        .chunks(CELL_COLUMNS)
        .map(|row| Row::Cells(row.to_vec()))
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// It is the whole of a view: no surface of its own under it.
    pub view: bool,
    /// A button to where it came from; else its icon stands there.
    pub back: bool,
    pub icon: char,
    pub title: String,
    /// An on/off switch in the header.
    pub switch: Option<bool>,
    pub refresh: bool,
    /// A button to Windows' own settings.
    pub gear: bool,
    pub rows: Vec<Row>,
}

#[derive(Debug, PartialEq)]
pub enum Hit {
    Back,
    Switch,
    Refresh,
    Gear,
    Row(String),
    Button(String, char),
    Cell(Key),
    Submit,
    /// The icon of a level.
    Mute(String),
}

/// The width of a sheet's rows, in pixels.
fn row_width(ctx: &Ctx) -> f32 {
    let t = &ctx.tokens;
    ctx.px(t.size.expanded.width) - 2.0 * ctx.px(t.island.padding)
}

fn words_width(ctx: &Ctx) -> f32 {
    (row_width(ctx) * WORDS_WIDTH).round() - 2.0 * ctx.px(INSET)
}

fn height_of(ctx: &Ctx, row: &Row) -> f32 {
    if let Row::Words { text, .. } = row {
        let text = ctx.paragraph_height(text, TypeToken::Body, words_width(ctx), WORDS_LINES);
        return text + 2.0 * ctx.px(WORDS_PADDING) + ctx.px(ROW_GAP);
    }
    ctx.px(match row {
        Row::Pills(_) => PILLS + ROW_GAP,
        Row::Section(_) | Row::Note(_) => SECTION,
        Row::Item { lit: true, .. } => FEATURED + ROW_GAP,
        Row::Cells(_) => CELL + ROW_GAP,
        _ => ROW + ROW_GAP,
    })
}

/// The island height the sheet wants, in device-independent pixels.
pub fn height(ctx: &Ctx, sheet: &Sheet) -> f32 {
    let t = &ctx.tokens;
    let rows: f32 = sheet.rows.iter().map(|row| height_of(ctx, row)).sum();
    let around = ctx.px(t.island.padding)
        + ctx.px(HEADER)
        + 2.0 * ctx.px(t.island.gap)
        + ctx.px(t.indicator.dot)
        + ctx.px(t.space[2]);
    ((around + rows) / ctx.scale).clamp(t.size.expanded.min_height, t.size.expanded.max_height)
}

/// What is on screen of a row.
struct Drawn {
    root: ContainerVisual,
    back: Option<Panel>,
    /// The slider of a level and the icon that mutes it.
    level: Option<(Slider, TextVisual)>,
    /// Each button's left edge, width and name.
    buttons: Vec<(f32, f32, char)>,
    /// What each button, or each cell of a grid, is drawn with.
    faces: Vec<Vec<Visual>>,
}

/// The visuals of one button.
pub fn face(back: Option<&Panel>, words: &[&TextVisual]) -> Vec<Visual> {
    let back = back.and_then(|panel| panel.visual.cast().ok());
    let words = words.iter().filter_map(|text| text.visual().cast().ok());
    back.into_iter().chain(words).collect()
}

struct Placed {
    top: f32,
    row: Row,
    drawn: Option<Drawn>,
}

pub struct Grown {
    pub root: ContainerVisual,
    back: Panel,
    layer: Layer,
    header: ContainerVisual,
    /// The buttons of the header: where each is and what it is drawn with.
    header_faces: Vec<(Rect, Vec<Visual>)>,
    window: ContainerVisual,
    list: ContainerVisual,
    rows: Vec<Placed>,
    shown: Option<Sheet>,
    /// Top and height of the list, on the page.
    view: (f32, f32),
    content: f32,
    scroll: f32,
    /// Where it came from and goes back to.
    from: Rect,
    /// The level being dragged: its key and the value under the pointer.
    held: Option<(String, u8)>,
}

/// The whole of the view, above the indicator.
fn whole(ctx: &Ctx, height: f32) -> Rect {
    let t = &ctx.tokens;
    let half = ctx.px(t.island.padding) / 2.0;
    let below = ctx.px(t.island.gap) + ctx.px(t.indicator.dot) + ctx.px(t.space[1]);
    (
        half,
        half,
        ctx.px(t.size.expanded.width) - 2.0 * half,
        ctx.px(height) - half - below,
    )
}

impl Grown {
    pub fn new(ctx: &Ctx, from: Rect, sheet: &Sheet) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let page = (ctx.px(size.width), ctx.px(size.max_height));
        let root = container(ctx.compositor, page.0, page.1)?;
        let back = surface(ctx, (0.0, 0.0), from)?;
        back.visual.SetIsVisible(!sheet.view)?;
        root.Children()?.InsertAtTop(&back.visual)?;
        let layer = Layer::new(ctx.compositor, &root)?;
        let header = container(ctx.compositor, page.0, page.1)?;
        let window = container(ctx.compositor, page.0, page.1)?;
        window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        let list = container(ctx.compositor, page.0, page.1)?;
        window.Children()?.InsertAtTop(&list)?;
        layer.content().Children()?.InsertAtTop(&window)?;
        layer.content().Children()?.InsertAtTop(&header)?;
        let mut grown = Self {
            root,
            back,
            layer,
            header,
            header_faces: Vec::new(),
            window,
            list,
            rows: Vec::new(),
            shown: None,
            view: (0.0, 0.0),
            content: 0.0,
            scroll: 0.0,
            from,
            held: None,
        };
        grown.show(ctx, sheet)?;
        let wanted = height(ctx, sheet);
        grown
            .layer
            .show(page, (page.0 / 2.0, ctx.px(wanted) / 2.0), ctx.scale)?;
        Ok(grown)
    }

    /// Redraws what changed.
    pub fn show(&mut self, ctx: &Ctx, sheet: &Sheet) -> Result<()> {
        // While a level is held, the rows stay where they are and it follows
        // the pointer, not the echo of it.
        let patched = self
            .held
            .as_ref()
            .zip(self.shown.as_ref())
            .map(|(held, shown)| hold(sheet, shown, held));
        let sheet = patched.as_ref().unwrap_or(sheet);
        if self.shown.as_ref() == Some(sheet) {
            return Ok(());
        }
        // A level that changed moves its bar; nothing is built again.
        if self
            .shown
            .as_ref()
            .is_some_and(|shown| only_levels_differ(shown, sheet))
        {
            for (placed, row) in self.rows.iter_mut().zip(&sheet.rows) {
                if placed.row != *row {
                    placed.row = row.clone();
                    if let Some(drawn) = &mut placed.drawn {
                        show_level(ctx, drawn, row)?;
                    }
                }
            }
            self.shown = Some(sheet.clone());
            return Ok(());
        }
        let wanted = height(ctx, sheet);
        let area = whole(ctx, wanted);
        spring_to(ctx, &self.back, area)?;
        let header_changed = self.shown.as_ref().is_none_or(|old| {
            (
                old.back,
                old.icon,
                &old.title,
                old.switch,
                old.refresh,
                old.gear,
            ) != (
                sheet.back,
                sheet.icon,
                &sheet.title,
                sheet.switch,
                sheet.refresh,
                sheet.gear,
            )
        });
        if header_changed {
            self.draw_header(ctx, sheet)?;
        }

        let t = &ctx.tokens;
        let top = ctx.px(t.island.padding) + ctx.px(HEADER) + ctx.px(t.space[1]);
        let height = area.1 + area.3 - top - ctx.px(t.space[1]);
        self.view = (top, height);
        place(&self.window, 0.0, top)?;
        self.window
            .SetSize(v2(ctx.px(t.size.expanded.width), height))?;

        self.list.Children()?.RemoveAll()?;
        self.rows.clear();
        let mut at = 0.0;
        for row in &sheet.rows {
            self.rows.push(Placed {
                top: at,
                row: row.clone(),
                drawn: None,
            });
            at += height_of(ctx, row);
        }
        self.content = at;
        self.shown = Some(sheet.clone());
        self.scroll_to(ctx, self.scroll, false)
    }

    fn draw_header(&mut self, ctx: &Ctx, sheet: &Sheet) -> Result<()> {
        let t = &ctx.tokens;
        let children = self.header.Children()?;
        children.RemoveAll()?;
        let mut faces = Vec::new();
        let (padding, height) = (ctx.px(t.island.padding), ctx.px(HEADER));
        let side = ctx.px(ROUND);
        let y = padding + ((height - side) / 2.0).round();
        // A round button with its icon.
        let round = |icon: char, left: f32| -> Result<(Rect, Vec<Visual>)> {
            let back = Panel::surface(
                ctx.compositor,
                side,
                side,
                side / 2.0,
                t.color.tile.color,
                t.color.tile.hover_opacity,
            )?;
            place(&back.visual, left, y)?;
            children.InsertAtTop(&back.visual)?;
            let visual = glyph(ctx, icon, TypeToken::IconMediaControls, ctx.primary())?;
            let (w, h) = visual.size();
            place(
                visual.visual(),
                left + (side - w) / 2.0,
                y + (side - h) / 2.0,
            )?;
            children.InsertAtTop(visual.visual())?;
            Ok(((left, y, side, side), face(Some(&back), &[&visual])))
        };
        let first = round(if sheet.back { BACK } else { sheet.icon }, padding)?;
        if sheet.back {
            faces.push(first);
        }
        let title = ctx.label(&sheet.title, TypeToken::Title, ctx.primary(), None)?;
        place(
            title.visual(),
            padding + side + ctx.px(t.island.gap),
            padding + (height - title.size().1) / 2.0,
        )?;
        children.InsertAtTop(title.visual())?;
        let places = header_places(ctx, sheet);
        if let Some(left) = places.gear {
            faces.push(round(GEAR, left)?);
        }
        if let Some(left) = places.refresh {
            faces.push(round(REFRESH, left)?);
        }
        if let (Some(left), Some(on)) = (places.switch, sheet.switch) {
            let (width, tall) = (ctx.px(SWITCH.0), ctx.px(SWITCH.1));
            let y = padding + ((height - tall) / 2.0).round();
            // In a theme of glass a change is seen happening: the accent washes
            // in or out while the knob glides over, stretched on the way.
            let before = self.shown.as_ref().and_then(|old| old.switch);
            let turning = t.color.glass.touch.on() && before == Some(!on);
            let mut pills = Vec::with_capacity(2);
            for accent in [false, true] {
                if accent != on && !turning {
                    continue;
                }
                let track = t.color.track;
                let pill = Panel::new(
                    ctx.compositor,
                    width,
                    tall,
                    tall / 2.0,
                    track.color,
                    track.opacity,
                )?;
                if accent {
                    pill.fill_with(&ctx.accents.solid)?;
                    if turning {
                        let (from, to) = if on { (0.0, 1.0) } else { (1.0, 0.0) };
                        let fade = t.motion.duration.base;
                        anim::ease(&pill.visual, "Opacity", Some(from), to, 0, fade)?;
                    }
                }
                place(&pill.visual, left, y)?;
                children.InsertAtTop(&pill.visual)?;
                pills.push(pill);
            }
            let knob = ctx.px(KNOB);
            let gap = (tall - knob) / 2.0;
            let dot = Panel::new(
                ctx.compositor,
                knob,
                knob,
                knob / 2.0,
                t.color.ink.primary,
                1.0,
            )?;
            let x = if on {
                left + width - knob - gap
            } else {
                left + gap
            };
            place(&dot.visual, x, y + gap)?;
            children.InsertAtTop(&dot.visual)?;
            if turning {
                let other = 2.0 * left + width - knob - x;
                let spring = t.motion.spring.pop;
                let stretch = t.color.glass.touch.stretch;
                dot.visual
                    .SetCenterPoint(anim::center_point(knob / 2.0, knob / 2.0))?;
                anim::spring_from(&dot.visual, "Offset.X", other, x, spring)?;
                anim::spring_from(&dot.visual, "Scale.X", 1.0 + stretch, 1.0, spring)?;
                anim::spring_from(&dot.visual, "Scale.Y", 1.0 - stretch / 2.0, 1.0, spring)?;
            }
            let mut visuals = face(Some(&dot), &[]);
            for pill in &pills {
                visuals.extend(face(Some(pill), &[]));
            }
            faces.push(((left, y, width, tall), visuals));
        }
        self.header_faces = faces;
        Ok(())
    }

    fn limit(&self) -> f32 {
        (self.content - self.view.1).max(0.0)
    }

    /// Only the rows in view are drawn; their surfaces are memory.
    fn scroll_to(&mut self, ctx: &Ctx, scroll: f32, animate: bool) -> Result<()> {
        let before = self.scroll;
        self.scroll = scroll.clamp(0.0, self.limit()).round();
        let (from, to) = if animate {
            (before.min(self.scroll), before.max(self.scroll))
        } else {
            (self.scroll, self.scroll)
        };
        let margin = ctx.px(CELL);
        let (from, to) = (from - margin, to + self.view.1 + margin);
        let list = self.list.Children()?;
        for placed in &mut self.rows {
            let wanted = placed.top + height_of(ctx, &placed.row) > from && placed.top < to;
            if wanted && placed.drawn.is_none() {
                let mut drawn = draw(ctx, &placed.row)?;
                if let (Row::Level { key, .. }, Some((slider, _))) = (&placed.row, &mut drawn.level)
                    && self.held.as_ref().is_some_and(|(held, _)| held == key)
                {
                    slider.press()?;
                }
                place(&drawn.root, 0.0, placed.top)?;
                list.InsertAtTop(&drawn.root)?;
                placed.drawn = Some(drawn);
            } else if !wanted && let Some(drawn) = placed.drawn.take() {
                list.Remove(&drawn.root)?;
            }
        }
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

    /// Shows the last rows.
    pub fn scroll_down(&mut self, ctx: &Ctx) -> Result<()> {
        self.scroll_to(ctx, self.limit(), false)
    }

    /// Whether the wheel has somewhere to go.
    pub fn scrolls(&self, delta: i32) -> bool {
        if delta > 0 {
            self.scroll > 0.0
        } else {
            self.scroll < self.limit()
        }
    }

    pub fn wheel(&mut self, ctx: &Ctx, delta: i32) {
        let wanted = self.scroll - delta as f32 / WHEEL_DELTA * ctx.px(STEP);
        if let Err(err) = self.scroll_to(ctx, wanted, true) {
            log::warn!("sheet: {err}");
        }
    }

    /// What is at a point of the page.
    pub fn hit(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Hit> {
        let sheet = self.shown.as_ref()?;
        let t = &ctx.tokens;
        let (padding, button) = (ctx.px(t.island.padding), ctx.px(ROUND));
        if y < padding + ctx.px(HEADER) {
            let places = header_places(ctx, sheet);
            let on = |left: Option<f32>, width: f32| {
                left.is_some_and(|left| x >= left && x < left + width)
            };
            return if x < padding + button {
                sheet.back.then_some(Hit::Back)
            } else if on(places.switch, ctx.px(SWITCH.0)) {
                Some(Hit::Switch)
            } else if on(places.refresh, button) {
                Some(Hit::Refresh)
            } else if on(places.gear, button) {
                Some(Hit::Gear)
            } else {
                None
            };
        }
        let (top, height) = self.view;
        if y < top || y >= top + height {
            return None;
        }
        let y = y - top + self.scroll;
        let placed = self
            .rows
            .iter()
            .find(|p| y >= p.top && y < p.top + height_of(ctx, &p.row))?;
        match &placed.row {
            Row::Item { key, .. } => {
                let named = placed.drawn.as_ref().and_then(|drawn| {
                    drawn
                        .buttons
                        .iter()
                        .find(|(left, width, _)| x >= *left && x < left + width)
                });
                Some(match named {
                    Some(&(.., name)) => Hit::Button(key.clone(), name),
                    None => Hit::Row(key.clone()),
                })
            }
            Row::Cells(cells) => {
                let (left, width) = cell_places(ctx);
                let column = ((x - left) / width).floor();
                (column >= 0.0)
                    .then(|| cells.get(column as usize))
                    .flatten()
                    .map(|cell| Hit::Cell(cell.key))
            }
            Row::Field { .. } => {
                let end = ctx.px(t.size.expanded.width) - padding;
                (x >= end - ctx.px(BUTTON) - ctx.px(INSET)).then_some(Hit::Submit)
            }
            Row::Pills(pills) => {
                let drawn = placed.drawn.as_ref()?;
                let at = drawn
                    .buttons
                    .iter()
                    .position(|(left, width, _)| x >= *left && x < left + width)?;
                pills.get(at).map(|(key, _)| Hit::Row(key.clone()))
            }
            Row::Level { key, .. } => {
                let end = padding + ctx.px(INSET) + ctx.px(ROUND);
                (x >= padding && x < end).then(|| Hit::Mute(key.clone()))
            }
            Row::Section(_) | Row::Note(_) | Row::Words { .. } => None,
        }
    }

    /// The level whose slider's track is at a point of the page.
    fn level_at(&self, ctx: &Ctx, x: f32, y: f32) -> Option<usize> {
        let (top, height) = self.view;
        if y < top || y >= top + height {
            return None;
        }
        let y = y - top + self.scroll;
        let middle = ctx.px(LEVEL_LINE);
        // A thumb's height to either side of the line, which is easy to hit
        // and leaves the name's half of the row to scroll the list.
        let reach = ctx.px(slider::THUMB);
        self.rows.iter().position(|placed| {
            let track = y - placed.top - middle;
            track.abs() <= reach
                && placed
                    .drawn
                    .as_ref()
                    .and_then(|drawn| drawn.level.as_ref())
                    .is_some_and(|(slider, _)| slider.takes(ctx, x))
        })
    }

    /// Shows a level at once, before Windows says it changed.
    fn set_level(&mut self, ctx: &Ctx, index: usize, value: u8) -> Option<(String, u8)> {
        let placed = self.rows.get_mut(index)?;
        let Row::Level { key, percent, .. } = &mut placed.row else {
            return None;
        };
        *percent = value;
        let key = key.clone();
        if let Some(shown) = &mut self.shown {
            shown.rows[index] = placed.row.clone();
        }
        if let Some((slider, _)) = placed.drawn.as_mut().and_then(|drawn| drawn.level.as_mut())
            && let Err(err) = slider.set(ctx, value)
        {
            log::warn!("sheet: {err}");
        }
        Some((key, value))
    }

    /// Takes the slider at a point of the page, giving its key and value.
    pub fn press(&mut self, ctx: &Ctx, x: f32, y: f32) -> Option<(String, u8)> {
        let index = self.level_at(ctx, x, y)?;
        let (slider, _) = self.rows[index].drawn.as_mut()?.level.as_mut()?;
        let value = slider.value_at(x);
        if let Err(err) = slider.press() {
            log::warn!("sheet: {err}");
        }
        let held = self.set_level(ctx, index, value)?;
        self.held = Some(held.clone());
        Some(held)
    }

    /// The pointer moved while a slider is held.
    pub fn drag(&mut self, ctx: &Ctx, x: f32) -> Option<(String, u8)> {
        let (held, before) = self.held.as_ref()?;
        let index = self
            .rows
            .iter()
            .position(|p| matches!(&p.row, Row::Level { key, .. } if key == held))?;
        let (slider, _) = self.rows[index].drawn.as_ref()?.level.as_ref()?;
        let value = slider.value_at(x);
        if value == *before {
            return None;
        }
        let held = self.set_level(ctx, index, value)?;
        self.held = Some(held.clone());
        Some(held)
    }

    pub fn release(&mut self) {
        self.held = None;
        for placed in &mut self.rows {
            if let Some((slider, _)) = placed.drawn.as_mut().and_then(|d| d.level.as_mut())
                && let Err(err) = slider.release()
            {
                log::warn!("sheet: {err}");
            }
        }
    }

    /// The wheel over a slider moves its level instead of the list.
    pub fn turn(&mut self, ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<(String, u8)> {
        let index = self.level_at(ctx, x, y)?;
        let Row::Level { percent, .. } = self.rows[index].row else {
            return None;
        };
        self.set_level(ctx, index, wheeled(percent, delta))
    }

    /// The button or row at a point of the page (see [`crate::ui::touch`]).
    pub fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let hit = self.hit(ctx, x, y)?;
        let t = &ctx.tokens;
        let dress = |spot: Spot, faces: Option<&Vec<Visual>>, parent: (f32, f32)| {
            let faces = faces.into_iter().flatten();
            faces.fold(spot, |spot, visual| spot.with(visual, parent))
        };
        if y < ctx.px(t.island.padding) + ctx.px(HEADER) {
            let (rect, visuals) = self
                .header_faces
                .iter()
                .find(|((left, _, width, _), _)| x >= *left && x < left + width)?;
            return Some(dress(
                Spot::new(*rect, rect.3 / 2.0),
                Some(visuals),
                (0.0, 0.0),
            ));
        }
        let (top, height) = self.view;
        let list = top - self.scroll;
        let placed = self
            .rows
            .iter()
            .find(|p| y - list >= p.top && y - list < p.top + height_of(ctx, &p.row))?;
        let drawn = placed.drawn.as_ref()?;
        let (row_top, tall) = (list + placed.top, height_of(ctx, &placed.row));
        let button = drawn
            .buttons
            .iter()
            .position(|(left, width, _)| x >= *left && x < left + width);
        let inside = (0.0, row_top);
        let spot = match (&placed.row, hit) {
            (Row::Level { .. }, Hit::Mute(_)) => {
                let side = ctx.px(ROUND);
                let rect = (
                    ctx.px(t.island.padding) + ctx.px(INSET),
                    row_top + ((ctx.px(ROW) - side) / 2.0).round(),
                    side,
                    side,
                );
                dress(Spot::new(rect, side / 2.0), drawn.faces.first(), inside)
            }
            (Row::Cells(_), _) => {
                let (left, width) = cell_places(ctx);
                let column = ((x - left) / width).floor();
                let tight = ctx.px(t.space[0]);
                let rect = (
                    left + column * width + tight / 2.0,
                    row_top,
                    width - tight,
                    tall,
                );
                let spot = Spot::new(rect, ctx.px(t.radius.control));
                dress(spot, drawn.faces.get(column as usize), inside)
            }
            (Row::Item { .. } | Row::Field { .. } | Row::Pills(_), _) if button.is_some() => {
                let index = button?;
                let (left, width, _) = drawn.buttons[index];
                let side = ctx.px(PILL).min(tall);
                // Pills stand at the top of their row, buttons in its middle.
                let at = match placed.row {
                    Row::Pills(_) => row_top,
                    _ => row_top + ((tall - side) / 2.0).round(),
                };
                let spot = Spot::new((left, at, width, side), side / 2.0);
                dress(spot, drawn.faces.get(index), inside)
            }
            (_, Hit::Row(_)) => {
                let rect = (
                    ctx.px(t.island.padding),
                    row_top,
                    row_width(ctx),
                    drawn.root.Size().ok()?.Y,
                );
                let radius = ctx.px(t.radius.island_max - t.island.padding);
                Spot::new(rect, radius).with(&drawn.root, (0.0, list))
            }
            _ => return None,
        };
        spot.within(top, height)
    }

    pub fn hover_at(&mut self, at: Option<(f32, f32)>) {
        let (top, height) = self.view;
        let over = at.and_then(|(_, y)| {
            if y < top || y >= top + height {
                return None;
            }
            let y = y - top + self.scroll;
            // The last row that starts above the pointer.
            self.rows.iter().rposition(|placed| y >= placed.top)
        });
        let tokens = nutch_core::tokens::get();
        let tile = &tokens.color.tile;
        for (index, placed) in self.rows.iter_mut().enumerate() {
            if let Some((slider, _)) = placed.drawn.as_mut().and_then(|d| d.level.as_mut())
                && let Err(err) = slider.hover(over == Some(index))
            {
                log::warn!("sheet: {err}");
            }
            // The one in use keeps its card; the others show one on hover.
            let Row::Item { lit: false, .. } = placed.row else {
                continue;
            };
            let Some(back) = placed.drawn.as_ref().and_then(|d| d.back.as_ref()) else {
                continue;
            };
            let opacity = if over == Some(index) {
                tile.hover_opacity
            } else {
                0.0
            };
            if let Err(err) = back.set_color(tile.color, opacity) {
                log::warn!("sheet: {err}");
            }
        }
    }

    /// Fades away while the surface springs back where it came from. The
    /// caller removes [`Grown::root`] later.
    pub fn leave(&mut self, ctx: &Ctx) -> Result<()> {
        self.layer.hide()?;
        spring_to(ctx, &self.back, self.from)?;
        let duration = &ctx.tokens.motion.duration;
        anim::ease(
            &self.root,
            "Opacity",
            Some(1.0),
            0.0,
            duration.base,
            duration.fast,
        )
    }
}

/// `sheet` with the rows in the order of `shown` and the held level kept at
/// its value.
fn hold(sheet: &Sheet, shown: &Sheet, held: &(String, u8)) -> Sheet {
    let key = |row: &Row| match row {
        Row::Level { key, .. } => Some(key.clone()),
        _ => None,
    };
    let before: Vec<String> = shown.rows.iter().filter_map(key).collect();
    let mut sheet = sheet.clone();
    let (levels, mut rows): (Vec<Row>, Vec<Row>) = std::mem::take(&mut sheet.rows)
        .into_iter()
        .partition(|row| matches!(row, Row::Level { .. }));
    let mut levels = keep_order(levels, &before, |row| match row {
        Row::Level { key, .. } => key,
        _ => "",
    });
    for row in &mut levels {
        if let Row::Level { key, percent, .. } = row
            && *key == held.0
        {
            *percent = held.1;
        }
    }
    // The levels are the last rows of a sheet.
    rows.append(&mut levels);
    sheet.rows = rows;
    sheet
}

/// Whether nothing but the values of some levels changed.
fn only_levels_differ(old: &Sheet, new: &Sheet) -> bool {
    let same = |a: &Row, b: &Row| match (a, b) {
        (
            Row::Level { key, title, .. },
            Row::Level {
                key: other,
                title: named,
                ..
            },
        ) => key == other && title == named,
        _ => a == b,
    };
    old.view == new.view
        && old.back == new.back
        && old.icon == new.icon
        && old.title == new.title
        && old.switch == new.switch
        && old.refresh == new.refresh
        && old.gear == new.gear
        && old.rows.len() == new.rows.len()
        && old.rows.iter().zip(&new.rows).all(|(a, b)| same(a, b))
}

/// Brings a drawn level up to date.
fn show_level(ctx: &Ctx, drawn: &mut Drawn, row: &Row) -> Result<()> {
    let (Row::Level { icon, percent, .. }, Some((slider, picture))) = (row, &mut drawn.level)
    else {
        return Ok(());
    };
    slider.set(ctx, *percent)?;
    if ctx.set_label(
        picture,
        &icon.to_string(),
        TypeToken::IconMediaControls,
        ctx.primary(),
    )? {
        center_icon(ctx, picture)?;
    }
    Ok(())
}

/// Puts the icon of a level in the middle of its circle.
fn center_icon(ctx: &Ctx, picture: &TextVisual) -> Result<()> {
    let left = ctx.px(ctx.tokens.island.padding) + ctx.px(INSET);
    let (width, height) = picture.size();
    place(
        picture.visual(),
        left + (ctx.px(ROUND) - width) / 2.0,
        (ctx.px(ROW) - height) / 2.0,
    )
}

/// A volume: its icon in a circle, its name and the slider under it.
fn draw_level(ctx: &Ctx, icon: char, title: &str, percent: u8) -> Result<Drawn> {
    let t = &ctx.tokens;
    let (padding, inset) = (ctx.px(t.island.padding), ctx.px(INSET));
    let (height, side) = (ctx.px(ROW), ctx.px(ROUND));
    let root = container(ctx.compositor, ctx.px(t.size.expanded.width), height)?;
    let children = root.Children()?;
    let circle = Panel::surface(
        ctx.compositor,
        side,
        side,
        side / 2.0,
        t.color.tile.color,
        t.color.tile.hover_opacity,
    )?;
    place(&circle.visual, padding + inset, (height - side) / 2.0)?;
    children.InsertAtTop(&circle.visual)?;
    let mut picture = TextVisual::new(ctx.compositor)?;
    ctx.set_label(
        &mut picture,
        &icon.to_string(),
        TypeToken::IconMediaControls,
        ctx.primary(),
    )?;
    center_icon(ctx, &picture)?;
    children.InsertAtTop(picture.visual())?;

    let left = padding + inset + side + ctx.px(t.island.gap);
    let width = padding + row_width(ctx) - inset - left;
    let room = Some(width / ctx.scale);
    let name = ctx.label(title, TypeToken::Body, ctx.primary(), room)?;
    let line = ctx.px(LEVEL_LINE);
    let above = line - ctx.px(slider::THUMB) / 2.0;
    place(name.visual(), left, ((above - name.size().1) / 2.0).round())?;
    children.InsertAtTop(name.visual())?;
    let mut bar = Slider::new(ctx, &root, left, line, width)?;
    bar.set(ctx, percent)?;
    let faces = vec![face(Some(&circle), &[&picture])];
    Ok(Drawn {
        root,
        back: None,
        level: Some((bar, picture)),
        buttons: Vec::new(),
        faces,
    })
}

struct HeaderPlaces {
    gear: Option<f32>,
    refresh: Option<f32>,
    switch: Option<f32>,
}

/// Where the buttons at the right of the header start: the switch last.
fn header_places(ctx: &Ctx, sheet: &Sheet) -> HeaderPlaces {
    let t = &ctx.tokens;
    let button = ctx.px(ROUND);
    let tight = ctx.px(t.space[1]);
    let mut end = ctx.px(t.size.expanded.width) - ctx.px(t.island.padding);
    let switch = sheet.switch.map(|_| {
        end -= ctx.px(SWITCH.0);
        let left = end;
        end -= ctx.px(t.island.gap);
        left
    });
    let gear = sheet.gear.then(|| {
        end -= button;
        let left = end;
        end -= tight;
        left
    });
    let refresh = sheet.refresh.then(|| {
        end -= button;
        end
    });
    HeaderPlaces {
        gear,
        refresh,
        switch,
    }
}

/// The left edge of a grid and the width of its cells.
fn cell_places(ctx: &Ctx) -> (f32, f32) {
    let t = &ctx.tokens;
    let padding = ctx.px(t.island.padding);
    let inner = ctx.px(t.size.expanded.width) - 2.0 * padding;
    (padding, (inner / CELL_COLUMNS as f32).floor())
}

fn draw_cells(ctx: &Ctx, cells: &[Cell]) -> Result<Drawn> {
    let t = &ctx.tokens;
    let (left, width) = cell_places(ctx);
    let height = ctx.px(CELL);
    let root = container(ctx.compositor, ctx.px(t.size.expanded.width), height)?;
    let children = root.Children()?;
    let tight = ctx.px(t.space[0]);
    let side = ctx.px(CELL_ICON);
    let mut faces = Vec::with_capacity(cells.len());
    for (index, cell) in cells.iter().enumerate() {
        let x = left + index as f32 * width;
        let back = Panel::surface(
            ctx.compositor,
            width - tight,
            height,
            ctx.px(t.radius.control),
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        place(&back.visual, x + tight / 2.0, 0.0)?;
        children.InsertAtTop(&back.visual)?;
        let mut visuals = face(Some(&back), &[]);
        if let Some(pixels) = &cell.image {
            let bitmap = Bitmap::new(ctx.graphics, ctx.compositor, pixels, side, side, 0.0)?;
            place(&bitmap.visual, x + (width - side) / 2.0, ctx.px(CELL_TOP))?;
            children.InsertAtTop(&bitmap.visual)?;
            visuals.extend(bitmap.visual.cast());
        }
        if !cell.label.is_empty() {
            let room = (width - 3.0 * tight) / ctx.scale;
            let label = ctx.label(&cell.label, TypeToken::Caption, ctx.secondary(), Some(room))?;
            place(
                label.visual(),
                x + (width - label.size().0) / 2.0,
                height - label.size().1 - ctx.px(t.space[1]),
            )?;
            children.InsertAtTop(label.visual())?;
            visuals.extend(face(None, &[&label]));
        }
        faces.push(visuals);
    }
    Ok(Drawn {
        root,
        back: None,
        level: None,
        buttons: Vec::new(),
        faces,
    })
}

/// A tile under a button or a text.
fn tile(ctx: &Ctx, width: f32, height: f32, radius: f32) -> Result<Panel> {
    let tile = &ctx.tokens.color.tile;
    let (color, opacity) = (tile.color, tile.hover_opacity);
    Panel::new(ctx.compositor, width, height, radius, color, opacity)
}

fn draw_pills(ctx: &Ctx, pills: &[(String, String)]) -> Result<Drawn> {
    let t = &ctx.tokens;
    let (padding, tall) = (ctx.px(t.island.padding), ctx.px(PILL));
    let root = container(ctx.compositor, ctx.px(t.size.expanded.width), ctx.px(PILLS))?;
    let children = root.Children()?;
    let end = padding + row_width(ctx);
    let inside = ctx.px(t.space[2]);
    let mut x = padding;
    let mut buttons = Vec::new();
    let mut faces = Vec::new();
    for (_, words) in pills {
        let label = ctx.label(words, TypeToken::Compact, ctx.primary(), None)?;
        let width = label.size().0 + 2.0 * inside;
        if x + width > end {
            break;
        }
        let back = tile(ctx, width, tall, tall / 2.0)?;
        place(&back.visual, x, 0.0)?;
        children.InsertAtTop(&back.visual)?;
        place(label.visual(), x + inside, (tall - label.size().1) / 2.0)?;
        children.InsertAtTop(label.visual())?;
        buttons.push((x, width, ' '));
        faces.push(face(Some(&back), &[&label]));
        x += width + ctx.px(t.space[1]);
    }
    Ok(Drawn {
        root,
        back: None,
        level: None,
        buttons,
        faces,
    })
}

fn draw_words(ctx: &Ctx, text: &str, own: bool) -> Result<Drawn> {
    let t = &ctx.tokens;
    let (inset, above) = (ctx.px(INSET), ctx.px(WORDS_PADDING));
    let words = ctx.paragraph(
        text,
        TypeToken::Body,
        ctx.primary(),
        words_width(ctx),
        WORDS_LINES,
    )?;
    let width = words.size().0 + 2.0 * inset;
    let height = words.size().1 + 2.0 * above;
    let root = container(ctx.compositor, ctx.px(t.size.expanded.width), height)?;
    let left = ctx.px(t.island.padding) + if own { row_width(ctx) - width } else { 0.0 };
    let back = tile(ctx, width, height, ctx.px(t.radius.control))?;
    if own {
        back.fill_with(&ctx.accents.soft)?;
    }
    place(&back.visual, left, 0.0)?;
    place(words.visual(), left + inset, above)?;
    root.Children()?.InsertAtTop(&back.visual)?;
    root.Children()?.InsertAtTop(words.visual())?;
    Ok(Drawn {
        root,
        back: None,
        level: None,
        buttons: Vec::new(),
        faces: Vec::new(),
    })
}

/// A row, from the top left corner of its own container.
fn draw(ctx: &Ctx, row: &Row) -> Result<Drawn> {
    match row {
        Row::Cells(cells) => return draw_cells(ctx, cells),
        Row::Pills(pills) => return draw_pills(ctx, pills),
        Row::Words { text, own } => return draw_words(ctx, text, *own),
        Row::Level {
            icon,
            title,
            percent,
            ..
        } => return draw_level(ctx, *icon, title, *percent),
        _ => {}
    }
    let t = &ctx.tokens;
    let padding = ctx.px(t.island.padding);
    let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
    let lit = matches!(row, Row::Item { lit: true, .. });
    let height = ctx.px(if lit { FEATURED } else { ROW });
    let inset = ctx.px(INSET);
    let root = container(ctx.compositor, width + 2.0 * padding, height)?;
    let children = root.Children()?;
    let side = ctx.px(ROUND);
    let text_left = padding + inset + side + ctx.px(t.island.gap);
    let button = ctx.px(BUTTON);
    let mut drawn_buttons = Vec::new();
    let mut faces = Vec::new();

    if let Row::Section(words) | Row::Note(words) = row {
        let label = ctx.label(
            words,
            TypeToken::Caption,
            ctx.secondary(),
            Some((width - 2.0 * inset) / ctx.scale),
        )?;
        place(
            label.visual(),
            padding + inset,
            (ctx.px(SECTION) - label.size().1) / 2.0,
        )?;
        children.InsertAtTop(label.visual())?;
        return Ok(Drawn {
            root,
            back: None,
            level: None,
            buttons: drawn_buttons,
            faces,
        });
    }

    // The one in use and the line being typed stand on a card; the rest only
    // when the pointer is over them.
    let (color, opacity) = match row {
        _ if lit => (ctx.accent, t.color.accent_tile_opacity),
        Row::Field { .. } => (t.color.tile.color, t.color.tile.hover_opacity),
        _ => (t.color.tile.color, 0.0),
    };
    let back = Panel::new(
        ctx.compositor,
        width,
        height,
        ctx.px(t.radius.island_max - t.island.padding),
        color,
        opacity,
    )?;
    if lit {
        back.fill_with(&ctx.accents.soft)?;
    }
    place(&back.visual, padding, 0.0)?;
    children.InsertAtTop(&back.visual)?;
    let center = |visual: &TextVisual, left: f32| {
        place(visual.visual(), left, (height - visual.size().1) / 2.0)
    };

    match row {
        Row::Item {
            icon,
            title,
            caption,
            buttons,
            ..
        } => {
            let (circle_color, circle_opacity) = if lit {
                (ctx.accent, 1.0)
            } else {
                (t.color.tile.color, t.color.tile.hover_opacity)
            };
            let circle = Panel::new(
                ctx.compositor,
                side,
                side,
                side / 2.0,
                circle_color,
                circle_opacity,
            )?;
            if lit {
                circle.fill_with(&ctx.accents.solid)?;
            }
            place(&circle.visual, padding + inset, (height - side) / 2.0)?;
            children.InsertAtTop(&circle.visual)?;
            let ink = if lit {
                ctx.over_accent()
            } else {
                ctx.primary()
            };
            let picture = glyph(ctx, *icon, TypeToken::IconMediaControls, ink)?;
            center(&picture, padding + inset + (side - picture.size().0) / 2.0)?;
            children.InsertAtTop(picture.visual())?;

            // The buttons from the end backwards.
            let mut end = padding + width - inset;
            let tight = ctx.px(t.space[1]);
            for &name in buttons.iter().rev() {
                if let Some(word) = word_of(name) {
                    let label = ctx.label(word, TypeToken::Compact, ctx.primary(), None)?;
                    let wide = label.size().0 + 2.0 * ctx.px(t.space[2]);
                    let tall = ctx.px(PILL);
                    let pill = Panel::new(
                        ctx.compositor,
                        wide,
                        tall,
                        tall / 2.0,
                        t.color.track.color,
                        t.color.track.opacity,
                    )?;
                    end -= wide;
                    place(&pill.visual, end, (height - tall) / 2.0)?;
                    children.InsertAtTop(&pill.visual)?;
                    center(&label, end + (wide - label.size().0) / 2.0)?;
                    children.InsertAtTop(label.visual())?;
                    drawn_buttons.push((end, wide, name));
                    faces.push(face(Some(&pill), &[&label]));
                } else {
                    end -= button;
                    let visual = glyph(ctx, name, TypeToken::Icon, ctx.secondary())?;
                    center(&visual, end + (button - visual.size().0) / 2.0)?;
                    children.InsertAtTop(visual.visual())?;
                    drawn_buttons.push((end, button, name));
                    faces.push(face(None, &[&visual]));
                }
                end -= tight;
            }

            let room = (end - text_left) / ctx.scale;
            let title = ctx.label(title, TypeToken::Body, ctx.primary(), Some(room))?;
            let caption = (!caption.is_empty())
                .then(|| ctx.label(caption, TypeToken::Caption, ctx.secondary(), Some(room)))
                .transpose()?;
            let second = caption.as_ref().map_or(0.0, |line| line.size().1);
            let y = ((height - title.size().1 - second) / 2.0).round();
            place(title.visual(), text_left, y)?;
            children.InsertAtTop(title.visual())?;
            if let Some(caption) = caption {
                place(caption.visual(), text_left, y + title.size().1)?;
                children.InsertAtTop(caption.visual())?;
            }
        }
        Row::Field { shown, hint } => {
            let (words, ink) = if shown.is_empty() {
                (hint.as_str(), ctx.secondary())
            } else {
                (shown.as_str(), ctx.primary())
            };
            let room = (width - 3.0 * inset - button - side) / ctx.scale;
            let label = ctx.label(words, TypeToken::Body, ink, Some(room))?;
            center(&label, text_left)?;
            children.InsertAtTop(label.visual())?;
            // The caret, after what is typed.
            let tall = label.size().1;
            let caret = Panel::new(ctx.compositor, ctx.px(1.0), tall, 0.0, ctx.accent, 1.0)?;
            caret.fill_with(&ctx.accents.solid)?;
            let after = if shown.is_empty() {
                text_left - ctx.px(2.0)
            } else {
                text_left + label.size().0 + ctx.px(1.0)
            };
            place(&caret.visual, after, (height - tall) / 2.0)?;
            children.InsertAtTop(&caret.visual)?;
            let send = glyph(ctx, SUBMIT, TypeToken::IconMediaControls, ctx.primary())?;
            let at = padding + width - inset - button;
            center(&send, at + (button - send.size().0) / 2.0)?;
            drawn_buttons.push((at, button, SUBMIT));
            faces.push(face(None, &[&send]));
            children.InsertAtTop(send.visual())?;
        }
        // Drawn above.
        _ => {}
    }
    Ok(Drawn {
        root,
        back: Some(back),
        level: None,
        buttons: drawn_buttons,
        faces,
    })
}
