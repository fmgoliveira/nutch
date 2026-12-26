//! The design tokens of `docs/design/tokens.yaml`, with the overrides of
//! `appearance.tokens` applied. Lengths are device-independent pixels.
//!
//! The YAML file is embedded, so it is the only place values are written. The
//! current set is global: the UI thread replaces it when the config changes and
//! rebuilds what it draws.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, RwLock};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_yaml_ng::Value;

const EMBEDDED: &str = include_str!("../../../docs/design/tokens.yaml");

/// An sRGB color, `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

impl Rgb {
    pub fn channels(self) -> (u8, u8, u8) {
        let [_, r, g, b] = self.0.to_be_bytes();
        (r, g, b)
    }

    /// How light it looks, 0 to 1 (Rec. 709 weights on the sRGB values).
    pub fn lightness(self) -> f32 {
        let (r, g, b) = self.channels();
        (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) / 255.0
    }

    /// The color, mixed towards `light` as far as it takes to be `least`
    /// light: an accent used for text must stand out from the dark glass.
    pub fn lifted(self, light: Rgb, least: f32) -> Rgb {
        let (have, most) = (self.lightness(), light.lightness());
        if have >= least || most <= have {
            return self;
        }
        let share = ((least - have) / (most - have)).min(1.0);
        let mix = |from: u8, to: u8| {
            (f32::from(from) + (f32::from(to) - f32::from(from)) * share).round() as u8
        };
        let ((r, g, b), (lr, lg, lb)) = (self.channels(), light.channels());
        Rgb(u32::from_be_bytes([0, mix(r, lr), mix(g, lg), mix(b, lb)]))
    }

    /// The color, mixed towards `dark` as far as it takes to be at most `most`
    /// light: an album color on light glass.
    pub fn dimmed(self, dark: Rgb, most: f32) -> Rgb {
        let (have, least) = (self.lightness(), dark.lightness());
        if have <= most || least >= have {
            return self;
        }
        let share = ((have - most) / (have - least)).min(1.0);
        let mix = |from: u8, to: u8| {
            (f32::from(from) + (f32::from(to) - f32::from(from)) * share).round() as u8
        };
        let ((r, g, b), (dr, dg, db)) = (self.channels(), dark.channels());
        Rgb(u32::from_be_bytes([0, mix(r, dr), mix(g, dg), mix(b, db)]))
    }

    /// Parses `#RRGGBB`.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(hex, 16).ok().map(Rgb)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Rgb::parse(&text).ok_or_else(|| D::Error::custom(format!("{text:?} is not #RRGGBB")))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Tokens {
    pub color: Colors,
    #[serde(rename = "type")]
    pub text: Type,
    pub icon: Icon,
    pub space: Vec<f32>,
    pub island: IslandTokens,
    pub size: Size,
    pub radius: Radius,
    pub stroke: Stroke,
    pub indicator: Indicator,
    pub motion: Motion,
    pub behavior_defaults: BehaviorDefaults,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Colors {
    pub glass: Glass,
    pub tile: Tile,
    pub track: Paint,
    pub ink: Ink,
    /// `system` or `#RRGGBB`.
    pub accent: String,
    /// How light the accent is at least; see [`Rgb::lifted`]. 0 leaves it alone.
    pub accent_least: f32,
    pub accent_tile_opacity: f32,
    pub media_tint_opacity: f32,
    pub state: StateColors,
    pub thresholds: Thresholds,
    pub ghost_opacity: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Glass {
    pub tint: Rgb,
    pub tint_opacity: f32,
    pub blur_radius: f32,
    pub saturation: f32,
    pub noise_opacity: f32,
    /// How bright a white backdrop comes out, 0 to 1. Keeps ink readable without
    /// a film of tint over everything; 1 leaves the backdrop alone.
    pub ceiling: f32,
    /// How bright a black backdrop comes out, so that the glass glows a little
    /// over dark windows instead of being a hole. 0 leaves it black.
    pub floor: f32,
    /// Below 1 lifts the backdrop's darker tones between the two.
    pub gamma: f32,
    pub lens: Lens,
    pub rim: Rim,
    pub touch: Touch,
    pub stroke: Rgb,
    pub stroke_opacity: f32,
    pub highlight: Rgb,
    pub highlight_opacity: f32,
    pub fallback: Rgb,
    /// The solid surface whatever `appearance.surface` says.
    pub opaque: bool,
    pub shadow: Shadow,
}

/// The bent backdrop along the edge of thick glass.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Lens {
    /// How far in the edge reaches for what it shows. 0 for flat glass.
    pub pull: f32,
    /// How wide the bent edge is.
    pub width: f32,
    /// How many rings the bend is made of. Each is one more layer to draw.
    pub steps: u32,
    /// The blur at the very edge, which grows to `blur_radius` inwards.
    pub blur: f32,
    /// The ceiling at the very edge, where no ink is, which falls to the
    /// glass's own inwards.
    pub ceiling: f32,
}

/// The light caught by the edge of the glass.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Rim {
    pub color: Rgb,
    /// Of the 1 px line, at its brightest.
    pub opacity: f32,
    /// Of the softer band inside it, at its brightest.
    pub glow: f32,
    pub glow_width: f32,
}

/// How buttons, sliders and switches answer the pointer as glass does.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Touch {
    /// The light under the pointer while it rests on a control, 0 to 1. With
    /// `press` at 0 too, controls only do what they do in every theme.
    pub hover: f32,
    /// The same while the button is down.
    pub press: f32,
    /// How far that light reaches from the pointer.
    pub reach: f32,
    /// How many pixels a pressed control grows on each side.
    pub grow: f32,
    /// The slider's thumb while it is held: a clear piece of glass.
    pub thumb: ThumbSize,
    /// How much larger the track looks through it.
    pub magnify: f32,
    /// How far it stretches along a fast drag, as a share of its width.
    pub stretch: f32,
}

impl Touch {
    /// Whether controls answer at all.
    pub fn on(&self) -> bool {
        self.hover > 0.0 || self.press > 0.0
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ThumbSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Shadow {
    pub color: Rgb,
    pub opacity: f32,
    pub blur: f32,
    pub offset_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Paint {
    pub color: Rgb,
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Tile {
    pub color: Rgb,
    pub opacity: f32,
    pub hover_opacity: f32,
    /// Light on the upper half of a tile made of glass, at its brightest.
    pub sheen: f32,
    /// Light on its edge, at its brightest. Both 0: a flat fill.
    pub rim: f32,
}

impl Tile {
    /// Whether tiles and buttons are pieces of glass and not flat fills.
    pub fn is_glass(&self) -> bool {
        self.sheen > 0.0 || self.rim > 0.0
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Ink {
    pub primary: Rgb,
    pub secondary: Paint,
    pub quiet: Paint,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StateColors {
    pub good: Rgb,
    pub warn: Rgb,
    pub crit: Rgb,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Thresholds {
    pub low: u8,
    pub medium: u8,
    pub high: u8,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Type {
    pub family: Families,
    pub numerals: String,
    pub scale: Scale,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Families {
    pub display: String,
    pub text: String,
    pub icons: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Scale {
    pub display_xl: TextStyle,
    pub display_lg: TextStyle,
    pub display_md: TextStyle,
    pub title: TextStyle,
    pub body: TextStyle,
    pub compact: TextStyle,
    pub caption: TextStyle,
    pub note: TextStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Icon {
    pub size: f32,
    pub size_toggle: f32,
    pub size_media_controls: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IslandTokens {
    pub padding: f32,
    pub gap: f32,
    pub compact_gap: f32,
    pub offset_top_floating: f32,
    pub offset_top_notch: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Size {
    pub compact: CompactSize,
    pub peek_grow: f32,
    pub activity: ActivitySize,
    pub expanded: ExpandedSize,
    pub hit_min: f32,
    pub strip: StripSize,
    pub apps: AppsSize,
}

/// The Apps view: the label column, the title row, the icon cells and the
/// icons in them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct AppsSize {
    pub label: f32,
    pub header: f32,
    pub cell: f32,
    pub icon: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StripSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CompactSize {
    pub height: f32,
    pub min_width: f32,
    pub max_width: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ActivitySize {
    pub width: f32,
    pub height_single: f32,
    pub height_double: f32,
    pub max_width: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ExpandedSize {
    pub width: f32,
    pub min_height: f32,
    pub max_height: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Radius {
    pub island_max: f32,
    pub notch_flare: f32,
    pub control: f32,
    pub art_compact: f32,
    pub art_expanded: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Stroke {
    pub meter: f32,
    pub sparkline: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Indicator {
    pub dot: f32,
    pub dot_active_width: f32,
    pub gap: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Motion {
    pub spring: Springs,
    pub duration: Durations,
    pub easing: Easings,
    pub content: ContentMotion,
    pub page_neighbor: PageNeighbor,
    pub wheel_throttle_ms: u64,
    pub ghost_fade_ms: u64,
    pub reduced_motion: ReducedMotion,
    /// Springs are replaced by fades. Not a token: [`Tokens::reduce_motion`]
    /// sets it from `appearance.reduced_motion` and Windows.
    #[serde(skip)]
    pub reduced: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Springs {
    pub morph: Spring,
    pub expand: Spring,
    pub collapse: Spring,
    pub pop: Spring,
    pub page: Spring,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Spring {
    pub response: f32,
    pub damping: f32,
    /// The value for Composition's spring `Period`, in seconds.
    pub period: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Durations {
    pub instant: u64,
    pub fast: u64,
    pub base: u64,
    pub slow: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Easings {
    pub standard: [f32; 4],
    pub exit: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ContentMotion {
    pub out_ms: u64,
    pub in_delay_ms: u64,
    pub in_ms: u64,
    pub in_blur_from: f32,
    pub in_scale_from: f32,
    pub stagger_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct PageNeighbor {
    pub opacity: f32,
    pub blur: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ReducedMotion {
    pub replace_springs_with_fade_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BehaviorDefaults {
    pub hover_delay_ms: u64,
    pub collapse_delay_ms: u64,
    pub activity_ms: ActivityMs,
    pub activity_priority: ActivityPriority,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ActivityMs {
    pub hud: u64,
    pub media: u64,
    pub notification: u64,
    pub default: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ActivityPriority {
    pub warning: u8,
    pub notification: u8,
    pub hud: u8,
    pub media: u8,
    pub info: u8,
}

/// Dotted token keys and their replacement values, as in `appearance.tokens`.
pub type Overrides = BTreeMap<String, serde_json::Value>;

/// The defaults with `overrides` applied. The error names the offending key.
pub fn build(overrides: &Overrides) -> Result<Tokens, String> {
    build_themed("glass", overrides)
}

/// The defaults, then the named theme of `themes`, then `overrides`.
pub fn build_themed(theme: &str, overrides: &Overrides) -> Result<Tokens, String> {
    let mut root: Value = serde_yaml_ng::from_str(EMBEDDED).map_err(|err| err.to_string())?;
    let themed: Overrides = root
        .get("themes")
        .and_then(|themes| themes.get(theme))
        .cloned()
        .ok_or_else(|| format!("there is no theme {theme}"))
        .and_then(|set| serde_yaml_ng::from_value(set).map_err(|err| err.to_string()))?;
    for (key, value) in themed.iter().chain(overrides) {
        let replacement = serde_yaml_ng::to_value(value).map_err(|err| err.to_string())?;
        let mut node = &mut root;
        for part in key.split('.') {
            node = node
                .get_mut(part)
                .ok_or_else(|| format!("appearance.tokens: unknown token {key}"))?;
        }
        if node.is_mapping() != replacement.is_mapping() {
            return Err(format!(
                "appearance.tokens: {key} has the wrong kind of value"
            ));
        }
        *node = replacement;
        // Checked after each one, so the message can name it.
        Tokens::deserialize(root.clone())
            .map_err(|err| format!("appearance.tokens: {key}: {err}"))?;
    }
    Tokens::deserialize(root).map_err(|err| err.to_string())
}

impl Tokens {
    /// Reduced motion (`docs/DESIGN.md#motion-map`): nothing slides, grows or
    /// sharpens into place. Springs jump (the renderer checks `reduced`) and
    /// content only fades, over `replace_springs_with_fade_ms`.
    pub fn reduce_motion(&mut self) {
        let fade = self.motion.reduced_motion.replace_springs_with_fade_ms;
        self.motion.reduced = true;
        self.motion.duration.base = fade;
        self.motion.duration.slow = fade;
        let content = &mut self.motion.content;
        content.in_delay_ms = 0;
        content.in_ms = fade;
        content.stagger_ms = 0;
        content.in_blur_from = 0.0;
        content.in_scale_from = 1.0;
    }
}

static DEFAULTS: LazyLock<Arc<Tokens>> =
    LazyLock::new(|| Arc::new(build(&Overrides::new()).expect("embedded tokens are valid")));
static CURRENT: RwLock<Option<Arc<Tokens>>> = RwLock::new(None);

/// The tokens in use.
pub fn get() -> Arc<Tokens> {
    CURRENT
        .read()
        .ok()
        .and_then(|current| current.clone())
        .unwrap_or_else(|| DEFAULTS.clone())
}

/// Replaces the tokens in use.
pub fn set(tokens: Tokens) {
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(Arc::new(tokens));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_builds_and_overrides_go_on_top() {
        let none = Overrides::new();
        let milky = build_themed("milky", &none).unwrap();
        assert_eq!(milky.color.ink.primary, Rgb(0x12141A));
        assert!(!milky.color.glass.opaque);
        assert!(build_themed("graphite", &none).unwrap().color.glass.opaque);
        assert_eq!(build_themed("glass", &none).unwrap(), build(&none).unwrap());
        let mine: Overrides = serde_yaml_ng::from_str("{ color.glass.tint_opacity: 0.5 }").unwrap();
        let tokens = build_themed("milky", &mine).unwrap();
        assert_eq!(tokens.color.glass.tint_opacity, 0.5);
    }

    /// Contrast of `ink` at `opacity` on a theme's glass over a wallpaper.
    fn contrast(glass: &Glass, ink: Rgb, opacity: f32, wall: f32) -> f32 {
        let mix = |top: f32, under: f32, a: f32| a * top + (1.0 - a) * under;
        let range = glass.ceiling - glass.floor;
        let wall = 255.0 * (glass.floor + range * (wall / 255.0).powf(glass.gamma));
        let (r, g, b) = glass.tint.channels();
        let under = [r, g, b].map(|c| mix(f32::from(c), wall, glass.tint_opacity));
        let (r, g, b) = ink.channels();
        let ink = [r, g, b].map(f32::from);
        let over = [0, 1, 2].map(|i| mix(ink[i], under[i], opacity));
        let luminance = |c: [f32; 3]| {
            let [r, g, b] = c.map(|v| {
                let v = v / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (one, other) = (luminance(under), luminance(over));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn secondary_ink_has_contrast_over_any_wallpaper() {
        // Hyperglass trades some of it for glass that is not dark (D48).
        for (theme, least) in [("milky", 4.5_f32), ("hyperglass", 3.4)] {
            let color = build_themed(theme, &Overrides::new()).unwrap().color;
            let ink = &color.ink;
            // A note repeats in words what a meter shows, so it may be fainter.
            for (paint, least) in [(&ink.secondary, least), (&ink.quiet, least.min(3.0))] {
                for wall in [0.0, 255.0] {
                    let ratio = contrast(&color.glass, paint.color, paint.opacity, wall);
                    assert!(ratio >= least, "{theme}: {ratio} over {wall}");
                }
            }
        }
    }

    #[test]
    fn dims_a_light_color_for_light_glass() {
        let ink = Rgb(0x12141A);
        let dimmed = Rgb(0xE0C040).dimmed(ink, 0.55);
        assert!((dimmed.lightness() - 0.55).abs() < 0.01, "{dimmed:?}");
        assert_eq!(Rgb(0x203040).dimmed(ink, 0.55), Rgb(0x203040));
    }

    #[test]
    fn reduced_motion_leaves_only_fades() {
        let mut tokens = build(&Overrides::new()).unwrap();
        tokens.reduce_motion();
        let motion = &tokens.motion;
        assert!(motion.reduced);
        assert_eq!(motion.content.in_ms, 120);
        assert_eq!(motion.content.in_delay_ms, 0);
        assert_eq!(motion.content.stagger_ms, 0);
        assert_eq!(motion.content.in_scale_from, 1.0);
    }

    #[test]
    fn lifts_a_dull_accent_for_text() {
        let ink = Rgb(0xF4F6FA);
        let lifted = Rgb(0x5A6B80).lifted(ink, 0.75);
        assert!((lifted.lightness() - 0.75).abs() < 0.01, "{lifted:?}");
        assert_eq!(Rgb(0xFFE080).lifted(ink, 0.75), Rgb(0xFFE080));
    }

    fn overrides(yaml: &str) -> Overrides {
        serde_yaml_ng::from_str(yaml).unwrap()
    }

    #[test]
    fn the_embedded_file_parses() {
        let tokens = build(&Overrides::new()).unwrap();
        assert_eq!(tokens.size.compact.height, 36.0);
        assert_eq!(tokens.color.glass.fallback, Rgb(0x1C1E24));
    }

    #[test]
    fn applies_overrides() {
        let tokens = build(&overrides(
            "{ size.activity.width: 430, color.glass.tint_opacity: 0.5 }",
        ))
        .unwrap();
        assert_eq!(tokens.size.activity.width, 430.0);
        assert_eq!(tokens.color.glass.tint_opacity, 0.5);
    }

    #[test]
    fn rejects_unknown_keys_and_wrong_values() {
        for yaml in [
            "{ size.activity.widht: 430 }",
            "{ size.activity.width: wide }",
            "{ size.activity: 3 }",
            "{ color.glass.tint: blue }",
        ] {
            let err = build(&overrides(yaml)).unwrap_err();
            assert!(err.contains("appearance.tokens"), "{yaml}: {err}");
        }
    }

    #[test]
    fn splits_channels() {
        assert_eq!(Rgb(0x1C1E24).channels(), (0x1C, 0x1E, 0x24));
    }
}
