//! The Shelf view (`docs/DESIGN.md#file-shelf`): the parked files as
//! thumbnails with their names, five to a row, then a tile that clears them
//! all. A tile opens its file, drags out, and has a cross while hovered.

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::text::TypeToken;
use nutch_render::draw::{Bitmap, Panel, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::ui::parts::glyph;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, place};

/// The thumbnail, and the tile it stands on.
pub const THUMB: f32 = 48.0;
const TILE: f32 = 80.0;
const COLUMNS: usize = 5;
const CROSS: f32 = 18.0;
const DOCUMENT: char = '\u{E8A5}';
const CLEAR: char = '\u{E74D}';
const REMOVE: char = '\u{E711}';

/// One tile: a file, or with `None` the one that clears.
struct Cell {
    id: Option<u64>,
    left: f32,
    /// From the top of the list.
    top: f32,
    back: Panel,
    /// The cross, on files.
    cross: Option<(Panel, TextVisual)>,
}

pub struct Shelf {
    root: ContainerVisual,
    /// Clips the list, which scrolls.
    window: ContainerVisual,
    list: ContainerVisual,
    cells: Vec<Cell>,
    /// Each file's id and whether its thumbnail is there.
    shown: Option<Vec<(u64, bool)>>,
    /// The top of the window on the page and its height, in pixels.
    view: (f32, f32),
    content: f32,
    scroll: f32,
    /// The size of a tile in pixels.
    tile: (f32, f32),
    height: f32,
    open: bool,
}

impl Shelf {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let (width, tall) = (ctx.px(size.width), ctx.px(size.max_height));
        let root = container(ctx.compositor, width, tall)?;
        let window = container(ctx.compositor, width, tall)?;
        window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        let list = container(ctx.compositor, width, tall)?;
        window.Children()?.InsertAtTop(&list)?;
        root.Children()?.InsertAtTop(&window)?;
        let mut page = Self {
            root,
            window,
            list,
            cells: Vec::new(),
            shown: None,
            view: (0.0, 0.0),
            content: 0.0,
            scroll: 0.0,
            tile: (0.0, 0.0),
            height: size.min_height,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn wipe(&mut self) -> Result<()> {
        self.shown = None;
        self.cells.clear();
        self.list.Children()?.RemoveAll()
    }

    fn tile_of(&mut self, ctx: &Ctx, index: usize, id: Option<u64>, name: &str) -> Result<()> {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let inner = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let gap = ctx.px(t.space[1]);
        let width = ((inner - (COLUMNS - 1) as f32 * gap) / COLUMNS as f32).floor();
        let tall = ctx.px(TILE);
        self.tile = (width, tall);
        let left = padding + (index % COLUMNS) as f32 * (width + gap);
        let top = (index / COLUMNS) as f32 * (tall + gap);
        let children = self.list.Children()?;
        let back = Panel::surface(
            ctx.compositor,
            width,
            tall,
            ctx.px(t.radius.control),
            t.color.tile.color,
            0.0,
        )?;
        place(&back.visual, left, top)?;
        children.InsertAtTop(&back.visual)?;

        let side = ctx.px(THUMB);
        let (x, y) = (
            left + ((width - side) / 2.0).round(),
            top + ctx.px(t.space[0]),
        );
        match id.and_then(|id| ctx.store.thumbnails.get(&id)) {
            Some(pixels) => {
                // As large as fits, keeping its proportions.
                let (w, h) = (pixels.width as f32, pixels.height as f32);
                let scale = side / w.max(h).max(1.0);
                let (w, h) = ((w * scale).round(), (h * scale).round());
                let radius = ctx.px(t.radius.control);
                let bitmap = Bitmap::new(ctx.graphics, ctx.compositor, pixels, w, h, radius)?;
                place(
                    &bitmap.visual,
                    x + ((side - w) / 2.0).round(),
                    y + ((side - h) / 2.0).round(),
                )?;
                children.InsertAtTop(&bitmap.visual)?;
            }
            None => {
                let icon = if id.is_some() { DOCUMENT } else { CLEAR };
                let picture = glyph(ctx, icon, TypeToken::IconToggle, ctx.secondary())?;
                place(
                    picture.visual(),
                    x + (side - picture.size().0) / 2.0,
                    y + (side - picture.size().1) / 2.0,
                )?;
                children.InsertAtTop(picture.visual())?;
            }
        }
        let room = (width - 2.0 * ctx.px(t.space[0])) / ctx.scale;
        let label = ctx.label(name, TypeToken::Caption, ctx.secondary(), Some(room))?;
        place(
            label.visual(),
            left + ((width - label.size().0) / 2.0).round(),
            y + side + ctx.px(t.space[0]),
        )?;
        children.InsertAtTop(label.visual())?;

        let cross = match id {
            Some(_) => {
                let side = ctx.px(CROSS);
                let (cx, cy) = (left + width - side - ctx.px(2.0), top + ctx.px(2.0));
                let glass = &t.color.glass;
                let disc = Panel::new(ctx.compositor, side, side, side / 2.0, glass.fallback, 1.0)?;
                place(&disc.visual, cx, cy)?;
                let icon = glyph(ctx, REMOVE, TypeToken::Icon, ctx.primary())?;
                place(
                    icon.visual(),
                    cx + (side - icon.size().0) / 2.0,
                    cy + (side - icon.size().1) / 2.0,
                )?;
                disc.visual.SetIsVisible(false)?;
                icon.visual().SetIsVisible(false)?;
                children.InsertAtTop(&disc.visual)?;
                children.InsertAtTop(icon.visual())?;
                Some((disc, icon))
            }
            None => None,
        };
        self.cells.push(Cell {
            id,
            left,
            top,
            back,
            cross,
        });
        self.content = top + tall;
        Ok(())
    }

    fn build(&mut self, ctx: &Ctx) -> Result<()> {
        self.cells.clear();
        self.list.Children()?.RemoveAll()?;
        self.content = 0.0;
        // The latest first.
        let items: Vec<(u64, String)> = ctx
            .store
            .shelf
            .items()
            .iter()
            .rev()
            .map(|item| (item.id, item.name().to_owned()))
            .collect();
        for (index, (id, name)) in items.iter().enumerate() {
            self.tile_of(ctx, index, Some(*id), name)?;
        }
        self.tile_of(ctx, items.len(), None, "Clear")?;
        Ok(())
    }

    /// The tile at a point of the page.
    fn at(&self, x: f32, y: f32) -> Option<&Cell> {
        let (top, shown) = self.view;
        if y < top || y >= top + shown {
            return None;
        }
        let y = y - top + self.scroll;
        let (width, tall) = self.tile;
        self.cells.iter().find(|cell| {
            x >= cell.left && x < cell.left + width && y >= cell.top && y < cell.top + tall
        })
    }

    /// Whether a point of the page is on the cross of its tile.
    fn on_cross(&self, ctx: &Ctx, cell: &Cell, x: f32, y: f32) -> bool {
        let y = y - self.view.0 + self.scroll;
        let reach = ctx.px(CROSS) + ctx.px(4.0);
        cell.cross.is_some() && x >= cell.left + self.tile.0 - reach && y < cell.top + reach
    }

    fn scroll_to(&mut self, scroll: f32) -> Result<()> {
        self.scroll = scroll.clamp(0.0, (self.content - self.view.1).max(0.0));
        place(&self.list, 0.0, -self.scroll)
    }
}

impl Page for Shelf {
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
        let t = &ctx.tokens;
        let rows = (ctx.store.shelf.len() + 1).div_ceil(COLUMNS) as f32;
        let below = 2.0 * t.island.gap + t.indicator.dot;
        let wanted = t.island.padding + rows * (TILE + t.space[1]) - t.space[1] + below;
        self.height = wanted.clamp(t.size.expanded.min_height, t.size.expanded.max_height);
        // Drawn only while looked at, so no thumbnail is held otherwise.
        if !self.open {
            if self.shown.is_some() {
                self.wipe()?;
                self.scroll_to(0.0)?;
            }
            return Ok(());
        }
        let shown: Vec<(u64, bool)> = ctx
            .store
            .shelf
            .items()
            .iter()
            .map(|item| (item.id, ctx.store.thumbnails.contains_key(&item.id)))
            .collect();
        if self.shown.as_ref() != Some(&shown) {
            let top = ctx.px(t.island.padding);
            let tall = ctx.px(self.height) - top - ctx.px(below);
            self.view = (top, tall);
            place(&self.window, 0.0, top)?;
            self.window
                .SetSize(v2(ctx.px(t.size.expanded.width), tall))?;
            self.build(ctx)?;
            self.shown = Some(shown);
            self.scroll_to(self.scroll)?;
        }
        Ok(())
    }

    fn tiles(&self) -> Vec<Visual> {
        self.window.cast().into_iter().collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        let cell = self.at(x, y)?;
        if button != Button::Left {
            return None;
        }
        Some(match cell.id {
            None => Action::ClearShelf,
            Some(id) if self.on_cross(ctx, cell, x, y) => Action::RemoveFromShelf(id),
            Some(id) => Action::OpenShelved(id),
        })
    }

    fn drags(&self, x: f32, y: f32) -> Option<u64> {
        self.at(x, y)?.id
    }

    fn wheel(&mut self, ctx: &Ctx, _x: f32, _y: f32, delta: i32) -> Option<Action> {
        // The wheel changes view at the ends of the list.
        let way = if delta > 0 { -1.0 } else { 1.0 };
        let before = self.scroll;
        if let Err(err) = self.scroll_to(before + way * ctx.px(TILE)) {
            log::warn!("shelf: {err}");
        }
        (self.scroll != before).then_some(Action::Handled)
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let cell = self.at(x, y)?;
        let (top, height) = self.view;
        if self.on_cross(ctx, cell, x, y)
            && let Some((disc, icon)) = &cell.cross
        {
            let list = (0.0, top - self.scroll);
            let (at, size) = (disc.visual.Offset().ok()?, disc.visual.Size().ok()?);
            let rect = (at.X, list.1 + at.Y, size.X, size.Y);
            return Spot::new(rect, size.X / 2.0)
                .with(&disc.visual, list)
                .with(icon.visual(), list)
                .within(top, height);
        }
        let (width, tall) = self.tile;
        let rect = (cell.left, top - self.scroll + cell.top, width, tall);
        Spot::new(rect, ctx.px(ctx.tokens.radius.control)).within(top, height)
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        let over = at.and_then(|(x, y)| self.at(x, y)).map(|cell| cell.id);
        for cell in &self.cells {
            let on = over == Some(cell.id);
            let opacity = if on { tile.hover_opacity } else { 0.0 };
            let shown = cell.back.set_color(tile.color, opacity).and_then(|()| {
                let Some((disc, icon)) = &cell.cross else {
                    return Ok(());
                };
                disc.visual.SetIsVisible(on)?;
                icon.visual().SetIsVisible(on)
            });
            if let Err(err) = shown {
                log::warn!("shelf: {err}");
            }
        }
    }
}
