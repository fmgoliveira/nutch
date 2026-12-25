//! The volumes of the apps (D49): which audio sessions make one app, and the
//! order the apps are listed in.

use crate::store::{AppVolume, Level};

/// The key and name of the sounds of Windows itself.
pub const SYSTEM_KEY: &str = "system";
pub const SYSTEM_NAME: &str = "System sounds";

/// One audio session, as Windows lists it.
#[derive(Clone, Debug)]
pub struct Session {
    /// What all sessions of one app share.
    pub key: String,
    pub name: String,
    /// 0 to 1.
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
}

/// One entry per app, playing ones first, then by name, the system sounds
/// last. An app shows its loudest session, is muted when all of them are and
/// plays when any does.
pub fn group(sessions: impl IntoIterator<Item = Session>) -> Vec<AppVolume> {
    let mut apps: Vec<AppVolume> = Vec::new();
    for session in sessions {
        let percent = (session.volume * 100.0).round().clamp(0.0, 100.0) as u8;
        match apps.iter_mut().find(|app| app.key == session.key) {
            Some(app) => {
                app.level.percent = app.level.percent.max(percent);
                app.level.muted &= session.muted;
                app.playing |= session.playing;
            }
            None => apps.push(AppVolume {
                key: session.key,
                name: session.name,
                level: Level {
                    percent,
                    muted: session.muted,
                },
                playing: session.playing,
            }),
        }
    }
    apps.sort_by_cached_key(|app| {
        (
            app.key == SYSTEM_KEY,
            !app.playing,
            app.name.to_lowercase(),
            app.key.clone(),
        )
    });
    apps
}

/// `rows` in the order their keys had `before`, new ones at the end, so that
/// nothing moves from under a held slider.
pub fn keep_order<T>(mut rows: Vec<T>, before: &[String], key: impl Fn(&T) -> &str) -> Vec<T> {
    rows.sort_by_key(|row| {
        before
            .iter()
            .position(|old| old == key(row))
            .unwrap_or(before.len())
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(key: &str, volume: f32, muted: bool, playing: bool) -> Session {
        Session {
            key: key.into(),
            name: key.into(),
            volume,
            muted,
            playing,
        }
    }

    fn keys(apps: &[AppVolume]) -> Vec<&str> {
        apps.iter().map(|app| app.key.as_str()).collect()
    }

    #[test]
    fn the_sessions_of_one_app_are_one_entry() {
        let apps = group([
            session("a", 0.25, true, false),
            session("a", 0.754, false, true),
        ]);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].level.percent, 75);
        assert!(!apps[0].level.muted);
        assert!(apps[0].playing);
        let apps = group([
            session("a", 1.0, true, false),
            session("a", 1.0, true, false),
        ]);
        assert!(apps[0].level.muted);
    }

    #[test]
    fn playing_first_then_by_name_and_the_system_last() {
        let apps = group([
            session(SYSTEM_KEY, 1.0, false, true),
            session("zed", 1.0, false, true),
            session("Beta", 1.0, false, false),
            session("alpha", 1.0, false, false),
            session("mid", 1.0, false, true),
        ]);
        assert_eq!(keys(&apps), ["mid", "zed", "alpha", "Beta", SYSTEM_KEY]);
    }

    #[test]
    fn a_held_slider_keeps_the_order() {
        let before = ["b".to_owned(), "a".to_owned()];
        let rows = keep_order(vec!["new", "a", "b"], &before, |row| row);
        assert_eq!(rows, ["b", "a", "new"]);
    }
}
