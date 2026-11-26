//! `media`: while something plays, the chip that takes the place of its slot:
//! art, title (scrolling when long) and equalizer.

use std::sync::Arc;

use nutch_core::media::Media;
use nutch_core::text::TypeToken;
use nutch_render::anim;
use nutch_render::draw::v2;
use nutch_render::text::TextVisual;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::parts::{Equalizer, art, media_color};
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`: the art and the space around it.
const ART: f32 = 24.0;
const GAP: f32 = 8.0;
/// The title is at most 20 characters wide; this also keeps the chip clear of
/// the centered clock in the widest island.
const MAX_CHARS: usize = 20;
const MAX_TITLE: f32 = 112.0;
/// Marquee speed, in device-independent pixels per second.
const SPEED: f32 = 30.0;

pub struct Chip {
    root: ContainerVisual,
    shown: Option<(Arc<Media>, f32)>,
    equalizer: Option<Equalizer>,
}

impl Chip {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            shown: None,
            equalizer: None,
        })
    }

    fn build(&mut self, ctx: &Ctx, media: &Media) -> Result<f32> {
        self.root.Children()?.RemoveAll()?;
        let side = ctx.px(ART);
        let gap = ctx.px(GAP);
        let cover = art(
            ctx,
            media.art_small.as_deref(),
            side,
            ctx.px(ctx.tokens.radius.art_compact),
        )?;
        self.root.Children()?.InsertAtTop(&cover)?;

        let mut x = side + gap;
        let title = self.title(ctx, &media.title, side)?;
        place(&title, x, 0.0)?;
        self.root.Children()?.InsertAtTop(&title)?;
        x += title.Size()?.X + gap;

        let mut equalizer = Equalizer::new(ctx, media_color(ctx, media))?;
        let size = equalizer.root.Size()?;
        place(&equalizer.root, x, (side - size.Y) / 2.0)?;
        self.root.Children()?.InsertAtTop(&equalizer.root)?;
        equalizer.set(media.playing, media_color(ctx, media))?;
        self.equalizer = Some(equalizer);

        let width = x + size.X;
        self.root.SetSize(v2(width, side))?;
        Ok(width)
    }

    /// The title in a window of limited width, scrolling back and forth when it
    /// does not fit.
    fn title(&self, ctx: &Ctx, text: &str, height: f32) -> Result<ContainerVisual> {
        let label = ctx.label(text, TypeToken::Compact, ctx.primary(), None)?;
        let (full, text_height) = label.size();
        let first: String = text.chars().take(MAX_CHARS).collect();
        let limit = if first.len() < text.len() {
            let mut probe = TextVisual::new(ctx.compositor)?;
            ctx.set_label(&mut probe, &first, TypeToken::Compact, ctx.primary())?;
            probe.size().0
        } else {
            full
        };
        let width = limit.min(ctx.px(MAX_TITLE)).min(full);
        let window = container(ctx.compositor, width, height)?;
        window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        place(label.visual(), 0.0, (height - text_height) / 2.0)?;
        window.Children()?.InsertAtTop(label.visual())?;
        let over = full - width;
        if over > 0.0 {
            // Rest, scroll to the end, rest, scroll back.
            let seconds = over / ctx.scale / SPEED;
            let duration = ((4.0 + 2.0 * seconds) * 1000.0) as u64;
            let rest = 2.0 / (4.0 + 2.0 * seconds);
            let travel = seconds / (4.0 + 2.0 * seconds);
            anim::keyframes(
                label.visual(),
                "Offset.X",
                &[
                    (0.0, 0.0),
                    (rest, 0.0),
                    (rest + travel, -over),
                    (2.0 * rest + travel, -over),
                    (1.0, 0.0),
                ],
                duration,
            )?;
        }
        Ok(window)
    }
}

impl Item for Chip {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn takes_over(&self, ctx: &Ctx) -> bool {
        ctx.store.media.as_ref().is_some_and(|media| media.playing)
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(media) = ctx.store.media.as_ref().filter(|media| media.playing) else {
            // Nothing plays: drop the visuals, and their animations with them.
            if self.shown.take().is_some() {
                self.root.Children()?.RemoveAll()?;
                self.equalizer = None;
            }
            return Ok(0.0);
        };
        if let Some((shown, width)) = &self.shown
            && shown.same_track(media)
            && shown.art_small == media.art_small
        {
            return Ok(*width);
        }
        let width = self.build(ctx, media)?;
        self.shown = Some((media.clone(), width));
        Ok(width)
    }
}
