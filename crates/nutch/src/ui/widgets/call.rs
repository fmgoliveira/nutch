//! The call chip (`docs/DESIGN.md#call-mode`): the microphone and the call's
//! length. It takes the centre slot while a call is on, and a click mutes.

use std::time::Instant;

use nutch_core::action::Action;
use nutch_core::call::timer;
use nutch_core::clock::Tick;
use nutch_core::hit::Button;
use nutch_core::store::Level;
use nutch_core::text::TypeToken;
use nutch_render::draw::v2;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::hud;
use crate::ui::{Ctx, container, place};

pub struct Chip {
    root: ContainerVisual,
    icon: TextVisual,
    time: TextVisual,
}

impl Chip {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let time = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(time.visual())?;
        Ok(Self { root, icon, time })
    }
}

impl Item for Chip {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(call) = &ctx.store.call else {
            return Ok(0.0);
        };
        let state = &ctx.tokens.color.state;
        let (glyph, color) = (
            hud::microphone(Level {
                percent: 100,
                muted: call.muted,
            }),
            if call.muted { state.crit } else { state.good },
        );
        ctx.set_label(
            &mut self.icon,
            &glyph.to_string(),
            TypeToken::Icon,
            (color, 1.0),
        )?;
        let show = ctx.config.widgets.call.show_timer;
        self.time.visual().SetIsVisible(show)?;
        let (icon_width, icon_height) = self.icon.size();
        let mut width = icon_width;
        let mut height = icon_height;
        if show {
            let length = timer(Instant::now().saturating_duration_since(call.started));
            ctx.set_label(&mut self.time, &length, TypeToken::Compact, ctx.primary())?;
            let (time_width, time_height) = self.time.size();
            height = height.max(time_height);
            // `docs/DESIGN.md#components`, Glyph: 8 px between icon and value.
            width += ctx.px(ctx.tokens.space[1]) + time_width;
            place(
                self.time.visual(),
                width - time_width,
                (height - time_height) / 2.0,
            )?;
        }
        place(self.icon.visual(), 0.0, (height - icon_height) / 2.0)?;
        self.root.SetSize(v2(width, height))?;
        Ok(width)
    }

    fn takes_over(&self, ctx: &Ctx) -> bool {
        ctx.store.call.is_some()
    }

    fn tick(&self, ctx: &Ctx) -> Option<Tick> {
        (ctx.store.call.is_some() && ctx.config.widgets.call.show_timer).then_some(Tick::Second)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        (button == Button::Left).then_some(Action::ToggleCallMute)
    }
}
