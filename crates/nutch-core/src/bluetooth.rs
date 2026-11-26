//! Bluetooth radio and connected devices.

use crate::config::Bluetooth as Settings;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// Percent, where Windows exposes it.
    pub battery: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bluetooth {
    /// `None` without a radio.
    pub radio_on: Option<bool>,
    /// Connected devices, by name.
    pub devices: Vec<Device>,
}

pub const ICON: char = '\u{E702}';

/// The icon of a device: the first alias whose key its name contains, else the
/// Bluetooth icon.
pub fn icon(settings: &Settings, device: &str) -> char {
    let device = device.to_lowercase();
    settings
        .aliases
        .iter()
        .filter(|(key, _)| device.contains(&key.to_lowercase()))
        .find_map(|(_, name)| named(name))
        .unwrap_or(ICON)
}

fn named(name: &str) -> Option<char> {
    match name {
        "headphones" => Some('\u{E7F6}'),
        _ => None,
    }
}

/// The devices of `now` that were not connected `before`.
pub fn connected<'a>(before: &Bluetooth, now: &'a Bluetooth) -> Vec<&'a Device> {
    now.devices
        .iter()
        .filter(|device| !before.devices.iter().any(|old| old.name == device.name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(names: &[&str]) -> Bluetooth {
        Bluetooth {
            radio_on: Some(true),
            devices: names
                .iter()
                .map(|name| Device {
                    name: (*name).into(),
                    battery: None,
                })
                .collect(),
        }
    }

    #[test]
    fn aliases_match_part_of_the_name() {
        let settings = Settings::default();
        assert_eq!(icon(&settings, "Galaxy BUDS2 Pro"), '\u{E7F6}');
        assert_eq!(icon(&settings, "MX Master"), ICON);
    }

    #[test]
    fn only_new_devices_are_connections() {
        let now = with(&["a", "b"]);
        let new = connected(&with(&["a"]), &now);
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].name, "b");
        assert!(connected(&now, &with(&["a"])).is_empty());
    }
}
