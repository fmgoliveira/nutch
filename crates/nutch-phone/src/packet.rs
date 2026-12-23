//! One line of JSON: what both sides send each other.

use std::io::{self, Read};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The most a line may be before the phone is paired.
pub const MAX_UNPAIRED: usize = 64 * 1024;
/// The most a line may be after. Texts carry small previews of pictures.
pub const MAX_PAIRED: usize = 4 * 1024 * 1024;

/// Where the bytes that go with a packet wait to be fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Payload {
    /// `None` when the sender does not know it.
    pub size: Option<u64>,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    pub kind: String,
    pub body: Map<String, Value>,
    pub payload: Option<Payload>,
}

#[derive(Serialize, Deserialize)]
struct Wire {
    /// Deprecated, but clients are still asked to fill it in. The desktop app
    /// used to send it as text.
    #[serde(default)]
    id: Value,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    body: Map<String, Value>,
    #[serde(rename = "payloadSize", skip_serializing_if = "Option::is_none")]
    size: Option<i64>,
    #[serde(
        rename = "payloadTransferInfo",
        skip_serializing_if = "Option::is_none"
    )]
    transfer: Option<Map<String, Value>>,
}

impl Packet {
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            body: Map::new(),
            payload: None,
        }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.body.insert(key.to_owned(), value.into());
        self
    }

    pub fn parse(line: &[u8]) -> serde_json::Result<Self> {
        let wire: Wire = serde_json::from_slice(line)?;
        let port = wire
            .transfer
            .as_ref()
            .and_then(|info| info.get("port"))
            .and_then(Value::as_u64)
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port != 0);
        Ok(Self {
            kind: wire.kind,
            body: wire.body,
            payload: port.map(|port| Payload {
                size: wire.size.and_then(|size| u64::try_from(size).ok()),
                port,
            }),
        })
    }

    /// The packet as it goes out, with its line end.
    pub fn line(&self) -> Vec<u8> {
        let wire = Wire {
            id: now_ms().into(),
            kind: self.kind.clone(),
            body: self.body.clone(),
            size: self.payload.map(|p| {
                p.size
                    .and_then(|size| i64::try_from(size).ok())
                    .unwrap_or(-1)
            }),
            transfer: self.payload.map(|p| {
                let mut info = Map::new();
                info.insert("port".to_owned(), p.port.into());
                info
            }),
        };
        // Maps of JSON values always serialize.
        let mut line = serde_json::to_vec(&wire).unwrap_or_default();
        line.push(b'\n');
        line
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.body.get(key)?.as_str()
    }

    /// Numbers and flags also come as text from some versions.
    pub fn number(&self, key: &str) -> Option<i64> {
        number(self.body.get(key)?)
    }

    pub fn flag(&self, key: &str) -> bool {
        flag(self.body.get(key))
    }

    pub fn list(&self, key: &str) -> &[Value] {
        self.body
            .get(key)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }
}

pub(crate) fn number(value: &Value) -> Option<i64> {
    match value {
        Value::String(text) => text.trim().parse().ok(),
        value => value.as_i64().or_else(|| value.as_f64().map(|n| n as i64)),
    }
}

pub(crate) fn flag(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(on)) => *on,
        Some(Value::String(text)) => text == "true",
        _ => false,
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0))
}

/// Reads one line a byte at a time, for the greeting before the encryption
/// starts: what follows the line belongs to TLS and must stay unread.
pub fn read_greeting(mut from: impl Read) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0];
    loop {
        from.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            return Ok(line);
        }
        if line.len() == MAX_UNPAIRED {
            return Err(io::Error::other("the greeting is too long"));
        }
        line.push(byte[0]);
    }
}

/// Cuts what arrives into lines.
#[derive(Default)]
pub struct Lines {
    held: Vec<u8>,
    /// How much of `held` has no line end in it.
    looked: usize,
    /// Inside a line that is too long, which is skipped.
    skipping: bool,
}

impl Lines {
    pub fn push(&mut self, bytes: &[u8]) {
        self.held.extend_from_slice(bytes);
    }

    /// The next whole line. One longer than `most` is left out.
    pub fn next(&mut self, most: usize) -> Option<Vec<u8>> {
        loop {
            let end = self.held[self.looked..].iter().position(|b| *b == b'\n');
            let Some(end) = end.map(|at| at + self.looked) else {
                if self.held.len() > most {
                    self.skipping = true;
                    self.held = Vec::new();
                }
                self.looked = self.held.len();
                return None;
            };
            let rest = self.held.split_off(end + 1);
            let mut line = std::mem::replace(&mut self.held, rest);
            self.looked = 0;
            line.pop();
            let skipped = std::mem::take(&mut self.skipping) || line.len() > most;
            if !skipped && !line.is_empty() {
                return Some(line);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_packets() {
        let line = br#"{"id":0,"type":"kdeconnect.share.request","body":{"filename":"a.png","n":"12","on":"true"},"payloadSize":882,"payloadTransferInfo":{"port":1739}}"#;
        let packet = Packet::parse(line).unwrap();
        assert_eq!(packet.text("filename"), Some("a.png"));
        assert_eq!(packet.number("n"), Some(12));
        assert!(packet.flag("on") && !packet.flag("off"));
        let expected = Payload {
            size: Some(882),
            port: 1739,
        };
        assert_eq!(packet.payload, Some(expected));
        let mut again = packet.line();
        assert_eq!(again.pop(), Some(b'\n'));
        assert_eq!(Packet::parse(&again).unwrap(), packet);
        // An open-ended payload, and one that cannot be fetched.
        let open = br#"{"type":"a","payloadSize":-1,"payloadTransferInfo":{"port":1740}}"#;
        assert_eq!(Packet::parse(open).unwrap().payload.unwrap().size, None);
        let none = br#"{"type":"a","payloadSize":5,"payloadTransferInfo":{}}"#;
        assert_eq!(Packet::parse(none).unwrap().payload, None);
        assert!(Packet::parse(b"{}").is_err());
    }

    #[test]
    fn cuts_lines_and_skips_the_long_ones() {
        let mut lines = Lines::default();
        lines.push(b"one\ntw");
        assert_eq!(lines.next(8).as_deref(), Some(&b"one"[..]));
        assert_eq!(lines.next(8), None);
        lines.push(b"o\n\nmuch too long");
        assert_eq!(lines.next(8).as_deref(), Some(&b"two"[..]));
        assert_eq!(lines.next(8), None);
        lines.push(b" to keep\nshort\n");
        assert_eq!(lines.next(8).as_deref(), Some(&b"short"[..]));
        assert_eq!(lines.next(8), None);
    }

    #[test]
    fn a_greeting_ends_at_its_line() {
        let mut from = &b"hello\nTLS"[..];
        assert_eq!(read_greeting(&mut from).unwrap(), b"hello");
        assert_eq!(from, b"TLS");
        assert!(read_greeting(&vec![b'a'; MAX_UNPAIRED + 1][..]).is_err());
    }
}
