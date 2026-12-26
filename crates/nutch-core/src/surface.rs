//! Choosing between the acrylic and the solid surface, and the glass math.

use crate::config::Surface;
use crate::tokens::{self, Glass};

/// Whether to show acrylic. A failure to build the effect is handled by the
/// renderer, which then only has the solid surface.
pub fn wants_acrylic(setting: Surface, battery_saver: bool, transparency: bool) -> bool {
    // A solid theme has no glass to show.
    if tokens::get().color.glass.opaque {
        return false;
    }
    match setting {
        Surface::Auto => !battery_saver && transparency,
        Surface::Acrylic => true,
        Surface::Solid => false,
    }
}

/// The 5x4 color matrix of CSS `saturate(token)`, row-major in the layout
/// Direct2D expects (one row per input channel, then the constant row).
pub fn saturation_matrix() -> [f32; 20] {
    let s = tokens::get().color.glass.saturation;
    // Rec. 709 luminance weights.
    let (r, g, b) = (0.213, 0.715, 0.072);
    let (kr, kg, kb) = (r * (1.0 - s), g * (1.0 - s), b * (1.0 - s));
    [
        kr + s,
        kr,
        kr,
        0.0,
        kg,
        kg + s,
        kg,
        0.0,
        kb,
        kb,
        kb + s,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        0.0,
        0.0,
        0.0,
    ]
}

/// One ring of the glass lens, in device-independent pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensStep {
    /// How far inside the edge the ring starts.
    pub inset: f32,
    /// How much further in the backdrop it shows lies.
    pub pull: f32,
    pub blur: f32,
    pub ceiling: f32,
}

/// The rings of a lens, from the edge in: the bend falls off as on a rounded
/// edge, steep outside and flat where it meets the middle, and the blur grows
/// to the middle's and its brightness falls to it. Empty without a lens.
pub fn lens_steps(glass: &Glass) -> Vec<LensStep> {
    // Each ring is a layer DWM blurs.
    lens_rings(glass, glass.lens.steps.min(12))
}

/// The same lens in `steps` rings.
pub fn lens_rings(glass: &Glass, steps: u32) -> Vec<LensStep> {
    let lens = &glass.lens;
    if lens.pull <= 0.0 || lens.width <= 0.0 {
        return Vec::new();
    }
    (0..steps)
        .map(|step| {
            let start = step as f32 / steps as f32;
            // The ring stands for its middle.
            let along = (step as f32 + 0.5) / steps as f32;
            let bend = (1.0 - along).powi(2);
            LensStep {
                inset: start * lens.width,
                pull: lens.pull * bend,
                blur: lens.blur + (glass.blur_radius - lens.blur) * along,
                ceiling: glass.ceiling + (lens.ceiling - glass.ceiling) * bend,
            }
        })
        .collect()
}

/// The rim light from the upper left corner to the lower right one, as
/// (position, share of its opacity).
pub const RIM_LIGHT: [(f32, f32); 4] = [(0.0, 1.0), (0.38, 0.22), (0.66, 0.16), (1.0, 0.72)];

/// Where the rim light's gradient ends, from the upper left corner: the point
/// that leaves the other two corners exactly halfway, whatever the proportions.
pub fn rim_direction(width: f32, height: f32) -> (f32, f32) {
    let k = 2.0 * width * height / (width * width + height * height).max(1.0);
    (height * k, width * k)
}

/// How much a control of the given size is scaled while pressed: `grow` pixels
/// on each side of its longer axis, but never much on a small one.
pub fn pressed_scale(width: f32, height: f32, grow: f32) -> f32 {
    let longest = width.max(height).max(1.0);
    (1.0 + 2.0 * grow / longest).min(1.1)
}

/// The stretch of a held thumb after a move of `moved` thumb widths, given the
/// one before. Averaged, since pointer moves come in uneven steps.
pub fn stretched(before: f32, moved: f32, most: f32) -> f32 {
    let wanted = moved.abs().min(1.0) * most;
    before + (wanted - before) * 0.4
}

/// An opaque grey noise tile of `side`x`side` BGRA pixels. Deterministic.
pub fn noise_tile(side: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_u32;
    let mut pixels = Vec::with_capacity(side * side * 4);
    for _ in 0..side * side {
        // xorshift32
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let grey = (state >> 24) as u8;
        pixels.extend_from_slice(&[grey, grey, grey, 255]);
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_battery_saver_and_transparency() {
        use Surface::*;
        assert!(wants_acrylic(Auto, false, true));
        assert!(!wants_acrylic(Auto, true, true));
        assert!(!wants_acrylic(Auto, false, false));
        assert!(wants_acrylic(Acrylic, true, false));
        assert!(!wants_acrylic(Solid, false, true));
    }

    #[test]
    fn saturation_leaves_grey_and_alpha_alone() {
        let m = saturation_matrix();
        for channel in 0..3 {
            let grey: f32 = (0..3).map(|input| m[input * 4 + channel]).sum();
            assert!((grey - 1.0).abs() < 1e-5, "channel {channel}: {grey}");
        }
        assert_eq!(m[15], 1.0);
    }

    #[test]
    fn the_lens_bends_most_at_the_edge() {
        let theme = tokens::build_themed("hyperglass", &Default::default()).unwrap();
        let glass = &theme.color.glass;
        let steps = lens_steps(glass);
        assert_eq!(steps.len(), glass.lens.steps as usize);
        assert_eq!(steps[0].inset, 0.0);
        for pair in steps.windows(2) {
            assert!(pair[0].inset < pair[1].inset);
            assert!(pair[0].pull > pair[1].pull);
            assert!(pair[0].blur < pair[1].blur);
            assert!(pair[0].ceiling > pair[1].ceiling);
        }
        let last = steps[steps.len() - 1];
        assert!(last.inset < glass.lens.width && last.blur < glass.blur_radius);
        assert!(last.ceiling > glass.ceiling && steps[0].ceiling <= 1.0);
        // The other themes have flat glass.
        assert!(lens_steps(&tokens::get().color.glass).is_empty());
    }

    #[test]
    fn rim_light_meets_the_side_corners_halfway() {
        let (width, height) = (430.0, 36.0);
        let (x, y) = rim_direction(width, height);
        let along = |px: f32, py: f32| (px * x + py * y) / (x * x + y * y);
        assert!((along(width, 0.0) - 0.5).abs() < 1e-3);
        assert!((along(0.0, height) - 0.5).abs() < 1e-3);
        assert!((along(width, height) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_pressed_control_grows_by_pixels_not_by_share() {
        let wide = pressed_scale(300.0, 60.0, 2.0);
        assert!((wide * 300.0 - 304.0).abs() < 0.01);
        assert!(pressed_scale(28.0, 28.0, 2.0) <= 1.1);
        assert_eq!(pressed_scale(300.0, 60.0, 0.0), 1.0);
    }

    #[test]
    fn a_thumb_stretches_with_speed_up_to_its_most() {
        let mut stretch = 0.0;
        for _ in 0..20 {
            stretch = stretched(stretch, -5.0, 0.28);
        }
        assert!(stretch > 0.27 && stretch <= 0.28);
        assert!(stretched(stretch, 0.0, 0.28) < stretch);
    }

    #[test]
    fn noise_is_opaque_grey_and_varied() {
        let tile = noise_tile(64);
        assert_eq!(tile.len(), 64 * 64 * 4);
        assert!(
            tile.chunks(4)
                .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255)
        );
        let mean = tile.iter().step_by(4).map(|&v| f32::from(v)).sum::<f32>() / 4096.0;
        assert!((mean - 127.5).abs() < 6.0, "mean {mean}");
    }
}
