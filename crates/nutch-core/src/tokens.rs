//! Built-in defaults for `docs/design/tokens.yaml`.
//!
//! Only the tokens the code uses are listed. A test compares every one of them
//! with the YAML file, so the two cannot drift apart. Lengths are
//! device-independent pixels.

/// An sRGB color, `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u32);

impl Rgb {
    pub fn channels(self) -> (u8, u8, u8) {
        let [_, r, g, b] = self.0.to_be_bytes();
        (r, g, b)
    }
}

pub mod color {
    use super::Rgb;

    pub const GLASS_FALLBACK: Rgb = Rgb(0x1C1E24);
    pub const GLASS_TINT: Rgb = Rgb(0x181A20);
    pub const GLASS_TINT_OPACITY: f32 = 0.58;
    pub const BLUR_RADIUS: f32 = 30.0;
    pub const SATURATION: f32 = 1.7;
    pub const NOISE_OPACITY: f32 = 0.02;
    pub const INK_PRIMARY: Rgb = Rgb(0xF4F6FA);
    pub const INK_SECONDARY_OPACITY: f32 = 0.62;
    pub const STROKE: Rgb = Rgb(0xFFFFFF);
    pub const STROKE_OPACITY: f32 = 0.10;
    pub const HIGHLIGHT: Rgb = Rgb(0xFFFFFF);
    pub const HIGHLIGHT_OPACITY: f32 = 0.06;
    pub const SHADOW: Rgb = Rgb(0x000000);
    pub const SHADOW_OPACITY: f32 = 0.35;
    pub const SHADOW_BLUR: f32 = 32.0;
    pub const SHADOW_OFFSET_Y: f32 = 12.0;
}

pub mod island {
    pub const PADDING: f32 = 16.0;
    pub const OFFSET_TOP_FLOATING: f32 = 5.0;
    pub const OFFSET_TOP_NOTCH: f32 = 0.0;
}

pub mod size {
    pub const COMPACT_HEIGHT: f32 = 36.0;
    pub const ACTIVITY_WIDTH: f32 = 400.0;
    pub const ACTIVITY_HEIGHT_SINGLE: f32 = 44.0;
    pub const ACTIVITY_MAX_WIDTH: f32 = 440.0;
    pub const EXPANDED_WIDTH: f32 = 640.0;
    pub const EXPANDED_MAX_HEIGHT: f32 = 440.0;
}

/// `type`: sizes and weights of `type.scale`.
pub mod type_scale {
    pub const TABULAR_NUMERALS: bool = true;
    pub const DISPLAY_LG: (f32, u16) = (30.0, 600);
    pub const DISPLAY_MD: (f32, u16) = (20.0, 600);
    pub const TITLE: (f32, u16) = (15.0, 600);
    pub const BODY: (f32, u16) = (13.0, 500);
    pub const COMPACT: (f32, u16) = (12.5, 600);
    pub const CAPTION: (f32, u16) = (11.5, 500);
}

pub mod icon {
    pub const SIZE: f32 = 16.0;
    pub const SIZE_TOGGLE: f32 = 20.0;
    pub const SIZE_MEDIA_CONTROLS: f32 = 18.0;
}

pub mod radius {
    pub const ISLAND_MAX: f32 = 30.0;
    pub const NOTCH_FLARE: f32 = 10.0;
}

pub mod motion {
    /// `motion.duration.base`.
    pub const DURATION_BASE_MS: u64 = 220;
    /// `motion.easing.standard`, a cubic bezier `[x1, y1, x2, y2]`.
    pub const EASING_STANDARD: [f32; 4] = [0.2, 0.0, 0.0, 1.0];

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Spring {
        pub damping: f32,
        /// The value for Composition's spring `Period`, in seconds.
        pub period: f32,
    }

    const fn spring(damping: f32, period: f32) -> Spring {
        Spring { damping, period }
    }

    pub const MORPH: Spring = spring(0.80, 0.0668);
    pub const EXPAND: Spring = spring(0.70, 0.0764);
    pub const COLLAPSE: Spring = spring(0.92, 0.0573);
}

#[cfg(test)]
mod tests {
    use serde_yaml_ng::Value;

    use super::*;

    fn yaml(path: &str) -> Value {
        let text = include_str!("../../../docs/design/tokens.yaml");
        let mut value: Value = serde_yaml_ng::from_str(text).unwrap();
        for key in path.split('.') {
            value = value
                .get(key)
                .unwrap_or_else(|| panic!("missing token {path}"))
                .clone();
        }
        value
    }

    fn number(path: &str) -> f32 {
        yaml(path).as_f64().unwrap() as f32
    }

    fn rgb(path: &str) -> Rgb {
        let text = yaml(path);
        let hex = text.as_str().unwrap().strip_prefix('#').unwrap();
        Rgb(u32::from_str_radix(hex, 16).unwrap())
    }

    #[test]
    fn match_tokens_yaml() {
        assert_eq!(color::GLASS_FALLBACK, rgb("color.glass.fallback"));
        assert_eq!(color::SHADOW_BLUR, number("color.glass.shadow.blur"));
        assert_eq!(
            color::SHADOW_OFFSET_Y,
            number("color.glass.shadow.offset_y")
        );
        assert_eq!(
            island::OFFSET_TOP_FLOATING,
            number("island.offset_top_floating")
        );
        assert_eq!(size::COMPACT_HEIGHT, number("size.compact.height"));
        assert_eq!(size::ACTIVITY_WIDTH, number("size.activity.width"));
        assert_eq!(
            size::ACTIVITY_HEIGHT_SINGLE,
            number("size.activity.height_single")
        );
        assert_eq!(size::ACTIVITY_MAX_WIDTH, number("size.activity.max_width"));
        assert_eq!(size::EXPANDED_WIDTH, number("size.expanded.width"));
        assert_eq!(
            size::EXPANDED_MAX_HEIGHT,
            number("size.expanded.max_height")
        );
    }

    #[test]
    fn match_shape_and_motion_tokens() {
        assert_eq!(color::STROKE, rgb("color.glass.stroke"));
        assert_eq!(color::STROKE_OPACITY, number("color.glass.stroke_opacity"));
        assert_eq!(color::HIGHLIGHT, rgb("color.glass.highlight"));
        assert_eq!(
            color::HIGHLIGHT_OPACITY,
            number("color.glass.highlight_opacity")
        );
        assert_eq!(color::SHADOW, rgb("color.glass.shadow.color"));
        assert_eq!(color::SHADOW_OPACITY, number("color.glass.shadow.opacity"));
        assert_eq!(island::OFFSET_TOP_NOTCH, number("island.offset_top_notch"));
        assert_eq!(radius::ISLAND_MAX, number("radius.island_max"));
        assert_eq!(radius::NOTCH_FLARE, number("radius.notch_flare"));
        for (spring, name) in [
            (motion::MORPH, "morph"),
            (motion::EXPAND, "expand"),
            (motion::COLLAPSE, "collapse"),
        ] {
            let key = |field| format!("motion.spring.{name}.{field}");
            assert_eq!(spring.damping, number(&key("damping")), "{name}");
            assert_eq!(spring.period, number(&key("period")), "{name}");
        }
    }

    #[test]
    fn match_glass_tokens() {
        assert_eq!(color::GLASS_TINT, rgb("color.glass.tint"));
        assert_eq!(
            color::GLASS_TINT_OPACITY,
            number("color.glass.tint_opacity")
        );
        assert_eq!(color::BLUR_RADIUS, number("color.glass.blur_radius"));
        assert_eq!(color::SATURATION, number("color.glass.saturation"));
        assert_eq!(color::NOISE_OPACITY, number("color.glass.noise_opacity"));
        assert_eq!(
            motion::DURATION_BASE_MS as f32,
            number("motion.duration.base")
        );
        let easing = yaml("motion.easing.standard");
        let easing: Vec<f32> = easing
            .as_sequence()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        assert_eq!(motion::EASING_STANDARD.to_vec(), easing);
    }

    #[test]
    fn match_type_and_icon_tokens() {
        assert_eq!(color::INK_PRIMARY, rgb("color.ink.primary"));
        assert_eq!(
            color::INK_SECONDARY_OPACITY,
            number("color.ink.secondary.opacity")
        );
        assert_eq!(island::PADDING, number("island.padding"));
        assert_eq!(yaml("type.numerals").as_str(), Some("tabular"));
        for (token, name) in [
            (type_scale::DISPLAY_LG, "display_lg"),
            (type_scale::DISPLAY_MD, "display_md"),
            (type_scale::TITLE, "title"),
            (type_scale::BODY, "body"),
            (type_scale::COMPACT, "compact"),
            (type_scale::CAPTION, "caption"),
        ] {
            let key = |field| format!("type.scale.{name}.{field}");
            assert_eq!(token.0, number(&key("size")), "{name}");
            assert_eq!(f32::from(token.1), number(&key("weight")), "{name}");
        }
        assert_eq!(icon::SIZE, number("icon.size"));
        assert_eq!(icon::SIZE_TOGGLE, number("icon.size_toggle"));
        assert_eq!(
            icon::SIZE_MEDIA_CONTROLS,
            number("icon.size_media_controls")
        );
    }

    #[test]
    fn splits_channels() {
        assert_eq!(Rgb(0x1C1E24).channels(), (0x1C, 0x1E, 0x24));
    }
}
