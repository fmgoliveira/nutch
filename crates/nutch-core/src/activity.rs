//! Activities (short-lived island content) and the queue that decides which one
//! shows. Time is passed in as milliseconds, so this is pure.

use std::sync::Arc;

use crate::config::{ActivityOverride, Config};
use crate::media::Media;
use crate::store::Pixels;
use crate::tokens::{self, Rgb};

/// Preempted activities with less than this left are not resumed.
const WORTH_RESUMING_MS: u64 = 300;
/// A popup the pointer leaves stays at least this much longer.
const AFTER_HOLD_MS: u64 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    MediaTrackChanged,
    Volume,
    MicMute,
    Brightness,
    BluetoothConnected,
    PowerPlugged,
    PowerLow,
    ClaudeThreshold,
    /// A Claude Code session asks for permission.
    ClaudeNeedsYou,
    /// A Claude Code session finished.
    ClaudeDone,
    CallStarted,
    CallEnded,
    /// An app started to use the camera or the microphone.
    PrivacyStarted,
    /// Files were parked on the shelf, or could not be.
    ShelfAdded,
    Notification,
    /// A notification of the phone's.
    PhoneNotification,
    /// A notification with a one-time code.
    LoginCode,
    /// A screenshot was saved.
    Screenshot,
    /// A timer, a focus session or its break ran out.
    TimerDone,
    /// The phone's battery ran down to a level of `at`.
    PhoneLow,
    /// The phone rings, or a call was missed.
    PhoneCall,
    /// The phone paired, or sent or got something.
    PhoneInfo,
    /// The daily word on pending updates.
    UpdatesAvailable,
    LanguageChanged,
    /// Caps Lock, Num Lock or Insert.
    LockKeys,
    WorkspaceChanged,
    /// A Wyndow binding mode went on or off.
    WyndowBindingMode,
    /// Wyndow stopped or resumed managing windows.
    WyndowPaused,
    /// Wyndow was told where its next window goes.
    WyndowTilingDirection,
    /// A Wyndow workspace changed between its tree and scrolling layouts.
    WyndowLayout,
    /// A Wyndow scratchpad was shown or hidden.
    WyndowScratchpad,
    /// Wyndow rejected its config, or reloaded it with warnings.
    WyndowConfig,
    /// From a script widget or the hook endpoint.
    Script,
    /// Not configurable: the config itself is what failed.
    ConfigError,
}

impl Kind {
    /// Whether its popup is there to be used: it stays under the pointer
    /// instead of giving way to the island, and takes the clicks.
    pub fn is_interactive(self) -> bool {
        matches!(self, Kind::LoginCode | Kind::Screenshot | Kind::TimerDone)
    }
}

/// Where a file drag would go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DropTo {
    #[default]
    Shelf,
    /// The phone of this name.
    Phone(String),
    /// Meant for this phone, which is out of reach: the shelf takes it.
    Away(String),
}

/// What an activity shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Text(String),
    /// A script's announcement: one line, or two with a body.
    Note {
        title: String,
        body: Option<String>,
    },
    Media(Arc<Media>),
    /// A toast: the app's logo, its title and one line of text.
    Toast {
        icon: Option<Arc<Pixels>>,
        title: String,
        body: String,
    },
    /// A one-time code and who sent it; `copied` once it was clicked.
    Code {
        code: Secret,
        from: String,
        copied: bool,
    },
    /// A saved screenshot, with its picture once there is one.
    Shot {
        path: String,
        picture: Option<Arc<Pixels>>,
    },
    /// A glyph on a tile beside a title and, on a second line, a muted body.
    Card {
        icon: char,
        title: String,
        body: Option<String>,
    },
    /// The prompt of a file drag: how many files, and whether the pointer is
    /// over the island itself.
    Drop {
        files: usize,
        over: bool,
        to: DropTo,
    },
    /// What each privacy dot means, and the apps behind it.
    Uses(Vec<(crate::privacy::Sensor, String)>),
    /// A lock key and whether it is now on.
    Lock {
        name: &'static str,
        on: bool,
    },
    /// A volume or brightness bar.
    Level {
        icon: char,
        percent: u8,
    },
    /// A device that connected, with its battery if known.
    Device {
        icon: char,
        name: String,
        battery: Option<u8>,
    },
    /// An icon and a few words, centered, in `color` if it means something.
    Status {
        icon: char,
        text: String,
        color: Option<Rgb>,
    },
}

/// Text that stays out of the log.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub kind: Kind,
    pub priority: u8,
    pub duration_ms: u64,
    pub payload: Payload,
}

impl Activity {
    /// Whether its time waits while the pointer is on it. A code that was
    /// copied has nothing left to click.
    pub fn waits(&self) -> bool {
        self.kind.is_interactive() && !matches!(self.payload, Payload::Code { copied: true, .. })
    }
}

/// The settings of a kind after `activities:`; `None` if it is disabled.
pub fn rules(kind: Kind, config: &Config) -> Option<(u8, u64)> {
    let t = tokens::get();
    let ms = &t.behavior_defaults.activity_ms;
    let p = &t.behavior_defaults.activity_priority;
    let a = &config.activities;
    let none = ActivityOverride::default();
    // The defaults listed in docs/CONFIG.md.
    let (set, enabled, priority, duration): (&ActivityOverride, bool, u8, u64) = match kind {
        Kind::MediaTrackChanged => (&a.media_track_changed, true, p.media, ms.media),
        Kind::Volume => (&a.audio_volume, true, p.hud, ms.hud),
        Kind::MicMute => (&a.audio_mic_mute, true, p.hud, ms.hud),
        Kind::Brightness => (&a.display_brightness, true, p.hud, ms.hud),
        Kind::BluetoothConnected => (&a.bluetooth_connected, true, p.media, ms.default),
        Kind::PowerPlugged => (&a.power_plugged, true, p.media, 2000),
        Kind::PowerLow => (&a.power_low, true, p.warning, ms.notification),
        Kind::ClaudeThreshold => (&a.claude_threshold, true, p.notification, 3000),
        Kind::ClaudeNeedsYou => (&a.claude_needs_you, true, p.notification, 6000),
        Kind::ClaudeDone => (&a.claude_done, true, p.media, ms.default),
        Kind::CallStarted => (&a.call_started, true, p.hud, 2000),
        Kind::CallEnded => (&a.call_ended, true, p.media, 3000),
        Kind::PrivacyStarted => (&a.privacy_started, true, p.hud, 2000),
        Kind::ShelfAdded => (&a.shelf_added, true, p.media, 1500),
        Kind::Notification => (&a.notification, true, p.notification, ms.notification),
        Kind::PhoneNotification => (&a.phone_notification, true, p.notification, ms.notification),
        Kind::LoginCode => (&a.login_code, true, p.notification, 10_000),
        Kind::Screenshot => (&a.screenshot_taken, true, p.notification, 6000),
        Kind::TimerDone => (&a.timer_done, true, p.warning, 10_000),
        Kind::PhoneLow => (&a.phone_low, true, p.warning, ms.notification),
        // Long enough to look for the phone.
        Kind::PhoneCall => (&a.phone_call, true, p.warning, 10_000),
        Kind::PhoneInfo => (&a.phone_info, true, p.media, 3000),
        Kind::UpdatesAvailable => (&a.updates_available, true, p.info, ms.notification),
        Kind::LanguageChanged => (&a.language_changed, true, p.info, ms.hud),
        Kind::LockKeys => (&a.keyboard_lock_keys, true, p.hud, 2000),
        Kind::WorkspaceChanged => (&a.workspace_changed, false, p.info, ms.hud),
        Kind::WyndowBindingMode => (&a.wyndow_binding_mode, true, p.hud, ms.hud),
        Kind::WyndowPaused => (&a.wyndow_paused, true, p.hud, ms.hud),
        Kind::WyndowTilingDirection => (&a.wyndow_tiling_direction, true, p.hud, ms.hud),
        Kind::WyndowLayout => (&a.wyndow_layout, true, p.hud, ms.hud),
        Kind::WyndowScratchpad => (&a.wyndow_scratchpad, false, p.info, ms.hud),
        Kind::WyndowConfig => (&a.wyndow_config, true, p.notification, ms.notification),
        Kind::Script => (&a.script, true, p.media, ms.default),
        Kind::ConfigError => (&none, true, p.warning, ms.notification),
    };
    set.enabled.unwrap_or(enabled).then(|| {
        (
            set.priority.unwrap_or(priority),
            set.duration.map_or(duration, |d| d.as_millis()),
        )
    })
}

struct Waiting {
    activity: Activity,
    remaining_ms: u64,
    /// Larger is newer.
    order: u64,
}

struct Running {
    activity: Activity,
    ends_ms: u64,
    order: u64,
    /// The time it has left once the pointer lets it go.
    held_ms: Option<u64>,
}

impl Running {
    fn remaining(&self, now_ms: u64) -> u64 {
        let running = self.ends_ms.saturating_sub(now_ms);
        self.held_ms.unwrap_or(running)
    }
}

/// A priority queue of activities. The highest priority shows; among equals the
/// newest. A preempted one resumes with the time it had left.
#[derive(Default)]
pub struct Scheduler {
    current: Option<Running>,
    waiting: Vec<Waiting>,
    pushed: u64,
}

impl Scheduler {
    pub fn current(&self) -> Option<&Activity> {
        self.current.as_ref().map(|running| &running.activity)
    }

    /// When [`Scheduler::tick`] next changes something.
    pub fn deadline_ms(&self) -> Option<u64> {
        let running = self.current.as_ref()?;
        running.held_ms.is_none().then_some(running.ends_ms)
    }

    /// Queues an activity of `kind` if the config has it enabled.
    /// Returns whether what shows changed.
    pub fn push(&mut self, now_ms: u64, kind: Kind, payload: Payload, config: &Config) -> bool {
        self.push_for(now_ms, kind, payload, None, config)
    }

    /// [`Scheduler::push`] with its own duration instead of the configured
    /// one.
    pub fn push_for(
        &mut self,
        now_ms: u64,
        kind: Kind,
        payload: Payload,
        lasting_ms: Option<u64>,
        config: &Config,
    ) -> bool {
        let Some((priority, duration_ms)) = rules(kind, config) else {
            return false;
        };
        let duration_ms = lasting_ms.unwrap_or(duration_ms);
        let activity = Activity {
            kind,
            priority,
            duration_ms,
            payload,
        };
        self.tick(now_ms);
        self.pushed += 1;
        let order = self.pushed;
        // A newer one of the same kind replaces the older one, so a held volume
        // key is one activity that retargets.
        self.waiting.retain(|waiting| waiting.activity.kind != kind);
        let running = Running {
            ends_ms: now_ms + duration_ms,
            activity,
            order,
            held_ms: None,
        };
        match self.current.take() {
            None => self.current = Some(running),
            Some(current) if current.activity.kind == kind => self.current = Some(running),
            // Nothing takes the place of a popup that is being used.
            Some(current)
                if current.held_ms.is_none()
                    && running.activity.priority >= current.activity.priority =>
            {
                self.park(now_ms, current);
                self.current = Some(running);
            }
            Some(current) => {
                self.current = Some(current);
                self.waiting.push(Waiting {
                    remaining_ms: duration_ms,
                    activity: running.activity,
                    order,
                });
                return false;
            }
        }
        true
    }

    fn park(&mut self, now_ms: u64, running: Running) {
        let remaining_ms = running.remaining(now_ms);
        if remaining_ms >= WORTH_RESUMING_MS {
            self.waiting.push(Waiting {
                activity: running.activity,
                remaining_ms,
                order: running.order,
            });
        }
    }

    /// Drops what has expired and brings up the next one.
    /// Returns whether what shows changed.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        match &self.current {
            Some(running) if running.held_ms.is_none() && running.ends_ms <= now_ms => {}
            _ => return false,
        }
        self.advance(now_ms);
        true
    }

    /// Ends the showing or a waiting activity of `kind` now. Returns whether
    /// what shows changed.
    pub fn finish(&mut self, now_ms: u64, kind: Kind) -> bool {
        self.waiting.retain(|waiting| waiting.activity.kind != kind);
        let showing = self.current().is_some_and(|a| a.kind == kind);
        if showing {
            self.advance(now_ms);
        }
        showing
    }

    /// Stops the time of what shows, or lets it go on with at least
    /// [`AFTER_HOLD_MS`]. Returns whether that changed the deadline.
    pub fn hold(&mut self, now_ms: u64, hold: bool) -> bool {
        let Some(running) = &mut self.current else {
            return false;
        };
        match (hold, running.held_ms) {
            (true, None) => running.held_ms = Some(running.ends_ms.saturating_sub(now_ms)),
            (false, Some(left)) => {
                running.held_ms = None;
                running.ends_ms = now_ms + left.max(AFTER_HOLD_MS);
            }
            _ => return false,
        }
        true
    }

    fn advance(&mut self, now_ms: u64) {
        let next = self
            .waiting
            .iter()
            .enumerate()
            .max_by_key(|(_, w)| (w.activity.priority, w.order))
            .map(|(index, _)| index);
        self.current = next.map(|index| {
            let waiting = self.waiting.remove(index);
            Running {
                ends_ms: now_ms + waiting.remaining_ms,
                activity: waiting.activity,
                order: waiting.order,
                held_ms: None,
            }
        });
    }

    /// Replaces what the showing or a waiting activity of `kind` shows, without
    /// restarting it. Returns whether the showing one changed.
    pub fn amend(&mut self, kind: Kind, payload: Payload) -> bool {
        for waiting in &mut self.waiting {
            if waiting.activity.kind == kind {
                waiting.activity.payload = payload.clone();
            }
        }
        match &mut self.current {
            Some(running) if running.activity.kind == kind => {
                running.activity.payload = payload;
                true
            }
            _ => false,
        }
    }

    pub fn clear(&mut self) {
        self.current = None;
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(s: &mut Scheduler, now: u64, kind: Kind, text: &str) -> bool {
        s.push(now, kind, Payload::Text(text.into()), &Config::default())
    }

    fn shown(s: &Scheduler) -> Option<&str> {
        s.current().and_then(|a| match &a.payload {
            Payload::Text(text) => Some(text.as_str()),
            _ => None,
        })
    }

    #[test]
    fn higher_priority_preempts_and_the_old_one_resumes() {
        let mut s = Scheduler::default();
        assert!(push(&mut s, 0, Kind::MediaTrackChanged, "song"));
        assert!(push(&mut s, 1000, Kind::PowerLow, "battery"));
        assert_eq!(shown(&s), Some("battery"));
        assert_eq!(s.deadline_ms(), Some(5000));
        assert!(!s.tick(4999));
        assert!(s.tick(5000));
        assert_eq!(shown(&s), Some("song"));
        // 2.5 s minus the second it already showed.
        assert_eq!(s.deadline_ms(), Some(6500));
        assert!(s.tick(6500));
        assert_eq!(shown(&s), None);
    }

    #[test]
    fn a_held_popup_stays_and_nothing_takes_its_place() {
        let mut s = Scheduler::default();
        push(&mut s, 0, Kind::Screenshot, "shot");
        assert!(s.hold(5000, true));
        assert!(!s.hold(5000, true));
        assert_eq!(s.deadline_ms(), None);
        assert!(!s.tick(60_000));
        assert!(!push(&mut s, 60_000, Kind::PowerLow, "battery"));
        assert_eq!(shown(&s), Some("shot"));
        // A second was left, which is too short to come back to.
        assert!(s.hold(61_000, false));
        assert_eq!(s.deadline_ms(), Some(62_500));
        assert!(s.tick(62_500));
        assert_eq!(shown(&s), Some("battery"));
    }

    #[test]
    fn finishing_ends_one_kind_at_once() {
        let mut s = Scheduler::default();
        push(&mut s, 0, Kind::Volume, "volume");
        push(&mut s, 100, Kind::LoginCode, "code");
        s.hold(200, true);
        assert!(s.finish(300, Kind::LoginCode));
        assert_eq!(shown(&s), Some("volume"));
        assert!(!s.finish(300, Kind::Screenshot));
    }

    #[test]
    fn a_code_stays_out_of_the_log() {
        let payload = Payload::Code {
            code: Secret("482913".into()),
            from: "Bank".into(),
            copied: false,
        };
        assert!(!format!("{payload:?}").contains("482913"));
    }

    #[test]
    fn lower_priority_waits_for_its_turn_in_full() {
        let mut s = Scheduler::default();
        push(&mut s, 0, Kind::Volume, "volume");
        assert!(!push(&mut s, 100, Kind::LanguageChanged, "pt"));
        assert!(s.tick(1200));
        assert_eq!(shown(&s), Some("pt"));
        assert_eq!(s.deadline_ms(), Some(2400));
    }

    #[test]
    fn among_equals_the_newest_wins() {
        let mut s = Scheduler::default();
        push(&mut s, 0, Kind::Volume, "volume");
        assert!(push(&mut s, 100, Kind::Brightness, "brightness"));
        assert_eq!(shown(&s), Some("brightness"));
    }

    #[test]
    fn the_same_kind_retargets_instead_of_queueing() {
        let mut s = Scheduler::default();
        push(&mut s, 0, Kind::Volume, "10");
        push(&mut s, 1000, Kind::Volume, "20");
        assert_eq!(shown(&s), Some("20"));
        assert_eq!(s.deadline_ms(), Some(2200));
        assert!(s.tick(2200));
        assert_eq!(shown(&s), None);
    }

    #[test]
    fn amending_keeps_the_deadline() {
        let mut s = Scheduler::default();
        push(&mut s, 0, Kind::MediaTrackChanged, "no art yet");
        assert!(s.amend(Kind::MediaTrackChanged, Payload::Text("with art".into())));
        assert_eq!(shown(&s), Some("with art"));
        assert_eq!(s.deadline_ms(), Some(2500));
        assert!(!s.amend(Kind::Volume, Payload::Text("none".into())));
    }

    #[test]
    fn disabled_kinds_are_ignored_and_overrides_apply() {
        let mut s = Scheduler::default();
        assert!(!push(&mut s, 0, Kind::WorkspaceChanged, "ws"));
        let config = Config::parse(
            "activities: { audio.volume: { enabled: false }, language.changed: { duration: 3s, priority: 9 } }",
        )
        .unwrap();
        assert_eq!(rules(Kind::Volume, &config), None);
        assert_eq!(rules(Kind::LanguageChanged, &config), Some((9, 3000)));
    }

    #[test]
    fn defaults_match_the_documented_ones() {
        let config = Config::default();
        assert_eq!(rules(Kind::MediaTrackChanged, &config), Some((2, 2500)));
        assert_eq!(rules(Kind::Volume, &config), Some((3, 1200)));
        assert_eq!(rules(Kind::BluetoothConnected, &config), Some((2, 2500)));
        assert_eq!(rules(Kind::PowerPlugged, &config), Some((2, 2000)));
        assert_eq!(rules(Kind::PowerLow, &config), Some((5, 4000)));
        assert_eq!(rules(Kind::LanguageChanged, &config), Some((1, 1200)));
        assert_eq!(rules(Kind::LockKeys, &config), Some((3, 2000)));
        assert_eq!(rules(Kind::Script, &config), Some((2, 2500)));
    }

    #[test]
    fn a_script_can_ask_for_its_own_duration() {
        let mut s = Scheduler::default();
        let config = Config::default();
        s.push_for(
            0,
            Kind::Script,
            Payload::Text("x".into()),
            Some(9000),
            &config,
        );
        assert_eq!(s.deadline_ms(), Some(9000));
    }
}
