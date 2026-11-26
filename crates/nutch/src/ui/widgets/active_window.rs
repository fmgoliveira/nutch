//! `active_window`: icon and title of the window in front; right-click shows
//! its class, executable and handle instead.

use std::sync::Arc;

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::store::{ActiveWindow, Pixels};
use nutch_core::text::{TypeToken, shorten};
use nutch_render::draw::{Bitmap, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, SpriteVisual};
use windows::core::Result;

use crate::ui::{Ctx, container, place};

/// As in the YASB setup: `max_length` of the title.
const MAX_CHARS: usize = 36;
/// `docs/DESIGN.md#components`: space between an icon and its value.
const GAP: f32 = 8.0;

pub struct Window {
    root: ContainerVisual,
    label: TextVisual,
    icon: Option<(Arc<Pixels>, SpriteVisual)>,
    alt: bool,
}

impl Window {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let label = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(label.visual())?;
        Ok(Self {
            root,
            label,
            icon: None,
            alt: false,
        })
    }

    fn set_icon(&mut self, ctx: &Ctx, pixels: Option<&Arc<Pixels>>) -> Result<()> {
        let same = match (&self.icon, pixels) {
            (Some((shown, _)), Some(wanted)) => Arc::ptr_eq(shown, wanted),
            (None, None) => true,
            _ => false,
        };
        if same {
            return Ok(());
        }
        if let Some((_, visual)) = self.icon.take() {
            self.root.Children()?.Remove(&visual)?;
        }
        if let Some(pixels) = pixels {
            let side = ctx.px(ctx.tokens.icon.size);
            let bitmap = Bitmap::new(ctx.graphics, ctx.compositor, pixels, side, side, 0.0)?;
            self.root.Children()?.InsertAtTop(&bitmap.visual)?;
            self.icon = Some((pixels.clone(), bitmap.visual));
        }
        Ok(())
    }
}

fn text(window: &ActiveWindow, alt: bool) -> String {
    if alt {
        format!("{}  {}  {:#x}", window.class, window.exe, window.handle)
    } else {
        shorten(&window.title, MAX_CHARS)
    }
}

impl super::Item for Window {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(window) = ctx.store.window.as_ref().filter(|w| !w.title.is_empty()) else {
            self.set_icon(ctx, None)?;
            return Ok(0.0);
        };
        self.set_icon(ctx, window.icon.as_ref())?;
        ctx.set_label(
            &mut self.label,
            &text(window, self.alt),
            TypeToken::Compact,
            ctx.primary(),
        )?;
        let (width, height) = self.label.size();
        let side = ctx.px(ctx.tokens.icon.size);
        let height = height.max(side);
        let mut x = 0.0;
        if let Some((_, visual)) = &self.icon {
            place(visual, 0.0, (height - side) / 2.0)?;
            x = side + ctx.px(GAP);
        }
        place(self.label.visual(), x, (height - self.label.size().1) / 2.0)?;
        self.root.SetSize(v2(x + width, height))?;
        Ok(x + width)
    }

    fn click(&mut self, _ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        (button == Button::Right).then(|| {
            self.alt = !self.alt;
            Action::Redraw
        })
    }
}
