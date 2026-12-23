//! The notifications in Windows' notification center, as the Inbox shows them.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use crate::store::Pixels;

#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    pub id: u32,
    /// The application user model id, to bring the app up with.
    pub app: String,
    pub app_name: String,
    pub title: String,
    /// The rest of the text, on one line.
    pub body: String,
    /// When it arrived, in any unit that grows with time.
    pub created: i64,
    /// The app's icon.
    pub icon: Option<Arc<Pixels>>,
    /// The toast's own picture beside its text, such as who wrote.
    pub avatar: Option<PathBuf>,
    /// Whether that picture is shown as a circle.
    pub round: bool,
    /// A large picture over the text.
    pub hero: Option<PathBuf>,
}

/// What Windows lets Nutch see.
#[derive(Clone, Debug, PartialEq)]
pub enum Inbox {
    /// Access to notifications is turned off for Nutch.
    Denied,
    /// Nutch runs without its package identity, which Windows wants before it
    /// lists notifications: the user has to register it once.
    Unpackaged,
    Listed(Arc<Vec<Notification>>),
}

impl Inbox {
    /// The same, less the notifications of `ids`.
    pub fn without(&self, ids: &BTreeSet<u32>) -> Self {
        match self {
            Self::Listed(list) if list.iter().any(|n| ids.contains(&n.id)) => {
                let kept = list.iter().filter(|n| !ids.contains(&n.id));
                Self::Listed(Arc::new(kept.cloned().collect()))
            }
            same => same.clone(),
        }
    }

    pub fn list(&self) -> &[Notification] {
        match self {
            Inbox::Denied | Inbox::Unpackaged => &[],
            Inbox::Listed(list) => list,
        }
    }
}

/// The Inbox of Windows with the notifications of the phone in it. They are
/// listed even where Windows does not let its own be read.
pub fn with_phone(windows: Option<Inbox>, phone: Vec<Notification>) -> Option<Inbox> {
    if phone.is_empty() {
        return windows;
    }
    let mut all = windows.map_or_else(Vec::new, |inbox| inbox.list().to_vec());
    all.extend(phone);
    Some(Inbox::Listed(Arc::new(all)))
}

/// The notifications of one app, newest first.
#[derive(Debug, PartialEq)]
pub struct Group<'a> {
    pub app_name: &'a str,
    pub items: Vec<&'a Notification>,
}

/// By app, the app with the newest notification first.
pub fn grouped(list: &[Notification]) -> Vec<Group<'_>> {
    let mut sorted: Vec<&Notification> = list.iter().collect();
    sorted.sort_by_key(|n| std::cmp::Reverse((n.created, n.id)));
    let mut groups: Vec<Group> = Vec::new();
    for notification in sorted {
        let known = groups
            .iter_mut()
            .find(|group| group.items[0].app == notification.app);
        match known {
            Some(group) => group.items.push(notification),
            None => groups.push(Group {
                app_name: &notification.app_name,
                items: vec![notification],
            }),
        }
    }
    groups
}

pub fn ids(list: &[Notification]) -> BTreeSet<u32> {
    list.iter().map(|notification| notification.id).collect()
}

/// The notifications of `now` that were not there `before`, oldest first.
pub fn arrived<'a>(before: &[Notification], now: &'a [Notification]) -> Vec<&'a Notification> {
    let known = ids(before);
    let mut new: Vec<&Notification> = now.iter().filter(|n| !known.contains(&n.id)).collect();
    new.sort_by_key(|n| (n.created, n.id));
    new
}

/// Whether anything arrived that has not been looked at.
pub fn unread(list: &[Notification], seen: &BTreeSet<u32>) -> bool {
    list.iter().any(|n| !seen.contains(&n.id))
}

/// The local file an image of a toast points to. Pictures on the web and on
/// shares are not fetched (a share would hand the sender's server the user's
/// credentials), and paths that climb out are refused. `local` is
/// `%LOCALAPPDATA%` and `family` the sender's package family, if it has one.
pub fn image_path(source: &str, local: &Path, family: &str) -> Option<PathBuf> {
    let source = source.trim();
    let lower = source.to_ascii_lowercase();
    let path = if let Some(rest) = lower
        .starts_with("file:///")
        .then(|| &source["file:///".len()..])
    {
        PathBuf::from(unescape(rest).replace('/', "\\"))
    } else if lower.starts_with("ms-appdata:///local/") && !family.is_empty() {
        let rest = &source["ms-appdata:///local/".len()..];
        local
            .join("Packages")
            .join(family)
            .join("LocalState")
            .join(unescape(rest).replace('/', "\\"))
    } else if source.as_bytes().get(1) == Some(&b':') {
        PathBuf::from(source)
    } else {
        return None;
    };
    let climbs = path.components().any(|part| part == Component::ParentDir);
    let text = path.to_string_lossy();
    (!climbs && path.is_absolute() && !text.starts_with("\\\\")).then_some(path)
}

/// `%20` and its like.
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Seconds between 1601 and 1970.
const EPOCH: i64 = 11_644_473_600;

/// How long ago something created at `created` (100 ns since 1601) was, at
/// `now` seconds since 1970: `now`, `5m`, `3h`, `2d`.
pub fn ago(created: i64, now: u64) -> String {
    let then = created / 10_000_000 - EPOCH;
    let seconds = (i64::try_from(now).unwrap_or(i64::MAX) - then).max(0);
    match seconds {
        0..60 => "now".to_owned(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// Milliseconds since 1970 in the unit [`ago`] takes.
pub fn since_1601(ms: i64) -> i64 {
    ms.saturating_mul(10_000).saturating_add(EPOCH * 10_000_000)
}

/// The title and the body of a toast's text lines, each on one line.
pub fn lines(texts: &[String]) -> (String, String) {
    let mut texts = texts
        .iter()
        .map(|text| flat(text))
        .filter(|t| !t.is_empty());
    let title = texts.next().unwrap_or_default();
    let body = texts.collect::<Vec<_>>().join(" \u{b7} ");
    (title, body)
}

/// On one line.
pub fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, app: &str, created: i64) -> Notification {
        Notification {
            id,
            app: app.into(),
            app_name: app.to_uppercase(),
            title: String::new(),
            body: String::new(),
            created,
            icon: None,
            avatar: None,
            round: false,
            hero: None,
        }
    }

    #[test]
    fn groups_by_app_newest_first() {
        let list = [note(1, "a", 10), note(2, "b", 20), note(3, "a", 30)];
        let groups = grouped(&list);
        let shape: Vec<(&str, Vec<u32>)> = groups
            .iter()
            .map(|g| (g.app_name, g.items.iter().map(|n| n.id).collect()))
            .collect();
        assert_eq!(shape, [("A", vec![3, 1]), ("B", vec![2])]);
    }

    #[test]
    fn finds_what_arrived_and_what_is_unread() {
        let before = [note(1, "a", 10)];
        let now = [note(3, "a", 30), note(1, "a", 10), note(2, "b", 20)];
        let new: Vec<u32> = arrived(&before, &now).iter().map(|n| n.id).collect();
        assert_eq!(new, [2, 3]);
        assert!(unread(&now, &ids(&before)));
        assert!(!unread(&before, &ids(&now)));
    }

    #[test]
    fn takes_only_local_pictures() {
        let local = Path::new("C:\\Users\\a\\AppData\\Local");
        let at = |source: &str| image_path(source, local, "App_1");
        assert_eq!(
            at("file:///C:/Temp/a%20b.png"),
            Some(PathBuf::from("C:\\Temp\\a b.png"))
        );
        assert_eq!(at("D:\\x.png"), Some(PathBuf::from("D:\\x.png")));
        assert_eq!(
            at("ms-appdata:///local/pics/c.png"),
            Some(local.join("Packages\\App_1\\LocalState\\pics\\c.png"))
        );
        assert_eq!(at("https://example.com/a.png"), None);
        assert_eq!(at("file://server/share/a.png"), None);
        assert_eq!(at("\\\\server\\share\\a.png"), None);
        assert_eq!(at("file:///C:/a/%2E%2E/b.png"), None);
        assert_eq!(image_path("ms-appdata:///local/c.png", local, ""), None);
    }

    #[test]
    fn says_how_long_ago() {
        let created = (EPOCH + 1_000_000) * 10_000_000;
        assert_eq!(ago(created, 1_000_030), "now");
        assert_eq!(ago(created, 1_000_300), "5m");
        assert_eq!(ago(created, 1_007_200), "2h");
        assert_eq!(ago(created, 1_200_000), "2d");
    }

    #[test]
    fn splits_a_toast_into_title_and_body() {
        let texts = ["Ann".to_owned(), "two\nlines".to_owned(), String::new()];
        assert_eq!(lines(&texts), ("Ann".to_owned(), "two lines".to_owned()));
        assert_eq!(lines(&[]), (String::new(), String::new()));
    }

    #[test]
    fn removed_ones_leave_at_once() {
        let inbox = Inbox::Listed(Arc::new(vec![note(1, "a", 1), note(2, "a", 2)]));
        let left = inbox.without(&BTreeSet::from([1]));
        assert_eq!(ids(left.list()), BTreeSet::from([2]));
        assert_eq!(Inbox::Denied.without(&BTreeSet::from([1])), Inbox::Denied);
    }

    #[test]
    fn the_phone_joins_the_inbox() {
        assert_eq!(with_phone(None, Vec::new()), None);
        let denied = with_phone(Some(Inbox::Denied), Vec::new());
        assert_eq!(denied, Some(Inbox::Denied));
        let ours = Inbox::Listed(Arc::new(vec![note(1, "a", 1)]));
        let both = with_phone(Some(ours), vec![note(1, "a", 1)]);
        assert_eq!(both.unwrap().list().len(), 2);
        let phone = with_phone(Some(Inbox::Unpackaged), vec![note(1, "a", 1)]);
        assert_eq!(phone.unwrap().list().len(), 1);
    }
}
