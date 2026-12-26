//! A stat tile of the System view: an icon, a caption at the top right, then
//! either a large value over a sparkline or a few labeled lines.

use nutch_core::stats::{History, Level, spark_points};
use nutch_core::text::TypeToken;
use nutch_core::tokens::Rgb;
use nutch_render::draw::{Panel, Sparkline, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use crate::ui::parts::Bar;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`: tile padding.
const PADDING: f32 = 14.0;
/// `docs/DESIGN.md#expanded-views`: the sparkline at the bottom, and the dot
/// on its newest sample.
const SPARK: f32 = 30.0;
const SPARK_DOT: f32 = 3.0;
/// The meter under a labeled line.
const METER: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Spark {
    pub history: History,
    /// Samples across the whole width.
    pub length: usize,
    /// The value at the top edge.
    pub top: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub label: String,
    /// Said quietly after the label.
    pub note: String,
    pub value: String,
    pub level: Level,
    /// A meter under the line.
    pub meter: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub icon: char,
    pub caption: String,
    /// The caption is a warning.
    pub alert: bool,
    /// The large figure and how alarming it is.
    pub value: Option<(String, Level)>,
    pub spark: Option<Spark>,
    pub lines: Vec<Line>,
}

/// The color of a level, over `normal`.
pub fn color(ctx: &Ctx, level: Level, normal: (Rgb, f32)) -> (Rgb, f32) {
    let state = &ctx.tokens.color.state;
    match level {
        Level::Normal => normal,
        Level::Warn => (state.warn, 1.0),
        Level::Critical => (state.crit, 1.0),
    }
}

pub struct Tile {
    pub root: ContainerVisual,
    size: (f32, f32),
    /// Everything over the background, redrawn when the content changes.
    body: ContainerVisual,
    icon: TextVisual,
    caption: TextVisual,
    value: TextVisual,
    spark: Option<Sparkline>,
    shown: Option<Content>,
}

impl Tile {
    pub fn new(ctx: &Ctx, width: f32, height: f32) -> Result<Self> {
        let t = &ctx.tokens;
        let root = container(ctx.compositor, width, height)?;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        let back = Panel::surface(
            ctx.compositor,
            width,
            height,
            radius,
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        root.Children()?.InsertAtTop(&back.visual)?;
        let body = container(ctx.compositor, width, height)?;
        root.Children()?.InsertAtTop(&body)?;
        let icon = TextVisual::new(ctx.compositor)?;
        let caption = TextVisual::new(ctx.compositor)?;
        let value = TextVisual::new(ctx.compositor)?;
        root.Children()?.InsertAtTop(icon.visual())?;
        root.Children()?.InsertAtTop(caption.visual())?;
        root.Children()?.InsertAtTop(value.visual())?;
        Ok(Self {
            root,
            size: (width, height),
            body,
            icon,
            caption,
            value,
            spark: None,
            shown: None,
        })
    }

    pub fn visual(&self) -> Result<Visual> {
        self.root.cast()
    }

    pub fn show(&mut self, ctx: &Ctx, content: Content) -> Result<()> {
        if self.shown.as_ref() == Some(&content) {
            return Ok(());
        }
        let (width, height) = self.size;
        let padding = ctx.px(PADDING);
        let side = ctx.px(ctx.tokens.icon.size);
        let gap = ctx.px(ctx.tokens.space[1]);
        ctx.set_label(
            &mut self.icon,
            &content.icon.to_string(),
            TypeToken::Icon,
            ctx.secondary(),
        )?;
        place(self.icon.visual(), padding, padding)?;

        self.caption
            .visual()
            .SetIsVisible(!content.caption.is_empty())?;
        if !content.caption.is_empty() {
            let room = width - 2.0 * padding - side - gap;
            self.caption
                .set_max_width(Some(room.max(0.0).round() as u32));
            let ink = if content.alert {
                (ctx.tokens.color.state.warn, 1.0)
            } else {
                ctx.secondary()
            };
            ctx.set_label(&mut self.caption, &content.caption, TypeToken::Caption, ink)?;
            let (w, h) = self.caption.size();
            place(
                self.caption.visual(),
                width - padding - w,
                padding + (side - h) / 2.0,
            )?;
        }

        let top = padding + side + gap;
        self.value.visual().SetIsVisible(content.value.is_some())?;
        if let Some((text, level)) = &content.value {
            let ink = color(ctx, *level, ctx.primary());
            ctx.set_label(&mut self.value, text, TypeToken::DisplayMd, ink)?;
            place(self.value.visual(), padding, top)?;
        }

        match &content.spark {
            Some(spark) => self.plot(ctx, spark)?,
            None => {
                if let Some(line) = &self.spark {
                    line.visual.SetIsVisible(false)?;
                }
            }
        }

        if self.shown.as_ref().map(|shown| &shown.lines) != Some(&content.lines) {
            self.lines(ctx, &content.lines, top, height - padding)?;
        }
        self.shown = Some(content);
        Ok(())
    }

    fn plot(&mut self, ctx: &Ctx, spark: &Spark) -> Result<()> {
        let (width, height) = self.size;
        let padding = ctx.px(PADDING);
        let inner = (width - 2.0 * padding, ctx.px(SPARK));
        let dot = ctx.px(SPARK_DOT);
        let line = match &mut self.spark {
            Some(line) => line,
            empty => {
                let stroke = ctx.tokens.stroke.sparkline * ctx.scale;
                let line = Sparkline::new(
                    ctx.compositor,
                    inner,
                    stroke,
                    dot,
                    ctx.tokens.color.ink.primary,
                )?;
                self.root.Children()?.InsertAtTop(&line.visual)?;
                empty.insert(line)
            }
        };
        let points = spark_points(&spark.history, spark.length, spark.top, inner.0, inner.1);
        line.set(&points, dot)?;
        let inset = line.inset();
        place(
            &line.visual,
            padding - inset,
            height - padding - inner.1 - inset,
        )
    }

    /// Rows from `top` to `bottom`: a label with its note, the value on the
    /// right and a meter under both.
    fn lines(&mut self, ctx: &Ctx, lines: &[Line], top: f32, bottom: f32) -> Result<()> {
        self.body.Children()?.RemoveAll()?;
        if lines.is_empty() {
            return Ok(());
        }
        let width = self.size.0;
        let padding = ctx.px(PADDING);
        let inner = width - 2.0 * padding;
        let tight = ctx.px(ctx.tokens.space[0]);
        let meter = ctx.px(METER);
        let row = ((bottom - top) / lines.len() as f32).floor();
        for (index, line) in lines.iter().enumerate() {
            let value = ctx.label(
                &line.value,
                TypeToken::Compact,
                color(ctx, line.level, ctx.primary()),
                None,
            )?;
            let label = ctx.label(&line.label, TypeToken::Caption, ctx.primary(), None)?;
            let text = value.size().1;
            let block = text + tight + meter;
            let y = top + index as f32 * row + ((row - block) / 2.0).max(0.0).floor();
            // Too many lines for the tile: stop at the last that fits.
            if y + block > bottom + tight {
                break;
            }
            let baseline = y + text - label.size().1;
            place(label.visual(), padding, baseline)?;
            place(value.visual(), width - padding - value.size().0, y)?;
            let children = self.body.Children()?;
            children.InsertAtTop(label.visual())?;
            children.InsertAtTop(value.visual())?;
            let after = padding + label.size().0 + ctx.px(ctx.tokens.space[1]);
            let room = width - padding - value.size().0 - tight - after;
            if !line.note.is_empty() && room > 0.0 {
                let note = ctx.label(
                    &line.note,
                    TypeToken::Note,
                    ctx.quiet(),
                    Some(room / ctx.scale),
                )?;
                place(note.visual(), after, y + text - note.size().1)?;
                children.InsertAtTop(note.visual())?;
            }
            if let Some(fraction) = line.meter {
                let bar = Bar::new(ctx, inner, meter)?;
                bar.set(fraction)?;
                if line.level != Level::Normal {
                    let (rgb, opacity) = color(ctx, line.level, ctx.primary());
                    bar.fill.set_color(rgb, opacity)?;
                }
                place(&bar.root, padding, y + text + tight)?;
                children.InsertAtTop(&bar.root)?;
            }
        }
        self.body.SetSize(v2(width, self.size.1))
    }
}
