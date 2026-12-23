//! What the settings app and the island tell each other to link a phone: the
//! link runs in the island, and the buttons are in the settings app. Each
//! side sends JSON in a `WM_COPYDATA` to a window of the other.

use serde::{Deserialize, Serialize};

use crate::phone::{Battery, Phones};

/// The class of the island's window that takes [`Order`]s.
pub const ISLAND: &str = "NutchController";
/// `dwData` of both messages.
pub const MARK: usize = 0x4E50_4431;
/// Nothing longer is read.
pub const LONGEST: usize = 64 * 1024;

/// From the settings app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    /// Tell the window that sent this how things are, now and from now on.
    Watch,
    /// No longer; a pairing under way ends too.
    Leave,
    /// Let phones in to pair, or stop that.
    Pairing(bool),
    Pair(String),
    /// Whether both sides show the same code.
    Answer(bool),
    Unpair(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub percent: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    pub name: String,
    pub code: String,
    /// The phone asked, so the answer is given here.
    pub asked: bool,
}

/// How things are, for the settings app.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Desk {
    pub pairing: bool,
    /// Phones that could be paired: id and name.
    pub nearby: Vec<(String, String)>,
    pub prompt: Option<Prompt>,
    /// Why the last pairing came to nothing.
    pub failed: Option<String>,
    pub paired: Vec<Paired>,
}

impl Desk {
    pub fn new(phones: &Phones) -> Self {
        // One that only notifies was not linked here, so it is not unlinked.
        let linked = phones.phones.iter().filter(|phone| !phone.bluetooth);
        let paired = linked.map(|phone| Paired {
            id: phone.id.clone(),
            name: phone.name.clone(),
            connected: phone.connected,
            percent: phone.battery.map(|Battery { percent, .. }| percent),
        });
        Self {
            pairing: phones.pairing,
            nearby: phones.nearby.clone(),
            prompt: phones.prompt.as_ref().map(|prompt| Prompt {
                name: prompt.name.clone(),
                code: prompt.code.clone(),
                asked: prompt.asked,
            }),
            failed: phones.failed.clone(),
            paired: paired.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_read_the_same() {
        let phones = Phones {
            pairing: true,
            nearby: vec![("a".into(), "S23".into())],
            ..Phones::default()
        };
        let desk = Desk::new(&phones);
        let sent = serde_json::to_vec(&desk).unwrap();
        assert_eq!(serde_json::from_slice::<Desk>(&sent).unwrap(), desk);
        let order = serde_json::to_vec(&Order::Pair("a".into())).unwrap();
        let read = serde_json::from_slice::<Order>(&order).unwrap();
        assert_eq!(read, Order::Pair("a".into()));
    }
}
