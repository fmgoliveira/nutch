//! The network connection as the island shows it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Offline,
    Ethernet,
    Wifi,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub link: Link,
    /// The Wi-Fi network name, also of one joined beside a wired connection;
    /// empty without one or if Windows withholds it.
    pub ssid: String,
    /// Wi-Fi signal, 0 to 100.
    pub quality: u8,
    pub ip: String,
}

/// One of five levels, as the YASB icons: 0, 1-24, 25-49, 50-74, 75-100.
pub fn level(quality: u8) -> usize {
    match quality {
        0 => 0,
        1..=24 => 1,
        25..=49 => 2,
        50..=74 => 3,
        _ => 4,
    }
}

pub fn glyph(network: &Network) -> char {
    const WIFI: [char; 5] = ['\u{E871}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];
    match network.link {
        Link::Wifi => WIFI[level(network.quality)],
        Link::Ethernet => '\u{E839}',
        Link::Offline => '\u{EB55}',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_levels() {
        let levels: Vec<_> = [0, 1, 24, 25, 49, 50, 74, 75, 100]
            .into_iter()
            .map(level)
            .collect();
        assert_eq!(levels, [0, 1, 1, 2, 2, 3, 3, 4, 4]);
    }
}
