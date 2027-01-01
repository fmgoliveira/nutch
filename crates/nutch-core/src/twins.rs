//! Messages that both this PC and the linked phone tell of (D58).
//!
//! Recent notifications of both sides are remembered, also after they leave
//! their lists, and paired one to one. Only hashes are kept, never text.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::notifications::{self, Notification};
use crate::phone::{self, Phones};

/// How far apart the two times of one message may be (100 ns).
const WINDOW: u64 = 120 * 10_000_000;

/// Entries kept of each side. Listed ones are kept beyond it.
const MOST: usize = 200;

/// Words that tell an app's editions apart, not the apps.
const EDITIONS: [&str; 5] = ["microsoft", "desktop", "beta", "for", "windows"];

#[derive(Debug)]
struct Entry {
    /// Its own number, which never comes again.
    seq: u64,
    /// The Windows id, or the phone's `number`.
    id: u32,
    /// Tells whether this is the one seen before.
    same: u64,
    /// What the other side must have one of.
    keys: [Option<u64>; 2],
    /// Since 1601, in 100 ns.
    at: i64,
    /// The `seq` of the other side's entry for the same message.
    twin: Option<u64>,
    /// A popup or an open view has shown it.
    told: bool,
    /// In the list last seen.
    listed: bool,
}

#[derive(Debug, Default)]
pub struct Twins {
    pc: Vec<Entry>,
    phone: Vec<Entry>,
    last: u64,
}

impl Twins {
    /// Records what both sides list now, pairs them, and gives the numbers
    /// of the phone's notifications to leave out of the Inbox.
    pub fn see(&mut self, pc: &[Notification], phones: &Phones) -> BTreeSet<u32> {
        for entry in self.pc.iter_mut().chain(&mut self.phone) {
            entry.listed = false;
        }
        for n in pc {
            let same = hash((&n.app, &n.title, &n.body));
            let mut known = self.pc.iter_mut().rev();
            match known.find(|e| e.id == n.id && e.same == same) {
                Some(entry) => entry.listed = true,
                None => {
                    let key = key(&n.app_name, &n.title, &n.body).filter(|_| n.created != 0);
                    self.last += 1;
                    self.pc
                        .push(entry(self.last, n.id, same, [key, None], n.created));
                }
            }
        }
        for phone in &phones.phones {
            for n in &phone.notifications {
                let same = hash((&phone.id, &n.id, &n.title, &n.text));
                let at = notifications::since_1601(n.time);
                let mut known = self.phone.iter_mut().rev();
                // Numbers start over with the link, so the text has to agree.
                let known =
                    known.find(|e| !e.listed && e.same == same && (e.id == n.number || e.at == at));
                match known {
                    Some(entry) => {
                        entry.listed = true;
                        entry.id = n.number;
                        entry.at = at;
                    }
                    None => {
                        let keys = [
                            key(&n.app, &n.title, &n.text),
                            key(&n.app, uncounted(&n.title), &n.text),
                        ];
                        let keys = keys.map(|key| key.filter(|_| n.time != 0));
                        self.last += 1;
                        self.phone.push(entry(self.last, n.number, same, keys, at));
                    }
                }
            }
        }
        self.pair();
        trim(&mut self.pc);
        trim(&mut self.phone);
        let paired = self.phone.iter().filter(|e| e.listed && e.twin.is_some());
        paired.map(|e| e.id).collect()
    }

    fn pair(&mut self) {
        let mut waiting: Vec<&mut Entry> =
            self.phone.iter_mut().filter(|e| e.twin.is_none()).collect();
        waiting.sort_by_key(|e| (e.at, e.seq));
        for theirs in waiting {
            let ours = self
                .pc
                .iter_mut()
                .filter(|ours| ours.twin.is_none() && ours.keys[0].is_some())
                .filter(|ours| theirs.keys.contains(&ours.keys[0]))
                .filter(|ours| ours.at.abs_diff(theirs.at) <= WINDOW)
                .min_by_key(|ours| (ours.at.abs_diff(theirs.at), ours.at, ours.seq));
            if let Some(ours) = ours {
                ours.twin = Some(theirs.seq);
                theirs.twin = Some(ours.seq);
            }
        }
    }

    fn newest(&self, id: u32) -> Option<&Entry> {
        let all = self.pc.iter().chain(&self.phone);
        all.filter(|e| e.id == id).max_by_key(|e| e.seq)
    }

    /// Whether the other side's copy of `id` has been told already.
    pub fn twin_told(&self, id: u32) -> bool {
        // Windows' ids and the phone's numbers do not overlap.
        let Some(twin) = self.newest(id).and_then(|e| e.twin) else {
            return false;
        };
        let mut all = self.pc.iter().chain(&self.phone);
        all.any(|e| e.seq == twin && e.told)
    }

    /// Notes that `id` has been shown to the user.
    pub fn tell(&mut self, id: u32) {
        let phone = id >= phone::FIRST_NUMBER;
        let side = if phone { &mut self.phone } else { &mut self.pc };
        if let Some(entry) = side.iter_mut().rev().find(|e| e.id == id) {
            entry.told = true;
        }
    }

    /// The Windows id and the phone's number of each pair the phone lists.
    pub fn pairs(&self) -> Vec<(u32, u32)> {
        let listed = self.phone.iter().filter(|e| e.listed);
        listed
            .filter_map(|theirs| {
                let ours = self.pc.iter().find(|e| Some(e.seq) == theirs.twin)?;
                Some((ours.id, theirs.id))
            })
            .collect()
    }

    pub fn clear(&mut self) {
        self.pc.clear();
        self.phone.clear();
    }
}

fn entry(seq: u64, id: u32, same: u64, keys: [Option<u64>; 2], at: i64) -> Entry {
    Entry {
        seq,
        id,
        same,
        keys,
        at,
        twin: None,
        told: false,
        listed: true,
    }
}

/// Drops the oldest unlisted entries over the bound.
fn trim(side: &mut Vec<Entry>) {
    let mut over = side.len().saturating_sub(MOST);
    side.retain(|e| {
        let drop = over > 0 && !e.listed;
        over -= usize::from(drop);
        !drop
    });
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Without the marks that say which way text runs, on one line.
fn plain(text: &str) -> String {
    let marks = |c: &char| {
        matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let kept: String = text.chars().filter(|c| !marks(c)).collect();
    notifications::flat(&kept)
}

/// The same message on both sides has the same key. None where there is too
/// little to tell by.
fn key(app: &str, title: &str, body: &str) -> Option<u64> {
    let app = plain(app).to_lowercase();
    let words = app.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words
        .filter(|word| !word.is_empty() && !EDITIONS.contains(word))
        .collect();
    let body = plain(body);
    (!words.is_empty() && !body.is_empty()).then(|| hash((words, plain(title), body)))
}

/// The title without a count at its end, such as "(9 messages)" in any
/// language: one group in brackets with one number and some letters.
fn uncounted(title: &str) -> &str {
    let title = title.trim_end();
    let Some(inner) = title.strip_suffix([')', '\u{FF09}']) else {
        return title;
    };
    let Some(open) = inner.rfind(['(', '\u{FF08}']) else {
        return title;
    };
    let mut group = inner[open..].chars();
    group.next();
    let group = group.as_str();
    let numbers = group.split(|c: char| !c.is_numeric());
    let numbers = numbers.filter(|run| !run.is_empty()).count();
    let chat = inner[..open].trim_end();
    if numbers == 1 && group.chars().any(char::is_alphabetic) && !chat.is_empty() {
        chat
    } else {
        title
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::{Notification as Theirs, Phone};

    /// Milliseconds since 1970 that the messages arrive around.
    const THEN: i64 = 1_800_000_000_000;

    fn pc(id: u32, title: &str, body: &str) -> Notification {
        Notification {
            id,
            app: "Chatter.Desktop".into(),
            app_name: "Chatter Desktop".into(),
            title: title.into(),
            body: body.into(),
            created: notifications::since_1601(THEN),
            icon: None,
            avatar: None,
            round: false,
            hero: None,
        }
    }

    fn theirs(n: u32, title: &str, text: &str) -> Theirs {
        Theirs {
            id: title.into(),
            number: phone::FIRST_NUMBER + n,
            app: "Chatter".into(),
            title: title.into(),
            text: text.into(),
            time: THEN,
            clearable: true,
            silent: false,
            reply: None,
            actions: Vec::new(),
            icon: None,
        }
    }

    fn phones(list: Vec<Theirs>) -> Phones {
        Phones {
            phones: vec![Phone {
                id: "p".into(),
                notifications: list,
                ..Phone::default()
            }],
            ..Phones::default()
        }
    }

    fn number(n: u32) -> u32 {
        phone::FIRST_NUMBER + n
    }

    fn hidden(ours: &[Notification], list: Vec<Theirs>) -> usize {
        Twins::default().see(ours, &phones(list)).len()
    }

    #[test]
    fn counts_in_any_language_do_not_matter() {
        for title in [
            "Team (9 messages)",
            "Team (9 mensagens)",
            "Team\u{FF08}9\u{6761}\u{FF09}",
        ] {
            let ours = [pc(1, "Team", "Ann: hi")];
            assert_eq!(hidden(&ours, vec![theirs(1, title, "Ann: hi")]), 1);
        }
        let ours = [pc(1, "Trip (2 days)", "hi")];
        assert_eq!(hidden(&ours, vec![theirs(1, "Trip (2 days)", "hi")]), 1);
        let counted = theirs(1, "Trip (2 days) (3 messages)", "hi");
        assert_eq!(hidden(&ours, vec![counted]), 1);
    }

    #[test]
    fn marks_and_editions_do_not_matter() {
        let ours = [pc(1, "\u{2068}Ann\u{2069}", "hi")];
        assert_eq!(hidden(&ours, vec![theirs(1, "Ann", "hi")]), 1);
    }

    #[test]
    fn anything_else_stays_double() {
        let ours = [pc(1, "Team", "hello there")];
        let mut other_app = theirs(1, "Team", "hello there");
        other_app.app = "Mail".into();
        let mut late = theirs(1, "Team", "hello there");
        late.time += 121_000;
        let mut timeless = theirs(1, "Team", "hello there");
        timeless.time = 0;
        for one in [
            other_app,
            late,
            timeless,
            theirs(1, "Club", "hello there"),
            theirs(1, "Team", "hello"),
        ] {
            assert_eq!(hidden(&ours, vec![one]), 0);
        }
        let empty = [pc(1, "Team", "")];
        assert_eq!(hidden(&empty, vec![theirs(1, "Team", "")]), 0);
    }

    #[test]
    fn only_a_told_twin_silences() {
        let (ours, list) = ([pc(1, "Ann", "hi")], phones(vec![theirs(1, "Ann", "hi")]));
        let mut twins = Twins::default();
        twins.see(&ours, &list);
        assert!(!twins.twin_told(number(1)) && !twins.twin_told(1));
        twins.tell(1);
        assert!(twins.twin_told(number(1)));
        assert_eq!(twins.pairs(), [(1, number(1))]);

        let mut twins = Twins::default();
        twins.see(&[], &list);
        twins.tell(number(1));
        twins.see(&ours, &list);
        assert!(twins.twin_told(1));
    }

    #[test]
    fn a_grouped_update_is_not_hidden_by_the_one_before() {
        let mut twins = Twins::default();
        let ours = [pc(1, "Team", "a")];
        let first = phones(vec![theirs(1, "Team", "a")]);
        assert_eq!(twins.see(&ours, &first).len(), 1);
        let next = phones(vec![theirs(2, "Team", "b")]);
        assert!(twins.see(&ours, &next).is_empty());
    }

    #[test]
    fn repeats_pair_one_to_one() {
        let mut first = theirs(1, "Ann", "ok");
        first.id = "a".into();
        let mut second = theirs(2, "Ann", "ok");
        second.id = "b".into();
        let list = vec![first, second];
        let one = [pc(1, "Ann", "ok")];
        assert_eq!(hidden(&one, list.clone()), 1);
        let two = [pc(1, "Ann", "ok"), pc(2, "Ann", "ok")];
        assert_eq!(hidden(&two, list), 2);
    }

    #[test]
    fn a_replaced_one_still_pairs() {
        let mut twins = Twins::default();
        twins.see(&[], &phones(vec![theirs(1, "Ann", "hi")]));
        twins.tell(number(1));
        twins.see(&[], &phones(vec![theirs(2, "Ann", "bye")]));
        twins.see(
            &[pc(1, "Ann", "hi")],
            &phones(vec![theirs(2, "Ann", "bye")]),
        );
        assert!(twins.twin_told(1));
    }

    #[test]
    fn knows_it_again_after_a_reconnect() {
        let mut twins = Twins::default();
        twins.see(&[pc(1, "Ann", "hi")], &phones(vec![theirs(1, "Ann", "hi")]));
        twins.see(&[], &phones(Vec::new()));
        // A new number at the same time.
        let again = phones(vec![theirs(7, "Ann", "hi")]);
        assert_eq!(twins.see(&[], &again), BTreeSet::from([number(7)]));
        // The number of another.
        let other = phones(vec![theirs(7, "Ann", "new")]);
        assert!(twins.see(&[], &other).is_empty());
        // Posted again later under its number.
        let mut later = theirs(7, "Ann", "hi");
        later.time += 600_000;
        assert_eq!(twins.see(&[], &phones(vec![later])).len(), 1);
    }

    #[test]
    fn a_dismissed_pc_entry_keeps_the_phone_one_hidden() {
        let mut twins = Twins::default();
        twins.see(&[pc(1, "Ann", "hi")], &phones(Vec::new()));
        let late = phones(vec![theirs(1, "Ann", "hi")]);
        assert_eq!(twins.see(&[], &late).len(), 1);
    }

    #[test]
    fn forgets_the_oldest_but_none_that_is_listed() {
        let mut twins = Twins::default();
        let many: Vec<Notification> = (0..300).map(|id| pc(id, "Ann", "hi")).collect();
        twins.see(&many, &Phones::default());
        assert_eq!(twins.pc.len(), 300);
        twins.see(&many[299..], &Phones::default());
        assert_eq!(twins.pc.len(), MOST);
        assert!(twins.pc.iter().any(|e| e.id == 299));
        assert!(twins.pc.iter().all(|e| e.id >= 100));
    }
}
