//! The timer and focus mode (D54). Pure: the time is passed in, as
//! milliseconds since 1970, so that a timer goes on through sleep and restarts.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::Tick;

const SECOND: u64 = 1000;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;
/// No timer is longer than this, however often it is extended.
const LONGEST: u64 = 24 * HOUR;

/// What the time is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    #[default]
    Timer,
    Focus,
    Break,
}

/// What the Timer view and the chip ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Start(Purpose, Duration),
    Pause,
    Resume,
    /// More time on the one that runs.
    Extend(Duration),
    Stop,
}

/// Whether the time passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Over at this moment.
    Running(u64),
    /// Held with this much left.
    Paused(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub purpose: Purpose,
    /// The whole time, extensions included.
    pub length: u64,
    pub phase: Phase,
}

impl Run {
    pub fn left(&self, now: u64) -> u64 {
        match self.phase {
            // A clock set back must not make it longer than it is.
            Phase::Running(ends) => ends.saturating_sub(now).min(self.length),
            Phase::Paused(left) => left,
        }
    }

    pub fn paused(&self) -> bool {
        matches!(self.phase, Phase::Paused(_))
    }

    /// The share of the time still to go.
    pub fn fraction(&self, now: u64) -> f32 {
        (self.left(now) as f64 / self.length.max(1) as f64) as f32
    }
}

/// Do not disturb as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dnd {
    /// `None` while Windows has not said.
    pub on: Option<bool>,
    /// The "Nutch only" flavour, which keeps the popups.
    pub popups: bool,
}

/// What to make of Do not disturb; `None` leaves a part as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub on: Option<bool>,
    pub popups: Option<bool>,
}

/// What focus mode changed, and so has to put back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    pub turned_on: bool,
    /// It took the "Nutch only" flavour away.
    pub dropped_popups: bool,
}

/// The one timer there is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timer {
    pub run: Option<Run>,
    pub quiet: Option<Quiet>,
    /// The one that ran out last, until another starts.
    pub done: Option<Purpose>,
    /// Its popup is still to show.
    pub unannounced: bool,
}

/// Ends land on whole seconds, where the clock on screen ticks.
fn end(now: u64, left: u64) -> u64 {
    (now + left) / SECOND * SECOND
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis())
        .unwrap_or(LONGEST)
        .min(LONGEST)
}

impl Timer {
    /// Whether it runs or is paused.
    pub fn is_active(&self) -> bool {
        self.run.is_some()
    }

    /// Whether there is nothing worth keeping.
    pub fn is_blank(&self) -> bool {
        *self == Timer::default()
    }

    /// Carries out `command`. With `focus_dnd`, a focus session turns Do not
    /// disturb on.
    pub fn apply(&mut self, command: Command, now: u64, there: Dnd, focus_dnd: bool) -> Change {
        match command {
            Command::Start(purpose, duration) => {
                let length = millis(duration).max(SECOND);
                self.run = Some(Run {
                    purpose,
                    length,
                    phase: Phase::Running(end(now, length)),
                });
                self.done = None;
                self.unannounced = false;
                if purpose == Purpose::Focus && focus_dnd {
                    return self.hush(there);
                }
                return self.release();
            }
            Command::Pause => {
                if let Some(run) = &mut self.run {
                    run.phase = Phase::Paused(run.left(now));
                }
            }
            Command::Resume => {
                if let Some(run) = &mut self.run
                    && let Phase::Paused(left) = run.phase
                {
                    run.phase = Phase::Running(end(now, left));
                }
            }
            Command::Extend(more) => {
                if let Some(run) = &mut self.run {
                    let more = millis(more).min(LONGEST.saturating_sub(run.left(now)));
                    run.length += more;
                    run.phase = match run.phase {
                        Phase::Running(ends) => Phase::Running(ends + more),
                        Phase::Paused(left) => Phase::Paused(left + more),
                    };
                }
            }
            Command::Stop => return self.clear(),
        }
        Change::default()
    }

    /// Drops everything and puts Do not disturb back.
    pub fn clear(&mut self) -> Change {
        self.run = None;
        self.done = None;
        self.unannounced = false;
        self.release()
    }

    /// Ends the one that runs if its time is up: what it was for, and what to
    /// make of Do not disturb.
    pub fn finish(&mut self, now: u64) -> Option<(Purpose, Change)> {
        let run = self.run.filter(|run| !run.paused() && run.left(now) == 0)?;
        self.run = None;
        self.done = Some(run.purpose);
        self.unannounced = true;
        Some((run.purpose, self.release()))
    }

    /// Milliseconds until the one that runs is over.
    pub fn ends_in(&self, now: u64) -> Option<u64> {
        self.run
            .filter(|run| !run.paused())
            .map(|run| run.left(now))
    }

    /// How often the time left, as shown, changes.
    pub fn tick(&self, now: u64) -> Option<Tick> {
        let left = self.ends_in(now)?;
        // By the second already in the last minute before the hour, so that
        // the change to `mm:ss` is not missed.
        Some(if left > HOUR + MINUTE {
            Tick::Minute
        } else {
            Tick::Second
        })
    }

    /// Turns Do not disturb on in full, remembering what that changed.
    fn hush(&mut self, there: Dnd) -> Change {
        // A focus session started over another keeps what the first one found.
        if self.quiet.is_some() {
            return Change::default();
        }
        let quiet = Quiet {
            turned_on: there.on != Some(true),
            dropped_popups: there.popups,
        };
        self.quiet = (quiet != Quiet::default()).then_some(quiet);
        Change {
            on: quiet.turned_on.then_some(true),
            popups: quiet.dropped_popups.then_some(false),
        }
    }

    /// Puts back what focus changed and the user has not touched since.
    pub fn release(&mut self) -> Change {
        let quiet = self.quiet.take().unwrap_or_default();
        Change {
            on: quiet.turned_on.then_some(false),
            popups: quiet.dropped_popups.then_some(true),
        }
    }

    /// Windows says how Do not disturb is. Off means the user took over, so
    /// focus no longer turns it off. Returns whether something was forgotten.
    pub fn dnd_seen(&mut self, on: Option<bool>) -> bool {
        match &mut self.quiet {
            Some(quiet) if quiet.turned_on && on == Some(false) => {
                quiet.turned_on = false;
                true
            }
            _ => false,
        }
    }

    /// The user chose the flavour of Do not disturb, which now stands.
    pub fn popups_chosen(&mut self) -> bool {
        match &mut self.quiet {
            Some(quiet) => std::mem::take(&mut quiet.dropped_popups),
            None => false,
        }
    }
}

/// The time left as shown: `mm:ss`, or `h:mm` from an hour up. Both round up,
/// so that it reads zero only when the time is over.
pub fn clock(left: u64) -> String {
    let seconds = left.div_ceil(SECOND);
    if seconds >= 3600 {
        let minutes = seconds.div_ceil(60);
        format!("{}:{:02}", minutes / 60, minutes % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

/// A length in words: "25 min", "1 h 30 min", "45 s".
pub fn words(length: Duration) -> String {
    let seconds = length.as_secs();
    let parts = [
        (seconds / 3600, "h"),
        (seconds % 3600 / 60, "min"),
        (seconds % 60, "s"),
    ];
    let parts: Vec<String> = parts
        .iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count} {unit}"))
        .collect();
    parts.join(" ")
}

/// A part of a length that is set by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Hours,
    Minutes,
    Seconds,
}

impl Field {
    fn unit(self) -> u64 {
        match self {
            Field::Hours => HOUR,
            Field::Minutes => MINUTE,
            Field::Seconds => SECOND,
        }
    }

    /// How many digits can be typed into it: "90" and "180" minutes are fine.
    pub fn digits(self) -> usize {
        match self {
            Field::Minutes => 3,
            Field::Hours | Field::Seconds => 2,
        }
    }

    /// The part after it, round to the first.
    pub fn next(self, length: Duration) -> Field {
        match self {
            Field::Hours => Field::Minutes,
            Field::Minutes => Field::Seconds,
            Field::Seconds if millis(length) >= HOUR => Field::Hours,
            Field::Seconds => Field::Minutes,
        }
    }
}

/// A length as its parts; the hours only from one up.
pub fn fields(length: Duration) -> Vec<(Field, u64)> {
    let length = millis(length);
    let mut fields = vec![
        (Field::Minutes, length % HOUR / MINUTE),
        (Field::Seconds, length % MINUTE / SECOND),
    ];
    if length >= HOUR {
        fields.insert(0, (Field::Hours, length / HOUR));
    }
    fields
}

/// The seconds go by fives, onto the next multiple; any other number is typed.
const SECONDS_STEP: u64 = 5 * SECOND;

/// The length after `notches` of the arrows or the wheel over `field`, never
/// over a day. A step down that would leave nothing changes nothing.
pub fn stepped(length: Duration, field: Field, notches: i32) -> Duration {
    let now = millis(length);
    let step = match field {
        Field::Seconds => SECONDS_STEP,
        other => other.unit(),
    };
    let mut next = now;
    for _ in 0..notches.unsigned_abs() {
        let past = if field == Field::Seconds {
            next % step
        } else {
            0
        };
        next = if notches > 0 {
            next + step - past
        } else {
            let back = if past > 0 { past } else { step };
            match next.saturating_sub(back) {
                0 => break,
                less => less,
            }
        };
    }
    Duration::from_millis(next.min(LONGEST))
}

/// The length with `digits` typed into `field`. More than fits the field goes
/// into the larger ones: 90 minutes are an hour and a half. Nothing typed, or
/// a length of zero, changes nothing.
pub fn typed(length: Duration, field: Field, digits: &str) -> Duration {
    let Ok(count) = digits.parse::<u64>() else {
        return length;
    };
    let kept: u64 = fields(length)
        .into_iter()
        .filter(|(other, _)| *other != field)
        .map(|(other, count)| count * other.unit())
        .sum();
    match kept + count * field.unit() {
        0 => length,
        whole => Duration::from_millis(whole.min(LONGEST)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000 * SECOND;
    const OFF: Dnd = Dnd {
        on: Some(false),
        popups: false,
    };

    fn minutes(count: u64) -> Duration {
        Duration::from_secs(count * 60)
    }

    fn started(purpose: Purpose, there: Dnd) -> (Timer, Change) {
        let mut timer = Timer::default();
        let change = timer.apply(Command::Start(purpose, minutes(25)), NOW, there, true);
        (timer, change)
    }

    fn apply(timer: &mut Timer, command: Command, now: u64) -> Change {
        timer.apply(command, now, OFF, true)
    }

    fn left(timer: &Timer, now: u64) -> u64 {
        timer.run.map_or(0, |run| run.left(now))
    }

    #[test]
    fn pause_holds_the_time_and_resume_goes_on() {
        let (mut timer, _) = started(Purpose::Timer, OFF);
        apply(&mut timer, Command::Pause, NOW + 5 * MINUTE);
        assert_eq!(left(&timer, NOW + 60 * MINUTE), 20 * MINUTE);
        assert_eq!(timer.ends_in(NOW), None);
        assert_eq!(timer.tick(NOW), None);
        assert!(timer.finish(NOW + 60 * MINUTE).is_none());
        apply(&mut timer, Command::Resume, NOW + 60 * MINUTE);
        assert_eq!(timer.ends_in(NOW + 60 * MINUTE), Some(20 * MINUTE));
    }

    #[test]
    fn a_minute_more_running_or_paused() {
        let (mut timer, _) = started(Purpose::Timer, OFF);
        apply(&mut timer, Command::Extend(minutes(1)), NOW);
        assert_eq!(left(&timer, NOW), 26 * MINUTE);
        apply(&mut timer, Command::Pause, NOW);
        apply(&mut timer, Command::Extend(minutes(1)), NOW);
        assert_eq!(left(&timer, NOW), 27 * MINUTE);
        assert_eq!(timer.run.map(|run| run.fraction(NOW)), Some(1.0));
    }

    #[test]
    fn a_day_is_the_longest() {
        let (mut timer, _) = started(Purpose::Timer, OFF);
        apply(&mut timer, Command::Extend(minutes(100_000)), NOW);
        assert_eq!(left(&timer, NOW), LONGEST);
    }

    #[test]
    fn an_end_slept_through_is_noticed_at_once_and_only_once() {
        let (mut timer, _) = started(Purpose::Timer, OFF);
        assert!(timer.finish(NOW + 24 * MINUTE).is_none());
        let end = timer.finish(NOW + 300 * MINUTE);
        assert_eq!(end, Some((Purpose::Timer, Change::default())));
        assert!(timer.unannounced && !timer.is_active());
        assert!(timer.finish(NOW + 301 * MINUTE).is_none());
    }

    #[test]
    fn a_restart_goes_on_where_it_was() {
        let (timer, _) = started(Purpose::Focus, OFF);
        let saved = serde_json::to_string(&timer).unwrap_or_default();
        let mut back: Timer = serde_json::from_str(&saved).unwrap_or_default();
        assert_eq!(back, timer);
        assert_eq!(left(&back, NOW + 10 * MINUTE), 15 * MINUTE);
        let off = Change {
            on: Some(false),
            popups: None,
        };
        let end = back.finish(NOW + 25 * MINUTE);
        assert_eq!(end, Some((Purpose::Focus, off)));
    }

    #[test]
    fn focus_turns_do_not_disturb_on_and_stop_puts_it_back() {
        let (mut timer, change) = started(Purpose::Focus, OFF);
        assert_eq!(change.on, Some(true));
        assert_eq!(change.popups, None);
        assert_eq!(
            apply(&mut timer, Command::Pause, NOW),
            Change::default(),
            "a pause keeps it on"
        );
        assert_eq!(apply(&mut timer, Command::Stop, NOW).on, Some(false));
        assert!(timer.is_blank());
    }

    #[test]
    fn what_was_on_before_focus_stays_on() {
        let on = Dnd {
            on: Some(true),
            popups: false,
        };
        let (mut timer, change) = started(Purpose::Focus, on);
        assert_eq!(change, Change::default());
        assert_eq!(apply(&mut timer, Command::Stop, NOW), Change::default());
    }

    #[test]
    fn the_nutch_only_flavour_comes_back() {
        let nutch_only = Dnd {
            on: Some(true),
            popups: true,
        };
        let (mut timer, change) = started(Purpose::Focus, nutch_only);
        assert_eq!(change.popups, Some(false));
        assert_eq!(change.on, None);
        let back = apply(&mut timer, Command::Stop, NOW);
        assert_eq!((back.on, back.popups), (None, Some(true)));
    }

    #[test]
    fn what_the_user_changed_meanwhile_is_left_alone() {
        let (mut timer, _) = started(Purpose::Focus, OFF);
        assert!(!timer.dnd_seen(Some(true)));
        assert!(timer.dnd_seen(Some(false)));
        assert_eq!(apply(&mut timer, Command::Stop, NOW), Change::default());
    }

    #[test]
    fn focus_without_do_not_disturb_and_the_other_two_touch_nothing() {
        let mut timer = Timer::default();
        let start = Command::Start(Purpose::Focus, minutes(25));
        assert_eq!(timer.apply(start, NOW, OFF, false), Change::default());
        for purpose in [Purpose::Timer, Purpose::Break] {
            let (_, change) = started(purpose, OFF);
            assert_eq!(change, Change::default());
        }
    }

    #[test]
    fn minutes_tick_from_an_hour_up() {
        let mut timer = Timer::default();
        apply(&mut timer, Command::Start(Purpose::Timer, minutes(90)), NOW);
        assert_eq!(timer.tick(NOW), Some(Tick::Minute));
        assert_eq!(timer.tick(NOW + 30 * MINUTE), Some(Tick::Second));
    }

    #[test]
    fn the_time_left_reads_as_a_clock() {
        assert_eq!(clock(25 * MINUTE), "25:00");
        assert_eq!(clock(61 * SECOND - 1), "01:01");
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(HOUR), "1:00");
        assert_eq!(clock(HOUR - SECOND), "59:59");
        assert_eq!(clock(90 * MINUTE), "1:30");
    }

    #[test]
    fn lengths_read_as_words() {
        assert_eq!(words(minutes(25)), "25 min");
        assert_eq!(words(minutes(90)), "1 h 30 min");
        assert_eq!(words(Duration::from_secs(45)), "45 s");
    }

    #[test]
    fn steps_stay_within_bounds() {
        let seconds = Duration::from_secs;
        let step = stepped;
        assert_eq!(step(minutes(5), Field::Minutes, 1), minutes(6));
        assert_eq!(step(minutes(2), Field::Minutes, -3), minutes(1));
        assert_eq!(step(seconds(30), Field::Minutes, -1), seconds(30));
        assert_eq!(step(seconds(90), Field::Minutes, -1), seconds(30));
        assert_eq!(step(minutes(24 * 60), Field::Minutes, 1), minutes(24 * 60));
        assert_eq!(step(minutes(90), Field::Hours, -1), minutes(30));
        assert_eq!(step(minutes(5), Field::Seconds, -1), seconds(295));
        assert_eq!(step(seconds(12), Field::Seconds, 1), seconds(15));
        assert_eq!(step(seconds(12), Field::Seconds, -1), seconds(10));
        assert_eq!(step(seconds(55), Field::Seconds, 1), minutes(1));
        assert_eq!(step(seconds(5), Field::Seconds, -1), seconds(5));
    }

    #[test]
    fn a_typed_part_leaves_the_others() {
        let seconds = Duration::from_secs;
        assert_eq!(typed(minutes(5), Field::Seconds, "37"), seconds(337));
        assert_eq!(typed(seconds(337), Field::Minutes, "0"), seconds(37));
        assert_eq!(typed(minutes(5), Field::Minutes, "90"), minutes(90));
        assert_eq!(typed(minutes(90), Field::Hours, "2"), minutes(150));
        assert_eq!(typed(minutes(5), Field::Seconds, "90"), seconds(390));
        assert_eq!(typed(minutes(5), Field::Minutes, "0"), minutes(5));
        assert_eq!(typed(minutes(5), Field::Minutes, ""), minutes(5));
        assert_eq!(typed(minutes(5), Field::Hours, "99"), minutes(24 * 60));
    }

    #[test]
    fn hours_are_a_part_from_one_up() {
        let names = |length| -> Vec<Field> { fields(length).iter().map(|f| f.0).collect() };
        assert_eq!(names(minutes(59)), [Field::Minutes, Field::Seconds]);
        let long = fields(Duration::from_secs(3725));
        let wanted = [(Field::Hours, 1), (Field::Minutes, 2), (Field::Seconds, 5)];
        assert_eq!(long, wanted);
        assert_eq!(Field::Seconds.next(minutes(5)), Field::Minutes);
        assert_eq!(Field::Seconds.next(minutes(60)), Field::Hours);
    }
}
