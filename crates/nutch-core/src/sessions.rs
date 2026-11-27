//! Claude Code sessions (D27): what a hook's JSON says and what each session
//! is doing. Pure. Nothing of a prompt, and of a tool's input only the file
//! name or the start of a command, is ever read into memory here.

use std::io::Read;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::IgnoredAny;

/// How much of a command a row shows.
const COMMAND: usize = 40;
/// Longer names are cut.
const LONGEST: usize = 80;

/// What a hook reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    Prompt,
    Tool {
        tool: String,
        detail: Option<String>,
    },
    /// A tool has run.
    ToolDone,
    /// A notification asking for permission, else one waiting for input.
    Notification {
        permission: bool,
    },
    Stop,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    pub session: String,
    /// The folder name of `cwd`.
    pub project: Option<String>,
    pub event: Event,
}

/// A value kept only if it is text.
#[derive(Deserialize)]
#[serde(untagged)]
enum Text {
    Text(String),
    Other(IgnoredAny),
}

impl Text {
    fn get(value: Option<Text>) -> Option<String> {
        match value {
            Some(Text::Text(text)) => Some(text),
            _ => None,
        }
    }
}

/// The only fields of a tool's input that are looked at; what else it holds is
/// skipped without being stored.
#[derive(Default, Deserialize)]
struct Input {
    command: Option<Text>,
    file_path: Option<Text>,
    notebook_path: Option<Text>,
}

#[derive(Deserialize)]
struct Message {
    session_id: String,
    hook_event_name: String,
    cwd: Option<String>,
    tool_name: Option<String>,
    tool_input: Option<Input>,
    message: Option<String>,
}

/// One line without control characters, of at most `most` characters.
fn clean(text: &str, most: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(most)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The last part of a Windows or Unix path.
fn name_of(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}

/// Reads a hook's stdin JSON. `Ok(None)` is an event nothing is done with.
pub fn parse(body: impl Read) -> Result<Option<Hook>, String> {
    // The error may quote the input, so only its place is passed on.
    let message: Message = serde_json::from_reader(body)
        .map_err(|err| format!("not a hook's JSON (column {})", err.column()))?;
    let session = clean(&message.session_id, LONGEST);
    if session.is_empty() {
        return Err("no session_id".to_owned());
    }
    let event = match message.hook_event_name.as_str() {
        "SessionStart" => Event::Start,
        "UserPromptSubmit" => Event::Prompt,
        "PreToolUse" => {
            let input = message.tool_input.unwrap_or_default();
            let file = Text::get(input.file_path).or_else(|| Text::get(input.notebook_path));
            let detail = file
                .map(|path| clean(name_of(&path), LONGEST))
                .or_else(|| Text::get(input.command).map(|command| clean(&command, COMMAND)))
                .filter(|detail| !detail.is_empty());
            Event::Tool {
                tool: clean(message.tool_name.as_deref().unwrap_or("Tool"), LONGEST),
                detail,
            }
        }
        "PostToolUse" => Event::ToolDone,
        "Notification" => Event::Notification {
            permission: message
                .message
                .is_some_and(|text| text.to_lowercase().contains("permission")),
        },
        "Stop" => Event::Stop,
        "SessionEnd" => Event::End,
        _ => return Ok(None),
    };
    let project = message
        .cwd
        .map(|cwd| clean(name_of(&cwd), LONGEST))
        .filter(|name| !name.is_empty());
    Ok(Some(Hook {
        session,
        project,
        event,
    }))
}

/// What a session is doing, in the order the rows list them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    NeedsYou,
    Working,
    Idle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub project: String,
    pub state: State,
    pub tool: Option<String>,
    pub detail: Option<String>,
    /// When the last prompt was sent.
    pub prompted: Option<Instant>,
    /// When it was last heard from.
    pub seen: Instant,
    /// The hook's client and its ancestors, to find the terminal by.
    pub processes: Vec<u32>,
}

impl Session {
    /// The current action, or why it waits.
    pub fn line(&self) -> String {
        let tool = self.tool.as_deref();
        match self.state {
            State::NeedsYou => match tool {
                Some(tool) => format!("Needs permission: {tool}"),
                None => "Needs permission".to_owned(),
            },
            State::Idle => "Waiting for you".to_owned(),
            State::Working => match (tool, self.detail.as_deref()) {
                (Some(tool), Some(detail)) => format!("{tool}: {detail}"),
                (Some(tool), None) => tool.to_owned(),
                _ => "Working".to_owned(),
            },
        }
    }
}

/// A session that is to be announced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Popup {
    NeedsYou { project: String, reason: String },
    Done { project: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sessions {
    list: Vec<Session>,
}

impl Sessions {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn any(&self, state: State) -> bool {
        self.list.iter().any(|session| session.state == state)
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.list.iter().find(|session| session.id == id)
    }

    /// The sessions as listed: those that need you first, then those at work,
    /// then the idle ones; the latest prompted first within each.
    pub fn rows(&self) -> Vec<&Session> {
        let mut rows: Vec<&Session> = self.list.iter().collect();
        rows.sort_by_key(|session| {
            let latest = session.prompted.unwrap_or(session.seen);
            (session.state, std::cmp::Reverse(latest))
        });
        rows
    }

    pub fn apply(&mut self, hook: Hook, processes: Vec<u32>, now: Instant) -> Option<Popup> {
        if hook.event == Event::End {
            self.list.retain(|session| session.id != hook.session);
            return None;
        }
        let index = self.list.iter().position(|s| s.id == hook.session);
        let index = index.unwrap_or_else(|| {
            self.list.push(Session {
                id: hook.session.clone(),
                project: "Claude Code".to_owned(),
                state: State::Idle,
                tool: None,
                detail: None,
                prompted: None,
                seen: now,
                processes: Vec::new(),
            });
            self.list.len() - 1
        });
        let session = &mut self.list[index];
        session.seen = now;
        if let Some(project) = hook.project {
            session.project = project;
        }
        if !processes.is_empty() {
            session.processes = processes;
        }
        let was = session.state;
        let mut popup = None;
        match hook.event {
            Event::Start => session.state = State::Working,
            Event::Prompt => {
                session.state = State::Working;
                session.prompted = Some(now);
                session.tool = None;
                session.detail = None;
            }
            Event::Tool { tool, detail } => {
                session.state = State::Working;
                session.tool = Some(tool);
                session.detail = detail;
            }
            Event::ToolDone => session.state = State::Working,
            Event::Notification { permission: true } => {
                session.state = State::NeedsYou;
                if was != State::NeedsYou {
                    popup = Some(Popup::NeedsYou {
                        project: session.project.clone(),
                        reason: session.line(),
                    });
                }
            }
            Event::Notification { permission: false } => session.state = State::Idle,
            Event::Stop => {
                session.state = State::Idle;
                session.tool = None;
                session.detail = None;
                if was != State::Idle {
                    popup = Some(Popup::Done {
                        project: session.project.clone(),
                    });
                }
            }
            Event::End => {}
        }
        popup
    }

    /// Drops those silent for `stale_after`. Returns whether any left.
    pub fn expire(&mut self, now: Instant, stale_after: Duration) -> bool {
        let before = self.list.len();
        self.list
            .retain(|session| now.saturating_duration_since(session.seen) < stale_after);
        before != self.list.len()
    }

    /// How long until [`Sessions::expire`] next drops one.
    pub fn expires_in(&self, now: Instant, stale_after: Duration) -> Option<Duration> {
        self.list
            .iter()
            .map(|session| stale_after.saturating_sub(now.saturating_duration_since(session.seen)))
            .min()
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }
}

/// The time since the last prompt, to the minute.
pub fn elapsed(since: Duration) -> String {
    let minutes = since.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "<1m".to_owned(),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(session: &str, name: &str, extra: &str) -> Option<Hook> {
        let json = format!(
            "{{\"session_id\":\"{session}\",\"hook_event_name\":\"{name}\",\
             \"cwd\":\"C:\\\\Dev\\\\nutch\"{extra}}}"
        );
        parse(json.as_bytes()).unwrap()
    }

    fn apply(sessions: &mut Sessions, name: &str, extra: &str) -> Option<Popup> {
        sessions.apply(hook("a", name, extra).unwrap(), vec![7], Instant::now())
    }

    #[test]
    fn keeps_only_the_folder_the_file_name_and_the_start_of_a_command() {
        let read = hook(
            "a",
            "PreToolUse",
            ",\"tool_name\":\"Write\",\"tool_input\":{\"file_path\":\"C:\\\\x\\\\main.rs\",\
             \"content\":\"secret\"}",
        )
        .unwrap();
        assert_eq!(read.project.as_deref(), Some("nutch"));
        assert_eq!(
            read.event,
            Event::Tool {
                tool: "Write".into(),
                detail: Some("main.rs".into())
            }
        );
        let long = "x".repeat(100);
        let extra = format!(",\"tool_name\":\"Bash\",\"tool_input\":{{\"command\":\"{long}\"}}");
        let Some(Hook {
            event: Event::Tool { detail, .. },
            ..
        }) = hook("a", "PreToolUse", &extra)
        else {
            panic!("not a tool");
        };
        assert_eq!(detail.unwrap().len(), COMMAND);
        let prompt = hook("a", "UserPromptSubmit", ",\"prompt\":\"secret\"").unwrap();
        assert!(!format!("{prompt:?}").contains("secret"));
    }

    #[test]
    fn odd_input_is_skipped_and_bad_input_refused_without_quoting_it() {
        let odd = ",\"tool_name\":\"mcp\",\"tool_input\":{\"command\":[1,2],\"other\":{}}";
        assert!(hook("a", "PreToolUse", odd).is_some());
        assert_eq!(hook("a", "SubagentStop", ""), None);
        let err = parse("{\"prompt\":\"secret\"".as_bytes()).unwrap_err();
        assert!(!err.contains("secret"), "{err}");
        assert!(parse("{\"session_id\":\"\",\"hook_event_name\":\"Stop\"}".as_bytes()).is_err());
    }

    #[test]
    fn every_event_moves_the_session() {
        let mut sessions = Sessions::default();
        let state = |s: &Sessions| s.get("a").map(|s| s.state);
        apply(&mut sessions, "SessionStart", "");
        assert_eq!(state(&sessions), Some(State::Working));
        apply(&mut sessions, "Stop", "");
        assert_eq!(state(&sessions), Some(State::Idle));
        apply(&mut sessions, "UserPromptSubmit", "");
        assert_eq!(state(&sessions), Some(State::Working));
        assert!(sessions.get("a").unwrap().prompted.is_some());
        apply(&mut sessions, "PreToolUse", ",\"tool_name\":\"Bash\"");
        assert_eq!(sessions.get("a").unwrap().line(), "Bash");
        let asked = apply(
            &mut sessions,
            "Notification",
            ",\"message\":\"Claude needs your permission to use Bash\"",
        );
        assert_eq!(state(&sessions), Some(State::NeedsYou));
        assert_eq!(
            asked,
            Some(Popup::NeedsYou {
                project: "nutch".into(),
                reason: "Needs permission: Bash".into()
            })
        );
        apply(&mut sessions, "PostToolUse", "");
        assert_eq!(state(&sessions), Some(State::Working));
        let done = apply(&mut sessions, "Stop", "");
        assert_eq!(
            done,
            Some(Popup::Done {
                project: "nutch".into()
            })
        );
        assert_eq!(apply(&mut sessions, "Stop", ""), None);
        apply(
            &mut sessions,
            "Notification",
            ",\"message\":\"Claude is waiting for your input\"",
        );
        assert_eq!(state(&sessions), Some(State::Idle));
        apply(&mut sessions, "SessionEnd", "");
        assert!(sessions.is_empty());
    }

    #[test]
    fn rows_put_the_waiting_first_then_the_newest() {
        let mut sessions = Sessions::default();
        let start = Instant::now();
        for (index, (id, name)) in [
            ("old", "UserPromptSubmit"),
            ("idle", "Stop"),
            ("new", "UserPromptSubmit"),
            ("ask", "Notification"),
        ]
        .into_iter()
        .enumerate()
        {
            let hook = hook(id, name, ",\"message\":\"permission\"").unwrap();
            let at = start + Duration::from_secs(index as u64);
            sessions.apply(hook, Vec::new(), at);
        }
        let order: Vec<&str> = sessions.rows().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(order, ["ask", "new", "old", "idle"]);
    }

    #[test]
    fn silent_sessions_leave() {
        let mut sessions = Sessions::default();
        let start = Instant::now();
        let hold = Duration::from_secs(60);
        sessions.apply(hook("a", "Stop", "").unwrap(), Vec::new(), start);
        let later = start + Duration::from_secs(40);
        assert_eq!(
            sessions.expires_in(later, hold),
            Some(Duration::from_secs(20))
        );
        assert!(!sessions.expire(later, hold));
        assert!(sessions.expire(start + hold, hold));
        assert_eq!(sessions.expires_in(later, hold), None);
    }

    #[test]
    fn elapsed_reads_to_the_minute() {
        let of = |s| elapsed(Duration::from_secs(s));
        assert_eq!(
            [of(59), of(60), of(3600), of(3900)],
            ["<1m", "1m", "1h", "1h 5m"]
        );
    }
}
