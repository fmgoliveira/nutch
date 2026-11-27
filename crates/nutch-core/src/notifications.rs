//! The notifications in Windows' notification center, as the Inbox shows them.

use std::collections::BTreeSet;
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
    pub icon: Option<Arc<Pixels>>,
}

/// What Windows lets Nutch see.
#[derive(Clone, Debug, PartialEq)]
pub enum Inbox {
    /// Access to notifications is turned off for Nutch.
    Denied,
    Listed(Arc<Vec<Notification>>),
}

impl Inbox {
    pub fn list(&self) -> &[Notification] {
        match self {
            Inbox::Denied => &[],
            Inbox::Listed(list) => list,
        }
    }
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

/// The title and the one-line body of a toast's text lines.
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
fn flat(text: &str) -> String {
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
    fn splits_a_toast_into_title_and_body() {
        let texts = ["Ann".to_owned(), "two\nlines".to_owned(), String::new()];
        assert_eq!(lines(&texts), ("Ann".to_owned(), "two lines".to_owned()));
        assert_eq!(lines(&[]), (String::new(), String::new()));
    }
}
