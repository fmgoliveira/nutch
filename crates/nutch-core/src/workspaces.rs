//! Workspace commands that do not depend on the window manager, and what
//! komorebi's state means in the store's terms. Pure.

use serde::Deserialize;

use crate::activity::Kind;
use crate::config::WindowManager;
use crate::store::{Workspace, WorkspaceMonitor};

/// What a click or a scroll asks of the window manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Show this workspace of the monitor `device` (such as `\\.\DISPLAY1`).
    Focus {
        device: String,
        index: usize,
        name: String,
    },
}

/// Whether what `from` says replaces what the store has from `current`.
/// Wyndow also serves GlazeWM's protocol, so while it is the source the
/// GlazeWM answers are left aside. Only the source itself can say it is gone.
pub fn accepts(current: Option<WindowManager>, from: WindowManager, online: bool) -> bool {
    match current {
        None => true,
        Some(current) if current == from => true,
        Some(current) => {
            online && !(current == WindowManager::Wyndow && from == WindowManager::Glazewm)
        }
    }
}

/// Something Wyndow said that is not about its workspaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WyndowEvent {
    /// The binding modes now on, by the names to show.
    BindingModes(Vec<String>),
    Paused(bool),
    /// The side the next window goes to (`left`, `right`, `up` or `down`),
    /// or `None` once that is used or taken away.
    Presel(Option<String>),
    /// A workspace is now scrolling, or a tree again.
    Layout {
        workspace: String,
        scroll: bool,
    },
    Scratchpad {
        name: String,
        shown: bool,
    },
    /// A reload of its config: whether it was taken, and how many errors or
    /// warnings came with it.
    Config {
        reloaded: bool,
        problems: usize,
    },
}

/// What a Wyndow event pops up.
#[derive(Debug, PartialEq, Eq)]
pub struct Popup {
    pub kind: Kind,
    /// Segoe Fluent Icons.
    pub icon: char,
    pub text: String,
    /// In the warning color.
    pub warning: bool,
}

/// `None` where there is nothing to say: a config reloaded without warnings,
/// or a presel gone, which also happens as it is used or the focus moves.
pub fn wyndow_popup(event: &WyndowEvent) -> Option<Popup> {
    let popup = |kind, icon, text: String| Popup {
        kind,
        icon,
        text,
        warning: false,
    };
    Some(match event {
        WyndowEvent::BindingModes(names) => {
            let text = if names.is_empty() {
                "Binding mode off".to_owned()
            } else {
                format!("Mode: {}", names.join(", "))
            };
            popup(Kind::WyndowBindingMode, '\u{E765}', text)
        }
        WyndowEvent::Paused(paused) => {
            let (icon, text) = if *paused {
                ('\u{E769}', "Wyndow paused")
            } else {
                ('\u{E768}', "Wyndow resumed")
            };
            popup(Kind::WyndowPaused, icon, text.to_owned())
        }
        WyndowEvent::Presel(side) => {
            let (icon, place) = match side.as_deref()? {
                "left" => ('\u{E72B}', "on the left"),
                "right" => ('\u{E72A}', "on the right"),
                "up" => ('\u{E74A}', "above"),
                "down" => ('\u{E74B}', "below"),
                _ => return None,
            };
            let text = format!("Next window {place}");
            popup(Kind::WyndowTilingDirection, icon, text)
        }
        WyndowEvent::Layout { workspace, scroll } => {
            let layout = if *scroll { "scrolling" } else { "tree" };
            let text = format!("Workspace {workspace}: {layout} layout");
            popup(Kind::WyndowLayout, '\u{E8A9}', text)
        }
        WyndowEvent::Scratchpad { name, shown } => {
            let state = if *shown { "shown" } else { "hidden" };
            let text = format!("Scratchpad {name} {state}");
            popup(Kind::WyndowScratchpad, '\u{E737}', text)
        }
        WyndowEvent::Config {
            reloaded: true,
            problems: 0,
        } => return None,
        WyndowEvent::Config { reloaded, problems } => {
            let text = if *reloaded {
                let s = if *problems == 1 { "" } else { "s" };
                format!("Wyndow config: {problems} warning{s}")
            } else {
                "Wyndow config not reloaded".to_owned()
            };
            Popup {
                warning: true,
                ..popup(Kind::WyndowConfig, '\u{E7BA}', text)
            }
        }
    })
}

/// The workspace a monitor has just switched to, by name: one that shows
/// another workspace than before. Of several, the focused one. Moving the focus
/// between monitors switches nothing.
pub fn switched<'a>(before: &[WorkspaceMonitor], after: &'a [WorkspaceMonitor]) -> Option<&'a str> {
    after
        .iter()
        .filter_map(|monitor| {
            let was = before
                .iter()
                .find(|m| m.device.eq_ignore_ascii_case(&monitor.device))?
                .workspaces
                .iter()
                .find(|w| w.displayed)?;
            monitor
                .workspaces
                .iter()
                .find(|w| w.displayed && w.name != was.name)
        })
        .max_by_key(|w| w.focused)
        .map(|w| w.name.as_str())
}

/// The command for it in Wyndow and in GlazeWM, which share the syntax.
pub fn tiling(command: &Command) -> String {
    match command {
        Command::Focus { name, .. } => format!("focus --workspace {name}"),
    }
}

/// The komorebi `SocketMessage` for it, as JSON lines for one connection.
/// `None` when the monitor is not one komorebi knows.
///
/// With komorebi's `mouse_follows_focus` on, a workspace switch would move the
/// pointer, which is not wanted for a click or a scroll on the island; it is
/// turned off around the command and back on (komorebi runs a connection's
/// lines in order).
pub fn komorebi(
    command: &Command,
    monitors: &[WorkspaceMonitor],
    mouse_follows_focus: bool,
) -> Option<String> {
    let message = match command {
        Command::Focus { device, index, .. } => {
            let monitor = monitors
                .iter()
                .position(|m| m.device.eq_ignore_ascii_case(device))?;
            serde_json::json!({ "type": "FocusMonitorWorkspaceNumber", "content": [monitor, index] })
        }
    };
    if !mouse_follows_focus {
        return Some(message.to_string());
    }
    let follow = |on: bool| serde_json::json!({ "type": "MouseFollowsFocus", "content": on });
    Some(format!("{}\n{message}\n{}", follow(false), follow(true)))
}

/// The workspaces of a monitor that are on show, with their place on the
/// monitor: all of them, or with `hide_empty` only those with windows and the
/// displayed and focused ones.
pub fn visible(
    monitor: &WorkspaceMonitor,
    hide_empty: bool,
) -> impl Iterator<Item = (usize, &Workspace)> {
    monitor
        .workspaces
        .iter()
        .enumerate()
        .filter(move |(_, w)| !hide_empty || !w.empty || w.displayed || w.focused)
}

/// How a workspace is drawn among the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The one the monitor shows.
    Displayed,
    /// One with windows, told apart only with `mark_occupied`.
    Occupied,
    /// One without windows, or any other one without `mark_occupied`.
    Rest,
}

/// How to draw `workspace`: the displayed one stands out, and with
/// `mark_occupied` so do the ones holding windows.
pub fn mark(workspace: &Workspace, mark_occupied: bool) -> Mark {
    if workspace.displayed {
        Mark::Displayed
    } else if mark_occupied && !workspace.empty {
        Mark::Occupied
    } else {
        Mark::Rest
    }
}

/// The workspace a wheel tick moves to: the one on show after (or before) the
/// displayed one, on this monitor only. At the ends it goes round with
/// `wrap`, and stops without it. With none displayed it starts at an end.
/// Gives the workspace's place on the monitor and its name; `None` when there
/// is nowhere else to go.
pub fn wheel(
    monitor: &WorkspaceMonitor,
    next: bool,
    wrap: bool,
    hide_empty: bool,
) -> Option<(usize, &str)> {
    let shown: Vec<(usize, &Workspace)> = visible(monitor, hide_empty).collect();
    let count = shown.len();
    if count < 2 {
        return None;
    }
    let target = match shown.iter().position(|(_, w)| w.displayed) {
        Some(at) if next && at + 1 < count => at + 1,
        Some(at) if !next && at > 0 => at - 1,
        Some(_) if !wrap => return None,
        Some(_) | None if next => 0,
        Some(_) | None => count - 1,
    };
    let (index, workspace) = shown[target];
    Some((index, &workspace.name))
}

/// Whether komorebi moves the pointer to what it focuses.
pub fn komorebi_mouse_follows_focus(state: &serde_json::Value) -> bool {
    state
        .get("mouse_follows_focus")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

/// One of komorebi's rings: the elements and which one is focused.
#[derive(Deserialize)]
struct Ring<T> {
    elements: Vec<T>,
    #[serde(default)]
    focused: usize,
}

#[derive(Deserialize)]
struct State {
    monitors: Ring<Monitor>,
}

#[derive(Deserialize)]
struct Monitor {
    /// Such as `DISPLAY1`.
    name: String,
    workspaces: Ring<KWorkspace>,
}

#[derive(Deserialize)]
struct KWorkspace {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    containers: Option<Ring<Container>>,
    #[serde(default)]
    monocle_container: Option<Container>,
    #[serde(default)]
    maximized_window: Option<KWindow>,
    #[serde(default)]
    floating_windows: Option<Windows>,
}

/// One of komorebi's containers: a stack of windows.
#[derive(Deserialize)]
struct Container {
    #[serde(default)]
    windows: Option<Ring<KWindow>>,
}

/// One window komorebi manages; only its handle is read.
#[derive(Deserialize)]
struct KWindow {
    #[serde(default)]
    hwnd: isize,
}

/// Floating windows: a plain list in some komorebi versions, a ring in others.
#[derive(Deserialize)]
#[serde(untagged)]
enum Windows {
    List(Vec<KWindow>),
    Ring { elements: Vec<KWindow> },
}

impl KWorkspace {
    fn floating(&self) -> &[KWindow] {
        match &self.floating_windows {
            Some(Windows::List(windows) | Windows::Ring { elements: windows }) => windows,
            None => &[],
        }
    }

    fn empty(&self) -> bool {
        self.containers
            .as_ref()
            .is_none_or(|c| c.elements.is_empty())
            && self.monocle_container.is_none()
            && self.maximized_window.is_none()
            && self.floating().is_empty()
    }

    /// The handles of every window on the workspace: tiled, in the monocle,
    /// maximized and floating.
    fn windows(&self) -> Vec<isize> {
        let stacks = self
            .containers
            .iter()
            .flat_map(|ring| &ring.elements)
            .chain(&self.monocle_container);
        stacks
            .flat_map(|container| container.windows.iter().flat_map(|ring| &ring.elements))
            .chain(&self.maximized_window)
            .chain(self.floating())
            .map(|window| window.hwnd)
            .filter(|&hwnd| hwnd != 0)
            .collect()
    }
}

/// The monitors and their workspaces in komorebi's state, which is the
/// output of `komorebic state` and the `state` of each notification.
/// Checked against komorebi 0.1.41.
pub fn komorebi_monitors(
    state: &serde_json::Value,
) -> Result<Vec<WorkspaceMonitor>, serde_json::Error> {
    let state = State::deserialize(state)?;
    let focused_monitor = state.monitors.focused;
    Ok(state
        .monitors
        .elements
        .into_iter()
        .enumerate()
        .map(|(m, monitor)| {
            let shown = monitor.workspaces.focused;
            WorkspaceMonitor {
                device: format!(r"\\.\{}", monitor.name),
                workspaces: monitor
                    .workspaces
                    .elements
                    .into_iter()
                    .enumerate()
                    .map(|(w, workspace)| Workspace {
                        empty: workspace.empty(),
                        windows: workspace.windows(),
                        // Unnamed workspaces go by their number, from 1.
                        name: workspace.name.unwrap_or_else(|| (w + 1).to_string()),
                        displayed: w == shown,
                        focused: w == shown && m == focused_monitor,
                    })
                    .collect(),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of `komorebic state` from komorebi 0.1.41 on two monitors,
    /// cut down to what is read (unknown fields are ignored).
    const STATE: &str = r#"{
      "monitors": {
        "elements": [
          { "id": 65665, "name": "DISPLAY1", "device": "GSM5BB2",
            "workspaces": { "elements": [
              { "name": "I", "containers": { "elements": [{}], "focused": 0 } },
              { "name": "II", "containers": { "elements": [], "focused": 0 } },
              { "name": null, "containers": { "elements": [], "focused": 0 } }
            ], "focused": 0 } },
          { "id": 131073, "name": "DISPLAY2", "device": "LEN66FB",
            "workspaces": { "elements": [
              { "name": "I", "containers": { "elements": [{}], "focused": 0 } },
              { "name": "II", "containers": { "elements": [{}], "focused": 0 } }
            ], "focused": 1 } }
        ],
        "focused": 0
      },
      "is_paused": false
    }"#;

    fn monitors() -> Vec<WorkspaceMonitor> {
        komorebi_monitors(&serde_json::from_str(STATE).unwrap()).unwrap()
    }

    #[test]
    fn reads_komorebi_state() {
        let monitors = monitors();
        assert_eq!(monitors.len(), 2);
        assert_eq!(monitors[0].device, r"\\.\DISPLAY1");
        let first: Vec<_> = monitors[0]
            .workspaces
            .iter()
            .map(|w| (w.name.as_str(), w.displayed, w.focused))
            .collect();
        assert_eq!(
            first,
            [("I", true, true), ("II", false, false), ("3", false, false)]
        );
        let second: Vec<_> = monitors[1]
            .workspaces
            .iter()
            .map(|w| (w.name.as_str(), w.displayed, w.focused))
            .collect();
        // Shown on its monitor, but the focus is on the other one.
        assert_eq!(second, [("I", false, false), ("II", true, false)]);
    }

    #[test]
    fn komorebi_empty_workspaces() {
        let empty = |monitor: &WorkspaceMonitor| -> Vec<bool> {
            monitor.workspaces.iter().map(|w| w.empty).collect()
        };
        let monitors = monitors();
        assert_eq!(empty(&monitors[0]), [false, true, true]);
        assert_eq!(empty(&monitors[1]), [false, false]);
        // A workspace with only a monocle, a maximized or a floating window
        // is not empty, whichever shape the floating windows come in.
        let state = serde_json::json!({ "monitors": { "elements": [
            { "name": "DISPLAY1", "workspaces": { "elements": [
                { "containers": { "elements": [] }, "monocle_container": {} },
                { "containers": { "elements": [] }, "maximized_window": {} },
                { "containers": { "elements": [] }, "floating_windows": [{}] },
                { "containers": { "elements": [] }, "floating_windows": { "elements": [{}] } },
                { "containers": { "elements": [] }, "floating_windows": [],
                  "monocle_container": null, "maximized_window": null }
            ], "focused": 0 } }
        ], "focused": 0 } });
        let monitors = komorebi_monitors(&state).unwrap();
        assert_eq!(empty(&monitors[0]), [false, false, false, false, true]);
    }

    #[test]
    fn komorebi_windows_of_each_workspace() {
        // Stacked, monocle, maximized and floating windows all count, in
        // either shape of the floating list; a missing handle is skipped.
        let state = serde_json::json!({ "monitors": { "elements": [
            { "name": "DISPLAY1", "workspaces": { "elements": [
                { "containers": { "elements": [
                    { "windows": { "elements": [{ "hwnd": 11 }, { "hwnd": 12 }], "focused": 0 } },
                    { "windows": { "elements": [{ "hwnd": 13 }] } }
                ] }, "floating_windows": [{ "hwnd": 14 }, {}] },
                { "containers": { "elements": [] },
                  "monocle_container": { "windows": { "elements": [{ "hwnd": 21 }] } },
                  "maximized_window": { "hwnd": 22 },
                  "floating_windows": { "elements": [{ "hwnd": 23 }] } },
                { "containers": { "elements": [] } }
            ], "focused": 0 } }
        ], "focused": 0 } });
        let monitors = komorebi_monitors(&state).unwrap();
        let windows: Vec<&[isize]> = monitors[0]
            .workspaces
            .iter()
            .map(|w| w.windows.as_slice())
            .collect();
        assert_eq!(windows, [&[11, 12, 13, 14][..], &[21, 22, 23], &[]]);
    }

    /// A monitor with these workspaces, `displayed` shown and the `empty`
    /// ones holding no windows.
    fn monitor(names: &[&str], displayed: usize, empty: &[usize]) -> WorkspaceMonitor {
        WorkspaceMonitor {
            device: r"\\.\DISPLAY1".into(),
            workspaces: names
                .iter()
                .enumerate()
                .map(|(i, name)| Workspace {
                    name: (*name).into(),
                    displayed: i == displayed,
                    focused: false,
                    empty: empty.contains(&i),
                    windows: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn workspaces_with_windows_are_marked_only_when_asked() {
        let m = monitor(&["1", "2", "3"], 1, &[2]);
        let marks = |on: bool| -> Vec<Mark> { m.workspaces.iter().map(|w| mark(w, on)).collect() };
        assert_eq!(marks(false), [Mark::Rest, Mark::Displayed, Mark::Rest]);
        assert_eq!(marks(true), [Mark::Occupied, Mark::Displayed, Mark::Rest]);
        // The displayed one stays displayed, empty or not.
        let empty = monitor(&["1", "2"], 0, &[0, 1]);
        assert_eq!(mark(&empty.workspaces[0], true), Mark::Displayed);
    }

    #[test]
    fn the_wheel_steps_within_the_monitor_and_wraps() {
        // 1 and 3 here, 2 on another monitor.
        let m = monitor(&["1", "3"], 0, &[]);
        assert_eq!(wheel(&m, true, true, false), Some((1, "3")));
        assert_eq!(wheel(&m, false, true, false), Some((1, "3")));
        let m = monitor(&["1", "3", "5"], 2, &[]);
        assert_eq!(wheel(&m, true, true, false), Some((0, "1")));
        assert_eq!(wheel(&m, false, true, false), Some((1, "3")));
    }

    #[test]
    fn without_wrap_the_wheel_stops_at_the_ends() {
        let m = monitor(&["1", "2", "3"], 2, &[]);
        assert_eq!(wheel(&m, true, false, false), None);
        assert_eq!(wheel(&m, false, false, false), Some((1, "2")));
        let m = monitor(&["1", "2", "3"], 0, &[]);
        assert_eq!(wheel(&m, false, false, false), None);
        assert_eq!(wheel(&m, true, false, false), Some((1, "2")));
    }

    #[test]
    fn nowhere_to_go_with_one_workspace() {
        assert_eq!(wheel(&monitor(&["1"], 0, &[]), true, true, false), None);
        assert_eq!(wheel(&monitor(&[], 0, &[]), false, true, false), None);
    }

    #[test]
    fn starts_at_an_end_when_none_is_displayed() {
        let m = monitor(&["1", "3"], 9, &[]);
        assert_eq!(wheel(&m, true, true, false), Some((0, "1")));
        assert_eq!(wheel(&m, false, true, false), Some((1, "3")));
        assert_eq!(wheel(&m, true, false, false), Some((0, "1")));
    }

    #[test]
    fn hidden_empty_workspaces_are_skipped_but_the_displayed_one_stays() {
        // 2 and 4 are empty; 3 is empty but displayed.
        let m = monitor(&["1", "2", "3", "4", "5"], 2, &[1, 2, 3]);
        let shown: Vec<_> = visible(&m, true)
            .map(|(i, w)| (i, w.name.as_str()))
            .collect();
        assert_eq!(shown, [(0, "1"), (2, "3"), (4, "5")]);
        assert_eq!(visible(&m, false).count(), 5);
        assert_eq!(wheel(&m, true, true, true), Some((4, "5")));
        assert_eq!(wheel(&m, false, true, true), Some((0, "1")));
        // Shown, they are stepped through as usual.
        assert_eq!(wheel(&m, true, true, false), Some((3, "4")));
    }

    #[test]
    fn the_focused_workspace_stays_too() {
        let mut m = monitor(&["1", "2", "3"], 0, &[1, 2]);
        m.workspaces[2].focused = true;
        let shown: Vec<_> = visible(&m, true).map(|(i, _)| i).collect();
        assert_eq!(shown, [0, 2]);
    }

    #[test]
    fn wyndow_and_glazewm_commands() {
        let focus = Command::Focus {
            device: r"\\.\DISPLAY1".into(),
            index: 2,
            name: "3".into(),
        };
        assert_eq!(tiling(&focus), "focus --workspace 3");
    }

    #[test]
    fn a_switch_is_a_monitor_showing_another_workspace() {
        let on = |device: &str, shown: usize| WorkspaceMonitor {
            device: device.into(),
            ..monitor(&["1", "2", "3"], shown, &[])
        };
        let before = [on("a", 0), on("b", 1)];
        assert_eq!(switched(&before, &before), None);
        assert_eq!(switched(&before, &[on("a", 2), on("b", 1)]), Some("3"));
        // A monitor that was not there says nothing.
        assert_eq!(switched(&before, &[on("c", 2)]), None);
        let mut after = [on("a", 2), on("b", 0)];
        after[1].workspaces[0].focused = true;
        assert_eq!(switched(&before, &after), Some("1"));
    }

    #[test]
    fn what_wyndow_events_say() {
        let text = |event| wyndow_popup(&event).map(|p| (p.text, p.warning));
        let said = |s: &str, warning| Some((s.to_owned(), warning));
        assert_eq!(
            text(WyndowEvent::BindingModes(vec!["resize".into()])),
            said("Mode: resize", false)
        );
        assert_eq!(
            text(WyndowEvent::BindingModes(Vec::new())),
            said("Binding mode off", false)
        );
        assert_eq!(
            text(WyndowEvent::Paused(true)),
            said("Wyndow paused", false)
        );
        assert_eq!(
            text(WyndowEvent::Presel(Some("down".into()))),
            said("Next window below", false)
        );
        assert_eq!(text(WyndowEvent::Presel(None)), None);
        assert_eq!(
            text(WyndowEvent::Layout {
                workspace: "2".into(),
                scroll: true
            }),
            said("Workspace 2: scrolling layout", false)
        );
        let config = |reloaded, problems| WyndowEvent::Config { reloaded, problems };
        assert_eq!(text(config(true, 0)), None);
        assert_eq!(
            text(config(true, 1)),
            said("Wyndow config: 1 warning", true)
        );
        assert_eq!(
            text(config(false, 2)),
            said("Wyndow config not reloaded", true)
        );
    }

    #[test]
    fn wyndow_wins_over_its_glazewm_stand_in() {
        use WindowManager::{Glazewm, Komorebi, Wyndow};
        assert!(accepts(None, Glazewm, true));
        assert!(accepts(Some(Glazewm), Wyndow, true));
        assert!(!accepts(Some(Wyndow), Glazewm, true));
        assert!(!accepts(Some(Wyndow), Glazewm, false));
        assert!(!accepts(Some(Komorebi), Glazewm, false));
        assert!(accepts(Some(Wyndow), Wyndow, false));
        assert!(accepts(Some(Glazewm), Komorebi, true));
    }

    #[test]
    fn komorebi_commands() {
        let monitors = monitors();
        let focus = Command::Focus {
            device: r"\\.\display2".into(),
            index: 1,
            name: "II".into(),
        };
        let json: serde_json::Value =
            serde_json::from_str(&komorebi(&focus, &monitors, false).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "type": "FocusMonitorWorkspaceNumber", "content": [1, 1] })
        );
        let unknown = Command::Focus {
            device: r"\\.\DISPLAY9".into(),
            index: 0,
            name: "I".into(),
        };
        assert_eq!(komorebi(&unknown, &monitors, false), None);
    }

    #[test]
    fn the_pointer_stays_put() {
        let monitors = monitors();
        let state: serde_json::Value = serde_json::from_str(STATE).unwrap();
        assert!(!komorebi_mouse_follows_focus(&state));
        assert!(komorebi_mouse_follows_focus(
            &serde_json::json!({ "mouse_follows_focus": true })
        ));
        let focus = Command::Focus {
            device: r"\\.\DISPLAY1".into(),
            index: 1,
            name: "II".into(),
        };
        let lines: Vec<serde_json::Value> = komorebi(&focus, &monitors, true)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            lines,
            [
                serde_json::json!({ "type": "MouseFollowsFocus", "content": false }),
                serde_json::json!({ "type": "FocusMonitorWorkspaceNumber", "content": [0, 1] }),
                serde_json::json!({ "type": "MouseFollowsFocus", "content": true }),
            ]
        );
    }
}
