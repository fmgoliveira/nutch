//! The Phone view (`docs/DESIGN.md#phone`): the linked phone with its battery
//! and signal, what can be done with it, what it plays and the last texts. A
//! text or a notification opens over it, to be answered. While a phone is
//! being paired it shows how, and the code to compare.
//!
//! All of it is one [`Sheet`], drawn only while the island is open.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nutch_core::action::Action;
use nutch_core::controls::confirmed;
use nutch_core::hit::Button;
use nutch_core::notifications::{ago, since_1601};
use nutch_core::phone::{Battery, CallState, Command, Phone as Linked, Phones, PlayerAction};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Page;
use super::sheet::{self, Grown, Hit, NO, PAIR, REMOVE, Row, SILENCE, Sheet, Tool, YES};
use crate::ui::{Ctx, container};

const PHONE: char = '\u{E8EA}';
const CALL: char = '\u{E717}';
const RING: char = '\u{EA8F}';
const PASTE: char = '\u{E77F}';
const FILES: char = '\u{E8E5}';
const HOTSPOT: char = '\u{E704}';
const MUSIC: char = '\u{E8D6}';
const PREVIOUS: char = '\u{E892}';
const PLAY: char = '\u{E768}';
const PAUSE: char = '\u{E769}';
const NEXT: char = '\u{E893}';
const MESSAGE: char = '\u{E8BD}';
const LOCK: char = '\u{E72E}';
const UP: char = '\u{E898}';
const DOWN: char = '\u{E896}';

/// How many conversations the view lists.
const TEXTS: usize = 5;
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
    grown: Option<Grown>,
    /// The answer being typed.
    entry: Option<(To, String)>,
    /// The phone whose removal waits for a second click.
    armed: Option<(String, Instant)>,
    /// What stood last in the conversation, to scroll when it grows.
    last: Option<(i64, usize)>,
    height: f32,
    open: bool,
}

fn now() -> u64 {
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

/// `82% · Charging`.
fn battery(battery: Battery) -> String {
    let percent = format!("{}%", battery.percent);
    if battery.charging {
        format!("{percent} \u{b7} Charging")
    } else {
        percent
    }
}

fn status(phone: &Linked) -> String {
    let level = phone.battery.map(battery);
    if !phone.connected {
        return match level {
            Some(level) => format!("Out of reach \u{b7} {level} when last seen"),
            None => "Out of reach".to_owned(),
        };
    }
    let signal = phone
        .signal
        .as_ref()
        .map(|signal| format!("{} {}/4", signal.network, signal.bars));
    let known: Vec<String> = level.into_iter().chain(signal).collect();
    if known.is_empty() {
        "Connected".to_owned()
    } else {
        known.join(" \u{b7} ")
    }
}

fn pairing(phones: &Phones) -> Vec<Row> {
    if let Some(prompt) = &phones.prompt {
        let caption = if prompt.asked {
            format!("Does {} show this code?", prompt.name)
        } else {
            format!("Accept on {} if it shows this code", prompt.name)
        };
        return vec![Row::Item {
            key: "prompt".to_owned(),
            icon: LOCK,
            title: prompt.code.clone(),
            caption,
            lit: true,
            buttons: if prompt.asked {
                vec![YES, NO]
            } else {
                vec![NO]
            },
        }];
    }
    let mut rows = Vec::new();
    if let Some(why) = &phones.failed {
        rows.push(Row::Note(format!("{why}. Try again.")));
    }
    for (id, name) in &phones.nearby {
        rows.push(Row::Item {
            key: format!("x:{id}"),
            icon: PHONE,
            title: name.clone(),
            caption: "Click to pair".to_owned(),
            lit: false,
            buttons: vec![PAIR],
        });
    }
    if phones.nearby.is_empty() {
        for step in [
            "1. Install KDE Connect on the phone and open it",
            "2. Put the phone on the same network as this PC",
            "3. If Windows asks, allow Nutch on private networks",
            "Looking for phones\u{2026}",
        ] {
            rows.push(Row::Note(step.to_owned()));
        }
    }
    rows.push(Row::Pills(vec![("stop".to_owned(), "Cancel".to_owned())]));
    rows
}

impl Phone {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let mut page = Self {
            root,
            grown: None,
            entry: None,
            armed: None,
            last: None,
            height: size.min_height,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn is_armed(&self, id: &str) -> bool {
        self.armed.as_ref().is_some_and(|(armed, since)| {
            armed == id && confirmed(Some(0), since.elapsed().as_millis() as u64)
        })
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

    fn sheet(&self, ctx: &Ctx) -> Sheet {
        let phones = &ctx.store.phone;
        let reading = phones.reading.and_then(|number| phones.numbered(number));
        let mut back = true;
        let (icon, title, rows) = if let Some((_, n)) = reading {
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
            (MESSAGE, n.app.clone(), rows)
        } else if let Some((thread, texts)) = &phones.conversation {
            let mut rows: Vec<Row> = texts
                .iter()
                .map(|text| Row::Words {
                    text: words(&text.body, text.attachments),
                    own: text.sent,
                })
                .collect();
            rows.push(self.field(To::Conversation(*thread), "Text message, then Enter"));
            let people = texts.last().map(|text| phones.people(text));
            (MESSAGE, people.unwrap_or_default(), rows)
        } else {
            back = false;
            let rows = if phones.pairing {
                pairing(phones)
            } else {
                self.overview(ctx)
            };
            let title = if phones.pairing {
                "Link a phone"
            } else {
                "Phone"
            };
            (PHONE, title.to_owned(), rows)
        };
        Sheet {
            view: true,
            back,
            icon,
            title,
            switch: None,
            refresh: false,
            gear: !back,
            rows,
        }
    }

    fn overview(&self, ctx: &Ctx) -> Vec<Row> {
        let phones = &ctx.store.phone;
        let settings = &ctx.config.widgets.phone;
        let mut rows = Vec::new();
        let Some(phone) = phones.shown() else {
            return rows;
        };
        rows.push(self.device(phone, true));
        if phone.connected {
            let mut tools = vec![Tool {
                key: "ring",
                icon: RING,
                label: "Ring",
            }];
            if settings.clipboard {
                tools.push(Tool {
                    key: "clipboard",
                    icon: PASTE,
                    label: "Send clipboard",
                });
            }
            if settings.files {
                tools.push(Tool {
                    key: "files",
                    icon: FILES,
                    label: "Send files",
                });
            }
            tools.push(Tool {
                key: "hotspot",
                icon: HOTSPOT,
                label: "Join hotspot",
            });
            rows.push(Row::Tools(tools));
        } else {
            // On its own hotspot the phone is out of reach until joined.
            rows.push(Row::Tools(vec![
                Tool {
                    key: "look",
                    icon: PHONE,
                    label: "Look again",
                },
                Tool {
                    key: "hotspot",
                    icon: HOTSPOT,
                    label: "Join hotspot",
                },
            ]));
        }
        if let Some(call) = &phone.call {
            let ringing = call.state == CallState::Ringing;
            rows.push(Row::Item {
                key: "call".to_owned(),
                icon: CALL,
                title: call.who.clone(),
                caption: if ringing { "Calling" } else { "On the phone" }.to_owned(),
                lit: ringing,
                buttons: if ringing { vec![SILENCE] } else { Vec::new() },
            });
        }
        for transfer in &phones.transfers {
            let icon = if transfer.sending { UP } else { DOWN };
            let way = if transfer.sending {
                "Sending"
            } else {
                "Receiving"
            };
            let caption = match transfer.percent {
                Some(percent) => format!("{way} \u{b7} {percent}%"),
                None => way.to_owned(),
            };
            rows.push(item(
                format!("f:{}", transfer.id),
                icon,
                &transfer.name,
                caption,
            ));
        }
        if let Some(player) = &phone.player
            && !(player.title.is_empty() && player.artist.is_empty())
        {
            let mut buttons = Vec::new();
            if player.can_previous {
                buttons.push(PREVIOUS);
            }
            buttons.push(if player.playing { PAUSE } else { PLAY });
            if player.can_next {
                buttons.push(NEXT);
            }
            rows.push(Row::Item {
                key: "player".to_owned(),
                icon: MUSIC,
                title: player.title.clone(),
                caption: if player.artist.is_empty() {
                    player.name.clone()
                } else {
                    player.artist.clone()
                },
                lit: false,
                buttons,
            });
        }
        let mut texts: Vec<_> = phone.texts.values().collect();
        texts.sort_by_key(|text| std::cmp::Reverse(text.time));
        if !texts.is_empty() {
            rows.push(Row::Section("Texts".to_owned()));
        }
        for text in texts.into_iter().take(TEXTS) {
            let when = ago(since_1601(text.time), now());
            let body = nutch_core::notifications::flat(&words(&text.body, text.attachments));
            let body = if text.sent {
                format!("{when} \u{b7} You: {body}")
            } else {
                format!("{when} \u{b7} {body}")
            };
            let key = format!("t:{}", text.thread);
            rows.push(item(key, MESSAGE, &phones.people(text), body));
        }
        let others = phones.phones.iter().filter(|other| other.id != phone.id);
        let others: Vec<Row> = others.map(|other| self.device(other, false)).collect();
        if !others.is_empty() {
            rows.push(Row::Section("Other phones".to_owned()));
            rows.extend(others);
        }
        rows.push(Row::Pills(vec![(
            "pair".to_owned(),
            "Link another phone".to_owned(),
        )]));
        rows
    }

    fn device(&self, phone: &Linked, shown: bool) -> Row {
        Row::Item {
            key: format!("p:{}", phone.id),
            icon: PHONE,
            title: phone.name.clone(),
            caption: if self.is_armed(&phone.id) {
                "Click the bin again to unlink it".to_owned()
            } else {
                status(phone)
            },
            lit: shown && phone.connected,
            buttons: vec![REMOVE],
        }
    }

    fn wipe(&mut self) -> Result<()> {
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
            ("prompt", Some(YES)) => return ask(Command::Answer(true)),
            ("prompt", Some(NO)) => return ask(Command::Answer(false)),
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
            ("pair", _) => return ask(Command::Pairing(true)),
            ("stop", _) => return ask(Command::Pairing(false)),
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
        match (kind, button) {
            ("x", _) => ask(Command::Pair(rest.to_owned())),
            ("t", _) => ask(Command::Conversation(rest.parse().ok())),
            ("a", _) => ask(Command::Press {
                number: phones.reading?,
                name: rest.to_owned(),
            }),
            ("p", Some(REMOVE)) => {
                if self.is_armed(rest) {
                    self.armed = None;
                    return ask(Command::Unpair(rest.to_owned()));
                }
                self.armed = Some((rest.to_owned(), Instant::now()));
                Some(Action::Redraw)
            }
            _ => None,
        }
    }
}

/// What a text says, or that it only has something attached.
fn words(body: &str, attachments: usize) -> String {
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
        self.height = sheet::height(ctx, &sheet);
        if !self.open {
            if self.grown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        }
        match &mut self.grown {
            Some(grown) => grown.show(ctx, &sheet)?,
            None => {
                let size = &ctx.tokens.size.expanded;
                let whole = (0.0, 0.0, ctx.px(size.width), ctx.px(self.height));
                let grown = Grown::new(ctx, whole, &sheet)?;
                self.root.Children()?.InsertAtTop(&grown.root)?;
                self.grown = Some(grown);
            }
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
        match self.grown.as_ref()?.hit(ctx, x, y)? {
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
            Hit::Switch | Hit::Refresh | Hit::Cell(_) => None,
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

    fn wheel(&mut self, ctx: &Ctx, _x: f32, _y: f32, delta: i32) -> Option<Action> {
        let grown = self.grown.as_mut().filter(|grown| grown.scrolls(delta))?;
        grown.wheel(ctx, delta);
        Some(Action::Handled)
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        if let Some(grown) = &self.grown {
            grown.hover_at(at);
        }
    }

    fn rest(&mut self) {
        self.entry = None;
        self.armed = None;
    }

    fn tiles(&self) -> Vec<Visual> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_the_phone_is() {
        let mut phone = Linked {
            connected: true,
            ..Linked::default()
        };
        assert_eq!(status(&phone), "Connected");
        phone.battery = Some(Battery {
            percent: 82,
            charging: true,
        });
        phone.signal = Some(nutch_core::phone::Signal {
            network: "5G".into(),
            bars: 3,
        });
        assert_eq!(status(&phone), "82% \u{b7} Charging \u{b7} 5G 3/4");
        phone.connected = false;
        assert!(status(&phone).starts_with("Out of reach \u{b7} 82%"));
    }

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
