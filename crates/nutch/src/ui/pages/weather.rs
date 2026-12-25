//! The weather tile of the Home view: now, with the day's high and low; a click
//! adds the next hours with their temperature line.

use nutch_core::action::Action;
use nutch_core::text::TypeToken;
use nutch_core::weather::{Condition, Hour, Report, Weather, condition, degrees};
use nutch_render::anim;
use nutch_render::draw::{Panel, Sparkline, v2};
use nutch_render::layer::Layer;
use nutch_render::sky;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use crate::ui::parts::glyph;
use crate::ui::{Ctx, container, place};

const SUN: char = '\u{E706}';
const MOON: char = '\u{E708}';
const CLOUD: char = '\u{E753}';
const PIN: char = '\u{E707}';
/// `docs/DESIGN.md#components`: tile padding and the sparkline's dot.
const PADDING: f32 = 14.0;
/// The room of the temperature line.
const GRAPH: f32 = 22.0;

#[derive(Clone, PartialEq)]
struct Shown {
    weather: Option<Weather>,
    expanded: bool,
    /// Sharing the column with the date card.
    half: bool,
}

pub struct WeatherTile {
    pub root: ContainerVisual,
    expanded: bool,
    shown: Option<Shown>,
    /// Now and the hours, cross-faded by a click.
    faces: Option<[Layer; 2]>,
    /// The surface, which grows to the whole column for the hours.
    back: Option<Panel>,
    /// The tile on the page, as (left, top, width, height).
    rect: (f32, f32, f32, f32),
}

/// The icon of a condition in a box `side` pixels square.
fn picture(
    ctx: &Ctx,
    code: u8,
    day: bool,
    token: TypeToken,
    color: (nutch_core::tokens::Rgb, f32),
) -> Result<ContainerVisual> {
    let side = ctx.px(token.size_weight().0);
    let root = container(ctx.compositor, side, side)?;
    let condition = condition(code);
    match sky::icon(ctx.compositor, condition, side, color.0, color.1)? {
        Some(drawn) => root.Children()?.InsertAtTop(&drawn)?,
        None => {
            let icon = match condition {
                Condition::Clear if day => SUN,
                Condition::Clear => MOON,
                _ => CLOUD,
            };
            let label = glyph(ctx, icon, token, color)?;
            root.Children()?.InsertAtTop(label.visual())?;
        }
    }
    Ok(root)
}

impl WeatherTile {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            expanded: false,
            shown: None,
            faces: None,
            back: None,
            rect: (0.0, 0.0, 0.0, 0.0),
        })
    }

    /// Back to now, for the next time the tile is seen.
    pub fn reset(&mut self) {
        self.expanded = false;
    }

    /// The height of the top half of a column `height` tall.
    pub fn half_height(ctx: &Ctx, height: f32) -> f32 {
        ((height - ctx.px(ctx.tokens.island.gap)) / 2.0).floor()
    }

    /// Whether it has grown over the date card's half.
    /// Where the tile is on the page.
    pub fn rect(&self) -> (f32, f32, f32, f32) {
        self.rect
    }

    pub fn covers(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|shown| shown.half && shown.expanded)
    }

    /// Draws the tile if anything changed. `rect` is the whole column on the
    /// page; with `half` it takes the top of it until it is clicked.
    pub fn update(&mut self, ctx: &Ctx, rect: (f32, f32, f32, f32), half: bool) -> Result<()> {
        let wanted = Shown {
            weather: ctx.store.weather.clone(),
            expanded: self.expanded,
            half,
        };
        if self.shown.as_ref() == Some(&wanted) {
            return Ok(());
        }
        let (left, top, width, column) = rect;
        let small = Self::half_height(ctx, column);
        // The tile as it is now, which is also what can be clicked.
        let height = if half && !wanted.expanded {
            small
        } else {
            column
        };
        self.rect = (left, top, width, height);
        let face = usize::from(wanted.expanded);
        // A click only swaps which face shows; anything else redraws both.
        let redraw = self.faces.is_none()
            || self
                .shown
                .as_ref()
                .is_none_or(|shown| shown.weather != wanted.weather || shown.half != wanted.half);
        if redraw {
            let t = &ctx.tokens;
            let children = self.root.Children()?;
            children.RemoveAll()?;
            self.root.SetSize(v2(width, column))?;
            place(&self.root, left, top)?;
            let radius = ctx.px(t.radius.island_max - t.island.padding);
            // Room below the column, so that a spring's overshoot shows.
            let back = Panel::surface(
                ctx.compositor,
                width,
                column + ctx.px(t.island.padding),
                radius,
                t.color.tile.color,
                t.color.tile.opacity,
            )?;
            back.geometry.SetSize(v2(width, height))?;
            children.InsertAtTop(&back.visual)?;
            self.back = Some(back);
            let mut faces = [
                Layer::new(ctx.compositor, &self.root)?,
                Layer::new(ctx.compositor, &self.root)?,
            ];
            let [now, hours] = [faces[0].content(), faces[1].content()];
            // What the first face has to fill.
            let first = if half { small } else { column };
            match &wanted.weather {
                Some(Weather::Ready(report)) => {
                    if half {
                        Self::brief(ctx, now, report, width, first)?;
                    } else {
                        Self::now(ctx, now, report, width, first)?;
                    }
                    Self::hourly(ctx, hours, report, width, column)?;
                }
                Some(Weather::Unlocated) => {
                    Self::unlocated(ctx, now, width, first, "Set location")?;
                }
                Some(Weather::LocationDenied) => {
                    Self::unlocated(ctx, now, width, first, "Allow location")?;
                }
                // Not heard from yet.
                None => {
                    let icon = glyph(ctx, CLOUD, TypeToken::IconToggle, ctx.secondary())?;
                    let (w, h) = icon.size();
                    place(icon.visual(), (width - w) / 2.0, (first - h) / 2.0)?;
                    now.Children()?.InsertAtTop(icon.visual())?;
                }
            }
            faces[face].show_now()?;
            self.faces = Some(faces);
        } else {
            if half && let Some(back) = &self.back {
                let spring = ctx.tokens.motion.spring.morph;
                anim::spring(&back.geometry, "Size.Y", height, spring)?;
            }
            if let Some(faces) = &mut self.faces {
                faces[1 - face].hide()?;
                faces[face].show((width, column), (width / 2.0, column / 2.0), ctx.scale)?;
            }
        }
        self.shown = Some(wanted);
        Ok(())
    }

    /// Now in half the column: the icon and temperature over the caption.
    fn brief(
        ctx: &Ctx,
        into: &ContainerVisual,
        report: &Report,
        width: f32,
        height: f32,
    ) -> Result<()> {
        let padding = ctx.px(PADDING);
        let space = ctx.px(ctx.tokens.space[1]);
        let icon = picture(
            ctx,
            report.code,
            report.day,
            TypeToken::IconToggle,
            ctx.secondary(),
        )?;
        let temperature = ctx.label(
            &degrees(report.temperature),
            TypeToken::DisplayMd,
            ctx.primary(),
            None,
        )?;
        let caption = Self::caption(ctx, report, width - 2.0 * padding)?;
        let head = temperature.size().1;
        let y = ((height - head - caption.size().1) / 2.0).round();
        place(&icon, padding, y + (head - icon.Size()?.Y) / 2.0)?;
        place(temperature.visual(), padding + icon.Size()?.X + space, y)?;
        place(caption.visual(), padding, y + head)?;
        let children = into.Children()?;
        children.InsertAtTop(&icon)?;
        children.InsertAtTop(temperature.visual())?;
        children.InsertAtTop(caption.visual())
    }

    fn unlocated(
        ctx: &Ctx,
        into: &ContainerVisual,
        width: f32,
        height: f32,
        ask: &str,
    ) -> Result<()> {
        let gap = ctx.px(ctx.tokens.space[1]);
        let icon = glyph(ctx, PIN, TypeToken::IconToggle, ctx.secondary())?;
        let words = ctx.label(ask, TypeToken::Body, ctx.primary(), None)?;
        let (side, (w, h)) = (icon.size().1, words.size());
        let y = ((height - side - gap - h) / 2.0).round();
        place(icon.visual(), (width - icon.size().0) / 2.0, y)?;
        place(words.visual(), (width - w) / 2.0, y + side + gap)?;
        let children = into.Children()?;
        children.InsertAtTop(icon.visual())?;
        children.InsertAtTop(words.visual())
    }

    /// `City · H / L`.
    fn caption(ctx: &Ctx, report: &Report, width: f32) -> Result<nutch_render::text::TextVisual> {
        let range = format!(" \u{b7} {} / {}", degrees(report.high), degrees(report.low));
        // A long city is cut, not the temperatures.
        let numbers = ctx.label(&range, TypeToken::Caption, ctx.secondary(), None)?;
        let room = (width - numbers.size().0).max(0.0);
        let city = ctx.label(
            &report.place,
            TypeToken::Caption,
            ctx.secondary(),
            Some(room / ctx.scale),
        )?;
        let city_width = city.size().0.min(room);
        let text = if city.size().0 < room {
            format!("{}{range}", report.place)
        } else {
            let characters = report.place.chars().count() as f32;
            let keep = (characters * city_width / city.size().0.max(1.0)) as usize;
            format!(
                "{}{range}",
                nutch_core::text::shorten(&report.place, keep.max(4))
            )
        };
        ctx.label(
            &text,
            TypeToken::Caption,
            ctx.secondary(),
            Some(width / ctx.scale),
        )
    }

    fn now(
        ctx: &Ctx,
        into: &ContainerVisual,
        report: &Report,
        width: f32,
        height: f32,
    ) -> Result<()> {
        let padding = ctx.px(PADDING);
        let icon = picture(
            ctx,
            report.code,
            report.day,
            TypeToken::IconToggle,
            ctx.secondary(),
        )?;
        place(&icon, padding, padding)?;
        let temperature = ctx.label(
            &degrees(report.temperature),
            TypeToken::DisplayLg,
            ctx.primary(),
            None,
        )?;
        let caption = Self::caption(ctx, report, width - 2.0 * padding)?;
        let bottom = height - padding - caption.size().1;
        place(caption.visual(), padding, bottom)?;
        // Spread between the icon and the caption.
        let side = icon.Size()?.Y;
        let middle = (padding + side + bottom) / 2.0;
        place(
            temperature.visual(),
            padding,
            middle - temperature.size().1 / 2.0,
        )?;
        let children = into.Children()?;
        children.InsertAtTop(&icon)?;
        children.InsertAtTop(temperature.visual())?;
        children.InsertAtTop(caption.visual())
    }

    /// The temperature now beside its icon, the caption, then a column per
    /// hour.
    fn hourly(
        ctx: &Ctx,
        into: &ContainerVisual,
        report: &Report,
        width: f32,
        height: f32,
    ) -> Result<()> {
        let t = &ctx.tokens;
        let padding = ctx.px(PADDING);
        let (tight, space) = (ctx.px(t.space[0]), ctx.px(t.space[1]));
        let children = into.Children()?;
        let icon = picture(
            ctx,
            report.code,
            report.day,
            TypeToken::IconToggle,
            ctx.secondary(),
        )?;
        let temperature = ctx.label(
            &degrees(report.temperature),
            TypeToken::DisplayMd,
            ctx.primary(),
            None,
        )?;
        let head = temperature.size().1;
        place(&icon, padding, padding + (head - icon.Size()?.Y) / 2.0)?;
        place(
            temperature.visual(),
            padding + icon.Size()?.X + space,
            padding,
        )?;
        let caption = Self::caption(ctx, report, width - 2.0 * padding)?;
        place(caption.visual(), padding, padding + head + tight)?;
        children.InsertAtTop(&icon)?;
        children.InsertAtTop(temperature.visual())?;
        children.InsertAtTop(caption.visual())?;
        if report.hours.is_empty() {
            return Ok(());
        }
        let column = (width - 2.0 * padding) / report.hours.len() as f32;
        let centered = |visual: &nutch_render::text::TextVisual, index: usize, y: f32| {
            let x = padding + index as f32 * column + (column - visual.size().0) / 2.0;
            place(visual.visual(), x, y)?;
            children.InsertAtTop(visual.visual())
        };
        // From the bottom up: temperatures, the line, icons, hours.
        let (low, high) = bounds(&report.hours);
        let graph = ctx.px(GRAPH);
        let side = ctx.px(t.icon.size);
        let line_height = ctx
            .label("0", TypeToken::Caption, ctx.primary(), None)?
            .size()
            .1;
        let values_at = height - padding - line_height;
        let graph_at = values_at - tight - graph;
        let icons_at = graph_at - space - side;
        let hours_at = icons_at - tight - line_height;
        let mut points = Vec::with_capacity(report.hours.len());
        for (index, hour) in report.hours.iter().enumerate() {
            let name = ctx.label(
                &format!("{:02}h", hour.hour),
                TypeToken::Caption,
                ctx.secondary(),
                None,
            )?;
            centered(&name, index, hours_at)?;
            let icon = picture(ctx, hour.code, hour.day, TypeToken::Icon, ctx.secondary())?;
            place(
                &icon,
                padding + index as f32 * column + (column - side) / 2.0,
                icons_at,
            )?;
            children.InsertAtTop(&icon)?;
            let value = ctx.label(
                &degrees(hour.temperature),
                TypeToken::Caption,
                ctx.primary(),
                None,
            )?;
            centered(&value, index, values_at)?;
            let share = if high > low {
                (hour.temperature - low) / (high - low)
            } else {
                0.5
            };
            points.push(((index as f32 + 0.5) * column, graph * (1.0 - share)));
        }
        let line = Sparkline::new(
            ctx.compositor,
            (width - 2.0 * padding, graph),
            t.stroke.sparkline * ctx.scale,
            0.0,
            t.color.ink.primary,
        )?;
        line.set(&points, 0.0)?;
        let inset = line.inset();
        place(&line.visual, padding - inset, graph_at - inset)?;
        children.InsertAtTop(&line.visual)
    }

    /// A left click at `(x, y)` on the page. Returns whether it was on the
    /// tile; `Err` is what to do about having no location to show.
    pub fn click(&mut self, ctx: &Ctx, x: f32, y: f32) -> std::result::Result<bool, Action> {
        let (left, top, width, height) = self.rect;
        if x < left || x >= left + width || y < top || y >= top + height {
            return Ok(false);
        }
        match ctx.store.weather {
            Some(Weather::Unlocated) => Err(Action::Settings("Widgets")),
            // Where Windows lets desktop apps, and Nutch, use location.
            Some(Weather::LocationDenied) => {
                Err(Action::Open("ms-settings:privacy-location".to_owned()))
            }
            Some(Weather::Ready(_)) => {
                self.expanded = !self.expanded;
                Ok(true)
            }
            None => Ok(true),
        }
    }
}

/// The coldest and warmest of the hours.
fn bounds(hours: &[Hour]) -> (f32, f32) {
    hours
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), hour| {
            (low.min(hour.temperature), high.max(hour.temperature))
        })
}
