//! Pairing, as a pure state machine. Both sides show the same code, so the
//! user can tell that nobody sits between them.

use std::time::Duration;

use ring::digest;

use crate::packet::Packet;

pub const PAIR: &str = "kdeconnect.pair";
/// How long the other side waits for an answer.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How long a request from the phone stays up: less than it waits.
pub const ASK_FOR: Duration = Duration::from_secs(25);
/// How far apart the two clocks may be, in seconds.
const CLOCKS: i64 = 30 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Unpaired,
    /// Asked by this computer at this time (s).
    Asked(i64),
    /// Asked by the phone at this time (s). `None` before version 8.
    AskedByPhone(Option<i64>),
    Paired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// Ask the user, showing the code.
    Ask,
    Paired,
    /// The phone no longer trusts this computer.
    Unpaired,
    Refused,
    /// The clocks are too far apart.
    Clocks,
}

pub fn request(now: i64) -> Packet {
    Packet::new(PAIR).with("pair", true).with("timestamp", now)
}

pub fn answer(yes: bool) -> Packet {
    Packet::new(PAIR).with("pair", yes)
}

/// What a pairing packet does. `now` is in seconds.
pub fn received(state: State, packet: &Packet, version: i64, now: i64) -> (State, Outcome) {
    if !packet.flag("pair") {
        return match state {
            State::Unpaired => (State::Unpaired, Outcome::Nothing),
            State::Paired => (State::Unpaired, Outcome::Unpaired),
            State::Asked(_) | State::AskedByPhone(_) => (State::Unpaired, Outcome::Refused),
        };
    }
    match state {
        State::Asked(_) => (State::Paired, Outcome::Paired),
        State::AskedByPhone(_) => (state, Outcome::Nothing),
        // One already trusted that asks again has forgotten this computer, so
        // the user decides again.
        State::Unpaired | State::Paired => {
            let at = packet.number("timestamp");
            if version >= 8 && at.is_none_or(|at| (at - now).abs() > CLOCKS) {
                return (State::Unpaired, Outcome::Clocks);
            }
            let at = at.filter(|_| version >= 8);
            (State::AskedByPhone(at), Outcome::Ask)
        }
    }
}

/// The code both sides show, from the two public keys (DER) and, from version
/// 8 on, the time of the request.
pub fn code(ours: &[u8], theirs: &[u8], at: Option<i64>) -> String {
    let (first, second) = if ours < theirs {
        (theirs, ours)
    } else {
        (ours, theirs)
    };
    let mut hash = digest::Context::new(&digest::SHA256);
    hash.update(first);
    hash.update(second);
    if let Some(at) = at {
        hash.update(at.to_string().as_bytes());
    }
    let bytes = hash.finish();
    bytes.as_ref()[..4]
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_when_the_phone_accepts() {
        let now = 1_000_000;
        let (state, outcome) = received(State::Asked(now), &answer(true), 8, now);
        assert_eq!((state, outcome), (State::Paired, Outcome::Paired));
        let (state, outcome) = received(State::Asked(now), &answer(false), 8, now);
        assert_eq!((state, outcome), (State::Unpaired, Outcome::Refused));
        let gone = received(State::Paired, &answer(false), 8, now);
        assert_eq!(gone, (State::Unpaired, Outcome::Unpaired));
    }

    #[test]
    fn asks_the_user_when_the_phone_does() {
        let now = 1_000_000;
        let asked = received(State::Unpaired, &request(now - 60), 8, now);
        assert_eq!(asked, (State::AskedByPhone(Some(now - 60)), Outcome::Ask));
        // A second request while the first is up changes nothing.
        let again = received(asked.0, &request(now), 8, now);
        assert_eq!(again, (asked.0, Outcome::Nothing));
        // A trusted phone does not get back in by itself.
        assert_eq!(
            received(State::Paired, &request(now), 8, now).1,
            Outcome::Ask
        );
    }

    #[test]
    fn refuses_clocks_too_far_apart() {
        let now = 1_000_000;
        let late = received(State::Unpaired, &request(now - 3600), 8, now);
        assert_eq!(late, (State::Unpaired, Outcome::Clocks));
        let without = received(State::Unpaired, &answer(true), 8, now);
        assert_eq!(without.1, Outcome::Clocks);
        // Version 7 has no time in it.
        let old = received(State::Unpaired, &answer(true), 7, now);
        assert_eq!(old, (State::AskedByPhone(None), Outcome::Ask));
    }

    #[test]
    fn both_sides_show_the_same_code() {
        let here = code(b"key one", b"key two", Some(5));
        assert_eq!(here, code(b"key two", b"key one", Some(5)));
        assert_ne!(here, code(b"key two", b"key one", Some(6)));
        assert_eq!(here.len(), 8);
    }
}
