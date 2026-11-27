//! Pieces more than one layer uses: album art, the equalizer and glyphs.

use nutch_core::media::Media;
use nutch_core::store::Pixels;
use nutch_core::text::TypeToken;
use nutch_core::tokens::Rgb;
use nutch_render::anim;
use nutch_render::draw::{Bitmap, Panel, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::{Ctx, container, place};

/// `docs/blueprint.html`: four bars 3 px wide, 2 px apart, up to 14 px.
const BARS: usize = 4;
const BAR_WIDTH: f32 = 3.0;
const BAR_GAP: f32 = 2.0;
const BAR_HEIGHT: f32 = 14.0;
const BAR_REST: f32 = 4.0;
const BAR_PERIOD_MS: u64 = 900;
const BAR_DELAYS_MS: [u64; BARS] = [0, 600, 300, 450];

pub struct Equalizer {
    pub root: ContainerVisual,
    bars: Vec<Panel>,
    playing: bool,
    color: Rgb,
}

impl Equalizer {
    pub fn new(ctx: &Ctx, color: Rgb) -> Result<Self> {
        let (width, gap, height) = (ctx.px(BAR_WIDTH), ctx.px(BAR_GAP), ctx.px(BAR_HEIGHT));
        let total = BARS as f32 * width + (BARS - 1) as f32 * gap;
        let root = container(ctx.compositor, total, height)?;
        let mut bars = Vec::with_capacity(BARS);
        for index in 0..BARS {
            let bar = Panel::new(ctx.compositor, width, height, width / 2.0, color, 1.0)?;
            place(&bar.visual, index as f32 * (width + gap), 0.0)?;
            // Bars grow from the bottom.
            bar.visual.SetCenterPoint(anim::center_point(0.0, height))?;
            bar.visual.SetScale(windows_numerics::Vector3 {
                X: 1.0,
                Y: BAR_REST / BAR_HEIGHT,
                Z: 1.0,
            })?;
            root.Children()?.InsertAtTop(&bar.visual)?;
            bars.push(bar);
        }
        Ok(Self {
            root,
            bars,
            playing: false,
            color,
        })
    }

    /// The loop runs in DWM; it is stopped when nothing plays, so that a paused
    /// player costs nothing.
    pub fn set(&mut self, playing: bool, color: Rgb) -> Result<()> {
        if color != self.color {
            self.color = color;
            for bar in &self.bars {
                bar.set_color(color, 1.0)?;
            }
        }
        if playing == self.playing {
            return Ok(());
        }
        self.playing = playing;
        let rest = BAR_REST / BAR_HEIGHT;
        for (bar, delay) in self.bars.iter().zip(BAR_DELAYS_MS) {
            // Under reduced motion the bars stand still.
            if playing && !nutch_core::tokens::get().motion.reduced {
                let frames = [rest, 1.0, rest];
                anim::cycle(&bar.visual, "Scale.Y", &frames, BAR_PERIOD_MS, delay)?;
            } else {
                anim::stop(&bar.visual, "Scale.Y")?;
            }
        }
        Ok(())
    }
}

/// The tint of the art, or the accent when tinting is off or there is none.
pub fn media_color(ctx: &Ctx, media: &Media) -> Rgb {
    let ink = ctx.tokens.color.ink.primary;
    media
        .tint
        .filter(|_| ctx.config.appearance.media_tint)
        // Album colors are made for dark glass; light glass takes them darker.
        .map(|tint| {
            if ink.lightness() < 0.5 {
                tint.dimmed(ink, 0.55)
            } else {
                tint
            }
        })
        .unwrap_or(ctx.accent)
}

/// Album art of `side` pixels with the given corner radius, or an empty tile
/// with a note when there is none.
pub fn art(ctx: &Ctx, pixels: Option<&Pixels>, side: f32, radius: f32) -> Result<ContainerVisual> {
    let root = container(ctx.compositor, side, side)?;
    match pixels {
        Some(pixels) => {
            let bitmap = Bitmap::new(ctx.graphics, ctx.compositor, pixels, side, side, radius)?;
            root.Children()?.InsertAtTop(&bitmap.visual)?;
        }
        None => {
            let tile = &ctx.tokens.color.tile;
            let panel = Panel::new(ctx.compositor, side, side, radius, tile.color, tile.opacity)?;
            root.Children()?.InsertAtTop(&panel.visual)?;
            let note = glyph(ctx, '\u{E8D6}', TypeToken::Icon, ctx.secondary())?;
            let (width, height) = note.size();
            place(note.visual(), (side - width) / 2.0, (side - height) / 2.0)?;
            root.Children()?.InsertAtTop(note.visual())?;
        }
    }
    Ok(root)
}

/// One icon of the icon font.
pub fn glyph(ctx: &Ctx, icon: char, token: TypeToken, color: (Rgb, f32)) -> Result<TextVisual> {
    ctx.label(&icon.to_string(), token, color, None)
}

/// A horizontal bar: a track and a fill whose width is set or animated.
pub struct Bar {
    pub root: ContainerVisual,
    pub fill: Panel,
    width: f32,
    height: f32,
}

impl Bar {
    pub fn new(ctx: &Ctx, width: f32, height: f32) -> Result<Self> {
        let root = container(ctx.compositor, width, height)?;
        let track = ctx.tokens.color.track;
        let radius = height / 2.0;
        let back = Panel::new(
            ctx.compositor,
            width,
            height,
            radius,
            track.color,
            track.opacity,
        )?;
        let fill = Panel::new(
            ctx.compositor,
            width,
            height,
            radius,
            ctx.tokens.color.ink.primary,
            1.0,
        )?;
        fill.geometry.SetSize(v2(0.0, height))?;
        root.Children()?.InsertAtTop(&back.visual)?;
        root.Children()?.InsertAtTop(&fill.visual)?;
        Ok(Self {
            root,
            fill,
            width,
            height,
        })
    }

    /// The pixels filled for a fraction of the whole.
    pub fn length(&self, fraction: f32) -> f32 {
        (fraction.clamp(0.0, 1.0) * self.width).round()
    }

    pub fn set(&self, fraction: f32) -> Result<()> {
        anim::stop(&self.fill.geometry, "Size.X")?;
        self.fill
            .geometry
            .SetSize(v2(self.length(fraction), self.height))
    }

    /// Springs to a new value, retargeting one already moving.
    pub fn spring_to(&self, fraction: f32, spring: nutch_core::tokens::Spring) -> Result<()> {
        anim::spring(&self.fill.geometry, "Size.X", self.length(fraction), spring)
    }

    /// Fills steadily from `fraction` to the end over `duration_ms`.
    pub fn run(&self, fraction: f32, duration_ms: u64) -> Result<()> {
        anim::linear(
            &self.fill.geometry,
            "Size.X",
            self.length(fraction),
            self.width,
            duration_ms,
        )
    }
}
