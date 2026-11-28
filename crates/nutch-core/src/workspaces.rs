//! Workspace commands that do not depend on the window manager, and what
//! komorebi's state means in the store's terms. Pure.

use serde::Deserialize;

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
    Next,
    Previous,
}

/// The GlazeWM command for it, exactly as Nutch sent them before.
pub fn glazewm(command: &Command) -> String {
    match command {
        Command::Focus { name, .. } => format!("focus --workspace {name}"),
        Command::Next => "focus --next-workspace".to_owned(),
        Command::Previous => "focus --prev-workspace".to_owned(),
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
        Command::Next => serde_json::json!({ "type": "CycleFocusWorkspace", "content": "Next" }),
        Command::Previous => {
            serde_json::json!({ "type": "CycleFocusWorkspace", "content": "Previous" })
        }
    };
    if !mouse_follows_focus {
        return Some(message.to_string());
    }
    let follow = |on: bool| serde_json::json!({ "type": "MouseFollowsFocus", "content": on });
    Some(format!("{}\n{message}\n{}", follow(false), follow(true)))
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
    fn glazewm_commands_are_unchanged() {
        let focus = Command::Focus {
            device: r"\\.\DISPLAY1".into(),
            index: 2,
            name: "3".into(),
        };
        assert_eq!(glazewm(&focus), "focus --workspace 3");
        assert_eq!(glazewm(&Command::Next), "focus --next-workspace");
        assert_eq!(glazewm(&Command::Previous), "focus --prev-workspace");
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
        let next: serde_json::Value =
            serde_json::from_str(&komorebi(&Command::Next, &monitors, false).unwrap()).unwrap();
        assert_eq!(
            next,
            serde_json::json!({ "type": "CycleFocusWorkspace", "content": "Next" })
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
        let lines: Vec<serde_json::Value> = komorebi(&Command::Previous, &monitors, true)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            lines,
            [
                serde_json::json!({ "type": "MouseFollowsFocus", "content": false }),
                serde_json::json!({ "type": "CycleFocusWorkspace", "content": "Previous" }),
                serde_json::json!({ "type": "MouseFollowsFocus", "content": true }),
            ]
        );
    }
}
