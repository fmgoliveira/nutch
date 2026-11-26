//! The Home view: in the left of its two columns the media tile while
//! something plays, else the month; the weather in the right one. A player
//! paused while the island is open stays until it closes, so that it can be
//! resumed.

use std::sync::Arc;

use nutch_core::action::Action;

use nutch_core::hit::Button;
use nutch_core::media::{Command, Media, Repeat};
use nutch_core::text::TypeToken;
use nutch_render::draw::Panel;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use super::calendar::Calendar;
use super::weather::WeatherTile;
use crate::ui::parts::{Bar, art, glyph, media_color};
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#expanded-views`: the columns are 1.4fr and 1fr.
const LEFT_SHARE: f32 = 1.4 / 2.4;
const PADDING: f32 = 14.0;
const ART: f32 = 144.0;
const PROGRESS: f32 = 4.0;
/// `docs/blueprint.html`: space between the controls.
const CONTROL_GAP: f32 = 16.0;

const PREVIOUS: char = '\u{E892}';
const PLAY: char = '\u{E768}';
const PAUSE: char = '\u{E769}';
const NEXT: char = '\u{E893}';
const SHUFFLE: char = '\u{E8B1}';
const REPEAT_ALL: char = '\u{E8EE}';
const REPEAT_ONE: char = '\u{E8ED}';

pub struct Home {
    root: ContainerVisual,
    tile: ContainerVisual,
    calendar: Calendar,
    weather: WeatherTile,
    shown: Option<Arc<Media>>,
    /// The media tile is up and the island has not closed since.
    held: bool,
    /// Where each control is, as (left, top, side) on the page.
    controls: Vec<(f32, f32, f32, Command)>,
    /// The progress bar as (left, middle, width) on the page, and the length of
    /// what plays, when its position can be set.
    seek: Option<(f32, f32, f32, u64)>,
}

impl Home {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.min_height))?;
        let calendar = Calendar::new(ctx)?;
        root.Children()?.InsertAtTop(&calendar.root)?;
        let tile = container(ctx.compositor, 0.0, 0.0)?;
        root.Children()?.InsertAtTop(&tile)?;
        let weather = WeatherTile::new(ctx)?;
        root.Children()?.InsertAtTop(&weather.root)?;
        Ok(Self {
            root,
            tile,
            calendar,
            weather,
            shown: None,
            held: false,
            controls: Vec::new(),
            seek: None,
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

    /// The corner and size of the weather tile: the right column.
    fn weather_rect(ctx: &Ctx) -> (f32, f32, f32, f32) {
        let t = &ctx.tokens;
        let (left, top, width, height) = Self::tile_rect(ctx);
        let end = ctx.px(t.size.expanded.width) - ctx.px(t.island.padding);
        let x = left + width + ctx.px(t.island.gap);
        (x, top, end - x, height)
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

        // The column is as tall as the art: title and artist from its top, the
        // controls on its bottom and the progress between the two.
        let (line, small) = (title.size().1, artist.size().1);
        let (tight, space) = (ctx.px(t.space[0]), ctx.px(t.space[1]));
        let art_top = ((height - side) / 2.0).round();
        let controls_at = art_top + side - icon - tight;
        let words_end = art_top + space + line + tight + small;
        let mut y = art_top + space;
        place(title.visual(), x, y)?;
        y += line + tight;
        place(artist.visual(), x, y)?;
        y = ((words_end + controls_at - ctx.px(PROGRESS)) / 2.0).round();
        place(&bar.root, x, y)?;
        self.seek = (media.can_seek && media.duration_ms > 0).then(|| {
            let middle = top + y + ctx.px(PROGRESS) / 2.0;
            (left + x, middle, column, media.duration_ms)
        });
        y = controls_at;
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
        // Shuffle and repeat take the accent while on, and are left out where
        // the player has neither.
        let state = |on: bool| {
            if on {
                (media_color(ctx, media), 1.0)
            } else {
                ctx.secondary()
            }
        };
        let mut buttons = Vec::with_capacity(5);
        if let Some(on) = media.shuffle {
            buttons.push((SHUFFLE, Command::Shuffle(!on), state(on)));
        }
        buttons.push((PREVIOUS, Command::Previous, ctx.primary()));
        buttons.push((middle, Command::PlayPause, ctx.primary()));
        buttons.push((NEXT, Command::Next, ctx.primary()));
        if let Some(repeat) = media.repeat {
            let picture = if repeat == Repeat::Track {
                REPEAT_ONE
            } else {
                REPEAT_ALL
            };
            let color = state(repeat != Repeat::Off);
            buttons.push((picture, Command::Repeat(repeat.next()), color));
        }
        for (index, (picture, command, color)) in buttons.into_iter().enumerate() {
            let bx = x + index as f32 * (icon + ctx.px(CONTROL_GAP));
            let visual = glyph(ctx, picture, TypeToken::IconMediaControls, color)?;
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
        self.weather.update(ctx, Self::weather_rect(ctx))?;
        // What is already up stays through a pause until the island closes.
        let media = ctx
            .store
            .media
            .as_ref()
            .filter(|media| media.playing || self.held);
        self.held = media.is_some();
        // The day can change while nothing else does.
        self.calendar.root.SetIsVisible(media.is_none())?;
        if media.is_none() {
            self.calendar.update(ctx, Self::tile_rect(ctx))?;
        }
        if media == self.shown.as_ref() {
            return Ok(());
        }
        match media {
            Some(media) => self.build(ctx, media)?,
            None => {
                self.tile.Children()?.RemoveAll()?;
                self.controls.clear();
                self.seek = None;
            }
        }
        self.shown = media.cloned();
        Ok(())
    }

    fn rest(&mut self) {
        self.held = false;
        self.calendar.reset();
        self.weather.reset();
    }

    fn tiles(&self) -> Vec<Visual> {
        [&self.tile, &self.calendar.root, &self.weather.root]
            .into_iter()
            .filter_map(|visual| visual.cast().ok())
            .collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        match self.weather.click(ctx, x, y) {
            Ok(true) => return Some(Action::Redraw),
            Ok(false) => {}
            Err(()) => return Some(Action::Settings("Widgets")),
        }
        if self.shown.is_none() {
            return self.calendar.click(ctx, x, y).then_some(Action::Redraw);
        }
        // Targets are at least `size.hit_min` square.
        let hit = ctx.px(ctx.tokens.size.hit_min);
        if let Some((left, middle, width, duration)) = self.seek
            && x >= left
            && x <= left + width
            && (y - middle).abs() <= hit / 3.0
        {
            let position = (f64::from((x - left) / width) * duration as f64) as u64;
            return Some(Action::Media(Command::Seek(position)));
        }
        self.controls
            .iter()
            .find(|&&(left, top, side, _)| {
                let (cx, cy) = (left + side / 2.0, top + side / 2.0);
                (x - cx).abs() <= hit / 2.0 && (y - cy).abs() <= hit / 2.0
            })
            .map(|&(.., command)| Action::Media(command))
    }
}
