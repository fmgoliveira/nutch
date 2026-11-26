//! Choosing between the acrylic and the solid surface, and the glass math.

use crate::tokens::color;

/// `appearance.surface`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceSetting {
    #[default]
    Auto,
    Acrylic,
    Solid,
}

/// Whether to show acrylic. A failure to build the effect is handled by the
/// renderer, which then only has the solid surface.
pub fn wants_acrylic(setting: SurfaceSetting, battery_saver: bool, transparency: bool) -> bool {
    match setting {
        SurfaceSetting::Auto => !battery_saver && transparency,
        SurfaceSetting::Acrylic => true,
        SurfaceSetting::Solid => false,
    }
}

/// The 5x4 color matrix of CSS `saturate(token)`, row-major in the layout
/// Direct2D expects (one row per input channel, then the constant row).
pub fn saturation_matrix() -> [f32; 20] {
    let s = color::SATURATION;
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
        use SurfaceSetting::*;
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
