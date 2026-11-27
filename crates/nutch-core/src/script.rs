//! The protocol of script widgets and of the hook endpoint (D16): one JSON
//! object per run, line or request. Pure; documented in `docs/SCRIPTS.md`.

use serde::Deserialize;

/// Longer strings are cut; nothing that long fits on the island.
const LONGEST: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub text: Option<String>,
    /// 0 to 100.
    pub value: Option<f32>,
    /// A Segoe Fluent Icons glyph.
    pub icon: Option<char>,
    pub tooltip: Option<String>,
    pub activity: Option<Announcement>,
}

impl Output {
    /// Whether it says anything about the widget itself, beside announcing.
    pub fn changes_widget(&self) -> bool {
        self.text.is_some() || self.value.is_some() || self.icon.is_some() || self.tooltip.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Announcement {
    pub title: String,
    pub body: Option<String>,
    /// Replaces the configured duration.
    pub duration_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Message {
    text: Option<String>,
    value: Option<f32>,
    icon: Option<String>,
    tooltip: Option<String>,
    activity: Option<Activity>,
}

#[derive(Deserialize)]
struct Activity {
    title: String,
    body: Option<String>,
    duration_ms: Option<u64>,
}

/// One line without control characters, of a reasonable length.
fn clean(text: String) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(LONGEST)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A glyph written as its hex code point, such as `E706`.
fn glyph(code: &str) -> Option<char> {
    let hex = !code.is_empty() && code.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then(|| u32::from_str_radix(code, 16).ok().and_then(char::from_u32))
        .flatten()
        .filter(|c| !c.is_control())
}

/// Reads a message, or says why it cannot be used.
pub fn parse(json: &str) -> Result<Output, String> {
    let json = json.trim_start_matches('\u{feff}').trim();
    let message: Message = serde_json::from_str(json).map_err(|err| err.to_string())?;
    if message.value.is_some_and(|v| !(0.0..=100.0).contains(&v)) {
        return Err("value must be 0 to 100".to_owned());
    }
    let icon =
        match &message.icon {
            Some(code) => Some(glyph(code).ok_or_else(|| {
                format!("icon must be a hex code point such as E706, not {code:?}")
            })?),
            None => None,
        };
    let output = Output {
        text: message.text.map(clean),
        value: message.value,
        icon,
        tooltip: message.tooltip.map(clean),
        activity: message.activity.map(|activity| Announcement {
            title: clean(activity.title),
            body: activity.body.map(clean).filter(|body| !body.is_empty()),
            // Long enough to see, short enough to go away.
            duration_ms: activity.duration_ms.map(|ms| ms.clamp(500, 60_000)),
        }),
    };
    if !output.changes_widget() && output.activity.is_none() {
        return Err("none of text, value, icon, tooltip or activity".to_owned());
    }
    Ok(output)
}

/// A command line as its program, which may be quoted, and the rest, which is
/// passed on as written.
pub fn split_command(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let (program, rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => line.split_once(char::is_whitespace).unwrap_or((line, "")),
    };
    (!program.is_empty()).then_some((program, rest.trim_start()))
}

/// Where a request to the hook endpoint goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Activity,
    Widget(String),
    /// A Claude Code hook's stdin, as it is.
    Claude,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub target: Target,
    /// Bytes of body that follow.
    pub length: usize,
    /// The caller waits to be told to send them.
    pub expects_continue: bool,
}

pub const MAX_BODY: usize = 64 * 1024;
/// A hook's input can carry a whole file; it is read through, not kept.
pub const MAX_CLAUDE_BODY: usize = 16 * 1024 * 1024;

/// Reads the head of an HTTP/1.1 request, or gives the status that refuses it.
///
/// Only programs on this machine are meant to call: a request with an `Origin`
/// comes from a web page, and a `Host` other than the loopback names means a
/// page reached the port through its own domain.
pub fn request(head: &str, port: u16) -> Result<Request, u16> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().ok_or(400u16)?.split(' ');
    let (method, path) = (first.next().ok_or(400u16)?, first.next().ok_or(400u16)?);
    let mut length = 0;
    let mut host = None;
    let mut expects_continue = false;
    for line in lines.filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = value.parse::<usize>().map_err(|_| 400u16)?;
        } else if name.eq_ignore_ascii_case("host") {
            host = Some(value);
        } else if name.eq_ignore_ascii_case("expect") {
            expects_continue = value.eq_ignore_ascii_case("100-continue");
        } else if name.eq_ignore_ascii_case("origin") {
            return Err(403);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(411);
        }
    }
    let local = ["127.0.0.1", "localhost"]
        .iter()
        .any(|name| host.is_some_and(|h| h.eq_ignore_ascii_case(&format!("{name}:{port}"))));
    if !local {
        return Err(403);
    }
    let target = match path.strip_prefix("/widget/") {
        Some(id) if !id.is_empty() => Target::Widget(id.to_owned()),
        _ if path == "/activity" => Target::Activity,
        _ if path == "/claude" => Target::Claude,
        _ => return Err(404),
    };
    if method != "POST" {
        return Err(405);
    }
    let most = match target {
        Target::Claude => MAX_CLAUDE_BODY,
        _ => MAX_BODY,
    };
    if length > most {
        return Err(413);
    }
    Ok(Request {
        target,
        length,
        expects_continue,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_message() {
        let output = parse(
            "\u{feff}{\"text\": \"4\\n2\", \"value\": 42, \"icon\": \"E706\", \"extra\": 1}\r\n",
        )
        .unwrap();
        assert_eq!(output.text.as_deref(), Some("4 2"));
        assert_eq!(output.value, Some(42.0));
        assert_eq!(output.icon, Some('\u{E706}'));
        assert!(output.changes_widget());
        let output =
            parse(r#"{"activity": {"title": "Done", "body": "", "duration_ms": 1}}"#).unwrap();
        assert!(!output.changes_widget());
        let activity = output.activity.unwrap();
        assert_eq!(activity.body, None);
        assert_eq!(activity.duration_ms, Some(500));
    }

    #[test]
    fn refuses_what_it_cannot_show() {
        for bad in [
            "hello",
            "{}",
            r#"{"value": 101}"#,
            r#"{"icon": "sun"}"#,
            r#"{"activity": {}}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn splits_the_program_off() {
        assert_eq!(
            split_command(r#"powershell -File "a b.ps1""#),
            Some(("powershell", r#"-File "a b.ps1""#))
        );
        assert_eq!(
            split_command(r#""C:\Program Files\x.exe"  --y"#),
            Some((r"C:\Program Files\x.exe", "--y"))
        );
        assert_eq!(split_command("tool"), Some(("tool", "")));
        assert_eq!(split_command("  "), None);
    }

    #[test]
    fn serves_only_local_programs() {
        let head = |first: &str, extra: &str| {
            format!("{first} HTTP/1.1\r\nHost: 127.0.0.1:18923\r\n{extra}Content-Length: 2\r\n")
        };
        assert_eq!(
            request(&head("POST /activity", ""), 18923),
            Ok(Request {
                target: Target::Activity,
                length: 2,
                expects_continue: false
            })
        );
        let big = "POST /claude HTTP/1.1\r\nHost: 127.0.0.1:18923\r\n\
                   Expect: 100-continue\r\nContent-Length: 100000\r\n";
        assert_eq!(
            request(big, 18923),
            Ok(Request {
                target: Target::Claude,
                length: 100_000,
                expects_continue: true
            })
        );
        assert_eq!(
            request(&head("POST /widget/build", ""), 18923).map(|r| r.target),
            Ok(Target::Widget("build".into()))
        );
        assert_eq!(request(&head("GET /activity", ""), 18923), Err(405));
        assert_eq!(request(&head("POST /other", ""), 18923), Err(404));
        let page = head("POST /activity", "Origin: https://example.com\r\n");
        assert_eq!(request(&page, 18923), Err(403));
        assert_eq!(request(&head("POST /activity", ""), 80), Err(403));
    }
}
