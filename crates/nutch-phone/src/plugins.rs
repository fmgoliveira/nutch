//! What the packets mean: battery, notifications, clipboard and the rest.

use nutch_core::phone::{
    Battery, Call, CallState, Notification, Player, PlayerAction, Signal, Text,
};
use serde_json::{Value, json};

use crate::packet::{Packet, flag, number};

const BATTERY: &str = "kdeconnect.battery";
const SIGNAL: &str = "kdeconnect.connectivity_report";
const NOTIFICATION: &str = "kdeconnect.notification";
const NOTIFICATION_REQUEST: &str = "kdeconnect.notification.request";
const NOTIFICATION_REPLY: &str = "kdeconnect.notification.reply";
const NOTIFICATION_ACTION: &str = "kdeconnect.notification.action";
const CLIPBOARD: &str = "kdeconnect.clipboard";
const CLIPBOARD_CONNECT: &str = "kdeconnect.clipboard.connect";
pub(crate) const SHARE: &str = "kdeconnect.share.request";
const SHARE_UPDATE: &str = "kdeconnect.share.request.update";
const RING: &str = "kdeconnect.findmyphone.request";
const PLAYER: &str = "kdeconnect.mpris";
const PLAYER_REQUEST: &str = "kdeconnect.mpris.request";
const TEXTS: &str = "kdeconnect.sms.messages";
const TEXT_SEND: &str = "kdeconnect.sms.request";
const TEXT_THREADS: &str = "kdeconnect.sms.request_conversations";
const TEXT_THREAD: &str = "kdeconnect.sms.request_conversation";
const CALL: &str = "kdeconnect.telephony";
const CALL_MUTE: &str = "kdeconnect.telephony.request_mute";
const CONTACT_IDS: &str = "kdeconnect.contacts.response_uids_timestamps";
const CONTACT_IDS_REQUEST: &str = "kdeconnect.contacts.request_all_uids_timestamps";
const CONTACTS: &str = "kdeconnect.contacts.response_vcards";
const CONTACTS_REQUEST: &str = "kdeconnect.contacts.request_vcards_by_uid";
const PING: &str = "kdeconnect.ping";

/// What this computer takes.
pub const INCOMING: &[&str] = &[
    BATTERY,
    SIGNAL,
    NOTIFICATION,
    CLIPBOARD,
    CLIPBOARD_CONNECT,
    SHARE,
    SHARE_UPDATE,
    PLAYER,
    TEXTS,
    CALL,
    CONTACT_IDS,
    CONTACTS,
    PING,
];

/// What this computer sends.
pub const OUTGOING: &[&str] = &[
    NOTIFICATION_REQUEST,
    NOTIFICATION_REPLY,
    NOTIFICATION_ACTION,
    CLIPBOARD,
    CLIPBOARD_CONNECT,
    SHARE,
    SHARE_UPDATE,
    RING,
    PLAYER_REQUEST,
    TEXT_SEND,
    TEXT_THREADS,
    TEXT_THREAD,
    CALL_MUTE,
    CONTACT_IDS_REQUEST,
    CONTACTS_REQUEST,
    PING,
];

/// Something the phone says.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Battery(Battery),
    /// `None` without a SIM card.
    Signal(Option<Signal>),
    Notification(Notification),
    NotificationGone(String),
    /// With a time (ms) when it was only told on connecting.
    Clipboard(String, Option<i64>),
    /// The phone shared a line of text, or a link.
    SharedText(String),
    SharedLink(String),
    Players(Vec<String>),
    Player(Player),
    Texts(Vec<Text>),
    Call(Call),
    ContactIds(Vec<String>),
    /// Names, each with its phone numbers.
    Contacts(Vec<(String, Vec<String>)>),
    Ping(Option<String>),
}

/// Something asked of the phone.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Everything in its notification shade.
    Notifications,
    Dismiss(String),
    Reply {
        to: String,
        text: String,
    },
    Action {
        notification: String,
        name: String,
    },
    Clipboard(String),
    Text(String),
    Link(String),
    Ring,
    Players,
    Player(String),
    PlayerAction(String, PlayerAction),
    Conversations,
    Conversation {
        thread: i64,
        count: u32,
    },
    SendText {
        to: Vec<String>,
        body: String,
        sim: Option<i64>,
    },
    /// Silences the call that rings.
    Silence,
    ContactIds,
    Contacts(Vec<String>),
}

impl Request {
    pub fn packet(&self) -> Packet {
        match self {
            Self::Notifications => Packet::new(NOTIFICATION_REQUEST).with("request", true),
            Self::Dismiss(id) => Packet::new(NOTIFICATION_REQUEST).with("cancel", id.as_str()),
            Self::Reply { to, text } => Packet::new(NOTIFICATION_REPLY)
                .with("requestReplyId", to.as_str())
                .with("message", text.as_str()),
            Self::Action { notification, name } => Packet::new(NOTIFICATION_ACTION)
                .with("key", notification.as_str())
                .with("action", name.as_str()),
            Self::Clipboard(text) => Packet::new(CLIPBOARD).with("content", text.as_str()),
            Self::Text(text) => Packet::new(SHARE).with("text", text.as_str()),
            Self::Link(url) => Packet::new(SHARE).with("url", url.as_str()),
            Self::Ring => Packet::new(RING),
            Self::Players => Packet::new(PLAYER_REQUEST).with("requestPlayerList", true),
            Self::Player(name) => Packet::new(PLAYER_REQUEST)
                .with("player", name.as_str())
                .with("requestNowPlaying", true),
            Self::PlayerAction(name, action) => Packet::new(PLAYER_REQUEST)
                .with("player", name.as_str())
                .with(
                    "action",
                    match action {
                        PlayerAction::PlayPause => "PlayPause",
                        PlayerAction::Next => "Next",
                        PlayerAction::Previous => "Previous",
                    },
                ),
            Self::Conversations => Packet::new(TEXT_THREADS),
            Self::Conversation { thread, count } => Packet::new(TEXT_THREAD)
                .with("threadID", *thread)
                .with("numberToRequest", *count),
            Self::SendText { to, body, sim } => {
                let to: Vec<Value> = to.iter().map(|to| json!({ "address": to })).collect();
                let packet = Packet::new(TEXT_SEND)
                    .with("version", 2)
                    .with("addresses", to)
                    .with("messageBody", body.as_str());
                match sim {
                    Some(sim) => packet.with("subID", *sim),
                    None => packet,
                }
            }
            Self::Silence => Packet::new(CALL_MUTE),
            Self::ContactIds => Packet::new(CONTACT_IDS_REQUEST),
            Self::Contacts(ids) => Packet::new(CONTACTS_REQUEST).with("uids", ids.clone()),
        }
    }
}

/// `None` for what is not understood, or says nothing.
pub fn read(packet: &Packet) -> Option<Message> {
    match packet.kind.as_str() {
        BATTERY => {
            let percent = packet.number("currentCharge")?;
            // -1 stands for not known.
            let percent = u8::try_from(percent).ok().filter(|p| *p <= 100)?;
            Some(Message::Battery(Battery {
                percent,
                charging: packet.flag("isCharging"),
            }))
        }
        SIGNAL => Some(Message::Signal(signal(packet))),
        NOTIFICATION => notification(packet),
        CLIPBOARD => {
            let text = packet.text("content")?.to_owned();
            Some(Message::Clipboard(text, None))
        }
        CLIPBOARD_CONNECT => {
            let at = packet.number("timestamp").filter(|at| *at > 0)?;
            let text = packet.text("content")?.to_owned();
            Some(Message::Clipboard(text, Some(at)))
        }
        // Files are fetched elsewhere.
        SHARE if packet.payload.is_none() => match (packet.text("text"), packet.text("url")) {
            (Some(text), _) => Some(Message::SharedText(text.to_owned())),
            // Nothing but the web is opened for a phone.
            (_, Some(url)) if is_web(url) => Some(Message::SharedLink(url.to_owned())),
            _ => None,
        },
        PLAYER if packet.body.contains_key("playerList") => {
            Some(Message::Players(strings(packet, "playerList")))
        }
        PLAYER if !packet.flag("transferringAlbumArt") => Some(Message::Player(Player {
            name: packet.text("player")?.to_owned(),
            title: field(packet, "title"),
            artist: field(packet, "artist"),
            playing: packet.flag("isPlaying"),
            can_next: packet.flag("canGoNext"),
            can_previous: packet.flag("canGoPrevious"),
        })),
        TEXTS => {
            let texts = packet.list("messages").iter().filter_map(text).collect();
            Some(Message::Texts(texts))
        }
        CALL => call(packet),
        CONTACT_IDS => Some(Message::ContactIds(strings(packet, "uids"))),
        CONTACTS => {
            let ids = strings(packet, "uids");
            let cards = ids.iter().filter_map(|id| contact(packet.text(id)?));
            Some(Message::Contacts(cards.collect()))
        }
        PING => Some(Message::Ping(packet.text("message").map(str::to_owned))),
        _ => None,
    }
}

fn field(packet: &Packet, key: &str) -> String {
    packet.text(key).unwrap_or_default().to_owned()
}

fn strings(packet: &Packet, key: &str) -> Vec<String> {
    let list = packet.list(key).iter();
    list.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The name and the numbers of a vCard; its other lines, pictures among
/// them, are left alone.
fn contact(card: &str) -> Option<(String, Vec<String>)> {
    let mut name = None;
    let mut numbers = Vec::new();
    for line in card.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let mut parts = key.split(';');
        // A group can stand in front, as in `item1.TEL`.
        let kind = parts.next().unwrap_or_default();
        let kind = kind.rsplit('.').next().unwrap_or_default();
        let quoted = parts.any(|part| part.to_ascii_uppercase().contains("QUOTED-PRINTABLE"));
        if kind.eq_ignore_ascii_case("FN") {
            let value = if quoted {
                unquote(value)
            } else {
                value.to_owned()
            };
            name = Some(value.replace("\\,", ",").replace("\\;", ";"));
        } else if kind.eq_ignore_ascii_case("TEL") {
            numbers.push(value.trim_start_matches("tel:").to_owned());
        }
    }
    let name = name.filter(|name| !name.trim().is_empty())?;
    (!numbers.is_empty()).then_some((name, numbers))
}

/// Android writes names with accents as quoted-printable UTF-8.
fn unquote(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let code = after
            .get(..2)
            .filter(|_| byte == b'=')
            .and_then(|code| std::str::from_utf8(code).ok())
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        match code {
            Some(code) => {
                bytes.push(code);
                rest = &after[2..];
            }
            None => {
                bytes.push(byte);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn is_web(url: &str) -> bool {
    let start = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (start.starts_with("https://") || start.starts_with("http://"))
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// The best of its SIM cards.
fn signal(packet: &Packet) -> Option<Signal> {
    let cards = packet.body.get("signalStrengths")?.as_object()?;
    cards
        .values()
        .filter_map(|card| {
            let bars = number(card.get("signalStrength")?)?;
            Some(Signal {
                network: card.get("networkType")?.as_str()?.to_owned(),
                bars: u8::try_from(bars).ok()?.min(4),
            })
        })
        .max_by_key(|signal| signal.bars)
}

fn notification(packet: &Packet) -> Option<Message> {
    let id = packet.text("id")?.to_owned();
    if packet.flag("isCancel") {
        return Some(Message::NotificationGone(id));
    }
    let mut title = field(packet, "title");
    let mut text = field(packet, "text");
    // Older versions only have it all on one line.
    if title.is_empty() && text.is_empty() {
        text = field(packet, "ticker");
    }
    let app = field(packet, "appName");
    if title.is_empty() {
        title.clone_from(&app);
    }
    Some(Message::Notification(Notification {
        id,
        number: 0,
        app,
        title,
        text,
        time: packet.number("time").unwrap_or(0),
        clearable: packet.flag("isClearable"),
        silent: packet.flag("silent"),
        reply: packet
            .text("requestReplyId")
            .filter(|id| !id.is_empty())
            .map(str::to_owned),
        actions: strings(packet, "actions"),
        icon: packet.text("payloadHash").map(str::to_owned),
    }))
}

fn text(message: &Value) -> Option<Text> {
    let get = |key: &str| message.get(key).and_then(number);
    let addresses = message.get("addresses")?.as_array()?.iter();
    Some(Text {
        id: get("_id")?,
        thread: get("thread_id")?,
        addresses: addresses
            .filter_map(|one| one.get("address")?.as_str())
            .map(str::to_owned)
            .collect(),
        body: message
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        time: get("date")?,
        // Android's inbox is 1; all else is on its way out or was sent.
        sent: get("type")? != 1,
        // Sent as a number, and as a flag by some versions.
        read: get("read").map_or_else(|| flag(message.get("read")), |read| read != 0),
        attachments: message
            .get("attachments")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        sim: get("sub_id").filter(|sim| *sim >= 0),
    })
}

fn call(packet: &Packet) -> Option<Message> {
    let state = match packet.text("event")? {
        "ringing" | "talking" if packet.flag("isCancel") => CallState::Over,
        "ringing" => CallState::Ringing,
        "talking" => CallState::Talking,
        "missedCall" => CallState::Missed,
        _ => return None,
    };
    let number = packet
        .text("phoneNumber")
        .filter(|number| !number.is_empty())
        .map(str::to_owned);
    let who = packet
        .text("contactName")
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| number.clone())
        .unwrap_or_default();
    Some(Message::Call(Call { state, who, number }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: Value) -> Option<Message> {
        read(&Packet::parse(json.to_string().as_bytes()).unwrap())
    }

    #[test]
    fn reads_battery_and_signal() {
        let battery = json!({"type": BATTERY, "body": {"currentCharge": 42, "isCharging": true}});
        let expected = Battery {
            percent: 42,
            charging: true,
        };
        assert_eq!(parse(battery), Some(Message::Battery(expected)));
        let unknown = json!({"type": BATTERY, "body": {"currentCharge": -1}});
        assert_eq!(parse(unknown), None);
        let signal = json!({"type": SIGNAL, "body": {"signalStrengths": {
            "6": {"networkType": "LTE", "signalStrength": 1},
            "7": {"networkType": "5G", "signalStrength": 3}}}});
        let expected = Signal {
            network: "5G".into(),
            bars: 3,
        };
        assert_eq!(parse(signal), Some(Message::Signal(Some(expected))));
    }

    #[test]
    fn reads_notifications() {
        let Some(Message::Notification(read)) = parse(json!({"type": NOTIFICATION, "body": {
            "id": "0|com.whatsapp|1", "title": "Ana", "text": "Hi", "appName": "WhatsApp",
            "isClearable": true, "silent": false, "time": "1631436143331",
            "requestReplyId": "r1", "actions": ["Mark as read"], "payloadHash": "d97f"}}))
        else {
            panic!("not a notification");
        };
        assert_eq!(
            (read.time, read.reply.as_deref()),
            (1631436143331, Some("r1"))
        );
        assert_eq!(read.actions, ["Mark as read"]);
        let gone = parse(json!({"type": NOTIFICATION, "body": {"id": "1", "isCancel": true}}));
        assert_eq!(gone, Some(Message::NotificationGone("1".into())));
    }

    #[test]
    fn opens_nothing_but_the_web() {
        let share = |url: &str| parse(json!({"type": SHARE, "body": {"url": url}}));
        assert!(share("https://example.com/a?b=c").is_some());
        assert!(share("file:///C:/Windows/System32/calc.exe").is_none());
        assert!(share("ms-settings:").is_none());
        assert!(share("https://a b").is_none());
        assert!(share("é").is_none());
    }

    #[test]
    fn reads_texts_and_calls() {
        let Some(Message::Texts(texts)) = parse(json!({"type": TEXTS, "body": {"version": 2,
            "messages": [
                {"_id": 3, "thread_id": 2, "addresses": [{"address": "+351912"}], "body": "Hey",
                 "date": 3, "type": 1, "read": 0, "sub_id": -1},
                {"body": "no thread"}]}}))
        else {
            panic!("not texts");
        };
        assert_eq!(texts.len(), 1);
        assert!(!texts[0].sent && !texts[0].read && texts[0].sim.is_none());
        let call = |body: Value| match parse(json!({"type": CALL, "body": body})) {
            Some(Message::Call(call)) => call,
            other => panic!("{other:?}"),
        };
        let ringing = call(json!({"event": "ringing", "phoneNumber": "912"}));
        assert_eq!(
            (ringing.state, ringing.who.as_str()),
            (CallState::Ringing, "912")
        );
        let over = call(json!({"event": "ringing", "isCancel": "true", "contactName": "Ana"}));
        assert_eq!((over.state, over.who.as_str()), (CallState::Over, "Ana"));
    }

    #[test]
    fn every_request_is_one_it_says_it_sends() {
        let all = [
            Request::Notifications,
            Request::Dismiss("1".into()),
            Request::Clipboard("a".into()),
            Request::Ring,
            Request::Players,
            Request::Conversations,
            Request::Silence,
            Request::SendText {
                to: vec!["1".into()],
                body: "a".into(),
                sim: None,
            },
        ];
        for request in all {
            let kind = request.packet().kind;
            assert!(OUTGOING.contains(&kind.as_str()), "{kind}");
        }
    }

    #[test]
    fn reads_contacts() {
        let packet = Packet::new(CONTACTS)
            .with("uids", vec!["1", "2", "3"])
            .with(
                "1",
                "BEGIN:VCARD\r\nVERSION:2.1\r\nFN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Jo=C3=A3o\r\n\
                 TEL;CELL:+351 912 345 678\r\nPHOTO;ENCODING=BASE64;JPEG:AAAA\r\nEND:VCARD",
            )
            .with("2", "FN:No number");
        let expected = vec![("Jo\u{e3}o".to_owned(), vec!["+351 912 345 678".to_owned()])];
        assert_eq!(read(&packet), Some(Message::Contacts(expected)));
    }
}
