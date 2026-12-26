//! The Tray view: other applications' notification icons in a grid. Clicks are
//! passed to the application. Without the hook, one button opens Windows' own
//! overflow instead.

use std::sync::Arc;
use std::time::Instant;

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_core::tray::{Icon, Key};
use nutch_render::draw::{Bitmap, Panel};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Page;
use crate::ui::parts::glyph;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#expanded-views`: 20 px icons in 36 px cells.
pub const ICON: f32 = 20.0;
const CELL: f32 = 36.0;
const OVERFLOW: char = '\u{E70E}';
const EMPTY: char = '\u{E8A9}';
/// Two clicks within this are a double click.
const DOUBLE_MS: u128 = 400;

pub struct Tray {
    root: ContainerVisual,
    /// Each icon's key, place and highlight.
    cells: Vec<(Key, f32, f32, Panel)>,
    shown: Option<Option<Arc<Vec<Icon>>>>,
    height: f32,
    open: bool,
    last: Option<(Key, Instant)>,
}

/// The columns, the left edge of the grid and the rows that fit.
fn grid(ctx: &Ctx) -> (usize, f32, usize) {
    let t = &ctx.tokens;
    let (padding, cell) = (ctx.px(t.island.padding), ctx.px(CELL));
    let inner = ctx.px(t.size.expanded.width) - 2.0 * padding;
    let columns = ((inner / cell).floor() as usize).max(1);
    let left = padding + ((inner - columns as f32 * cell) / 2.0).floor();
    let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
    let rows = ((ctx.px(t.size.expanded.max_height) - padding - below) / cell).floor() as usize;
    (columns, left, rows.max(1))
}

impl Tray {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let mut page = Self {
            root,
            cells: Vec::new(),
            shown: None,
            height: size.min_height,
            open: false,
            last: None,
        };
        page.update(ctx)?;
        Ok(page)
    }

    /// One icon in the middle: nothing to list, or the way to Windows' own.
    fn middle(&self, ctx: &Ctx, icon: char) -> Result<()> {
        let t = &ctx.tokens;
        let picture = glyph(ctx, icon, TypeToken::IconToggle, ctx.secondary())?;
        let side = picture.size().0;
        place(
            picture.visual(),
            (ctx.px(t.size.expanded.width) - side) / 2.0,
            (ctx.px(t.size.expanded.min_height) - side) / 2.0 - ctx.px(t.island.gap),
        )?;
        self.root.Children()?.InsertAtTop(picture.visual())
    }

    fn build(&mut self, ctx: &Ctx, icons: Option<&[Icon]>) -> Result<()> {
        self.root.Children()?.RemoveAll()?;
        self.cells.clear();
        let Some(icons) = icons else {
            return self.middle(ctx, OVERFLOW);
        };
        if icons.is_empty() {
            return self.middle(ctx, EMPTY);
        }
        let t = &ctx.tokens;
        let (columns, left, rows) = grid(ctx);
        let (padding, cell, side) = (ctx.px(t.island.padding), ctx.px(CELL), ctx.px(ICON));
        let inset = ((cell - side) / 2.0).floor();
        let children = self.root.Children()?;
        for (index, icon) in icons.iter().take(columns * rows).enumerate() {
            let x = left + (index % columns) as f32 * cell;
            let y = padding + (index / columns) as f32 * cell;
            let back = Panel::surface(
                ctx.compositor,
                cell,
                cell,
                ctx.px(t.radius.control),
                t.color.tile.color,
                0.0,
            )?;
            place(&back.visual, x, y)?;
            children.InsertAtTop(&back.visual)?;
            if let Some(pixels) = &icon.image {
                let bitmap = Bitmap::new(ctx.graphics, ctx.compositor, pixels, side, side, 0.0)?;
                place(&bitmap.visual, x + inset, y + inset)?;
                children.InsertAtTop(&bitmap.visual)?;
            }
            self.cells.push((icon.key, x, y, back));
        }
        Ok(())
    }

    fn at(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Key> {
        let cell = ctx.px(CELL);
        self.cells
            .iter()
            .find(|(_, left, top, _)| x >= *left && x < left + cell && y >= *top && y < top + cell)
            .map(|(key, ..)| *key)
    }
}

impl Page for Tray {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, _ctx: &Ctx) -> f32 {
        self.height
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let hooked = ctx.config.widgets.tray.hook;
        let icons = hooked.then(|| ctx.store.tray.clone());
        let t = &ctx.tokens;
        let count = icons.as_ref().map_or(0, |icons| icons.len());
        let (columns, _, most) = grid(ctx);
        let rows = count.div_ceil(columns).min(most);
        let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
        self.height = ((ctx.px(t.island.padding) + rows as f32 * ctx.px(CELL) + below) / ctx.scale)
            .clamp(t.size.expanded.min_height, t.size.expanded.max_height);
        // Drawn only while looked at, so the surfaces cost nothing otherwise.
        if !self.open {
            if self.shown.take().is_some() {
                self.root.Children()?.RemoveAll()?;
                self.cells.clear();
            }
            return Ok(());
        }
        if self.shown.as_ref() != Some(&icons) {
            self.build(ctx, icons.as_deref().map(Vec::as_slice))?;
            self.shown = Some(icons);
        }
        Ok(())
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if !ctx.config.widgets.tray.hook {
            return (button == Button::Left).then_some(Action::TrayOverflow);
        }
        let key = self.at(ctx, x, y)?;
        let double = button == Button::Left
            && self
                .last
                .take()
                .is_some_and(|(was, at)| was == key && at.elapsed().as_millis() <= DOUBLE_MS);
        if button == Button::Left && !double {
            self.last = Some((key, Instant::now()));
        }
        Some(Action::Tray {
            key,
            button,
            double,
        })
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let key = self.at(ctx, x, y)?;
        let (_, left, top, _) = self.cells.iter().find(|(other, ..)| *other == key)?;
        let side = ctx.px(CELL);
        let radius = ctx.px(ctx.tokens.radius.control);
        Some(Spot::new((*left, *top, side, side), radius))
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        // The cells are square and do not overlap.
        let side = self
            .cells
            .first()
            .and_then(|(.., back)| back.visual.Size().ok())
            .map_or(0.0, |size| size.X);
        for (_, left, top, back) in &self.cells {
            let over = at
                .is_some_and(|(x, y)| x >= *left && x < left + side && y >= *top && y < top + side);
            let opacity = if over { tile.hover_opacity } else { 0.0 };
            if let Err(err) = back.set_color(tile.color, opacity) {
                log::warn!("tray: {err}");
            }
        }
    }

    fn rest(&mut self) {
        self.last = None;
        self.hover(None);
    }

    fn tiles(&self) -> Vec<Visual> {
        Vec::new()
    }
}
