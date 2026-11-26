//! A widget that is one icon, optionally with a short value after it, and
//! settings pages behind middle-click. Wi-Fi, Bluetooth and the keyboard
//! language are all this.

use nutch_core::action::Action;
use nutch_core::bluetooth;
use nutch_core::hit::Button;
use nutch_core::network;
use nutch_core::text::TypeToken;
use nutch_core::tokens::Rgb;
use nutch_render::draw::v2;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

/// How far a count reaches into the icon's box: the Bluetooth glyph is much
/// narrower than it.
const OVERLAP: f32 = 1.0;

/// What to show right now.
pub struct Look {
    pub icon: Option<char>,
    pub value: String,
    pub color: (Rgb, f32),
}

/// Where a glyph widget gets its look and what its buttons do.
#[derive(Clone, Copy)]
pub enum Kind {
    Wifi,
    Bluetooth,
    Language,
}

pub struct Glyph {
    kind: Kind,
    root: ContainerVisual,
    icon: TextVisual,
    value: TextVisual,
}

impl Glyph {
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

    /// `None` hides the widget.
    fn look(&self, ctx: &Ctx) -> Option<Look> {
        match self.kind {
            Kind::Wifi => ctx.store.network.as_ref().map(|network| Look {
                icon: Some(network::glyph(network)),
                value: String::new(),
                color: ctx.secondary(),
            }),
            Kind::Bluetooth => {
                let state = ctx.store.bluetooth.as_ref()?;
                let on = state.radio_on?;
                let count = state.devices.len();
                if count == 0 && ctx.config.widgets.bluetooth.only_connected {
                    return None;
                }
                let track = ctx.tokens.color.track;
                Some(Look {
                    icon: Some(bluetooth::ICON),
                    value: if count > 0 {
                        count.to_string()
                    } else {
                        String::new()
                    },
                    // Off is faint, on is quiet, connected is bright.
                    color: match (on, count) {
                        (false, _) => (track.color, track.opacity),
                        (true, 0) => ctx.secondary(),
                        (true, _) => ctx.primary(),
                    },
                })
            }
            Kind::Language => {
                let language = ctx.store.language.as_ref()?;
                // Only worth showing when it is not the usual one, unless asked.
                if language.is_default() && !ctx.config.widgets.language.always_show {
                    return None;
                }
                Some(Look {
                    icon: None,
                    value: language.layout()?.code.clone(),
                    color: ctx.primary(),
                })
            }
        }
    }
}

impl Item for Glyph {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(look) = self.look(ctx) else {
            return Ok(0.0);
        };
        let side = ctx.px(ctx.tokens.icon.size);
        let mut width = 0.0;
        let mut height = side;
        self.icon.visual().SetIsVisible(look.icon.is_some())?;
        if let Some(icon) = look.icon {
            ctx.set_label(
                &mut self.icon,
                &icon.to_string(),
                TypeToken::Icon,
                look.color,
            )?;
            place(self.icon.visual(), 0.0, 0.0)?;
            width = side;
        }
        self.value.visual().SetIsVisible(!look.value.is_empty())?;
        if !look.value.is_empty() {
            ctx.set_label(&mut self.value, &look.value, TypeToken::Compact, look.color)?;
            if width > 0.0 {
                // The icon box has room of its own around the glyph.
                width -= ctx.px(OVERLAP);
            }
            let (text_width, text_height) = self.value.size();
            height = height.max(text_height);
            place(self.value.visual(), width, (height - text_height) / 2.0)?;
            width += text_width;
        }
        place(self.icon.visual(), 0.0, (height - side) / 2.0)?;
        self.root.SetSize(v2(width, height))?;
        Ok(width)
    }

    fn holds_open(&self) -> bool {
        matches!(self.kind, Kind::Wifi | Kind::Bluetooth)
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        match (self.kind, button) {
            (Kind::Wifi, Button::Middle) => Some(Action::Open("ms-settings:network".into())),
            (Kind::Bluetooth, Button::Left) => Some(Action::ToggleBluetooth),
            (Kind::Bluetooth, Button::Middle) => Some(Action::Open("ms-settings:bluetooth".into())),
            _ => None,
        }
    }
}
