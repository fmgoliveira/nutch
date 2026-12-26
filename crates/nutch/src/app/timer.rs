//! The timer and focus mode on the UI thread (D54): its one countdown, the
//! popup and sound at the end, Do not disturb, and
//! `%LOCALAPPDATA%\nutch\timer.json`, written only when something changes.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use nutch_core::activity::{Kind, Payload};
use nutch_core::config::Config;
use nutch_core::timer::{Change, Command, Dnd, Purpose, Timer, words};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::UI::WindowsAndMessaging::KillTimer;
use windows::core::w;

use super::App;

/// One-shot controller timer for the end of the running timer.
pub const TIMER_END: usize = 14;

const TIMER: char = '\u{E916}';
const FOCUS: char = '\u{E708}';
const BREAK: char = '\u{EC32}';

/// Milliseconds since 1970, which is what a timer is kept in.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

fn file() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    Some(base.join("nutch").join("timer.json"))
}

/// Keeps `timer` for the next start, or removes the file when there is nothing
/// to keep.
fn save(timer: &Timer) {
    let Some(path) = file() else { return };
    let written = if timer.is_blank() {
        match std::fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    } else {
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| serde_json::to_string(timer).map_err(std::io::Error::other))
            .and_then(|text| nutch_core::config::file::write_atomic(&path, &text))
    };
    if let Err(err) = written {
        log::warn!("timer: cannot save: {err}");
    }
}

fn read() -> Option<Timer> {
    let text = std::fs::read_to_string(file()?).ok()?;
    serde_json::from_str(&text)
        .inspect_err(|err| log::warn!("timer: cannot read what was saved: {err}"))
        .ok()
}

/// Windows' own notification sound.
fn ring() {
    // SAFETY: the alias is a static string, and playing is asynchronous.
    let played = unsafe {
        PlaySoundW(
            w!("Notification.Default"),
            None,
            SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if !played.as_bool() {
        log::debug!("timer: no sound");
    }
}

impl App {
    /// Picks up the timer of the last run. One whose time passed meanwhile ends
    /// now.
    pub(super) fn load_timer(&mut self) {
        let Some(timer) = read() else { return };
        self.store.timer = timer;
        if !self.config.widgets.timer.enabled {
            let change = self.store.timer.clear();
            self.quiet(change);
            save(&self.store.timer);
            return;
        }
        // The flavour is not kept by Windows, so a focus session sets it again.
        if self.store.timer.quiet.is_some_and(|q| q.dropped_popups) {
            self.store.dnd_popups = false;
        }
        self.check_timer();
        // One that goes on is not on the island yet.
        self.refresh();
    }

    pub(super) fn timer_command(&mut self, command: Command) {
        let settings = &self.config.widgets.timer;
        if !settings.enabled {
            return;
        }
        let there = Dnd {
            on: self.store.dnd,
            popups: self.store.dnd_popups,
        };
        let change = self
            .store
            .timer
            .apply(command, now(), there, settings.focus_dnd);
        // What ran out before is old news now.
        self.finish_popup(Kind::TimerDone);
        self.quiet(change);
        save(&self.store.timer);
        self.arm_timer();
        self.refresh();
    }

    /// The running timer may be over: its countdown fired, or the session, the
    /// display or the clock came back.
    pub(super) fn check_timer(&mut self) {
        if !self.config.widgets.timer.enabled {
            return;
        }
        let ended = self.store.timer.finish(now());
        if let Some((_, change)) = ended {
            self.quiet(change);
            if self.config.widgets.timer.sound {
                ring();
            }
        }
        // A popup nobody can see would be lost, so it waits for the unlock.
        let announce = self.store.timer.unannounced && !self.providers.paused();
        if announce {
            self.store.timer.unannounced = false;
            self.announce_timer();
        }
        if ended.is_some() || announce {
            save(&self.store.timer);
            self.refresh();
        }
        self.arm_timer();
    }

    /// The popup of a timer that ran out was clicked.
    pub(super) fn timer_popup_used(&mut self) {
        if self.store.timer.done == Some(Purpose::Focus) {
            let rest = self.config.widgets.timer.rest.0;
            self.timer_command(Command::Start(Purpose::Break, rest));
        }
    }

    /// Before a new config takes over: what it turns off leaves no trace, and
    /// Do not disturb goes back while there is still a way to say so.
    pub(super) fn timer_reconfigured(&mut self, config: &Config) {
        let settings = &config.widgets.timer;
        let change = if !settings.enabled {
            // Fails when the countdown is not set, which is fine.
            // SAFETY: our own window.
            let _ = unsafe { KillTimer(Some(self.controller.hwnd()), TIMER_END) };
            self.finish_popup(Kind::TimerDone);
            self.store.timer.clear()
        } else if !settings.focus_dnd && self.store.timer.quiet.is_some() {
            self.store.timer.release()
        } else {
            return;
        };
        self.quiet(change);
        save(&self.store.timer);
    }

    /// Do not disturb changed, maybe by the user.
    pub(super) fn timer_saw_dnd(&mut self) {
        if self.store.timer.dnd_seen(self.store.dnd) {
            save(&self.store.timer);
        }
    }

    /// The user picked the flavour of Do not disturb.
    pub(super) fn timer_saw_flavour(&mut self) {
        if self.store.timer.popups_chosen() {
            save(&self.store.timer);
        }
    }

    fn quiet(&mut self, change: Change) {
        if let Some(popups) = change.popups {
            self.store.dnd_popups = popups;
        }
        if let Some(on) = change.on {
            match &self.commands.dnd {
                Some(dnd) => dnd.set(on),
                // Right after a start, before the provider is there.
                None => log::warn!("timer: do not disturb cannot be changed"),
            }
        }
    }

    fn announce_timer(&mut self) {
        let Some(done) = self.store.timer.done else {
            return;
        };
        let (icon, title, body) = match done {
            Purpose::Timer => (TIMER, "Timer done", None),
            Purpose::Focus => {
                let rest = words(self.config.widgets.timer.rest.0);
                (
                    FOCUS,
                    "Focus done",
                    Some(format!("Click for a {rest} break")),
                )
            }
            Purpose::Break => (BREAK, "Break over", None),
        };
        self.activity(
            Kind::TimerDone,
            Payload::Card {
                icon,
                title: title.to_owned(),
                body,
            },
        );
    }

    /// Sets the one countdown to the end of the running timer.
    fn arm_timer(&self) {
        match self.store.timer.ends_in(now()) {
            Some(wait) => self.arm(TIMER_END, wait.clamp(1, u32::MAX.into()) as u32),
            // Fails when the timer is not set, which is fine.
            None => {
                // SAFETY: our own window.
                let _ = unsafe { KillTimer(Some(self.controller.hwnd()), TIMER_END) };
            }
        }
    }
}
