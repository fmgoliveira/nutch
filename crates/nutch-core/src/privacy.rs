//! Which apps use the camera and the microphone (D46): who is behind a
//! process, what the dots show and what is worth a popup. Pure.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::call::Call;
use crate::store::Pixels;

/// An app that stops and takes a device again within this long is not news:
/// calls reopen the microphone and camera as they are joined.
const SETTLED: Duration = Duration::from_secs(10);
/// What is reported this soon after the start was on before it.
const STARTING: Duration = Duration::from_secs(2);
/// Web views capture for the app around them.
const WEB_VIEW: &str = "msedgewebview2.exe";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    Camera,
    Microphone,
}

impl Sensor {
    pub fn name(self) -> &'static str {
        match self {
            Sensor::Camera => "Camera",
            Sensor::Microphone => "Microphone",
        }
    }
}

/// An app that uses a device.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Its name as it gives it.
    pub name: String,
    /// Its executable.
    pub path: String,
    /// The logo of a packaged app. A desktop app's icon is read from its
    /// executable, only once it is shown.
    pub icon: Option<Arc<Pixels>>,
    /// Its microphone use is what call mode shows.
    pub call_app: bool,
}

/// One app and what it uses right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub app: App,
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

    fn set(&mut self, sensor: Sensor, on: bool) {
        match sensor {
            Sensor::Camera => self.camera = on,
            Sensor::Microphone => self.microphone = on,
        }
    }

    /// Whether the chip of `call` already stands for its microphone use.
    fn in_call(&self, call: &Call) -> bool {
        self.app.path.eq_ignore_ascii_case(&call.path)
    }
}

/// `uses` once `apps` are the ones using `sensor`.
pub fn merge(uses: &[Use], sensor: Sensor, apps: Vec<App>) -> Vec<Use> {
    let mut merged = uses.to_vec();
    merged.iter_mut().for_each(|one| one.set(sensor, false));
    for app in apps {
        let known = merged
            .iter_mut()
            .find(|one| one.app.path.eq_ignore_ascii_case(&app.path));
        match known {
            Some(one) => one.set(sensor, true),
            None => merged.push(Use {
                app,
                camera: sensor == Sensor::Camera,
                microphone: sensor == Sensor::Microphone,
            }),
        }
    }
    merged.retain(|one| one.camera || one.microphone);
    merged
}

/// The last part of a Windows path.
pub fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Which of `lineage`, the executable names of a process and then its
/// ancestors, is the app to name: the first that is not a web view, which
/// works for the app around it.
pub fn host(lineage: &[String]) -> usize {
    lineage
        .iter()
        .position(|name| !name.eq_ignore_ascii_case(WEB_VIEW))
        .unwrap_or(0)
}

/// Whether `ignore` lists `name`, an app's name as shown or its executable.
pub fn ignored(ignore: &[String], name: &str) -> bool {
    let name = name.trim().to_lowercase();
    ignore
        .iter()
        .any(|entry| entry.trim().to_lowercase() == name)
}

/// The full name of the package an executable is in, if it is in one.
pub fn package_of(path: &str) -> Option<&str> {
    let mut parts = path.split('\\');
    parts.find(|part| part.eq_ignore_ascii_case("WindowsApps"))?;
    // An alias in the user's own WindowsApps folder has no version.
    parts.next().filter(|name| name.matches('_').count() >= 4)
}

/// The dots to show, camera first, each with the names of its apps. The
/// microphone of the call that is on has the call chip.
pub fn dots(uses: &[Use], call: Option<&Call>) -> Vec<(Sensor, String)> {
    [Sensor::Camera, Sensor::Microphone]
        .into_iter()
        .filter_map(|sensor| {
            let told = |one: &Use| {
                sensor == Sensor::Microphone && call.is_some_and(|call| one.in_call(call))
            };
            let names: Vec<&str> = uses
                .iter()
                .filter(|one| one.has(sensor) && !told(one))
                .map(|one| one.app.name.as_str())
                .collect();
            (!names.is_empty()).then(|| (sensor, names.join(", ")))
        })
        .collect()
}

/// Tells new uses from ones already known.
#[derive(Debug)]
pub struct Tracker {
    started: Instant,
    /// When each app was last seen with each device.
    seen: Vec<(String, Sensor, Instant)>,
}

impl Tracker {
    pub fn new(now: Instant) -> Self {
        Self {
            started: now,
            seen: Vec::new(),
        }
    }

    /// The apps to tell about, with all that they use.
    pub fn update(&mut self, now: Instant, before: &[Use], after: &[Use]) -> Vec<Use> {
        let first = now.saturating_duration_since(self.started) < STARTING;
        let seen = &mut self.seen;
        // Marks one as seen now, and tells whether that is after a while.
        let mut see = |one: &Use, sensor: Sensor| {
            let known = seen
                .iter_mut()
                .find(|(path, other, _)| *path == one.app.path && *other == sensor);
            match known {
                Some((_, _, at)) => {
                    now.saturating_duration_since(std::mem::replace(at, now)) >= SETTLED
                }
                None => {
                    seen.push((one.app.path.clone(), sensor, now));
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
                let told = sensor == Sensor::Microphone && one.app.call_app;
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
            .map(|one| one.app.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match uses {
        [] => None,
        [one] => Some((one.app.name.clone(), devices(one).to_owned())),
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
            app: App {
                name: file_name(path).trim_end_matches(".exe").to_owned(),
                path: path.to_owned(),
                icon: None,
                call_app: false,
            },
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
    fn the_two_devices_of_an_app_are_one_use() {
        let zoom = using(r"C:\Zoom.exe", true, false);
        let mut other = zoom.app.clone();
        other.path = r"c:\zoom.EXE".to_owned();
        let both = merge(std::slice::from_ref(&zoom), Sensor::Microphone, vec![other]);
        assert_eq!(both, [using(r"C:\Zoom.exe", true, true)]);
        assert_eq!(merge(&both, Sensor::Microphone, Vec::new()), [zoom]);
        assert!(
            merge(
                &merge(&both, Sensor::Camera, vec![]),
                Sensor::Microphone,
                vec![]
            )
            .is_empty()
        );
    }

    #[test]
    fn a_web_view_works_for_the_app_around_it() {
        let names = |list: &[&str]| -> Vec<String> { list.iter().map(|&n| n.into()).collect() };
        let teams = names(&["msedgewebview2.exe", "MSEdgeWebView2.exe", "ms-teams.exe"]);
        assert_eq!(host(&teams), 2);
        assert_eq!(host(&names(&["obs64.exe", "steam.exe"])), 0);
        assert_eq!(host(&names(&["msedgewebview2.exe"])), 0);
    }

    #[test]
    fn an_app_is_ignored_by_its_name_or_its_executable() {
        let ignore = ["nvidia container".to_owned(), "OBS64.exe".to_owned()];
        assert!(ignored(&ignore, "NVIDIA Container"));
        assert!(ignored(&ignore, "obs64.exe"));
        // Only whole names count.
        assert!(!ignored(&ignore, "NVIDIA Broadcast"));
        assert!(!ignored(&ignore, "NVIDIA"));
        assert!(!ignored(&[], "NVIDIA Container"));
    }

    #[test]
    fn a_packaged_app_is_known_by_its_folder() {
        let name = "Microsoft.WindowsCamera_2026.2610.4.0_x64__8wekyb3d8bbwe";
        let path = format!(r"C:\Program Files\WindowsApps\{name}\WindowsCamera.exe");
        assert_eq!(package_of(&path), Some(name));
        assert_eq!(package_of(r"C:\Users\a\WindowsApps\python.exe"), None);
        assert_eq!(package_of(r"C:\OBS\obs64.exe"), None);
    }

    #[test]
    fn the_call_chip_stands_for_the_microphone_of_the_call_only() {
        let chrome = using(r"C:\Chrome\chrome.exe", true, true);
        let obs = using(r"C:\OBS\obs64.exe", false, true);
        let on = |uses: &[Use]| dots(uses, Some(&call(r"c:\chrome\Chrome.exe")));
        let camera = (Sensor::Camera, "chrome".to_owned());
        let microphone = |names: &str| (Sensor::Microphone, names.to_owned());
        let alone = std::slice::from_ref(&chrome);
        assert_eq!(dots(alone, None), [camera.clone(), microphone("chrome")]);
        assert_eq!(on(alone), std::slice::from_ref(&camera));
        let both = [chrome, obs];
        assert_eq!(on(&both), [camera.clone(), microphone("obs64")]);
        assert_eq!(dots(&both, None), [camera, microphone("chrome, obs64")]);
    }

    #[test]
    fn only_new_uses_are_news() {
        let at = Instant::now();
        let after = |s| at + Duration::from_secs(s);
        let mut tracker = Tracker::new(at);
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
        let mut tracker = Tracker::new(at);
        let at = at + Duration::from_secs(5);
        let mut teams = using("teams.exe", false, true);
        teams.app.call_app = true;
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
