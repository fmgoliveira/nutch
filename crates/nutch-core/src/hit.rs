//! The mouse-catching shape of the island and the pointer events it produces.

use crate::shape::{Layout, Variant};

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
}

pub fn hit_shape(layout: Layout, variant: Variant, canvas_width: f32) -> HitShape {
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

/// What an island morph means for the bottom edge the hit region holds
/// after an open island shrank under the pointer (`behavior.keep_open_on_shrink`).
#[derive(Clone, Copy, Debug)]
pub struct Morph {
    /// The island's own bottom edge before the morph, not counting any held
    /// edge, in window pixels.
    pub previous: i32,
    /// Its bottom edge after the morph.
    pub new: i32,
    /// The edge held until now, if any.
    pub held: Option<i32>,
    pub pointer_over: bool,
    /// The island is expanded after the morph.
    pub open: bool,
    /// `behavior.keep_open_on_shrink`.
    pub enabled: bool,
}

/// The bottom edge to hold after a morph. An open island that gets shorter
/// under the pointer keeps the edge it shrank from, so a pointer that has
/// not moved is not left outside it. The edge stays through later morphs
/// for as long as the island is still shorter than it: going on to another
/// small view, of the same height or a little taller, would otherwise leave
/// the still pointer outside again. It lets go once the island grows back to
/// the edge or past it, or when the pointer isn't over it, the island isn't
/// open or the setting is off.
pub fn held_bottom(morph: Morph) -> Option<i32> {
    if !(morph.enabled && morph.open && morph.pointer_over) {
        return None;
    }
    match morph.held {
        Some(held) => (morph.new < held).then_some(held),
        None => (morph.new < morph.previous).then_some(morph.previous),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{Target, layout};

    #[test]
    fn pill_shape_matches_the_drawn_island() {
        let l = layout(Target::new(360.0, 36.0), Variant::Pill, 704.0, 1.0);
        let shape = hit_shape(l, Variant::Pill, 704.0);
        assert_eq!(
            shape,
            HitShape {
                left: 172,
                top: 5,
                right: 532,
                bottom: 41,
                radius: 18,
                round_top: true,
            }
        );
    }

    #[test]
    fn notch_shape_starts_at_the_screen_edge() {
        let l = layout(Target::new(360.0, 36.0), Variant::Notch, 704.0, 1.0);
        let shape = hit_shape(l, Variant::Notch, 704.0);
        assert_eq!((shape.top, shape.bottom), (0, 36));
        assert!(!shape.round_top);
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

    /// An open island under the pointer, with the setting on.
    fn morph(previous: i32, new: i32, held: Option<i32>) -> Morph {
        Morph {
            previous,
            new,
            held,
            pointer_over: true,
            open: true,
            enabled: true,
        }
    }

    #[test]
    fn a_shrink_under_the_pointer_holds_the_old_edge() {
        assert_eq!(held_bottom(morph(440, 240, None)), Some(440));
    }

    #[test]
    fn a_second_shrink_keeps_the_lowest_edge() {
        // 440 -> 300 holds 440; 300 -> 240 still holds 440.
        assert_eq!(held_bottom(morph(300, 240, Some(440))), Some(440));
    }

    #[test]
    fn no_hold_without_the_pointer_over_it() {
        let m = Morph {
            pointer_over: false,
            ..morph(440, 240, None)
        };
        assert_eq!(held_bottom(m), None);
    }

    #[test]
    fn growing_back_to_the_edge_lets_go() {
        assert_eq!(held_bottom(morph(240, 440, Some(440))), None);
        assert_eq!(held_bottom(morph(240, 460, Some(440))), None);
    }

    #[test]
    fn another_small_view_keeps_the_edge() {
        // 440 -> 240 holds 440. Going on to a view of the same height, or a
        // little taller, would leave the still pointer outside again.
        assert_eq!(held_bottom(morph(240, 240, Some(440))), Some(440));
        assert_eq!(held_bottom(morph(240, 320, Some(440))), Some(440));
    }

    #[test]
    fn without_a_held_edge_only_a_shrink_holds() {
        assert_eq!(held_bottom(morph(240, 320, None)), None);
        assert_eq!(held_bottom(morph(240, 240, None)), None);
        assert_eq!(held_bottom(morph(320, 240, None)), Some(320));
    }

    #[test]
    fn no_hold_with_the_setting_off() {
        let m = Morph {
            enabled: false,
            ..morph(440, 240, None)
        };
        assert_eq!(held_bottom(m), None);
    }

    #[test]
    fn no_hold_when_not_open() {
        let m = Morph {
            open: false,
            ..morph(440, 240, Some(440))
        };
        assert_eq!(held_bottom(m), None);
    }
}
