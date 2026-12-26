//! The timer's chip beside the clock: the time left while a timer runs (D54).
//! A click opens the Timer view and a middle click pauses. The island ticks for
//! it only while it is on screen ([`crate::island_window`]).

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_core::timer::{Command, Purpose, clock};
use nutch_render::draw::v2;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::app::timer_now;
use crate::ui::{Ctx, container, place};

pub const TIMER: char = '\u{E916}';
pub const FOCUS: char = '\u{E708}';
pub const BREAK: char = '\u{EC32}';

/// The glyph of what the time is for.
pub fn icon(purpose: Purpose) -> char {
    match purpose {
        Purpose::Timer => TIMER,
        Purpose::Focus => FOCUS,
        Purpose::Break => BREAK,
    }
}

pub struct Chip {
    root: ContainerVisual,
    icon: TextVisual,
    time: TextVisual,
    paused: bool,
}

impl Chip {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let time = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(time.visual())?;
        Ok(Self {
            root,
            icon,
            time,
            paused: false,
        })
    }
}

impl Item for Chip {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let run = ctx.store.timer.run;
        let Some(run) = run.filter(|_| ctx.config.widgets.timer.enabled) else {
            return Ok(0.0);
        };
        self.paused = run.paused();
        let ink = if self.paused {
            ctx.secondary()
        } else {
            ctx.primary()
        };
        let glyph = icon(run.purpose).to_string();
        ctx.set_label(&mut self.icon, &glyph, TypeToken::Icon, ink)?;
        let left = clock(run.left(timer_now()));
        ctx.set_label(&mut self.time, &left, TypeToken::Compact, ink)?;
        let (icon_width, icon_height) = self.icon.size();
        let (time_width, time_height) = self.time.size();
        let height = icon_height.max(time_height);
        // `docs/DESIGN.md#components`, Glyph: 8 px between icon and value.
        let width = icon_width + ctx.px(ctx.tokens.space[1]) + time_width;
        place(self.icon.visual(), 0.0, (height - icon_height) / 2.0)?;
        place(
            self.time.visual(),
            width - time_width,
            (height - time_height) / 2.0,
        )?;
        self.root.SetSize(v2(width, height))?;
        Ok(width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        match button {
            Button::Left => Some(Action::ShowView(View::Timer)),
            Button::Middle if self.paused => Some(Action::Timer(Command::Resume)),
            Button::Middle => Some(Action::Timer(Command::Pause)),
            Button::Right => None,
        }
    }
}
