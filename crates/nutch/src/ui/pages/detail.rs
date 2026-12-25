//! A stat tile grown to the whole view: its history drawn large over a grid of
//! figures, or a card per limit. It springs out of the tile that was clicked
//! and always fills the view.

use nutch_core::stats::{Level, spark_points};
use nutch_core::text::TypeToken;
use nutch_render::anim;
use nutch_render::draw::{Panel, Sparkline, v2};
use nutch_render::layer::Layer;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::tile::{Spark, color};
use crate::ui::parts::{Bar, glyph};
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#components`: tile padding.
const PADDING: f32 = 14.0;
const HEADER: f32 = 24.0;
const CHART: f32 = 96.0;
const FIGURE: f32 = 48.0;
const METER: f32 = 6.0;
const COLUMNS_OF_GAUGES: usize = 4;
/// Between the figures of the grid.
const BETWEEN: f32 = 8.0;
const COLUMNS: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub label: String,
    pub spark: Spark,
}

/// How much of something is used.
#[derive(Clone, Debug, PartialEq)]
pub struct Gauge {
    pub label: String,
    /// The large figure.
    pub figure: String,
    pub caption: String,
    pub level: Level,
    pub fraction: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub icon: char,
    pub title: String,
    /// Side by side.
    pub charts: Vec<Chart>,
    /// A label and its figure.
    pub figures: Vec<(&'static str, String)>,
    pub gauges: Vec<Gauge>,
}

impl Detail {
    /// The height of the grown tile, in device-independent pixels: at least
    /// that of the shortest view, so that it never leaves part of it empty.
    pub fn height(&self, ctx: &Ctx) -> f32 {
        let t = &ctx.tokens;
        let gap = t.island.gap;
        let fill = t.size.expanded.min_height - t.island.padding - 2.0 * gap - t.indicator.dot;
        let mut height = 2.0 * PADDING + HEADER;
        if !self.charts.is_empty() {
            height += gap + CHART;
        }
        let rows = self.figures.len().div_ceil(COLUMNS) as f32;
        if rows > 0.0 {
            height += gap + rows * FIGURE + (rows - 1.0) * BETWEEN;
        }
        // The cards share what is left, so a second row of them needs room.
        if self.gauges.len() > COLUMNS_OF_GAUGES {
            return fill + CHART + gap;
        }
        height.max(fill)
    }
}

/// Left, top, width and height on the page.
pub type Rect = (f32, f32, f32, f32);

pub struct Grown {
    pub root: ContainerVisual,
    /// The surface that grows.
    back: Panel,
    content: Layer,
    width: f32,
    height: f32,
    shown: Option<Detail>,
}

/// A tile surface that can grow: its visual spans the whole page, so that
/// nothing cuts it off on the way, overshoot included. It starts at `from` on
/// the page, for a parent whose corner is at `corner`.
pub fn surface(ctx: &Ctx, corner: (f32, f32), from: Rect) -> Result<Panel> {
    let t = &ctx.tokens;
    let radius = ctx.px(t.radius.island_max - t.island.padding);
    let back = Panel::surface(
        ctx.compositor,
        ctx.px(t.size.expanded.width),
        ctx.px(t.size.expanded.max_height),
        radius,
        t.color.tile.color,
        t.color.tile.hover_opacity,
    )?;
    // Page coordinates inside a parent that sits at the corner.
    place(&back.visual, -corner.0, -corner.1)?;
    let (left, top, width, height) = from;
    back.geometry.SetOffset(v2(left, top))?;
    back.geometry.SetSize(v2(width, height))?;
    Ok(back)
}

/// Springs the surface to `rect` on the page.
pub fn spring_to(ctx: &Ctx, back: &Panel, rect: Rect) -> Result<()> {
    let spring = ctx.tokens.motion.spring.morph;
    let (left, top, width, height) = rect;
    anim::spring(&back.geometry, "Offset.X", left, spring)?;
    anim::spring(&back.geometry, "Offset.Y", top, spring)?;
    anim::spring2(&back.geometry, "Size", v2(width, height), spring)
}

impl Grown {
    /// Springs from the tile at `from` to the whole view, whose content area
    /// starts at `corner` and is `width` wide.
    pub fn new(
        ctx: &Ctx,
        from: Rect,
        corner: (f32, f32),
        width: f32,
        detail: &Detail,
    ) -> Result<Self> {
        let height = ctx.px(detail.height(ctx));
        let root = container(ctx.compositor, width, height)?;
        place(&root, corner.0, corner.1)?;
        let back = surface(ctx, corner, from)?;
        spring_to(ctx, &back, (corner.0, corner.1, width, height))?;
        root.Children()?.InsertAtTop(&back.visual)?;
        let content = Layer::new(ctx.compositor, &root)?;
        let mut grown = Self {
            root,
            back,
            content,
            width,
            height,
            shown: None,
        };
        grown.show(ctx, detail)?;
        grown
            .content
            .show((width, height), (width / 2.0, height / 2.0), ctx.scale)?;
        Ok(grown)
    }

    /// Redraws what changed.
    pub fn show(&mut self, ctx: &Ctx, detail: &Detail) -> Result<()> {
        if self.shown.as_ref() == Some(detail) {
            return Ok(());
        }
        let height = ctx.px(detail.height(ctx));
        if height != self.height {
            self.height = height;
            self.root.SetSize(v2(self.width, height))?;
            let spring = ctx.tokens.motion.spring.morph;
            anim::spring2(&self.back.geometry, "Size", v2(self.width, height), spring)?;
        }
        self.draw(ctx, detail)?;
        self.shown = Some(detail.clone());
        Ok(())
    }

    fn draw(&self, ctx: &Ctx, detail: &Detail) -> Result<()> {
        let t = &ctx.tokens;
        let children = self.content.content().Children()?;
        children.RemoveAll()?;
        let padding = ctx.px(PADDING);
        let (gap, between) = (ctx.px(t.island.gap), ctx.px(BETWEEN));
        let tight = ctx.px(t.space[0]);
        let inner = self.width - 2.0 * padding;
        let header = ctx.px(HEADER);

        let icon = glyph(ctx, detail.icon, TypeToken::Icon, ctx.secondary())?;
        let side = icon.size().0;
        place(icon.visual(), padding, padding + (header - side) / 2.0)?;
        let title = ctx.label(
            &detail.title,
            TypeToken::Title,
            ctx.primary(),
            Some((inner - side - between) / ctx.scale),
        )?;
        place(
            title.visual(),
            padding + side + between,
            padding + (header - title.size().1) / 2.0,
        )?;
        children.InsertAtTop(icon.visual())?;
        children.InsertAtTop(title.visual())?;
        let mut y = padding + header;

        if !detail.charts.is_empty() {
            y += gap;
            let count = detail.charts.len() as f32;
            let width = ((inner - (count - 1.0) * gap) / count).floor();
            let height = ctx.px(CHART);
            for (index, chart) in detail.charts.iter().enumerate() {
                let x = padding + index as f32 * (width + gap);
                let name = ctx.label(&chart.label, TypeToken::Caption, ctx.secondary(), None)?;
                place(name.visual(), x, y)?;
                children.InsertAtTop(name.visual())?;
                let below = name.size().1 + tight;
                let size = (width, height - below);
                // Faint lines at the top, middle and bottom of the scale.
                for share in [0.0, 0.5, 1.0] {
                    let rule = Panel::new(
                        ctx.compositor,
                        width,
                        ctx.px(1.0),
                        0.0,
                        t.color.track.color,
                        t.color.track.opacity / 2.0,
                    )?;
                    place(&rule.visual, x, y + below + share * (size.1 - ctx.px(1.0)))?;
                    children.InsertAtTop(&rule.visual)?;
                }
                let line = Sparkline::new(
                    ctx.compositor,
                    size,
                    t.stroke.sparkline * ctx.scale,
                    ctx.px(3.0),
                    t.color.ink.primary,
                )?;
                let spark = &chart.spark;
                let points = spark_points(&spark.history, spark.length, spark.top, size.0, size.1);
                line.set(&points, ctx.px(3.0))?;
                place(&line.visual, x - line.inset(), y + below - line.inset())?;
                children.InsertAtTop(&line.visual)?;
            }
            y += height;
        }

        if !detail.figures.is_empty() {
            y += gap;
            let columns = COLUMNS as f32;
            let width = ((inner - (columns - 1.0) * between) / columns).floor();
            let height = ctx.px(FIGURE);
            let radius = ctx.px(t.radius.control);
            for (index, (label, figure)) in detail.figures.iter().enumerate() {
                let x = padding + (index % COLUMNS) as f32 * (width + between);
                let top = y + (index / COLUMNS) as f32 * (height + between);
                let tile = Panel::surface(
                    ctx.compositor,
                    width,
                    height,
                    radius,
                    t.color.tile.color,
                    t.color.tile.opacity,
                )?;
                place(&tile.visual, x, top)?;
                let limit = Some((width - 2.0 * between) / ctx.scale);
                let name = ctx.label(label, TypeToken::Caption, ctx.secondary(), limit)?;
                let value = ctx.label(figure, TypeToken::Title, ctx.primary(), limit)?;
                let block = name.size().1 + value.size().1;
                let start = top + (height - block) / 2.0;
                place(name.visual(), x + between, start)?;
                place(value.visual(), x + between, start + name.size().1)?;
                children.InsertAtTop(&tile.visual)?;
                children.InsertAtTop(name.visual())?;
                children.InsertAtTop(value.visual())?;
            }
            let rows = detail.figures.len().div_ceil(COLUMNS) as f32;
            y += rows * height + (rows - 1.0) * between;
        }

        if !detail.gauges.is_empty() {
            y += gap;
            self.gauges(ctx, &detail.gauges, y)?;
        }
        Ok(())
    }

    /// Cards side by side from `top` to the bottom of the tile.
    fn gauges(&self, ctx: &Ctx, gauges: &[Gauge], top: f32) -> Result<()> {
        let t = &ctx.tokens;
        let children = self.content.content().Children()?;
        let padding = ctx.px(PADDING);
        let between = ctx.px(BETWEEN);
        let tight = ctx.px(t.space[0]);
        let columns = gauges.len().min(COLUMNS_OF_GAUGES);
        let rows = gauges.len().div_ceil(COLUMNS_OF_GAUGES);
        let inner = self.width - 2.0 * padding;
        let width = ((inner - (columns - 1) as f32 * between) / columns as f32).floor();
        let height =
            ((self.height - padding - top - (rows - 1) as f32 * between) / rows as f32).floor();
        let radius = ctx.px(t.radius.control);
        for (index, gauge) in gauges.iter().enumerate() {
            let x = padding + (index % COLUMNS_OF_GAUGES) as f32 * (width + between);
            let y = top + (index / COLUMNS_OF_GAUGES) as f32 * (height + between);
            let card = Panel::surface(
                ctx.compositor,
                width,
                height,
                radius,
                t.color.tile.color,
                t.color.tile.opacity,
            )?;
            place(&card.visual, x, y)?;
            children.InsertAtTop(&card.visual)?;
            let room = width - 2.0 * padding;
            let limit = Some(room / ctx.scale);
            let label = ctx.label(&gauge.label, TypeToken::Body, ctx.secondary(), limit)?;
            let ink = color(ctx, gauge.level, ctx.primary());
            let figure = ctx.label(&gauge.figure, TypeToken::DisplayLg, ink, None)?;
            let caption = ctx.label(&gauge.caption, TypeToken::Caption, ctx.secondary(), limit)?;
            // The label on top, the caption at the bottom, the figure and its
            // meter in the middle of what is between.
            let inside = x + padding;
            let upper = y + padding.min(between * 1.5);
            let lower = y + height - padding.min(between * 1.5) - caption.size().1;
            place(label.visual(), inside, upper)?;
            place(caption.visual(), inside, lower)?;
            let meter = ctx.px(METER);
            let block = figure.size().1 + tight + meter;
            let middle = ((upper + label.size().1 + lower - block) / 2.0).round();
            place(figure.visual(), inside, middle)?;
            let bar = Bar::new(ctx, room, meter)?;
            bar.set(gauge.fraction)?;
            if gauge.level != Level::Normal {
                bar.fill.set_color(ink.0, ink.1)?;
            }
            place(&bar.root, inside, middle + figure.size().1 + tight)?;
            for visual in [label.visual(), figure.visual(), caption.visual()] {
                children.InsertAtTop(visual)?;
            }
            children.InsertAtTop(&bar.root)?;
        }
        Ok(())
    }

    /// The reverse of growing: the content goes first, then the surface
    /// springs back into the tile at `to` and fades into it. The owner removes
    /// it before drawing another.
    pub fn leave(&mut self, ctx: &Ctx, to: Rect) -> Result<()> {
        self.content.hide()?;
        spring_to(ctx, &self.back, to)?;
        let duration = &ctx.tokens.motion.duration;
        anim::ease(
            &self.root,
            "Opacity",
            Some(1.0),
            0.0,
            duration.base,
            duration.fast,
        )
    }
}
