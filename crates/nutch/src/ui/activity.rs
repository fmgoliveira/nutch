//! The activity layer: one layout per kind of payload.

use nutch_core::activity::{Activity, Kind, Payload};
use nutch_core::text::TypeToken;
use windows::UI::Composition::{CompositionObject, ContainerVisual};
use windows::core::Result;

use super::parts::{Equalizer, art, media_color};
use super::{Ctx, center_on, container, place};

pub struct ActivityView {
    root: ContainerVisual,
    shown: Option<(Kind, Payload)>,
}

impl ActivityView {
    pub fn new(ctx: &Ctx, layer: &ContainerVisual, body: &CompositionObject) -> Result<Self> {
        let size = &ctx.tokens.size.activity;
        let root = container(
            ctx.compositor,
            ctx.px(size.width),
            ctx.px(size.height_single),
        )?;
        center_on(&root, body, 0.0)?;
        layer.Children()?.InsertAtTop(&root)?;
        Ok(Self { root, shown: None })
    }

    /// Shows `activity`, rebuilding only when it changed.
    pub fn update(&mut self, ctx: &Ctx, activity: &Activity) -> Result<()> {
        let wanted = (activity.kind, activity.payload.clone());
        if self.shown.as_ref() == Some(&wanted) {
            return Ok(());
        }
        self.root.Children()?.RemoveAll()?;
        let size = self.root.Size()?;
        let padding = ctx.px(ctx.tokens.island.padding);
        match &activity.payload {
            Payload::Media(media) => {
                let side = ctx.px(ctx.tokens.size.compact.height - ctx.tokens.island.gap);
                let cover = art(
                    ctx,
                    media.art_small.as_deref(),
                    side,
                    ctx.px(ctx.tokens.radius.art_compact),
                )?;
                place(&cover, padding, (size.Y - side) / 2.0)?;
                let mut equalizer = Equalizer::new(ctx, media_color(ctx, media))?;
                equalizer.set(media.playing, media_color(ctx, media))?;
                let bars = equalizer.root.Size()?;
                place(
                    &equalizer.root,
                    size.X - padding - bars.X,
                    (size.Y - bars.Y) / 2.0,
                )?;
                let x = padding + side + ctx.px(ctx.tokens.island.gap);
                let room = size.X - x - bars.X - padding - ctx.px(ctx.tokens.island.gap);
                let title = ctx.label(
                    &media.title,
                    TypeToken::Body,
                    ctx.primary(),
                    Some(room / ctx.scale),
                )?;
                place(title.visual(), x, (size.Y - title.size().1) / 2.0)?;
                let children = self.root.Children()?;
                children.InsertAtTop(&cover)?;
                children.InsertAtTop(title.visual())?;
                children.InsertAtTop(&equalizer.root)?;
            }
            Payload::Text(text) => {
                let max = ctx.tokens.size.activity.width - 2.0 * ctx.tokens.island.padding;
                let label = ctx.label(text, TypeToken::Body, ctx.primary(), Some(max))?;
                let (width, height) = label.size();
                place(
                    label.visual(),
                    (size.X - width) / 2.0,
                    (size.Y - height) / 2.0,
                )?;
                self.root.Children()?.InsertAtTop(label.visual())?;
            }
        }
        self.shown = Some(wanted);
        Ok(())
    }
}
