//! The Phone view (`docs/DESIGN.md#phone`): the linked phone as a [`Card`]. A
//! text or a notification opens in its place as a [`Sheet`], to be answered.
//! Phones are linked and unlinked in the settings app.
//!
//! Either is drawn only while the island is open.

use std::time::{SystemTime, UNIX_EPOCH};

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::notifications::{ago, since_1601};
use nutch_core::phone::{Command, PlayerAction};
use nutch_render::anim;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Page;
use super::phone_card::{self, Card, Front};
use super::sheet::{self, Grown, Hit, Row, SILENCE, Sheet};
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container};

pub const PHONE: char = '\u{E8EA}';
pub const CALL: char = '\u{E717}';
pub const PREVIOUS: char = '\u{E892}';
pub const PLAY: char = '\u{E768}';
pub const PAUSE: char = '\u{E769}';
pub const NEXT: char = '\u{E893}';
pub const MESSAGE: char = '\u{E8BD}';

/// The longest answer taken, in bytes.
const LONGEST: usize = 1000;

/// What a typed line answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum To {
    Notification(u32),
    Conversation(i64),
}

pub struct Phone {
    root: ContainerVisual,
    card: Option<Card>,
    grown: Option<Grown>,
    /// The answer being typed.
    entry: Option<(To, String)>,
    /// What stood last in the conversation, to scroll when it grows.
    last: Option<(i64, usize)>,
    height: f32,
    open: bool,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn item(key: impl Into<String>, icon: char, title: &str, caption: impl Into<String>) -> Row {
    Row::Item {
        key: key.into(),
        icon,
        title: title.to_owned(),
        caption: caption.into(),
        lit: false,
        buttons: Vec::new(),
    }
}

impl Phone {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let mut page = Self {
            root,
            card: None,
            grown: None,
            entry: None,
            last: None,
            height: size.min_height,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn field(&self, to: To, hint: &str) -> Row {
        let typed = self.entry.as_ref().filter(|(target, _)| *target == to);
        match typed {
            Some((_, text)) => Row::Field {
                // The end is what is being typed.
                shown: tail(text),
                hint: hint.to_owned(),
            },
            None => Row::Pills(vec![("reply".to_owned(), "Reply".to_owned())]),
        }
    }

    /// What is open to be read, if anything is.
    fn sheet(&self, ctx: &Ctx) -> Option<Sheet> {
        let phones = &ctx.store.phone;
        let reading = phones.reading.and_then(|number| phones.numbered(number));
        let (title, rows) = if let Some((_, n)) = reading {
            let mut rows = vec![item("", MESSAGE, &n.title, ago(since_1601(n.time), now()))];
            if !n.text.is_empty() {
                rows.push(Row::Words {
                    text: n.text.clone(),
                    own: false,
                });
            }
            let actions = n.actions.iter();
            let mut pills: Vec<_> = actions
                .map(|name| (format!("a:{name}"), name.clone()))
                .collect();
            pills.push(("dismiss".to_owned(), "Dismiss".to_owned()));
            rows.push(Row::Pills(pills));
            if n.reply.is_some() {
                rows.push(self.field(To::Notification(n.number), "Reply, then Enter"));
            }
            (n.app.clone(), rows)
        } else {
            let (thread, texts) = phones.conversation.as_ref()?;
            let mut rows: Vec<Row> = texts
                .iter()
                .map(|text| Row::Words {
                    text: words(&text.body, text.attachments),
                    own: text.sent,
                })
                .collect();
            rows.push(self.field(To::Conversation(*thread), "Text message, then Enter"));
            let people = texts.last().map(|text| phones.people(text));
            (people.unwrap_or_default(), rows)
        };
        Some(Sheet {
            view: true,
            back: true,
            icon: MESSAGE,
            title,
            switch: None,
            refresh: false,
            gear: false,
            rows,
        })
    }

    fn show_card(&mut self, ctx: &Ctx, front: Front) -> Result<()> {
        if let Some(card) = &mut self.card {
            return card.show(ctx, front);
        }
        // Back from a sheet, which goes at once.
        let back = self.grown.is_some();
        self.wipe()?;
        let card = Card::new(ctx, front)?;
        self.root.Children()?.InsertAtTop(&card.root)?;
        if back {
            let fade = ctx.tokens.motion.content.in_ms;
            anim::ease(&card.root, "Opacity", Some(0.0), 1.0, 0, fade)?;
        }
        self.card = Some(card);
        Ok(())
    }

    fn show_sheet(&mut self, ctx: &Ctx, sheet: &Sheet) -> Result<()> {
        if let Some(grown) = &mut self.grown {
            return grown.show(ctx, sheet);
        }
        self.wipe()?;
        let size = &ctx.tokens.size.expanded;
        let whole = (0.0, 0.0, ctx.px(size.width), ctx.px(self.height));
        let grown = Grown::new(ctx, whole, sheet)?;
        self.root.Children()?.InsertAtTop(&grown.root)?;
        self.grown = Some(grown);
        Ok(())
    }

    fn wipe(&mut self) -> Result<()> {
        self.card = None;
        self.grown = None;
        self.last = None;
        self.root.Children()?.RemoveAll()
    }

    /// Sends what was typed.
    fn submit(&mut self) -> Option<Action> {
        let (to, text) = self.entry.take()?;
        let text = text.trim().to_owned();
        if text.is_empty() {
            return Some(Action::Redraw);
        }
        Some(Action::Phone(match to {
            To::Notification(number) => Command::Reply { number, text },
            To::Conversation(_) => Command::SendText(text),
        }))
    }

    fn row(&mut self, ctx: &Ctx, key: &str, button: Option<char>) -> Option<Action> {
        let phones = &ctx.store.phone;
        let ask = |command| Some(Action::Phone(command));
        match (key, button) {
            ("call", Some(SILENCE)) => return ask(Command::Silence),
            ("player", Some(button)) => {
                return ask(Command::Player(match button {
                    PREVIOUS => PlayerAction::Previous,
                    NEXT => PlayerAction::Next,
                    _ => PlayerAction::PlayPause,
                }));
            }
            ("ring", _) => return ask(Command::Ring),
            ("clipboard", _) => return ask(Command::SendClipboard),
            ("files", _) => return ask(Command::PickFiles),
            ("hotspot", _) => return ask(Command::Hotspot),
            ("look", _) => return ask(Command::Seek),
            ("dismiss", _) => {
                self.entry = None;
                return ask(Command::Dismiss(phones.reading.into_iter().collect()));
            }
            ("reply", _) => {
                let to = match (phones.reading, &phones.conversation) {
                    (Some(number), _) => To::Notification(number),
                    (None, Some((thread, _))) => To::Conversation(*thread),
                    (None, None) => return None,
                };
                self.entry = Some((to, String::new()));
                return Some(Action::Redraw);
            }
            _ => {}
        }
        let (kind, rest) = key.split_once(':')?;
        match kind {
            "n" => ask(Command::Read(rest.parse().ok())),
            "t" => ask(Command::Conversation(rest.parse().ok())),
            "a" => ask(Command::Press {
                number: phones.reading?,
                name: rest.to_owned(),
            }),
            _ => None,
        }
    }
}

/// What a text says, or that it only has something attached.
pub fn words(body: &str, attachments: usize) -> String {
    match (body.trim(), attachments) {
        ("", 0) => String::new(),
        ("", 1) => "(attachment)".to_owned(),
        ("", n) => format!("({n} attachments)"),
        (body, _) => body.to_owned(),
    }
}

/// The end of a long line, which is where the typing is.
fn tail(text: &str) -> String {
    const SHOWN: usize = 48;
    let count = text.chars().count();
    if count <= SHOWN {
        return text.to_owned();
    }
    let end = text.chars().skip(count - SHOWN);
    std::iter::once('\u{2026}').chain(end).collect()
}

impl Page for Phone {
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
        // An answer to something that has gone has nowhere to go.
        let phones = &ctx.store.phone;
        let there = |to: &To| match to {
            To::Notification(number) => {
                phones.reading == Some(*number) && phones.numbered(*number).is_some()
            }
            To::Conversation(thread) => {
                phones.reading.is_none()
                    && phones.conversation.as_ref().map(|(open, _)| open) == Some(thread)
            }
        };
        self.entry = self.entry.take().filter(|(to, _)| there(to));
        let sheet = self.sheet(ctx);
        let front = match sheet {
            Some(_) => None,
            None => phone_card::front(ctx),
        };
        self.height = match (&sheet, &front) {
            (Some(sheet), _) => sheet::height(ctx, sheet),
            (None, Some(front)) => phone_card::height(ctx, front),
            (None, None) => ctx.tokens.size.expanded.min_height,
        };
        if !self.open {
            if self.card.is_some() || self.grown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        }
        match (sheet, front) {
            (Some(sheet), _) => self.show_sheet(ctx, &sheet)?,
            (None, Some(front)) => self.show_card(ctx, front)?,
            (None, None) => self.wipe()?,
        }
        let last = phones
            .conversation
            .as_ref()
            .filter(|_| phones.reading.is_none())
            .map(|(thread, texts)| (*thread, texts.len()));
        if last != self.last {
            self.last = last;
            if let (Some(_), Some(grown)) = (last, &mut self.grown) {
                grown.scroll_down(ctx)?;
            }
        }
        Ok(())
    }

    fn restyle(&mut self) {
        // Drawn again, in the new accent, by the update that follows.
        if let Err(err) = self.wipe() {
            log::warn!("phone: {err}");
        }
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        let hit = match (&self.card, &self.grown) {
            (Some(card), _) => card.hit(x, y),
            (None, Some(grown)) => grown.hit(ctx, x, y),
            (None, None) => None,
        };
        match hit? {
            Hit::Back => {
                self.entry = None;
                Some(Action::Phone(if ctx.store.phone.reading.is_some() {
                    Command::Read(None)
                } else {
                    Command::Conversation(None)
                }))
            }
            Hit::Gear => Some(Action::Settings("Phone")),
            Hit::Submit => self.submit(),
            Hit::Row(key) => self.row(ctx, &key, None),
            Hit::Button(key, button) => self.row(ctx, &key, Some(button)),
            Hit::Switch | Hit::Refresh | Hit::Cell(_) | Hit::Mute(_) => None,
        }
    }

    fn typing(&self) -> bool {
        self.entry.is_some()
    }

    fn key(&mut self, _ctx: &Ctx, key: char) -> Option<Action> {
        let (_, text) = self.entry.as_mut()?;
        match key {
            '\r' => return self.submit(),
            '\u{8}' => {
                text.pop();
            }
            '\u{1b}' => self.entry = None,
            key if !key.is_control() && text.len() + key.len_utf8() <= LONGEST => text.push(key),
            _ => return None,
        }
        Some(Action::Redraw)
    }

    fn wheel(&mut self, ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<Action> {
        if let Some(card) = self.card.as_mut().filter(|card| card.scrolls(x, y, delta)) {
            if let Err(err) = card.wheel(ctx, delta) {
                log::warn!("phone: {err}");
            }
            return Some(Action::Handled);
        }
        let grown = self.grown.as_mut().filter(|grown| grown.scrolls(delta))?;
        grown.wheel(ctx, delta);
        Some(Action::Handled)
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        match (&self.card, &self.grown) {
            (Some(card), _) => card.touch(ctx, x, y),
            (None, Some(grown)) => grown.touch(ctx, x, y),
            (None, None) => None,
        }
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        if let Some(grown) = &mut self.grown {
            grown.hover_at(at);
        }
        if let Some(Err(err)) = self.card.as_ref().map(|card| card.hover(at)) {
            log::warn!("phone: {err}");
        }
    }

    fn rest(&mut self) {
        self.entry = None;
    }

    fn tiles(&self) -> Vec<Visual> {
        self.card.as_ref().map_or_else(Vec::new, Card::tiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_end_of_a_long_line() {
        assert_eq!(tail("short"), "short");
        let long = "x".repeat(60) + "end";
        assert!(tail(&long).starts_with('\u{2026}') && tail(&long).ends_with("end"));
    }

    #[test]
    fn names_attachments_only_without_words() {
        assert_eq!(words("hi", 2), "hi");
        assert_eq!(words(" ", 1), "(attachment)");
        assert_eq!(words("", 2), "(2 attachments)");
    }
}
