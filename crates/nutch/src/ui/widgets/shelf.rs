//! `shelf`: a glyph with the number of parked files. A click opens the Shelf
//! view; dragging it drags every file.

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_render::draw::v2;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

const SHELF: char = '\u{E7B8}';

pub struct Parked {
    root: ContainerVisual,
    icon: TextVisual,
    count: TextVisual,
}

impl Parked {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let count = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(count.visual())?;
        Ok(Self { root, icon, count })
    }
}

impl Item for Parked {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        if ctx.store.shelf.is_empty() {
            return Ok(0.0);
        }
        ctx.set_label(
            &mut self.icon,
            &SHELF.to_string(),
            TypeToken::Icon,
            ctx.primary(),
        )?;
        let files = ctx.store.shelf.len().to_string();
        ctx.set_label(&mut self.count, &files, TypeToken::Compact, ctx.primary())?;
        let (icon_width, icon_height) = self.icon.size();
        let (count_width, count_height) = self.count.size();
        let height = icon_height.max(count_height);
        // `docs/DESIGN.md#components`, Glyph: 8 px between icon and value.
        let width = icon_width + ctx.px(ctx.tokens.space[1]) + count_width;
        place(self.icon.visual(), 0.0, (height - icon_height) / 2.0)?;
        place(
            self.count.visual(),
            width - count_width,
            (height - count_height) / 2.0,
        )?;
        self.root.SetSize(v2(width, height))?;
        Ok(width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        (button == Button::Left).then_some(Action::ShowView(View::Shelf))
    }

    fn drags(&self) -> bool {
        true
    }
}
