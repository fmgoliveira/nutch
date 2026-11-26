//! The look of the window: Windows 11 fonts and icons, and colors from the
//! island's design tokens.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use nutch_core::tokens::{self, Rgb};

use crate::system;

/// Font families added to egui's.
const SEMIBOLD: &str = "semibold";
const ICONS: &str = "icons";

/// Corner radius of cards and of controls.
pub const CARD_RADIUS: u8 = 10;
pub const CONTROL_RADIUS: u8 = 6;

#[derive(Clone, Copy)]
pub struct Palette {
    pub ink: Color32,
    pub dim: Color32,
    pub accent: Color32,
    /// Text and knobs on top of the accent.
    pub on_accent: Color32,
    pub card: Color32,
    pub card_edge: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    /// The page behind the cards.
    pub page: Color32,
    pub sidebar: Color32,
}

fn color(rgb: Rgb, opacity: f32) -> Color32 {
    let (r, g, b) = rgb.channels();
    Color32::from_rgba_unmultiplied(r, g, b, (opacity * 255.0).round() as u8)
}

pub fn palette() -> Palette {
    let t = tokens::get();
    let ink = t.color.ink.primary;
    let accent = system::accent().unwrap_or(Rgb(0x4CC2FF));
    let (r, g, b) = accent.channels();
    // Dark text on light accents, light text on dark ones.
    let luminance = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b);
    Palette {
        ink: color(ink, 1.0),
        dim: color(ink, t.color.ink.secondary.opacity),
        accent: color(accent, 1.0),
        on_accent: if luminance > 140.0 {
            Color32::from_rgb(16, 18, 22)
        } else {
            Color32::WHITE
        },
        card: color(t.color.tile.color, 0.045),
        card_edge: color(t.color.tile.color, t.color.tile.opacity),
        control: color(t.color.tile.color, t.color.tile.hover_opacity),
        control_hover: color(t.color.tile.color, t.color.track.opacity),
        // Mostly opaque, so text stays readable over the backdrop.
        page: color(t.color.glass.fallback, 0.82),
        sidebar: color(t.color.glass.tint, 0.45),
    }
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS.into()))
}

/// Adds the system's Segoe fonts. A missing file leaves egui's own font, so
/// the families always exist.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut load = |name: &str, file: &str| {
        let bytes = std::fs::read(format!(r"{windows}\Fonts\{file}")).ok()?;
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
        Some(name.to_owned())
    };
    let regular = load("segoe", "segoeui.ttf");
    let bold = load("segoe-semibold", "seguisb.ttf");
    let symbols = load("segoe-icons", "SegoeIcons.ttf");

    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let family = |first: Option<String>| {
        first
            .into_iter()
            .chain(fallback.iter().cloned())
            .collect::<Vec<_>>()
    };
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), family(bold));
    fonts
        .families
        .insert(FontFamily::Name(ICONS.into()), family(symbols));
    fonts
        .families
        .insert(FontFamily::Proportional, family(regular));
    fonts
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let p = palette();
    let t = tokens::get();
    let solid = color(t.color.glass.fallback, 1.0);

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(p.ink);
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = solid;
    visuals.extreme_bg_color = Color32::from_black_alpha(60);
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0, p.on_accent);
    visuals.slider_trailing_fill = true;
    visuals.menu_corner_radius = CornerRadius::same(CARD_RADIUS);
    let widgets = &mut visuals.widgets;
    for (style, fill) in [
        (&mut widgets.noninteractive, p.control),
        (&mut widgets.inactive, p.control),
        (&mut widgets.hovered, p.control_hover),
        (&mut widgets.active, p.control_hover),
        (&mut widgets.open, p.control_hover),
    ] {
        style.corner_radius = CornerRadius::same(CONTROL_RADIUS);
        style.bg_fill = fill;
        style.weak_bg_fill = fill;
        style.bg_stroke = Stroke::NONE;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.card_edge);
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, semibold(26.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.slider_width = 160.0;
        style.spacing.slider_rail_height = 4.0;
        style.spacing.combo_width = 140.0;
    });
}
