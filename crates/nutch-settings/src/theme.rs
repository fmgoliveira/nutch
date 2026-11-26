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

/// Cards are the island's tiles, so their radius is the concentric one.
pub fn card_radius() -> u8 {
    let t = tokens::get();
    (t.radius.island_max - t.island.padding).round() as u8
}

/// Controls are pills, as everything on the island is.
pub const PILL: u8 = 255;

#[derive(Clone, Copy)]
pub struct Palette {
    pub ink: Color32,
    pub dim: Color32,
    /// What is on or selected: the white of the island's active dot.
    pub active: Color32,
    /// Text and knobs on top of `active`.
    pub on_active: Color32,
    /// The accent as the island's "on" toggle tiles use it.
    pub accent_tile: Color32,
    pub tile: Color32,
    pub tile_hover: Color32,
    pub track: Color32,
    pub stroke: Color32,
    pub highlight: Color32,
    /// The tint over the blurred backdrop.
    pub glass: Color32,
    /// Where nothing blurred is behind, as in menus.
    pub solid: Color32,
}

fn color(rgb: Rgb, opacity: f32) -> Color32 {
    let (r, g, b) = rgb.channels();
    Color32::from_rgba_unmultiplied(r, g, b, (opacity * 255.0).round() as u8)
}

pub fn palette() -> Palette {
    let t = tokens::get();
    let c = &t.color;
    let accent = system::accent().unwrap_or(c.ink.primary);
    Palette {
        ink: color(c.ink.primary, 1.0),
        dim: color(c.ink.secondary.color, c.ink.secondary.opacity),
        active: color(c.ink.primary, 1.0),
        on_active: color(c.glass.tint, 1.0),
        accent_tile: color(accent, c.accent_tile_opacity),
        tile: color(c.tile.color, c.tile.opacity),
        tile_hover: color(c.tile.color, c.tile.hover_opacity),
        track: color(c.track.color, c.track.opacity),
        stroke: color(c.glass.stroke, c.glass.stroke_opacity),
        highlight: color(c.glass.highlight, c.glass.highlight_opacity),
        glass: color(c.glass.tint, c.glass.tint_opacity),
        solid: color(c.glass.fallback, 1.0),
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

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(p.ink);
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = p.solid;
    visuals.window_stroke = Stroke::new(1.0, p.stroke);
    visuals.extreme_bg_color = p.tile;
    visuals.selection.bg_fill = p.accent_tile;
    visuals.selection.stroke = Stroke::new(1.0, p.ink);
    visuals.menu_corner_radius = CornerRadius::same(card_radius());
    let widgets = &mut visuals.widgets;
    for (style, fill) in [
        (&mut widgets.noninteractive, p.tile),
        (&mut widgets.inactive, p.tile_hover),
        (&mut widgets.hovered, p.track),
        (&mut widgets.active, p.track),
        (&mut widgets.open, p.track),
    ] {
        style.corner_radius = CornerRadius::same(PILL);
        style.bg_fill = fill;
        style.weak_bg_fill = fill;
        style.bg_stroke = Stroke::NONE;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.stroke);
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
        style.spacing.combo_width = 140.0;
    });
}
