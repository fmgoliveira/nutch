//! Composition helpers: island visual, springs, surfaces, drawing, acrylic.

pub mod anim;
pub mod draw;
mod effect;
mod flare;
pub mod glass;
pub mod graphics;
pub mod icons;
pub mod island;
pub mod layer;
pub mod live;
pub mod sky;
pub mod text;

use nutch_core::tokens::Rgb;
use windows::UI::Color;

pub(crate) fn with_opacity(rgb: Rgb, opacity: f32) -> Color {
    let mut color = opaque(rgb);
    color.A = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    color
}

pub(crate) fn opaque(rgb: Rgb) -> Color {
    let (r, g, b) = rgb.channels();
    Color {
        A: 255,
        R: r,
        G: g,
        B: b,
    }
}
