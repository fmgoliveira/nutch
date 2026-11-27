//! The Inbox view: the notification center grouped by app, newest first, then
//! the pending updates. A click brings an app up, the cross or a middle click
//! removes a notification, and the wheel scrolls what does not fit.
//!
//! A notification center can hold dozens of entries, and the surfaces of their
//! text are memory Windows does not give back. So only what is in view is ever
//! drawn, and only while the island is open.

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

/// The pending updates of each source that has some.
type Pending = Vec<(Source, Vec<Package>)>;

/// One line of the list.
enum Entry {
    /// An app's name, or "Updates".
    Name(String),
    Note(Notification),
    Updates(Source, Vec<Package>),
}

/// What an entry looks like while it is in view.
struct Drawn {
    root: ContainerVisual,
    /// The tile and cross of a notification, for hovering.
    row: Option<(Panel, TextVisual)>,
}

struct Slot {
    /// Where it is on the list, before scrolling.
    top: f32,
    height: f32,
    entry: Entry,
    drawn: Option<Drawn>,
}

/// The names and rows of what there is, with their places.
fn lay_out(ctx: &Ctx, notes: Option<&Notes>, pending: &Pending) -> (Vec<Slot>, f32) {
    let mut slots = Vec::new();
    let mut top = 0.0;
    let mut add = |entry: Entry| {
        let (height, step) = match entry {
            Entry::Name(_) => (ctx.px(GROUP), ctx.px(GROUP)),
            _ => (ctx.px(ROW), ctx.px(ROW) + ctx.px(ROW_GAP)),
        };
        slots.push(Slot {
            top,
            height,
            entry,
            drawn: None,
        });
        top += step;
    };
    for group in grouped(notes.map_or(&[][..], Notes::list)) {
        add(Entry::Name(group.app_name.to_owned()));
        for notification in group.items {
            add(Entry::Note(notification.clone()));
        }
    }
    if !pending.is_empty() {
        add(Entry::Name("Updates".to_owned()));
        for (source, packages) in pending {
            add(Entry::Updates(*source, packages.clone()));
        }
    }
    (slots, top)
}

pub struct Inbox {
    root: ContainerVisual,
    /// Clips the list; the list moves under it.
    window: ContainerVisual,
    list: ContainerVisual,
    header: ContainerVisual,
    slots: Vec<Slot>,
    /// The view of the list: top and height, on the page.
    view: (f32, f32),
    content: f32,
    scroll: f32,
    /// What the list was laid out from.
    shown: Option<(Option<Notes>, Pending)>,
    /// The "clear all" button: left, top and side.
    clear: Option<(f32, f32, f32)>,
    height: f32,
    /// The island is open; while it is not, nothing is kept drawn.
    open: bool,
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
            slots: Vec::new(),
            view: (0.0, 0.0),
            content: 0.0,
            scroll: 0.0,
            shown: None,
            clear: None,
            height: size.min_height,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    /// The furthest the list can be scrolled.
    fn limit(&self) -> f32 {
        (self.content - self.view.1).max(0.0)
    }

    /// Draws what lies between the two places of the list, and a row to each
    /// side; takes away the rest.
    fn draw_between(&mut self, ctx: &Ctx, from: f32, to: f32) -> Result<()> {
        let margin = ctx.px(ROW);
        let list = self.list.Children()?;
        for slot in &mut self.slots {
            let wanted = slot.top + slot.height > from - margin && slot.top < to + margin;
            if wanted && slot.drawn.is_none() {
                let drawn = draw(ctx, &slot.entry)?;
                place(&drawn.root, 0.0, slot.top)?;
                list.InsertAtTop(&drawn.root)?;
                slot.drawn = Some(drawn);
            } else if !wanted && let Some(drawn) = slot.drawn.take() {
                list.Remove(&drawn.root)?;
            }
        }
        Ok(())
    }

    fn scroll_to(&mut self, ctx: &Ctx, scroll: f32, animate: bool) -> Result<()> {
        let before = self.scroll;
        self.scroll = scroll.clamp(0.0, self.limit()).round();
        // Everything passed on the way is there to be seen.
        let (from, to) = if animate {
            (before.min(self.scroll), before.max(self.scroll))
        } else {
            (self.scroll, self.scroll)
        };
        self.draw_between(ctx, from, to + self.view.1)?;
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
    fn empty(&mut self, ctx: &Ctx, icon: char, words: &str) -> Result<()> {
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
        Ok(())
    }

    /// Takes everything drawn off the page.
    fn wipe(&mut self) -> Result<()> {
        self.list.Children()?.RemoveAll()?;
        self.header.Children()?.RemoveAll()?;
        self.slots.clear();
        self.clear = None;
        self.shown = None;
        Ok(())
    }

    fn build(&mut self, ctx: &Ctx, notes: Option<&Notes>, pending: &Pending) -> Result<()> {
        self.wipe()?;
        let (slots, content) = lay_out(ctx, notes, pending);
        self.slots = slots;
        self.content = content;
        if self.slots.is_empty() {
            self.view = (0.0, 0.0);
            match notes {
                Some(Notes::Denied) => self.empty(
                    ctx,
                    DENIED,
                    "No access to notifications. Click to allow it.",
                )?,
                _ => self.empty(ctx, BELL, "")?,
            }
            return self.scroll_to(ctx, 0.0, false);
        }

        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(t.size.expanded.width);
        if notes.is_some_and(|notes| !notes.list().is_empty()) {
            let (header, button) = (ctx.px(HEADER), ctx.px(BUTTON));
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

        // The list starts level with the clear button, so the first app's name
        // shares its line.
        let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
        let shown = ctx.px(self.height) - padding - below;
        self.view = (padding, shown);
        place(&self.window, 0.0, padding)?;
        self.window.SetSize(v2(width, shown))?;
        let scroll = self.scroll;
        self.scroll_to(ctx, scroll, false)
    }

    /// The entry at a point of the page.
    fn at(&self, y: f32) -> Option<usize> {
        let (top, height) = self.view;
        if y < top || y >= top + height {
            return None;
        }
        let y = y - top + self.scroll;
        self.slots
            .iter()
            .position(|slot| y >= slot.top && y < slot.top + slot.height)
    }
}

/// Whether `x` is on the button at the end of a row.
fn on_button(ctx: &Ctx, x: f32) -> bool {
    let t = &ctx.tokens;
    let end = ctx.px(t.size.expanded.width) - ctx.px(t.island.padding);
    x >= end - ctx.px(BUTTON) - ctx.px(PADDING)
}

/// An entry, from the top left corner of its own container.
fn draw(ctx: &Ctx, entry: &Entry) -> Result<Drawn> {
    let t = &ctx.tokens;
    let padding = ctx.px(t.island.padding);
    let width = ctx.px(t.size.expanded.width) - 2.0 * padding;
    let height = ctx.px(ROW);
    let inset = ctx.px(PADDING) / 2.0;
    let root = container(ctx.compositor, width + 2.0 * padding, height)?;
    let children = root.Children()?;
    if let Entry::Name(name) = entry {
        let label = ctx.label(
            name,
            TypeToken::Caption,
            ctx.secondary(),
            Some((width - ctx.px(BUTTON)) / ctx.scale),
        )?;
        place(
            label.visual(),
            padding + inset,
            (ctx.px(GROUP) - label.size().1) / 2.0,
        )?;
        children.InsertAtTop(label.visual())?;
        return Ok(Drawn { root, row: None });
    }

    let back = Panel::new(
        ctx.compositor,
        width,
        height,
        ctx.px(t.radius.control),
        t.color.tile.color,
        t.color.tile.opacity,
    )?;
    place(&back.visual, padding, 0.0)?;
    children.InsertAtTop(&back.visual)?;

    let side = ctx.px(ICON);
    let gap = ctx.px(t.island.gap);
    let button = ctx.px(BUTTON);
    let x = padding + inset + side + gap;
    let room = (padding + width - x - button - gap) / ctx.scale;
    // The title over one quiet line, centered together.
    let words = |title: &str, below: &str| -> Result<()> {
        let title = ctx.label(title, TypeToken::Body, ctx.primary(), Some(room))?;
        let below = (!below.is_empty())
            .then(|| ctx.label(below, TypeToken::Caption, ctx.secondary(), Some(room)))
            .transpose()?;
        let second = below.as_ref().map_or(0.0, |line| line.size().1);
        let y = ((height - title.size().1 - second) / 2.0).round();
        place(title.visual(), x, y)?;
        children.InsertAtTop(title.visual())?;
        if let Some(below) = below {
            place(below.visual(), x, y + title.size().1)?;
            children.InsertAtTop(below.visual())?;
        }
        Ok(())
    };
    let end = padding + width - button - inset;
    let at_end = |icon: &TextVisual| {
        let (w, h) = icon.size();
        place(icon.visual(), end + (button - w) / 2.0, (height - h) / 2.0)
    };
    let row = match entry {
        Entry::Name(_) => None,
        Entry::Note(notification) => {
            let picture = logo(ctx, notification, side)?;
            place(&picture, padding + inset, (height - side) / 2.0)?;
            children.InsertAtTop(&picture)?;
            words(&notification.title, &notification.body)?;
            let cross = glyph(ctx, CLOSE, TypeToken::Icon, ctx.secondary())?;
            at_end(&cross)?;
            cross.visual().SetIsVisible(false)?;
            children.InsertAtTop(cross.visual())?;
            Some((back, cross))
        }
        Entry::Updates(source, packages) => {
            let count = ctx.label(
                &packages.len().to_string(),
                TypeToken::DisplayMd,
                ctx.primary(),
                None,
            )?;
            place(
                count.visual(),
                padding + inset + (side - count.size().0) / 2.0,
                (height - count.size().1) / 2.0,
            )?;
            children.InsertAtTop(count.visual())?;
            let names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
            words(source.name(), &names.join(", "))?;
            let icon = glyph(ctx, DOWNLOAD, TypeToken::IconToggle, ctx.primary())?;
            at_end(&icon)?;
            children.InsertAtTop(icon.visual())?;
            None
        }
    };
    Ok(Drawn { root, row })
}

/// The app's logo, or a bell.
fn logo(ctx: &Ctx, notification: &Notification, side: f32) -> Result<ContainerVisual> {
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

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let pending: Pending = ctx
            .store
            .updates
            .iter()
            .filter(|(_, packages)| !packages.is_empty())
            .map(|(source, packages)| (*source, packages.clone()))
            .collect();
        let notes = ctx.store.notifications.as_ref();

        // The height is known without drawing, for the island to open to.
        let t = &ctx.tokens;
        let (slots, content) = lay_out(ctx, notes, &pending);
        let below = 2.0 * ctx.px(t.island.gap) + ctx.px(t.indicator.dot);
        let around = ctx.px(t.island.padding) + below;
        self.height = if slots.is_empty() {
            t.size.expanded.min_height
        } else {
            ((around + content) / ctx.scale)
                .clamp(t.size.expanded.min_height, t.size.expanded.max_height)
        };

        if !self.open {
            if self.shown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        }
        let wanted = (notes.cloned(), pending);
        if self.shown.as_ref() != Some(&wanted) {
            self.build(ctx, wanted.0.as_ref(), &wanted.1)?;
            self.shown = Some(wanted);
        }
        Ok(())
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if let Some((left, top, side)) = self.clear
            && button == Button::Left
            && x >= left
            && x < left + side
            && y >= top
            && y < top + side
        {
            let all = self.shown.as_ref()?.0.as_ref()?.list();
            return Some(Action::Dismiss(all.iter().map(|n| n.id).collect()));
        }
        match self.at(y).map(|index| &self.slots[index].entry) {
            Some(Entry::Note(notification)) => match button {
                Button::Middle => Some(Action::Dismiss(vec![notification.id])),
                Button::Left if on_button(ctx, x) => Some(Action::Dismiss(vec![notification.id])),
                Button::Left => (!notification.app.is_empty())
                    .then(|| Action::OpenApp(notification.app.clone())),
                Button::Right => None,
            },
            Some(Entry::Updates(source, _)) => {
                (button == Button::Left && on_button(ctx, x)).then_some(Action::UpdateAll(*source))
            }
            _ => {
                let denied = matches!(&self.shown, Some((Some(Notes::Denied), _)));
                (denied && button == Button::Left)
                    .then(|| Action::Open("ms-settings:privacy-notifications".to_owned()))
            }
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
        for (index, slot) in self.slots.iter().enumerate() {
            let Some((back, cross)) = slot.drawn.as_ref().and_then(|drawn| drawn.row.as_ref())
            else {
                continue;
            };
            let on = over == Some(index);
            let opacity = if on { tile.hover_opacity } else { tile.opacity };
            if let Err(err) = cross
                .visual()
                .SetIsVisible(on)
                .and_then(|()| back.set_color(tile.color, opacity))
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
