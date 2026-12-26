//! The Phone view's front (`docs/DESIGN.md#phone`): on the left a small phone
//! that fills with its battery level, over its name and signal; on the right
//! what can be done with it, and a card of what goes on: a call, files on
//! their way, music, then the newest notifications and texts.
//!
//! The three cards are redrawn apart, each when its own part changes.

use std::sync::Arc;

use nutch_core::notifications::{ago, flat, since_1601};
use nutch_core::phone::{Battery, CallState, Phone, Signal};
use nutch_core::power::{CRITICAL, LOW};
use nutch_core::store::Pixels;
use nutch_core::text::TypeToken;
use nutch_render::anim;
use nutch_render::draw::{Bitmap, Panel, bolt, outline, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::phone::{CALL, MESSAGE, NEXT, PAUSE, PHONE, PLAY, PREVIOUS, now, words};
use super::sheet::{Hit, SILENCE, face, word_of};
use crate::ui::parts::glyph;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, jump, place};

const RING: char = '\u{EA8F}';
const PASTE: char = '\u{E77F}';
const FILES: char = '\u{E8E5}';
const HOTSPOT: char = '\u{E704}';
const MUSIC: char = '\u{E8D6}';
const UP: char = '\u{E898}';
const DOWN: char = '\u{E896}';
const GEAR: char = '\u{E713}';

/// The left card.
const HERO: f32 = 176.0;
/// The drawn phone, its line, and its screen inside.
const DEVICE: (f32, f32) = (60.0, 116.0);
const DEVICE_RADIUS: f32 = 15.0;
const DEVICE_STROKE: f32 = 2.0;
const SCREEN_INSET: f32 = 5.0;
const CAMERA: f32 = 6.0;
const CAMERA_TOP: f32 = 5.0;
const BOLT: (f32, f32) = (9.0, 13.0);
/// How bright a phone out of reach is drawn.
const AWAY: f32 = 0.5;
/// Four bars, each taller by a step.
const BARS: u8 = 4;
const BAR: f32 = 3.0;
const BAR_GAP: f32 = 2.0;
const BAR_LOW: f32 = 4.0;
const BAR_STEP: f32 = 2.0;
/// The card of round buttons.
const ACTIONS: f32 = 84.0;
const ACTION: f32 = 40.0;
/// The list: its margin, a line, the icon before it, a glyph button and a
/// button with a word.
const EDGE: f32 = 4.0;
const LINE: f32 = 48.0;
const MARK: f32 = 32.0;
const BUTTON: f32 = 30.0;
const PILL: f32 = 28.0;
/// The view is as tall as this many lines ask for; more of them scroll.
const LINES: std::ops::RangeInclusive<usize> = 2..=4;
/// At least, without the round buttons over them.
const ALONE: usize = 4;
/// How many notifications and texts it lists together.
const RECENT: usize = 6;
const STEP: f32 = 48.0;
const WHEEL_DELTA: f32 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Act {
    key: &'static str,
    icon: char,
    label: &'static str,
}

const RING_IT: Act = Act {
    key: "ring",
    icon: RING,
    label: "Ring",
};
const SEND_CLIPBOARD: Act = Act {
    key: "clipboard",
    icon: PASTE,
    label: "Send clipboard",
};
const SEND_FILES: Act = Act {
    key: "files",
    icon: FILES,
    label: "Send files",
};
const JOIN_HOTSPOT: Act = Act {
    key: "hotspot",
    icon: HOTSPOT,
    label: "Join hotspot",
};
const LOOK_AGAIN: Act = Act {
    key: "look",
    icon: PHONE,
    label: "Look again",
};

#[derive(Clone, Debug, PartialEq)]
enum Mark {
    Icon(char),
    Picture(Arc<Pixels>),
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    key: String,
    mark: Mark,
    title: String,
    caption: String,
    /// Said quietly at the end.
    end: String,
    buttons: Vec<char>,
}

#[derive(Clone, Debug, PartialEq)]
struct Hero {
    name: String,
    connected: bool,
    battery: Option<Battery>,
    signal: Option<Signal>,
}

/// All of the view's front.
#[derive(Clone, Debug, PartialEq)]
pub struct Front {
    hero: Hero,
    acts: Vec<Act>,
    lines: Vec<Line>,
}

fn line(key: String, icon: char, title: String, caption: String) -> Line {
    Line {
        key,
        mark: Mark::Icon(icon),
        title,
        caption,
        end: String::new(),
        buttons: Vec::new(),
    }
}

/// The front of the phone the island shows.
pub fn front(ctx: &Ctx) -> Option<Front> {
    let phones = &ctx.store.phone;
    let settings = &ctx.config.widgets.phone;
    let phone = phones.shown()?;
    let acts = if phone.bluetooth {
        // It only tells its notifications.
        Vec::new()
    } else if phone.connected {
        let mut acts = vec![RING_IT];
        acts.extend(settings.clipboard.then_some(SEND_CLIPBOARD));
        acts.extend(settings.files.then_some(SEND_FILES));
        acts.push(JOIN_HOTSPOT);
        acts
    } else {
        // On its own hotspot the phone is out of reach until joined.
        vec![LOOK_AGAIN, JOIN_HOTSPOT]
    };

    let mut lines = Vec::new();
    if let Some(call) = &phone.call {
        let ringing = call.state == CallState::Ringing;
        let state = if ringing { "Calling" } else { "On the phone" };
        let mut row = line("call".into(), CALL, call.who.clone(), state.into());
        row.buttons.extend(ringing.then_some(SILENCE));
        lines.push(row);
    }
    for transfer in &phones.transfers {
        let (icon, way) = if transfer.sending {
            (UP, "Sending")
        } else {
            (DOWN, "Receiving")
        };
        let key = format!("f:{}", transfer.id);
        let mut row = line(key, icon, transfer.name.clone(), way.into());
        row.end = transfer.percent.map_or(String::new(), |p| format!("{p}%"));
        lines.push(row);
    }
    if let Some(player) = &phone.player
        && !(player.title.is_empty() && player.artist.is_empty())
    {
        let by = if player.artist.is_empty() {
            &player.name
        } else {
            &player.artist
        };
        let mut row = line("player".into(), MUSIC, player.title.clone(), by.clone());
        row.buttons.extend(player.can_previous.then_some(PREVIOUS));
        row.buttons.push(if player.playing { PAUSE } else { PLAY });
        row.buttons.extend(player.can_next.then_some(NEXT));
        lines.push(row);
    }
    lines.extend(recent(ctx, phone));
    let others = phones.phones.iter();
    let others = others.filter(|other| other.id != phone.id && !other.bluetooth);
    lines.extend(others.map(|other| {
        let state = if other.connected {
            "Connected"
        } else {
            "Out of reach"
        };
        let mut row = line(
            format!("p:{}", other.id),
            PHONE,
            other.name.clone(),
            state.into(),
        );
        row.end = other
            .battery
            .map_or(String::new(), |battery| format!("{}%", battery.percent));
        row
    }));
    Some(Front {
        hero: Hero {
            name: phone.name.clone(),
            connected: phone.connected,
            battery: phone.battery,
            signal: phone.signal.clone(),
        },
        acts,
        lines,
    })
}

/// The newest notifications and texts together. A text and the notification
/// that says it are one line.
fn recent(ctx: &Ctx, phone: &Phone) -> Vec<Line> {
    let phones = &ctx.store.phone;
    let now = now();
    let mut all = Vec::new();
    for text in phone.texts.values() {
        let body = flat(&words(&text.body, text.attachments));
        let body = if text.sent {
            format!("You: {body}")
        } else {
            body
        };
        let key = format!("t:{}", text.thread);
        all.push((text.time, line(key, MESSAGE, phones.people(text), body)));
    }
    // An iPhone can be linked and tell its notifications apart, over
    // Bluetooth.
    let apart = phones.phones.iter();
    let apart = apart.filter(|other| other.bluetooth && other.id != phone.id);
    for n in std::iter::once(phone)
        .chain(apart)
        .flat_map(|phone| &phone.notifications)
    {
        if (n.title.is_empty() && n.text.is_empty()) || told_by_text(phone, &n.text) {
            continue;
        }
        let title = if n.title.is_empty() { &n.app } else { &n.title };
        let key = format!("n:{}", n.number);
        let mut row = line(key, MESSAGE, flat(title), flat(&n.text));
        if let Some(icon) = phones.icon(n) {
            row.mark = Mark::Picture(icon);
        }
        all.push((n.time, row));
    }
    all.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    all.truncate(RECENT);
    let dated = all.into_iter().map(|(time, mut row)| {
        row.end = ago(since_1601(time), now);
        row
    });
    dated.collect()
}

fn told_by_text(phone: &Phone, words: &str) -> bool {
    let words = flat(words);
    !words.is_empty()
        && phone
            .texts
            .values()
            .any(|text| !text.sent && flat(&text.body) == words)
}

/// `Charging · 5G`, before the bars.
fn state(hero: &Hero) -> String {
    if !hero.connected {
        return "Out of reach".to_owned();
    }
    let charging = hero.battery.is_some_and(|battery| battery.charging);
    let network = hero.signal.as_ref().map(|signal| signal.network.as_str());
    let known: Vec<&str> = charging
        .then_some("Charging")
        .into_iter()
        .chain(network.filter(|name| !name.is_empty()))
        .collect();
    if known.is_empty() && hero.signal.is_none() {
        return "Connected".to_owned();
    }
    known.join(" \u{b7} ")
}

/// A rectangle of the page: left, top, width and height.
#[derive(Clone, Copy, Debug)]
struct Area(f32, f32, f32, f32);

impl Area {
    fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
}

/// How tall the list is, in pixels.
fn list_height(ctx: &Ctx, front: &Front) -> f32 {
    let least = if front.acts.is_empty() {
        ALONE
    } else {
        *LINES.start()
    };
    let lines = front.lines.len().clamp(least, *LINES.end());
    lines as f32 * ctx.px(LINE) + 2.0 * ctx.px(EDGE)
}

/// How tall the cards are, in pixels.
fn inner_height(ctx: &Ctx, front: &Front) -> f32 {
    above_list(ctx, front) + list_height(ctx, front)
}

/// What the round buttons take of the right column.
fn above_list(ctx: &Ctx, front: &Front) -> f32 {
    if front.acts.is_empty() {
        0.0
    } else {
        ctx.px(ACTIONS) + ctx.px(ctx.tokens.island.gap)
    }
}

/// The island height it wants, in device-independent pixels.
pub fn height(ctx: &Ctx, front: &Front) -> f32 {
    let t = &ctx.tokens;
    // The indicator takes a gap, its dots and a gap at the bottom.
    let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
    let wanted = ctx.px(t.island.padding) + inner_height(ctx, front) + below;
    (wanted / ctx.scale).clamp(t.size.expanded.min_height, t.size.expanded.max_height)
}

/// What is drawn of a line of the list.
struct Drawn {
    key: String,
    back: Panel,
    /// Each button's left edge, on the page, its width and its icon.
    buttons: Vec<(f32, f32, char)>,
    /// What each of them is drawn with.
    faces: Vec<Vec<Visual>>,
}

pub struct Card {
    pub root: ContainerVisual,
    hero: ContainerVisual,
    hero_back: Panel,
    /// The words and lines of the left card, over the level.
    hero_body: ContainerVisual,
    screen: ContainerVisual,
    level: Panel,
    acts: ContainerVisual,
    list: ContainerVisual,
    list_back: Panel,
    window: ContainerVisual,
    lines: ContainerVisual,
    shown: Option<Front>,
    gear: Area,
    /// Where each round button is hit, with its circle.
    circles: Vec<(&'static str, Area, Panel, TextVisual)>,
    drawn: Vec<Drawn>,
    /// The list on the page.
    view: Area,
    scroll: f32,
}

/// A card's background.
fn card(ctx: &Ctx, width: f32, height: f32) -> Result<Panel> {
    let t = &ctx.tokens;
    let radius = ctx.px(t.radius.island_max - t.island.padding);
    let tile = &t.color.tile;
    Panel::surface(
        ctx.compositor,
        width,
        height,
        radius,
        tile.color,
        tile.opacity,
    )
}

impl Card {
    pub fn new(ctx: &Ctx, front: Front) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let page = (ctx.px(size.width), ctx.px(size.max_height));
        let whole = || container(ctx.compositor, page.0, page.1);
        let (root, hero, acts, list) = (whole()?, whole()?, whole()?, whole()?);
        for part in [&hero, &acts, &list] {
            root.Children()?.InsertAtTop(part)?;
        }

        let hero_back = card(ctx, ctx.px(HERO), ctx.px(ACTIONS))?;
        hero.Children()?.InsertAtTop(&hero_back.visual)?;
        let inset = 2.0 * ctx.px(SCREEN_INSET);
        let inside = (ctx.px(DEVICE.0) - inset, ctx.px(DEVICE.1) - inset);
        let screen = container(ctx.compositor, inside.0, inside.1)?;
        let round = ctx.compositor.CreateRoundedRectangleGeometry()?;
        round.SetSize(v2(inside.0, inside.1))?;
        let radius = ctx.px(DEVICE_RADIUS - SCREEN_INSET);
        round.SetCornerRadius(v2(radius, radius))?;
        screen.SetClip(&ctx.compositor.CreateGeometricClipWithGeometry(&round)?)?;
        let tile = &ctx.tokens.color.tile;
        let fill =
            |opacity| Panel::new(ctx.compositor, inside.0, inside.1, 0.0, tile.color, opacity);
        screen
            .Children()?
            .InsertAtTop(&fill(tile.hover_opacity)?.visual)?;
        // It rises from the bottom when the view opens.
        let level = fill(0.0)?;
        place(&level.visual, 0.0, inside.1)?;
        screen.Children()?.InsertAtTop(&level.visual)?;
        hero.Children()?.InsertAtTop(&screen)?;
        let hero_body = whole()?;
        hero.Children()?.InsertAtTop(&hero_body)?;

        let list_back = card(ctx, ctx.px(HERO), ctx.px(LINE))?;
        list.Children()?.InsertAtTop(&list_back.visual)?;
        let window = whole()?;
        window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        list.Children()?.InsertAtTop(&window)?;
        let lines = whole()?;
        window.Children()?.InsertAtTop(&lines)?;

        let nowhere = Area(0.0, 0.0, 0.0, 0.0);
        let mut card = Self {
            root,
            hero,
            hero_back,
            hero_body,
            screen,
            level,
            acts,
            list,
            list_back,
            window,
            lines,
            shown: None,
            gear: nowhere,
            circles: Vec::new(),
            drawn: Vec::new(),
            view: nowhere,
            scroll: 0.0,
        };
        card.show(ctx, front)?;
        Ok(card)
    }

    pub fn tiles(&self) -> Vec<Visual> {
        let parts = [&self.hero, &self.acts, &self.list];
        parts.iter().filter_map(|part| part.cast().ok()).collect()
    }

    /// Redraws what changed.
    pub fn show(&mut self, ctx: &Ctx, front: Front) -> Result<()> {
        let before = self.shown.take();
        let taller = before
            .as_ref()
            .is_none_or(|before| inner_height(ctx, before) != inner_height(ctx, &front));
        if taller || before.as_ref().is_none_or(|b| b.hero != front.hero) {
            self.draw_hero(ctx, &front.hero, inner_height(ctx, &front))?;
        }
        if before.as_ref().is_none_or(|b| b.acts != front.acts) {
            self.draw_acts(ctx, &front.acts)?;
        }
        let moved = before
            .as_ref()
            .is_none_or(|b| b.acts.is_empty() != front.acts.is_empty());
        if moved || before.as_ref().is_none_or(|b| b.lines != front.lines) {
            self.draw_list(ctx, &front)?;
        }
        self.shown = Some(front);
        Ok(())
    }

    fn draw_hero(&mut self, ctx: &Ctx, hero: &Hero, tall: f32) -> Result<()> {
        let t = &ctx.tokens;
        let (left, top, width) = (
            ctx.px(t.island.padding),
            ctx.px(t.island.padding),
            ctx.px(HERO),
        );
        self.hero_back.set_size(width, tall)?;
        place(&self.hero_back.visual, left, top)?;
        let children = self.hero_body.Children()?;
        children.RemoveAll()?;
        let device = (ctx.px(DEVICE.0), ctx.px(DEVICE.1));
        let bright = if hero.connected { 1.0 } else { AWAY };
        let room = (width - 2.0 * ctx.px(t.space[1])) / ctx.scale;
        let name = ctx.label(&hero.name, TypeToken::Title, ctx.primary(), Some(room))?;
        let state = ctx.label(
            &state(hero),
            TypeToken::Caption,
            ctx.secondary(),
            Some(room),
        )?;
        let gap = ctx.px(t.space[1]);
        let block = device.1 + gap + name.size().1 + state.size().1;
        let x = left + ((width - device.0) / 2.0).round();
        let y = top + ((tall - block) / 2.0).round();

        // The phone.
        let (ink, opacity) = ctx.secondary();
        let line = outline(
            ctx.compositor,
            device,
            ctx.px(DEVICE_RADIUS),
            ctx.px(DEVICE_STROKE),
            (ink, opacity * bright),
        )?;
        place(&line, x, y)?;
        children.InsertAtTop(&line)?;
        let inset = ctx.px(SCREEN_INSET);
        place(&self.screen, x + inset, y + inset)?;
        self.screen.SetOpacity(bright)?;
        let side = ctx.px(CAMERA);
        let camera = Panel::new(
            ctx.compositor,
            side,
            side,
            side / 2.0,
            ink,
            opacity * bright,
        )?;
        place(
            &camera.visual,
            x + (device.0 - side) / 2.0,
            y + inset + ctx.px(CAMERA_TOP),
        )?;
        children.InsertAtTop(&camera.visual)?;
        self.fill(ctx, hero, device.1 - 2.0 * inset)?;
        let middle = |visual: &TextVisual| x + (device.0 - visual.size().0) / 2.0;
        if let Some(battery) = hero.battery {
            let ink = (ctx.primary().0, bright);
            let percent = format!("{}%", battery.percent);
            let percent = ctx.label(&percent, TypeToken::Title, ink, None)?;
            let at = y + (device.1 - percent.size().1) / 2.0;
            place(percent.visual(), middle(&percent), at)?;
            children.InsertAtTop(percent.visual())?;
            if battery.charging && hero.connected {
                let size = (ctx.px(BOLT.0), ctx.px(BOLT.1));
                let charge = bolt(ctx.compositor, size.0, size.1, t.color.state.good)?;
                let below = at + percent.size().1 + ctx.px(t.space[0]);
                place(&charge, x + (device.0 - size.0) / 2.0, below)?;
                children.InsertAtTop(&charge)?;
            }
        } else {
            let picture = glyph(ctx, PHONE, TypeToken::IconToggle, ctx.secondary())?;
            let at = y + (device.1 - picture.size().1) / 2.0;
            place(picture.visual(), middle(&picture), at)?;
            children.InsertAtTop(picture.visual())?;
        }

        // Its name, then how it is doing.
        let at = y + device.1 + gap;
        place(name.visual(), left + (width - name.size().0) / 2.0, at)?;
        children.InsertAtTop(name.visual())?;
        let at = at + name.size().1;
        let bars = hero.signal.as_ref().filter(|_| hero.connected);
        let bars_width = f32::from(BARS) * (ctx.px(BAR) + ctx.px(BAR_GAP)) - ctx.px(BAR_GAP);
        let said = state.size().0;
        let between = if said > 0.0 { ctx.px(t.space[0]) } else { 0.0 };
        let beside = bars.map_or(0.0, |_| between + bars_width);
        let mut from = left + (width - said - beside) / 2.0;
        place(state.visual(), from, at)?;
        children.InsertAtTop(state.visual())?;
        if let Some(signal) = bars {
            from = (from + said + between).round();
            let tallest = ctx.px(BAR_LOW + f32::from(BARS - 1) * BAR_STEP);
            let foot = at + ((state.size().1 + tallest) / 2.0).round();
            for bar in 0..BARS {
                let (color, opacity) = if bar < signal.bars {
                    ctx.primary()
                } else {
                    (t.color.track.color, t.color.track.opacity)
                };
                let size = (ctx.px(BAR), ctx.px(BAR_LOW + f32::from(bar) * BAR_STEP));
                let radius = size.0 / 3.0;
                let panel = Panel::new(ctx.compositor, size.0, size.1, radius, color, opacity)?;
                place(&panel.visual, from, foot - size.1)?;
                children.InsertAtTop(&panel.visual)?;
                from += size.0 + ctx.px(BAR_GAP);
            }
        }

        let gear = glyph(ctx, GEAR, TypeToken::Icon, ctx.secondary())?;
        let side = ctx.px(t.size.hit_min);
        let edge = ctx.px(t.space[0]);
        self.gear = Area(left + width - side - edge, top + edge, side, side);
        place(
            gear.visual(),
            self.gear.0 + (side - gear.size().0) / 2.0,
            self.gear.1 + (side - gear.size().1) / 2.0,
        )?;
        children.InsertAtTop(gear.visual())
    }

    /// Lets the level rise or sink to the battery's.
    fn fill(&self, ctx: &Ctx, hero: &Hero, screen: f32) -> Result<()> {
        let t = &ctx.tokens;
        let Some(battery) = hero.battery else {
            return self.level.visual.SetIsVisible(false);
        };
        self.level.visual.SetIsVisible(true)?;
        let state = &t.color.state;
        let color = match battery.percent {
            _ if battery.charging => Some(state.good),
            percent if percent <= CRITICAL => Some(state.crit),
            percent if percent <= LOW => Some(state.warn),
            _ => None,
        };
        match color {
            Some(color) => self.level.set_color(color, t.color.accent_tile_opacity)?,
            None => self.level.fill_with(&ctx.accents.soft)?,
        }
        let empty = 1.0 - f32::from(battery.percent.min(100)) / 100.0;
        anim::spring(
            &self.level.visual,
            "Offset.Y",
            (screen * empty).round(),
            t.motion.spring.morph,
        )
    }

    /// The left edge and the width of the right column.
    fn column(ctx: &Ctx) -> (f32, f32) {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let left = padding + ctx.px(HERO) + ctx.px(t.island.gap);
        (left, ctx.px(t.size.expanded.width) - padding - left)
    }

    fn draw_acts(&mut self, ctx: &Ctx, acts: &[Act]) -> Result<()> {
        let t = &ctx.tokens;
        let (left, width) = Self::column(ctx);
        let (top, tall) = (ctx.px(t.island.padding), ctx.px(ACTIONS));
        let children = self.acts.Children()?;
        children.RemoveAll()?;
        self.circles.clear();
        if acts.is_empty() {
            return Ok(());
        }
        let back = card(ctx, width, tall)?;
        place(&back.visual, left, top)?;
        children.InsertAtTop(&back.visual)?;
        let each = (width / acts.len().max(1) as f32).floor();
        let side = ctx.px(ACTION);
        let gap = ctx.px(t.space[0]);
        for (index, act) in acts.iter().enumerate() {
            let x = left + index as f32 * each;
            let room = (each - 2.0 * gap) / ctx.scale;
            let label = ctx.label(act.label, TypeToken::Caption, ctx.secondary(), Some(room))?;
            let y = top + ((tall - side - gap - label.size().1) / 2.0).round();
            let tile = &t.color.tile;
            let circle = Panel::surface(
                ctx.compositor,
                side,
                side,
                side / 2.0,
                tile.color,
                tile.hover_opacity,
            )?;
            let round = x + ((each - side) / 2.0).round();
            place(&circle.visual, round, y)?;
            children.InsertAtTop(&circle.visual)?;
            let picture = glyph(ctx, act.icon, TypeToken::IconToggle, ctx.primary())?;
            place(
                picture.visual(),
                round + (side - picture.size().0) / 2.0,
                y + (side - picture.size().1) / 2.0,
            )?;
            children.InsertAtTop(picture.visual())?;
            place(
                label.visual(),
                x + (each - label.size().0) / 2.0,
                y + side + gap,
            )?;
            children.InsertAtTop(label.visual())?;
            self.circles
                .push((act.key, Area(x, top, each, tall), circle, picture));
        }
        Ok(())
    }

    fn draw_list(&mut self, ctx: &Ctx, front: &Front) -> Result<()> {
        let t = &ctx.tokens;
        let (left, width) = Self::column(ctx);
        let top = ctx.px(t.island.padding) + above_list(ctx, front);
        let tall = list_height(ctx, front);
        self.list_back.set_size(width, tall)?;
        place(&self.list_back.visual, left, top)?;
        let edge = ctx.px(EDGE);
        self.view = Area(
            left + edge,
            top + edge,
            width - 2.0 * edge,
            tall - 2.0 * edge,
        );
        place(&self.window, self.view.0, self.view.1)?;
        self.window.SetSize(v2(self.view.2, self.view.3))?;
        self.lines.Children()?.RemoveAll()?;
        self.drawn.clear();
        if front.lines.is_empty() {
            let words = if front.hero.connected {
                "No notifications"
            } else {
                "Notifications show here once it is back"
            };
            let label = ctx.label(words, TypeToken::Body, ctx.secondary(), None)?;
            place(
                label.visual(),
                (self.view.2 - label.size().0) / 2.0,
                (self.view.3 - label.size().1) / 2.0,
            )?;
            self.lines.Children()?.InsertAtTop(label.visual())?;
        }
        for (index, line) in front.lines.iter().enumerate() {
            let drawn = self.draw_line(ctx, line, index as f32 * ctx.px(LINE))?;
            self.drawn.push(drawn);
        }
        self.scroll = self.scroll.min(self.limit());
        jump(&self.lines, "Offset.Y", 0.0, -self.scroll)
    }

    /// One line, `y` below the top of the list.
    fn draw_line(&self, ctx: &Ctx, line: &Line, y: f32) -> Result<Drawn> {
        let t = &ctx.tokens;
        let children = self.lines.Children()?;
        let (width, tall) = (self.view.2, ctx.px(LINE));
        let radius = ctx.px(t.radius.control);
        let tile = &t.color.tile;
        let back = Panel::surface(ctx.compositor, width, tall, radius, tile.color, 0.0)?;
        place(&back.visual, 0.0, y)?;
        children.InsertAtTop(&back.visual)?;
        let inset = ctx.px(t.space[1]);
        let middle = |height: f32| y + (tall - height) / 2.0;
        let side = ctx.px(MARK);
        match &line.mark {
            Mark::Picture(pixels) => {
                let picture =
                    Bitmap::new(ctx.graphics, ctx.compositor, pixels, side, side, radius)?;
                place(&picture.visual, inset, middle(side))?;
                children.InsertAtTop(&picture.visual)?;
            }
            Mark::Icon(icon) => {
                let under = Panel::surface(
                    ctx.compositor,
                    side,
                    side,
                    radius,
                    tile.color,
                    tile.hover_opacity,
                )?;
                place(&under.visual, inset, middle(side))?;
                children.InsertAtTop(&under.visual)?;
                let picture = glyph(ctx, *icon, TypeToken::IconMediaControls, ctx.primary())?;
                let (w, h) = picture.size();
                place(picture.visual(), inset + (side - w) / 2.0, middle(h))?;
                children.InsertAtTop(picture.visual())?;
            }
        }

        // The end of the line, backwards.
        let mut end = width - inset;
        let mut buttons = Vec::new();
        let mut faces = Vec::new();
        for &button in line.buttons.iter().rev() {
            if let Some(word) = word_of(button) {
                let label = ctx.label(word, TypeToken::Compact, ctx.primary(), None)?;
                let (wide, high) = (label.size().0 + 2.0 * ctx.px(t.space[2]), ctx.px(PILL));
                end -= wide;
                let track = &t.color.track;
                let pill = Panel::new(
                    ctx.compositor,
                    wide,
                    high,
                    high / 2.0,
                    track.color,
                    track.opacity,
                )?;
                place(&pill.visual, end, middle(high))?;
                children.InsertAtTop(&pill.visual)?;
                let x = end + (wide - label.size().0) / 2.0;
                place(label.visual(), x, middle(label.size().1))?;
                children.InsertAtTop(label.visual())?;
                faces.push(face(Some(&pill), &[&label]));
                buttons.push((self.view.0 + end, wide, button));
            } else {
                let wide = ctx.px(BUTTON);
                end -= wide;
                let picture = glyph(ctx, button, TypeToken::Icon, ctx.primary())?;
                let x = end + (wide - picture.size().0) / 2.0;
                place(picture.visual(), x, middle(picture.size().1))?;
                children.InsertAtTop(picture.visual())?;
                faces.push(face(None, &[&picture]));
                buttons.push((self.view.0 + end, wide, button));
            }
            end -= ctx.px(t.space[0]);
        }
        if !line.end.is_empty() {
            let label = ctx.label(&line.end, TypeToken::Caption, ctx.secondary(), None)?;
            end -= label.size().0;
            place(label.visual(), end, middle(label.size().1))?;
            children.InsertAtTop(label.visual())?;
            end -= inset;
        }

        let from = inset + side + ctx.px(t.island.gap);
        let room = Some(((end - from) / ctx.scale).max(0.0));
        let title = ctx.label(&line.title, TypeToken::Body, ctx.primary(), room)?;
        let caption = (!line.caption.is_empty())
            .then(|| ctx.label(&line.caption, TypeToken::Caption, ctx.secondary(), room))
            .transpose()?;
        let second = caption.as_ref().map_or(0.0, |caption| caption.size().1);
        let at = middle(title.size().1 + second).round();
        place(title.visual(), from, at)?;
        children.InsertAtTop(title.visual())?;
        if let Some(caption) = caption {
            place(caption.visual(), from, at + title.size().1)?;
            children.InsertAtTop(caption.visual())?;
        }
        Ok(Drawn {
            key: line.key.clone(),
            back,
            buttons,
            faces,
        })
    }

    fn limit(&self) -> f32 {
        // Every line is as tall as the others.
        let tall = self
            .drawn
            .first()
            .and_then(|line| line.back.visual.Size().ok())
            .map_or(0.0, |size| size.Y);
        (self.drawn.len() as f32 * tall - self.view.3).max(0.0)
    }

    /// Whether the list takes a turn of the wheel at a point.
    pub fn scrolls(&self, x: f32, y: f32, delta: i32) -> bool {
        self.view.holds(x, y)
            && if delta > 0 {
                self.scroll > 0.0
            } else {
                self.scroll < self.limit()
            }
    }

    pub fn wheel(&mut self, ctx: &Ctx, delta: i32) -> Result<()> {
        let wanted = self.scroll - delta as f32 / WHEEL_DELTA * ctx.px(STEP);
        self.scroll = wanted.clamp(0.0, self.limit()).round();
        let spring = ctx.tokens.motion.spring.page;
        anim::spring(&self.lines, "Offset.Y", -self.scroll, spring)
    }

    fn line_at(&self, x: f32, y: f32) -> Option<&Drawn> {
        if !self.view.holds(x, y) {
            return None;
        }
        let y = y - self.view.1 + self.scroll;
        self.drawn.iter().rfind(|line| {
            let top = line.back.visual.Offset().map(|offset| offset.Y);
            top.is_ok_and(|top| y >= top)
        })
    }

    /// What is at a point of the page.
    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if self.gear.holds(x, y) {
            return Some(Hit::Gear);
        }
        if let Some((key, ..)) = self.circles.iter().find(|(_, area, ..)| area.holds(x, y)) {
            return Some(Hit::Row((*key).to_owned()));
        }
        let line = self.line_at(x, y)?;
        let button = line
            .buttons
            .iter()
            .find(|(left, width, _)| x >= *left && x < left + width);
        Some(match button {
            Some(&(.., name)) => Hit::Button(line.key.clone(), name),
            None => Hit::Row(line.key.clone()),
        })
    }

    /// The button or line at a point (see [`crate::ui::touch`]).
    pub fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let page = (0.0, 0.0);
        let Area(left, top, width, height) = self.gear;
        if self.gear.holds(x, y) {
            return Some(Spot::new((left, top, width, height), width / 2.0));
        }
        let round = self.circles.iter().find(|(_, area, ..)| area.holds(x, y));
        if let Some((_, _, circle, picture)) = round {
            let (at, size) = (circle.visual.Offset().ok()?, circle.visual.Size().ok()?);
            return Some(
                Spot::new((at.X, at.Y, size.X, size.Y), size.X / 2.0)
                    .with(&circle.visual, page)
                    .with(picture.visual(), page),
            );
        }
        let line = self.line_at(x, y)?;
        let list = (self.view.0, self.view.1 - self.scroll);
        let (at, size) = (
            line.back.visual.Offset().ok()?,
            line.back.visual.Size().ok()?,
        );
        let button = line
            .buttons
            .iter()
            .position(|(left, width, _)| x >= *left && x < left + width);
        let spot = if let Some(index) = button {
            let (left, width, _) = line.buttons[index];
            let tall = ctx.px(PILL);
            let top = list.1 + at.Y + ((size.Y - tall) / 2.0).round();
            let spot = Spot::new((left, top, width, tall), tall / 2.0);
            let faces = line.faces[index].iter();
            faces.fold(spot, |spot, visual| spot.with(visual, list))
        } else if line.key.starts_with("t:") || line.key.starts_with("n:") {
            let rect = (list.0 + at.X, list.1 + at.Y, size.X, size.Y);
            Spot::new(rect, ctx.px(ctx.tokens.radius.control))
        } else {
            return None;
        };
        spot.within(self.view.1, self.view.3)
    }

    pub fn hover(&self, at: Option<(f32, f32)>) -> Result<()> {
        let color = &nutch_core::tokens::get().color;
        for (_, area, circle, _) in &self.circles {
            let over = at.is_some_and(|(x, y)| area.holds(x, y));
            if over {
                circle.set_color(color.track.color, color.track.opacity)?;
            } else {
                circle.set_color(color.tile.color, color.tile.hover_opacity)?;
            }
        }
        let over = at.and_then(|(x, y)| self.line_at(x, y));
        let over = over.map(|line| line.key.as_str());
        for line in &self.drawn {
            // Only what opens lights up.
            let opens = line.key.starts_with("t:") || line.key.starts_with("n:");
            let lit = opens && over == Some(line.key.as_str());
            let opacity = if lit { color.tile.hover_opacity } else { 0.0 };
            line.back.set_color(color.tile.color, opacity)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nutch_core::phone::Text;

    #[test]
    fn says_how_the_phone_is() {
        let mut hero = Hero {
            name: "Phone".into(),
            connected: true,
            battery: None,
            signal: None,
        };
        assert_eq!(state(&hero), "Connected");
        hero.battery = Some(Battery {
            percent: 82,
            charging: true,
        });
        assert_eq!(state(&hero), "Charging");
        hero.signal = Some(Signal {
            network: "5G".into(),
            bars: 3,
        });
        assert_eq!(state(&hero), "Charging \u{b7} 5G");
        hero.connected = false;
        assert_eq!(state(&hero), "Out of reach");
    }

    #[test]
    fn a_text_and_its_notification_are_one() {
        let mut phone = Phone::default();
        phone.text(Text {
            id: 1,
            thread: 1,
            addresses: vec!["1".into()],
            body: "See you\nat eight".into(),
            time: 1,
            sent: false,
            read: false,
            attachments: 0,
            sim: None,
        });
        assert!(told_by_text(&phone, "See you at eight"));
        assert!(!told_by_text(&phone, "See you"));
        assert!(!told_by_text(&phone, ""));
    }
}
