//! A badge: an icon with an accent dot, shown only while there is something to
//! look at. A click opens the Inbox.

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_render::draw::{Panel, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`: the diameter of a badge.
const DOT: f32 = 6.0;
const BELL: char = '\u{EA8F}';
const DOWNLOAD: char = '\u{E896}';

#[derive(Clone, Copy)]
pub enum Kind {
    Notifications,
    Updates,
}

pub struct Badge {
    kind: Kind,
    root: ContainerVisual,
    icon: TextVisual,
    dot: Panel,
}

impl Badge {
    pub fn new(ctx: &Ctx, kind: Kind) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let side = ctx.px(DOT);
        let dot = Panel::new(ctx.compositor, side, side, side / 2.0, ctx.accent, 1.0)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(&dot.visual)?;
        Ok(Self {
            kind,
            root,
            icon,
            dot,
        })
    }
}

impl Item for Badge {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let (glyph, lit) = match self.kind {
            Kind::Notifications => (BELL, ctx.store.unread),
            Kind::Updates => (
                DOWNLOAD,
                ctx.store.updates.values().any(|list| !list.is_empty()),
            ),
        };
        if !lit {
            return Ok(0.0);
        }
        ctx.set_label(
            &mut self.icon,
            &glyph.to_string(),
            TypeToken::Icon,
            ctx.primary(),
        )?;
        let side = ctx.px(ctx.tokens.icon.size);
        let dot = ctx.px(DOT);
        // The dot reaches a little past the icon's top right.
        let overhang = (dot / 2.0).floor();
        self.dot.set_color(ctx.accent, 1.0)?;
        place(self.icon.visual(), 0.0, overhang)?;
        place(&self.dot.visual, side - dot + overhang, 0.0)?;
        // The icon stays centered on the row.
        let width = side + overhang;
        self.root.SetSize(v2(width, side + 2.0 * overhang))?;
        Ok(width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        // Both kinds are summed up in the Inbox.
        (button == Button::Left).then_some(Action::ShowView(View::Inbox))
    }
}
