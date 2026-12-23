//! What is known of the linked phone, whatever way it is linked. Pure.

use std::collections::BTreeMap;
use std::sync::Arc;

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
    /// Puts a notification in, over the one it updates. Says whether it is
    /// worth a popup.
    pub fn notify(&mut self, notification: Notification) -> bool {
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
        if let Some(at) = same {
            self.notifications.remove(at);
        }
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
        assert!(phone.notify(said("1", "hi")));
        assert!(!phone.notify(said("1", "hi")));
        assert!(phone.notify(said("1", "hi again")));
        assert_eq!(phone.notifications.len(), 1);
        let mut old = said("2", "from before");
        old.silent = true;
        assert!(!phone.notify(old));
        assert!(phone.clear("1") && !phone.clear("1"));
        phone.disconnect();
        assert!(phone.notifications.is_empty());
    }

    #[test]
    fn keeps_a_flood_bounded() {
        let mut phone = Phone::default();
        for n in 0..500 {
            phone.notify(said(&n.to_string(), "x"));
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
