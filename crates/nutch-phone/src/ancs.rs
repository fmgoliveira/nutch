//! The notifications of an iPhone over Bluetooth: Apple's Notification Center
//! Service. The phone tells of them in eight bytes each; what they say has to
//! be asked for, and comes in pieces. Pure: bytes in, bytes and messages out.
//!
//! Written from Apple's specification of the service.

use std::collections::{HashMap, HashSet, VecDeque};

use nutch_core::phone::Notification;

use crate::plugins::{Message, Request};

/// Before the id of a phone that is known over Bluetooth only.
pub const PREFIX: &str = "ancs:";

/// What the phone tells of a notification.
const ADDED: u8 = 0;
const MODIFIED: u8 = 1;
const REMOVED: u8 = 2;
/// Flags of a notification.
const SILENT: u8 = 1;
const PRE_EXISTING: u8 = 1 << 2;
const INCOMING_CALL: u8 = 1;

/// Commands, which head the answers too.
const GET_NOTIFICATION: u8 = 0;
const GET_APP: u8 = 1;
const PERFORM: u8 = 2;

/// What is asked of a notification, in this order, with the most bytes of
/// those that take a limit.
const ATTRIBUTES: [(u8, Option<u16>); 7] = [
    (APP, None),
    (TITLE, Some(256)),
    (SUBTITLE, Some(256)),
    (BODY, Some(2048)),
    (DATE, None),
    (POSITIVE, None),
    (NEGATIVE, None),
];
const APP: u8 = 0;
const TITLE: u8 = 1;
const SUBTITLE: u8 = 2;
const BODY: u8 = 3;
const DATE: u8 = 5;
const POSITIVE: u8 = 6;
const NEGATIVE: u8 = 7;
/// The one attribute of an app.
const DISPLAY_NAME: u8 = 0;

/// Longer than any answer to what is asked.
const LONGEST: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// For the control point. The next one follows the answer to this one.
    Write(Vec<u8>),
    Say(Message),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    uid: u32,
    flags: u8,
    category: u8,
}

#[derive(Clone, Debug, PartialEq)]
enum Ask {
    Notification(Source),
    App(String),
}

/// The labels of the two things that can be done with a notification.
#[derive(Default)]
struct Labels {
    positive: Option<String>,
    negative: Option<String>,
}

pub struct Ancs {
    /// What is waited for, then what is to be asked.
    asks: VecDeque<Ask>,
    /// The first of `asks` was written.
    waiting: bool,
    /// The answer so far.
    answer: Vec<u8>,
    labels: HashMap<u32, Labels>,
    /// Those that are there: one can go before its answer comes.
    there: HashSet<u32>,
    /// The names of apps, by their ids.
    apps: HashMap<String, String>,
    /// What waits for the name of its app.
    nameless: Vec<(String, Notification)>,
    /// Local time less UTC (ms); the phone tells local time.
    offset: i64,
}

impl Ancs {
    pub fn new(offset: i64) -> Self {
        Self {
            asks: VecDeque::new(),
            waiting: false,
            answer: Vec::new(),
            labels: HashMap::new(),
            there: HashSet::new(),
            apps: HashMap::new(),
            nameless: Vec::new(),
            offset,
        }
    }

    /// The phone told of a notification.
    pub fn source(&mut self, bytes: &[u8]) -> Vec<Out> {
        let &[event, flags, category, _, a, b, c, d] = bytes else {
            return Vec::new();
        };
        let uid = u32::from_le_bytes([a, b, c, d]);
        match event {
            ADDED | MODIFIED => {
                self.there.insert(uid);
                self.asks.push_back(Ask::Notification(Source {
                    uid,
                    flags,
                    category,
                }));
                self.next().into_iter().collect()
            }
            REMOVED => {
                self.there.remove(&uid);
                self.labels.remove(&uid);
                self.nameless.retain(|(_, n)| n.id != uid.to_string());
                vec![Out::Say(Message::NotificationGone(uid.to_string()))]
            }
            _ => Vec::new(),
        }
    }

    /// A piece of an answer.
    pub fn data(&mut self, bytes: &[u8]) -> Vec<Out> {
        if !self.waiting {
            return Vec::new();
        }
        self.answer.extend_from_slice(bytes);
        let mut out = Vec::new();
        match self.asks.front() {
            Some(Ask::Notification(source)) => {
                let source = *source;
                match notification(&self.answer, source.uid) {
                    Parsed::More if self.answer.len() < LONGEST => return out,
                    Parsed::Whole(values) => out.extend(self.known(source, values)),
                    Parsed::More | Parsed::Wrong => {}
                }
            }
            Some(Ask::App(id)) => {
                let id = id.clone();
                match app(&self.answer, &id) {
                    Parsed::More if self.answer.len() < LONGEST => return out,
                    Parsed::Whole(name) => out.extend(self.named(&id, Some(name))),
                    Parsed::More | Parsed::Wrong => out.extend(self.named(&id, None)),
                }
            }
            None => {}
        }
        self.done();
        out.extend(self.next());
        out
    }

    /// The phone refused the last command, such as for a notification that
    /// has gone meanwhile.
    pub fn refused(&mut self) -> Vec<Out> {
        if !self.waiting {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(Ask::App(id)) = self.asks.front().cloned() {
            out.extend(self.named(&id, None));
        }
        self.done();
        out.extend(self.next());
        out
    }

    /// The command for what is asked of the phone, if it can be done here.
    pub fn request(&self, request: &Request) -> Option<Vec<u8>> {
        let (id, positive) = match request {
            Request::Dismiss(id) => (id, false),
            Request::Action { notification, name } => {
                let labels = self.labels.get(&notification.parse().ok()?)?;
                if labels.positive.as_ref() == Some(name) {
                    (notification, true)
                } else if labels.negative.as_ref() == Some(name) {
                    (notification, false)
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let uid: u32 = id.parse().ok()?;
        let mut command = vec![PERFORM];
        command.extend(uid.to_le_bytes());
        command.push(u8::from(!positive));
        Some(command)
    }

    fn done(&mut self) {
        self.asks.pop_front();
        self.waiting = false;
        self.answer.clear();
    }

    fn next(&mut self) -> Option<Out> {
        if self.waiting {
            return None;
        }
        // What has gone need not be asked for.
        while let Some(Ask::Notification(source)) = self.asks.front()
            && !self.there.contains(&source.uid)
        {
            self.asks.pop_front();
        }
        let command = match self.asks.front()? {
            Ask::Notification(source) => {
                let mut command = vec![GET_NOTIFICATION];
                command.extend(source.uid.to_le_bytes());
                for (attribute, most) in ATTRIBUTES {
                    command.push(attribute);
                    command.extend(most.into_iter().flat_map(u16::to_le_bytes));
                }
                command
            }
            Ask::App(id) => {
                let mut command = vec![GET_APP];
                command.extend(id.as_bytes());
                command.extend([0, DISPLAY_NAME]);
                command
            }
        };
        self.waiting = true;
        Some(Out::Write(command))
    }

    /// What a notification says is known; its app may not be.
    fn known(&mut self, source: Source, values: HashMap<u8, String>) -> Option<Out> {
        if !self.there.contains(&source.uid) {
            return None;
        }
        let get = |attribute| values.get(&attribute).cloned().unwrap_or_default();
        let label = |attribute| Some(get(attribute)).filter(|label| !label.is_empty());
        let labels = Labels {
            positive: label(POSITIVE),
            negative: label(NEGATIVE),
        };
        let calls = source.category == INCOMING_CALL;
        let mut actions: Vec<String> = labels.positive.iter().cloned().collect();
        // The other one of a call declines it; that of the rest clears them,
        // which dismissing does.
        actions.extend(labels.negative.iter().filter(|_| calls).cloned());
        let says = [get(SUBTITLE), get(BODY)];
        let says = says.iter().filter(|part| !part.is_empty());
        let app = get(APP);
        let mut notification = Notification {
            id: source.uid.to_string(),
            title: get(TITLE),
            text: says.map(String::as_str).collect::<Vec<_>>().join("\n"),
            time: date(&get(DATE)).map_or(0, |local| local - self.offset),
            clearable: labels.negative.is_some() && !calls,
            silent: source.flags & (SILENT | PRE_EXISTING) != 0,
            actions,
            ..Notification::default()
        };
        self.labels.insert(source.uid, labels);
        if let Some(name) = self.apps.get(&app) {
            notification.app.clone_from(name);
            return Some(Out::Say(Message::Notification(notification)));
        }
        let asked = Ask::App(app.clone());
        if !self.asks.contains(&asked) {
            // Next, before the other notifications.
            self.asks.insert(1.min(self.asks.len()), asked);
        }
        self.nameless.push((app, notification));
        None
    }

    /// The name of an app came, or did not: what waited for it can show.
    fn named(&mut self, id: &str, name: Option<String>) -> Vec<Out> {
        let name = name.filter(|name| !name.is_empty());
        // `com.apple.mobilemail` still tells something.
        let name = name.unwrap_or_else(|| id.rsplit('.').next().unwrap_or(id).to_owned());
        self.apps.insert(id.to_owned(), name.clone());
        let (ready, waiting) = std::mem::take(&mut self.nameless)
            .into_iter()
            .partition(|(app, _)| app == id);
        self.nameless = waiting;
        let ready: Vec<(String, Notification)> = ready;
        let say = ready.into_iter().map(|(_, mut notification)| {
            notification.app.clone_from(&name);
            Out::Say(Message::Notification(notification))
        });
        say.collect()
    }
}

enum Parsed<T> {
    More,
    Wrong,
    Whole(T),
}

/// An attribute's id and value, and what follows them.
fn attribute(bytes: &[u8]) -> Option<(u8, String, &[u8])> {
    let (&[id, low, high], rest) = bytes.split_first_chunk()?;
    let length = usize::from(u16::from_le_bytes([low, high]));
    let (value, rest) = rest.split_at_checked(length)?;
    Some((id, String::from_utf8_lossy(value).into_owned(), rest))
}

fn notification(answer: &[u8], uid: u32) -> Parsed<HashMap<u8, String>> {
    let Some((&[command, a, b, c, d], mut rest)) = answer.split_first_chunk() else {
        return Parsed::More;
    };
    if command != GET_NOTIFICATION || u32::from_le_bytes([a, b, c, d]) != uid {
        return Parsed::Wrong;
    }
    let mut values = HashMap::new();
    for _ in ATTRIBUTES {
        let Some((id, value, after)) = attribute(rest) else {
            return Parsed::More;
        };
        values.insert(id, value);
        rest = after;
    }
    Parsed::Whole(values)
}

fn app(answer: &[u8], id: &str) -> Parsed<String> {
    let Some((&command, rest)) = answer.split_first() else {
        return Parsed::More;
    };
    if command != GET_APP {
        return Parsed::Wrong;
    }
    let Some(end) = rest.iter().position(|byte| *byte == 0) else {
        return Parsed::More;
    };
    if &rest[..end] != id.as_bytes() {
        return Parsed::Wrong;
    }
    match attribute(&rest[end + 1..]) {
        Some((_, name, _)) => Parsed::Whole(name),
        None => Parsed::More,
    }
}

/// `20261223T152010` as milliseconds since 1970, in its own time zone.
fn date(text: &str) -> Option<i64> {
    let (day, time) = text.split_once('T')?;
    let digits = |part: &str| -> Option<i64> {
        let all = part.bytes().all(|byte| byte.is_ascii_digit());
        all.then(|| part.parse().ok())?
    };
    if day.len() != 8 || time.len() != 6 {
        return None;
    }
    let (day, time) = (digits(day)?, digits(time)?);
    let (year, month, day) = (day / 10_000, day / 100 % 100, day % 100);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Years from March, so that a leap day is the last of its year.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    // Between the first of March of the year 0 and 1970.
    let days = days - 719_468;
    let seconds = time / 10_000 * 3600 + time / 100 % 100 * 60 + time % 100;
    Some((days * 86_400 + seconds) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(event: u8, flags: u8, category: u8, uid: u32) -> Vec<u8> {
        let mut bytes = vec![event, flags, category, 1];
        bytes.extend(uid.to_le_bytes());
        bytes
    }

    fn answer(uid: u32, values: [&str; 7]) -> Vec<u8> {
        let mut bytes = vec![GET_NOTIFICATION];
        bytes.extend(uid.to_le_bytes());
        for ((id, _), value) in ATTRIBUTES.iter().zip(values) {
            bytes.push(*id);
            bytes.extend((value.len() as u16).to_le_bytes());
            bytes.extend(value.as_bytes());
        }
        bytes
    }

    fn app_answer(id: &str, name: &str) -> Vec<u8> {
        let mut bytes = vec![GET_APP];
        bytes.extend(id.as_bytes());
        bytes.extend([0, DISPLAY_NAME]);
        bytes.extend((name.len() as u16).to_le_bytes());
        bytes.extend(name.as_bytes());
        bytes
    }

    const MAIL: [&str; 7] = [
        "com.apple.mobilemail",
        "Ana",
        "Dinner",
        "At eight?",
        "20261223T152010",
        "",
        "Clear",
    ];

    fn notes(out: &[Out]) -> Vec<Notification> {
        let of = |out: &Out| match out {
            Out::Say(Message::Notification(n)) => Some(n.clone()),
            _ => None,
        };
        out.iter().filter_map(of).collect()
    }

    #[test]
    fn asks_for_what_it_says_then_for_the_name_of_the_app() {
        let mut ancs = Ancs::new(3_600_000);
        let out = ancs.source(&told(ADDED, 1 << 4, 6, 7));
        let Some(Out::Write(command)) = out.first() else {
            panic!("nothing asked");
        };
        assert_eq!(command[..6], [0, 7, 0, 0, 0, APP]);
        assert_eq!(command[6..9], [TITLE, 0, 1]);

        // In pieces, as they fit into a packet.
        let whole = answer(7, MAIL);
        let mut out = Vec::new();
        for piece in whole.chunks(20) {
            assert!(out.is_empty());
            out = ancs.data(piece);
        }
        let Some(Out::Write(command)) = out.first() else {
            panic!("no app asked");
        };
        assert_eq!(command[0], GET_APP);
        assert!(command.ends_with(&[0, DISPLAY_NAME]));

        let note = notes(&ancs.data(&app_answer(MAIL[0], "Mail"))).remove(0);
        assert_eq!((note.app.as_str(), note.title.as_str()), ("Mail", "Ana"));
        assert_eq!(note.text, "Dinner\nAt eight?");
        assert_eq!(note.time, 1_798_035_610_000);
        assert!(note.clearable && !note.silent && note.actions.is_empty());

        // The name is known from now on.
        ancs.source(&told(ADDED, PRE_EXISTING, 6, 8));
        let out = ancs.data(&answer(8, MAIL));
        assert!(notes(&out)[0].silent && out.len() == 1);
    }

    #[test]
    fn one_question_at_a_time_and_none_for_what_has_gone() {
        let mut ancs = Ancs::new(0);
        ancs.source(&told(ADDED, 0, 0, 1));
        assert!(ancs.source(&told(ADDED, 0, 0, 2)).is_empty());
        assert!(ancs.source(&told(ADDED, 0, 0, 3)).is_empty());
        let gone = Out::Say(Message::NotificationGone("2".into()));
        assert_eq!(ancs.source(&told(REMOVED, 0, 0, 2)), [gone]);
        // The first cannot be had, the second has gone.
        let Some(Out::Write(command)) = ancs.refused().pop() else {
            panic!("the third is left");
        };
        assert_eq!(command[1], 3);
        // Goes while it is asked for.
        ancs.source(&told(REMOVED, 0, 0, 3));
        assert!(ancs.data(&answer(3, MAIL)).is_empty());
    }

    #[test]
    fn a_call_is_answered_or_declined_and_not_cleared() {
        let mut ancs = Ancs::new(0);
        ancs.apps.insert("phone".into(), "Phone".into());
        ancs.source(&told(ADDED, 0, INCOMING_CALL, 5));
        let call = ["phone", "Ana", "", "Incoming call", "", "Answer", "Decline"];
        let note = notes(&ancs.data(&answer(5, call))).remove(0);
        assert_eq!(note.actions, ["Answer", "Decline"]);
        assert!(!note.clearable);
        let press = |name: &str| {
            ancs.request(&Request::Action {
                notification: "5".into(),
                name: name.into(),
            })
        };
        assert_eq!(press("Answer"), Some(vec![PERFORM, 5, 0, 0, 0, 0]));
        assert_eq!(press("Decline"), Some(vec![PERFORM, 5, 0, 0, 0, 1]));
        assert_eq!(press("Other"), None);
        assert_eq!(ancs.request(&Request::Ring), None);
    }

    #[test]
    fn an_answer_that_makes_no_sense_is_left() {
        let mut ancs = Ancs::new(0);
        ancs.source(&told(ADDED, 0, 0, 1));
        assert!(ancs.data(&answer(9, MAIL)).is_empty());
        assert!(!ancs.waiting);
        assert!(ancs.source(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn knows_dates() {
        assert_eq!(date("19700101T000000"), Some(0));
        assert_eq!(date("20240229T120000"), Some(1_709_208_000_000));
        assert_eq!(date("today"), None);
        assert_eq!(date("20241301T000000"), None);
    }
}
