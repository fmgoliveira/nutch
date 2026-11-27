//! The Inbox view: the notification center grouped by app, newest first. A
//! click brings the app up, the cross or a middle click removes one, and the
//! wheel scrolls what does not fit.

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::notifications::{Inbox as Notes, Notification, grouped};
use nutch_core::text::TypeToken;
use nutch_core::updates::{Package, Source};
use nutch_render::anim;
use nutch_render::draw::{Panel, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Page;
use crate::ui::parts::{art, glyph};
use crate::ui::{Ctx, container, place};

/// The line with the button that clears everything.
const HEADER: f32 = 28.0;
/// An app's name over its notifications.
const GROUP: f32 = 24.0;
const ROW: f32 = 48.0;
const ROW_GAP: f32 = 4.0;
/// `docs/DESIGN.md#components`: the app icon of a notification.
pub const ICON: f32 = 34.0;
const BUTTON: f32 = 28.0;
/// One notch of the wheel moves this far.
const STEP: f32 = 52.0;
const WHEEL_DELTA: f32 = 120.0;
/// `docs/DESIGN.md#components`: tile padding.
const PADDING: f32 = 14.0;

const CLOSE: char = '\u{E711}';
const CLEAR: char = '\u{E74D}';
const BELL: char = '\u{EA8F}';
const DOWNLOAD: char = '\u{E896}';
const DENIED: char = '\u{E7ED}';

/// Where something is on the list, before scrolling.
struct Row {
    top: f32,
    height: f32,
    id: u32,
    app: String,
    back: Panel,
    cross: TextVisual,
}

/// The pending updates of each source that has some.
type Pending = Vec<(Source, Vec<Package>)>;
/// What was drawn: the notifications and the pending updates.
type Drawn = (Option<Notes>, Pending);

pub struct Inbox {
    root: ContainerVisual,
    /// Clips the list; the list moves under it.
    window: ContainerVisual,
    list: ContainerVisual,
    header: ContainerVisual,
    rows: Vec<Row>,
    /// The view of the list: top and height, on the page.
    view: (f32, f32),
    content: f32,
    scroll: f32,
    shown: Option<Drawn>,
    /// The "Update all" buttons, by their place on the list.
    updates: Vec<(f32, f32, Source)>,
    /// The "clear all" button: left, top and side.
    clear: Option<(f32, f32, f32)>,
    height: f32,
}

impl Inbox {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let (width, height) = (ctx.px(size.width), ctx.px(size.max_height));
        let root = container(ctx.compositor, width, height)?;
        let header = container(ctx.compositor, width, height)?;
        let window = container(ctx.compositor, width, height)?;
        let list = container(ctx.compositor, width, height)?;
        window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        window.Children()?.InsertAtTop(&list)?;
        root.Children()?.InsertAtTop(&window)?;
        root.Children()?.InsertAtTop(&header)?;
        let mut page = Self {
            root,
            window,
            list,
            header,
            rows: Vec::new(),
            view: (0.0, 0.0),
            content: 0.0,
            scroll: 0.0,
            shown: None,
            updates: Vec::new(),
            clear: None,
            height: size.min_height,
        };
        page.update(ctx)?;
        Ok(page)
    }

    /// The furthest the list can be scrolled.
    fn limit(&self) -> f32 {
        (self.content - self.view.1).max(0.0)
    }

    fn scroll_to(&mut self, ctx: &Ctx, scroll: f32, animate: bool) -> Result<()> {
        self.scroll = scroll.clamp(0.0, self.limit()).round();
        if animate {
            anim::spring(
                &self.list,
                "Offset.Y",
                -self.scroll,
                ctx.tokens.motion.spring.page,
            )
        } else {
            anim::stop(&self.list, "Offset.Y")?;
            place(&self.list, 0.0, -self.scroll)
        }
    }

    /// An icon in the middle of the view, for when there is nothing to list.
    fn empty(&mut self, ctx: &Ctx, icon: char, words: &str) -> Result<f32> {
        let t = &ctx.tokens;
        let width = ctx.px(t.size.expanded.width);
        let height = ctx.px(t.size.expanded.min_height);
        let picture = glyph(ctx, icon, TypeToken::IconToggle, ctx.secondary())?;
        let side = picture.size().0;
        let y = ((height - side) / 2.0 - ctx.px(t.island.gap)).round();
        place(picture.visual(), (width - side) / 2.0, y)?;
        self.header.Children()?.InsertAtTop(picture.visual())?;
        if !words.is_empty() {
            let text = ctx.label(words, TypeToken::Caption, ctx.secondary(), None)?;
            place(
                text.visual(),
                (width - text.size().0) / 2.0,
                y + side + ctx.px(t.space[1]),
            )?;
            self.header.Children()?.InsertAtTop(text.visual())?;
        }
        Ok(t.size.expanded.min_height)
    }

    fn row(&mut self, ctx: &Ctx, notification: &Notification, top: f32) -> Result<f32> {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let height = ctx.px(ROW);
        let inset = ctx.px(PADDING) / 2.0;
        let children = self.list.Children()?;
        let back = Panel::new(
            ctx.compositor,
            width,
            height,
            ctx.px(t.radius.control),
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        place(&back.visual, padding, top)?;
        children.InsertAtTop(&back.visual)?;
        let side = ctx.px(ICON);
        let picture = art_or_bell(ctx, notification, side)?;
        place(&picture, padding + inset, top + (height - side) / 2.0)?;
        children.InsertAtTop(&picture)?;

        let gap = ctx.px(t.island.gap);
        let button = ctx.px(BUTTON);
        let x = padding + inset + side + gap;
        let room = (padding + width - x - button - gap) / ctx.scale;
        let title = ctx.label(
            &notification.title,
            TypeToken::Body,
            ctx.primary(),
            Some(room),
        )?;
        let body = (!notification.body.is_empty())
            .then(|| {
                ctx.label(
                    &notification.body,
                    TypeToken::Caption,
                    ctx.secondary(),
                    Some(room),
                )
            })
            .transpose()?;
        let below = body.as_ref().map_or(0.0, |body| body.size().1);
        let y = top + ((height - title.size().1 - below) / 2.0).round();
        place(title.visual(), x, y)?;
        children.InsertAtTop(title.visual())?;
        if let Some(body) = body {
            place(body.visual(), x, y + title.size().1)?;
            children.InsertAtTop(body.visual())?;
        }

        let cross = glyph(ctx, CLOSE, TypeToken::Icon, ctx.secondary())?;
        let (w, h) = cross.size();
        place(
            cross.visual(),
            padding + width - button + (button - w) / 2.0 - inset,
            top + (height - h) / 2.0,
        )?;
        cross.visual().SetIsVisible(false)?;
        children.InsertAtTop(cross.visual())?;
        self.rows.push(Row {
            top,
            height,
            id: notification.id,
            app: notification.app.clone(),
            back,
            cross,
        });
        Ok(top + height + ctx.px(ROW_GAP))
    }

    /// A source with updates: how many, which, and the button that runs them.
    fn update_row(
        &mut self,
        ctx: &Ctx,
        source: Source,
        packages: &[Package],
        top: f32,
    ) -> Result<f32> {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let height = ctx.px(ROW);
        let inset = ctx.px(PADDING) / 2.0;
        let children = self.list.Children()?;
        let back = Panel::new(
            ctx.compositor,
            width,
            height,
            ctx.px(t.radius.control),
            t.color.tile.color,
            t.color.tile.opacity,
        )?;
        place(&back.visual, padding, top)?;
        children.InsertAtTop(&back.visual)?;
        let side = ctx.px(ICON);
        let count = ctx.label(
            &packages.len().to_string(),
            TypeToken::DisplayMd,
            ctx.primary(),
            None,
        )?;
        place(
            count.visual(),
            padding + inset + (side - count.size().0) / 2.0,
            top + (height - count.size().1) / 2.0,
        )?;
        children.InsertAtTop(count.visual())?;

        let gap = ctx.px(t.island.gap);
        let button = ctx.px(BUTTON);
        let x = padding + inset + side + gap;
        let room = (padding + width - x - button - gap) / ctx.scale;
        let title = ctx.label(source.name(), TypeToken::Body, ctx.primary(), Some(room))?;
        let names = packages
            .iter()
            .map(|package| package.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let names = ctx.label(&names, TypeToken::Caption, ctx.secondary(), Some(room))?;
        let y = top + ((height - title.size().1 - names.size().1) / 2.0).round();
        place(title.visual(), x, y)?;
        place(names.visual(), x, y + title.size().1)?;
        children.InsertAtTop(title.visual())?;
        children.InsertAtTop(names.visual())?;

        let icon = glyph(ctx, DOWNLOAD, TypeToken::IconToggle, ctx.primary())?;
        let (w, h) = icon.size();
        let left = padding + width - button - inset;
        place(
            icon.visual(),
            left + (button - w) / 2.0,
            top + (height - h) / 2.0,
        )?;
        children.InsertAtTop(icon.visual())?;
        self.updates.push((top, left, source));
        Ok(top + height + ctx.px(ROW_GAP))
    }

    fn build(
        &mut self,
        ctx: &Ctx,
        notes: Option<&Notes>,
        pending: &[(Source, Vec<Package>)],
    ) -> Result<()> {
        self.list.Children()?.RemoveAll()?;
        self.header.Children()?.RemoveAll()?;
        self.rows.clear();
        self.updates.clear();
        self.clear = None;
        self.content = 0.0;
        self.view = (0.0, 0.0);

        let list = notes.map_or(&[][..], Notes::list);
        if list.is_empty() && pending.is_empty() {
            self.height = match notes {
                Some(Notes::Denied) => self.empty(
                    ctx,
                    DENIED,
                    "No access to notifications. Click to allow it.",
                )?,
                _ => self.empty(ctx, BELL, "")?,
            };
            return self.scroll_to(ctx, 0.0, false);
        }

        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(t.size.expanded.width);
        let header = ctx.px(HEADER);
        let button = ctx.px(BUTTON);
        if !list.is_empty() {
            let clear = glyph(ctx, CLEAR, TypeToken::Icon, ctx.secondary())?;
            let left = width - padding - button;
            place(
                clear.visual(),
                left + (button - clear.size().0) / 2.0,
                padding + (header - clear.size().1) / 2.0,
            )?;
            self.header.Children()?.InsertAtTop(clear.visual())?;
            self.clear = Some((left, padding, button));
        }

        let mut top = 0.0;
        for group in grouped(list) {
            let name = ctx.label(
                group.app_name,
                TypeToken::Caption,
                ctx.secondary(),
                Some((width - 2.0 * padding - button) / ctx.scale),
            )?;
            let line = ctx.px(GROUP);
            place(
                name.visual(),
                padding + ctx.px(PADDING) / 2.0,
                top + (line - name.size().1) / 2.0,
            )?;
            self.list.Children()?.InsertAtTop(name.visual())?;
            top += line;
            for notification in group.items {
                top = self.row(ctx, notification, top)?;
            }
        }
        if !pending.is_empty() {
            let line = ctx.px(GROUP);
            let name = ctx.label("Updates", TypeToken::Caption, ctx.secondary(), None)?;
            place(
                name.visual(),
                padding + ctx.px(PADDING) / 2.0,
                top + (line - name.size().1) / 2.0,
            )?;
            self.list.Children()?.InsertAtTop(name.visual())?;
            top += line;
            for (source, packages) in pending {
                top = self.update_row(ctx, *source, packages, top)?;
            }
        }
        self.content = top;

        // The list starts level with the clear button, so the first app's name
        // shares its line.
        let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
        let wanted = ((padding + self.content + below) / ctx.scale)
            .clamp(t.size.expanded.min_height, t.size.expanded.max_height);
        self.height = wanted;
        let shown = ctx.px(wanted) - padding - below;
        self.view = (padding, shown);
        place(&self.window, 0.0, padding)?;
        self.window.SetSize(v2(width, shown))?;
        let scroll = self.scroll;
        self.scroll_to(ctx, scroll, false)
    }

    /// The "Update all" button at a point of the page.
    fn update_at(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Source> {
        let (top, height) = self.view;
        if y < top || y >= top + height {
            return None;
        }
        let y = y - top + self.scroll;
        let row = ctx.px(ROW);
        self.updates
            .iter()
            .find(|&&(at, left, _)| y >= at && y < at + row && x >= left)
            .map(|&(.., source)| source)
    }

    /// The row at a point of the page.
    fn at(&self, y: f32) -> Option<usize> {
        let (top, height) = self.view;
        if y < top || y >= top + height {
            return None;
        }
        let y = y - top + self.scroll;
        self.rows
            .iter()
            .position(|row| y >= row.top && y < row.top + row.height)
    }
}

/// The app's logo, or a bell on a tile.
fn art_or_bell(ctx: &Ctx, notification: &Notification, side: f32) -> Result<ContainerVisual> {
    if let Some(pixels) = notification.icon.as_deref() {
        return art(ctx, Some(pixels), side, ctx.px(ctx.tokens.radius.control));
    }
    let root = container(ctx.compositor, side, side)?;
    let bell = glyph(ctx, BELL, TypeToken::IconToggle, ctx.secondary())?;
    let (width, height) = bell.size();
    place(bell.visual(), (side - width) / 2.0, (side - height) / 2.0)?;
    root.Children()?.InsertAtTop(bell.visual())?;
    Ok(root)
}

impl Page for Inbox {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, _ctx: &Ctx) -> f32 {
        self.height
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let pending: Pending = ctx
            .store
            .updates
            .iter()
            .filter(|(_, packages)| !packages.is_empty())
            .map(|(source, packages)| (*source, packages.clone()))
            .collect();
        let wanted = (ctx.store.notifications.clone(), pending);
        if self.shown.as_ref() == Some(&wanted) {
            return Ok(());
        }
        self.build(ctx, wanted.0.as_ref(), &wanted.1)?;
        self.shown = Some(wanted);
        Ok(())
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button == Button::Left
            && let Some(source) = self.update_at(ctx, x, y)
        {
            return Some(Action::UpdateAll(source));
        }
        let denied = matches!(&self.shown, Some((Some(Notes::Denied), _)));
        if denied && self.updates.is_empty() {
            return (button == Button::Left)
                .then(|| Action::Open("ms-settings:privacy-notifications".to_owned()));
        }
        if let Some((left, top, side)) = self.clear
            && button == Button::Left
            && x >= left
            && x < left + side
            && y >= top
            && y < top + side
        {
            let all = self.rows.iter().map(|row| row.id).collect();
            return Some(Action::Dismiss(all));
        }
        let row = &self.rows[self.at(y)?];
        match button {
            Button::Middle => Some(Action::Dismiss(vec![row.id])),
            Button::Left => {
                let cross = row.cross.visual().Offset().ok()?.X;
                if x >= cross - row.cross.size().0 {
                    Some(Action::Dismiss(vec![row.id]))
                } else {
                    (!row.app.is_empty()).then(|| Action::OpenApp(row.app.clone()))
                }
            }
            Button::Right => None,
        }
    }

    /// Scrolls while there is somewhere to scroll to; at the ends the wheel
    /// changes view again.
    fn wheel(&mut self, ctx: &Ctx, _x: f32, _y: f32, delta: i32) -> Option<Action> {
        let wanted = (self.scroll - delta as f32 / WHEEL_DELTA * ctx.px(STEP))
            .clamp(0.0, self.limit())
            .round();
        if wanted == self.scroll {
            return None;
        }
        if let Err(err) = self.scroll_to(ctx, wanted, true) {
            log::warn!("inbox: {err}");
        }
        Some(Action::Handled)
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let over = at.and_then(|(_, y)| self.at(y));
        let tile = &nutch_core::tokens::get().color.tile;
        for (index, row) in self.rows.iter().enumerate() {
            let on = over == Some(index);
            let opacity = if on { tile.hover_opacity } else { tile.opacity };
            if let Err(err) = row
                .cross
                .visual()
                .SetIsVisible(on)
                .and_then(|()| row.back.set_color(tile.color, opacity))
            {
                log::warn!("inbox: {err}");
            }
        }
    }

    fn rest(&mut self) {
        if self.scroll != 0.0 {
            self.scroll = 0.0;
            if let Err(err) =
                anim::stop(&self.list, "Offset.Y").and_then(|()| place(&self.list, 0.0, 0.0))
            {
                log::warn!("inbox: {err}");
            }
        }
        self.hover(None);
    }

    fn tiles(&self) -> Vec<Visual> {
        Vec::new()
    }
}
