//! Which apps use the camera and the microphone (D46): reading what Windows
//! records, what the dots show and what is worth a popup. Pure.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::call::Call;
use crate::store::Pixels;

/// An app that stops and takes a device again within this long is not news:
/// calls reopen the microphone and camera as they are joined.
const SETTLED: Duration = Duration::from_secs(10);
/// Web views capture for the app around them, which only call mode knows.
const WEB_VIEW: &str = "msedgewebview2.exe";
/// 100 ns units in a millisecond.
const TICKS: u64 = 10_000;
/// How far the start of Windows, worked out from the clock, may be off.
const SLACK: u64 = 60_000 * TICKS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    Camera,
    Microphone,
}

/// One app and what it uses right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    /// What Windows records it under.
    pub key: String,
    /// The app's name as it gives it.
    pub name: String,
    /// The executable of a desktop app, the folder of a packaged one.
    pub path: String,
    pub icon: Option<Arc<Pixels>>,
    /// Its microphone use is what call mode shows.
    pub call_app: bool,
    pub camera: bool,
    pub microphone: bool,
}

impl Use {
    fn has(&self, sensor: Sensor) -> bool {
        match sensor {
            Sensor::Camera => self.camera,
            Sensor::Microphone => self.microphone,
        }
    }

    /// Whether the chip of `call` already stands for its microphone use.
    fn in_call(&self, call: &Call) -> bool {
        let (own, other) = (self.path.to_lowercase(), call.path.to_lowercase());
        let inside = other
            .strip_prefix(&own)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'));
        (!own.is_empty() && inside) || file_name(&own) == WEB_VIEW
    }
}

/// The last part of a Windows path.
pub fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Whether a record says the device is in use: Windows writes the time it was
/// taken and, once let go, the time of that, 0 until then. A record from
/// before Windows started was left by a crash. Times are in 100 ns units.
pub fn in_use(taken: u64, released: u64, now: u64, uptime_ms: u64) -> bool {
    let booted = now.saturating_sub(uptime_ms.saturating_mul(TICKS));
    taken != 0 && released == 0 && taken.saturating_add(SLACK) >= booted
}

/// Whether the executable at `path` is the desktop app recorded as `key`,
/// which is its path with `#` for each `\`.
pub fn is_recorded_as(path: &str, key: &str) -> bool {
    path.replace('\\', "#").to_lowercase() == key.to_lowercase()
}

/// Which dots show: camera, microphone. The microphone of the call that is on
/// has the call chip.
pub fn dots(uses: &[Use], call: Option<&Call>) -> (bool, bool) {
    (
        uses.iter().any(|one| one.camera),
        uses.iter()
            .any(|one| one.microphone && !call.is_some_and(|call| one.in_call(call))),
    )
}

/// Tells new uses from ones already known.
#[derive(Debug, Default)]
pub struct Tracker {
    /// When each app was last seen with each device; `None` before the first
    /// report, which is not news.
    seen: Option<Vec<(String, Sensor, Instant)>>,
}

impl Tracker {
    /// The apps to tell about, with all that they use.
    pub fn update(&mut self, now: Instant, before: &[Use], after: &[Use]) -> Vec<Use> {
        let first = self.seen.is_none();
        let seen = self.seen.get_or_insert_default();
        // Marks one as seen now, and tells whether that is after a while.
        let mut see = |one: &Use, sensor: Sensor| {
            let known = seen
                .iter_mut()
                .find(|(key, other, _)| *key == one.key && *other == sensor);
            match known {
                Some((_, _, at)) => {
                    now.saturating_duration_since(std::mem::replace(at, now)) >= SETTLED
                }
                None => {
                    seen.push((one.key.clone(), sensor, now));
                    true
                }
            }
        };
        let sensors = [Sensor::Camera, Sensor::Microphone];
        // What was in use until this report was seen until now.
        for one in before {
            for sensor in sensors.into_iter().filter(|&sensor| one.has(sensor)) {
                see(one, sensor);
            }
        }
        let mut news = Vec::new();
        for one in after {
            let mut fresh = false;
            for sensor in sensors.into_iter().filter(|&sensor| one.has(sensor)) {
                // Call mode has a popup for its own microphone use.
                let told = sensor == Sensor::Microphone && one.call_app;
                fresh |= see(one, sensor) && !told;
            }
            if fresh && !first {
                news.push(one.clone());
            }
        }
        seen.retain(|(.., at)| now.saturating_duration_since(*at) < SETTLED);
        news
    }
}

fn devices(one: &Use) -> &'static str {
    match (one.camera, one.microphone) {
        (true, true) => "Camera and microphone",
        (true, false) => "Camera",
        _ => "Microphone",
    }
}

/// Who uses what, in the two lines of a popup; `None` if nobody does.
pub fn summary(uses: &[Use]) -> Option<(String, String)> {
    let names = |sensor| {
        uses.iter()
            .filter(|one| one.has(sensor))
            .map(|one| one.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match uses {
        [] => None,
        [one] => Some((one.name.clone(), devices(one).to_owned())),
        _ => Some(match (names(Sensor::Camera), names(Sensor::Microphone)) {
            (camera, none) if none.is_empty() => (camera, "Camera".to_owned()),
            (none, microphone) if none.is_empty() => (microphone, "Microphone".to_owned()),
            (camera, microphone) => (
                format!("Camera: {camera}"),
                format!("Microphone: {microphone}"),
            ),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn using(path: &str, camera: bool, microphone: bool) -> Use {
        Use {
            key: path.replace('\\', "#"),
            name: file_name(path).trim_end_matches(".exe").to_owned(),
            path: path.to_owned(),
            icon: None,
            call_app: false,
            camera,
            microphone,
        }
    }

    fn call(path: &str) -> Call {
        Call {
            app: String::new(),
            path: path.to_owned(),
            started: Instant::now(),
            muted: false,
        }
    }

    #[test]
    fn a_record_without_an_end_is_a_use_unless_older_than_windows() {
        let hour = 3_600_000 * TICKS;
        let (now, up) = (1000 * hour, 3_600_000);
        assert!(in_use(now - hour / 2, 0, now, up));
        assert!(!in_use(now - hour / 2, now - hour / 4, now, up));
        assert!(!in_use(now - 2 * hour, 0, now, up));
        assert!(!in_use(0, 0, now, up));
    }

    #[test]
    fn a_path_with_a_hash_still_matches_its_record() {
        let key = "C:#C##app.exe";
        assert!(is_recorded_as(r"C:\C#\App.exe", key));
        assert!(!is_recorded_as(r"C:\C#\other.exe", key));
    }

    #[test]
    fn the_call_chip_stands_for_the_microphone_of_the_call_only() {
        let chrome = using(r"C:\Chrome\chrome.exe", true, true);
        let teams = using(r"C:\WindowsApps\MSTeams_1", false, true);
        let obs = using(r"C:\OBS\obs64.exe", false, true);
        let on = |uses: &[Use], path| dots(uses, Some(&call(path)));
        assert_eq!(dots(std::slice::from_ref(&chrome), None), (true, true));
        assert_eq!(
            on(std::slice::from_ref(&chrome), r"c:\chrome\Chrome.exe"),
            (true, false)
        );
        let inside = r"C:\WindowsApps\MSTeams_1\ms-teams.exe";
        assert_eq!(on(std::slice::from_ref(&teams), inside), (false, false));
        assert_eq!(
            on(
                std::slice::from_ref(&teams),
                r"C:\WindowsApps\MSTeams_12\ms-teams.exe"
            ),
            (false, true)
        );
        assert_eq!(on(&[teams, obs], inside), (false, true));
        let web = using(r"C:\Edge\msedgewebview2.exe", false, true);
        assert_eq!(on(&[web], inside), (false, false));
    }

    #[test]
    fn only_new_uses_are_news() {
        let at = Instant::now();
        let after = |s| at + Duration::from_secs(s);
        let mut tracker = Tracker::default();
        let obs = [using("obs.exe", false, true)];
        let both = [using("obs.exe", true, true)];
        // What was on when Nutch started is not.
        assert!(tracker.update(at, &[], &obs).is_empty());
        // A second device is, long after the first.
        assert_eq!(tracker.update(after(60), &obs, &both), both);
        assert!(tracker.update(after(90), &both, &[]).is_empty());
        // Taken again at once, and then much later.
        assert!(tracker.update(after(95), &[], &both).is_empty());
        assert!(tracker.update(after(96), &both, &[]).is_empty());
        assert_eq!(tracker.update(after(120), &[], &both), both);
    }

    #[test]
    fn a_call_app_is_told_for_its_camera_only() {
        let at = Instant::now();
        let mut tracker = Tracker::default();
        tracker.update(at, &[], &[]);
        let mut teams = using("teams.exe", false, true);
        teams.call_app = true;
        let quiet = [teams.clone()];
        assert!(tracker.update(at, &[], &quiet).is_empty());
        teams.camera = true;
        assert_eq!(tracker.update(at, &quiet, &[teams.clone()]), [teams]);
    }

    #[test]
    fn a_popup_says_who_uses_what() {
        let line = |title: &str, body: &str| Some((title.to_owned(), body.to_owned()));
        let zoom = using("Zoom.exe", true, true);
        let obs = using("OBS.exe", false, true);
        assert_eq!(summary(&[]), None);
        assert_eq!(
            summary(std::slice::from_ref(&zoom)),
            line("Zoom", "Camera and microphone")
        );
        assert_eq!(
            summary(&[zoom, obs.clone()]),
            line("Camera: Zoom", "Microphone: Zoom, OBS")
        );
        let voice = using("Voice.exe", false, true);
        assert_eq!(summary(&[obs, voice]), line("OBS, Voice", "Microphone"));
    }
}
