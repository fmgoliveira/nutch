//! The Activities page: what pops up, for how long, and which wins.

use eframe::egui::{self, RichText, Ui};
use nutch_core::activity::{Kind, rules};
use nutch_core::config::{Activities, ActivityOverride, Config};
use nutch_core::duration::Dur;

use crate::controls::{row, section, switch};
use crate::fields::{levels, note, typed};
use crate::theme::palette;

type Field = fn(&mut Activities) -> &mut ActivityOverride;

/// Kind, its setting, name, key and icon.
const KINDS: [(Kind, Field, &str, &str, char); 33] = [
    (
        Kind::MediaTrackChanged,
        |a| &mut a.media_track_changed,
        "Media",
        "media.track_changed",
        '\u{E8D6}',
    ),
    (
        Kind::Volume,
        |a| &mut a.audio_volume,
        "Volume",
        "audio.volume",
        '\u{E767}',
    ),
    (
        Kind::MicMute,
        |a| &mut a.audio_mic_mute,
        "Microphone",
        "audio.mic_mute",
        '\u{E720}',
    ),
    (
        Kind::Brightness,
        |a| &mut a.display_brightness,
        "Brightness",
        "display.brightness",
        '\u{E706}',
    ),
    (
        Kind::BluetoothConnected,
        |a| &mut a.bluetooth_connected,
        "Bluetooth device",
        "bluetooth.connected",
        '\u{E702}',
    ),
    (
        Kind::PowerPlugged,
        |a| &mut a.power_plugged,
        "Power cable",
        "power.plugged",
        '\u{E83F}',
    ),
    (
        Kind::PowerLow,
        |a| &mut a.power_low,
        "Low battery",
        "power.low",
        '\u{E851}',
    ),
    (
        Kind::ClaudeThreshold,
        |a| &mut a.claude_threshold,
        "Claude usage",
        "claude.threshold",
        '\u{E99A}',
    ),
    (
        Kind::ClaudeNeedsYou,
        |a| &mut a.claude_needs_you,
        "Claude needs you",
        "claude.needs_you",
        '\u{E99A}',
    ),
    (
        Kind::ClaudeDone,
        |a| &mut a.claude_done,
        "Claude finished",
        "claude.done",
        '\u{E73E}',
    ),
    (
        Kind::CallStarted,
        |a| &mut a.call_started,
        "Call started",
        "call.started",
        '\u{E717}',
    ),
    (
        Kind::CallEnded,
        |a| &mut a.call_ended,
        "Call ended",
        "call.ended",
        '\u{E778}',
    ),
    (
        Kind::PrivacyStarted,
        |a| &mut a.privacy_started,
        "Camera or microphone in use",
        "privacy.started",
        '\u{E722}',
    ),
    (
        Kind::ShelfAdded,
        |a| &mut a.shelf_added,
        "Files shelved",
        "shelf.added",
        '\u{E7B8}',
    ),
    (
        Kind::PhoneNotification,
        |a| &mut a.phone_notification,
        "Phone notifications",
        "phone.notification",
        '\u{E8EA}',
    ),
    (
        Kind::PhoneLow,
        |a| &mut a.phone_low,
        "Phone battery low",
        "phone.low",
        '\u{E851}',
    ),
    (
        Kind::PhoneCall,
        |a| &mut a.phone_call,
        "Phone calls",
        "phone.call",
        '\u{E717}',
    ),
    (
        Kind::PhoneInfo,
        |a| &mut a.phone_info,
        "Phone files and linking",
        "phone.info",
        '\u{E724}',
    ),
    (
        Kind::Notification,
        |a| &mut a.notification,
        "Notifications",
        "notification",
        '\u{EA8F}',
    ),
    (
        Kind::LoginCode,
        |a| &mut a.login_code,
        "Login codes",
        "login.code",
        '\u{E8D7}',
    ),
    (
        Kind::Screenshot,
        |a| &mut a.screenshot_taken,
        "Screenshots",
        "screenshot.taken",
        '\u{E722}',
    ),
    (
        Kind::TimerDone,
        |a| &mut a.timer_done,
        "Timer",
        "timer.done",
        '\u{E916}',
    ),
    (
        Kind::UpdatesAvailable,
        |a| &mut a.updates_available,
        "Updates",
        "updates.available",
        '\u{E896}',
    ),
    (
        Kind::LanguageChanged,
        |a| &mut a.language_changed,
        "Keyboard layout",
        "language.changed",
        '\u{E765}',
    ),
    (
        Kind::LockKeys,
        |a| &mut a.keyboard_lock_keys,
        "Lock keys",
        "keyboard.lock_keys",
        '\u{E72E}',
    ),
    (
        Kind::WorkspaceChanged,
        |a| &mut a.workspace_changed,
        "Workspace switch",
        "workspace.changed",
        '\u{E8A9}',
    ),
    (
        Kind::WyndowBindingMode,
        |a| &mut a.wyndow_binding_mode,
        "Wyndow binding mode",
        "wyndow.binding_mode",
        '\u{E765}',
    ),
    (
        Kind::WyndowPaused,
        |a| &mut a.wyndow_paused,
        "Wyndow pause",
        "wyndow.paused",
        '\u{E769}',
    ),
    (
        Kind::WyndowTilingDirection,
        |a| &mut a.wyndow_tiling_direction,
        "Wyndow tiling direction",
        "wyndow.tiling_direction",
        '\u{E72A}',
    ),
    (
        Kind::WyndowLayout,
        |a| &mut a.wyndow_layout,
        "Wyndow layout",
        "wyndow.layout",
        '\u{E8A9}',
    ),
    (
        Kind::WyndowScratchpad,
        |a| &mut a.wyndow_scratchpad,
        "Wyndow scratchpad",
        "wyndow.scratchpad",
        '\u{E737}',
    ),
    (
        Kind::WyndowConfig,
        |a| &mut a.wyndow_config,
        "Wyndow config problems",
        "wyndow.config",
        '\u{E7BA}',
    ),
    (
        Kind::Script,
        |a| &mut a.script,
        "Scripts and hooks",
        "script",
        '\u{E756}',
    ),
];

/// The priority and duration a kind has when the config says nothing.
fn defaults(kind: Kind, field: Field) -> (u8, u64) {
    let mut config = Config::default();
    // A kind that is off by default still has them.
    field(&mut config.activities).enabled = Some(true);
    rules(kind, &config).unwrap_or((1, 1200))
}

pub fn page(ui: &mut Ui, config: &mut Config) {
    let low = vec![20, 10];
    let phone_low = vec![20];
    let claude = config.widgets.claude.thresholds.clone();
    for (kind, field, name, key, icon) in KINDS {
        let (priority, duration) = defaults(kind, field);
        let on_by_default = rules(kind, &Config::default()).is_some();
        let set = field(&mut config.activities);
        section(ui, "", |ui| {
            ui.push_id(key, |ui| {
                row(ui, icon, name, key, |ui| {
                    let mut on = set.enabled.unwrap_or(on_by_default);
                    if switch(ui, &mut on).changed() {
                        set.enabled = Some(on);
                    }
                });
                row(ui, '\u{E916}', "Lasts", "", |ui| {
                    let mut wanted = set.priority.unwrap_or(priority);
                    if ui
                        .add(egui::DragValue::new(&mut wanted).range(0..=9))
                        .changed()
                    {
                        set.priority = Some(wanted);
                    }
                    ui.label(RichText::new("priority").color(palette().dim));
                    let mut time = set.duration.unwrap_or(Dur::millis(duration));
                    let before = time;
                    typed(ui, "duration", &mut time, 56.0, Dur::to_string, |text| {
                        Dur::parse(text.trim()).ok()
                    });
                    if time != before {
                        set.duration = Some(time);
                    }
                });
                let at_default = match kind {
                    Kind::PowerLow => Some(&low),
                    Kind::PhoneLow => Some(&phone_low),
                    Kind::ClaudeThreshold => Some(&claude),
                    _ => None,
                };
                if let Some(default) = at_default {
                    row(ui, '\u{E7BA}', "At", "Percent, with commas", |ui| {
                        let mut at = set.at.clone().unwrap_or_else(|| default.clone());
                        let before = at.clone();
                        levels(ui, "at", &mut at);
                        if at != before {
                            set.at = Some(at);
                        }
                    });
                }
            });
        });
        ui.add_space(4.0);
    }
    note(
        ui,
        "Of two at once, the higher priority shows; among equals the newer.",
    );
}
