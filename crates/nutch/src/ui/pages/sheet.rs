//! A control grown over the whole view: a header and a scrolling list. It
//! springs out of the tile or slider it belongs to, as the System tiles do.
//! It only draws what it is given and says what was clicked.

use nutch_core::text::TypeToken;
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use nutch_render::layer::Layer;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::detail::{Rect, spring_to, surface};
use crate::ui::parts::glyph;
use crate::ui::{Ctx, container, place};

const HEADER: f32 = 36.0;
const SECTION: f32 = 24.0;
const ROW: f32 = 44.0;
const ROW_GAP: f32 = 4.0;
const BUTTON: f32 = 30.0;
/// The on/off switch.
const SWITCH: (f32, f32) = (36.0, 20.0);
const KNOB: f32 = 14.0;
/// One notch of the wheel moves this far.
const STEP: f32 = 48.0;
const WHEEL_DELTA: f32 = 120.0;
const INSET: f32 = 8.0;

const BACK: char = '\u{E72B}';
const GEAR: char = '\u{E713}';
const REFRESH: char = '\u{E72C}';
const SUBMIT: char = '\u{E73E}';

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
        /// Icons at the end, in order.
        buttons: Vec<char>,
    },
    /// What is being typed, with a button that sends it.
    Field { shown: String, hint: String },
    /// A line of explanation.
    Note(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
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
    Submit,
}

fn height_of(ctx: &Ctx, row: &Row) -> f32 {
    match row {
        Row::Section(_) | Row::Note(_) => ctx.px(SECTION),
        _ => ctx.px(ROW) + ctx.px(ROW_GAP),
    }
}

/// The island height the sheet wants, in device-independent pixels.
pub fn height(ctx: &Ctx, sheet: &Sheet) -> f32 {
    let t = &ctx.tokens;
    let rows: f32 = sheet.rows.iter().map(|row| height_of(ctx, row)).sum();
    let around = ctx.px(t.island.padding)
        + ctx.px(HEADER)
        + 2.0 * ctx.px(t.island.gap)
        + ctx.px(t.indicator.dot)
        + ctx.px(t.space[1]);
    ((around + rows) / ctx.scale).clamp(t.size.expanded.min_height, t.size.expanded.max_height)
}

struct Placed {
    top: f32,
    row: Row,
    /// The visual and, for an item, its tile.
    drawn: Option<(ContainerVisual, Option<Panel>)>,
}

pub struct Grown {
    pub root: ContainerVisual,
    back: Panel,
    layer: Layer,
    header: ContainerVisual,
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
            window,
            list,
            rows: Vec::new(),
            shown: None,
            view: (0.0, 0.0),
            content: 0.0,
            scroll: 0.0,
            from,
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
        if self.shown.as_ref() == Some(sheet) {
            return Ok(());
        }
        let wanted = height(ctx, sheet);
        let area = whole(ctx, wanted);
        spring_to(ctx, &self.back, area)?;
        let header_changed = self.shown.as_ref().is_none_or(|old| {
            (old.icon, &old.title, old.switch, old.refresh, old.gear)
                != (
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
        let top = ctx.px(t.island.padding) + ctx.px(HEADER);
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
        let (padding, height) = (ctx.px(t.island.padding), ctx.px(HEADER));
        let top = padding;
        let button = ctx.px(BUTTON);
        let put = |icon: char, left: f32, ink| -> Result<()> {
            let visual = glyph(ctx, icon, TypeToken::IconMediaControls, ink)?;
            let (w, h) = visual.size();
            place(
                visual.visual(),
                left + (button - w) / 2.0,
                top + (height - h) / 2.0,
            )?;
            children.InsertAtTop(visual.visual())?;
            Ok(())
        };
        put(BACK, padding, ctx.secondary())?;
        put(sheet.icon, padding + button, ctx.primary())?;
        let title = ctx.label(&sheet.title, TypeToken::Title, ctx.primary(), None)?;
        place(
            title.visual(),
            padding + 2.0 * button + ctx.px(t.space[0]),
            top + (height - title.size().1) / 2.0,
        )?;
        children.InsertAtTop(title.visual())?;
        let places = header_places(ctx, sheet);
        if let Some(left) = places.gear {
            put(GEAR, left, ctx.secondary())?;
        }
        if let Some(left) = places.refresh {
            put(REFRESH, left, ctx.secondary())?;
        }
        if let (Some(left), Some(on)) = (places.switch, sheet.switch) {
            let (width, tall) = (ctx.px(SWITCH.0), ctx.px(SWITCH.1));
            let y = top + ((height - tall) / 2.0).round();
            let (color, opacity) = if on {
                (ctx.accent, 1.0)
            } else {
                (t.color.track.color, t.color.track.opacity)
            };
            let pill = Panel::new(ctx.compositor, width, tall, tall / 2.0, color, opacity)?;
            place(&pill.visual, left, y)?;
            children.InsertAtTop(&pill.visual)?;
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
        }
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
        let (from, to) = (from - ctx.px(ROW), to + self.view.1 + ctx.px(ROW));
        let list = self.list.Children()?;
        for placed in &mut self.rows {
            let wanted = placed.top + ctx.px(ROW) > from && placed.top < to;
            if wanted && placed.drawn.is_none() {
                let drawn = draw(ctx, &placed.row)?;
                place(&drawn.0, 0.0, placed.top)?;
                list.InsertAtTop(&drawn.0)?;
                placed.drawn = Some(drawn);
            } else if !wanted && let Some(drawn) = placed.drawn.take() {
                list.Remove(&drawn.0)?;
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
            anim::stop(&self.list, "Offset.Y")?;
            place(&self.list, 0.0, -self.scroll)
        }
    }

    pub fn wheel(&mut self, ctx: &Ctx, delta: i32) {
        let wanted = self.scroll - delta as f32 / WHEEL_DELTA * ctx.px(STEP);
        if let Err(err) = self.scroll_to(ctx, wanted, true) {
            log::warn!("sheet: {err}");
        }
    }

    fn row_at(&self, ctx: &Ctx, y: f32) -> Option<usize> {
        let (top, height) = self.view;
        if y < top || y >= top + height {
            return None;
        }
        let y = y - top + self.scroll;
        self.rows
            .iter()
            .position(|p| y >= p.top && y < p.top + height_of(ctx, &p.row))
    }

    /// What is at a point of the page.
    pub fn hit(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Hit> {
        let sheet = self.shown.as_ref()?;
        let t = &ctx.tokens;
        let (padding, button) = (ctx.px(t.island.padding), ctx.px(BUTTON));
        if y < padding + ctx.px(HEADER) {
            let places = header_places(ctx, sheet);
            let on = |left: Option<f32>, width: f32| {
                left.is_some_and(|left| x >= left && x < left + width)
            };
            return if x < padding + 2.0 * button {
                Some(Hit::Back)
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
        let end = ctx.px(t.size.expanded.width) - padding - ctx.px(INSET);
        match &self.rows[self.row_at(ctx, y)?].row {
            Row::Item { key, buttons, .. } => {
                let count = buttons.len();
                let button_at = buttons.iter().enumerate().find(|(index, _)| {
                    let left = end - (count - index) as f32 * button;
                    x >= left && x < left + button
                });
                Some(match button_at {
                    Some((_, &icon)) => Hit::Button(key.clone(), icon),
                    None => Hit::Row(key.clone()),
                })
            }
            Row::Field { .. } => (x >= end - button).then_some(Hit::Submit),
            _ => None,
        }
    }

    pub fn hover_at(&self, at: Option<(f32, f32)>) {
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
        for (index, placed) in self.rows.iter().enumerate() {
            let Some((_, Some(back))) = &placed.drawn else {
                continue;
            };
            let opacity = if over == Some(index) {
                tile.hover_opacity
            } else {
                tile.opacity
            };
            let lit = matches!(placed.row, Row::Item { lit: true, .. });
            if !lit && let Err(err) = back.set_color(tile.color, opacity) {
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

struct HeaderPlaces {
    gear: Option<f32>,
    refresh: Option<f32>,
    switch: Option<f32>,
}

/// Where the buttons at the right of the header start: the switch last.
fn header_places(ctx: &Ctx, sheet: &Sheet) -> HeaderPlaces {
    let t = &ctx.tokens;
    let button = ctx.px(BUTTON);
    let mut end = ctx.px(t.size.expanded.width) - ctx.px(t.island.padding);
    let switch = sheet.switch.map(|_| {
        end -= ctx.px(SWITCH.0);
        let left = end;
        end -= ctx.px(t.island.gap);
        left
    });
    let gear = sheet.gear.then(|| {
        end -= button;
        end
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

/// A row, from the top left corner of its own container.
fn draw(ctx: &Ctx, row: &Row) -> Result<(ContainerVisual, Option<Panel>)> {
    let t = &ctx.tokens;
    let padding = ctx.px(t.island.padding);
    let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
    let height = ctx.px(ROW);
    let inset = ctx.px(INSET);
    let root = container(ctx.compositor, width + 2.0 * padding, height)?;
    let children = root.Children()?;
    let side = ctx.px(t.icon.size_media_controls);
    let text_left = padding + inset + side + ctx.px(t.island.gap);
    let button = ctx.px(BUTTON);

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
        return Ok((root, None));
    }

    let lit = matches!(row, Row::Item { lit: true, .. });
    let (color, opacity) = if lit {
        (ctx.accent, t.color.accent_tile_opacity)
    } else {
        (t.color.tile.color, t.color.tile.opacity)
    };
    let back = Panel::new(
        ctx.compositor,
        width,
        height,
        ctx.px(t.radius.control),
        color,
        opacity,
    )?;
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
            let picture = glyph(ctx, *icon, TypeToken::IconMediaControls, ctx.primary())?;
            center(&picture, padding + inset)?;
            children.InsertAtTop(picture.visual())?;
            let end = padding + width - inset - buttons.len() as f32 * button;
            let room = (end - text_left - ctx.px(t.space[1])) / ctx.scale;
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
            for (index, &icon) in buttons.iter().enumerate() {
                let visual = glyph(ctx, icon, TypeToken::Icon, ctx.secondary())?;
                let left = end + index as f32 * button;
                center(&visual, left + (button - visual.size().0) / 2.0)?;
                children.InsertAtTop(visual.visual())?;
            }
        }
        Row::Field { shown, hint } => {
            let (words, ink) = if shown.is_empty() {
                (hint.as_str(), ctx.secondary())
            } else {
                (shown.as_str(), ctx.primary())
            };
            let room = (width - 3.0 * inset - button) / ctx.scale;
            let label = ctx.label(words, TypeToken::Body, ink, Some(room))?;
            let left = padding + inset;
            center(&label, left)?;
            children.InsertAtTop(label.visual())?;
            // The caret, after what is typed.
            let tall = label.size().1;
            let caret = Panel::new(ctx.compositor, ctx.px(1.0), tall, 0.0, ctx.accent, 1.0)?;
            let after = if shown.is_empty() {
                left - ctx.px(2.0)
            } else {
                left + label.size().0 + ctx.px(1.0)
            };
            place(&caret.visual, after, (height - tall) / 2.0)?;
            children.InsertAtTop(&caret.visual)?;
            let send = glyph(ctx, SUBMIT, TypeToken::Icon, ctx.primary())?;
            center(
                &send,
                padding + width - inset - button + (button - send.size().0) / 2.0,
            )?;
            children.InsertAtTop(send.visual())?;
        }
        Row::Section(_) | Row::Note(_) => {}
    }
    Ok((root, Some(back)))
}
