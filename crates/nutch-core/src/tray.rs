//! The notification area as applications describe it: reading their
//! `Shell_NotifyIcon` messages and keeping the icons they add up.
//!
//! The layout of the message is not documented. It is a signature, the
//! operation and a `NOTIFYICONDATAW` whose handles are 32 bits wide; shorter,
//! older forms leave out the fields at the end.

use std::sync::Arc;

use crate::store::Pixels;

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SET_VERSION: u32 = 4;

const HAS_MESSAGE: u32 = 0x01;
const HAS_ICON: u32 = 0x02;
const HAS_TIP: u32 = 0x04;
const HAS_STATE: u32 = 0x08;
const HAS_INFO: u32 = 0x10;
const HAS_GUID: u32 = 0x20;
const HIDDEN: u32 = 0x01;

/// `WM_CONTEXTMENU`.
pub const CONTEXT_MENU: u32 = 0x7B;
/// `NIN_SELECT`.
pub const SELECT: u32 = 0x400;

/// What names an icon: its GUID if it gives one, else its window and number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Guid([u8; 16]),
    Window(u32, u32),
}

/// One message, with only the fields it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub operation: u32,
    pub window: u32,
    pub id: u32,
    pub guid: Option<[u8; 16]>,
    pub callback: Option<u32>,
    /// A handle, valid while the message is being handled.
    pub icon: Option<u32>,
    pub tip: Option<String>,
    pub hidden: Option<bool>,
    /// The behavior asked for: always with `NIM_SETVERSION`, and with an add
    /// or a change when the application filled it in.
    pub version: Option<u32>,
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4)
        .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn text(data: &[u8], at: usize, characters: usize) -> String {
    let bytes = data.get(at..).unwrap_or_default();
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .take(characters)
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The behavior a message asks for. `NIM_SETVERSION` is the documented way.
/// Many applications (Qt's, OneDrive) also fill the field in when they add
/// their icon, then skip `NIM_SETVERSION` when that add fails: and it fails
/// when they add it again because we asked, since Explorer already has it.
/// The field doubles as a balloon's timeout, so an add counts only without a
/// balloon and with a version that exists.
fn version(operation: u32, flags: u32, field: Option<u32>) -> Option<u32> {
    match operation {
        SET_VERSION => Some(field.unwrap_or(0)),
        ADD | MODIFY if flags & HAS_INFO == 0 => field.filter(|v| (3..=4).contains(v)),
        _ => None,
    }
}

/// Reads the data of one message; `None` if it is too short to name an icon.
pub fn parse(data: &[u8]) -> Option<Update> {
    let operation = word(data, 4)?;
    let window = word(data, 12)?;
    let id = word(data, 16)?;
    let flags = word(data, 20)?;
    let has = |flag| flags & flag != 0;
    let guid = has(HAS_GUID)
        .then(|| data.get(944..960))
        .flatten()
        .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
        .filter(|guid| guid != &[0; 16]);
    let hidden = has(HAS_STATE)
        .then(|| Some((word(data, 288)?, word(data, 292)?)))
        .flatten()
        .filter(|(_, mask)| mask & HIDDEN != 0)
        .map(|(state, _)| state & HIDDEN != 0);
    Some(Update {
        operation,
        window,
        id,
        guid,
        callback: has(HAS_MESSAGE).then(|| word(data, 24)).flatten(),
        icon: has(HAS_ICON).then(|| word(data, 28)).flatten(),
        tip: has(HAS_TIP).then(|| text(data, 32, 128)),
        hidden,
        version: version(operation, flags, word(data, 808)),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub key: Key,
    pub window: u32,
    pub id: u32,
    /// The message the application hears clicks through.
    pub callback: u32,
    /// The behavior it asked for; 4 is the current one. `None` if we never
    /// heard: an application whose add fails because Explorer already has the
    /// icon (we asked for it again) may then skip `NIM_SETVERSION`.
    pub version: Option<u32>,
    pub tip: String,
    pub hidden: bool,
    pub image: Option<Arc<Pixels>>,
    /// The name of the program that owns it.
    pub app: String,
}

impl Icon {
    /// What to call it: the first line of its tooltip, else its program.
    pub fn name(&self) -> &str {
        self.tip
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or(&self.app)
    }
}

/// The icons, in the order they arrived.
#[derive(Default)]
pub struct Area {
    pub icons: Vec<Icon>,
}

impl Area {
    fn find(&self, update: &Update) -> Option<usize> {
        self.icons.iter().position(|icon| match update.guid {
            Some(guid) => icon.key == Key::Guid(guid),
            None => icon.window == update.window && icon.id == update.id,
        })
    }

    /// Applies a message. `image` is the picture of the icon it carries.
    /// Returns whether anything changed.
    pub fn apply(&mut self, update: &Update, image: Option<Arc<Pixels>>) -> bool {
        let found = self.find(update);
        match update.operation {
            DELETE => match found {
                Some(index) => {
                    self.icons.remove(index);
                    true
                }
                None => false,
            },
            SET_VERSION => match (found, update.version) {
                (Some(index), Some(version)) if self.icons[index].version != Some(version) => {
                    self.icons[index].version = Some(version);
                    true
                }
                _ => false,
            },
            ADD | MODIFY => {
                let index = found.unwrap_or_else(|| {
                    self.icons.push(Icon {
                        key: update
                            .guid
                            .map_or(Key::Window(update.window, update.id), Key::Guid),
                        window: update.window,
                        id: update.id,
                        callback: 0,
                        version: None,
                        tip: String::new(),
                        hidden: false,
                        image: None,
                        app: String::new(),
                    });
                    self.icons.len() - 1
                });
                let icon = &mut self.icons[index];
                let before = icon.clone();
                // An application that restarted keeps its GUID under a new
                // window.
                icon.window = update.window;
                icon.id = update.id;
                if let Some(callback) = update.callback {
                    icon.callback = callback;
                }
                if let Some(tip) = &update.tip {
                    icon.tip.clone_from(tip);
                }
                if let Some(hidden) = update.hidden {
                    icon.hidden = hidden;
                }
                if let Some(version) = update.version {
                    icon.version = Some(version);
                }
                if image.is_some() {
                    icon.image = image;
                }
                found.is_none() || *icon != before
            }
            _ => false,
        }
    }
}

/// The window messages a click stands for, as `(message, number)` pairs the
/// application expects: `wparam` and `lparam` of its callback message.
///
/// With an unknown version, the mouse messages go the old way and what the
/// click meant goes the way of version 4. An old application finds nothing it
/// knows in the latter, and a version 4 one gets the pointer it expects.
pub fn click(icon: &Icon, messages: &[u32], pointer: (i32, i32)) -> Vec<(usize, isize)> {
    messages
        .iter()
        .map(|&message| {
            let current = match icon.version {
                Some(version) => version >= 4,
                None => matches!(message, CONTEXT_MENU | SELECT),
            };
            if current {
                let at = (pointer.0 as u16 as usize) | ((pointer.1 as u16 as usize) << 16);
                let what = (message & 0xFFFF) | (icon.id << 16);
                (at, what as i32 as isize)
            } else {
                (icon.id as usize, message as isize)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(operation: u32, flags: u32, tip: &str, state: u32) -> Vec<u8> {
        let mut data = vec![0u8; 964];
        let mut put = |at: usize, value: u32| {
            data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        put(4, operation);
        put(12, 100);
        put(16, 7);
        put(20, flags);
        put(24, 0x8001);
        put(28, 55);
        put(288, state);
        put(292, HIDDEN);
        for (index, unit) in tip.encode_utf16().enumerate() {
            data[32 + 2 * index..34 + 2 * index].copy_from_slice(&unit.to_le_bytes());
        }
        data
    }

    #[test]
    fn reads_only_the_fields_flagged() {
        let update = parse(&message(ADD, HAS_ICON | HAS_TIP, "Steam", 0)).unwrap();
        assert_eq!((update.window, update.id), (100, 7));
        assert_eq!(update.icon, Some(55));
        assert_eq!(update.tip.as_deref(), Some("Steam"));
        assert_eq!(update.callback, None);
        assert_eq!(update.hidden, None);
        assert_eq!(update.guid, None);
        assert_eq!(parse(&[0; 16]), None);
        // An old, short form.
        let short = &message(ADD, HAS_ICON | HAS_STATE, "", 1)[..40];
        assert_eq!(parse(short).unwrap().hidden, None);
    }

    #[test]
    fn adds_changes_and_removes() {
        let mut area = Area::default();
        let add = parse(&message(ADD, HAS_MESSAGE | HAS_TIP, "a", 0)).unwrap();
        assert!(area.apply(&add, None));
        assert!(!area.apply(&add, None));
        assert_eq!(area.icons[0].callback, 0x8001);
        let hide = parse(&message(MODIFY, HAS_STATE, "", 1)).unwrap();
        assert!(area.apply(&hide, None));
        assert!(area.icons[0].hidden);
        assert_eq!(area.icons[0].tip, "a");
        let delete = parse(&message(DELETE, 0, "", 0)).unwrap();
        assert!(area.apply(&delete, None));
        assert!(area.icons.is_empty());
        assert!(!area.apply(&delete, None));
    }

    #[test]
    fn learns_the_version_from_an_add() {
        let with = |operation, flags, version: u32| {
            let mut data = message(operation, flags, "", 0);
            data[808..812].copy_from_slice(&version.to_le_bytes());
            parse(&data).unwrap()
        };
        let mut area = Area::default();
        // As Qt adds its icon again, without NIM_SETVERSION after.
        assert!(area.apply(&with(ADD, HAS_MESSAGE, 4), None));
        assert_eq!(area.icons[0].version, Some(4));
        // A change that leaves the field empty keeps it.
        area.apply(&with(MODIFY, HAS_TIP, 0), None);
        assert_eq!(area.icons[0].version, Some(4));
        // There it is a balloon's timeout.
        assert_eq!(with(ADD, HAS_INFO, 4).version, None);
        assert_eq!(with(ADD, 0, 10_000).version, None);
        assert_eq!(with(SET_VERSION, 0, 0).version, Some(0));
        assert!(area.apply(&with(SET_VERSION, 0, 0), None));
        assert_eq!(area.icons[0].version, Some(0));
    }

    #[test]
    fn packs_clicks_by_version() {
        let mut icon = Icon {
            key: Key::Window(1, 7),
            window: 1,
            id: 7,
            callback: 0x8001,
            version: Some(0),
            tip: String::new(),
            hidden: false,
            image: None,
            app: "Steam".into(),
        };
        assert_eq!(icon.name(), "Steam");
        icon.tip = " 
Updating"
            .into();
        assert_eq!(icon.name(), "Updating");
        assert_eq!(click(&icon, &[0x202], (10, 20)), [(7, 0x202)]);
        icon.version = Some(4);
        assert_eq!(
            click(&icon, &[0x202], (10, 20)),
            [(0x0014_000A, 0x0007_0202)]
        );
        // Unknown: the button the old way, what it meant the new way.
        icon.version = None;
        assert_eq!(
            click(&icon, &[0x205, CONTEXT_MENU], (10, 20)),
            [(7, 0x205), (0x0014_000A, 0x0007_007B)]
        );
    }
}
