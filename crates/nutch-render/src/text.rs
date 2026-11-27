//! Text and icons, drawn with DirectWrite into composition surfaces only when
//! what they show changes.

use std::cell::{Cell, RefCell};

use nutch_core::text::{BoundedCache, Family, TypeToken};
use nutch_core::tokens::{self, Rgb};
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionStretch, CompositionSurfaceBrush, Compositor,
    SpriteVisual,
};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextLayout,
};
use windows::Win32::System::WinRT::Composition::ICompositionDrawingSurfaceInterop;
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::graphics::{self, Graphics};

/// Far more than the strings on screen at any moment.
const LAYOUT_CACHE_SIZE: usize = 64;

#[derive(Clone, PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    token: TypeToken,
    dpi: u32,
    /// Longer text ends in an ellipsis; pixels.
    max_width: Option<u32>,
    /// More than one wraps at `max_width`, onto at most this many.
    lines: u32,
}

/// A laid-out string and the surface size, in pixels, that holds it.
#[derive(Clone)]
struct Measured {
    layout: IDWriteTextLayout,
    width: i32,
    height: i32,
}

/// DirectWrite state shared by every text and icon visual.
pub struct TextEngine {
    factory: IDWriteFactory,
    layouts: RefCell<BoundedCache<LayoutKey, Measured>>,
    redraws: Cell<u64>,
}

impl TextEngine {
    pub fn new() -> Result<Self> {
        // SAFETY: plain factory creation.
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self {
            factory,
            layouts: RefCell::new(BoundedCache::new(LAYOUT_CACHE_SIZE)),
            redraws: Cell::new(0),
        })
    }

    /// The size in pixels `text` would take, wrapped onto at most `lines`
    /// lines of `max_width` pixels.
    pub fn size(
        &self,
        text: &str,
        token: TypeToken,
        dpi: u32,
        max_width: u32,
        lines: u32,
    ) -> Result<(f32, f32)> {
        let measured = self.measure(LayoutKey {
            text: text.to_owned(),
            token,
            dpi,
            max_width: Some(max_width),
            lines,
        })?;
        Ok((measured.width as f32, measured.height as f32))
    }

    fn measure(&self, key: LayoutKey) -> Result<Measured> {
        self.layouts
            .borrow_mut()
            .get_or_try_insert(key.clone(), || self.build(&key))
    }

    /// Lays out at physical pixel size, so surfaces are drawn 1:1.
    fn build(&self, key: &LayoutKey) -> Result<Measured> {
        let (size, weight) = key.token.size_weight();
        let size = size * key.dpi as f32 / 96.0;
        let t = tokens::get();
        let family = windows::core::HSTRING::from(match key.token.family() {
            Family::Display => t.text.family.display.as_str(),
            Family::Text => t.text.family.text.as_str(),
            Family::Icons => t.text.family.icons.as_str(),
        });
        let text: Vec<u16> = key.text.encode_utf16().collect();
        let icon = key.token.family() == Family::Icons;
        // SAFETY: all strings are valid for the duration of the calls, and
        // DirectWrite copies what it keeps.
        unsafe {
            let format = self.factory.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT(i32::from(weight)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // An icon is centered in a square of its token size.
            let side = size.ceil();
            if icon {
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            let (max_width, max_height) = if icon {
                (side, side)
            } else {
                (f32::from(u16::MAX), 0.0)
            };
            let layout = self
                .factory
                .CreateTextLayout(&text, &format, max_width, max_height)?;
            if icon {
                return Ok(Measured {
                    layout,
                    width: side as i32,
                    height: side as i32,
                });
            }
            if t.text.numerals == "tabular" {
                // Affects digits only, so values do not shift as they change.
                let typography = self.factory.CreateTypography()?;
                typography.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })?;
                layout.SetTypography(
                    &typography,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: text.len() as u32,
                    },
                )?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            if let Some(max) = key.max_width
                && key.lines > 1
            {
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                layout.SetMaxWidth(max as f32)?;
                layout.SetMaxHeight(f32::from(u16::MAX))?;
                layout.GetMetrics(&mut metrics)?;
                if metrics.lineCount > key.lines {
                    let line = metrics.height / metrics.lineCount as f32;
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let sign = self.factory.CreateEllipsisTrimmingSign(&format)?;
                    layout.SetTrimming(&trimming, &sign)?;
                    layout.SetMaxHeight(line * key.lines as f32 + 0.5)?;
                    layout.GetMetrics(&mut metrics)?;
                }
            } else if let Some(max) = key.max_width
                && metrics.widthIncludingTrailingWhitespace > max as f32
            {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let sign = self.factory.CreateEllipsisTrimmingSign(&format)?;
                layout.SetTrimming(&trimming, &sign)?;
                layout.SetMaxWidth(max as f32)?;
                layout.GetMetrics(&mut metrics)?;
            }
            Ok(Measured {
                layout,
                width: metrics.widthIncludingTrailingWhitespace.ceil().max(1.0) as i32,
                height: metrics.height.ceil().max(1.0) as i32,
            })
        }
    }
}

#[derive(Clone, PartialEq)]
struct Shown {
    key: LayoutKey,
    color: Rgb,
    opacity: f32,
}

/// A sprite showing one string. Icons are strings of one glyph.
pub struct TextVisual {
    sprite: SpriteVisual,
    brush: CompositionSurfaceBrush,
    surface: Option<CompositionDrawingSurface>,
    shown: Option<Shown>,
    max_width: Option<u32>,
    lines: u32,
    size: (f32, f32),
}

impl TextVisual {
    pub fn new(compositor: &Compositor) -> Result<Self> {
        let brush = compositor.CreateSurfaceBrush()?;
        brush.SetStretch(CompositionStretch::None)?;
        let sprite = compositor.CreateSpriteVisual()?;
        sprite.SetBrush(&brush)?;
        Ok(Self {
            sprite,
            brush,
            surface: None,
            shown: None,
            max_width: None,
            lines: 1,
            size: (0.0, 0.0),
        })
    }

    pub fn visual(&self) -> &SpriteVisual {
        &self.sprite
    }

    /// Limits the width, in pixels, from the next [`TextVisual::set`] on.
    pub fn set_max_width(&mut self, max_width: Option<u32>) {
        self.max_width = max_width;
    }

    /// Wraps onto at most this many lines, with a maximum width set.
    pub fn set_lines(&mut self, lines: u32) {
        self.lines = lines.max(1);
    }

    /// The size of what is shown, in pixels.
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Shows `text`, redrawing only if the text, token, DPI or color differ
    /// from what is already there. Returns whether it redrew.
    #[allow(clippy::too_many_arguments)]
    pub fn set(
        &mut self,
        graphics: &Graphics,
        engine: &TextEngine,
        text: &str,
        token: TypeToken,
        color: Rgb,
        opacity: f32,
        dpi: u32,
    ) -> Result<bool> {
        let wanted = Shown {
            key: LayoutKey {
                text: text.to_owned(),
                token,
                dpi,
                max_width: self.max_width,
                lines: self.lines,
            },
            color,
            opacity,
        };
        if self.shown.as_ref() == Some(&wanted) {
            return Ok(false);
        }
        let measured = engine.measure(wanted.key.clone())?;
        let surface = self.surface_of(graphics, measured.width, measured.height)?;
        let (r, g, b) = color.channels();
        let ink = D2D1_COLOR_F {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: opacity,
        };
        graphics::draw(&surface, |context, offset| {
            // SAFETY: the context is between BeginDraw and EndDraw, and the
            // layout outlives the call.
            unsafe {
                context.SetDpi(96.0, 96.0);
                // ClearType needs an opaque background; these are transparent.
                context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                context.Clear(None);
                let brush = context.CreateSolidColorBrush(&ink, None)?;
                context.DrawTextLayout(
                    Vector2 {
                        X: offset.x as f32,
                        Y: offset.y as f32,
                    },
                    &measured.layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            Ok(())
        })?;
        self.shown = Some(wanted);
        engine.redraws.set(engine.redraws.get() + 1);
        log::debug!(
            "text redraw #{}: {:?} {}",
            engine.redraws.get(),
            token,
            text.escape_unicode()
        );
        Ok(true)
    }

    /// The surface, created or resized to the given pixel size.
    fn surface_of(
        &mut self,
        graphics: &Graphics,
        width: i32,
        height: i32,
    ) -> Result<CompositionDrawingSurface> {
        let surface = match &self.surface {
            Some(surface) => {
                let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
                // SAFETY: no draw is in progress on this surface.
                unsafe {
                    interop.Resize(SIZE {
                        cx: width,
                        cy: height,
                    })?;
                }
                surface.clone()
            }
            None => {
                let surface = graphics.surface(width as f32, height as f32)?;
                self.brush.SetSurface(&surface)?;
                self.surface = Some(surface.clone());
                surface
            }
        };
        self.size = (width as f32, height as f32);
        self.sprite.SetSize(Vector2 {
            X: width as f32,
            Y: height as f32,
        })?;
        Ok(surface)
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::DirectWrite::IDWriteFontCollection;

    use super::*;

    /// DirectWrite substitutes a missing family without saying so.
    #[test]
    #[ignore = "needs the Windows 11 fonts, which CI images may lack"]
    fn font_families_are_installed() {
        let engine = TextEngine::new().unwrap();
        let mut fonts: Option<IDWriteFontCollection> = None;
        // SAFETY: valid out pointers and static strings.
        unsafe {
            engine
                .factory
                .GetSystemFontCollection(&mut fonts, false)
                .unwrap();
            let fonts = fonts.unwrap();
            for name in [
                w!("Segoe UI Variable Display"),
                w!("Segoe UI Variable Text"),
                w!("Segoe Fluent Icons"),
            ] {
                let (mut index, mut exists) = (0, Default::default());
                fonts.FindFamilyName(name, &mut index, &mut exists).unwrap();
                assert!(exists.as_bool(), "{}", name.to_string().unwrap());
            }
        }
    }
}
