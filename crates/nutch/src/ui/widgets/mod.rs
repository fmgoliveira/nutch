//! The widgets of the compact slots.

mod active_window;
mod badge;
mod battery;
mod call;
mod claude;
mod clock;
mod glyph;
mod media;
mod phone;
mod privacy;
mod script;
mod shelf;
mod stat;
pub mod timer;
mod workspaces;

use nutch_core::action::Action;
use nutch_core::clock::Tick;
use nutch_core::hit::Button;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Ctx;
use super::touch::Spot;

/// A piece of a widget that answers the pointer by itself.
pub struct Part {
    pub visual: Visual,
    /// Its corner in the widget.
    pub origin: (f32, f32),
    /// What lights up, as (left, top, width, height) in the widget.
    pub rect: (f32, f32, f32, f32),
}

impl Part {
    /// The same for a widget whose corner is at `corner`.
    pub fn spot(self, corner: (f32, f32)) -> Spot {
        let (left, top, width, height) = self.rect;
        let rect = (corner.0 + left, corner.1 + top, width, height);
        let origin = (corner.0 + self.origin.0, corner.1 + self.origin.1);
        Spot::new(rect, height / 2.0).with_at(&self.visual, origin)
    }
}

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

    /// How often the widget needs an update on its own, if it shows the time.
    fn tick(&self, _ctx: &Ctx) -> Option<Tick> {
        None
    }

    /// Whether the widget has something to click, so that resting on it must
    /// not open the island.
    fn holds_open(&self) -> bool {
        false
    }

    /// The part at `x` pixels into a widget whose parts are clicked one by one;
    /// `Some(None)` between them. `None` when the widget is one control.
    fn part(&self, _ctx: &Ctx, _x: f32) -> Option<Option<Part>> {
        None
    }

    /// Whether resting on it tells what it shows, as the privacy dots do.
    fn explains(&self) -> bool {
        false
    }

    /// Whether pressing and moving it drags something out.
    fn drags(&self) -> bool {
        false
    }

    /// A button released `x` pixels into the widget. `None` leaves the click to
    /// the island.
    fn click(&mut self, _ctx: &Ctx, _button: Button, _x: f32) -> Option<Action> {
        None
    }
}

/// The widget of a name used in a profile; `None` for names nothing draws yet.
pub fn create(ctx: &Ctx, name: &str) -> Option<Result<Box<dyn Item>>> {
    fn boxed<W: Item + 'static>(widget: Result<W>) -> Result<Box<dyn Item>> {
        widget.map(|widget| Box::new(widget) as Box<dyn Item>)
    }
    match name {
        "language" => Some(boxed(glyph::Glyph::new(ctx, glyph::Kind::Language))),
        "bluetooth" => Some(boxed(glyph::Glyph::new(ctx, glyph::Kind::Bluetooth))),
        "wifi" => Some(boxed(glyph::Glyph::new(ctx, glyph::Kind::Wifi))),
        "battery" => Some(boxed(battery::BatteryItem::new(ctx))),
        "media" => Some(boxed(media::Bars::new(ctx))),
        "call" => Some(boxed(call::Chip::new(ctx))),
        "timer" => Some(boxed(timer::Chip::new(ctx))),
        "privacy" => Some(boxed(privacy::Dots::new(ctx))),
        "shelf" => Some(boxed(shelf::Parked::new(ctx))),
        "claude" => Some(boxed(claude::Claude::new(ctx))),
        "cpu" => Some(boxed(stat::Stat::new(ctx, stat::Kind::Cpu))),
        "ram" => Some(boxed(stat::Stat::new(ctx, stat::Kind::Ram))),
        "active_window" => Some(boxed(active_window::Window::new(ctx))),
        "clock" => Some(boxed(clock::Clock::new(ctx))),
        "notifications_badge" => Some(boxed(badge::Badge::new(ctx, badge::Kind::Notifications))),
        "phone_battery" => Some(boxed(phone::PhoneItem::new(ctx, phone::Kind::Battery))),
        "phone_badge" => Some(boxed(phone::PhoneItem::new(ctx, phone::Kind::Unread))),
        "updates_badge" => Some(boxed(badge::Badge::new(ctx, badge::Kind::Updates))),
        "workspaces" => Some(boxed(workspaces::Workspaces::new(ctx))),
        _ => ctx
            .config
            .scripts
            .iter()
            .find(|script| script.id == name)
            .map(|found| boxed(script::ScriptItem::new(ctx, found))),
    }
}
