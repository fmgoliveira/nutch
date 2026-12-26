//! The Timer view (D54). On the left a dial: a ring around the time, which
//! empties while the timer runs. On the right the buttons. Idle, each part of
//! the time is set with its arrows, the wheel or by typing.
//!
//! Drawn only while the island is open. The ring is one animation over the time
//! left; the digits follow the island's clock.

use std::time::Duration;

use chrono::{Local, TimeZone};
use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_core::timer::{
    Command, Field, Phase, Purpose, Run, clock, fields, stepped, typed, words,
};
use nutch_core::tokens::Rgb;
use nutch_render::anim;
use nutch_render::draw::{Dial, Glow, Panel};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::app::timer_now;
use crate::ui::touch::Spot;
use crate::ui::widgets::timer::{FOCUS, icon};
use crate::ui::{Ctx, container, place};

/// The dial's tile, and the diameter and stroke of its ring.
const LEFT: f32 = 200.0;
const RING: f32 = 166.0;
const STROKE: f32 = 8.0;
/// The room an arrow over or under a part of the time takes.
const ARROW: (f32, f32) = (44.0, 28.0);
/// The rows of buttons on the right; the card gets the rest.
const SMALL: f32 = 40.0;
const LARGE: f32 = 48.0;
/// The round icon on the card.
const DISC: f32 = 40.0;
/// How much lighter the ring's far end is than its near one, and the least the
/// near one is where a white window shows through the dial.
const SHEEN: f32 = 0.22;
const CLEAR: f32 = 0.80;
/// The accent behind the dial.
const LIGHT: f32 = 0.20;
const UP: char = '\u{E70E}';
const DOWN: char = '\u{E70D}';
const PLAY: char = '\u{E768}';
const PAUSE: char = '\u{E769}';
const MORE: char = '\u{E710}';
const STOP: char = '\u{E71A}';
/// The length offered while there is no preset.
const FIRST: Duration = Duration::from_secs(300);
/// One notch of a classic wheel.
const NOTCH: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// Arrows over and under a part of the time.
    Step(Field, i32),
    /// The part itself, to type into.
    Type(Field),
    Choose(Duration),
    Start,
    Focus,
    Pause,
    Resume,
    Extend,
    Stop,
}

/// A rectangle of the page.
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

    fn middle(&self) -> (f32, f32) {
        (self.left + self.width / 2.0, self.top + self.height / 2.0)
    }
}

/// How something is filled.
#[derive(Clone, Copy, PartialEq)]
enum Fill {
    /// Only under the pointer.
    Bare,
    Tile,
    /// What is chosen.
    Soft,
    /// The button that matters.
    Solid,
}

struct Knob {
    press: Press,
    area: Area,
    radius: f32,
    back: Panel,
    faces: Vec<Visual>,
    fill: Fill,
}

/// What the page is drawn from; the time left is kept up apart from it.
#[derive(Clone, PartialEq)]
struct Shown {
    run: Option<Run>,
    chosen: Duration,
    entry: Option<(Field, String)>,
    presets: Vec<Duration>,
    focus: Duration,
    quiet: bool,
}

/// The time's text, and the point it is centered on.
struct Time {
    text: TextVisual,
    middle: (f32, f32),
}

pub struct Timer {
    root: ContainerVisual,
    /// The dial and the buttons, each as large as the page.
    left: ContainerVisual,
    right: ContainerVisual,
    shown: Option<Shown>,
    chosen: Option<Duration>,
    /// The part of the time being typed, and the digits so far.
    entry: Option<(Field, String)>,
    knobs: Vec<Knob>,
    time: Option<Time>,
    dial: Option<Dial>,
    /// Where the wheel changes a part of the length.
    parts: Vec<(Field, Area)>,
    open: bool,
}

/// Dark ink on a light accent, as Windows draws it.
fn on_accent(ctx: &Ctx) -> (Rgb, f32) {
    if ctx.accent.lightness() > 0.6 {
        (ctx.tokens.color.glass.tint, 1.0)
    } else {
        (ctx.tokens.color.ink.primary, 1.0)
    }
}

/// Everything on this page stands on one of these.
fn surface(ctx: &Ctx, area: Area, radius: f32, fill: Fill) -> Result<Panel> {
    let tile = &ctx.tokens.color.tile;
    let opacity = if fill == Fill::Bare {
        0.0
    } else {
        tile.opacity
    };
    let (width, height) = (area.width, area.height);
    let panel = Panel::surface(ctx.compositor, width, height, radius, tile.color, opacity)?;
    match fill {
        Fill::Bare | Fill::Tile => {}
        Fill::Soft => panel.fill_with(&ctx.accents.soft)?,
        Fill::Solid => panel.fill_with(&ctx.accents.solid)?,
    }
    place(&panel.visual, area.left, area.top)?;
    Ok(panel)
}

/// The time of day the one that runs is over, on the clock the island shows.
fn ends_at(ctx: &Ctx, ends: u64) -> Option<String> {
    let format = &ctx.config.widgets.clock.format;
    let twelve = ["%I", "%l", "%-I", "%p", "%r"]
        .iter()
        .any(|part| format.contains(part));
    let at = Local.timestamp_millis_opt(ends as i64).single()?;
    let format = if twelve { "%-I:%M %p" } else { "%H:%M" };
    Some(at.format(format).to_string())
}

fn center(time: &Time) -> Result<()> {
    let (width, height) = time.text.size();
    place(
        time.text.visual(),
        time.middle.0 - width / 2.0,
        time.middle.1 - height / 2.0,
    )
}

impl Timer {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let page = || container(ctx.compositor, ctx.px(size.width), ctx.px(size.min_height));
        let (root, left, right) = (page()?, page()?, page()?);
        root.Children()?.InsertAtTop(&left)?;
        root.Children()?.InsertAtTop(&right)?;
        let mut page = Self {
            root,
            left,
            right,
            shown: None,
            chosen: None,
            entry: None,
            knobs: Vec::new(),
            time: None,
            dial: None,
            parts: Vec::new(),
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn chosen(&self, ctx: &Ctx) -> Duration {
        let presets = &ctx.config.widgets.timer.presets;
        self.chosen
            .unwrap_or_else(|| presets.first().map_or(FIRST, |preset| preset.0))
    }

    fn wanted(&self, ctx: &Ctx) -> Shown {
        let settings = &ctx.config.widgets.timer;
        Shown {
            run: ctx.store.timer.run,
            chosen: self.chosen(ctx),
            entry: self.entry.clone(),
            presets: settings.presets.iter().map(|preset| preset.0).collect(),
            focus: settings.focus.0,
            quiet: settings.focus_dnd,
        }
    }

    fn wipe(&mut self) -> Result<()> {
        self.shown = None;
        self.knobs.clear();
        self.time = None;
        self.dial = None;
        self.parts.clear();
        self.left.Children()?.RemoveAll()?;
        self.right.Children()?.RemoveAll()
    }

    /// A button with an icon, words or both centered on it.
    fn knob(
        &mut self,
        ctx: &Ctx,
        press: Press,
        area: Area,
        face: (Option<char>, &str),
        fill: Fill,
    ) -> Result<()> {
        let radius = match press {
            Press::Type(_) => ctx.px(ctx.tokens.radius.control),
            _ => area.height / 2.0,
        };
        let back = surface(ctx, area, radius, fill)?;
        let ink = match fill {
            Fill::Bare => ctx.secondary(),
            Fill::Tile | Fill::Soft => ctx.primary(),
            Fill::Solid => on_accent(ctx),
        };
        let words = match fill {
            Fill::Solid => TypeToken::Title,
            _ => TypeToken::Body,
        };
        let mut labels = Vec::new();
        if let Some(icon) = face.0 {
            labels.push(ctx.label(&icon.to_string(), TypeToken::Icon, ink, None)?);
        }
        if !face.1.is_empty() {
            labels.push(ctx.label(face.1, words, ink, Some(area.width / ctx.scale))?);
        }
        let gap = ctx.px(ctx.tokens.space[1]);
        let whole = labels.iter().map(|label| label.size().0).sum::<f32>()
            + labels.len().saturating_sub(1) as f32 * gap;
        let (x, y) = area.middle();
        let mut left = x - whole / 2.0;
        let children = match press {
            Press::Step(..) | Press::Type(_) => &self.left,
            _ => &self.right,
        }
        .Children()?;
        children.InsertAtTop(&back.visual)?;
        let mut faces = Vec::new();
        for label in &labels {
            let (width, height) = label.size();
            place(label.visual(), left, y - height / 2.0)?;
            children.InsertAtTop(label.visual())?;
            faces.push(label.visual().cast()?);
            left += width + gap;
        }
        self.knobs.push(Knob {
            press,
            area,
            radius,
            back,
            faces,
            fill,
        });
        Ok(())
    }

    /// Buttons of one height side by side over the width of `row`.
    fn row(
        &mut self,
        ctx: &Ctx,
        row: Area,
        buttons: &[(Press, Option<char>, String, Fill)],
    ) -> Result<()> {
        let gap = ctx.px(ctx.tokens.space[1]);
        let count = buttons.len().max(1) as f32;
        let width = (row.width - (count - 1.0) * gap) / count;
        for (index, (press, icon, words, fill)) in buttons.iter().enumerate() {
            let left = (row.left + index as f32 * (width + gap)).round();
            let area = Area {
                left,
                width: width.floor(),
                ..row
            };
            self.knob(ctx, *press, area, (*icon, words), *fill)?;
        }
        Ok(())
    }

    /// The card on the right: a round icon beside two lines. A button if it is
    /// given something to do.
    fn card(
        &mut self,
        ctx: &Ctx,
        area: Area,
        glyph: char,
        lines: (&str, &str),
        press: Option<Press>,
    ) -> Result<()> {
        let t = &ctx.tokens;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = surface(ctx, area, radius, Fill::Tile)?;
        let children = self.right.Children()?;
        children.InsertAtTop(&back.visual)?;
        let mut faces: Vec<Visual> = Vec::new();
        let mut put = |visual: Visual| -> Result<()> {
            children.InsertAtTop(&visual)?;
            faces.push(visual);
            Ok(())
        };
        let inset = ctx.px(t.space[3]);
        let side = ctx.px(DISC);
        let (_, middle) = area.middle();
        let round = Area {
            left: area.left + inset,
            top: (middle - side / 2.0).round(),
            width: side,
            height: side,
        };
        let disc = surface(ctx, round, side / 2.0, Fill::Soft)?;
        put(disc.visual.cast()?)?;
        let centered = |icon: char, at: (f32, f32), ink| -> Result<TextVisual> {
            let picture = ctx.label(&icon.to_string(), TypeToken::IconToggle, ink, None)?;
            let (width, height) = picture.size();
            place(picture.visual(), at.0 - width / 2.0, at.1 - height / 2.0)?;
            Ok(picture)
        };
        let picture = centered(glyph, round.middle(), ctx.primary())?;
        put(picture.visual().cast()?)?;
        let left = round.left + side + ctx.px(t.space[2]);
        let end = area.left + area.width - inset;
        let room = (end - left - ctx.px(t.space[5])).max(0.0) / ctx.scale;
        let title = ctx.label(lines.0, TypeToken::Title, ctx.primary(), Some(room))?;
        let under = ctx.label(lines.1, TypeToken::Caption, ctx.secondary(), Some(room))?;
        let top = middle - (title.size().1 + under.size().1) / 2.0;
        place(title.visual(), left, top)?;
        place(under.visual(), left, top + title.size().1)?;
        put(title.visual().cast()?)?;
        put(under.visual().cast()?)?;
        if let Some(press) = press {
            let at = (end - ctx.px(t.space[1]), middle);
            put(centered(PLAY, at, ctx.secondary())?.visual().cast()?)?;
            self.knobs.push(Knob {
                press,
                area,
                radius,
                back,
                faces,
                fill: Fill::Tile,
            });
        }
        Ok(())
    }

    /// The dial's tile, its light and its ring, with `fraction` of it left or
    /// closed.
    fn ring(&mut self, ctx: &Ctx, tile: Area, fraction: Option<f32>) -> Result<()> {
        let t = &ctx.tokens;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = surface(ctx, tile, radius, Fill::Tile)?;
        let children = self.left.Children()?;
        children.InsertAtTop(&back.visual)?;
        let light = Glow::new(ctx.compositor, ctx.accent, LIGHT)?;
        light.set(tile.width, tile.height, radius)?;
        light.put(tile.width / 2.0, tile.height / 2.0)?;
        light.reach(tile.width * 0.62, 0)?;
        place(&light.visual, tile.left, tile.top)?;
        children.InsertAtTop(&light.visual)?;
        let side = ctx.px(RING);
        let track = (t.color.track.color, t.color.track.opacity);
        let ink = t.color.ink.primary;
        let near = if t.color.glass.touch.on() {
            ctx.accent.lifted(ink, CLEAR)
        } else {
            ctx.accent
        };
        let far = near.lifted(ink, (near.lightness() + SHEEN).min(1.0));
        let fill = (near, far);
        let dial = Dial::new(ctx.compositor, side, ctx.px(STROKE), track, fill)?;
        let (x, y) = tile.middle();
        place(&dial.visual, x - side / 2.0, y - side / 2.0)?;
        children.InsertAtTop(&dial.visual)?;
        match fraction {
            Some(fraction) => dial.set(fraction)?,
            None => dial.fill()?,
        }
        self.dial = Some(dial);
        Ok(())
    }

    /// The parts of the length in the middle of the dial, with their arrows.
    fn parts(&mut self, ctx: &Ctx, shown: &Shown, middle: (f32, f32)) -> Result<()> {
        let parts = fields(shown.chosen);
        let style = if parts.len() > 2 {
            TypeToken::DisplayMd
        } else {
            TypeToken::DisplayXl
        };
        let mut labels = Vec::new();
        for (field, count) in parts {
            let entry = shown.entry.as_ref().filter(|(typed, _)| *typed == field);
            // The old number stays, muted, until something is typed.
            let (text, ink) = match entry {
                Some((_, digits)) if !digits.is_empty() => (digits.clone(), ctx.primary()),
                Some(_) => (format!("{count:02}"), ctx.secondary()),
                None => (format!("{count:02}"), ctx.primary()),
            };
            let label = ctx.label(&text, style, ink, None)?;
            labels.push((field, entry.is_some(), label));
        }
        let colon = || ctx.label(":", style, ctx.secondary(), None);
        let between = colon()?.size().0 + 2.0 * ctx.px(ctx.tokens.space[0]);
        let count = labels.len() as f32;
        let whole =
            labels.iter().map(|(.., label)| label.size().0).sum::<f32>() + (count - 1.0) * between;
        let mut x = middle.0 - whole / 2.0;
        let (wide, tall) = (ctx.px(ARROW.0), ctx.px(ARROW.1));
        for (index, (field, typing, label)) in labels.into_iter().enumerate() {
            let (width, height) = label.size();
            if index > 0 {
                let colon = colon()?;
                let left = x - (between + colon.size().0) / 2.0;
                place(colon.visual(), left, middle.1 - height / 2.0)?;
                self.left.Children()?.InsertAtTop(colon.visual())?;
            }
            // Never into the part beside it.
            let reach = (width + between).min(wide.max(width));
            let area = Area {
                left: (x + (width - reach) / 2.0).round(),
                top: (middle.1 - height / 2.0).round(),
                width: reach.floor(),
                height,
            };
            let fill = if typing { Fill::Soft } else { Fill::Bare };
            self.knob(ctx, Press::Type(field), area, (None, ""), fill)?;
            if let Some(knob) = self.knobs.last_mut() {
                knob.faces.push(label.visual().cast()?);
            }
            place(label.visual(), x, middle.1 - height / 2.0)?;
            self.left.Children()?.InsertAtTop(label.visual())?;
            for (glyph, way, top) in [(UP, 1, area.top - tall), (DOWN, -1, area.top + height)] {
                let arrow = Area {
                    top,
                    height: tall,
                    ..area
                };
                self.knob(
                    ctx,
                    Press::Step(field, way),
                    arrow,
                    (Some(glyph), ""),
                    Fill::Bare,
                )?;
            }
            self.parts.push((
                field,
                Area {
                    top: area.top - tall,
                    height: height + 2.0 * tall,
                    ..area
                },
            ));
            x += width + between;
        }
        Ok(())
    }

    fn idle(&mut self, ctx: &Ctx, shown: &Shown, tile: Area, rows: [Area; 3]) -> Result<()> {
        self.ring(ctx, tile, None)?;
        self.parts(ctx, shown, tile.middle())?;
        let presets: Vec<_> = shown
            .presets
            .iter()
            .map(|&length| {
                let fill = if length == shown.chosen {
                    Fill::Soft
                } else {
                    Fill::Tile
                };
                (Press::Choose(length), None, words(length), fill)
            })
            .collect();
        let [first, mut second, third] = rows;
        if presets.is_empty() {
            second.height += second.top - first.top;
            second.top = first.top;
        }
        self.row(ctx, first, &presets)?;
        let start = (Press::Start, Some(PLAY), "Start".to_owned(), Fill::Solid);
        self.row(ctx, second, &[start])?;
        let mut about = words(shown.focus);
        if shown.quiet {
            about += " with Do not disturb";
        }
        self.card(ctx, third, FOCUS, ("Focus", &about), Some(Press::Focus))
    }

    fn running(&mut self, ctx: &Ctx, run: &Run, tile: Area, rows: [Area; 3]) -> Result<()> {
        let now = timer_now();
        self.ring(ctx, tile, Some(run.fraction(now)))?;
        if let Some(dial) = &self.dial
            && !run.paused()
            && !ctx.tokens.motion.reduced
        {
            dial.drain(run.fraction(now), run.left(now))?;
        }
        let ink = if run.paused() {
            ctx.secondary()
        } else {
            ctx.primary()
        };
        let text = ctx.label(&clock(run.left(now)), TypeToken::DisplayXl, ink, None)?;
        let middle = tile.middle();
        let children = self.left.Children()?;
        children.InsertAtTop(text.visual())?;
        let whole = format!("of {}", words(Duration::from_millis(run.length)));
        let under = ctx.label(&whole, TypeToken::Caption, ctx.secondary(), None)?;
        let (width, _) = under.size();
        let y = middle.1 + text.size().1 / 2.0;
        place(under.visual(), middle.0 - width / 2.0, y)?;
        children.InsertAtTop(under.visual())?;
        let time = Time { text, middle };
        center(&time)?;
        self.time = Some(time);

        let [first, second, third] = rows;
        let others = [
            (Press::Extend, Some(MORE), "1 min".to_owned(), Fill::Tile),
            (Press::Stop, Some(STOP), "Stop".to_owned(), Fill::Tile),
        ];
        self.row(ctx, first, &others)?;
        let pause = if run.paused() {
            (Press::Resume, Some(PLAY), "Resume".to_owned(), Fill::Solid)
        } else {
            (Press::Pause, Some(PAUSE), "Pause".to_owned(), Fill::Solid)
        };
        self.row(ctx, second, &[pause])?;
        let name = match run.purpose {
            Purpose::Timer => "Timer",
            Purpose::Focus => "Focus",
            Purpose::Break => "Break",
        };
        let about = match run.phase {
            Phase::Paused(_) => "Paused".to_owned(),
            Phase::Running(ends) => {
                ends_at(ctx, ends).map_or_else(String::new, |at| format!("Ends at {at}"))
            }
        };
        self.card(ctx, third, icon(run.purpose), (name, &about), None)
    }

    fn build(&mut self, ctx: &Ctx, shown: &Shown) -> Result<()> {
        let before = self.shown.as_ref().map(|shown| shown.run.is_some());
        self.wipe()?;
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let gap = ctx.px(t.island.gap);
        let size = &t.size.expanded;
        // Above the carousel's dots.
        let below = ctx.px(t.indicator.dot + t.space[1]);
        let tile = Area {
            left: padding,
            top: padding,
            width: ctx.px(LEFT),
            height: ctx.px(size.min_height) - 2.0 * padding - below,
        };
        let left = tile.left + tile.width + gap;
        let (small, large) = (ctx.px(SMALL), ctx.px(LARGE));
        let row = |top: f32, height: f32| Area {
            left,
            top,
            width: ctx.px(size.width) - padding - left,
            height,
        };
        let second = padding + small + gap;
        let third = second + large + gap;
        let rows = [
            row(padding, small),
            row(second, large),
            row(third, tile.top + tile.height - third),
        ];
        match &shown.run {
            Some(run) => self.running(ctx, run, tile, rows)?,
            None => self.idle(ctx, shown, tile, rows)?,
        }
        // Started or over: the new content comes in, in place.
        if before.is_some_and(|before| before != shown.run.is_some()) {
            self.arrive(ctx)?;
        }
        Ok(())
    }

    fn arrive(&self, ctx: &Ctx) -> Result<()> {
        let motion = &ctx.tokens.motion;
        let fade = motion.duration.base;
        for page in [&self.left, &self.right] {
            anim::ease(page, "Opacity", Some(0.0), 1.0, 0, fade)?;
        }
        let Some(dial) = &self.dial else {
            return Ok(());
        };
        let from = motion.content.in_scale_from;
        for axis in ["Scale.X", "Scale.Y"] {
            anim::spring_from(&dial.visual, axis, from, 1.0, motion.spring.pop)?;
        }
        Ok(())
    }

    /// Keeps the digits, and without motion the ring, up with the time.
    fn keep_up(&mut self, ctx: &Ctx) -> Result<()> {
        let Some(run) = self.shown.as_ref().and_then(|shown| shown.run) else {
            return Ok(());
        };
        let now = timer_now();
        if let Some(time) = &mut self.time {
            let ink = if run.paused() {
                ctx.secondary()
            } else {
                ctx.primary()
            };
            let left = clock(run.left(now));
            if ctx.set_label(&mut time.text, &left, TypeToken::DisplayXl, ink)? {
                center(time)?;
            }
        }
        if ctx.tokens.motion.reduced
            && let Some(dial) = &self.dial
        {
            dial.set(run.fraction(now))?;
        }
        Ok(())
    }

    fn redraw(&mut self, ctx: &Ctx) {
        if let Err(err) = self.update(ctx) {
            log::warn!("timer view: {err}");
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<&Knob> {
        self.knobs.iter().find(|knob| knob.area.holds(x, y))
    }

    fn choose(&mut self, ctx: &Ctx, length: Duration) -> Option<Action> {
        self.chosen = Some(length);
        self.redraw(ctx);
        Some(Action::Handled)
    }

    fn step(&mut self, ctx: &Ctx, field: Field, notches: i32) -> Option<Action> {
        self.take(ctx);
        let length = stepped(self.chosen(ctx), field, notches);
        self.choose(ctx, length)
    }

    /// What was typed becomes the length.
    fn take(&mut self, ctx: &Ctx) {
        if let Some((field, digits)) = self.entry.take() {
            self.chosen = Some(typed(self.chosen(ctx), field, &digits));
        }
    }

    /// Types into `field` from here on.
    fn enter(&mut self, ctx: &Ctx, field: Field) {
        self.take(ctx);
        self.entry = Some((field, String::new()));
    }
}

impl Page for Timer {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, ctx: &Ctx) -> f32 {
        ctx.tokens.size.expanded.min_height
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        // Drawn only while looked at, so it costs nothing otherwise.
        if !self.open {
            if self.shown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        }
        // One started from elsewhere, or switched off while typing.
        if ctx.store.timer.is_active() {
            self.entry = None;
        }
        let wanted = self.wanted(ctx);
        if self.shown.as_ref() == Some(&wanted) {
            return self.keep_up(ctx);
        }
        self.build(ctx, &wanted)?;
        self.shown = Some(wanted);
        Ok(())
    }

    /// The accent is written into the ring and into the ink on it.
    fn restyle(&mut self) {
        self.shown = None;
    }

    fn rest(&mut self) {
        self.entry = None;
    }

    fn tiles(&self) -> Vec<Visual> {
        [&self.left, &self.right]
            .into_iter()
            .flat_map(|page| page.cast())
            .collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        let Some(press) = self.at(x, y).map(|knob| knob.press) else {
            // Beside everything: what was typed stands.
            self.entry.as_ref()?;
            self.take(ctx);
            return Some(Action::Redraw);
        };
        let focus = ctx.config.widgets.timer.focus.0;
        let command = match press {
            Press::Step(field, way) => return self.step(ctx, field, way),
            Press::Type(field) => {
                self.enter(ctx, field);
                return Some(Action::Redraw);
            }
            Press::Choose(length) => {
                self.entry = None;
                return self.choose(ctx, length);
            }
            Press::Start => {
                self.take(ctx);
                Command::Start(Purpose::Timer, self.chosen(ctx))
            }
            Press::Focus => {
                self.entry = None;
                Command::Start(Purpose::Focus, focus)
            }
            Press::Pause => Command::Pause,
            Press::Resume => Command::Resume,
            Press::Extend => Command::Extend(Duration::from_secs(60)),
            Press::Stop => Command::Stop,
        };
        Some(Action::Timer(command))
    }

    fn typing(&self) -> bool {
        self.entry.is_some()
    }

    fn key(&mut self, ctx: &Ctx, key: char) -> Option<Action> {
        let length = self.chosen(ctx);
        let (field, digits) = self.entry.as_mut()?;
        let field = *field;
        match key {
            '\r' => {
                self.take(ctx);
                let start = Command::Start(Purpose::Timer, self.chosen(ctx));
                return Some(Action::Timer(start));
            }
            '\u{1b}' => self.entry = None,
            '\u{8}' => {
                digits.pop();
            }
            // On to the next part, as in a time field of Windows.
            '\t' | ':' | '.' | ' ' => {
                let length = typed(length, field, digits);
                self.enter(ctx, field.next(length));
            }
            digit if digit.is_ascii_digit() && digits.len() < field.digits() => digits.push(digit),
            _ => return None,
        }
        Some(Action::Redraw)
    }

    fn wheel(&mut self, ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<Action> {
        let (field, _) = *self.parts.iter().find(|(_, area)| area.holds(x, y))?;
        // A touchpad sends parts of a notch; each still moves one step.
        let notches = match delta / NOTCH {
            0 => delta.signum(),
            whole => whole,
        };
        self.step(ctx, field, notches)
    }

    fn touch(&self, _ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let knob = self.at(x, y)?;
        let area = knob.area;
        let rect = (area.left, area.top, area.width, area.height);
        let spot = Spot::new(rect, knob.radius).with(&knob.back.visual, (0.0, 0.0));
        let faces = knob.faces.iter();
        Some(faces.fold(spot, |spot, face| spot.with(face, (0.0, 0.0))))
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        for knob in &self.knobs {
            let rest = match knob.fill {
                Fill::Bare => 0.0,
                Fill::Tile => tile.opacity,
                // On the accent, which stays.
                Fill::Soft | Fill::Solid => continue,
            };
            let over = at.is_some_and(|(x, y)| knob.area.holds(x, y));
            let opacity = if over { tile.hover_opacity } else { rest };
            if let Err(err) = knob.back.set_color(tile.color, opacity) {
                log::warn!("timer view: {err}");
            }
        }
    }
}
