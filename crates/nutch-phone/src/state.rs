//! What the island shows of the phones, folded from what the service tells
//! and the user asks. Pure: what is to be done comes back as steps.

use std::path::PathBuf;
use std::sync::Arc;

use nutch_core::config;
use nutch_core::phone::{
    Call, CallState, Command, News, Phone, Phones, Player, Prompt, Text, Transfer, low, number_key,
};
use nutch_core::store::Pixels;

use crate::plugins::{Message, Request};
use crate::service::Event;

/// How many vCards are asked for at once.
const CONTACTS: usize = 40;
/// How many texts of a conversation are shown.
const TEXTS: u32 = 20;
/// How many conversations are kept.
const CONVERSATIONS: usize = 30;
/// Longer than this no clipboard is taken or sent.
pub const LONGEST_CLIPBOARD: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Of the phone with this id.
    Ask(String, Request),
    News(News),
    /// Put this on the computer's clipboard.
    Copy(String),
    /// Read the clipboard and send it.
    SendClipboard,
    Look,
    Open(bool),
    Pair(String),
    Answer(String, bool),
    Unpair(String),
    Files(String, Vec<PathBuf>),
}

pub struct State {
    pub phones: Phones,
    settings: config::Phone,
    /// Battery levels that are worth a warning.
    levels: Vec<u8>,
    /// The Phone view is on screen.
    looking: bool,
    /// News that waits for its icon, by the icon's hash.
    waiting: Vec<(String, u32)>,
    /// The phone whose contacts were asked for.
    contacts: Option<String>,
}

fn ask(id: &str, request: Request) -> Step {
    Step::Ask(id.to_owned(), request)
}

impl State {
    /// `paired` are the ids and names of the phones known from before.
    pub fn new(settings: config::Phone, levels: Vec<u8>, paired: Vec<(String, String)>) -> Self {
        let phones = paired.into_iter().map(|(id, name)| Phone {
            id,
            name,
            ..Phone::default()
        });
        Self {
            phones: Phones {
                phones: phones.collect(),
                ..Phones::default()
            },
            settings,
            levels,
            looking: false,
            waiting: Vec::new(),
            contacts: None,
        }
    }

    /// The hash of an icon that is still wanted.
    pub fn wants_icon(&self, hash: &str) -> bool {
        !self.phones.icons.contains_key(hash)
    }

    /// An icon came, or could not be had: what waited for it can show.
    pub fn icon(&mut self, hash: &str, pixels: Option<Pixels>) -> Vec<Step> {
        if let Some(pixels) = pixels {
            self.phones.icons.insert(hash.to_owned(), Arc::new(pixels));
            self.phones.tidy_icons();
        }
        let (ready, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|(wanted, _)| wanted == hash);
        self.waiting = waiting;
        let ready: Vec<(String, u32)> = ready;
        ready
            .into_iter()
            // It may have been dismissed meanwhile.
            .filter(|(_, number)| self.phones.numbered(*number).is_some())
            .map(|(_, number)| Step::News(News::Notification(number)))
            .collect()
    }

    pub fn event(&mut self, event: Event) -> Vec<Step> {
        let phones = &mut self.phones;
        match event {
            Event::Nearby { id, name } => {
                phones.nearby.retain(|(known, _)| *known != id);
                if let Some(name) = name {
                    phones.nearby.push((id, name));
                }
            }
            Event::PairAsked { id, name, code } => {
                phones.failed = None;
                phones.prompt = Some(Prompt {
                    id,
                    name: name.clone(),
                    code: code.clone(),
                    asked: true,
                });
                return vec![Step::News(News::PairAsked { name, code })];
            }
            Event::PairWaiting { id, name, code } => {
                phones.failed = None;
                phones.prompt = Some(Prompt {
                    id,
                    name,
                    code,
                    asked: false,
                });
            }
            Event::PairFailed { id, clocks } => {
                if phones.prompt.take_if(|prompt| prompt.id == id).is_some() {
                    let why = if clocks {
                        "The clocks of the phone and this PC differ"
                    } else {
                        "Not paired"
                    };
                    phones.failed = Some(why.to_owned());
                }
            }
            Event::Paired { id } => {
                let known = phones.nearby.iter().position(|(near, _)| *near == id);
                let name = known.map(|at| phones.nearby.remove(at).1);
                let name = name.unwrap_or_default();
                phones.prompt = None;
                phones.failed = None;
                phones.pairing = false;
                phones.phones.retain(|phone| phone.id != id);
                // The newest pairing is the one shown.
                phones.phones.insert(
                    0,
                    Phone {
                        id,
                        name: name.clone(),
                        ..Phone::default()
                    },
                );
                return vec![Step::News(News::Paired(name)), Step::Open(false)];
            }
            Event::Unpaired { id } => {
                phones.phones.retain(|phone| phone.id != id);
                phones.tidy_icons();
                self.forget_contacts(&id);
            }
            Event::Connected { id, name, kind } => {
                let Some(phone) = phones.find(&id) else {
                    return Vec::new();
                };
                phone.connected = true;
                phone.name = name;
                phone.kind = kind;
                let mut steps = Vec::new();
                if self.settings.notifications {
                    steps.push(ask(&id, Request::Notifications));
                }
                steps.extend(self.look());
                return steps;
            }
            Event::Bluetooth { id, name } => {
                phones.phones.retain(|phone| phone.id != id);
                phones.phones.push(Phone {
                    id,
                    name,
                    connected: true,
                    bluetooth: true,
                    ..Phone::default()
                });
            }
            Event::Disconnected { id } => {
                // Nothing is left to say of one that only notifies.
                phones
                    .phones
                    .retain(|phone| !(phone.bluetooth && phone.id == id));
                if let Some(phone) = phones.find(&id) {
                    phone.disconnect();
                }
                phones.tidy_icons();
                self.forget_contacts(&id);
            }
            Event::Said { id, message } => return self.said(&id, message),
            // Decoded first, then told with `icon`.
            Event::Icon { .. } => {}
            Event::File {
                transfer,
                name,
                done,
                total,
                sending,
            } => {
                let percent = total
                    .filter(|total| *total > 0)
                    .map(|total| (done.min(total) as f64 / total as f64 * 100.0) as u8);
                let now = Transfer {
                    id: transfer,
                    name,
                    percent,
                    sending,
                };
                match phones.transfers.iter_mut().find(|t| t.id == transfer) {
                    Some(known) => *known = now,
                    None => phones.transfers.push(now),
                }
            }
            Event::FileDone {
                transfer,
                name,
                path,
            } => {
                phones.transfers.retain(|t| t.id != transfer);
                let news = match path {
                    Some(path) => News::Received(path.to_string_lossy().into_owned()),
                    None => News::Sent(name),
                };
                return vec![Step::News(news)];
            }
            Event::FileFailed {
                transfer,
                name,
                sending,
            } => {
                phones.transfers.retain(|t| t.id != transfer);
                return vec![Step::News(News::Failed { name, sending })];
            }
        }
        Vec::new()
    }

    fn said(&mut self, id: &str, message: Message) -> Vec<Step> {
        let settings = &self.settings;
        let phones = &mut self.phones;
        let next = &mut phones.last_number;
        let Some(phone) = phones.phones.iter_mut().find(|phone| phone.id == id) else {
            return Vec::new();
        };
        match message {
            Message::Battery(battery) => {
                let level = low(phone.battery, battery, &self.levels);
                phone.battery = Some(battery);
                if level.is_some() {
                    return vec![Step::News(News::Low {
                        name: phone.name.clone(),
                        percent: battery.percent,
                    })];
                }
            }
            Message::Signal(signal) => phone.signal = signal,
            Message::Notification(notification) if settings.notifications => {
                let hash = notification.icon.clone();
                let news = phone.notify(notification, next);
                let number = phone.notifications.last().map_or(0, |n| n.number);
                if news {
                    match hash.filter(|hash| !phones.icons.contains_key(hash)) {
                        Some(hash) => self.waiting.push((hash, number)),
                        None => return vec![Step::News(News::Notification(number))],
                    }
                }
            }
            Message::NotificationGone(gone) => {
                if phone.clear(&gone) {
                    phones.tidy_icons();
                }
            }
            // What the phone had when it connected can be older than what is
            // on this clipboard.
            Message::Clipboard(text, None)
                if settings.clipboard && text.len() <= LONGEST_CLIPBOARD =>
            {
                return vec![Step::Copy(text)];
            }
            Message::SharedText(text) if text.len() <= LONGEST_CLIPBOARD => {
                return vec![Step::Copy(text), Step::News(News::Copied)];
            }
            Message::SharedLink(url) => return vec![Step::News(News::Link(url))],
            Message::Players(names) if settings.music => {
                let gone = phone
                    .player
                    .as_ref()
                    .is_some_and(|player| !names.contains(&player.name));
                if gone {
                    phone.player = None;
                }
                let names = names.into_iter();
                return names.map(|name| ask(id, Request::Player(name))).collect();
            }
            Message::Player(player) if settings.music => play(phone, player),
            Message::Texts(texts) if settings.texts && self.looking => {
                for text in texts {
                    if let Some((thread, shown)) = &mut phones.conversation
                        && *thread == text.thread
                    {
                        add_text(shown, &text);
                    }
                    phone.text(text);
                }
                while phone.texts.len() > CONVERSATIONS {
                    let oldest = phone.texts.iter().min_by_key(|(_, text)| text.time);
                    let Some(&oldest) = oldest.map(|(thread, _)| thread) else {
                        break;
                    };
                    phone.texts.remove(&oldest);
                }
            }
            Message::Call(call) if settings.calls => return rings(phone, call),
            Message::ContactIds(ids) if self.looking => {
                let some = ids.chunks(CONTACTS);
                return some
                    .map(|ids| ask(id, Request::Contacts(ids.to_vec())))
                    .collect();
            }
            Message::Contacts(contacts) => {
                for (name, numbers) in contacts {
                    for number in numbers {
                        phones.names.insert(number_key(&number), name.clone());
                    }
                }
            }
            Message::Ping(text) => {
                let text = text.unwrap_or_else(|| "Ping".to_owned());
                return vec![Step::News(News::Ping(text))];
            }
            _ => {}
        }
        Vec::new()
    }

    /// Asks for what only the open view shows.
    fn look(&mut self) -> Vec<Step> {
        let near = self.phones.connected().map(|phone| phone.id.clone());
        let Some(id) = near.filter(|_| self.looking) else {
            return Vec::new();
        };
        let mut steps = Vec::new();
        if self.settings.music {
            steps.push(ask(&id, Request::Players));
        }
        if self.settings.texts {
            steps.push(ask(&id, Request::Conversations));
            if self.contacts.as_ref() != Some(&id) {
                steps.push(ask(&id, Request::ContactIds));
                self.contacts = Some(id);
            }
        }
        steps
    }

    fn forget_contacts(&mut self, id: &str) {
        if self.contacts.take_if(|known| known == id).is_some() {
            self.phones.names.clear();
            self.phones.conversation = None;
        }
    }

    pub fn command(&mut self, command: Command) -> Vec<Step> {
        let near = self.phones.connected().map(|phone| phone.id.clone());
        let of_phone = |request| -> Vec<Step> {
            let step = near.as_ref().map(|id| ask(id, request));
            step.into_iter().collect()
        };
        match command {
            Command::Look(looking) => {
                if self.looking == looking {
                    return Vec::new();
                }
                self.looking = looking;
                if looking {
                    return self.look();
                }
                self.phones.reading = None;
                // Texts are not kept while nobody reads them.
                self.phones.conversation = None;
                for phone in &mut self.phones.phones {
                    phone.texts.clear();
                }
                Vec::new()
            }
            Command::Pairing(on) => {
                self.phones.pairing = on;
                self.phones.failed = None;
                if !on {
                    self.phones.nearby.clear();
                    self.phones.prompt = None;
                }
                vec![Step::Open(on)]
            }
            Command::Pair(id) => vec![Step::Pair(id)],
            Command::Answer(yes) => match self.phones.prompt.take() {
                Some(prompt) => vec![Step::Answer(prompt.id, yes)],
                None => Vec::new(),
            },
            Command::Unpair(id) => vec![Step::Unpair(id)],
            Command::Seek => vec![Step::Look],
            Command::Ring => of_phone(Request::Ring),
            Command::Silence => of_phone(Request::Silence),
            Command::SendClipboard => vec![Step::SendClipboard],
            Command::Dismiss(numbers) => {
                let mut steps = Vec::new();
                for phone in &mut self.phones.phones {
                    let id = &phone.id;
                    phone.notifications.retain(|n| {
                        let gone = numbers.contains(&n.number);
                        // The rest is only put away here: a phone keeps what
                        // is under way, such as a download.
                        if gone && n.clearable {
                            steps.push(ask(id, Request::Dismiss(n.id.clone())));
                        }
                        !gone
                    });
                }
                self.phones.tidy_icons();
                steps
            }
            Command::Reply { number, text } => self.about(number, |n| {
                let to = n.reply.clone()?;
                Some(Request::Reply { to, text })
            }),
            Command::Press { number, name } => self.about(number, |n| {
                let notification = n.id.clone();
                Some(Request::Action { notification, name })
            }),
            Command::Player(action) => {
                let phone = self.phones.connected();
                let player = phone.and_then(|phone| phone.player.as_ref());
                player.map_or_else(Vec::new, |player| {
                    of_phone(Request::PlayerAction(player.name.clone(), action))
                })
            }
            Command::Conversation(None) => {
                self.phones.conversation = None;
                Vec::new()
            }
            Command::Conversation(Some(thread)) => {
                let phone = self.phones.connected();
                let last = phone.and_then(|phone| phone.texts.get(&thread)).cloned();
                self.phones.conversation = Some((thread, last.into_iter().collect()));
                of_phone(Request::Conversation {
                    thread,
                    count: TEXTS,
                })
            }
            Command::SendText(body) => {
                let open = self.phones.conversation.as_ref();
                let last = open.and_then(|(_, texts)| texts.last());
                last.map_or_else(Vec::new, |last| {
                    of_phone(Request::SendText {
                        to: last.addresses.clone(),
                        body,
                        sim: last.sim,
                    })
                })
            }
            Command::Files(files) => match near {
                Some(id) => vec![Step::Files(
                    id,
                    files.into_iter().map(PathBuf::from).collect(),
                )],
                None => Vec::new(),
            },
            Command::Read(number) => {
                self.phones.reading = number;
                Vec::new()
            }
            // Windows does these, not the phone.
            Command::Hotspot | Command::PickFiles => Vec::new(),
        }
    }

    fn about(
        &self,
        number: u32,
        request: impl FnOnce(&nutch_core::phone::Notification) -> Option<Request>,
    ) -> Vec<Step> {
        let found = self.phones.numbered(number);
        let step = found.and_then(|(phone, n)| Some(ask(&phone.id, request(n)?)));
        step.into_iter().collect()
    }
}

/// Shows the player that plays; a paused one only over itself or nothing.
fn play(phone: &mut Phone, player: Player) {
    let shown = phone.player.as_ref();
    if player.playing || shown.is_none_or(|shown| !shown.playing || shown.name == player.name) {
        phone.player = Some(player);
    }
}

fn rings(phone: &mut Phone, call: Call) -> Vec<Step> {
    let rang = phone
        .call
        .as_ref()
        .is_some_and(|before| before.state == CallState::Ringing && before.who == call.who);
    phone.call = match call.state {
        CallState::Ringing | CallState::Talking => Some(call.clone()),
        CallState::Missed | CallState::Over => None,
    };
    let news = match call.state {
        CallState::Ringing => !rang,
        CallState::Missed => true,
        CallState::Talking | CallState::Over => false,
    };
    if news {
        vec![Step::News(News::Call(call))]
    } else {
        Vec::new()
    }
}

fn add_text(shown: &mut Vec<Arc<Text>>, text: &Text) {
    shown.retain(|known| known.id != text.id);
    let at = shown.partition_point(|known| (known.time, known.id) <= (text.time, text.id));
    shown.insert(at, Arc::new(text.clone()));
    let over = shown.len().saturating_sub(TEXTS as usize);
    shown.drain(..over);
}

#[cfg(test)]
mod tests {
    use nutch_core::phone::{Battery, Kind, Notification};

    use super::*;

    fn linked() -> State {
        let paired = vec![("s23".to_owned(), "S23".to_owned())];
        let mut state = State::new(config::Phone::default(), vec![20], paired);
        let steps = state.event(Event::Connected {
            id: "s23".into(),
            name: "Galaxy S23".into(),
            kind: Kind::Phone,
        });
        assert_eq!(steps, [ask("s23", Request::Notifications)]);
        state
    }

    fn say(state: &mut State, message: Message) -> Vec<Step> {
        state.event(Event::Said {
            id: "s23".into(),
            message,
        })
    }

    fn note(id: &str, icon: Option<&str>) -> Notification {
        Notification {
            id: id.into(),
            app: "WhatsApp".into(),
            title: "Ana".into(),
            text: id.into(),
            clearable: true,
            reply: Some("r".into()),
            icon: icon.map(str::to_owned),
            ..Notification::default()
        }
    }

    #[test]
    fn an_iphone_over_bluetooth_only_notifies() {
        let mut state = State::new(config::Phone::default(), vec![], vec![]);
        let id = "ancs:1".to_owned();
        state.event(Event::Bluetooth {
            id: id.clone(),
            name: "iPhone".into(),
        });
        let steps = state.event(Event::Said {
            id: id.clone(),
            message: Message::Notification(note("5", None)),
        });
        assert!(matches!(steps[..], [Step::News(News::Notification(_))]));
        assert!(state.phones.shown().is_some());
        // Files and requests have nowhere to go.
        assert!(state.phones.connected().is_none());
        assert!(state.command(Command::Ring).is_empty());
        state.event(Event::Disconnected { id });
        assert!(!state.phones.is_present());
    }

    #[test]
    fn news_waits_for_its_icon() {
        let mut state = linked();
        assert!(say(&mut state, Message::Notification(note("a", Some("h")))).is_empty());
        let pixels = Pixels {
            width: 1,
            height: 1,
            data: vec![0; 4],
        };
        let steps = state.icon("h", Some(pixels));
        let number = state.phones.phones[0].notifications[0].number;
        let news = Step::News(News::Notification(number));
        assert_eq!(steps, std::slice::from_ref(&news));
        assert!(state.phones.inbox()[0].icon.is_some());
        // The next with the same icon shows at once.
        assert_eq!(
            say(&mut state, Message::Notification(note("b", Some("h")))).len(),
            1
        );
        // One whose icon cannot be had shows without.
        assert!(say(&mut state, Message::Notification(note("c", Some("x")))).is_empty());
        assert_eq!(state.icon("x", None).len(), 1);
        let reply = Command::Reply {
            number,
            text: "ok".into(),
        };
        let sent = Request::Reply {
            to: "r".into(),
            text: "ok".into(),
        };
        assert_eq!(state.command(reply), [ask("s23", sent)]);
        let all = state.phones.inbox().iter().map(|n| n.id).collect();
        assert_eq!(state.command(Command::Dismiss(all)).len(), 3);
        assert!(state.phones.inbox().is_empty() && state.phones.icons.is_empty());
    }

    #[test]
    fn warns_of_a_low_battery_once() {
        let mut state = linked();
        let at = |percent| {
            Message::Battery(Battery {
                percent,
                charging: false,
            })
        };
        assert!(say(&mut state, at(21)).is_empty());
        assert_eq!(say(&mut state, at(20)).len(), 1);
        state.event(Event::Disconnected { id: "s23".into() });
        assert!(say(&mut state, at(19)).is_empty());
    }

    #[test]
    fn what_is_switched_off_stays_out() {
        let mut state = linked();
        state.settings = config::Phone {
            notifications: false,
            clipboard: false,
            calls: false,
            ..config::Phone::default()
        };
        assert!(say(&mut state, Message::Notification(note("a", None))).is_empty());
        assert!(say(&mut state, Message::Clipboard("x".into(), None)).is_empty());
        assert!(state.phones.inbox().is_empty());
    }

    #[test]
    fn texts_live_only_while_looked_at() {
        let mut state = linked();
        let text = |id: i64, thread| Text {
            id,
            thread,
            addresses: vec!["+351 912 345 678".into()],
            body: String::new(),
            time: id,
            sent: false,
            read: true,
            attachments: 0,
            sim: Some(1),
        };
        say(&mut state, Message::Texts(vec![text(1, 7)]));
        assert!(state.phones.phones[0].texts.is_empty());
        let steps = state.command(Command::Look(true));
        assert!(steps.contains(&ask("s23", Request::Conversations)));
        assert!(steps.contains(&ask("s23", Request::ContactIds)));
        say(&mut state, Message::Texts(vec![text(1, 7), text(2, 8)]));
        let names = vec![("Ana".to_owned(), vec!["912345678".to_owned()])];
        say(&mut state, Message::Contacts(names));
        let last = state.phones.phones[0].texts[&7].clone();
        assert_eq!(state.phones.people(&last), "Ana");

        state.command(Command::Conversation(Some(7)));
        say(&mut state, Message::Texts(vec![text(3, 7), text(1, 7)]));
        let ids = |state: &State| {
            let open = state.phones.conversation.as_ref().unwrap();
            open.1.iter().map(|text| text.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&state), [1, 3]);
        let steps = state.command(Command::SendText("hi".into()));
        assert!(matches!(
            &steps[..],
            [Step::Ask(_, Request::SendText { sim: Some(1), .. })]
        ));
        state.command(Command::Look(false));
        assert!(state.phones.phones[0].texts.is_empty());
        assert!(state.phones.conversation.is_none());
        // The names stay while the phone does.
        let again = state.command(Command::Look(true));
        assert!(!again.contains(&ask("s23", Request::ContactIds)));
    }

    #[test]
    fn a_call_is_told_once() {
        let mut state = linked();
        let call = |state| {
            Message::Call(Call {
                state,
                who: "Ana".into(),
                number: None,
            })
        };
        assert_eq!(say(&mut state, call(CallState::Ringing)).len(), 1);
        assert!(say(&mut state, call(CallState::Ringing)).is_empty());
        assert!(say(&mut state, call(CallState::Talking)).is_empty());
        assert!(say(&mut state, call(CallState::Over)).is_empty());
        assert!(state.phones.phones[0].call.is_none());
        assert_eq!(say(&mut state, call(CallState::Missed)).len(), 1);
    }

    #[test]
    fn pairs_and_unpairs() {
        let mut state = State::new(config::Phone::default(), Vec::new(), Vec::new());
        assert!(!state.phones.is_present());
        assert_eq!(state.command(Command::Pairing(true)), [Step::Open(true)]);
        assert!(state.phones.pairing);
        state.event(Event::Nearby {
            id: "s23".into(),
            name: Some("S23".into()),
        });
        state.event(Event::PairAsked {
            id: "s23".into(),
            name: "S23".into(),
            code: "12345678".into(),
        });
        let answer = Step::Answer("s23".into(), true);
        assert_eq!(state.command(Command::Answer(true)), [answer]);
        let steps = state.event(Event::Paired { id: "s23".into() });
        assert!(steps.contains(&Step::Open(false)));
        assert_eq!(state.phones.shown().unwrap().name, "S23");
        state.event(Event::Unpaired { id: "s23".into() });
        assert!(!state.phones.is_present());
    }

    #[test]
    fn shows_the_player_that_plays() {
        let mut state = linked();
        let player = |name: &str, playing| {
            Message::Player(Player {
                name: name.into(),
                playing,
                ..Player::default()
            })
        };
        say(&mut state, player("Spotify", true));
        say(&mut state, player("Podcasts", false));
        let shown = |state: &State| {
            let player = state.phones.phones[0].player.as_ref();
            player.map(|player| player.name.clone())
        };
        assert_eq!(shown(&state).as_deref(), Some("Spotify"));
        say(&mut state, Message::Players(vec!["Podcasts".into()]));
        assert_eq!(shown(&state), None);
    }
}
