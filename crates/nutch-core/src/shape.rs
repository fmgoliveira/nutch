//! Where the island sits inside its window, in physical pixels.

use crate::tokens::{island, radius, size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Floating below the top edge, all corners rounded.
    Pill,
    /// Attached to the top edge, top corners square.
    Notch,
}

impl Variant {
    pub fn toggled(self) -> Self {
        match self {
            Variant::Pill => Variant::Notch,
            Variant::Notch => Variant::Pill,
        }
    }
}

/// A requested island size and corner radius, in device-independent pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

impl Target {
    pub const COMPACT: Target = Target::new(360.0, size::COMPACT_HEIGHT);

    /// Radius is half the height, capped at `radius.island_max`.
    pub const fn new(width: f32, height: f32) -> Self {
        let half = height / 2.0;
        Target {
            width,
            height,
            radius: if half < radius::ISLAND_MAX {
                half
            } else {
                radius::ISLAND_MAX
            },
        }
    }
}

/// The rectangle that is animated. It is horizontally centered in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub top: f32,
    pub radius: f32,
}

/// A notch is the same rounded rectangle pushed up by one radius, so that the
/// window edge cuts its top corners off. The visible height stays the target's.
pub fn layout(target: Target, variant: Variant, canvas_width: f32, scale: f32) -> Layout {
    let mut width = (target.width * scale).round();
    // Same parity as the canvas, so the centered island rests on whole pixels.
    if (canvas_width - width) % 2.0 != 0.0 {
        width += 1.0;
    }
    let height = (target.height * scale).round();
    let radius = (target.radius * scale).min(height / 2.0);
    let (height, top) = match variant {
        Variant::Pill => (height, (island::OFFSET_TOP_FLOATING * scale).round()),
        Variant::Notch => {
            let hidden = radius.ceil();
            (
                height + hidden,
                (island::OFFSET_TOP_NOTCH * scale).round() - hidden,
            )
        }
    };
    Layout {
        width,
        height,
        top,
        radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radius_is_half_height_up_to_the_cap() {
        assert_eq!(Target::COMPACT.radius, 18.0);
        assert_eq!(Target::new(400.0, 44.0).radius, 22.0);
        assert_eq!(Target::new(640.0, 250.0).radius, 30.0);
    }

    #[test]
    fn pill_floats_below_the_top_edge() {
        let l = layout(Target::COMPACT, Variant::Pill, 704.0, 1.0);
        assert_eq!(
            l,
            Layout {
                width: 360.0,
                height: 36.0,
                top: 5.0,
                radius: 18.0
            }
        );
    }

    #[test]
    fn notch_hides_its_top_corners_above_the_edge() {
        let l = layout(Target::COMPACT, Variant::Notch, 704.0, 1.5);
        assert_eq!(l.top, -27.0);
        assert_eq!(l.height + l.top, 54.0);
    }

    #[test]
    fn centered_island_rests_on_whole_pixels() {
        for canvas in [983.0, 984.0] {
            for scale in [1.0, 1.25, 1.396, 1.5] {
                let l = layout(Target::COMPACT, Variant::Pill, canvas, scale);
                assert_eq!(((canvas - l.width) / 2.0).fract(), 0.0);
            }
        }
    }
}
