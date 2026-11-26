//! Composition helpers: island visual, springs, surfaces, drawing, acrylic.

mod effect;
pub mod glass;
pub mod graphics;
pub mod island;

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
