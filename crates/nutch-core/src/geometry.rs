//! Placement math. Rectangles are physical pixels in virtual-screen coordinates.

use crate::tokens;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// Whether the two share any pixel; touching edges do not count.
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }
}

/// The scale factor of a monitor with the given DPI.
pub fn scale_for_dpi(dpi: u32) -> f32 {
    dpi as f32 / 96.0
}

/// The island window of a monitor: big enough for the largest expanded island
/// plus its shadow, centered at the top of the full monitor rectangle.
pub fn window_rect(monitor: Rect, scale: f32) -> Rect {
    let t = tokens::get();
    let shadow = &t.color.glass.shadow;
    let width_dip = t.size.expanded.width + 2.0 * shadow.blur;
    let height_dip =
        t.island.offset_top_floating + t.size.expanded.max_height + shadow.offset_y + shadow.blur;
    let mut width = (width_dip * scale).ceil() as i32;
    // Same parity as the monitor, so the centered window lands on whole pixels.
    if (monitor.width - width) % 2 != 0 {
        width += 1;
    }
    Rect {
        x: monitor.x + (monitor.width - width) / 2,
        y: monitor.y,
        width,
        height: (height_dip * scale).ceil() as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rects_that_only_touch_do_not_intersect() {
        let rect = |x, y| Rect {
            x,
            y,
            width: 10,
            height: 10,
        };
        let island = rect(100, 0);
        assert!(island.intersects(&rect(105, 5)));
        assert!(!island.intersects(&rect(110, 0)));
        assert!(!island.intersects(&rect(100, 10)));
        assert!(!island.intersects(&rect(-100, 0)));
    }

    fn monitor(x: i32, width: i32) -> Rect {
        Rect {
            x,
            y: 0,
            width,
            height: 1440,
        }
    }

    #[test]
    fn centers_at_the_top_of_the_monitor() {
        let r = window_rect(monitor(0, 1920), 1.0);
        assert_eq!(
            r,
            Rect {
                x: 608,
                y: 0,
                width: 704,
                height: 489
            }
        );
    }

    #[test]
    fn scales_and_follows_a_monitor_left_of_the_primary() {
        let r = window_rect(monitor(-2560, 2560), 1.5);
        assert_eq!(r.width, 1056);
        assert_eq!(r.height, 734);
        assert_eq!(r.x, -2560 + (2560 - 1056) / 2);
    }

    #[test]
    fn stays_exactly_centered_on_odd_widths() {
        for width in [2063, 2560, 1366] {
            for dpi in [96, 120, 144, 168] {
                let r = window_rect(monitor(0, width), scale_for_dpi(dpi));
                assert_eq!(r.x * 2 + r.width, width, "width {width} dpi {dpi}");
            }
        }
    }
}
