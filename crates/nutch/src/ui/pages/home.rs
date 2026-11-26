//! The Home view: the media tile in the left of its two columns. The weather
//! tile and the calendar are later tasks.

use std::sync::Arc;

use nutch_core::action::Action;
use nutch_core::config::View;
use nutch_core::hit::Button;
use nutch_core::media::{Command, Media};
use nutch_core::text::TypeToken;
use nutch_render::draw::Panel;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::{Page, Placeholder};
use crate::ui::parts::{Bar, art, glyph};
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#expanded-views`: the columns are 1.4fr and 1fr.
const LEFT_SHARE: f32 = 1.4 / 2.4;
const PADDING: f32 = 14.0;
const ART: f32 = 84.0;
const PROGRESS: f32 = 4.0;
/// `docs/blueprint.html`: space between the controls.
const CONTROL_GAP: f32 = 16.0;

const PREVIOUS: char = '\u{E892}';
const PLAY: char = '\u{E768}';
const PAUSE: char = '\u{E769}';
const NEXT: char = '\u{E893}';

pub struct Home {
    root: ContainerVisual,
    tile: ContainerVisual,
    empty: Placeholder,
    shown: Option<Arc<Media>>,
    /// Where each control is, as (left, top, side) on the page.
    controls: Vec<(f32, f32, f32, Command)>,
}

impl Home {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.min_height))?;
        let empty = Placeholder::new(ctx, View::Home)?;
        root.Children()?.InsertAtTop(&empty.root)?;
        let tile = container(ctx.compositor, 0.0, 0.0)?;
        root.Children()?.InsertAtTop(&tile)?;
        Ok(Self {
            root,
            tile,
            empty,
            shown: None,
            controls: Vec::new(),
        })
    }

    /// The corner and size of the media tile, in pixels.
    fn tile_rect(ctx: &Ctx) -> (f32, f32, f32, f32) {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let inner = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let width = ((inner - ctx.px(t.island.gap)) * LEFT_SHARE).round();
        // The indicator takes a gap, its dots and a gap at the bottom.
        let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
        let height = ctx.px(t.size.expanded.min_height) - padding - below;
        (padding, padding, width, height)
    }

    fn build(&mut self, ctx: &Ctx, media: &Media) -> Result<()> {
        let t = &ctx.tokens;
        let (left, top, width, height) = Self::tile_rect(ctx);
        self.tile.Children()?.RemoveAll()?;
        self.tile.SetSize(nutch_render::draw::v2(width, height))?;
        place(&self.tile, left, top)?;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = Panel::new(
            ctx.compositor,
            width,
            height,
            radius,
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        self.tile.Children()?.InsertAtTop(&back.visual)?;

        let padding = ctx.px(PADDING);
        let side = ctx.px(ART);
        let cover = art(
            ctx,
            media.art_large.as_deref(),
            side,
            ctx.px(t.radius.art_expanded),
        )?;
        place(&cover, padding, (height - side) / 2.0)?;
        self.tile.Children()?.InsertAtTop(&cover)?;

        let x = 2.0 * padding + side;
        let column = width - x - padding;
        let limit = column / ctx.scale;
        let title = ctx.label(&media.title, TypeToken::Title, ctx.primary(), Some(limit))?;
        let artist = ctx.label(
            &media.artist,
            TypeToken::Caption,
            ctx.secondary(),
            Some(limit),
        )?;
        let bar = Bar::new(ctx, column, ctx.px(PROGRESS))?;
        let icon = ctx.px(t.icon.size_media_controls);

        // Title, artist, progress and controls, centered as a block.
        let (line, small) = (title.size().1, artist.size().1);
        let (tight, space) = (ctx.px(t.space[0]), ctx.px(t.space[1]));
        let block = line + tight + small + space + ctx.px(PROGRESS) + space + icon;
        let mut y = ((height - block) / 2.0).round();
        place(title.visual(), x, y)?;
        y += line + tight;
        place(artist.visual(), x, y)?;
        y += small + space;
        place(&bar.root, x, y)?;
        y += ctx.px(PROGRESS) + space;
        self.tile.Children()?.InsertAtTop(title.visual())?;
        self.tile.Children()?.InsertAtTop(artist.visual())?;
        self.tile.Children()?.InsertAtTop(&bar.root)?;

        if media.duration_ms > 0 {
            let position = media.position_now();
            let fraction = position as f32 / media.duration_ms as f32;
            if media.playing {
                // DWM extrapolates; no timer moves the bar.
                bar.run(fraction, media.duration_ms.saturating_sub(position))?;
            } else {
                bar.set(fraction)?;
            }
        }

        self.controls.clear();
        let middle = if media.playing { PAUSE } else { PLAY };
        let buttons = [
            (PREVIOUS, Command::Previous),
            (middle, Command::PlayPause),
            (NEXT, Command::Next),
        ];
        for (index, (picture, command)) in buttons.into_iter().enumerate() {
            let bx = x + index as f32 * (icon + ctx.px(CONTROL_GAP));
            let visual = glyph(ctx, picture, TypeToken::IconMediaControls, ctx.primary())?;
            place(visual.visual(), bx, y)?;
            self.tile.Children()?.InsertAtTop(visual.visual())?;
            self.controls.push((left + bx, top + y, icon, command));
        }
        Ok(())
    }
}

impl Page for Home {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, ctx: &Ctx) -> f32 {
        ctx.tokens.size.expanded.min_height
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let media = ctx.store.media.as_ref();
        if media == self.shown.as_ref() {
            return Ok(());
        }
        match media {
            Some(media) => self.build(ctx, media)?,
            None => {
                self.tile.Children()?.RemoveAll()?;
                self.controls.clear();
            }
        }
        self.empty.root.SetIsVisible(media.is_none())?;
        self.shown = media.cloned();
        Ok(())
    }

    fn tiles(&self) -> Vec<Visual> {
        [&self.tile, &self.empty.root]
            .into_iter()
            .filter_map(|visual| visual.cast().ok())
            .collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        // Targets are at least `size.hit_min` square.
        let hit = ctx.px(ctx.tokens.size.hit_min);
        self.controls
            .iter()
            .find(|&&(left, top, side, _)| {
                let (cx, cy) = (left + side / 2.0, top + side / 2.0);
                (x - cx).abs() <= hit / 2.0 && (y - cy).abs() <= hit / 2.0
            })
            .map(|&(.., command)| Action::Media(command))
    }
}
