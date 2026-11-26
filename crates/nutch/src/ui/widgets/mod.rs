//! The widgets of the compact slots.

use nutch_core::action::Action;
use nutch_core::hit::Button;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Ctx;

/// One entry of a compact slot.
pub trait Item {
    /// Sized by [`Item::update`]; the slot positions it.
    fn visual(&self) -> &ContainerVisual;

    /// Redraws what changed. Returns the width in pixels; 0 hides the widget.
    fn update(&mut self, ctx: &Ctx) -> Result<f32>;

    /// Whether this widget replaces the rest of its slot just now.
    fn takes_over(&self, _ctx: &Ctx) -> bool {
        false
    }

    /// A button released `x` pixels into the widget. `None` leaves the click to
    /// the island.
    fn click(&mut self, _ctx: &Ctx, _button: Button, _x: f32) -> Option<Action> {
        None
    }
}

/// The widget of a name used in a profile; `None` for names nothing draws yet.
pub fn create(_ctx: &Ctx, _name: &str) -> Option<Result<Box<dyn Item>>> {
    None
}
