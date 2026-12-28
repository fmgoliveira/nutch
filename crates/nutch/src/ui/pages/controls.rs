//! The Controls view: a card each for Wi-Fi, a wired connection while there is
//! one, and Bluetooth, small cards for the other switches and the tray beside the power mode, the sliders together,
//! and a footer with the power buttons, the keyboard layouts and the battery.
//! Only what the machine has is shown.

use std::time::Instant;

use nutch_core::action::Action;
use nutch_core::controls::{CONFIRM_MS, Overlay, Power, Slider, Toggle, confirmed, parse, wheeled};
use nutch_core::hit::Button;
use nutch_core::network::{Link, Network};
use nutch_core::power;
use nutch_core::store::Level;
use nutch_core::text::TypeToken;
use nutch_core::tokens::Rgb;
use nutch_render::anim;
use nutch_render::draw::Panel;
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use super::detail::Rect;
use super::manage::{Kind, Manage, Outcome, watches_apps};
use super::sheet::{self, Grown};
use crate::hud;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, place, slider};

/// `docs/DESIGN.md#expanded-views`: the heights of the rows.
const CARD: f32 = 60.0;
const SMALL: f32 = 44.0;
const SLIDER: f32 = 38.0;
const FOOTER: f32 = 36.0;
/// The round button inside a card.
const ROUND: f32 = 36.0;
/// Space between a card's edge and what is in it.
const INSET: f32 = 12.0;
/// The button at a slider's end that opens its device list.
const PICKER: f32 = 28.0;
const CHIP: f32 = 36.0;
/// How strongly an armed power button turns red.
const ARMED_OPACITY: f32 = 0.45;

const WIFI: char = '\u{E701}';
const BLUETOOTH: char = '\u{E702}';
const ETHERNET: char = '\u{E839}';
/// Windows' own page of the wired connection.
const ETHERNET_SETTINGS: &str = "ms-settings:network-ethernet";
const DND: char = '\u{E7ED}';
const BELL: char = '\u{EA8F}';
/// A coffee cup.
const CAFFEINE: char = '\u{EC32}';
const TRAY: char = '\u{E8A9}';
const LOCK: char = '\u{E72E}';
const SLEEP: char = '\u{E708}';
const RESTART: char = '\u{E777}';
const SHUTDOWN: char = '\u{E7E8}';
const EFFICIENCY: char = '\u{E8BE}';
const BALANCED: char = '\u{EC49}';
const PERFORMANCE: char = '\u{EC4A}';
const CHOOSE: char = '\u{E76C}';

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

    fn rect(&self) -> Rect {
        (self.left, self.top, self.width, self.height)
    }
}

/// What there is to show. The page is rebuilt when it changes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Structure {
    toggles: Vec<Toggle>,
    /// The connection is wired, and Wi-Fi is among the switches asked for.
    ethernet: bool,
    sliders: Vec<Slider>,
    power: Vec<Power>,
    layouts: Vec<(isize, String)>,
    battery: bool,
    modes: bool,
}

/// A filled rounded rectangle on the body.
fn panel(
    ctx: &Ctx,
    parent: &ContainerVisual,
    area: Area,
    radius: f32,
    color: (Rgb, f32),
) -> Result<Panel> {
    let panel = Panel::surface(
        ctx.compositor,
        area.width,
        area.height,
        radius,
        color.0,
        color.1,
    )?;
    place(&panel.visual, area.left, area.top)?;
    parent.Children()?.InsertAtTop(&panel.visual)?;
    Ok(panel)
}

fn tile_color(ctx: &Ctx) -> (Rgb, f32) {
    let tile = &ctx.tokens.color.tile;
    (tile.color, tile.opacity)
}

/// The icon color on a solid accent: dark on a light one, as Windows draws it.
fn on_accent(ctx: &Ctx) -> (Rgb, f32) {
    let (r, g, b) = ctx.accent.channels();
    // One of the ink and the glass is dark and the other light, in any theme.
    let (ink, glass) = (ctx.tokens.color.ink.primary, ctx.tokens.color.glass.tint);
    let (dark, light) = if ink.lightness() < glass.lightness() {
        (ink, glass)
    } else {
        (glass, ink)
    };
    if 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 150.0 {
        (dark, 1.0)
    } else {
        (light, 1.0)
    }
}

/// Centers `visual` in `area`.
fn middle(visual: &TextVisual, area: Area) -> Result<()> {
    let (width, height) = visual.size();
    place(
        visual.visual(),
        area.left + (area.width - width) / 2.0,
        area.top + (area.height - height) / 2.0,
    )
}

/// What a wide card is about.
#[derive(Clone, Copy, PartialEq)]
enum About {
    /// Wi-Fi or Bluetooth.
    Radio(Toggle),
    Ethernet,
}

/// The Wi-Fi, wired or Bluetooth card: a round switch, what it is connected
/// to, and a way in. A wired connection has nothing to switch.
struct Card {
    about: About,
    root: ContainerVisual,
    area: Area,
    button: Panel,
    button_area: Area,
    icon: TextVisual,
    title: TextVisual,
    caption: TextVisual,
}

impl Card {
    fn new(ctx: &Ctx, body: &ContainerVisual, about: About, area: Area) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        body.Children()?.InsertAtTop(&root)?;
        let radius = ctx.px(ctx.tokens.radius.island_max - ctx.tokens.island.padding);
        panel(ctx, &root, area, radius, tile_color(ctx))?;
        let side = ctx.px(ROUND);
        let button_area = Area {
            left: area.left + ctx.px(INSET),
            top: area.top + ((area.height - side) / 2.0).round(),
            width: side,
            height: side,
        };
        let track = ctx.tokens.color.track;
        let button = panel(
            ctx,
            &root,
            button_area,
            side / 2.0,
            (track.color, track.opacity),
        )?;
        let icon = TextVisual::new(ctx.compositor)?;
        let title = TextVisual::new(ctx.compositor)?;
        let caption = TextVisual::new(ctx.compositor)?;
        let children = root.Children()?;
        children.InsertAtTop(icon.visual())?;
        children.InsertAtTop(title.visual())?;
        children.InsertAtTop(caption.visual())?;
        let chevron = ctx.label(&CHOOSE.to_string(), TypeToken::Icon, ctx.secondary(), None)?;
        let end = Area {
            left: area.left + area.width - ctx.px(INSET) - chevron.size().0,
            top: area.top,
            width: chevron.size().0,
            height: area.height,
        };
        middle(&chevron, end)?;
        children.InsertAtTop(chevron.visual())?;
        Ok(Self {
            about,
            root,
            area,
            button,
            button_area,
            icon,
            title,
            caption,
        })
    }

    fn show(&mut self, ctx: &Ctx) -> Result<()> {
        let (on, (glyph, title, caption)) = match self.about {
            About::Radio(toggle) => {
                let on = state(ctx, toggle).unwrap_or(false);
                (on, describe(ctx, toggle, on))
            }
            About::Ethernet => (
                true,
                (ETHERNET, "Ethernet".to_owned(), "Connected".to_owned()),
            ),
        };
        let ink = if on { on_accent(ctx) } else { ctx.primary() };
        if on {
            self.button.fill_with(&ctx.accents.solid)?;
        } else {
            let track = ctx.tokens.color.track;
            self.button.set_color(track.color, track.opacity)?;
        }
        ctx.set_label(
            &mut self.icon,
            &glyph.to_string(),
            TypeToken::IconMediaControls,
            ink,
        )?;
        middle(&self.icon, self.button_area)?;
        let gap = ctx.px(ctx.tokens.island.gap);
        let x = self.button_area.left + self.button_area.width + gap;
        let end = self.area.left + self.area.width - ctx.px(INSET) - ctx.px(ctx.tokens.icon.size);
        let room = Some((end - x - gap).max(0.0) as u32);
        self.title.set_max_width(room);
        self.caption.set_max_width(room);
        ctx.set_label(&mut self.title, &title, TypeToken::Body, ctx.primary())?;
        ctx.set_label(
            &mut self.caption,
            &caption,
            TypeToken::Caption,
            ctx.secondary(),
        )?;
        let (top, below) = (self.title.size().1, self.caption.size().1);
        let y = self.area.top + ((self.area.height - top - below) / 2.0).round();
        place(self.title.visual(), x, y)?;
        place(self.caption.visual(), x, y + top)
    }
}

/// The icon, name and state line of a radio's card.
fn describe(ctx: &Ctx, toggle: Toggle, on: bool) -> (char, String, String) {
    let off = || "Off".to_owned();
    if toggle == Toggle::Wifi {
        let network = ctx.store.network.as_ref();
        // Joined, whether or not the traffic goes over it.
        let joined = |network: &&Network| network.link == Link::Wifi || !network.ssid.is_empty();
        return match network.filter(joined) {
            Some(network) if on => {
                let name = if network.ssid.is_empty() {
                    "Wi-Fi".to_owned()
                } else {
                    network.ssid.clone()
                };
                let wireless = Network {
                    link: Link::Wifi,
                    ..network.clone()
                };
                (
                    nutch_core::network::glyph(&wireless),
                    name,
                    "Connected".to_owned(),
                )
            }
            _ => (
                WIFI,
                "Wi-Fi".to_owned(),
                if on {
                    "Not connected".to_owned()
                } else {
                    off()
                },
            ),
        };
    }
    let devices = ctx
        .store
        .bluetooth
        .as_ref()
        .map_or(&[][..], |bluetooth| &bluetooth.devices);
    match devices {
        [] => (
            BLUETOOTH,
            "Bluetooth".to_owned(),
            if on {
                "Not connected".to_owned()
            } else {
                off()
            },
        ),
        [device] => (
            BLUETOOTH,
            device.name.clone(),
            match device.battery {
                Some(percent) => format!("Connected \u{b7} {percent}%"),
                None => "Connected".to_owned(),
            },
        ),
        many => (
            BLUETOOTH,
            format!("{} devices", many.len()),
            many.iter()
                .map(|device| device.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        ),
    }
}

/// A tile with one icon in its middle: a small switch, a power button, a power
/// mode or the tray.
struct Square {
    /// Holds the two below, so that they come in together.
    root: ContainerVisual,
    area: Area,
    back: Panel,
    icon: TextVisual,
    /// Without a tile of its own until it is lit.
    bare: bool,
    /// The glyph and whether it is lit, as drawn.
    shown: Option<(char, bool)>,
}

impl Square {
    fn new(ctx: &Ctx, body: &ContainerVisual, area: Area, bare: bool) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        body.Children()?.InsertAtTop(&root)?;
        let (color, opacity) = tile_color(ctx);
        let back = panel(
            ctx,
            &root,
            area,
            ctx.px(ctx.tokens.radius.control),
            (color, if bare { 0.0 } else { opacity }),
        )?;
        let icon = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        Ok(Self {
            root,
            area,
            back,
            icon,
            bare,
            shown: None,
        })
    }

    fn show(&mut self, ctx: &Ctx, glyph: char, on: bool) -> Result<()> {
        if self.shown == Some((glyph, on)) {
            return Ok(());
        }
        self.shown = Some((glyph, on));
        if on {
            self.back.fill_with(&ctx.accents.solid)?;
        } else {
            let (color, opacity) = tile_color(ctx);
            self.back
                .set_color(color, if self.bare { 0.0 } else { opacity })?;
        }
        let ink = if on { on_accent(ctx) } else { ctx.primary() };
        ctx.set_label(
            &mut self.icon,
            &glyph.to_string(),
            TypeToken::IconMediaControls,
            ink,
        )?;
        middle(&self.icon, self.area)
    }
}

struct Row {
    kind: Slider,
    /// The device name of this island's monitor, which brightness is for.
    device: String,
    area: Area,
    icon: TextVisual,
    glyph: Option<char>,
    slider: slider::Slider,
    picker: Option<Area>,
    value: u8,
}

impl Row {
    fn new(ctx: &Ctx, body: &ContainerVisual, kind: Slider, area: Area) -> Result<Self> {
        let t = &ctx.tokens;
        let children = body.Children()?;
        let icon = TextVisual::new(ctx.compositor)?;
        children.InsertAtTop(icon.visual())?;

        let (inset, gap) = (ctx.px(INSET), ctx.px(t.island.gap));
        let icon_side = ctx.px(t.icon.size_media_controls);
        let side = ctx.px(PICKER);
        let button = Area {
            left: area.left + area.width - ctx.px(t.space[1]) - side,
            top: area.top + (area.height - side) / 2.0,
            width: side,
            height: side,
        };
        let picker = (kind != Slider::Brightness).then_some(button);
        let left = area.left + inset + icon_side + gap;
        // Every track ends at the same place, with or without a button.
        let end = button.left - ctx.px(t.space[1]);
        let line = area.top + (area.height / 2.0).round();
        let slider = slider::Slider::new(ctx, body, left, line, end - left)?;
        if let Some(button) = picker {
            let chevron = ctx.label(&CHOOSE.to_string(), TypeToken::Icon, ctx.secondary(), None)?;
            middle(&chevron, button)?;
            children.InsertAtTop(chevron.visual())?;
        }
        let mut row = Self {
            kind,
            device: ctx.device.to_owned(),
            area,
            icon,
            glyph: None,
            slider,
            picker,
            value: 0,
        };
        row.set(ctx, 0)?;
        Ok(row)
    }

    fn set(&mut self, ctx: &Ctx, value: u8) -> Result<()> {
        self.value = value;
        self.slider.set(ctx, value)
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
            self.area.left + ctx.px(INSET),
            self.area.top + (self.area.height - height) / 2.0,
        )
    }

    fn action(&self, value: u8) -> Action {
        match self.kind {
            Slider::Volume => Action::Volume(value),
            Slider::Brightness => Action::Brightness(self.device.clone(), value),
            Slider::Mic => Action::MicVolume(value),
        }
    }
}

pub struct Controls {
    root: ContainerVisual,
    body: ContainerVisual,
    shown: Option<Structure>,
    cards: Vec<Card>,
    switches: Vec<(Toggle, Square)>,
    tray: Option<Square>,
    rows: Vec<Row>,
    power: Vec<(Power, Square)>,
    /// Each chip, its code, and its left edge as built against the page's
    /// edge, before it moved over for the battery.
    layouts: Vec<(isize, Square, TextVisual, f32)>,
    modes: Vec<(Overlay, Square)>,
    /// The right end of the footer, and what stands there.
    battery: Option<(Area, TextVisual, TextVisual)>,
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
        Slider::Brightness => ctx.store.brightness_of(ctx.device).map(|percent| Level {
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
        Toggle::Caffeine => Some(ctx.store.caffeine),
    }
}

fn is_radio(toggle: Toggle) -> bool {
    matches!(toggle, Toggle::Wifi | Toggle::Bluetooth)
}

/// The Windows settings behind a toggle, for a right or middle click.
fn settings_of(toggle: Toggle) -> &'static str {
    match toggle {
        Toggle::Wifi => "ms-settings:network-wifi",
        Toggle::Bluetooth => "ms-settings:bluetooth",
        Toggle::Dnd => "ms-settings:notifications",
        Toggle::MicMute => "ms-settings:sound",
        Toggle::Caffeine => "ms-settings:powersleep",
    }
}

/// `count` areas side by side in a span, a gap apart.
fn columns(left: f32, width: f32, gap: f32, count: usize, top: f32, height: f32) -> Vec<Area> {
    let each = ((width - (count.max(1) - 1) as f32 * gap) / count.max(1) as f32).floor();
    (0..count)
        .map(|index| Area {
            left: left + index as f32 * (each + gap),
            top,
            width: each,
            height,
        })
        .collect()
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
            cards: Vec::new(),
            switches: Vec::new(),
            tray: None,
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
        let wired = ctx
            .store
            .network
            .as_ref()
            .is_some_and(|network| network.link == Link::Ethernet);
        // A machine without Wi-Fi still has its wire.
        let ethernet = wired && config.toggles.iter().any(|name| name == "wifi");
        Structure {
            toggles,
            ethernet,
            sliders,
            power: parse(&config.power, Power::from_name),
            layouts,
            battery: ctx.store.battery.is_some(),
            modes: ctx.store.overlay.is_some(),
        }
    }

    fn build(&mut self, ctx: &Ctx, wanted: &Structure) -> Result<()> {
        self.body.Children()?.RemoveAll()?;
        self.cards.clear();
        self.switches.clear();
        self.tray = None;
        self.rows.clear();
        self.power.clear();
        self.layouts.clear();
        self.modes.clear();
        self.battery = None;
        self.armed = None;

        let t = &ctx.tokens;
        let (padding, gap) = (ctx.px(t.island.padding), ctx.px(t.island.gap));
        let inner = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let mut top = padding;

        // Wi-Fi, the wire and Bluetooth.
        let mut cards: Vec<About> = wanted
            .toggles
            .iter()
            .copied()
            .filter(|&toggle| is_radio(toggle))
            .map(About::Radio)
            .collect();
        if wanted.ethernet {
            let wifi = About::Radio(Toggle::Wifi);
            let after = cards.iter().position(|&card| card == wifi);
            cards.insert(after.map_or(0, |index| index + 1), About::Ethernet);
        }
        if !cards.is_empty() {
            let height = ctx.px(CARD);
            let areas = columns(padding, inner, gap, cards.len(), top, height);
            for (about, area) in cards.into_iter().zip(areas) {
                self.cards.push(Card::new(ctx, &self.body, about, area)?);
            }
            top += height + gap;
        }

        // The other switches and the tray, beside the power mode.
        let height = ctx.px(SMALL);
        let half = ((inner - gap) / 2.0).floor();
        let others: Vec<Toggle> = wanted
            .toggles
            .iter()
            .copied()
            .filter(|&toggle| !is_radio(toggle))
            .collect();
        let span = if wanted.modes { half } else { inner };
        let areas = columns(padding, span, gap, others.len() + 1, top, height);
        for (index, area) in areas.into_iter().enumerate() {
            let square = Square::new(ctx, &self.body, area, false)?;
            match others.get(index) {
                Some(&toggle) => self.switches.push((toggle, square)),
                None => self.tray = Some(square),
            }
        }
        if wanted.modes {
            let card = Area {
                left: padding + half + gap,
                top,
                width: inner - half - gap,
                height,
            };
            panel(
                ctx,
                &self.body,
                card,
                ctx.px(t.radius.control),
                tile_color(ctx),
            )?;
            let edge = ctx.px(t.space[0]);
            let areas = columns(
                card.left + edge,
                card.width - 2.0 * edge,
                edge,
                3,
                top + edge,
                height - 2.0 * edge,
            );
            let modes = [Overlay::Efficiency, Overlay::Balanced, Overlay::Performance];
            for (mode, area) in modes.into_iter().zip(areas) {
                self.modes
                    .push((mode, Square::new(ctx, &self.body, area, true)?));
            }
        }
        top += height + gap;

        // The sliders share one card.
        if !wanted.sliders.is_empty() {
            let (row, edge) = (ctx.px(SLIDER), ctx.px(t.space[0]));
            let card = Area {
                left: padding,
                top,
                width: inner,
                height: wanted.sliders.len() as f32 * row + 2.0 * edge,
            };
            panel(ctx, &self.body, card, radius, tile_color(ctx))?;
            for (index, &kind) in wanted.sliders.iter().enumerate() {
                let area = Area {
                    top: top + edge + index as f32 * row,
                    height: row,
                    ..card
                };
                self.rows.push(Row::new(ctx, &self.body, kind, area)?);
            }
            top += card.height + gap;
        }

        top = self.footer(ctx, wanted, top)?;

        // The last gap holds the indicator, which has one more below it.
        self.height = (top + ctx.px(t.indicator.dot) + gap) / ctx.scale;
        Ok(())
    }

    /// Power buttons at the left; the layouts and then the battery together
    /// at the right.
    fn footer(&mut self, ctx: &Ctx, wanted: &Structure, top: f32) -> Result<f32> {
        if wanted.power.is_empty() && wanted.layouts.is_empty() && !wanted.battery {
            return Ok(top);
        }
        let t = &ctx.tokens;
        let (padding, gap) = (ctx.px(t.island.padding), ctx.px(t.island.gap));
        let (height, tight) = (ctx.px(FOOTER), ctx.px(t.space[0]));
        for (index, &power) in wanted.power.iter().enumerate() {
            let area = Area {
                left: padding + index as f32 * (height + tight),
                top,
                width: height,
                height,
            };
            self.power
                .push((power, Square::new(ctx, &self.body, area, false)?));
        }
        let end = ctx.px(t.size.expanded.width) - padding;
        if wanted.battery {
            let icon = TextVisual::new(ctx.compositor)?;
            let text = TextVisual::new(ctx.compositor)?;
            self.body.Children()?.InsertAtTop(icon.visual())?;
            self.body.Children()?.InsertAtTop(text.visual())?;
            let area = Area {
                left: end,
                top,
                width: 0.0,
                height,
            };
            self.battery = Some((area, icon, text));
        }
        let chip = ctx.px(CHIP);
        let count = wanted.layouts.len();
        for (index, (handle, code)) in wanted.layouts.iter().enumerate() {
            let area = Area {
                left: end - (count - index) as f32 * (chip + tight) + tight,
                top,
                width: chip,
                height,
            };
            let square = Square::new(ctx, &self.body, area, true)?;
            let text = ctx.label(code, TypeToken::Compact, ctx.primary(), None)?;
            middle(&text, area)?;
            square.root.Children()?.InsertAtTop(text.visual())?;
            self.layouts.push((*handle, square, text, area.left));
        }
        Ok(top + height + gap)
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
            Outcome::Close => {
                let watched = self
                    .open
                    .as_ref()
                    .is_some_and(|(manage, ..)| watches_apps(ctx, manage.kind));
                let next = if watched {
                    Action::WatchApps(false)
                } else {
                    Action::Redraw
                };
                (self.shrink(ctx), next)
            }
            Outcome::DoAndClose(action) => (self.shrink(ctx), action),
        };
        if let Err(err) = result.0 {
            log::warn!("controls: {err}");
        }
        Some(result.1)
    }

    /// Brings every value up to date.
    fn fill(&mut self, ctx: &Ctx) -> Result<()> {
        for card in &mut self.cards {
            card.show(ctx)?;
        }
        for (toggle, square) in &mut self.switches {
            let on = state(ctx, *toggle).unwrap_or(false);
            let glyph = match toggle {
                Toggle::MicMute => hud::microphone(Level {
                    percent: 100,
                    muted: on,
                }),
                // Nutch only (popups kept) shows the bell, full shows the quiet icon.
                Toggle::Dnd if on && ctx.store.dnd_popups => BELL,
                Toggle::Caffeine => CAFFEINE,
                _ => DND,
            };
            square.show(ctx, glyph, on)?;
        }
        if let Some(tray) = &mut self.tray {
            tray.show(ctx, TRAY, false)?;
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
            square.show(ctx, glyph, false)?;
        }
        for (mode, square) in &mut self.modes {
            let glyph = match mode {
                Overlay::Efficiency => EFFICIENCY,
                Overlay::Balanced => BALANCED,
                Overlay::Performance => PERFORMANCE,
            };
            square.show(ctx, glyph, ctx.store.overlay == Some(*mode))?;
        }
        let current = ctx.store.language.as_ref().map(|language| language.current);
        for (handle, square, text, built) in &mut self.layouts {
            let on = current == Some(*handle);
            let color = &ctx.tokens.color;
            if on {
                square.back.fill_with(&ctx.accents.soft)?;
            } else {
                square.back.set_color(color.tile.color, 0.0)?;
            }
            let ink = if on { ctx.primary() } else { ctx.secondary() };
            let code = ctx
                .store
                .language
                .as_ref()
                .and_then(|l| l.layouts.iter().find(|layout| layout.handle == *handle))
                .map(|layout| layout.code.clone());
            if let Some(code) = code
                && ctx.set_label(text, &code, TypeToken::Compact, ink)?
            {
                // Inside the chip's own container, which moves as a whole.
                middle(
                    text,
                    Area {
                        left: *built,
                        ..square.area
                    },
                )?;
            }
        }
        if let (Some((area, icon, text)), Some(battery)) = (&mut self.battery, &ctx.store.battery) {
            let glyph = power::glyph(battery.percent, battery.on_ac);
            ctx.set_label(
                icon,
                &glyph.to_string(),
                TypeToken::IconMediaControls,
                ctx.primary(),
            )?;
            ctx.set_label(
                text,
                &format!("{}%", battery.percent),
                TypeToken::Compact,
                ctx.primary(),
            )?;
            // Against the right edge, the layouts right beside it.
            let end = area.left;
            let x = end - text.size().0;
            let y = area.top + (area.height - text.size().1) / 2.0;
            place(text.visual(), x, y)?;
            let left = x - ctx.px(ctx.tokens.space[1]) - icon.size().0;
            place(
                icon.visual(),
                left,
                area.top + (area.height - icon.size().1) / 2.0,
            )?;
            let shift = end - left + ctx.px(ctx.tokens.island.gap);
            for (_, square, _, built) in &mut self.layouts {
                square.area.left = *built - shift;
                place(&square.root, -shift, 0.0)?;
            }
        }
        Ok(())
    }

    fn open_kind(&mut self, ctx: &Ctx, kind: Kind, area: Area) -> Option<Action> {
        if let Err(err) = self.grow(ctx, kind, area.rect()) {
            log::warn!("controls: {err}");
        }
        let opened = self
            .open
            .as_ref()
            .and_then(|(manage, ..)| manage.opened(ctx));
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
        let wash = panel(
            ctx,
            &self.body,
            area,
            ctx.px(ctx.tokens.radius.control),
            (ctx.tokens.color.state.crit, ARMED_OPACITY),
        )?;
        let fade = ctx.tokens.motion.duration.base;
        anim::ease(
            &wash.visual,
            "Opacity",
            Some(1.0),
            0.0,
            CONFIRM_MS.saturating_sub(fade),
            fade,
        )?;
        Ok(wash)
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
            let outcome = grown
                .hit(ctx, x, y)
                .map_or(Outcome::Nothing, |hit| manage.click(ctx, hit, button));
            return self.follow(ctx, outcome);
        }
        // The round button switches a radio; the rest of its card grows into
        // its list.
        if let Some(card) = self.cards.iter().find(|card| card.area.holds(x, y)) {
            let area = card.area;
            let About::Radio(toggle) = card.about else {
                return match button {
                    Button::Left => self.open_kind(ctx, Kind::Ethernet, area),
                    _ => Some(Action::Open(ETHERNET_SETTINGS.to_owned())),
                };
            };
            let on_button = card.button_area.holds(x, y);
            let (kind, switch) = if toggle == Toggle::Wifi {
                (Kind::Wifi, Action::ToggleWifi)
            } else {
                (Kind::Bluetooth, Action::ToggleBluetooth)
            };
            return match button {
                Button::Left if !on_button => self.open_kind(ctx, kind, area),
                Button::Left | Button::Right => Some(switch),
                Button::Middle => Some(Action::Open(settings_of(toggle).to_owned())),
            };
        }
        if let Some((toggle, _)) = self.switches.iter().find(|(_, s)| s.area.holds(x, y)) {
            return Some(match button {
                Button::Left if *toggle == Toggle::Dnd => Action::ToggleDnd,
                Button::Right if *toggle == Toggle::Dnd => Action::ToggleDndPopups,
                Button::Left if *toggle == Toggle::Caffeine => Action::ToggleCaffeine,
                Button::Left => Action::ToggleMicMute,
                _ => Action::Open(settings_of(*toggle).to_owned()),
            });
        }
        if button != Button::Left {
            return None;
        }
        if let Some(area) = self.tray.as_ref().map(|tray| tray.area)
            && area.holds(x, y)
        {
            return if ctx.config.widgets.tray.hook {
                self.open_kind(ctx, Kind::Tray, area)
            } else {
                Some(Action::TrayOverflow)
            };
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
        if let Some((mode, _)) = self.modes.iter().find(|(_, s)| s.area.holds(x, y)) {
            return Some(Action::PowerMode(*mode));
        }
        self.layouts
            .iter()
            .find(|(_, square, ..)| square.area.holds(x, y))
            .map(|(handle, ..)| Action::Layout(*handle))
    }

    fn wheel(&mut self, ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<Action> {
        // Under a grown control the wheel only scrolls it.
        if let Some((_, grown, _)) = &mut self.open {
            if let Some((key, percent)) = grown.turn(ctx, x, y, delta) {
                return Some(Action::AppVolume(key, percent));
            }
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
        if let Some((_, grown, _)) = &mut self.open {
            let (key, percent) = grown.press(ctx, x, y)?;
            return Some(Action::AppVolume(key, percent));
        }
        let row = self.rows.iter_mut().find(|row| {
            row.area.holds(x, y)
                // The icon and the list button are not the track.
                && row.slider.takes(ctx, x)
        })?;
        let value = row.slider.value_at(x);
        self.held = Some((row.kind, value));
        if let Err(err) = row.slider.press().and_then(|()| row.set(ctx, value)) {
            log::warn!("controls: {err}");
        }
        Some(row.action(value))
    }

    fn drag(&mut self, ctx: &Ctx, x: f32) -> Option<Action> {
        if let Some((_, grown, _)) = &mut self.open {
            let (key, percent) = grown.drag(ctx, x)?;
            return Some(Action::AppVolume(key, percent));
        }
        let (kind, before) = self.held?;
        let row = self.rows.iter_mut().find(|row| row.kind == kind)?;
        let value = row.slider.value_at(x);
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
        if let Some((_, grown, _)) = &mut self.open {
            grown.release();
        }
        for row in &mut self.rows {
            if let Err(err) = row.slider.release() {
                log::warn!("controls: {err}");
            }
        }
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        if let Some((_, grown, _)) = &self.open {
            return grown.touch(ctx, x, y);
        }
        let none = (0.0, 0.0);
        let t = &ctx.tokens;
        if let Some(card) = self.cards.iter().find(|card| card.area.holds(x, y)) {
            if matches!(card.about, About::Radio(_)) && card.button_area.holds(x, y) {
                let round = card.button_area;
                return Some(
                    Spot::new(round.rect(), round.width / 2.0)
                        .with(&card.button.visual, none)
                        .with(card.icon.visual(), none),
                );
            }
            let radius = ctx.px(t.radius.island_max - t.island.padding);
            return Some(Spot::new(card.area.rect(), radius).with(&card.root, none));
        }
        let picker = self.rows.iter().filter_map(|row| row.picker);
        if let Some(area) = picker.into_iter().find(|area| area.holds(x, y)) {
            return Some(Spot::new(area.rect(), area.width / 2.0));
        }
        let switches = self.switches.iter().map(|(_, square)| square);
        let power = self.power.iter().map(|(_, square)| square);
        let modes = self.modes.iter().map(|(_, square)| square);
        let layouts = self.layouts.iter().map(|(_, square, ..)| square);
        switches
            .chain(&self.tray)
            .chain(power)
            .chain(modes)
            .chain(layouts)
            .find(|square| square.area.holds(x, y))
            .map(|square| {
                let radius = ctx.px(t.radius.control);
                Spot::new(square.area.rect(), radius).with(&square.root, none)
            })
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        if let Some((_, grown, _)) = &mut self.open {
            grown.hover_at(at);
            return;
        }
        for row in &mut self.rows {
            let over = at.is_some_and(|(x, y)| row.area.holds(x, y));
            if let Err(err) = row.slider.hover(over) {
                log::warn!("controls: {err}");
            }
        }
    }

    fn restyle(&mut self) {
        let switches = self.switches.iter_mut().map(|(_, square)| square);
        let power = self.power.iter_mut().map(|(_, square)| square);
        let modes = self.modes.iter_mut().map(|(_, square)| square);
        for square in switches.chain(power).chain(modes).chain(&mut self.tray) {
            square.shown = None;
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
        self.release();
        if let Some((.., wash)) = self.armed.take()
            && let Err(err) = self
                .body
                .Children()
                .and_then(|children| children.Remove(&wash.visual))
        {
            log::warn!("controls: {err}");
        }
    }

    fn tiles(&self) -> Vec<Visual> {
        let cards = self.cards.iter().map(|card| &card.root);
        let squares = self
            .switches
            .iter()
            .map(|(_, square)| square)
            .chain(self.tray.as_ref())
            .chain(self.power.iter().map(|(_, square)| square))
            .map(|square| &square.root);
        cards
            .chain(squares)
            .filter_map(|root| root.cast().ok())
            .collect()
    }
}
