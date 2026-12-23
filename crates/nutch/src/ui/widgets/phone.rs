//! `phone_battery`: a phone with its battery level, in the state color when it
//! is low. `phone_badge`: how many notifications the phone has. Both are gone
//! while the phone is out of reach, and a click opens what they stand for.

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use nutch_core::power::{CRITICAL, LOW};
use nutch_core::text::TypeToken;
use nutch_render::draw::v2;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

const PHONE: char = '\u{E8EA}';
const MESSAGE: char = '\u{E8BD}';

#[derive(Clone, Copy)]
pub enum Kind {
    Battery,
    Unread,
}

pub struct PhoneItem {
    kind: Kind,
    root: ContainerVisual,
    icon: TextVisual,
    value: TextVisual,
}

impl PhoneItem {
    pub fn new(ctx: &Ctx, kind: Kind) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let value = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(value.visual())?;
        Ok(Self {
            kind,
            root,
            icon,
            value,
        })
    }
}

impl Item for PhoneItem {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(phone) = ctx.store.phone.connected() else {
            return Ok(0.0);
        };
        let state = &ctx.tokens.color.state;
        let (icon, value, ink) = match self.kind {
            Kind::Battery => {
                let Some(battery) = phone.battery else {
                    return Ok(0.0);
                };
                let ink = match battery.percent {
                    _ if battery.charging => (state.good, 1.0),
                    p if p <= CRITICAL => (state.crit, 1.0),
                    p if p <= LOW => (state.warn, 1.0),
                    _ => ctx.primary(),
                };
                (PHONE, format!("{}%", battery.percent), ink)
            }
            Kind::Unread => {
                let count = phone.notifications.len();
                if count == 0 {
                    return Ok(0.0);
                }
                (MESSAGE, count.to_string(), ctx.primary())
            }
        };
        ctx.set_label(
            &mut self.icon,
            &icon.to_string(),
            TypeToken::Icon,
            ctx.primary(),
        )?;
        ctx.set_label(&mut self.value, &value, TypeToken::Compact, ink)?;
        let (icon_width, icon_height) = self.icon.size();
        let (value_width, value_height) = self.value.size();
        let height = icon_height.max(value_height);
        // `docs/DESIGN.md#components`, Glyph: 8 px between icon and value.
        let left = icon_width + ctx.px(ctx.tokens.space[1]);
        let width = left + value_width;
        place(self.icon.visual(), 0.0, (height - icon_height) / 2.0)?;
        place(self.value.visual(), left, (height - value_height) / 2.0)?;
        self.root.SetSize(v2(width, height))?;
        Ok(width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        let view = match self.kind {
            Kind::Battery => View::Phone,
            Kind::Unread => View::Inbox,
        };
        (button == Button::Left).then_some(Action::ShowView(view))
    }
}
