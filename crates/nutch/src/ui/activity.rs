//! The activity layer: one layout per kind of payload.

use nutch_core::activity::{Activity, DropTo, Kind, Payload};
use nutch_core::power;
use nutch_core::privacy::Sensor;
use nutch_core::text::TypeToken;
use nutch_render::draw::{Bitmap, Panel, Ring};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{CompositionObject, ContainerVisual};
use windows::core::Result;

use super::pages::inbox;
use super::parts::{Bar, Equalizer, art, glyph, media_color};
use super::touch::{Spot, Touch};
use super::{Ctx, center_on, container, place};

/// `docs/blueprint.html`: the height of a level bar.
const HUD_BAR: f32 = 6.0;
const LOCKED: char = '\u{E72E}';
const UNLOCKED: char = '\u{E785}';
const BELL: char = '\u{EA8F}';
const DROP: char = '\u{E896}';
/// The icon of files that go to the phone.
const PHONE: char = '\u{E8EA}';
const CAMERA: char = '\u{E722}';
/// `docs/DESIGN.md#components`: the diameter of a meter ring.
const RING: f32 = 14.0;
/// The largest side of a screenshot's picture.
pub const SHOT: f32 = 48.0;
/// `docs/DESIGN.md#privacy-dots`: the diameter of a dot.
const DOT: f32 = 6.0;

pub struct ActivityView {
    /// Centered in the island: the popup, and the light over it.
    frame: ContainerVisual,
    root: ContainerVisual,
    touch: Option<Touch>,
    shown: Option<(Kind, Payload)>,
    /// The parts of a level bar that retargets in place.
    level: Option<LevelView>,
}

struct LevelView {
    icon: TextVisual,
    bar: Bar,
    value: TextVisual,
}

impl ActivityView {
    pub fn new(ctx: &Ctx, layer: &ContainerVisual, body: &CompositionObject) -> Result<Self> {
        let size = &ctx.tokens.size.activity;
        let (width, height) = (ctx.px(size.width), ctx.px(size.height_single));
        let frame = container(ctx.compositor, width, height)?;
        let root = container(ctx.compositor, width, height)?;
        frame.Children()?.InsertAtTop(&root)?;
        let touch = Touch::new(ctx, &frame)?;
        center_on(&frame, body, 0.0)?;
        layer.Children()?.InsertAtTop(&frame)?;
        Ok(Self {
            frame,
            root,
            touch,
            shown: None,
            level: None,
        })
    }

    /// The pointer moved to `(x, y)` from the popup's corner. A popup is one
    /// control: all of it takes the click.
    pub fn glide(&mut self, ctx: &Ctx, x: f32, y: f32) {
        let Some(touch) = &mut self.touch else {
            return;
        };
        let lit = self.root.Size().and_then(|size| {
            let inset = ctx.px(ctx.tokens.space[1]);
            let rect = (inset, inset, size.X - 2.0 * inset, size.Y - 2.0 * inset);
            let radius = ctx.px(ctx.tokens.radius.island_max) - inset;
            let spot = Spot::new(rect, radius).with(&self.root, (0.0, 0.0));
            touch.point(ctx, Some(spot), x, y)
        });
        if let Err(err) = lit {
            log::warn!("touch: {err}");
        }
    }

    pub fn press(&mut self, ctx: &Ctx, x: f32, y: f32) {
        self.glide(ctx, x, y);
        if let Some(touch) = &mut self.touch
            && let Err(err) = touch.press(ctx)
        {
            log::warn!("touch: {err}");
        }
    }

    pub fn release(&mut self) {
        if let Some(touch) = &mut self.touch
            && let Err(err) = touch.release()
        {
            log::warn!("touch: {err}");
        }
    }

    /// Puts the light out until the pointer moves again.
    pub fn unlight(&mut self) {
        if let Some(touch) = &mut self.touch
            && let Err(err) = touch.leave()
        {
            log::warn!("touch: {err}");
        }
    }

    /// The island height `activity` needs, in device-independent pixels.
    pub fn height(ctx: &Ctx, activity: &Activity) -> f32 {
        let size = &ctx.tokens.size.activity;
        match activity.payload {
            Payload::Drop { .. }
            | Payload::Note { body: Some(_), .. }
            | Payload::Card { body: Some(_), .. }
            | Payload::Code { .. }
            | Payload::Shot { .. }
            | Payload::Toast { .. } => size.height_double,
            Payload::Uses(ref rows) if rows.len() > 1 => size.height_double,
            _ => size.height_single,
        }
    }

    /// Shows `activity`, rebuilding only when it changed.
    pub fn update(&mut self, ctx: &Ctx, activity: &Activity) -> Result<()> {
        let wanted = (activity.kind, activity.payload.clone());
        if self.shown.as_ref() == Some(&wanted) {
            return Ok(());
        }
        let height = ctx.px(Self::height(ctx, activity));
        let before = self.root.Size()?;
        let size = nutch_render::draw::v2(before.X, height);
        self.root.SetSize(size)?;
        self.frame.SetSize(size)?;
        if before.Y != height {
            // The light has the old shape.
            self.unlight();
        }
        // A bar that is already up moves to the new value without flicker.
        if let (Payload::Level { icon, percent }, Some(view)) = (&activity.payload, &mut self.level)
        {
            ctx.set_label(
                &mut view.icon,
                &icon.to_string(),
                TypeToken::Icon,
                ctx.primary(),
            )?;
            ctx.set_label(
                &mut view.value,
                &percent.to_string(),
                TypeToken::Compact,
                ctx.primary(),
            )?;
            view.bar
                .spring_to(f32::from(*percent) / 100.0, ctx.tokens.motion.spring.morph)?;
            self.shown = Some(wanted);
            return Ok(());
        }
        self.level = None;
        self.root.Children()?.RemoveAll()?;
        let padding = ctx.px(ctx.tokens.island.padding);
        match &activity.payload {
            Payload::Code { code, from, copied } => {
                let room = size.X - 2.0 * padding;
                let digits = ctx.label(
                    &code.0,
                    TypeToken::DisplayLg,
                    ctx.primary(),
                    Some(room / ctx.scale),
                )?;
                let what = if *copied { "Copied" } else { "Click to copy" };
                let what = ctx.label(what, TypeToken::Caption, ctx.secondary(), None)?;
                let gap = ctx.px(ctx.tokens.island.gap);
                let left = (room - what.size().0 - gap) / ctx.scale;
                let from = (!from.is_empty())
                    .then(|| ctx.label(from, TypeToken::Caption, ctx.primary(), Some(left)))
                    .transpose()?;
                let under = from.as_ref().map_or(0.0, |from| from.size().0 + gap);
                let (width, height) = digits.size();
                let tight = ctx.px(ctx.tokens.space[0]);
                let y = ((size.Y - height - tight - what.size().1) / 2.0).round();
                let x = ((size.X - under - what.size().0) / 2.0).round();
                let below = y + height + tight;
                place(digits.visual(), ((size.X - width) / 2.0).round(), y)?;
                place(what.visual(), x + under, below)?;
                let children = self.root.Children()?;
                children.InsertAtTop(digits.visual())?;
                children.InsertAtTop(what.visual())?;
                if let Some(from) = from {
                    place(from.visual(), x, below)?;
                    children.InsertAtTop(from.visual())?;
                }
            }
            Payload::Shot { picture, .. } => {
                // The picture keeps its shape inside a square of `SHOT`.
                let side = ctx.px(SHOT);
                let (wide, tall) = match picture {
                    Some(pixels) => {
                        let (w, h) = (pixels.width as f32, pixels.height as f32);
                        let fit = side / w.max(h).max(1.0);
                        ((w * fit).round(), (h * fit).round())
                    }
                    None => (side, side),
                };
                let left = padding + ((side - wide) / 2.0).round();
                let top = ((size.Y - tall) / 2.0).round();
                let radius = ctx.px(ctx.tokens.radius.control);
                let children = self.root.Children()?;
                match picture {
                    Some(pixels) => {
                        let bitmap = Bitmap::new(
                            ctx.graphics,
                            ctx.compositor,
                            pixels,
                            wide,
                            tall,
                            radius.min(tall / 2.0),
                        )?;
                        place(&bitmap.visual, left, top)?;
                        children.InsertAtTop(&bitmap.visual)?;
                    }
                    None => {
                        let tile = &ctx.tokens.color.tile;
                        let back = Panel::new(
                            ctx.compositor,
                            side,
                            side,
                            radius,
                            tile.color,
                            tile.opacity,
                        )?;
                        let icon = glyph(ctx, CAMERA, TypeToken::Icon, ctx.secondary())?;
                        let (width, height) = icon.size();
                        place(&back.visual, left, top)?;
                        place(
                            icon.visual(),
                            left + (side - width) / 2.0,
                            top + (side - height) / 2.0,
                        )?;
                        children.InsertAtTop(&back.visual)?;
                        children.InsertAtTop(icon.visual())?;
                    }
                }
                let x = padding + side + ctx.px(ctx.tokens.island.gap);
                let room = (size.X - x - padding) / ctx.scale;
                let title = ctx.label("Screenshot", TypeToken::Body, ctx.primary(), Some(room))?;
                let body = ctx.label(
                    "Drag it, or click for the shelf",
                    TypeToken::Caption,
                    ctx.secondary(),
                    Some(room),
                )?;
                let tight = ctx.px(ctx.tokens.space[0]);
                let y = ((size.Y - title.size().1 - tight - body.size().1) / 2.0).round();
                place(title.visual(), x, y)?;
                place(body.visual(), x, y + title.size().1 + tight)?;
                children.InsertAtTop(title.visual())?;
                children.InsertAtTop(body.visual())?;
            }
            Payload::Drop { files, over, to } => {
                let t = &ctx.tokens;
                if *over {
                    let tile = &t.color.tile;
                    let inset = ctx.px(t.space[1]);
                    let (width, height) = (size.X - 2.0 * inset, size.Y - 2.0 * inset);
                    let back = Panel::new(
                        ctx.compositor,
                        width,
                        height,
                        height / 2.0,
                        tile.color,
                        tile.hover_opacity,
                    )?;
                    place(&back.visual, inset, inset)?;
                    self.root.Children()?.InsertAtTop(&back.visual)?;
                }
                let gap = ctx.px(t.island.gap);
                let files = nutch_core::shelf::count(*files);
                let (icon, text) = match to {
                    DropTo::Shelf => (DROP, files),
                    DropTo::Phone(name) => (PHONE, format!("{files} to {name}")),
                    DropTo::Away(name) => (DROP, format!("{name} is away: to the shelf")),
                };
                let picture = glyph(ctx, icon, TypeToken::IconToggle, ctx.primary())?;
                let room = size.X - 2.0 * padding - picture.size().0 - gap;
                let words = ctx.label(
                    &text,
                    TypeToken::Body,
                    ctx.primary(),
                    Some(room / ctx.scale),
                )?;
                let (icon, tall) = picture.size();
                let (width, height) = words.size();
                let x = ((size.X - icon - gap - width) / 2.0).round();
                place(picture.visual(), x, (size.Y - tall) / 2.0)?;
                place(words.visual(), x + icon + gap, (size.Y - height) / 2.0)?;
                let children = self.root.Children()?;
                children.InsertAtTop(picture.visual())?;
                children.InsertAtTop(words.visual())?;
            }
            Payload::Device {
                icon,
                name,
                battery,
            } => {
                let gap = ctx.px(ctx.tokens.island.gap);
                let side = ctx.px(ctx.tokens.icon.size);
                let ring = ctx.px(RING);
                let picture = glyph(ctx, *icon, TypeToken::Icon, ctx.primary())?;
                let limit = size.X - 2.0 * padding - side - ring - 2.0 * gap;
                let words = ctx.label(
                    name,
                    TypeToken::Body,
                    ctx.primary(),
                    Some(limit / ctx.scale),
                )?;
                place(picture.visual(), padding, (size.Y - side) / 2.0)?;
                place(
                    words.visual(),
                    padding + side + gap,
                    (size.Y - words.size().1) / 2.0,
                )?;
                let children = self.root.Children()?;
                children.InsertAtTop(picture.visual())?;
                children.InsertAtTop(words.visual())?;
                if let Some(percent) = battery {
                    let t = &ctx.tokens;
                    let color = match *percent {
                        p if p <= power::CRITICAL => t.color.state.crit,
                        p if p <= power::LOW => t.color.state.warn,
                        _ => t.color.ink.primary,
                    };
                    let track = (t.color.track.color, t.color.track.opacity);
                    let meter =
                        Ring::new(ctx.compositor, ring, ctx.px(t.stroke.meter), track, color)?;
                    meter.set(f32::from(*percent) / 100.0, color)?;
                    place(
                        &meter.visual,
                        size.X - padding - ring,
                        (size.Y - ring) / 2.0,
                    )?;
                    children.InsertAtTop(&meter.visual)?;
                }
            }
            Payload::Status { icon, text, color } => {
                let gap = ctx.px(ctx.tokens.island.gap);
                let side = ctx.px(ctx.tokens.icon.size);
                let ink = color.map_or(ctx.primary(), |color| (color, 1.0));
                let picture = glyph(ctx, *icon, TypeToken::Icon, ink)?;
                let limit = size.X - 2.0 * padding - side - gap;
                let words = ctx.label(text, TypeToken::Body, ink, Some(limit / ctx.scale))?;
                let (width, height) = words.size();
                let x = ((size.X - side - gap - width) / 2.0).round();
                place(picture.visual(), x, (size.Y - side) / 2.0)?;
                place(words.visual(), x + side + gap, (size.Y - height) / 2.0)?;
                let children = self.root.Children()?;
                children.InsertAtTop(picture.visual())?;
                children.InsertAtTop(words.visual())?;
            }
            Payload::Lock { name, on } => {
                let gap = ctx.px(ctx.tokens.island.gap);
                let side = ctx.px(ctx.tokens.icon.size);
                // Bright when on, quiet when off.
                let ink = if *on { ctx.primary() } else { ctx.secondary() };
                let lock = if *on { LOCKED } else { UNLOCKED };
                let picture = glyph(ctx, lock, TypeToken::Icon, ink)?;
                let state = if *on { "on" } else { "off" };
                let text = format!("{name} {state}");
                let words = ctx.label(&text, TypeToken::Body, ink, None)?;
                let (width, height) = words.size();
                let x = ((size.X - side - gap - width) / 2.0).round();
                place(picture.visual(), x, (size.Y - side) / 2.0)?;
                place(words.visual(), x + side + gap, (size.Y - height) / 2.0)?;
                let children = self.root.Children()?;
                children.InsertAtTop(picture.visual())?;
                children.InsertAtTop(words.visual())?;
            }
            Payload::Level { icon, percent } => {
                let gap = ctx.px(ctx.tokens.island.gap);
                let side = ctx.px(ctx.tokens.icon.size);
                // Room for three digits, so the bar does not move.
                let digits = ctx.label("100", TypeToken::Compact, ctx.primary(), None)?;
                let room = digits.size().0;
                let width = size.X - 2.0 * padding - side - room - 2.0 * gap;
                let height = ctx.px(HUD_BAR);
                let view = LevelView {
                    icon: glyph(ctx, *icon, TypeToken::Icon, ctx.primary())?,
                    bar: Bar::new(ctx, width, height)?,
                    value: ctx.label(
                        &percent.to_string(),
                        TypeToken::Compact,
                        ctx.primary(),
                        None,
                    )?,
                };
                place(view.icon.visual(), padding, (size.Y - side) / 2.0)?;
                place(
                    &view.bar.root,
                    padding + side + gap,
                    (size.Y - height) / 2.0,
                )?;
                place(
                    view.value.visual(),
                    size.X - padding - room,
                    (size.Y - view.value.size().1) / 2.0,
                )?;
                view.bar.set(f32::from(*percent) / 100.0)?;
                let children = self.root.Children()?;
                children.InsertAtTop(view.icon.visual())?;
                children.InsertAtTop(&view.bar.root)?;
                children.InsertAtTop(view.value.visual())?;
                self.level = Some(view);
            }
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
                // The title first; the artist gets what is left, but at least
                // a third when both are long.
                let between = ctx.px(ctx.tokens.space[1]);
                let artist_wanted = if media.artist.is_empty() {
                    0.0
                } else {
                    ctx.label(&media.artist, TypeToken::Body, ctx.secondary(), None)?
                        .size()
                        .0
                };
                let reserved = (artist_wanted + between).min(room / 3.0);
                let title = ctx.label(
                    &media.title,
                    TypeToken::Body,
                    ctx.primary(),
                    Some((room - reserved) / ctx.scale),
                )?;
                place(title.visual(), x, (size.Y - title.size().1) / 2.0)?;
                let left = room - title.size().0 - between;
                if artist_wanted > 0.0 && left > 0.0 {
                    let artist = ctx.label(
                        &media.artist,
                        TypeToken::Body,
                        ctx.secondary(),
                        Some(left / ctx.scale),
                    )?;
                    place(
                        artist.visual(),
                        x + title.size().0 + between,
                        (size.Y - artist.size().1) / 2.0,
                    )?;
                    self.root.Children()?.InsertAtTop(artist.visual())?;
                }
                let children = self.root.Children()?;
                children.InsertAtTop(&cover)?;
                children.InsertAtTop(title.visual())?;
                children.InsertAtTop(&equalizer.root)?;
            }
            Payload::Card { icon, title, body } => {
                let side = ctx.px(inbox::ICON);
                let radius = ctx.px(ctx.tokens.radius.control);
                // One line leaves no room for the tile.
                let side = side.min(size.Y - 2.0 * ctx.px(ctx.tokens.space[1]));
                let tile = &ctx.tokens.color.tile;
                let back =
                    Panel::new(ctx.compositor, side, side, radius, tile.color, tile.opacity)?;
                let picture = glyph(ctx, *icon, TypeToken::IconMediaControls, ctx.primary())?;
                let (width, height) = picture.size();
                let top = (size.Y - side) / 2.0;
                place(&back.visual, padding, top)?;
                place(
                    picture.visual(),
                    padding + (side - width) / 2.0,
                    top + (side - height) / 2.0,
                )?;
                let x = padding + side + ctx.px(ctx.tokens.island.gap);
                let room = (size.X - x - padding) / ctx.scale;
                let title = ctx.label(title, TypeToken::Body, ctx.primary(), Some(room))?;
                let body = body
                    .as_ref()
                    .map(|body| ctx.label(body, TypeToken::Caption, ctx.secondary(), Some(room)))
                    .transpose()?;
                let tight = ctx.px(ctx.tokens.space[0]);
                let below = body.as_ref().map_or(0.0, |body| tight + body.size().1);
                let y = ((size.Y - title.size().1 - below) / 2.0).round();
                place(title.visual(), x, y)?;
                let children = self.root.Children()?;
                children.InsertAtTop(&back.visual)?;
                children.InsertAtTop(picture.visual())?;
                children.InsertAtTop(title.visual())?;
                if let Some(body) = body {
                    place(body.visual(), x, y + title.size().1 + tight)?;
                    children.InsertAtTop(body.visual())?;
                }
            }
            Payload::Toast { icon, title, body } => {
                let side = ctx.px(inbox::ICON);
                let radius = ctx.px(ctx.tokens.radius.control);
                let picture = match icon {
                    Some(pixels) => art(ctx, Some(pixels), side, radius)?,
                    None => {
                        let tile = container(ctx.compositor, side, side)?;
                        let bell = glyph(ctx, BELL, TypeToken::IconToggle, ctx.primary())?;
                        let (width, height) = bell.size();
                        place(bell.visual(), (side - width) / 2.0, (side - height) / 2.0)?;
                        tile.Children()?.InsertAtTop(bell.visual())?;
                        tile
                    }
                };
                place(&picture, padding, (size.Y - side) / 2.0)?;
                let x = padding + side + ctx.px(ctx.tokens.island.gap);
                let room = (size.X - x - padding) / ctx.scale;
                let title = ctx.label(title, TypeToken::Body, ctx.primary(), Some(room))?;
                let body = (!body.is_empty())
                    .then(|| ctx.label(body, TypeToken::Caption, ctx.secondary(), Some(room)))
                    .transpose()?;
                let tight = ctx.px(ctx.tokens.space[0]);
                let below = body.as_ref().map_or(0.0, |body| tight + body.size().1);
                let y = ((size.Y - title.size().1 - below) / 2.0).round();
                place(title.visual(), x, y)?;
                let children = self.root.Children()?;
                children.InsertAtTop(&picture)?;
                children.InsertAtTop(title.visual())?;
                if let Some(body) = body {
                    place(body.visual(), x, y + title.size().1 + tight)?;
                    children.InsertAtTop(body.visual())?;
                }
            }
            Payload::Uses(rows) => {
                let state = &ctx.tokens.color.state;
                let (dot, gap) = (ctx.px(DOT), ctx.px(ctx.tokens.space[1]));
                let names: Vec<TextVisual> = rows
                    .iter()
                    .map(|(sensor, _)| {
                        ctx.label(sensor.name(), TypeToken::Body, ctx.primary(), None)
                    })
                    .collect::<Result<_>>()?;
                // The apps stand in a column of their own.
                let column = names.iter().map(|name| name.size().0).fold(0.0, f32::max);
                let lead = dot + gap + column + ctx.px(ctx.tokens.island.gap);
                let room = (size.X - 2.0 * padding - lead) / ctx.scale;
                let apps: Vec<TextVisual> = rows
                    .iter()
                    .map(|(_, apps)| ctx.label(apps, TypeToken::Body, ctx.secondary(), Some(room)))
                    .collect::<Result<_>>()?;
                let widest = apps.iter().map(|app| app.size().0).fold(0.0, f32::max);
                let left = ((size.X - lead - widest) / 2.0).round();
                let tight = ctx.px(ctx.tokens.space[0]);
                let line = names.iter().map(|name| name.size().1).fold(0.0, f32::max);
                let count = rows.len() as f32;
                let tall = count * line + (count - 1.0) * tight;
                let mut y = ((size.Y - tall) / 2.0).round();
                let children = self.root.Children()?;
                for (((sensor, _), name), app) in rows.iter().zip(&names).zip(&apps) {
                    let color = match sensor {
                        Sensor::Camera => state.good,
                        Sensor::Microphone => state.warn,
                    };
                    let mark = Panel::new(ctx.compositor, dot, dot, dot / 2.0, color, 1.0)?;
                    place(&mark.visual, left, y + ((line - dot) / 2.0).round())?;
                    place(name.visual(), left + dot + gap, y)?;
                    place(app.visual(), left + lead, y)?;
                    children.InsertAtTop(&mark.visual)?;
                    children.InsertAtTop(name.visual())?;
                    children.InsertAtTop(app.visual())?;
                    y += line + tight;
                }
            }
            Payload::Note { title, body } => {
                let limit = ctx.tokens.size.activity.width - 2.0 * ctx.tokens.island.padding;
                let title = ctx.label(title, TypeToken::Body, ctx.primary(), Some(limit))?;
                let body = body
                    .as_ref()
                    .map(|body| ctx.label(body, TypeToken::Caption, ctx.secondary(), Some(limit)))
                    .transpose()?;
                let tight = ctx.px(ctx.tokens.space[0]);
                let below = body.as_ref().map_or(0.0, |body| tight + body.size().1);
                let y = ((size.Y - title.size().1 - below) / 2.0).round();
                place(title.visual(), (size.X - title.size().0) / 2.0, y)?;
                self.root.Children()?.InsertAtTop(title.visual())?;
                if let Some(body) = body {
                    let x = (size.X - body.size().0) / 2.0;
                    place(body.visual(), x, y + title.size().1 + tight)?;
                    self.root.Children()?.InsertAtTop(body.visual())?;
                }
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
