//! Messages that both this PC and the linked phone tell of (D58).
//!
//! Recent notifications of both sides are remembered, also after they leave
//! their lists, and paired one to one. Only hashes are kept, but for the text
//! of one that has just arrived and has no twin yet.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::notifications::{self, Notification};
use crate::phone::{self, Phones};

/// How far apart the two times of one message may be (100 ns).
const WINDOW: u64 = 120 * 10_000_000;

/// How far apart two that differ a little may arrive (ms).
const NEAR: u64 = 10_000;

/// How long the phone's copy stays hidden after the PC's left by itself
/// (ms): an app replaces its notification here just before it does there.
const GRACE: u64 = 3_000;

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
    /// When it arrived (ms); None for what was there already.
    arrived: Option<u64>,
    /// When a PC entry left its list (ms).
    gone: Option<u64>,
    /// A PC entry that the user dismissed in Nutch.
    dismissed: bool,
    /// What the second pass compares, while it may still pair.
    loose: Option<Loose>,
}

#[derive(Debug)]
struct Loose {
    app: u64,
    /// The chat's name, and without its count.
    chats: [u64; 2],
    /// The body, and without its extra line.
    bodies: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Twins {
    pc: Vec<Entry>,
    phone: Vec<Entry>,
    last: u64,
    /// The PC's list has been seen once.
    started: bool,
}

impl Twins {
    /// Records what both sides list now and pairs them. Gives the numbers
    /// of the phone's notifications to leave out of the Inbox, and when to
    /// look again (ms). `pc` is None until Windows' list has been read.
    pub fn see(
        &mut self,
        pc: Option<&[Notification]>,
        phones: &Phones,
        now: u64,
    ) -> (BTreeSet<u32>, Option<u64>) {
        for entry in &mut self.phone {
            entry.listed = false;
        }
        if let Some(pc) = pc {
            self.see_pc(pc, now);
        }
        for phone in &phones.phones {
            for n in &phone.notifications {
                let same = hash((&phone.id, &n.id, &n.title, &n.text));
                let at = notifications::since_1601(n.time);
                let mut known = self.phone.iter_mut().rev();
                // Numbers start over with the link, so the text has to agree.
                let known =
                    known.find(|e| !e.listed && e.same == same && (e.id == n.number || e.at == at));
                if let Some(entry) = known {
                    entry.listed = true;
                    entry.id = n.number;
                    entry.at = at;
                    continue;
                }
                let titles = [n.title.as_str(), uncounted(&n.title)];
                let keys = titles.map(|title| key(&n.app, title, &n.text));
                let keys = keys.map(|key| key.filter(|_| n.time != 0));
                self.last += 1;
                let mut new = entry(self.last, n.number, same, keys, at);
                new.arrived = (!n.silent).then_some(now);
                new.loose = new
                    .arrived
                    .and_then(|_| loose(&n.app, titles, vec![plain(&n.text)]));
                self.phone.push(new);
            }
        }
        for entry in self.pc.iter_mut().chain(&mut self.phone) {
            let late = entry
                .arrived
                .is_some_and(|at| now.saturating_sub(at) > NEAR);
            if late {
                entry.loose = None;
            }
        }
        self.pair();
        self.pair_near();
        trim(&mut self.pc);
        trim(&mut self.phone);
        self.hidden(now)
    }

    fn see_pc(&mut self, pc: &[Notification], now: u64) {
        let there: Vec<bool> = self.pc.iter().map(|e| e.listed).collect();
        for entry in &mut self.pc {
            entry.listed = false;
        }
        for n in pc {
            let same = hash((&n.app, &n.title, &n.body));
            let mut known = self.pc.iter_mut().rev();
            if let Some(entry) = known.find(|e| e.id == n.id && e.same == same) {
                entry.listed = true;
                entry.gone = None;
                continue;
            }
            // Without its last line, such as one that names the account.
            let cut = n.body.rsplit_once(" \u{b7} ").map(|(body, _)| body);
            let keys = [Some(n.body.as_str()), cut]
                .map(|body| key(&n.app_name, &n.title, body?).filter(|_| n.created != 0));
            self.last += 1;
            let mut new = entry(self.last, n.id, same, keys, n.created);
            new.arrived = self.started.then_some(now);
            let bodies = std::iter::once(n.body.as_str()).chain(cut).map(plain);
            new.loose = new.arrived.and_then(|_| {
                let titles = [n.title.as_str(), n.title.as_str()];
                loose(&n.app_name, titles, bodies.collect())
            });
            self.pc.push(new);
        }
        self.started = true;
        for (entry, was) in self.pc.iter_mut().zip(there) {
            if was && !entry.listed {
                entry.gone = Some(now);
            }
        }
    }

    fn hidden(&self, now: u64) -> (BTreeSet<u32>, Option<u64>) {
        let mut hidden = BTreeSet::new();
        let mut again: Option<u64> = None;
        for theirs in self.phone.iter().filter(|e| e.listed) {
            let Some(ours) = self.pc.iter().find(|e| Some(e.seq) == theirs.twin) else {
                continue;
            };
            let until = ours.gone.map(|at| at + GRACE).filter(|until| *until > now);
            if ours.listed || ours.dismissed {
                hidden.insert(theirs.id);
            } else if let Some(until) = until {
                hidden.insert(theirs.id);
                again = Some(again.map_or(until, |at| at.min(until)));
            }
        }
        (hidden, again)
    }

    fn pair(&mut self) {
        let mut waiting: Vec<&mut Entry> =
            self.phone.iter_mut().filter(|e| e.twin.is_none()).collect();
        waiting.sort_by_key(|e| (e.at, e.seq));
        for theirs in waiting {
            let ours = self
                .pc
                .iter_mut()
                .filter(|ours| ours.twin.is_none())
                .filter(|ours| {
                    let mut keys = theirs.keys.iter().flatten();
                    keys.any(|key| ours.keys.contains(&Some(*key)))
                })
                .filter(|ours| ours.at.abs_diff(theirs.at) <= WINDOW)
                .min_by_key(|ours| (ours.at.abs_diff(theirs.at), ours.at, ours.seq));
            if let Some(ours) = ours {
                join(ours, theirs);
            }
        }
    }

    /// Pairs what differs a little but arrived together.
    fn pair_near(&mut self) {
        for theirs in self.phone.iter_mut().filter(|e| e.twin.is_none()) {
            let (Some(at), Some(said)) = (theirs.arrived, &theirs.loose) else {
                continue;
            };
            let apart = |ours: &Entry| ours.arrived.map_or(u64::MAX, |a| a.abs_diff(at));
            let ours = self
                .pc
                .iter_mut()
                .filter(|ours| ours.twin.is_none() && apart(ours) <= NEAR)
                .filter(|ours| ours.loose.as_ref().is_some_and(|l| l.matches(said)))
                .min_by_key(|ours| (apart(ours), ours.seq));
            if let Some(ours) = ours {
                join(ours, theirs);
            }
        }
    }

    /// Notes that the user dismissed these of Windows in Nutch.
    pub fn dismiss(&mut self, ids: &[u32]) {
        for id in ids {
            if let Some(entry) = self.pc.iter_mut().rev().find(|e| e.id == *id) {
                entry.dismissed = true;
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
        self.started = false;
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
        arrived: None,
        gone: None,
        dismissed: false,
        loose: None,
    }
}

fn join(ours: &mut Entry, theirs: &mut Entry) {
    ours.twin = Some(theirs.seq);
    theirs.twin = Some(ours.seq);
    ours.loose = None;
    theirs.loose = None;
}

fn loose(app: &str, titles: [&str; 2], bodies: Vec<String>) -> Option<Loose> {
    Some(Loose {
        app: hash(words(app)?),
        chats: titles.map(|title| hash(plain(title))),
        bodies,
    })
}

impl Loose {
    /// The same app and chat, and bodies that are close.
    fn matches(&self, other: &Loose) -> bool {
        self.app == other.app
            && self.chats.iter().any(|chat| other.chats.contains(chat))
            && self
                .bodies
                .iter()
                .any(|a| other.bodies.iter().any(|b| close(a, b)))
    }
}

fn letters(text: &str) -> Vec<char> {
    let kept = text.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

/// Whether two texts that differ read as one message.
fn close(a: &str, b: &str) -> bool {
    let (la, lb) = (letters(a), letters(b));
    let same = |a: &[char], b: &[char]| !a.is_empty() && a == b;
    if same(&la, &lb) {
        return true;
    }
    // The sender named another way.
    if let (Some((_, a)), Some((_, b))) = (a.split_once(": "), b.split_once(": "))
        && same(&letters(a), &letters(b))
    {
        return true;
    }
    let longer = la.len().max(lb.len());
    let shorter = la.len().min(lb.len());
    let start = la.iter().zip(&lb).take_while(|(a, b)| a == b).count();
    let end = la.iter().rev().zip(lb.iter().rev());
    let end = end.take_while(|(a, b)| a == b).count();
    let common = (start + end).min(shorter);
    let digits =
        |l: &[char]| -> Vec<char> { l.iter().copied().filter(|c| c.is_numeric()).collect() };
    longer >= 16 && common * 5 >= longer * 4 && digits(&la) == digits(&lb)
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
    let words = words(app)?;
    let body = plain(body);
    (!body.is_empty()).then(|| hash((words, plain(title), body)))
}

/// The words of an app's name that tell it apart.
fn words(app: &str) -> Option<Vec<String>> {
    let app = plain(app).to_lowercase();
    let words = app.split(|c: char| !c.is_alphanumeric());
    let words: Vec<String> = words
        .filter(|word| !word.is_empty() && !EDITIONS.contains(word))
        .map(str::to_owned)
        .collect();
    (!words.is_empty()).then_some(words)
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

    fn see(twins: &mut Twins, ours: &[Notification], list: &Phones, now: u64) -> BTreeSet<u32> {
        twins.see(Some(ours), list, now).0
    }

    /// With both listed when Nutch started, so only the exact pass runs.
    fn hidden(ours: &[Notification], mut list: Vec<Theirs>) -> usize {
        list.iter_mut().for_each(|n| n.silent = true);
        see(&mut Twins::default(), ours, &phones(list), 0).len()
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
        see(&mut twins, &ours, &list, 0);
        assert!(!twins.twin_told(number(1)) && !twins.twin_told(1));
        twins.tell(1);
        assert!(twins.twin_told(number(1)));
        assert_eq!(twins.pairs(), [(1, number(1))]);

        let mut twins = Twins::default();
        see(&mut twins, &[], &list, 0);
        twins.tell(number(1));
        see(&mut twins, &ours, &list, 0);
        assert!(twins.twin_told(1));
    }

    #[test]
    fn a_grouped_update_is_not_hidden_by_the_one_before() {
        let mut twins = Twins::default();
        let ours = [pc(1, "Team", "a")];
        let first = phones(vec![theirs(1, "Team", "a")]);
        assert_eq!(see(&mut twins, &ours, &first, 0).len(), 1);
        let next = phones(vec![theirs(2, "Team", "b")]);
        assert!(see(&mut twins, &ours, &next, 100).is_empty());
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
        see(&mut twins, &[], &phones(vec![theirs(1, "Ann", "hi")]), 0);
        twins.tell(number(1));
        let bye = phones(vec![theirs(2, "Ann", "bye")]);
        see(&mut twins, &[], &bye, 100);
        see(&mut twins, &[pc(1, "Ann", "hi")], &bye, 200);
        assert!(twins.twin_told(1));
    }

    #[test]
    fn knows_it_again_after_a_reconnect() {
        let mut twins = Twins::default();
        let ours = [pc(1, "Ann", "hi")];
        see(&mut twins, &ours, &phones(vec![theirs(1, "Ann", "hi")]), 0);
        see(&mut twins, &ours, &phones(Vec::new()), 100);
        // A new number at the same time.
        let again = phones(vec![theirs(7, "Ann", "hi")]);
        assert_eq!(
            see(&mut twins, &ours, &again, 200),
            BTreeSet::from([number(7)])
        );
        // The number of another.
        let other = phones(vec![theirs(7, "Ann", "new")]);
        assert!(see(&mut twins, &ours, &other, 300).is_empty());
        // Posted again later under its number.
        let mut later = theirs(7, "Ann", "hi");
        later.time += 600_000;
        assert_eq!(see(&mut twins, &ours, &phones(vec![later]), 400).len(), 1);
    }

    #[test]
    fn a_dismissed_pc_entry_keeps_the_phone_one_hidden() {
        let mut twins = Twins::default();
        see(&mut twins, &[pc(1, "Ann", "hi")], &phones(Vec::new()), 0);
        twins.dismiss(&[1]);
        let late = phones(vec![theirs(1, "Ann", "hi")]);
        assert_eq!(see(&mut twins, &[], &late, 60_000).len(), 1);
    }

    #[test]
    fn the_phone_one_comes_back_after_the_pc_one_left() {
        let mut twins = Twins::default();
        let list = phones(vec![theirs(1, "Ann", "hi")]);
        see(&mut twins, &[pc(1, "Ann", "hi")], &list, 0);
        twins.tell(1);
        let (hidden, again) = twins.see(Some(&[]), &list, 1_000);
        assert_eq!((hidden.len(), again), (1, Some(1_000 + GRACE)));
        assert!(see(&mut twins, &[], &list, 1_000 + GRACE).is_empty());
        assert!(twins.twin_told(number(1)));
    }

    /// An app that keeps one notification per chat on both sides, the phone's
    /// clock ahead and the first texts apart by more than marks.
    #[test]
    fn a_chat_that_replaces_its_notification() {
        let texts = [
            ("bring the red keys", "bring the *red* keys"),
            ("and the map", "and the map"),
            ("see you at the door", "see you at the door"),
            ("running late", "running late"),
        ];
        let mut twins = Twins::default();
        twins.see(Some(&[]), &Phones::default(), 0);
        let mut ours: Vec<Notification> = Vec::new();
        for (i, (here, there)) in (1..).zip(texts) {
            let now = u64::from(i) * 1_300;
            let mut said = theirs(i, "Team", there);
            said.time += 8_000 + i64::from(i) * 1_300;
            if i > 1 {
                said.title = format!("Team ({i} messages)");
            }
            let list = phones(vec![said]);
            // The phone is first for the first one, the PC after that.
            if i == 1 {
                see(&mut twins, &ours, &list, now);
                assert!(!twins.twin_told(number(i)));
                twins.tell(number(i));
            }
            let mut new = pc(i, "Team", &format!("\u{2068}{here}\u{2069}"));
            new.created += i64::from(i) * 13_000_000;
            ours = vec![new];
            if i > 1 {
                // The old phone entry stays hidden in the gap.
                let before = phones(vec![theirs(i - 1, "Team", texts[i as usize - 2].1)]);
                let mut before = before;
                before.phones[0].notifications[0].number = number(i - 1);
                let last = &mut before.phones[0].notifications[0];
                last.time += 8_000 + i64::from(i - 1) * 1_300;
                if i > 2 {
                    last.title = format!("Team ({} messages)", i - 1);
                    last.id = "Team".into();
                }
                assert_eq!(see(&mut twins, &ours, &before, now + 100).len(), 1);
                assert!(!twins.twin_told(i));
                twins.tell(i);
            }
            let hidden = see(&mut twins, &ours, &list, now + 170);
            assert_eq!(hidden, BTreeSet::from([number(i)]), "message {i}");
            // The side that came second stays silent.
            assert!(twins.twin_told(if i == 1 { i } else { number(i) }));
        }
    }

    #[test]
    fn close_ones_that_arrive_together_pair() {
        for (here, there) in [
            ("*Bring* the keys", "Bring the keys"),
            ("~ Ana: ok", "Ana Silva: ok"),
            (
                "Hey @Ana Silva can you bring the keys tomorrow morning",
                "Hey @Ana can you bring the keys tomorrow morning",
            ),
        ] {
            assert!(close(here, there), "{here}");
        }
        for (here, there) in [
            (
                "we meet by the old door at 15:00",
                "we meet by the old door at 16:00",
            ),
            ("ok", "no"),
            ("\u{1F600}", "\u{1F602}"),
        ] {
            assert!(!close(here, there), "{here}");
        }
    }

    #[test]
    fn close_ones_need_the_chat_and_to_arrive_together() {
        let run = |chat: &str, later: u64, started: bool| {
            let mut twins = Twins::default();
            if started {
                twins.see(Some(&[]), &Phones::default(), 0);
            }
            let list = phones(vec![theirs(1, chat, "*hi* all")]);
            twins.see(None, &list, 1_000);
            see(&mut twins, &[pc(1, "Team", "hi all")], &list, 1_000 + later).len()
        };
        assert_eq!(run("Team", 10_000, true), 1);
        assert_eq!(run("Club", 100, true), 0);
        assert_eq!(run("Team", 11_000, true), 0);
        assert_eq!(run("Team", 100, false), 0);
    }

    #[test]
    fn an_exact_twin_wins_over_a_close_one() {
        let mut twins = Twins::default();
        twins.see(Some(&[]), &Phones::default(), 0);
        let mut exact = pc(1, "Ann", "hi all");
        exact.created -= 600_000_000;
        let ours = [exact, pc(2, "Ann", "hi, all")];
        see(
            &mut twins,
            &ours,
            &phones(vec![theirs(1, "Ann", "hi all")]),
            100,
        );
        assert_eq!(twins.pairs(), [(1, number(1))]);
    }

    #[test]
    fn an_extra_line_does_not_matter_and_text_is_let_go() {
        let mut twins = Twins::default();
        twins.see(Some(&[]), &Phones::default(), 0);
        let ours = [pc(1, "Ann", "hi all \u{b7} Work account")];
        see(
            &mut twins,
            &ours,
            &phones(vec![theirs(1, "Ann", "hi all")]),
            100,
        );
        assert_eq!(twins.pairs().len(), 1);
        assert!(
            twins
                .pc
                .iter()
                .chain(&twins.phone)
                .all(|e| e.loose.is_none())
        );

        let alone = phones(vec![theirs(2, "Ann", "bye")]);
        see(&mut twins, &ours, &alone, 200);
        assert!(twins.phone.iter().any(|e| e.loose.is_some()));
        see(&mut twins, &ours, &alone, 201 + NEAR);
        assert!(twins.phone.iter().all(|e| e.loose.is_none()));
    }

    #[test]
    fn forgets_the_oldest_but_none_that_is_listed() {
        let mut twins = Twins::default();
        let many: Vec<Notification> = (0..300).map(|id| pc(id, "Ann", "hi")).collect();
        see(&mut twins, &many, &Phones::default(), 0);
        assert_eq!(twins.pc.len(), 300);
        see(&mut twins, &many[299..], &Phones::default(), 100);
        assert_eq!(twins.pc.len(), MOST);
        assert!(twins.pc.iter().any(|e| e.id == 299));
        assert!(twins.pc.iter().all(|e| e.id >= 100));
    }
}
