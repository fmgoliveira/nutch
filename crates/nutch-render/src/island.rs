//! The island's visual tree. For now it is a placeholder: a solid compact pill.

use nutch_core::tokens::{color, island, size};
use windows::UI::Composition::{Compositor, ContainerVisual};
use windows::core::Result;
use windows_numerics::{Vector2, Vector3};

const PLACEHOLDER_WIDTH: f32 = 360.0;

pub struct Island {
    root: ContainerVisual,
}

impl Island {
    /// `canvas_width` is the window width in physical pixels.
    pub fn new(compositor: &Compositor, canvas_width: f32, scale: f32) -> Result<Self> {
        let size = Vector2 {
            X: PLACEHOLDER_WIDTH * scale,
            Y: size::COMPACT_HEIGHT * scale,
        };
        let radius = size.Y / 2.0;

        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        geometry.SetSize(size)?;
        geometry.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        })?;

        let surface = compositor.CreateSpriteVisual()?;
        surface.SetSize(size)?;
        surface.SetBrush(
            &compositor.CreateColorBrushWithColor(crate::opaque(color::GLASS_FALLBACK))?,
        )?;
        surface.SetClip(&compositor.CreateGeometricClipWithGeometry(&geometry)?)?;

        let root = compositor.CreateContainerVisual()?;
        root.SetSize(size)?;
        // Whole pixels keep the edges crisp.
        root.SetOffset(Vector3 {
            X: ((canvas_width - size.X) / 2.0).round(),
            Y: (island::OFFSET_TOP_FLOATING * scale).round(),
            Z: 0.0,
        })?;
        root.Children()?.InsertAtTop(&surface)?;

        Ok(Self { root })
    }

    pub fn visual(&self) -> &ContainerVisual {
        &self.root
    }
}
