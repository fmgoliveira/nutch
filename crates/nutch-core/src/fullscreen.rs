//! Which monitors have an app that wants the island out of the way.

use crate::config::{AppMode, Behavior};
use crate::geometry::Rect;

/// What is known about a top-level window.
#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub id: isize,
    /// File name of its executable.
    pub exe: String,
    pub rect: Rect,
    /// The desktop or the shell, which cover a monitor without being apps.
    pub shell: bool,
    /// Exclusive fullscreen or presentation, as the shell reports it.
    pub exclusive: bool,
}

/// The rule for an executable, if there is one.
pub fn rule(behavior: &Behavior, exe: &str) -> Option<AppMode> {
    behavior
        .app_rules
        .iter()
        .find(|rule| rule.exe.eq_ignore_ascii_case(exe))
        .map(|rule| rule.mode)
}

/// Whether `window`, in front on a monitor, turns the island there into the
/// strip.
pub fn strips(behavior: &Behavior, window: &WindowInfo) -> bool {
    !window.shell && rule(behavior, &window.exe) == Some(AppMode::Strip)
}

/// Whether `window`, in front on `monitor`, hides the island there. A `strip`
/// rule keeps it, even in fullscreen.
pub fn hides(behavior: &Behavior, window: &WindowInfo, monitor: Rect) -> bool {
    if window.shell {
        return false;
    }
    match rule(behavior, &window.exe) {
        Some(AppMode::Hide) => true,
        Some(AppMode::Strip | AppMode::Normal) => false,
        None => behavior.hide_in_fullscreen && (window.exclusive || window.rect == monitor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    const MONITOR: Rect = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    fn window(exe: &str, rect: Rect) -> WindowInfo {
        WindowInfo {
            id: 1,
            exe: exe.into(),
            rect,
            shell: false,
            exclusive: false,
        }
    }

    #[test]
    fn only_a_window_exactly_as_big_as_the_monitor_hides() {
        let behavior = Behavior::default();
        assert!(hides(&behavior, &window("a.exe", MONITOR), MONITOR));
        // Maximized: the frame sticks out on every side.
        let maximized = Rect {
            x: -8,
            y: -8,
            width: 1936,
            height: 1048,
        };
        assert!(!hides(&behavior, &window("a.exe", maximized), MONITOR));
        let mut desktop = window("explorer.exe", MONITOR);
        desktop.shell = true;
        assert!(!hides(&behavior, &desktop, MONITOR));
    }

    #[test]
    fn rules_and_the_setting_apply() {
        let behavior = Config::parse(
            "behavior: { app_rules: [{ exe: Game.exe, mode: strip }, \
             { exe: secret.exe, mode: hide }, { exe: ide.exe, mode: normal }] }",
        )
        .unwrap()
        .behavior;
        assert!(!hides(&behavior, &window("game.exe", MONITOR), MONITOR));
        assert!(!hides(&behavior, &window("ide.exe", MONITOR), MONITOR));
        let small = Rect {
            width: 100,
            ..MONITOR
        };
        assert!(hides(&behavior, &window("secret.exe", small), MONITOR));

        let off = Config::parse("behavior: { hide_in_fullscreen: false }")
            .unwrap()
            .behavior;
        assert!(!hides(&off, &window("a.exe", MONITOR), MONITOR));
    }

    #[test]
    fn a_strip_rule_strips_and_never_hides() {
        let behavior = Config::parse("behavior: { app_rules: [{ exe: Game.exe, mode: strip }] }")
            .unwrap()
            .behavior;
        assert!(strips(&behavior, &window("game.exe", MONITOR)));
        assert!(!hides(&behavior, &window("game.exe", MONITOR), MONITOR));
        assert!(!strips(&behavior, &window("a.exe", MONITOR)));
    }
}
