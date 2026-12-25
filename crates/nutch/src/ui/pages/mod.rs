//! The expanded views. Each is one page of the pager.

pub mod apps;
mod calendar;
mod call;
mod claude;
mod controls;
mod detail;
mod home;
pub mod inbox;
mod manage;
mod phone;
mod phone_card;
mod sheet;
pub mod shelf;
mod system;
mod tile;
mod timer;
pub mod tray;
mod weather;

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Ctx;
use super::touch::Spot;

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

    /// The accent changed. Fills follow by themselves; text in the accent, or
    /// chosen to read on it, is drawn again.
    fn restyle(&mut self) {}

    /// The island is no longer expanded.
    fn rest(&mut self) {}

    /// The parts that come in one after another when the island opens.
    fn tiles(&self) -> Vec<Visual>;

    /// The id of what pressing and moving at `(x, y)` would drag out.
    fn drags(&self, _x: f32, _y: f32) -> Option<u64> {
        None
    }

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

    /// The button, row or card at `(x, y)`, for the glass to answer the pointer
    /// (see [`super::touch`]). A slider answers by itself.
    fn touch(&self, _ctx: &Ctx, _x: f32, _y: f32) -> Option<Spot> {
        None
    }

    /// The wheel over something that takes it for itself, such as a slider.
    fn wheel(&mut self, _ctx: &Ctx, _x: f32, _y: f32, _delta: i32) -> Option<Action> {
        None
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
        View::Tray => Box::new(tray::Tray::new(ctx)?),
        View::Claude => Box::new(claude::Claude::new(ctx)?),
        View::Call => Box::new(call::Call::new(ctx)?),
        View::Phone => Box::new(phone::Phone::new(ctx)?),
        View::Shelf => Box::new(shelf::Shelf::new(ctx)?),
        View::Apps => Box::new(apps::Apps::new(ctx)?),
        View::Timer => Box::new(timer::Timer::new(ctx)?),
    })
}
