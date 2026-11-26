//! Composition helpers: island visual, springs, surfaces, drawing, acrylic.

mod effect;
mod flare;
pub mod glass;
pub mod graphics;
pub mod icons;
pub mod island;
pub mod text;

use nutch_core::tokens::Rgb;
use windows::UI::Color;

pub(crate) fn opaque(rgb: Rgb) -> Color {
    let (r, g, b) = rgb.channels();
    Color {
        A: 255,
        R: r,
        G: g,
        B: b,
    }
}
