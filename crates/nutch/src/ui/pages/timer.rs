//! The Timer view (D54): one card. Idle, it has the length with minus and plus
//! beside it, the presets, Start and Focus. Running or paused, the time left in
//! a ring that empties, with Pause or Resume, +1 min and Stop.
//!
//! Drawn only while the island is open. The ring is one animation over the time
//! left; the digits follow the island's clock.

use std::time::Duration;

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_core::timer::{Command, Purpose, Run, clock, stepped, words};
use nutch_core::tokens::Rgb;
use nutch_render::anim;
use nutch_render::draw::{Panel, Ring, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::app::timer_now;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, place};

/// The diameter of the minus and plus buttons and of the ring.
const STEP: f32 = 40.0;
const RING: f32 = 128.0;
/// The ring's stroke, in meter strokes.
const STROKE: f32 = 3.0;
/// A preset's pill, and the buttons under them.
const PILL: (f32, f32) = (88.0, 32.0);
const WIDE: (f32, f32) = (120.0, 36.0);
/// The room between the minus and plus buttons, for the time.
const TIME: f32 = 160.0;
const MINUS: char = '\u{E738}';
const PLUS: char = '\u{E710}';
/// The length offered while there is no preset.
const FIRST: Duration = Duration::from_secs(300);
/// One notch of a classic wheel.
const NOTCH: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Shorter,
    Longer,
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
}

struct Knob {
    press: Press,
    area: Area,
    back: Panel,
    face: TextVisual,
    /// Filled with the accent, so it keeps its color under the pointer.
    lit: bool,
}

/// What the card is drawn from; the time left is kept up apart from it.
#[derive(Clone, PartialEq)]
struct Shown {
    run: Option<Run>,
    chosen: Duration,
    presets: Vec<Duration>,
}

/// The time's text, and the point it is centered on.
struct Time {
    text: TextVisual,
    middle: (f32, f32),
}

pub struct Timer {
    root: ContainerVisual,
    shown: Option<Shown>,
    chosen: Option<Duration>,
    knobs: Vec<Knob>,
    time: Option<Time>,
    ring: Option<Ring>,
    /// Where the wheel changes the length.
    dial: Option<Area>,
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

impl Timer {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.min_height))?;
        let mut page = Self {
            root,
            shown: None,
            chosen: None,
            knobs: Vec::new(),
            time: None,
            ring: None,
            dial: None,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn wanted(&self, ctx: &Ctx) -> Shown {
        let presets: Vec<Duration> = ctx
            .config
            .widgets
            .timer
            .presets
            .iter()
            .map(|d| d.0)
            .collect();
        let first = presets.first().copied().unwrap_or(FIRST);
        Shown {
            run: ctx.store.timer.run,
            chosen: self.chosen.unwrap_or(first),
            presets,
        }
    }

    fn wipe(&mut self) -> Result<()> {
        self.shown = None;
        self.knobs.clear();
        self.time = None;
        self.ring = None;
        self.dial = None;
        self.root.Children()?.RemoveAll()
    }

    /// A button with words or a glyph centered on it.
    fn knob(
        &mut self,
        ctx: &Ctx,
        press: Press,
        area: Area,
        face: (&str, TypeToken),
        fill: Fill,
    ) -> Result<()> {
        let tile = &ctx.tokens.color.tile;
        let back = Panel::surface(
            ctx.compositor,
            area.width,
            area.height,
            area.height / 2.0,
            tile.color,
            tile.opacity,
        )?;
        let ink = match fill {
            Fill::Tile => ctx.primary(),
            Fill::Soft => {
                back.fill_with(&ctx.accents.soft)?;
                ctx.primary()
            }
            Fill::Solid => {
                back.fill_with(&ctx.accents.solid)?;
                on_accent(ctx)
            }
        };
        place(&back.visual, area.left, area.top)?;
        let text = ctx.label(face.0, face.1, ink, Some(area.width / ctx.scale))?;
        let (width, height) = text.size();
        place(
            text.visual(),
            area.left + (area.width - width) / 2.0,
            area.top + (area.height - height) / 2.0,
        )?;
        let children = self.root.Children()?;
        children.InsertAtTop(&back.visual)?;
        children.InsertAtTop(text.visual())?;
        self.knobs.push(Knob {
            press,
            area,
            back,
            face: text,
            lit: !matches!(fill, Fill::Tile),
        });
        Ok(())
    }

    /// Buttons of one size side by side, centered under the card's middle.
    fn row(
        &mut self,
        ctx: &Ctx,
        top: f32,
        size: (f32, f32),
        buttons: &[(Press, String, Fill)],
    ) -> Result<()> {
        let (width, height) = (ctx.px(size.0), ctx.px(size.1));
        let gap = ctx.px(ctx.tokens.space[1]);
        let count = buttons.len() as f32;
        let whole = count * width + (count - 1.0).max(0.0) * gap;
        let mut left = ((ctx.px(ctx.tokens.size.expanded.width) - whole) / 2.0).round();
        for (press, words, fill) in buttons {
            let area = Area {
                left,
                top,
                width,
                height,
            };
            self.knob(ctx, *press, area, (words, TypeToken::Body), *fill)?;
            left += width + gap;
        }
        Ok(())
    }

    fn time(&mut self, ctx: &Ctx, words: &str, middle: (f32, f32), muted: bool) -> Result<()> {
        let ink = if muted {
            ctx.secondary()
        } else {
            ctx.primary()
        };
        let text = ctx.label(words, TypeToken::DisplayLg, ink, None)?;
        self.root.Children()?.InsertAtTop(text.visual())?;
        let time = Time { text, middle };
        center(&time)?;
        self.time = Some(time);
        Ok(())
    }

    fn idle(&mut self, ctx: &Ctx, shown: &Shown, card: Area) -> Result<()> {
        let t = &ctx.tokens;
        let middle = card.left + card.width / 2.0;
        let step = ctx.px(STEP);
        let span = ctx.px(TIME);
        // The three rows and what is between them, centered on the card.
        let gap = ctx.px(t.space[3]);
        let rows = step + ctx.px(PILL.1) + ctx.px(WIDE.1) + 2.0 * gap;
        let top = card.top + ((card.height - rows) / 2.0).round();
        for (press, glyph, left) in [
            (Press::Shorter, MINUS, middle - span / 2.0 - step),
            (Press::Longer, PLUS, middle + span / 2.0),
        ] {
            let area = Area {
                left: left.round(),
                top,
                width: step,
                height: step,
            };
            let face = glyph.to_string();
            self.knob(ctx, press, area, (&face, TypeToken::Icon), Fill::Tile)?;
        }
        let length = clock(shown.chosen.as_millis() as u64);
        self.time(ctx, &length, (middle, top + step / 2.0), false)?;
        self.dial = Some(Area {
            left: middle - span / 2.0 - step,
            top,
            width: span + 2.0 * step,
            height: step,
        });
        let presets: Vec<_> = shown
            .presets
            .iter()
            .map(|&length| {
                let fill = if length == shown.chosen {
                    Fill::Soft
                } else {
                    Fill::Tile
                };
                (Press::Choose(length), words(length), fill)
            })
            .collect();
        let y = top + step + gap;
        self.row(ctx, y, PILL, &presets)?;
        let y = y + ctx.px(PILL.1) + gap;
        let buttons = [
            (Press::Start, "Start".to_owned(), Fill::Solid),
            (Press::Focus, "Focus".to_owned(), Fill::Tile),
        ];
        self.row(ctx, y, WIDE, &buttons)
    }

    fn running(&mut self, ctx: &Ctx, run: &Run, card: Area) -> Result<()> {
        let t = &ctx.tokens;
        let middle = card.left + card.width / 2.0;
        let side = ctx.px(RING);
        let top = card.top + ctx.px(t.space[2]);
        let track = (t.color.track.color, t.color.track.opacity);
        let stroke = ctx.px(t.stroke.meter * STROKE);
        let ring = Ring::new(ctx.compositor, side, stroke, track, ctx.accent)?;
        place(&ring.visual, middle - side / 2.0, top)?;
        // The circle begins at three o'clock; this one begins at the top.
        ring.visual
            .SetCenterPoint(anim::center_point(side / 2.0, side / 2.0))?;
        ring.visual.SetRotationAngleInDegrees(-90.0)?;
        self.root.Children()?.InsertAtTop(&ring.visual)?;
        let now = timer_now();
        ring.set(run.fraction(now), ctx.accent)?;
        if !run.paused() && !t.motion.reduced {
            ring.drain(run.fraction(now), run.left(now))?;
        }
        self.ring = Some(ring);

        let purpose = match run.purpose {
            Purpose::Timer => "Timer",
            Purpose::Focus => "Focus",
            Purpose::Break => "Break",
        };
        let under = ctx.label(purpose, TypeToken::Caption, ctx.secondary(), None)?;
        let time = top + side / 2.0 - under.size().1 / 2.0;
        self.time(ctx, &clock(run.left(now)), (middle, time), run.paused())?;
        let height = self.time.as_ref().map_or(0.0, |time| time.text.size().1);
        place(
            under.visual(),
            middle - under.size().0 / 2.0,
            time + height / 2.0,
        )?;
        self.root.Children()?.InsertAtTop(under.visual())?;

        let pause = if run.paused() {
            (Press::Resume, "Resume".to_owned(), Fill::Solid)
        } else {
            (Press::Pause, "Pause".to_owned(), Fill::Solid)
        };
        let buttons = [
            pause,
            (Press::Extend, "+1 min".to_owned(), Fill::Tile),
            (Press::Stop, "Stop".to_owned(), Fill::Tile),
        ];
        let y = top + side + ctx.px(t.space[2]);
        self.row(ctx, y, WIDE, &buttons)
    }

    fn build(&mut self, ctx: &Ctx, shown: &Shown) -> Result<()> {
        self.wipe()?;
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let size = &t.size.expanded;
        // Above the carousel's dots.
        let below = ctx.px(t.indicator.dot + t.space[1]);
        let card = Area {
            left: padding,
            top: padding,
            width: ctx.px(size.width) - 2.0 * padding,
            height: ctx.px(size.min_height) - 2.0 * padding - below,
        };
        let tile = &t.color.tile;
        let back = Panel::surface(
            ctx.compositor,
            card.width,
            card.height,
            ctx.px(t.radius.island_max - t.island.padding),
            tile.color,
            tile.opacity,
        )?;
        place(&back.visual, card.left, card.top)?;
        self.root.Children()?.InsertAtTop(&back.visual)?;
        match &shown.run {
            Some(run) => self.running(ctx, run, card),
            None => self.idle(ctx, shown, card),
        }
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
            if ctx.set_label(&mut time.text, &left, TypeToken::DisplayLg, ink)? {
                center(time)?;
            }
        }
        if ctx.tokens.motion.reduced
            && let Some(ring) = &self.ring
        {
            ring.set(run.fraction(now), ctx.accent)?;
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

    fn step(&mut self, ctx: &Ctx, notches: i32) -> Option<Action> {
        let length = stepped(self.wanted(ctx).chosen, notches);
        self.choose(ctx, length)
    }
}

/// How a button is filled.
#[derive(Clone, Copy)]
enum Fill {
    Tile,
    /// The preset that is chosen.
    Soft,
    /// The button that matters.
    Solid,
}

fn center(time: &Time) -> Result<()> {
    let (width, height) = time.text.size();
    place(
        time.text.visual(),
        time.middle.0 - width / 2.0,
        time.middle.1 - height / 2.0,
    )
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
        let wanted = self.wanted(ctx);
        if self.shown.as_ref() == Some(&wanted) {
            return self.keep_up(ctx);
        }
        self.root.SetSize(v2(
            ctx.px(ctx.tokens.size.expanded.width),
            ctx.px(ctx.tokens.size.expanded.min_height),
        ))?;
        self.build(ctx, &wanted)?;
        self.shown = Some(wanted);
        Ok(())
    }

    /// The accent is written into the ring and into the ink on it.
    fn restyle(&mut self) {
        self.shown = None;
    }

    fn tiles(&self) -> Vec<Visual> {
        self.root.cast().into_iter().collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        let press = self.at(x, y)?.press;
        let settings = &ctx.config.widgets.timer;
        let chosen = self.wanted(ctx).chosen;
        let command = match press {
            Press::Shorter => return self.step(ctx, -1),
            Press::Longer => return self.step(ctx, 1),
            Press::Choose(length) => return self.choose(ctx, length),
            Press::Start => Command::Start(Purpose::Timer, chosen),
            Press::Focus => Command::Start(Purpose::Focus, settings.focus.0),
            Press::Pause => Command::Pause,
            Press::Resume => Command::Resume,
            Press::Extend => Command::Extend(Duration::from_secs(60)),
            Press::Stop => Command::Stop,
        };
        Some(Action::Timer(command))
    }

    fn wheel(&mut self, ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<Action> {
        self.dial.filter(|dial| dial.holds(x, y))?;
        // A touchpad sends parts of a notch; each still moves one step.
        let notches = match delta / NOTCH {
            0 => delta.signum(),
            whole => whole,
        };
        self.step(ctx, notches)
    }

    fn touch(&self, _ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let knob = self.at(x, y)?;
        let area = knob.area;
        let rect = (area.left, area.top, area.width, area.height);
        Some(
            Spot::new(rect, area.height / 2.0)
                .with(&knob.back.visual, (0.0, 0.0))
                .with(knob.face.visual(), (0.0, 0.0)),
        )
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        for knob in self.knobs.iter().filter(|knob| !knob.lit) {
            let over = at.is_some_and(|(x, y)| knob.area.holds(x, y));
            let opacity = if over {
                tile.hover_opacity
            } else {
                tile.opacity
            };
            if let Err(err) = knob.back.set_color(tile.color, opacity) {
                log::warn!("timer view: {err}");
            }
        }
    }
}
