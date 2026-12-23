//! What is known of the linked phone, whatever way it is linked. Pure.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::notifications;
use crate::store::Pixels;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Phone,
    Tablet,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signal {
    /// `LTE`, `5G`.
    pub network: String,
    /// 0 to 4.
    pub bars: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notification {
    /// The phone's own key for it.
    pub id: String,
    /// Its id among the notifications of the Inbox; news gets a new one.
    pub number: u32,
    pub app: String,
    pub title: String,
    pub text: String,
    /// When it was posted (ms).
    pub time: i64,
    pub clearable: bool,
    /// It was there already, or the phone asks not to announce it.
    pub silent: bool,
    /// What to answer to, where the app takes replies.
    pub reply: Option<String>,
    /// The names of its buttons.
    pub actions: Vec<String>,
    /// The hash of its icon.
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Player {
    pub name: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerAction {
    PlayPause,
    Next,
    Previous,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub id: i64,
    pub thread: i64,
    /// Everyone else in the conversation.
    pub addresses: Vec<String>,
    pub body: String,
    pub time: i64,
    pub sent: bool,
    pub read: bool,
    /// How many files are attached.
    pub attachments: usize,
    pub sim: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Ringing,
    Talking,
    Missed,
    /// A call that rang or was on is over.
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub state: CallState,
    /// The contact, or else the number.
    pub who: String,
    pub number: Option<String>,
}

/// The phone the island shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phone {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub connected: bool,
    /// An iPhone that only tells its notifications, over Bluetooth.
    pub bluetooth: bool,
    pub battery: Option<Battery>,
    pub signal: Option<Signal>,
    /// Newest last, by when they came.
    pub notifications: Vec<Notification>,
    pub player: Option<Player>,
    /// The last text of each conversation, by thread.
    pub texts: BTreeMap<i64, Arc<Text>>,
    pub call: Option<Call>,
}

impl Phone {
    /// Puts a notification in, over the one it updates. `next` numbers it if
    /// it is new. Says whether it is worth a popup.
    pub fn notify(&mut self, mut notification: Notification, next: &mut u32) -> bool {
        let same = self
            .notifications
            .iter()
            .position(|n| n.id == notification.id);
        let news = !notification.silent
            && !(notification.title.is_empty() && notification.text.is_empty())
            && same.is_none_or(|at| {
                let before = &self.notifications[at];
                (&before.title, &before.text) != (&notification.title, &notification.text)
            });
        let before = same.map(|at| self.notifications.remove(at));
        notification.number = match before {
            Some(before) if !news => before.number,
            _ => {
                *next = next.wrapping_add(1) | FIRST_NUMBER;
                *next
            }
        };
        self.notifications.push(notification);
        // A phone that floods does not fill the memory.
        let over = self.notifications.len().saturating_sub(MOST_NOTIFICATIONS);
        self.notifications.drain(..over);
        news
    }

    /// Whether it was there.
    pub fn clear(&mut self, id: &str) -> bool {
        let before = self.notifications.len();
        self.notifications.retain(|n| n.id != id);
        self.notifications.len() != before
    }

    /// The phone went out of reach. What it showed is no longer known, but
    /// its last battery level still tells something.
    pub fn disconnect(&mut self) {
        self.connected = false;
        self.signal = None;
        self.notifications.clear();
        self.player = None;
        self.call = None;
    }

    /// Keeps the newest text of each conversation.
    pub fn text(&mut self, text: Text) {
        let newer = self
            .texts
            .get(&text.thread)
            .is_none_or(|known| known.time <= text.time);
        if newer {
            self.texts.insert(text.thread, Arc::new(text));
        }
    }
}

const MOST_NOTIFICATIONS: usize = 100;

/// The phone's notifications are numbered from here. Windows counts its own
/// from 1 and does not get this far.
pub const FIRST_NUMBER: u32 = 1 << 31;

/// Before the id of a phone's notification where the Inbox has the id of an
/// app.
const APP: &str = "phone:";

/// A pairing under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: String,
    pub name: String,
    /// Both sides show it.
    pub code: String,
    /// The phone asked, so the answer is given here.
    pub asked: bool,
}

/// A file on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub id: u64,
    pub name: String,
    pub percent: Option<u8>,
    pub sending: bool,
}

/// Everything about linked phones, as the island shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phones {
    /// Phones that are not paired are let in, to pair.
    pub pairing: bool,
    /// The id and name of those.
    pub nearby: Vec<(String, String)>,
    pub prompt: Option<Prompt>,
    /// Why the last pairing came to nothing.
    pub failed: Option<String>,
    /// The paired ones.
    pub phones: Vec<Phone>,
    pub transfers: Vec<Transfer>,
    /// The icons of the notifications, by hash.
    pub icons: BTreeMap<String, Arc<Pixels>>,
    /// The names of phone numbers, by [`number_key`].
    pub names: BTreeMap<String, String>,
    /// The conversation that is open, and its texts, the oldest first.
    pub conversation: Option<(i64, Vec<Arc<Text>>)>,
    /// The notification that is open, by its number.
    pub reading: Option<u32>,
    /// The last number given to a notification.
    pub last_number: u32,
}

impl Phones {
    /// Whether the Phone view has something to show.
    pub fn is_present(&self) -> bool {
        !self.phones.is_empty()
    }

    /// The one that the island shows: the first in reach, rather one that
    /// does more than notify.
    pub fn shown(&self) -> Option<&Phone> {
        let near = self.phones.iter().find(|phone| phone.connected);
        self.connected().or(near).or_else(|| self.phones.first())
    }

    /// The one that files go to and requests are for.
    pub fn connected(&self) -> Option<&Phone> {
        let mut phones = self.phones.iter();
        phones.find(|phone| phone.connected && !phone.bluetooth)
    }

    pub fn find(&mut self, id: &str) -> Option<&mut Phone> {
        self.phones.iter_mut().find(|phone| phone.id == id)
    }

    /// The contact behind a number, or the number.
    pub fn name_of<'a>(&'a self, number: &'a str) -> &'a str {
        self.names
            .get(&number_key(number))
            .map_or(number, String::as_str)
    }

    /// Everyone in a conversation.
    pub fn people(&self, text: &Text) -> String {
        let names = text.addresses.iter().map(|number| self.name_of(number));
        names.collect::<Vec<_>>().join(", ")
    }

    /// The phone's notifications as the Inbox lists them.
    pub fn inbox(&self) -> Vec<notifications::Notification> {
        let all = self.phones.iter().flat_map(|phone| &phone.notifications);
        all.map(|n| notifications::Notification {
            id: n.number,
            app: format!("{APP}{}", n.app),
            app_name: format!("{} \u{b7} Phone", n.app),
            title: n.title.clone(),
            body: notifications::flat(&n.text),
            created: notifications::since_1601(n.time),
            icon: self.icon(n),
            avatar: None,
            round: false,
            hero: None,
        })
        .collect()
    }

    pub fn icon(&self, notification: &Notification) -> Option<Arc<Pixels>> {
        self.icons.get(notification.icon.as_ref()?).cloned()
    }

    pub fn numbered(&self, number: u32) -> Option<(&Phone, &Notification)> {
        self.phones.iter().find_map(|phone| {
            let found = phone.notifications.iter().find(|n| n.number == number);
            found.map(|n| (phone, n))
        })
    }

    /// Lets go of the icons nothing shows any more.
    pub fn tidy_icons(&mut self) {
        let phones = &self.phones;
        self.icons.retain(|hash, _| {
            phones
                .iter()
                .flat_map(|phone| &phone.notifications)
                .any(|n| n.icon.as_ref() == Some(hash))
        });
    }
}

/// Whether the Inbox means a phone's app by this.
pub fn is_phone_app(app: &str) -> bool {
    app.starts_with(APP)
}

/// The end of a phone number, which is the same with and without the prefix
/// of its country. Names that some senders have instead stay as they are.
pub fn number_key(number: &str) -> String {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 5 || number.chars().any(char::is_alphabetic) {
        return number.trim().to_lowercase();
    }
    digits[digits.len().saturating_sub(9)..].to_owned()
}

/// What the island asks of the phone it shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// The Phone view came on screen, or went.
    Look(bool),
    /// Look for phones again.
    Seek,
    /// Let phones in to pair, or stop that.
    Pairing(bool),
    Pair(String),
    /// Yes or no to the pairing under way.
    Answer(bool),
    Unpair(String),
    Ring,
    /// Send what is on the clipboard.
    SendClipboard,
    /// Remove a notification, by its number.
    Dismiss(Vec<u32>),
    Reply {
        number: u32,
        text: String,
    },
    /// Press one of its buttons.
    Press {
        number: u32,
        name: String,
    },
    Player(PlayerAction),
    /// Open a notification, or with `None` close it.
    Read(Option<u32>),
    /// Show the texts with these people, or with `None` stop.
    Conversation(Option<i64>),
    /// Answer in the conversation that is open.
    SendText(String),
    /// Stop the ringing.
    Silence,
    /// Let the user pick files to send.
    PickFiles,
    Files(Vec<String>),
    /// Join the phone's hotspot.
    Hotspot,
}

/// What is worth a popup.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// By its number.
    Notification(u32),
    Low {
        name: String,
        percent: u8,
    },
    Call(Call),
    PairAsked {
        name: String,
        code: String,
    },
    Paired(String),
    /// The path of a file that arrived.
    Received(String),
    Sent(String),
    Failed {
        name: String,
        sending: bool,
    },
    Ping(String),
    /// Text that the phone shared, now on the clipboard.
    Copied,
    /// A web address that the phone shared.
    Link(String),
    /// The link cannot run.
    Broken,
}

/// The network of the phone's hotspot among those in range: the one named in
/// the settings, else one with the phone's own name, which phones use unless
/// told otherwise.
pub fn hotspot<'a>(
    networks: &'a [crate::wifi::Network],
    named: &str,
    phone: &str,
) -> Option<&'a crate::wifi::Network> {
    let same = |a: &str, b: &str| !b.is_empty() && a.to_lowercase() == b.to_lowercase();
    if !named.is_empty() {
        return networks.iter().find(|n| same(&n.ssid, named));
    }
    networks.iter().find(|n| same(&n.ssid, phone))
}

/// The highest level of `at` crossed on the way down, if one was. Nothing is
/// said while charging.
pub fn low(before: Option<Battery>, now: Battery, at: &[u8]) -> Option<u8> {
    if now.charging {
        return None;
    }
    let was = before.map_or(u8::MAX, |b| if b.charging { u8::MAX } else { b.percent });
    at.iter()
        .copied()
        .filter(|level| now.percent <= *level && was > *level)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: &str, text: &str) -> Notification {
        Notification {
            id: id.into(),
            title: "Ana".into(),
            text: text.into(),
            ..Notification::default()
        }
    }

    #[test]
    fn announces_what_is_new() {
        let mut phone = Phone::default();
        let next = &mut 0;
        assert!(phone.notify(said("1", "hi"), next));
        let first = phone.notifications[0].number;
        assert!(first >= FIRST_NUMBER);
        assert!(!phone.notify(said("1", "hi"), next));
        assert_eq!(phone.notifications[0].number, first);
        assert!(phone.notify(said("1", "hi again"), next));
        assert_ne!(phone.notifications[0].number, first);
        assert_eq!(phone.notifications.len(), 1);
        let mut old = said("2", "from before");
        old.silent = true;
        assert!(!phone.notify(old, next));
        assert!(phone.clear("1") && !phone.clear("1"));
        phone.disconnect();
        assert!(phone.notifications.is_empty());
    }

    #[test]
    fn keeps_a_flood_bounded() {
        let mut phone = Phone::default();
        for n in 0..500 {
            phone.notify(said(&n.to_string(), "x"), &mut 0);
        }
        assert_eq!(phone.notifications.len(), MOST_NOTIFICATIONS);
        assert_eq!(phone.notifications.last().unwrap().id, "499");
    }

    #[test]
    fn warns_once_per_level() {
        let at = |percent, charging| Battery { percent, charging };
        let levels = [20, 10];
        assert_eq!(low(Some(at(21, false)), at(20, false), &levels), Some(20));
        assert_eq!(low(Some(at(20, false)), at(19, false), &levels), None);
        assert_eq!(low(Some(at(25, false)), at(9, false), &levels), Some(10));
        assert_eq!(low(None, at(15, false), &levels), Some(20));
        assert_eq!(low(Some(at(21, false)), at(20, true), &levels), None);
        // Unplugged while still low.
        assert_eq!(low(Some(at(15, true)), at(15, false), &levels), Some(20));
    }

    #[test]
    fn knows_a_number_with_and_without_its_country() {
        assert_eq!(number_key("+351 912 345 678"), number_key("912345678"));
        assert_ne!(number_key("912345678"), number_key("912345679"));
        assert_eq!(number_key("Vodafone"), "vodafone");
        assert_eq!(number_key("12345"), "12345");
    }

    #[test]
    fn finds_the_hotspot_by_name() {
        let network = |ssid: &str| crate::wifi::Network {
            ssid: ssid.into(),
            quality: 50,
            security: crate::wifi::Security::Wpa2,
            profile: None,
            connected: false,
        };
        let networks = [network("Home"), network("Galaxy S23"), network("Car")];
        let found = |named, phone| hotspot(&networks, named, phone).map(|n| n.ssid.as_str());
        assert_eq!(found("", "galaxy s23"), Some("Galaxy S23"));
        assert_eq!(found("car", "Galaxy S23"), Some("Car"));
        assert_eq!(found("Away", "Galaxy S23"), None);
        assert_eq!(found("", ""), None);
    }

    #[test]
    fn keeps_the_newest_text_of_a_thread() {
        let text = |id, time| Text {
            id,
            thread: 7,
            addresses: vec!["+351".into()],
            body: String::new(),
            time,
            sent: false,
            read: true,
            attachments: 0,
            sim: None,
        };
        let mut phone = Phone::default();
        phone.text(text(1, 10));
        phone.text(text(2, 5));
        assert_eq!(phone.texts[&7].id, 1);
        phone.text(text(3, 11));
        assert_eq!(phone.texts[&7].id, 3);
    }
}
