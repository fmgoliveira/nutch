//! The album color as an accent (D31): moved, in OKLCH, to where it reads on
//! the glass and ink reads on it. Pure.

use crate::tokens::Rgb;

/// The OKLCH lightness an album accent is held to.
const LIGHTNESS: (f32, f32) = (0.62, 0.80);
/// The least chroma it is given.
const CHROMA: f32 = 0.08;
/// Art below this chroma is grey: the Windows accent stays.
const GREY: f32 = 0.03;

/// The accent an album color gives, or `None` for grey art.
pub fn album(color: Rgb) -> Option<Rgb> {
    let (lightness, a, b) = oklab(color);
    let chroma = a.hypot(b);
    if chroma < GREY {
        return None;
    }
    let lightness = lightness.clamp(LIGHTNESS.0, LIGHTNESS.1);
    let hue = b.atan2(a);
    let at = |chroma: f32| linear(lightness, chroma * hue.cos(), chroma * hue.sin());
    let inside = |rgb: [f32; 3]| rgb.iter().all(|c| (-0.001..=1.001).contains(c));
    let mut chroma = chroma.max(CHROMA);
    // Too colorful for the screen: give up chroma, keep lightness and hue.
    if !inside(at(chroma)) {
        let (mut low, mut high) = (0.0, chroma);
        for _ in 0..24 {
            let middle = (low + high) / 2.0;
            if inside(at(middle)) {
                low = middle;
            } else {
                high = middle;
            }
        }
        chroma = low;
    }
    let [r, g, b] = at(chroma).map(|c| (encode(c.clamp(0.0, 1.0)) * 255.0).round() as u8);
    Some(Rgb(u32::from_be_bytes([0, r, g, b])))
}

/// sRGB to linear light.
fn decode(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light to sRGB.
fn encode(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// Lightness, green-red and blue-yellow of OKLab.
fn oklab(color: Rgb) -> (f32, f32, f32) {
    let (r, g, b) = color.channels();
    let [r, g, b] = [r, g, b].map(|c| decode(f32::from(c) / 255.0));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// OKLab back to linear sRGB, which may fall outside 0 to 1.
fn linear(lightness: f32, a: f32, b: f32) -> [f32; 3] {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_93 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lch(color: Rgb) -> (f32, f32, f32) {
        let (l, a, b) = oklab(color);
        (l, a.hypot(b), b.atan2(a))
    }

    #[test]
    fn grey_art_keeps_the_windows_accent() {
        for grey in [0x000000, 0x808080, 0xC7C7C7, 0xFFFFFF, 0x8A8680] {
            assert_eq!(album(Rgb(grey)), None, "{grey:06X}");
        }
    }

    #[test]
    fn colors_are_held_to_the_legible_range_and_keep_their_hue() {
        for color in [0x3C0000, 0xFF0000, 0x102060, 0xFFFF40, 0x20A040, 0x907060] {
            let (lightness, chroma, hue) = lch(album(Rgb(color)).unwrap());
            let before = lch(Rgb(color));
            assert!(
                (0.61..=0.81).contains(&lightness),
                "{color:06X} {lightness}"
            );
            assert!(chroma >= 0.07, "{color:06X} {chroma}");
            assert!((hue - before.2).abs() < 0.05, "{color:06X} {hue}");
        }
    }

    #[test]
    fn a_color_already_in_range_is_left_alone() {
        let (r, g, b) = album(Rgb(0x5E9BE0)).unwrap().channels();
        assert!(r.abs_diff(0x5E) <= 1 && g.abs_diff(0x9B) <= 1 && b.abs_diff(0xE0) <= 1);
    }
}
