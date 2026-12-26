//! The Inbox view: the notification center as cards grouped by app, newest
//! first, then the pending updates, under a header with Do not disturb and
//! "Clear all" and over a link to Windows' own. A click on a card brings the
//! app up, the cross or a middle click removes it, and the wheel scrolls what
//! does not fit.
//!
//! A notification center can hold dozens of entries, and the surfaces of their
//! text and pictures are memory Windows does not give back. So only what is in
//! view is ever drawn, and only while the island is open.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::notifications::{Inbox as Notes, Notification, ago, grouped};
use nutch_core::phone;
use nutch_core::store::Pixels;
use nutch_core::text::TypeToken;
use nutch_core::updates::{Package, Source};
use nutch_render::anim;
use nutch_render::draw::{Bitmap, Panel, v2};
use nutch_render::text::TextVisual;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use super::sheet::face;
use crate::ui::parts::glyph;
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, jump, place};

/// The title and the buttons over the list.
const HEADER: f32 = 36.0;
/// The link under it.
const FOOTER: f32 = 24.0;
/// An app's icon and name over its cards.
const GROUP: f32 = 28.0;
const GROUP_ICON: f32 = 22.0;
const CARD_PADDING: f32 = 12.0;
const CARD_GAP: f32 = 6.0;
/// `docs/DESIGN.md#components`: the app icon of a popup.
pub const ICON: f32 = 34.0;
/// A toast's own picture beside its text, and the one over it.
const AVATAR: f32 = 40.0;
const HERO: f32 = 176.0;
const BODY_LINES: u32 = 3;
const BUTTON: f32 = 32.0;
const PILL: f32 = 28.0;
/// One notch of the wheel moves this far.
const STEP: f32 = 64.0;
const WHEEL_DELTA: f32 = 120.0;

const CLOSE: char = '\u{E711}';
const BELL: char = '\u{EA8F}';
const QUIET: char = '\u{E7ED}';
const DOWNLOAD: char = '\u{E896}';

/// The pending updates of each source that has some.
type Pending = Vec<(Source, Vec<Package>)>;

/// One line of the list.
enum Entry {
    /// An app's name with its icon, or "Updates".
    Name(String, Option<std::sync::Arc<Pixels>>),
    Note(Box<Notification>),
    Updates(Source, Vec<Package>),
}

/// What an entry looks like while it is in view.
struct Drawn {
    root: ContainerVisual,
    /// A card's tile, and what changes places under the pointer.
    card: Option<(Panel, Option<(TextVisual, TextVisual)>)>,
    /// The picture on the card's button.
    button: Option<Visual>,
}

struct Slot {
    /// Where it is on the list, before scrolling.
    top: f32,
    height: f32,
    entry: Entry,
    drawn: Option<Drawn>,
}

/// The sizes of a card, in pixels.
struct Sizes {
    /// The left edge and width of a card on the page.
    left: f32,
    width: f32,
    padding: f32,
}

fn sizes(ctx: &Ctx) -> Sizes {
    let t = &ctx.tokens;
    let left = ctx.px(t.island.padding);
    Sizes {
        left,
        width: ctx.px(t.size.expanded.width) - 2.0 * left,
        padding: ctx.px(CARD_PADDING),
    }
}

/// How much of a card's width its text has.
fn text_width(ctx: &Ctx, avatar: bool) -> f32 {
    let size = sizes(ctx);
    let beside = if avatar {
        ctx.px(AVATAR) + size.padding
    } else {
        0.0
    };
    size.width - 2.0 * size.padding - beside
}

fn line_height(ctx: &Ctx, token: TypeToken) -> f32 {
    ctx.paragraph_height("Ag", token, ctx.px(100.0), 1)
}

fn card_height(ctx: &Ctx, notification: &Notification) -> f32 {
    let size = sizes(ctx);
    let avatar = notification.avatar.is_some();
    let body = if notification.body.is_empty() {
        0.0
    } else {
        ctx.paragraph_height(
            &notification.body,
            TypeToken::Body,
            text_width(ctx, avatar),
            BODY_LINES,
        )
    };
    let mut text = line_height(ctx, TypeToken::Body) + body;
    if avatar {
        text = text.max(ctx.px(AVATAR));
    }
    let hero = if notification.hero.is_some() {
        ctx.px(HERO) + size.padding
    } else {
        0.0
    };
    2.0 * size.padding + hero + text
}

/// The names and cards of what there is, with their places.
fn lay_out(ctx: &Ctx, notes: Option<&Notes>, pending: &Pending) -> (Vec<Slot>, f32) {
    let mut slots = Vec::new();
    let mut top = 0.0;
    let gap = ctx.px(CARD_GAP);
    let mut add = |entry: Entry, height: f32, after: f32| {
        slots.push(Slot {
            top,
            height,
            entry,
            drawn: None,
        });
        top += height + after;
    };
    for group in grouped(notes.map_or(&[][..], Notes::list)) {
        let icon = group.items.first().and_then(|n| n.icon.clone());
        add(
            Entry::Name(group.app_name.to_owned(), icon),
            ctx.px(GROUP),
            0.0,
        );
        for notification in group.items {
            let height = card_height(ctx, notification);
            add(Entry::Note(Box::new(notification.clone())), height, gap);
        }
    }
    if !pending.is_empty() {
        add(Entry::Name("Updates".to_owned(), None), ctx.px(GROUP), 0.0);
        let height = 2.0 * ctx.px(CARD_PADDING)
            + line_height(ctx, TypeToken::Body)
            + line_height(ctx, TypeToken::Caption);
        for (source, packages) in pending {
            add(Entry::Updates(*source, packages.clone()), height, gap);
        }
    }
    (slots, top)
}

/// Do not disturb as laid out: whether it is on, and whether it keeps popups.
type DndState = (bool, bool);

pub struct Inbox {
    root: ContainerVisual,
    /// Clips the list; the list moves under it.
    window: ContainerVisual,
    list: ContainerVisual,
    /// The header and the footer, which do not scroll.
    fixed: ContainerVisual,
    slots: Vec<Slot>,
    /// The view of the list: top and height, on the page.
    view: (f32, f32),
    content: f32,
    scroll: f32,
    /// What was laid out, and whether Do not disturb was on (and kept popups).
    shown: Option<(Option<Notes>, Pending, Option<DndState>)>,
    /// The "Clear all" button and the bell: left and width.
    clear: Option<(f32, f32)>,
    bell: Option<(f32, f32)>,
    /// What the two are drawn with, by their left edge.
    faces: Vec<(f32, Vec<Visual>)>,
    /// The words of the link at the bottom.
    link: Option<Visual>,
    /// The words in place of an empty list.
    words: Option<Visual>,
    height: f32,
    /// The island is open; while it is not, nothing is kept drawn.
    open: bool,
}

impl Inbox {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let (width, height) = (ctx.px(size.width), ctx.px(size.max_height));
        let root = container(ctx.compositor, width, height)?;
        let fixed = container(ctx.compositor, width, height)?;
        let window = container(ctx.compositor, width, height)?;
        let list = container(ctx.compositor, width, height)?;
        window.SetClip(&ctx.compositor.CreateInsetClip()?)?;
        window.Children()?.InsertAtTop(&list)?;
        root.Children()?.InsertAtTop(&window)?;
        root.Children()?.InsertAtTop(&fixed)?;
        let mut page = Self {
            root,
            window,
            list,
            fixed,
            slots: Vec::new(),
            view: (0.0, 0.0),
            content: 0.0,
            scroll: 0.0,
            shown: None,
            clear: None,
            bell: None,
            faces: Vec::new(),
            link: None,
            words: None,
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

    /// Draws what lies between the two places of the list, and a little to each
    /// side; takes away the rest.
    fn draw_between(&mut self, ctx: &Ctx, from: f32, to: f32) -> Result<()> {
        let margin = ctx.px(STEP);
        let list = self.list.Children()?;
        for slot in &mut self.slots {
            let wanted = slot.top + slot.height > from - margin && slot.top < to + margin;
            if wanted && slot.drawn.is_none() {
                let drawn = draw(ctx, &slot.entry, slot.height)?;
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
            jump(&self.list, "Offset.Y", 0.0, -self.scroll)
        }
    }

    /// Takes everything drawn off the page.
    fn wipe(&mut self) -> Result<()> {
        self.list.Children()?.RemoveAll()?;
        self.fixed.Children()?.RemoveAll()?;
        self.slots.clear();
        self.clear = None;
        self.bell = None;
        self.faces.clear();
        self.link = None;
        self.words = None;
        self.shown = None;
        Ok(())
    }

    /// The title, "Clear all" and the bell, and the link at the bottom.
    fn frame(&mut self, ctx: &Ctx, notes: Option<&Notes>) -> Result<()> {
        let t = &ctx.tokens;
        let size = sizes(ctx);
        let (top, header) = (size.left, ctx.px(HEADER));
        let children = self.fixed.Children()?;
        let title = ctx.label("Notifications", TypeToken::Title, ctx.primary(), None)?;
        place(
            title.visual(),
            size.left + ctx.px(t.space[0]),
            top + (header - title.size().1) / 2.0,
        )?;
        children.InsertAtTop(title.visual())?;

        let button = |left: f32, width: f32, tall: f32, lit: bool| -> Result<Panel> {
            let (color, opacity) = if lit {
                (ctx.accent, 1.0)
            } else {
                (t.color.tile.color, t.color.tile.hover_opacity)
            };
            let back = Panel::new(
                ctx.compositor,
                width,
                tall,
                ctx.px(t.radius.control),
                color,
                opacity,
            )?;
            if lit {
                back.fill_with(&ctx.accents.solid)?;
            }
            place(&back.visual, left, top + ((header - tall) / 2.0).round())?;
            children.InsertAtTop(&back.visual)?;
            Ok(back)
        };
        let mut end = size.left + size.width;
        if notes.is_some_and(|notes| !notes.list().is_empty()) {
            let label = ctx.label("Clear all", TypeToken::Compact, ctx.primary(), None)?;
            let width = label.size().0 + 2.0 * ctx.px(t.space[2]);
            end -= width;
            let back = button(end, width, ctx.px(PILL), false)?;
            place(
                label.visual(),
                end + (width - label.size().0) / 2.0,
                top + (header - label.size().1) / 2.0,
            )?;
            children.InsertAtTop(label.visual())?;
            self.clear = Some((end, width));
            self.faces.push((end, face(Some(&back), &[&label])));
            end -= ctx.px(t.space[1]);
        }
        if let Some(quiet) = ctx.store.dnd {
            let width = ctx.px(BUTTON);
            end -= width;
            let back = button(end, width, ctx.px(PILL), quiet)?;
            let icon = glyph(
                ctx,
                if quiet && !ctx.store.dnd_popups {
                    QUIET
                } else {
                    BELL
                },
                TypeToken::IconMediaControls,
                if quiet {
                    ctx.over_accent()
                } else {
                    ctx.primary()
                },
            )?;
            let (w, h) = icon.size();
            place(
                icon.visual(),
                end + (width - w) / 2.0,
                top + (header - h) / 2.0,
            )?;
            children.InsertAtTop(icon.visual())?;
            self.bell = Some((end, width));
            self.faces.push((end, face(Some(&back), &[&icon])));
        }

        let link = ctx.label(
            "Open Notification Center",
            TypeToken::Caption,
            ctx.accent_ink(),
            None,
        )?;
        let (footer_top, footer) = self.footer(ctx);
        place(
            link.visual(),
            size.left + ctx.px(t.space[0]),
            footer_top + (footer - link.size().1) / 2.0,
        )?;
        children.InsertAtTop(link.visual())?;
        self.link = link.visual().cast().ok();
        Ok(())
    }

    /// Where the link's line is.
    fn footer(&self, ctx: &Ctx) -> (f32, f32) {
        let t = &ctx.tokens;
        let height = ctx.px(FOOTER);
        let below = ctx.px(t.island.gap) + ctx.px(t.indicator.dot) + ctx.px(t.space[1]);
        (ctx.px(self.height) - below - height, height)
    }

    fn build(&mut self, ctx: &Ctx, notes: Option<&Notes>, pending: &Pending) -> Result<()> {
        self.wipe()?;
        let (slots, content) = lay_out(ctx, notes, pending);
        self.slots = slots;
        self.content = content;
        self.frame(ctx, notes)?;

        let t = &ctx.tokens;
        let top = ctx.px(t.island.padding) + ctx.px(HEADER) + ctx.px(t.space[0]);
        let shown = self.footer(ctx).0 - top - ctx.px(t.space[0]);
        self.view = (top, shown);
        place(&self.window, 0.0, top)?;
        self.window
            .SetSize(v2(ctx.px(t.size.expanded.width), shown))?;

        if self.slots.is_empty() {
            let (words, icon) = match notes {
                Some(Notes::Denied) => ("No access to notifications. Click to allow it.", QUIET),
                Some(Notes::Unpackaged) => ("Notifications are off. Click to allow them.", QUIET),
                _ => ("No notifications", BELL),
            };
            let picture = glyph(ctx, icon, TypeToken::IconToggle, ctx.secondary())?;
            let text = ctx.label(words, TypeToken::Caption, ctx.secondary(), None)?;
            let width = ctx.px(t.size.expanded.width);
            let side = picture.size().0;
            let y = top + ((shown - side - text.size().1) / 2.0).round();
            place(picture.visual(), (width - side) / 2.0, y)?;
            place(
                text.visual(),
                (width - text.size().0) / 2.0,
                y + side + ctx.px(t.space[1]),
            )?;
            self.fixed.Children()?.InsertAtTop(picture.visual())?;
            self.fixed.Children()?.InsertAtTop(text.visual())?;
            self.words = text.visual().cast().ok();
        }
        let scroll = self.scroll;
        self.scroll_to(ctx, scroll, false)
    }

    /// What a click does while Nutch cannot read the notifications: opens the
    /// way to allow it.
    fn allow(&self) -> Option<Action> {
        match self.shown.as_ref()?.0.as_ref()? {
            Notes::Denied => Some(Action::Open("ms-settings:privacy-notifications".to_owned())),
            Notes::Unpackaged => Some(Action::AllowNotifications),
            _ => None,
        }
    }

    /// The entry at a point of the page, and how far down it the point is.
    fn at(&self, y: f32) -> Option<(usize, f32)> {
        let (top, height) = self.view;
        if y < top || y >= top + height {
            return None;
        }
        let y = y - top + self.scroll;
        self.slots
            .iter()
            .position(|slot| y >= slot.top && y < slot.top + slot.height)
            .map(|index| (index, y - self.slots[index].top))
    }
}

/// Whether `x` is on the button at the right of a card.
fn on_button(ctx: &Ctx, x: f32) -> bool {
    let size = sizes(ctx);
    x >= size.left + size.width - ctx.px(BUTTON) - size.padding
}

/// Whether `down` pixels from a card's top is about its title's line.
fn on_title(ctx: &Ctx, notification: &Notification, down: f32) -> bool {
    let padding = ctx.px(CARD_PADDING);
    let above = if notification.hero.is_some() {
        ctx.px(HERO) + padding
    } else {
        0.0
    };
    let top = padding + above;
    down >= top - padding && down < top + line_height(ctx, TypeToken::Body) + padding
}

/// A picture of a toast, or nothing if it cannot be read.
fn picture(ctx: &Ctx, path: &Path, width: f32, height: f32, radius: f32) -> Option<Result<Bitmap>> {
    let pixels = nutch_providers::image::cover(path, width as u32, height as u32)
        .inspect_err(|err| log::debug!("notification picture: {err}"))
        .ok()?;
    Some(Bitmap::new(
        ctx.graphics,
        ctx.compositor,
        &pixels,
        width,
        height,
        radius,
    ))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// An entry, from the top left corner of its own container.
fn draw(ctx: &Ctx, entry: &Entry, height: f32) -> Result<Drawn> {
    let t = &ctx.tokens;
    let size = sizes(ctx);
    let root = container(ctx.compositor, size.width + 2.0 * size.left, height)?;
    let children = root.Children()?;
    let inner = size.left + size.padding;

    if let Entry::Name(name, icon) = entry {
        let mut x = size.left + ctx.px(t.space[0]);
        if let Some(pixels) = icon {
            let side = ctx.px(GROUP_ICON);
            let bitmap = Bitmap::new(ctx.graphics, ctx.compositor, pixels, side, side, 0.0)?;
            place(&bitmap.visual, x, (height - side) / 2.0)?;
            children.InsertAtTop(&bitmap.visual)?;
            x += side + ctx.px(t.space[1]);
        }
        let label = ctx.label(name, TypeToken::Body, ctx.secondary(), None)?;
        place(label.visual(), x, (height - label.size().1) / 2.0)?;
        children.InsertAtTop(label.visual())?;
        return Ok(Drawn {
            root,
            card: None,
            button: None,
        });
    }

    let back = Panel::surface(
        ctx.compositor,
        size.width,
        height,
        ctx.px(t.radius.island_max - t.island.padding),
        t.color.tile.color,
        t.color.tile.opacity,
    )?;
    place(&back.visual, size.left, 0.0)?;
    children.InsertAtTop(&back.visual)?;
    let button = ctx.px(BUTTON);
    let end = size.left + size.width - size.padding;

    let (swap, button) = match entry {
        Entry::Name(..) => (None, None),
        Entry::Note(notification) => {
            let mut top = size.padding;
            if let Some(path) = &notification.hero {
                let (width, tall) = (size.width - 2.0 * size.padding, ctx.px(HERO));
                if let Some(bitmap) = picture(ctx, path, width, tall, ctx.px(t.radius.control)) {
                    let bitmap = bitmap?;
                    place(&bitmap.visual, inner, top)?;
                    children.InsertAtTop(&bitmap.visual)?;
                }
                top += tall + size.padding;
            }
            let mut x = inner;
            if let Some(path) = &notification.avatar {
                let side = ctx.px(AVATAR);
                let radius = if notification.round {
                    side / 2.0
                } else {
                    ctx.px(t.radius.control)
                };
                if let Some(bitmap) = picture(ctx, path, side, side, radius) {
                    let bitmap = bitmap?;
                    place(&bitmap.visual, inner, top)?;
                    children.InsertAtTop(&bitmap.visual)?;
                }
                x += side + size.padding;
            }
            let room = text_width(ctx, notification.avatar.is_some());
            let when = ctx.label(
                &ago(notification.created, now()),
                TypeToken::Caption,
                ctx.secondary(),
                None,
            )?;
            let title = ctx.paragraph(
                &notification.title,
                TypeToken::Body,
                ctx.primary(),
                room - button,
                1,
            )?;
            place(title.visual(), x, top)?;
            children.InsertAtTop(title.visual())?;
            let line = title.size().1;
            place(
                when.visual(),
                end - when.size().0,
                top + (line - when.size().1) / 2.0,
            )?;
            children.InsertAtTop(when.visual())?;
            let cross = glyph(ctx, CLOSE, TypeToken::Icon, ctx.primary())?;
            place(
                cross.visual(),
                end - cross.size().0,
                top + (line - cross.size().1) / 2.0,
            )?;
            cross.visual().SetIsVisible(false)?;
            children.InsertAtTop(cross.visual())?;
            if !notification.body.is_empty() {
                let body = ctx.paragraph(
                    &notification.body,
                    TypeToken::Body,
                    ctx.secondary(),
                    room,
                    BODY_LINES,
                )?;
                place(body.visual(), x, top + line)?;
                children.InsertAtTop(body.visual())?;
            }
            let button = cross.visual().cast().ok();
            (Some((when, cross)), button)
        }
        Entry::Updates(source, packages) => {
            let room = text_width(ctx, false) - button - size.padding;
            let title = ctx.paragraph(
                &match (source, packages.first()) {
                    (Source::Nutch, Some(one)) => format!("Nutch {}", one.version),
                    _ => format!("{} \u{b7} {}", source.name(), packages.len()),
                },
                TypeToken::Body,
                ctx.primary(),
                room,
                1,
            )?;
            place(title.visual(), inner, size.padding)?;
            children.InsertAtTop(title.visual())?;
            let names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
            let names = ctx.paragraph(
                &names.join(", "),
                TypeToken::Caption,
                ctx.secondary(),
                room,
                1,
            )?;
            place(names.visual(), inner, size.padding + title.size().1)?;
            children.InsertAtTop(names.visual())?;
            let icon = glyph(ctx, DOWNLOAD, TypeToken::IconToggle, ctx.primary())?;
            let (w, h) = icon.size();
            place(icon.visual(), end - w, (height - h) / 2.0)?;
            children.InsertAtTop(icon.visual())?;
            (None, icon.visual().cast().ok())
        }
    };
    Ok(Drawn {
        root,
        card: Some((back, swap)),
        button,
    })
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
        // Closed, nothing is laid out or drawn; the island opens to the full
        // height only if there is something to show.
        let pending: Pending = ctx
            .store
            .updates
            .iter()
            .filter(|(_, packages)| !packages.is_empty())
            .map(|(source, packages)| (*source, packages.clone()))
            .collect();
        let notes = ctx.store.notifications.as_ref();
        let t = &ctx.tokens;
        let anything = !pending.is_empty() || notes.is_some_and(|n| !n.list().is_empty());
        self.height = if anything {
            t.size.expanded.max_height
        } else {
            t.size.expanded.min_height
        };
        if !self.open {
            if self.shown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        }
        let wanted = (
            notes.cloned(),
            pending,
            ctx.store.dnd.map(|on| (on, ctx.store.dnd_popups)),
        );
        if self.shown.as_ref() != Some(&wanted) {
            self.build(ctx, wanted.0.as_ref(), &wanted.1)?;
            self.shown = Some(wanted);
        }
        Ok(())
    }

    fn restyle(&mut self) {
        // The link under the list is in the accent.
        if let Err(err) = self.wipe() {
            log::warn!("inbox: {err}");
        }
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        let left = button == Button::Left;
        let size = sizes(ctx);
        let on = |place: Option<(f32, f32)>| {
            place.is_some_and(|(from, width)| x >= from && x < from + width)
        };
        if y < size.left + ctx.px(HEADER) {
            if left && on(self.clear) {
                let all = self.shown.as_ref()?.0.as_ref()?.list();
                return Some(Action::Dismiss(all.iter().map(|n| n.id).collect()));
            }
            if on(self.bell) {
                return match button {
                    Button::Left => Some(Action::ToggleDnd),
                    Button::Right => Some(Action::ToggleDndPopups),
                    Button::Middle => None,
                };
            }
            return None;
        }
        let (footer_top, footer) = self.footer(ctx);
        if y >= footer_top && y < footer_top + footer {
            return left.then(|| Action::Open("ms-actioncenter:".to_owned()));
        }
        if self.slots.is_empty() {
            return left.then(|| self.allow()).flatten();
        }
        let (index, down) = self.at(y)?;
        match &self.slots[index].entry {
            Entry::Note(notification) => match button {
                Button::Middle => Some(Action::Dismiss(vec![notification.id])),
                // The cross is at the right of the title's line.
                Button::Left if on_button(ctx, x) && on_title(ctx, notification, down) => {
                    Some(Action::Dismiss(vec![notification.id]))
                }
                Button::Left if phone::is_phone_app(&notification.app) => {
                    let open = phone::Command::Read(Some(notification.id));
                    Some(Action::Phone(open))
                }
                Button::Left => (!notification.app.is_empty())
                    .then(|| Action::OpenApp(notification.app.clone())),
                Button::Right => None,
            },
            Entry::Updates(source, _) => {
                (left && on_button(ctx, x)).then_some(Action::UpdateAll(*source))
            }
            Entry::Name(..) => {
                if !left {
                    return None;
                }
                self.allow()
            }
        }
    }

    /// Scrolls while there is somewhere to scroll to; at the ends the wheel
    /// changes view again.
    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        let (size, t) = (sizes(ctx), &ctx.tokens);
        let header = ctx.px(HEADER);
        if y < size.left + header {
            let (left, width) = [self.clear, self.bell]
                .into_iter()
                .flatten()
                .find(|(left, width)| x >= *left && x < left + width)?;
            let tall = ctx.px(PILL);
            let top = size.left + ((header - tall) / 2.0).round();
            let spot = Spot::new((left, top, width, tall), ctx.px(t.radius.control));
            let (_, visuals) = self.faces.iter().find(|(at, _)| *at == left)?;
            let visuals = visuals.iter();
            return Some(visuals.fold(spot, |spot, visual| spot.with(visual, (0.0, 0.0))));
        }
        let (footer_top, footer) = self.footer(ctx);
        if y >= footer_top && y < footer_top + footer {
            let link = self.link.as_ref()?;
            let (at, words) = (link.Offset().ok()?, link.Size().ok()?);
            let reach = ctx.px(t.space[1]);
            let rect = (at.X - reach, footer_top, words.X + 2.0 * reach, footer);
            return Some(Spot::new(rect, footer / 2.0).with(link, (0.0, 0.0)));
        }
        if self.slots.is_empty() {
            self.allow()?;
            let words = self.words.as_ref()?;
            let (at, size) = (words.Offset().ok()?, words.Size().ok()?);
            let (reach, tall) = (ctx.px(t.space[1]), ctx.px(PILL));
            let rect = (
                at.X - reach,
                at.Y + (size.Y - tall) / 2.0,
                size.X + 2.0 * reach,
                tall,
            );
            return Some(Spot::new(rect, tall / 2.0).with(words, (0.0, 0.0)));
        }
        let (index, down) = self.at(y)?;
        let slot = &self.slots[index];
        let drawn = slot.drawn.as_ref()?;
        let list = self.view.0 - self.scroll;
        let on_button = on_button(ctx, x)
            && match &slot.entry {
                Entry::Note(notification) => on_title(ctx, notification, down),
                _ => true,
            };
        if on_button && let Some(button) = &drawn.button {
            let (at, face) = (button.Offset().ok()?, button.Size().ok()?);
            let side = ctx.px(PILL);
            let rect = (
                at.X + (face.X - side) / 2.0,
                list + slot.top + at.Y + (face.Y - side) / 2.0,
                side,
                side,
            );
            return Spot::new(rect, side / 2.0)
                .with(button, (0.0, list + slot.top))
                .within(self.view.0, self.view.1);
        }
        // Only the button of an update takes a click.
        if matches!(slot.entry, Entry::Updates(..)) {
            return None;
        }
        let tall = drawn.card.as_ref()?.0.visual.Size().ok()?.Y;
        let rect = (size.left, list + slot.top, size.width, tall);
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        Spot::new(rect, radius)
            .with(&drawn.root, (0.0, list))
            .within(self.view.0, self.view.1)
    }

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
        let over = at.and_then(|(_, y)| self.at(y)).map(|(index, _)| index);
        let tile = &nutch_core::tokens::get().color.tile;
        for (index, slot) in self.slots.iter().enumerate() {
            let Some((back, swap)) = slot.drawn.as_ref().and_then(|drawn| drawn.card.as_ref())
            else {
                continue;
            };
            let on = over == Some(index);
            let opacity = if on { tile.hover_opacity } else { tile.opacity };
            let mut result = back.set_color(tile.color, opacity);
            // The time makes way for the cross.
            if let Some((when, cross)) = swap {
                result = result
                    .and_then(|()| when.visual().SetIsVisible(!on))
                    .and_then(|()| cross.visual().SetIsVisible(on));
            }
            if let Err(err) = result {
                log::warn!("inbox: {err}");
            }
        }
    }

    fn rest(&mut self) {
        if self.scroll != 0.0 {
            self.scroll = 0.0;
            if let Err(err) = jump(&self.list, "Offset.Y", 0.0, 0.0) {
                log::warn!("inbox: {err}");
            }
        }
        self.hover(None);
    }

    fn tiles(&self) -> Vec<Visual> {
        Vec::new()
    }
}
