//! What the island shows: the compact, activity and expanded layers of one
//! monitor, and the widgets in them.

pub mod activity;
pub mod compact;
pub mod pager;
pub mod pages;
pub mod parts;
pub mod slider;
pub mod strip;
pub mod touch;
pub mod widgets;

use std::sync::Arc;

use nutch_core::config::Config;
use nutch_core::island::Visible;
use nutch_core::store::Store;
use nutch_core::tokens::{Rgb, Tokens};
use nutch_render::anim;
use nutch_render::draw::Accents;
use nutch_render::graphics::Graphics;
use nutch_render::text::{TextEngine, TextVisual};
use windows::UI::Composition::{CompositionObject, Compositor, ContainerVisual};
use windows::core::{Interface, Result};

use crate::paint::Paint;

/// Everything drawing needs. Lengths in `tokens` are device-independent; use
/// [`Ctx::px`].
#[allow(dead_code)] // Used by the widgets that follow.
pub struct Ctx<'a> {
    pub compositor: &'a Compositor,
    pub graphics: &'a Graphics,
    pub text: &'a TextEngine,
    pub config: &'a Config,
    pub store: &'a Store,
    pub tokens: Arc<Tokens>,
    pub scale: f32,
    pub dpi: u32,
    /// The device name of this island's monitor, such as `\\.\DISPLAY1`.
    pub device: &'a str,
    /// The Windows accent color, or the configured one.
    pub accent: Rgb,
    /// The same color as brushes, for fills.
    pub accents: &'a Accents,
}

#[allow(dead_code)]
impl<'a> Ctx<'a> {
    pub fn new(shared: &Shared<'a>, scale: f32, dpi: u32, device: &'a str) -> Self {
        Ctx {
            compositor: shared.compositor,
            graphics: &shared.paint.graphics,
            text: &shared.paint.text,
            config: shared.config,
            store: shared.store,
            tokens: nutch_core::tokens::get(),
            scale,
            dpi,
            device,
            accent: shared.accent,
            accents: &shared.paint.accents,
        }
    }

    /// Device-independent pixels to whole physical pixels.
    pub fn px(&self, dip: f32) -> f32 {
        (dip * self.scale).round()
    }

    /// A visual of a string in the given style and color.
    pub fn label(
        &self,
        text: &str,
        token: nutch_core::text::TypeToken,
        color: (Rgb, f32),
        max_width: Option<f32>,
    ) -> Result<TextVisual> {
        let mut visual = TextVisual::new(self.compositor)?;
        visual.set_max_width(max_width.map(|width| self.px(width) as u32));
        self.set_label(&mut visual, text, token, color)?;
        Ok(visual)
    }

    /// A string wrapped onto at most `lines` lines of `width` pixels.
    pub fn paragraph(
        &self,
        text: &str,
        token: nutch_core::text::TypeToken,
        color: (Rgb, f32),
        width: f32,
        lines: u32,
    ) -> Result<TextVisual> {
        let mut visual = TextVisual::new(self.compositor)?;
        visual.set_max_width(Some(width.max(0.0) as u32));
        visual.set_lines(lines);
        self.set_label(&mut visual, text, token, color)?;
        Ok(visual)
    }

    /// The height a [`Ctx::paragraph`] would take, in pixels.
    pub fn paragraph_height(
        &self,
        text: &str,
        token: nutch_core::text::TypeToken,
        width: f32,
        lines: u32,
    ) -> f32 {
        self.text
            .size(text, token, self.dpi, width.max(0.0) as u32, lines)
            .map_or(0.0, |(_, height)| height)
    }

    /// Redraws `visual` if the string or its style changed.
    pub fn set_label(
        &self,
        visual: &mut TextVisual,
        text: &str,
        token: nutch_core::text::TypeToken,
        color: (Rgb, f32),
    ) -> Result<bool> {
        visual.set(
            self.graphics,
            self.text,
            text,
            token,
            color.0,
            color.1,
            self.dpi,
        )
    }

    /// The accent, light enough to read as text on the glass.
    pub fn accent_ink(&self) -> (Rgb, f32) {
        (self.accent.lifted(self.tokens.color.ink.primary, 0.75), 1.0)
    }

    /// The ink on a solid accent where a theme keeps the accent light
    /// (`color.accent_least`); elsewhere the same as [`Ctx::primary`].
    pub fn over_accent(&self) -> (Rgb, f32) {
        if self.tokens.color.accent_least > 0.0 {
            (self.tokens.color.glass.tint, 1.0)
        } else {
            self.primary()
        }
    }

    pub fn primary(&self) -> (Rgb, f32) {
        (self.tokens.color.ink.primary, 1.0)
    }

    pub fn secondary(&self) -> (Rgb, f32) {
        let ink = self.tokens.color.ink.secondary;
        (ink.color, ink.opacity)
    }

    pub fn quiet(&self) -> (Rgb, f32) {
        let ink = self.tokens.color.ink.quiet;
        (ink.color, ink.opacity)
    }
}

/// The parts of a [`Ctx`] that are the same on every monitor.
pub struct Shared<'a> {
    pub compositor: &'a Compositor,
    pub paint: &'a Paint,
    pub config: &'a Config,
    pub store: &'a Store,
    pub accent: Rgb,
}

/// A container of the given size in pixels.
pub fn container(compositor: &Compositor, width: f32, height: f32) -> Result<ContainerVisual> {
    let visual = compositor.CreateContainerVisual()?;
    visual.SetSize(nutch_render::draw::v2(width, height))?;
    Ok(visual)
}

pub fn place<T: Interface>(visual: &T, x: f32, y: f32) -> Result<()> {
    visual
        .cast::<windows::UI::Composition::Visual>()?
        .SetOffset(anim::center_point(x.round(), y.round()))
}

/// Stops a spring on `property` and puts `visual` at `x`, `y` at once. The
/// spring leaves the visual where it took it, and an offset equal to the last
/// one set by hand is not sent again, so another one is set first.
pub fn jump<T: Interface>(visual: &T, property: &str, x: f32, y: f32) -> Result<()> {
    anim::stop(visual, property)?;
    place(visual, x - 1.0, y - 1.0)?;
    place(visual, x, y)
}

/// The horizontal offset inside the island that centers `own` on it, for an
/// expression. It takes the island's own offset back out, so that the visual
/// stands on the same whole pixel of the window while the width springs.
pub const CENTERED: &str = "Floor((body.Canvas - own.Size.X) / 2 + 0.5) \
     - (body.Canvas - body.Size.X) / 2";

/// Keeps `visual` horizontally centered on the island, at `y` below the top of
/// its visible part.
pub fn center_on<T: Interface>(visual: &T, body: &CompositionObject, y: f32) -> Result<()> {
    let own: CompositionObject = visual.cast()?;
    anim::bind(
        visual,
        "Offset",
        &format!(
            "Vector3({CENTERED}, Max(0, -body.Offset.Y) + {}, 0)",
            y.floor()
        ),
        &[("body", body), ("own", &own)],
    )
}

/// Which layer a state shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerKind {
    Compact,
    Activity,
    Expanded,
    Strip,
    None,
}

pub fn layer_for(visible: Visible) -> LayerKind {
    match visible {
        Visible::Compact | Visible::Peek => LayerKind::Compact,
        Visible::Strip => LayerKind::Strip,
        // The drop prompt and the meaning of the dots are drawn where popups are.
        Visible::Activity(_) | Visible::DropTarget | Visible::Explain => LayerKind::Activity,
        Visible::Expanded(_) => LayerKind::Expanded,
        Visible::Hidden | Visible::Stashed => LayerKind::None,
    }
}
