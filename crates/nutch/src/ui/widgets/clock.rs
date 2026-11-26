//! `clock`: the time in `widgets.clock.format`; right-click toggles
//! `alt_format`.

use chrono::Local;
use nutch_core::action::Action;
use nutch_core::clock::{self, Tick};
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_render::draw::v2;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container};

pub struct Clock {
    root: ContainerVisual,
    label: TextVisual,
    alt: bool,
}

impl Clock {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let label = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(label.visual())?;
        Ok(Self {
            root,
            label,
            alt: false,
        })
    }

    fn format<'a>(&self, ctx: &'a Ctx) -> &'a str {
        let clock = &ctx.config.widgets.clock;
        if self.alt {
            &clock.alt_format
        } else {
            &clock.format
        }
    }
}

impl Item for Clock {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let text = Local::now().format(self.format(ctx)).to_string();
        ctx.set_label(&mut self.label, &text, TypeToken::Compact, ctx.primary())?;
        let (width, height) = self.label.size();
        self.root.SetSize(v2(width, height))?;
        Ok(width)
    }

    fn tick(&self, ctx: &Ctx) -> Option<Tick> {
        Some(clock::tick(self.format(ctx)))
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        (button == Button::Right).then(|| {
            self.alt = !self.alt;
            Action::Redraw
        })
    }
}
