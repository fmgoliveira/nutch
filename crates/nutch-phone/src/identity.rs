//! Who a device says it is.

use nutch_core::phone::Kind;
use serde_json::Value;

use crate::packet::Packet;

pub const IDENTITY: &str = "kdeconnect.identity";
/// The version spoken here, and the oldest that is still answered.
pub const VERSION: i64 = 8;
pub const OLDEST: i64 = 7;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub version: i64,
    /// What it takes, as packet types.
    pub incoming: Vec<String>,
}

impl Identity {
    /// `None` for anything that is not a usable identity.
    pub fn read(packet: &Packet) -> Option<Self> {
        let id = packet.text("deviceId").filter(|id| valid_id(id))?;
        let version = packet.number("protocolVersion")?;
        let name = clean_name(packet.text("deviceName")?);
        (packet.kind == IDENTITY && version >= OLDEST && !name.is_empty()).then(|| Self {
            id: id.to_owned(),
            name,
            kind: match packet.text("deviceType") {
                Some("phone") => Kind::Phone,
                Some("tablet") => Kind::Tablet,
                _ => Kind::Other,
            },
            version,
            incoming: packet
                .list("incomingCapabilities")
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        })
    }
}

/// This computer's own identity.
pub fn packet(id: &str, name: &str, incoming: &[&str], outgoing: &[&str]) -> Packet {
    Packet::new(IDENTITY)
        .with("deviceId", id)
        .with("deviceName", clean_name(name))
        .with("deviceType", "desktop")
        .with("protocolVersion", VERSION)
        .with("incomingCapabilities", incoming.to_vec())
        .with("outgoingCapabilities", outgoing.to_vec())
}

pub fn valid_id(id: &str) -> bool {
    (32..=38).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// 1 to 32 characters without the punctuation the protocol refuses.
pub fn clean_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| !c.is_control() && !"\"',;:.!?()[]<>".contains(*c))
        .take(32)
        .collect();
    kept.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "740bd4b9b4184ee497d6caf1da8151be";

    #[test]
    fn reads_its_own_identity() {
        let sent = packet(ID, "Francisco's PC", &["kdeconnect.ping"], &[]);
        let read = Identity::read(&sent).unwrap();
        assert_eq!(read.name, "Franciscos PC");
        assert_eq!((read.version, read.kind), (8, Kind::Other));
        assert_eq!(read.incoming, ["kdeconnect.ping"]);
    }

    #[test]
    fn refuses_what_is_not_one() {
        let good = || packet(ID, "Pixel", &[], &[]);
        assert!(Identity::read(&good()).is_some());
        assert!(Identity::read(&good().with("deviceId", "../../evil")).is_none());
        assert!(Identity::read(&good().with("deviceName", "<>")).is_none());
        assert!(Identity::read(&good().with("protocolVersion", 6)).is_none());
        let mut other = good();
        other.kind = "kdeconnect.pair".into();
        assert!(Identity::read(&other).is_none());
    }
}
