//! The expanded views. Each is one page of the pager.

mod calendar;
mod controls;
mod detail;
mod home;
pub mod inbox;
mod manage;
mod sheet;
mod system;
mod tile;
mod weather;

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::{Ctx, container, place};

/// One expanded view.
pub trait Page {
    /// As wide as the island and [`Page::height`] tall.
    fn visual(&self) -> &ContainerVisual;

    /// The island height this view wants, in device-independent pixels.
    fn height(&self, ctx: &Ctx) -> f32;

    /// Whether the island is open, told before every update, so that a view
    /// with much to draw can wait until somebody looks.
    fn set_open(&mut self, _open: bool) {}

    /// Redraws what changed.
    fn update(&mut self, ctx: &Ctx) -> Result<()>;

    /// The island is no longer expanded.
    fn rest(&mut self) {}

    /// The parts that come in one after another when the island opens.
    fn tiles(&self) -> Vec<Visual>;

    /// A button released at `(x, y)` pixels from the page's corner.
    fn click(&mut self, _ctx: &Ctx, _button: Button, _x: f32, _y: f32) -> Option<Action> {
        None
    }

    /// The left button went down at `(x, y)`. Something dragged, such as a
    /// slider, answers and then hears every move until the button is up.
    fn press(&mut self, _ctx: &Ctx, _x: f32, _y: f32) -> Option<Action> {
        None
    }

    /// The pointer moved while what [`Page::press`] took is held.
    fn drag(&mut self, _ctx: &Ctx, _x: f32) -> Option<Action> {
        None
    }

    /// The button is up again.
    fn release(&mut self) {}

    /// Whether a line is being typed into the view, which then wants the
    /// keyboard.
    fn typing(&self) -> bool {
        false
    }

    /// A character typed while [`Page::typing`]: Enter is `\r`, Backspace
    /// `\u{8}` and Esc `\u{1b}`.
    fn key(&mut self, _ctx: &Ctx, _key: char) -> Option<Action> {
        None
    }

    /// Where the pointer rests over the page, or `None` once it has left.
    fn hover(&mut self, _at: Option<(f32, f32)>) {}

    /// The wheel over something that takes it for itself, such as a slider.
    fn wheel(&mut self, _ctx: &Ctx, _x: f32, _y: f32, _delta: i32) -> Option<Action> {
        None
    }
}

/// A view whose contents are not built yet: a dim icon of what will be there.
pub struct Placeholder {
    pub root: ContainerVisual,
    icon: ContainerVisual,
}

impl Placeholder {
    pub fn new(ctx: &Ctx, view: View) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let (width, height) = (ctx.px(size.width), ctx.px(size.min_height));
        let root = container(ctx.compositor, width, height)?;
        let glyph = match view {
            View::Home => '\u{E80F}',
            View::Calendar => '\u{E787}',
            View::System => '\u{E9D9}',
            View::Controls => '\u{E9E9}',
            View::Tray => '\u{E8A9}',
            View::Inbox => '\u{EA8F}',
        };
        let label = ctx.label(
            &glyph.to_string(),
            TypeToken::IconToggle,
            (ctx.tokens.color.track.color, ctx.tokens.color.track.opacity),
            None,
        )?;
        let (w, h) = label.size();
        let icon = container(ctx.compositor, w, h)?;
        icon.Children()?.InsertAtTop(label.visual())?;
        place(&icon, (width - w) / 2.0, (height - h) / 2.0)?;
        root.Children()?.InsertAtTop(&icon)?;
        Ok(Self { root, icon })
    }
}

impl Page for Placeholder {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, ctx: &Ctx) -> f32 {
        ctx.tokens.size.expanded.min_height
    }

    fn update(&mut self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn tiles(&self) -> Vec<Visual> {
        self.icon.cast().into_iter().collect()
    }
}

/// The page of a view.
pub fn create(ctx: &Ctx, view: View) -> Result<Box<dyn Page>> {
    Ok(match view {
        View::Home => Box::new(home::Home::new(ctx)?),
        View::Calendar => Box::new(calendar::Month::new(ctx)?),
        View::System => Box::new(system::System::new(ctx)?),
        View::Controls => Box::new(controls::Controls::new(ctx)?),
        View::Inbox => Box::new(inbox::Inbox::new(ctx)?),
        _ => Box::new(Placeholder::new(ctx, view)?),
    })
}
