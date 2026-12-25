//! The Home view: in the left of its two columns the media tile while a player
//! has something loaded, playing or paused, else the month. The right one is
//! the weather; beside a player it shares it with a date card, which grows
//! into the month.

use std::sync::Arc;

use nutch_core::action::Action;

use nutch_core::hit::Button;
use nutch_core::media::{Command, Media, Repeat};
use nutch_core::text::TypeToken;
use nutch_render::anim;
use nutch_render::draw::Panel;
use nutch_render::layer::Layer;
use windows::UI::Composition::{ContainerVisual, SpriteVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use super::calendar::{Calendar, DateCard, Month, VIEW_HEIGHT};
use super::detail::{Rect, spring_to, surface};
use super::weather::WeatherTile;
use crate::ui::parts::{Bar, art, glyph, media_color};
use crate::ui::touch::Spot;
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
const OPEN_APP: char = '\u{E8A7}';

/// The calendar grown out of the date card, over the whole view.
struct Grown {
    root: ContainerVisual,
    back: nutch_render::draw::Panel,
    content: Layer,
    calendar: Calendar,
}

pub struct Home {
    root: ContainerVisual,
    /// Everything that fades while the calendar is grown.
    grid: ContainerVisual,
    date: DateCard,
    /// The date card was clicked.
    open: bool,
    grown: Option<Grown>,
    /// A calendar on its way back, removed before the next one.
    leaving: Option<Grown>,
    /// The weather covers the date card, which is then faded out.
    covered: bool,
    tile: ContainerVisual,
    calendar: Calendar,
    weather: WeatherTile,
    shown: Option<Arc<Media>>,

    /// Where each control is, as (left, top, side) on the page.
    controls: Vec<(f32, f32, f32, Command)>,
    /// The icons of those, and of the button below, in the same order.
    faces: Vec<SpriteVisual>,
    open_face: Option<SpriteVisual>,
    /// The progress bar as (left, middle, width) on the page, and the length of
    /// what plays, when its position can be set.
    seek: Option<(f32, f32, f32, u64)>,
    seek_face: Option<ContainerVisual>,
    /// The button that brings up the player, as (left, top, side), and the
    /// player's id.
    open_app: Option<(f32, f32, f32, String)>,
}

impl Home {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.min_height))?;
        let grid = container(ctx.compositor, ctx.px(size.width), ctx.px(size.min_height))?;
        root.Children()?.InsertAtTop(&grid)?;
        let calendar = Calendar::new(ctx)?;
        grid.Children()?.InsertAtTop(&calendar.root)?;
        let tile = container(ctx.compositor, 0.0, 0.0)?;
        grid.Children()?.InsertAtTop(&tile)?;
        let date = DateCard::new(ctx)?;
        grid.Children()?.InsertAtTop(&date.root)?;
        // Over the date card, which it grows to cover.
        let weather = WeatherTile::new(ctx)?;
        grid.Children()?.InsertAtTop(&weather.root)?;
        Ok(Self {
            root,
            grid,
            date,
            open: false,
            grown: None,
            leaving: None,
            covered: false,
            tile,
            calendar,
            weather,
            shown: None,
            controls: Vec::new(),
            faces: Vec::new(),
            open_face: None,
            seek: None,
            seek_face: None,
            open_app: None,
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

    /// The bottom half of the right column.
    fn date_rect(ctx: &Ctx) -> Rect {
        let (x, top, width, height) = Self::weather_rect(ctx);
        let half = WeatherTile::half_height(ctx, height);
        let below = half + ctx.px(ctx.tokens.island.gap);
        (x, top + below, width, height - below)
    }

    /// Draws, redraws or puts back the grown calendar.
    fn grow(&mut self, ctx: &Ctx) -> Result<()> {
        let motion = &ctx.tokens.motion;
        if !self.open {
            if let Some(mut grown) = self.grown.take() {
                grown.content.hide()?;
                spring_to(ctx, &grown.back, Self::date_rect(ctx))?;
                let duration = &motion.duration;
                anim::ease(
                    &grown.root,
                    "Opacity",
                    Some(1.0),
                    0.0,
                    duration.base,
                    duration.fast,
                )?;
                let (delay, fade) = (motion.content.out_ms, motion.content.in_ms);
                anim::ease(&self.grid, "Opacity", None, 1.0, delay, fade)?;
                self.leaving = Some(grown);
            }
            return Ok(());
        }
        if let Some(grown) = &mut self.grown {
            return grown.calendar.update(ctx, Month::rect(ctx));
        }
        if let Some(old) = self.leaving.take() {
            self.root.Children()?.Remove(&old.root)?;
        }
        let size = &ctx.tokens.size.expanded;
        let page = (ctx.px(size.width), ctx.px(size.max_height));
        let root = container(ctx.compositor, page.0, page.1)?;
        self.root.Children()?.InsertAtTop(&root)?;
        let back = surface(ctx, (0.0, 0.0), Self::date_rect(ctx))?;
        spring_to(ctx, &back, Month::rect(ctx))?;
        root.Children()?.InsertAtTop(&back.visual)?;
        let mut content = Layer::new(ctx.compositor, &root)?;
        let mut calendar = Calendar::grown(ctx)?;
        content.content().Children()?.InsertAtTop(&calendar.root)?;
        calendar.update(ctx, Month::rect(ctx))?;
        content.show(page, (page.0 / 2.0, ctx.px(VIEW_HEIGHT) / 2.0), ctx.scale)?;
        anim::ease(&self.grid, "Opacity", None, 0.0, 0, motion.content.out_ms)?;
        self.grown = Some(Grown {
            root,
            back,
            content,
            calendar,
        });
        Ok(())
    }

    fn build(&mut self, ctx: &Ctx, media: &Media) -> Result<()> {
        let t = &ctx.tokens;
        let (left, top, width, height) = Self::tile_rect(ctx);
        self.tile.Children()?.RemoveAll()?;
        self.tile.SetSize(nutch_render::draw::v2(width, height))?;
        place(&self.tile, left, top)?;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = Panel::surface(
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
        let icon = ctx.px(t.icon.size_media_controls);
        // The title stops short of the button beside it.
        let beside = limit - (icon + ctx.px(t.space[1])) / ctx.scale;
        let title_limit = if media.app.is_empty() { limit } else { beside };
        let title = ctx.label(
            &media.title,
            TypeToken::Title,
            ctx.primary(),
            Some(title_limit),
        )?;
        let artist = ctx.label(
            &media.artist,
            TypeToken::Caption,
            ctx.secondary(),
            Some(limit),
        )?;
        let bar = Bar::new(ctx, column, ctx.px(PROGRESS))?;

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
        self.seek_face = Some(bar.root.clone());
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

        // At the end of the title's line.
        self.open_app = None;
        if !media.app.is_empty() {
            let at = (x + column - icon, art_top + space + (line - icon) / 2.0);
            let button = glyph(ctx, OPEN_APP, TypeToken::IconMediaControls, ctx.secondary())?;
            place(button.visual(), at.0, at.1)?;
            self.tile.Children()?.InsertAtTop(button.visual())?;
            self.open_face = Some(button.visual().clone());
            self.open_app = Some((left + at.0, top + at.1, icon, media.app.clone()));
        }

        self.controls.clear();
        self.faces.clear();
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
            self.faces.push(visual.visual().clone());
        }
        Ok(())
    }
}

impl Page for Home {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, ctx: &Ctx) -> f32 {
        if self.open {
            VIEW_HEIGHT
        } else {
            ctx.tokens.size.expanded.min_height
        }
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let media = ctx.store.media.as_ref();
        let player = media.is_some();
        self.weather.update(ctx, Self::weather_rect(ctx), player)?;
        self.date.root.SetIsVisible(player)?;
        if player {
            self.date.update(ctx, Self::date_rect(ctx))?;
        }
        let covered = self.weather.covers();
        if covered != self.covered {
            let content = &ctx.tokens.motion.content;
            let (to, delay) = if covered {
                (0.0, 0)
            } else {
                (1.0, content.out_ms)
            };
            anim::ease(&self.date.root, "Opacity", None, to, delay, content.out_ms)?;
            self.covered = covered;
        }
        self.grow(ctx)?;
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
                self.seek_face = None;
                self.open_app = None;
            }
        }
        self.shown = media.cloned();
        Ok(())
    }

    fn restyle(&mut self) {
        self.calendar.restyle();
        self.date.restyle();
        if let Some(grown) = &mut self.grown {
            grown.calendar.restyle();
        }
    }

    fn rest(&mut self) {
        self.calendar.reset();
        self.weather.reset();
        self.open = false;
        // Gone at once: nobody sees it leave.
        for grown in [self.grown.take(), self.leaving.take()]
            .into_iter()
            .flatten()
        {
            let removed = self
                .root
                .Children()
                .and_then(|children| children.Remove(&grown.root))
                .and_then(|()| anim::stop(&self.grid, "Opacity"))
                .and_then(|()| self.grid.SetOpacity(1.0));
            if let Err(err) = removed {
                log::warn!("calendar: {err}");
            }
        }
    }

    fn tiles(&self) -> Vec<Visual> {
        [
            &self.tile,
            &self.calendar.root,
            &self.date.root,
            &self.weather.root,
        ]
        .into_iter()
        .filter_map(|visual| visual.cast().ok())
        .collect()
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        if self.open {
            // The date panel is the way back.
            let calendar = &self.grown.as_ref()?.calendar;
            return if calendar.on_panel(x, y) {
                calendar.panel_touch(ctx)
            } else {
                calendar.touch(ctx, x, y)
            };
        }
        let holds = |(left, top, width, height): Rect| {
            x >= left && x < left + width && y >= top && y < top + height
        };
        let t = &ctx.tokens;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let weather = self.weather.rect();
        if holds(weather) {
            return Some(Spot::new(weather, radius).with(&self.weather.root, (0.0, 0.0)));
        }
        if self.shown.is_none() {
            return self.calendar.touch(ctx, x, y);
        }
        let date = Self::date_rect(ctx);
        if !self.covered && holds(date) {
            return Some(Spot::new(date, radius).with(&self.date.root, (0.0, 0.0)));
        }
        // Round, and as large as what takes the click.
        let hit = ctx.px(t.size.hit_min);
        let round = |left: f32, top: f32, side: f32| -> Rect {
            let half = (hit - side) / 2.0;
            (left - half, top - half, hit, hit)
        };
        let (left, top, ..) = Self::tile_rect(ctx);
        let open = self.open_app.as_ref().zip(self.open_face.as_ref());
        let open = open.map(|((left, top, side, _), face)| (round(*left, *top, *side), face));
        let lit = |(rect, face): (Rect, &SpriteVisual)| {
            Spot::new(rect, hit / 2.0).with(face, (left, top))
        };
        if let Some(open) = open.filter(|(rect, _)| holds(*rect)) {
            return Some(lit(open));
        }
        // A capsule around the progress bar.
        if let Some((from, middle, width, _)) = self.seek
            && let Some(bar) = &self.seek_face
            && x >= from
            && x <= from + width
            && (y - middle).abs() <= hit / 3.0
        {
            let reach = ctx.px(t.space[0]);
            let tall = ctx.px(PROGRESS) + 2.0 * reach;
            let rect = (from - reach, middle - tall / 2.0, width + 2.0 * reach, tall);
            return Some(Spot::new(rect, tall / 2.0).with(bar, (left, top)));
        }
        let controls = self.controls.iter().zip(&self.faces);
        controls
            .map(|(&(left, top, side, _), face)| (round(left, top, side), face))
            .find(|(rect, _)| holds(*rect))
            .map(lit)
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        if self.open {
            // The date panel is the way back.
            let grown = self.grown.as_mut()?;
            if grown.calendar.on_panel(x, y) {
                self.open = false;
                return Some(Action::Redraw);
            }
            return grown.calendar.click(ctx, x, y).then_some(Action::Redraw);
        }
        match self.weather.click(ctx, x, y) {
            Ok(true) => return Some(Action::Redraw),
            Ok(false) => {}
            Err(action) => return Some(action),
        }
        if self.shown.is_none() {
            return self.calendar.click(ctx, x, y).then_some(Action::Redraw);
        }
        let (left, top, width, height) = Self::date_rect(ctx);
        if !self.covered && x >= left && x < left + width && y >= top && y < top + height {
            self.open = true;
            return Some(Action::Redraw);
        }
        // Targets are at least `size.hit_min` square.
        let hit = ctx.px(ctx.tokens.size.hit_min);
        if let Some((left, top, side, app)) = &self.open_app
            && (x - (left + side / 2.0)).abs() <= hit / 2.0
            && (y - (top + side / 2.0)).abs() <= hit / 2.0
        {
            return Some(Action::OpenApp(app.clone()));
        }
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
