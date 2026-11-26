//! The mouse-catching shape of the island and the pointer events it produces.

use crate::shape::{Layout, Variant};
use crate::tokens;

/// The island's target shape in window pixels. `right` and `bottom` are
/// exclusive: they are the first column and row outside the island.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitShape {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    /// Corner radius of the bottom corners.
    pub radius: i32,
    /// False for the notch.
    pub round_top: bool,
    /// Radius of the notch's outward top corners; 0 for the pill.
    pub flare: i32,
}

pub fn hit_shape(layout: Layout, variant: Variant, canvas_width: f32, scale: f32) -> HitShape {
    let left = ((canvas_width - layout.width) / 2.0).round() as i32;
    let top = layout.top.round() as i32;
    HitShape {
        left,
        // The notch continues above the window; that part cannot be hit.
        top: top.max(0),
        right: left + layout.width.round() as i32,
        bottom: top + layout.height.round() as i32,
        radius: layout.radius.round() as i32,
        round_top: variant == Variant::Pill,
        flare: match variant {
            Variant::Pill => 0,
            Variant::Notch => (tokens::get().radius.notch_flare * scale).round() as i32,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// What the UI layer hears about the pointer. Positions are window pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerEvent {
    Enter,
    Leave,
    Move {
        x: i32,
        y: i32,
    },
    /// Positive is away from the user; 120 per notch of a classic wheel.
    Wheel {
        delta: i32,
    },
    /// A sideways scroll, as a touchpad swipe makes. Positive is to the right.
    Swipe {
        delta: i32,
    },
    Down(Button),
    Up(Button),
}

/// Turns the raw "moved" and "left" notifications into enter, move and leave.
#[derive(Default)]
pub struct Hover {
    inside: bool,
}

impl Hover {
    /// Returns `Enter` when this move is the first one inside.
    pub fn moved(&mut self) -> Option<PointerEvent> {
        let entered = !self.inside;
        self.inside = true;
        entered.then_some(PointerEvent::Enter)
    }

    pub fn left(&mut self) -> Option<PointerEvent> {
        std::mem::take(&mut self.inside).then_some(PointerEvent::Leave)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{Target, layout};

    #[test]
    fn pill_shape_matches_the_drawn_island() {
        let l = layout(Target::new(360.0, 36.0), Variant::Pill, 704.0, 1.0);
        let shape = hit_shape(l, Variant::Pill, 704.0, 1.0);
        assert_eq!(
            shape,
            HitShape {
                left: 172,
                top: 5,
                right: 532,
                bottom: 41,
                radius: 18,
                round_top: true,
                flare: 0
            }
        );
    }

    #[test]
    fn notch_shape_starts_at_the_screen_edge() {
        let l = layout(Target::new(360.0, 36.0), Variant::Notch, 704.0, 1.0);
        let shape = hit_shape(l, Variant::Notch, 704.0, 1.0);
        assert_eq!((shape.top, shape.bottom), (0, 36));
        assert!(!shape.round_top);
        assert_eq!(shape.flare, 10);
    }

    #[test]
    fn hover_reports_enter_once_and_leave_only_after_enter() {
        let mut hover = Hover::default();
        assert_eq!(hover.left(), None);
        assert_eq!(hover.moved(), Some(PointerEvent::Enter));
        assert_eq!(hover.moved(), None);
        assert_eq!(hover.left(), Some(PointerEvent::Leave));
        assert_eq!(hover.moved(), Some(PointerEvent::Enter));
    }
}
