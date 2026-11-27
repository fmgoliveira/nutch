//! Calls (D28): which capturing process counts, and when a call starts and
//! ends. Pure.

use std::time::{Duration, Instant};

/// The call that is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// The app's name as it gives it.
    pub app: String,
    /// Its executable, for the icon.
    pub path: String,
    pub started: Instant,
    /// Every endpoint the call captures from is muted.
    pub muted: bool,
}

fn listed(list: &[String], name: &str) -> bool {
    list.iter().any(|entry| entry.eq_ignore_ascii_case(name))
}

/// Which of `lineage`, the executable names of a capturing process and then
/// its ancestors, makes it a call app: the process itself or the first
/// ancestor listed in `apps` (Teams and WhatsApp capture from a web view of
/// their own). `None` if there is none, or it is ignored.
pub fn counts(lineage: &[String], apps: &[String], ignore: &[String]) -> Option<usize> {
    if lineage.first().is_some_and(|name| listed(ignore, name)) {
        return None;
    }
    let index = lineage.iter().position(|name| listed(apps, name))?;
    (!listed(ignore, &lineage[index])).then_some(index)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Started,
    Ended { length: Duration },
}

/// Turns "a matching app is capturing" into calls: one starts after
/// `start_after` of it, and ends `end_after` after it stops.
#[derive(Debug)]
pub struct Tracker {
    start_after: Duration,
    end_after: Duration,
    /// Since when there has been capture without a break.
    capturing: Option<Instant>,
    /// Since when there has been none, during a call.
    quiet: Option<Instant>,
    /// When the call that is on began.
    since: Option<Instant>,
}

impl Tracker {
    pub fn new(start_after: Duration, end_after: Duration) -> Self {
        Self {
            start_after,
            end_after,
            capturing: None,
            quiet: None,
            since: None,
        }
    }

    /// When the call that is on began, which is when the capture did.
    pub fn since(&self) -> Option<Instant> {
        self.since
    }

    pub fn update(&mut self, now: Instant, capturing: bool) -> Option<Change> {
        if capturing {
            self.quiet = None;
            let first = *self.capturing.get_or_insert(now);
            if self.since.is_none() && now.saturating_duration_since(first) >= self.start_after {
                self.since = Some(first);
                return Some(Change::Started);
            }
            return None;
        }
        self.capturing = None;
        let since = self.since?;
        let quiet = *self.quiet.get_or_insert(now);
        if now.saturating_duration_since(quiet) < self.end_after {
            return None;
        }
        self.since = None;
        self.quiet = None;
        Some(Change::Ended {
            length: quiet.saturating_duration_since(since),
        })
    }

    /// When [`Tracker::update`] changes something with nothing else happening.
    pub fn deadline(&self) -> Option<Instant> {
        match (self.since, self.capturing, self.quiet) {
            (None, Some(first), _) => Some(first + self.start_after),
            (Some(_), _, Some(quiet)) => Some(quiet + self.end_after),
            _ => None,
        }
    }
}

/// `0:42`, `12:05`, `1:02:03`.
pub fn timer(length: Duration) -> String {
    let seconds = length.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_process_or_an_ancestor_makes_it_a_call_app() {
        let apps = names(&["ms-teams.exe", "chrome.exe"]);
        let webview = names(&["msedgewebview2.exe", "msedgewebview2.exe", "MS-Teams.exe"]);
        assert_eq!(counts(&webview, &apps, &[]), Some(2));
        assert_eq!(counts(&names(&["chrome.exe"]), &apps, &[]), Some(0));
        assert_eq!(counts(&names(&["obs64.exe"]), &apps, &[]), None);
        assert_eq!(counts(&webview, &apps, &names(&["ms-teams.exe"])), None);
        assert_eq!(
            counts(&webview, &apps, &names(&["msedgewebview2.exe"])),
            None
        );
    }

    #[test]
    fn a_call_starts_and_ends_after_its_delays() {
        let (start, end) = (Duration::from_secs(3), Duration::from_secs(2));
        let mut tracker = Tracker::new(start, end);
        let at = Instant::now();
        let after = |s| at + Duration::from_secs(s);
        // A short voice search starts nothing.
        assert_eq!(tracker.update(after(0), true), None);
        assert_eq!(tracker.deadline(), Some(after(3)));
        assert_eq!(tracker.update(after(2), false), None);
        assert_eq!(tracker.deadline(), None);

        assert_eq!(tracker.update(after(10), true), None);
        assert_eq!(tracker.update(after(13), true), Some(Change::Started));
        assert_eq!(tracker.since(), Some(after(10)));
        // A gap shorter than `end_after` does not end it.
        assert_eq!(tracker.update(after(20), false), None);
        assert_eq!(tracker.update(after(21), true), None);
        assert_eq!(tracker.update(after(30), false), None);
        assert_eq!(tracker.deadline(), Some(after(32)));
        assert_eq!(
            tracker.update(after(32), false),
            Some(Change::Ended {
                length: Duration::from_secs(20)
            })
        );
        assert_eq!(tracker.since(), None);
    }

    #[test]
    fn the_timer_reads_like_a_call() {
        let of = |s| timer(Duration::from_secs(s));
        assert_eq!([of(42), of(725), of(3723)], ["0:42", "12:05", "1:02:03"]);
    }
}
