//! Nutch's hooks in Claude Code's `settings.json` (D27): put in and taken out
//! again, leaving everything else as it was. Pure.

use serde_json::{Map, Value, json};

/// The events Nutch listens to.
pub const EVENTS: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "Stop",
    "SessionEnd",
];

/// What a hook runs. Claude Code runs it in Git Bash; with Nutch closed it
/// must not report a failure.
pub fn command(port: u16) -> String {
    format!("curl -s -m 1 -X POST http://127.0.0.1:{port}/claude --data-binary @- || true")
}

/// Whether a hook entry is one of Nutch's, on any port.
fn ours(hook: &Value) -> bool {
    hook.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| {
            c.starts_with("curl ")
                && c.contains("http://127.0.0.1:")
                && c.contains("/claude --data-binary @-")
        })
}

fn groups(settings: &Value) -> impl Iterator<Item = &Value> {
    settings
        .get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(Map::values)
        .filter_map(Value::as_array)
        .flatten()
}

/// Whether any of Nutch's hooks are in.
pub fn connected(settings: &Value) -> bool {
    groups(settings)
        .filter_map(|group| group.get("hooks").and_then(Value::as_array))
        .flatten()
        .any(ours)
}

/// Takes Nutch's hooks out, and what that leaves empty.
pub fn disconnect(settings: &mut Value) {
    let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut removed = false;
    events.retain(|_, list| {
        let Some(list) = list.as_array_mut() else {
            return true;
        };
        let mut touched = false;
        list.retain_mut(|group| {
            let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = hooks.len();
            hooks.retain(|hook| !ours(hook));
            if hooks.len() == before {
                return true;
            }
            touched = true;
            !hooks.is_empty()
        });
        removed |= touched;
        !touched || !list.is_empty()
    });
    if removed
        && events.is_empty()
        && let Some(root) = settings.as_object_mut()
    {
        root.shift_remove("hooks");
    }
}

/// Puts Nutch's hooks in, replacing those of another port. Refuses settings
/// it cannot add to without losing something.
pub fn connect(settings: &mut Value, port: u16) -> Result<(), String> {
    disconnect(settings);
    let root = settings
        .as_object_mut()
        .ok_or("settings.json is not an object")?;
    let events = root
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("\"hooks\" in settings.json is not an object")?;
    for event in EVENTS {
        events
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| format!("hooks.{event} in settings.json is not a list"))?
            .push(json!({ "hooks": [{ "type": "command", "command": command(port) }] }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mine() -> Value {
        json!({
            "model": "x",
            "hooks": {
                "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }],
                "PreCompact": []
            },
            "env": {}
        })
    }

    #[test]
    fn connect_then_disconnect_leaves_it_as_it_was() {
        for before in [mine(), json!({}), json!({ "model": "x" })] {
            let mut settings = before.clone();
            connect(&mut settings, 18923).unwrap();
            assert!(connected(&settings));
            disconnect(&mut settings);
            assert_eq!(settings, before);
            assert!(!connected(&settings));
        }
    }

    #[test]
    fn connecting_again_moves_to_the_new_port_without_doubling() {
        let mut settings = mine();
        connect(&mut settings, 1).unwrap();
        connect(&mut settings, 2).unwrap();
        let text = settings.to_string();
        assert!(!text.contains("127.0.0.1:1/"));
        assert_eq!(text.matches("127.0.0.1:2/").count(), EVENTS.len());
        assert_eq!(settings["hooks"]["Stop"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn key_order_is_kept() {
        let mut settings: Value = serde_json::from_str(r#"{"z":1,"a":2}"#).unwrap();
        connect(&mut settings, 1).unwrap();
        disconnect(&mut settings);
        assert_eq!(settings.to_string(), r#"{"z":1,"a":2}"#);
    }

    #[test]
    fn a_shape_it_does_not_know_is_refused() {
        assert!(connect(&mut json!([1]), 1).is_err());
        assert!(connect(&mut json!({ "hooks": 3 }), 1).is_err());
    }
}
