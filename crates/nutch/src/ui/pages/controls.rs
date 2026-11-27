//! The Controls view: toggle tiles, sliders with their device lists, the power
//! buttons and, below them, the keyboard layouts, the battery and the power
//! mode. Only what the machine has is shown.

use std::time::Instant;

use nutch_core::action::Action;
use nutch_core::controls::{
    CONFIRM_MS, Overlay, Power, Slider, Toggle, battery_line, confirmed, parse, value_at, wheeled,
};
use nutch_core::hit::Button;
use nutch_core::store::Level;
use nutch_core::text::TypeToken;
use nutch_core::tokens::Rgb;
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use super::detail::Rect;
use super::manage::{Kind, Manage, Outcome};
use super::sheet::{self, Grown};
use crate::hud;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#expanded-views`: the heights of the rows.
const TOGGLE: f32 = 56.0;
/// The round button inside a toggle card.
const ROUND: f32 = 36.0;
const SLIDER: f32 = 40.0;
const SLIDER_GAP: f32 = 8.0;
const POWER: f32 = 44.0;
const BOTTOM: f32 = 36.0;
/// `docs/DESIGN.md#components`: the slider's track and thumb.
const TRACK: f32 = 6.0;
const THUMB: f32 = 14.0;
/// `docs/DESIGN.md#components`: tile padding.
const PADDING: f32 = 14.0;
/// The button at a slider's end that opens its device list.
const PICKER: f32 = 28.0;
const SEGMENT: f32 = 44.0;
const CHIP: f32 = 40.0;
/// How strongly an armed power button turns red.
const ARMED_OPACITY: f32 = 0.45;

const WIFI: char = '\u{E701}';
const BLUETOOTH: char = '\u{E702}';
const DND: char = '\u{E7ED}';
const LOCK: char = '\u{E72E}';
const SLEEP: char = '\u{E708}';
const RESTART: char = '\u{E777}';
const SHUTDOWN: char = '\u{E7E8}';
const EFFICIENCY: char = '\u{E8BE}';
const BALANCED: char = '\u{EC49}';
const PERFORMANCE: char = '\u{EC4A}';
const CHOOSE: char = '\u{E70D}';

#[derive(Clone, Copy)]
struct Area {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

impl Area {
    fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.left + self.width && y >= self.top && y < self.top + self.height
    }
}

/// What there is to show. The page is rebuilt when it changes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Structure {
    toggles: Vec<Toggle>,
    sliders: Vec<Slider>,
    power: Vec<Power>,
    layouts: Vec<(isize, String)>,
    battery: bool,
    modes: bool,
}

/// A tile with one icon in its middle.
struct Square {
    /// Holds the two below, so that they come in together.
    root: ContainerVisual,
    area: Area,
    back: Panel,
    /// A toggle card holds a round button, which is what lights up.
    button: Option<Panel>,
    icon: TextVisual,
    /// The glyph and whether it is lit, as drawn.
    shown: Option<(char, bool)>,
}

impl Square {
    fn new(ctx: &Ctx, body: &ContainerVisual, area: Area) -> Result<Self> {
        let tile = &ctx.tokens.color.tile;
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        body.Children()?.InsertAtTop(&root)?;
        let back = Panel::new(
            ctx.compositor,
            area.width,
            area.height,
            ctx.px(ctx.tokens.radius.control),
            tile.color,
            tile.opacity,
        )?;
        place(&back.visual, area.left, area.top)?;
        root.Children()?.InsertAtTop(&back.visual)?;
        let icon = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        Ok(Self {
            root,
            area,
            back,
            button: None,
            icon,
            shown: None,
        })
    }

    /// A card with a round button in its middle.
    fn card(ctx: &Ctx, body: &ContainerVisual, area: Area) -> Result<Self> {
        let mut square = Self::new(ctx, body, area)?;
        let side = ctx.px(ROUND);
        let track = ctx.tokens.color.track;
        let button = Panel::new(
            ctx.compositor,
            side,
            side,
            side / 2.0,
            track.color,
            track.opacity,
        )?;
        place(
            &button.visual,
            area.left + (area.width - side) / 2.0,
            area.top + (area.height - side) / 2.0,
        )?;
        // Under the icon.
        square
            .root
            .Children()?
            .InsertBelow(&button.visual, square.icon.visual())?;
        square.button = Some(button);
        Ok(square)
    }

    /// Whether a point of the page is on the round button.
    fn on_button(&self, ctx: &Ctx, x: f32, y: f32) -> bool {
        let dx = x - (self.area.left + self.area.width / 2.0);
        let dy = y - (self.area.top + self.area.height / 2.0);
        self.button.is_some() && dx.hypot(dy) <= ctx.px(ROUND) / 2.0
    }

    fn show(&mut self, ctx: &Ctx, glyph: char, on: bool, token: TypeToken) -> Result<()> {
        if self.shown == Some((glyph, on)) {
            return Ok(());
        }
        self.shown = Some((glyph, on));
        let color = &ctx.tokens.color;
        let mut ink = if on { ctx.primary() } else { ctx.secondary() };
        if let Some(button) = &self.button {
            if on {
                button.set_color(ctx.accent, 1.0)?;
                // Dark on a light accent, as Windows draws it.
                let (r, g, b) = ctx.accent.channels();
                let light =
                    0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 150.0;
                if light {
                    ink = (color.glass.tint, 1.0);
                }
            } else {
                button.set_color(color.track.color, color.track.opacity)?;
                ink = ctx.primary();
            }
        } else if on {
            self.back.set_color(ctx.accent, color.accent_tile_opacity)?;
        } else {
            self.back.set_color(color.tile.color, color.tile.opacity)?;
        }
        ctx.set_label(&mut self.icon, &glyph.to_string(), token, ink)?;
        let (width, height) = self.icon.size();
        place(
            self.icon.visual(),
            self.area.left + (self.area.width - width) / 2.0,
            self.area.top + (self.area.height - height) / 2.0,
        )
    }
}

struct Row {
    kind: Slider,
    area: Area,
    icon: TextVisual,
    glyph: Option<char>,
    /// Left edge and width of the track, on the page.
    track: (f32, f32),
    fill: Panel,
    thumb: Panel,
    picker: Option<Area>,
    value: u8,
}

impl Row {
    fn new(ctx: &Ctx, body: &ContainerVisual, kind: Slider, area: Area) -> Result<Self> {
        let t = &ctx.tokens;
        let children = body.Children()?;
        let radius = ctx.px(t.radius.control);
        let back = Panel::new(
            ctx.compositor,
            area.width,
            area.height,
            radius,
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        place(&back.visual, area.left, area.top)?;
        children.InsertAtTop(&back.visual)?;
        let icon = TextVisual::new(ctx.compositor)?;
        children.InsertAtTop(icon.visual())?;

        let (padding, gap) = (ctx.px(PADDING), ctx.px(t.island.gap));
        let icon_side = ctx.px(t.icon.size_media_controls);
        let picker = (kind != Slider::Brightness).then(|| {
            let side = ctx.px(PICKER);
            Area {
                left: area.left + area.width - gap - side,
                top: area.top + (area.height - side) / 2.0,
                width: side,
                height: side,
            }
        });
        let left = area.left + padding + icon_side + gap;
        let end = picker.map_or(area.left + area.width - padding, |p| p.left - gap);
        let height = ctx.px(TRACK);
        let y = area.top + ((area.height - height) / 2.0).round();
        let line = |color: Rgb, opacity: f32| -> Result<Panel> {
            let panel = Panel::new(
                ctx.compositor,
                end - left,
                height,
                height / 2.0,
                color,
                opacity,
            )?;
            place(&panel.visual, left, y)?;
            children.InsertAtTop(&panel.visual)?;
            Ok(panel)
        };
        line(t.color.track.color, t.color.track.opacity)?;
        let fill = line(t.color.ink.primary, 1.0)?;
        let side = ctx.px(THUMB);
        let thumb = Panel::new(
            ctx.compositor,
            side,
            side,
            side / 2.0,
            t.color.ink.primary,
            1.0,
        )?;
        thumb.visual.SetIsVisible(false)?;
        children.InsertAtTop(&thumb.visual)?;
        if let Some(button) = picker {
            let mut chevron = TextVisual::new(ctx.compositor)?;
            ctx.set_label(
                &mut chevron,
                &CHOOSE.to_string(),
                TypeToken::Icon,
                ctx.secondary(),
            )?;
            let (width, height) = chevron.size();
            place(
                chevron.visual(),
                button.left + (button.width - width) / 2.0,
                button.top + (button.height - height) / 2.0,
            )?;
            children.InsertAtTop(chevron.visual())?;
        }
        let mut row = Self {
            kind,
            area,
            icon,
            glyph: None,
            track: (left, end - left),
            fill,
            thumb,
            picker,
            value: 0,
        };
        row.set(ctx, 0)?;
        Ok(row)
    }

    fn set(&mut self, ctx: &Ctx, value: u8) -> Result<()> {
        self.value = value;
        let (left, width) = self.track;
        let filled = (f32::from(value) / 100.0 * width).round();
        self.fill.geometry.SetSize(v2(filled, ctx.px(TRACK)))?;
        let side = ctx.px(THUMB);
        let x = (left + filled - side / 2.0).clamp(left, left + width - side);
        let y = self.area.top + ((self.area.height - side) / 2.0).round();
        place(&self.thumb.visual, x, y)
    }

    fn glyph(&mut self, ctx: &Ctx, glyph: char) -> Result<()> {
        if self.glyph == Some(glyph) {
            return Ok(());
        }
        self.glyph = Some(glyph);
        ctx.set_label(
            &mut self.icon,
            &glyph.to_string(),
            TypeToken::IconMediaControls,
            ctx.secondary(),
        )?;
        let (_, height) = self.icon.size();
        place(
            self.icon.visual(),
            self.area.left + ctx.px(PADDING),
            self.area.top + (self.area.height - height) / 2.0,
        )
    }

    fn action(&self, value: u8) -> Action {
        match self.kind {
            Slider::Volume => Action::Volume(value),
            Slider::Brightness => Action::Brightness(value),
            Slider::Mic => Action::MicVolume(value),
        }
    }
}

pub struct Controls {
    root: ContainerVisual,
    body: ContainerVisual,
    shown: Option<Structure>,
    toggles: Vec<(Toggle, Square)>,
    rows: Vec<Row>,
    power: Vec<(Power, Square)>,
    layouts: Vec<(isize, Area, Panel, TextVisual, bool)>,
    modes: Vec<(Overlay, Square)>,
    battery: Option<(Area, TextVisual)>,
    /// The control grown over the view, its visuals and its height.
    open: Option<(Manage, Grown, f32)>,
    /// A sheet on its way out, removed before the next one.
    leaving: Option<Grown>,
    /// The slider being dragged and the value under the pointer.
    held: Option<(Slider, u8)>,
    /// The power button waiting for its second click.
    armed: Option<(Power, Instant, Panel)>,
    height: f32,
}

fn level(ctx: &Ctx, kind: Slider) -> Option<Level> {
    match kind {
        Slider::Volume => ctx.store.audio.output,
        Slider::Mic => ctx.store.audio.input,
        Slider::Brightness => ctx.store.brightness.map(|percent| Level {
            percent,
            muted: false,
        }),
    }
}

/// Whether a toggle is on; `None` where the machine has no such thing.
fn state(ctx: &Ctx, toggle: Toggle) -> Option<bool> {
    match toggle {
        Toggle::Wifi => ctx.store.wifi_radio,
        Toggle::Bluetooth => ctx.store.bluetooth.as_ref().and_then(|b| b.radio_on),
        Toggle::Dnd => ctx.store.dnd,
        Toggle::MicMute => ctx.store.audio.input.map(|input| input.muted),
    }
}

fn glyph_of(toggle: Toggle, on: bool) -> char {
    match toggle {
        Toggle::Wifi => WIFI,
        Toggle::Bluetooth => BLUETOOTH,
        Toggle::Dnd => DND,
        Toggle::MicMute => hud::microphone(Level {
            percent: 100,
            muted: on,
        }),
    }
}

/// The Windows settings behind a toggle, for a right click.
fn settings_of(toggle: Toggle) -> &'static str {
    match toggle {
        Toggle::Wifi => "ms-settings:network-wifi",
        Toggle::Bluetooth => "ms-settings:bluetooth",
        Toggle::Dnd => "ms-settings:notifications",
        Toggle::MicMute => "ms-settings:sound",
    }
}

impl Controls {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let body = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        root.Children()?.InsertAtTop(&body)?;
        let mut page = Self {
            root,
            body,
            shown: None,
            toggles: Vec::new(),
            rows: Vec::new(),
            power: Vec::new(),
            layouts: Vec::new(),
            modes: Vec::new(),
            battery: None,
            open: None,
            leaving: None,
            held: None,
            armed: None,
            height: size.min_height,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn structure(&self, ctx: &Ctx) -> Structure {
        let config = &ctx.config.widgets.controls;
        let toggles = parse(&config.toggles, Toggle::from_name)
            .into_iter()
            .filter(|&toggle| state(ctx, toggle).is_some())
            .collect();
        let sliders: Vec<Slider> = parse(&config.sliders, Slider::from_name)
            .into_iter()
            .filter(|&kind| level(ctx, kind).is_some())
            .collect();
        let layouts = ctx
            .store
            .language
            .as_ref()
            .filter(|language| language.layouts.len() > 1)
            .map(|language| {
                language
                    .layouts
                    .iter()
                    .map(|layout| (layout.handle, layout.code.clone()))
                    .collect()
            })
            .unwrap_or_default();
        Structure {
            toggles,
            sliders,
            power: parse(&config.power, Power::from_name),
            layouts,
            battery: ctx.store.battery.is_some(),
            modes: ctx.store.overlay.is_some(),
        }
    }

    fn build(&mut self, ctx: &Ctx, wanted: &Structure) -> Result<()> {
        self.body.Children()?.RemoveAll()?;
        self.toggles.clear();
        self.rows.clear();
        self.power.clear();
        self.layouts.clear();
        self.modes.clear();
        self.battery = None;
        self.armed = None;

        let t = &ctx.tokens;
        let (padding, gap) = (ctx.px(t.island.padding), ctx.px(t.island.gap));
        let inner = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let columns = |count: usize, index: usize, top: f32, height: f32| {
            let width = ((inner - (count - 1) as f32 * gap) / count as f32).floor();
            Area {
                left: padding + index as f32 * (width + gap),
                top,
                width,
                height,
            }
        };
        let mut top = padding;

        if !wanted.toggles.is_empty() {
            let height = ctx.px(TOGGLE);
            for (index, &toggle) in wanted.toggles.iter().enumerate() {
                let area = columns(wanted.toggles.len(), index, top, height);
                self.toggles
                    .push((toggle, Square::card(ctx, &self.body, area)?));
            }
            top += height + gap;
        }

        let (row, between) = (ctx.px(SLIDER), ctx.px(SLIDER_GAP));
        let full = |top: f32, height: f32| Area {
            left: padding,
            top,
            width: inner,
            height,
        };
        for &kind in &wanted.sliders {
            self.rows
                .push(Row::new(ctx, &self.body, kind, full(top, row))?);
            top += row + between;
        }
        if !wanted.sliders.is_empty() {
            top += gap - between;
        }
        if !wanted.power.is_empty() {
            let height = ctx.px(POWER);
            for (index, &power) in wanted.power.iter().enumerate() {
                let area = columns(wanted.power.len(), index, top, height);
                self.power
                    .push((power, Square::new(ctx, &self.body, area)?));
            }
            top += height + gap;
        }
        top = self.bottom(ctx, wanted, top)?;

        // The last gap holds the indicator, which has one more below it.
        let height = (top + ctx.px(t.indicator.dot) + gap) / ctx.scale;
        self.height = height;
        Ok(())
    }

    /// Grows a control out of the part of the page at `from`.
    fn grow(&mut self, ctx: &Ctx, kind: Kind, from: Rect) -> Result<()> {
        if let Some(old) = self.leaving.take() {
            self.root.Children()?.Remove(&old.root)?;
        }
        let manage = Manage::new(kind);
        let sheet = manage.sheet(ctx);
        let grown = Grown::new(ctx, from, &sheet)?;
        self.root.Children()?.InsertAtTop(&grown.root)?;
        anim::ease(
            &self.body,
            "Opacity",
            None,
            0.0,
            0,
            ctx.tokens.motion.content.out_ms,
        )?;
        self.open = Some((manage, grown, sheet::height(ctx, &sheet)));
        Ok(())
    }

    /// Springs the grown control back into its tile.
    fn shrink(&mut self, ctx: &Ctx) -> Result<()> {
        let Some((_, mut grown, _)) = self.open.take() else {
            return Ok(());
        };
        grown.leave(ctx)?;
        self.leaving = Some(grown);
        let content = &ctx.tokens.motion.content;
        anim::ease(
            &self.body,
            "Opacity",
            None,
            1.0,
            content.out_ms,
            content.in_ms,
        )
    }

    /// Does what a click or a key on the grown control asked for.
    fn follow(&mut self, ctx: &Ctx, outcome: Outcome) -> Option<Action> {
        let result = match outcome {
            Outcome::Nothing => return Some(Action::Handled),
            Outcome::Redraw => return Some(Action::Redraw),
            Outcome::Do(action) => return Some(action),
            Outcome::Close => (self.shrink(ctx), Action::Redraw),
            Outcome::DoAndClose(action) => (self.shrink(ctx), action),
        };
        if let Err(err) = result.0 {
            log::warn!("controls: {err}");
        }
        Some(result.1)
    }

    /// Layouts and battery on the left, the power mode on the right.
    fn bottom(&mut self, ctx: &Ctx, wanted: &Structure, top: f32) -> Result<f32> {
        if wanted.layouts.is_empty() && !wanted.battery && !wanted.modes {
            return Ok(top);
        }
        let t = &ctx.tokens;
        let (padding, gap) = (ctx.px(t.island.padding), ctx.px(t.island.gap));
        let height = ctx.px(BOTTOM);
        let mut left = padding;
        let chip = ctx.px(CHIP);
        for (handle, code) in &wanted.layouts {
            let area = Area {
                left,
                top,
                width: chip,
                height,
            };
            let back = Panel::new(
                ctx.compositor,
                chip,
                height,
                ctx.px(t.radius.control),
                t.color.tile.color,
                t.color.tile.opacity,
            )?;
            place(&back.visual, left, top)?;
            let text = ctx.label(code, TypeToken::Compact, ctx.primary(), None)?;
            place(
                text.visual(),
                left + (chip - text.size().0) / 2.0,
                top + (height - text.size().1) / 2.0,
            )?;
            self.body.Children()?.InsertAtTop(&back.visual)?;
            self.body.Children()?.InsertAtTop(text.visual())?;
            self.layouts.push((*handle, area, back, text, false));
            left += chip + ctx.px(t.space[0]);
        }
        if !wanted.layouts.is_empty() {
            left += gap;
        }
        if wanted.battery {
            let text = TextVisual::new(ctx.compositor)?;
            self.body.Children()?.InsertAtTop(text.visual())?;
            self.battery = Some((
                Area {
                    left,
                    top,
                    width: 0.0,
                    height,
                },
                text,
            ));
        }
        if wanted.modes {
            let width = ctx.px(SEGMENT);
            let between = ctx.px(t.space[0]);
            let end = ctx.px(t.size.expanded.width) - padding;
            let first = end - 3.0 * width - 2.0 * between;
            let modes = [Overlay::Efficiency, Overlay::Balanced, Overlay::Performance];
            for (index, mode) in modes.into_iter().enumerate() {
                let area = Area {
                    left: first + index as f32 * (width + between),
                    top,
                    width,
                    height,
                };
                self.modes.push((mode, Square::new(ctx, &self.body, area)?));
            }
        }
        Ok(top + height + gap)
    }

    /// Brings every value up to date.
    fn fill(&mut self, ctx: &Ctx) -> Result<()> {
        for (toggle, square) in &mut self.toggles {
            let on = state(ctx, *toggle).unwrap_or(false);
            square.show(ctx, glyph_of(*toggle, on), on, TypeToken::IconToggle)?;
        }
        for row in &mut self.rows {
            let Some(level) = level(ctx, row.kind) else {
                continue;
            };
            row.glyph(
                ctx,
                match row.kind {
                    Slider::Volume => hud::volume(level),
                    Slider::Mic => hud::microphone(level),
                    Slider::Brightness => hud::BRIGHTNESS,
                },
            )?;
            // A dragged slider follows the pointer, not the echo of it.
            let value = match self.held {
                Some((kind, value)) if kind == row.kind => value,
                _ => level.percent,
            };
            row.set(ctx, value)?;
        }
        for (power, square) in &mut self.power {
            let glyph = match power {
                Power::Lock => LOCK,
                Power::Sleep => SLEEP,
                Power::Restart => RESTART,
                Power::Shutdown => SHUTDOWN,
            };
            square.show(ctx, glyph, false, TypeToken::IconToggle)?;
        }
        for (mode, square) in &mut self.modes {
            let glyph = match mode {
                Overlay::Efficiency => EFFICIENCY,
                Overlay::Balanced => BALANCED,
                Overlay::Performance => PERFORMANCE,
            };
            let on = ctx.store.overlay == Some(*mode);
            square.show(ctx, glyph, on, TypeToken::IconMediaControls)?;
        }
        let current = ctx.store.language.as_ref().map(|language| language.current);
        for (handle, _, back, _, lit) in &mut self.layouts {
            let on = current == Some(*handle);
            if on != *lit {
                *lit = on;
                let color = &ctx.tokens.color;
                if on {
                    back.set_color(ctx.accent, color.accent_tile_opacity)?;
                } else {
                    back.set_color(color.tile.color, color.tile.opacity)?;
                }
            }
        }
        if let (Some((area, text)), Some(battery)) = (&mut self.battery, &ctx.store.battery) {
            ctx.set_label(
                text,
                &battery_line(battery),
                TypeToken::Caption,
                ctx.secondary(),
            )?;
            place(
                text.visual(),
                area.left,
                area.top + (area.height - text.size().1) / 2.0,
            )?;
        }
        Ok(())
    }

    fn open_kind(&mut self, ctx: &Ctx, kind: Kind, area: Area) -> Option<Action> {
        let from = (area.left, area.top, area.width, area.height);
        if let Err(err) = self.grow(ctx, kind, from) {
            log::warn!("controls: {err}");
        }
        let opened = self.open.as_ref().and_then(|(manage, ..)| manage.opened());
        Some(opened.unwrap_or(Action::Redraw))
    }

    /// Runs a power button, or arms it and waits for a second click.
    fn power_click(&mut self, ctx: &Ctx, power: Power, area: Area) -> Option<Action> {
        if !power.confirms() {
            return Some(Action::Power(power));
        }
        let armed = self.armed.take();
        if let Some((_, since, panel)) = &armed {
            if let Err(err) = self
                .body
                .Children()
                .and_then(|children| children.Remove(&panel.visual))
            {
                log::warn!("controls: {err}");
            }
            let waited = since.elapsed().as_millis() as u64;
            if armed.as_ref().is_some_and(|(was, ..)| *was == power) && confirmed(Some(0), waited) {
                return Some(Action::Power(power));
            }
        }
        match self.arm(ctx, area) {
            Ok(panel) => self.armed = Some((power, Instant::now(), panel)),
            Err(err) => log::warn!("controls: {err}"),
        }
        Some(Action::Redraw)
    }

    /// A red wash over the button, which fades by itself when the wait is over.
    fn arm(&self, ctx: &Ctx, area: Area) -> Result<Panel> {
        let panel = Panel::new(
            ctx.compositor,
            area.width,
            area.height,
            ctx.px(ctx.tokens.radius.control),
            ctx.tokens.color.state.crit,
            ARMED_OPACITY,
        )?;
        place(&panel.visual, area.left, area.top)?;
        self.body.Children()?.InsertAtTop(&panel.visual)?;
        let fade = ctx.tokens.motion.duration.base;
        anim::ease(
            &panel.visual,
            "Opacity",
            Some(1.0),
            0.0,
            CONFIRM_MS.saturating_sub(fade),
            fade,
        )?;
        Ok(panel)
    }
}

impl Page for Controls {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, _ctx: &Ctx) -> f32 {
        self.open
            .as_ref()
            .map_or(self.height, |(_, _, height)| height.max(self.height))
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let wanted = self.structure(ctx);
        if self.shown.as_ref() != Some(&wanted) {
            self.build(ctx, &wanted)?;
            self.shown = Some(wanted);
        }
        self.fill(ctx)?;
        if let Some((manage, grown, height)) = &mut self.open {
            let sheet = manage.sheet(ctx);
            *height = sheet::height(ctx, &sheet);
            grown.show(ctx, &sheet)?;
        }
        Ok(())
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        // A grown control has the whole view.
        if let Some((manage, grown, _)) = &mut self.open {
            if button != Button::Left {
                return Some(Action::Handled);
            }
            let outcome = grown
                .hit(ctx, x, y)
                .map_or(Outcome::Nothing, |hit| manage.click(ctx, hit));
            return self.follow(ctx, outcome);
        }
        if let Some((toggle, square)) = self
            .toggles
            .iter()
            .find(|(_, square)| square.area.holds(x, y))
        {
            // As in Windows: the round button switches, and the rest of a
            // radio's card grows into its list. The others have nothing to
            // open, so their whole card switches.
            let (toggle, area) = (*toggle, square.area);
            let on_button = square.on_button(ctx, x, y);
            let kind = match toggle {
                Toggle::Wifi => Some(Kind::Wifi),
                Toggle::Bluetooth => Some(Kind::Bluetooth),
                Toggle::Dnd | Toggle::MicMute => None,
            };
            let switch = match toggle {
                Toggle::Wifi => Action::ToggleWifi,
                Toggle::Bluetooth => Action::ToggleBluetooth,
                Toggle::Dnd => Action::ToggleDnd,
                Toggle::MicMute => Action::ToggleMicMute,
            };
            return match (button, kind) {
                (Button::Left, Some(kind)) if !on_button => self.open_kind(ctx, kind, area),
                (Button::Left, _) | (Button::Right, Some(_)) => Some(switch),
                (Button::Right, None) | (Button::Middle, _) => {
                    Some(Action::Open(settings_of(toggle).to_owned()))
                }
            };
        }
        if button != Button::Left {
            return None;
        }
        let opens = self
            .rows
            .iter()
            .find(|row| row.picker.is_some_and(|area| area.holds(x, y)))
            .map(|row| (row.kind, row.area));
        if let Some((kind, area)) = opens {
            return self.open_kind(ctx, Kind::Devices(kind), area);
        }
        if let Some((power, area)) = self
            .power
            .iter()
            .find(|(_, square)| square.area.holds(x, y))
            .map(|(power, square)| (*power, square.area))
        {
            return self.power_click(ctx, power, area);
        }
        if let Some((mode, _)) = self
            .modes
            .iter()
            .find(|(_, square)| square.area.holds(x, y))
        {
            return Some(Action::PowerMode(*mode));
        }
        self.layouts
            .iter()
            .find(|(_, area, ..)| area.holds(x, y))
            .map(|(handle, ..)| Action::Layout(*handle))
    }

    fn wheel(&mut self, ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<Action> {
        // Under a grown control the wheel only scrolls it.
        if let Some((_, grown, _)) = &mut self.open {
            grown.wheel(ctx, delta);
            return Some(Action::Handled);
        }
        let row = self.rows.iter_mut().find(|row| row.area.holds(x, y))?;
        let value = wheeled(row.value, delta);
        if let Err(err) = row.set(ctx, value) {
            log::warn!("controls: {err}");
        }
        Some(row.action(value))
    }

    fn typing(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|(manage, ..)| manage.typing())
    }

    fn key(&mut self, ctx: &Ctx, key: char) -> Option<Action> {
        let outcome = self.open.as_mut()?.0.key(key);
        self.follow(ctx, outcome)
    }

    fn press(&mut self, ctx: &Ctx, x: f32, y: f32) -> Option<Action> {
        if self.open.is_some() {
            return None;
        }
        let row = self.rows.iter_mut().find(|row| {
            row.area.holds(x, y)
                // The icon and the list button are not the track.
                && x >= row.track.0 - ctx.px(THUMB)
                && x < row.track.0 + row.track.1 + ctx.px(THUMB)
        })?;
        let value = value_at(x, row.track.0, row.track.1);
        self.held = Some((row.kind, value));
        if let Err(err) = row.set(ctx, value) {
            log::warn!("controls: {err}");
        }
        Some(row.action(value))
    }

    fn drag(&mut self, ctx: &Ctx, x: f32) -> Option<Action> {
        let (kind, before) = self.held?;
        let row = self.rows.iter_mut().find(|row| row.kind == kind)?;
        let value = value_at(x, row.track.0, row.track.1);
        if value == before {
            return None;
        }
        self.held = Some((kind, value));
        if let Err(err) = row.set(ctx, value) {
            log::warn!("controls: {err}");
        }
        Some(row.action(value))
    }

    fn release(&mut self) {
        self.held = None;
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        if let Some((_, grown, _)) = &self.open {
            grown.hover_at(at);
            return;
        }
        for row in &self.rows {
            let over = self.held.is_some_and(|(kind, _)| kind == row.kind)
                || at.is_some_and(|(x, y)| row.area.holds(x, y));
            if let Err(err) = row.thumb.visual.SetIsVisible(over) {
                log::warn!("controls: {err}");
            }
        }
    }

    fn rest(&mut self) {
        // Gone at once: nobody sees it leave.
        let sheets = [
            self.open.take().map(|(_, grown, _)| grown),
            self.leaving.take(),
        ];
        for grown in sheets.into_iter().flatten() {
            let removed = self
                .root
                .Children()
                .and_then(|children| children.Remove(&grown.root))
                .and_then(|()| anim::stop(&self.body, "Opacity"))
                .and_then(|()| self.body.SetOpacity(1.0));
            if let Err(err) = removed {
                log::warn!("controls: {err}");
            }
        }
        self.held = None;
        if let Some((.., panel)) = self.armed.take()
            && let Err(err) = self
                .body
                .Children()
                .and_then(|children| children.Remove(&panel.visual))
        {
            log::warn!("controls: {err}");
        }
    }

    fn tiles(&self) -> Vec<Visual> {
        let squares = self
            .toggles
            .iter()
            .map(|(_, square)| square)
            .chain(self.power.iter().map(|(_, square)| square));
        squares
            .filter_map(|square| square.root.cast().ok())
            .collect()
    }
}
