//! Battery state, what it looks like and when it announces itself.

/// The Windows power mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    BatterySaver,
    BetterBattery,
    Balanced,
    HighPerformance,
    MaxPerformance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub on_ac: bool,
    pub charging: bool,
    /// Positive while charging, negative while draining.
    pub watts: Option<f32>,
    pub seconds_left: Option<u32>,
    pub mode: Option<Mode>,
}

/// `status_thresholds` of the YASB setup.
pub const CRITICAL: u8 = 10;
pub const LOW: u8 = 25;

/// How worrying the level is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Normal,
    Low,
    Critical,
}

pub fn severity(battery: &Battery) -> Severity {
    match battery.percent {
        _ if battery.on_ac => Severity::Normal,
        percent if percent <= CRITICAL => Severity::Critical,
        percent if percent <= LOW => Severity::Low,
        _ => Severity::Normal,
    }
}

/// The battery icon of the icon font for a level.
pub fn glyph(percent: u8, charging: bool) -> char {
    let tenth = u32::from(percent.min(100) / 10);
    let code = match (charging, tenth) {
        (false, 10) => 0xE83F,
        (false, n) => 0xE850 + n,
        (true, 10) => 0xEA93,
        (true, n) => 0xE85A + n,
    };
    char::from_u32(code).unwrap_or('\u{E850}')
}

/// The level that was just crossed while draining, if `before` was above one of
/// `levels` and `now` is at or under it.
pub fn crossed(before: &Battery, now: &Battery, levels: &[u8]) -> Option<u8> {
    if now.on_ac {
        return None;
    }
    levels
        .iter()
        .copied()
        .filter(|&level| now.percent <= level && (before.percent > level || before.on_ac))
        .min()
}

/// `1 h 5 min`, `45 min`.
pub fn natural_time(seconds: u32) -> String {
    let minutes = seconds.div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percent: u8, on_ac: bool) -> Battery {
        Battery {
            percent,
            on_ac,
            charging: on_ac,
            watts: None,
            seconds_left: None,
            mode: None,
        }
    }

    #[test]
    fn each_low_level_is_announced_once() {
        let levels = [20, 10];
        let at = |a, b| crossed(&battery(a, false), &battery(b, false), &levels);
        assert_eq!(at(21, 20), Some(20));
        assert_eq!(at(20, 19), None);
        assert_eq!(at(11, 10), Some(10));
        assert_eq!(at(50, 5), Some(10));
        // Unplugging already under a level announces it.
        assert_eq!(
            crossed(&battery(15, true), &battery(15, false), &levels),
            Some(20)
        );
        assert_eq!(
            crossed(&battery(21, false), &battery(20, true), &levels),
            None
        );
    }

    #[test]
    fn thresholds_color_only_a_draining_battery() {
        assert_eq!(severity(&battery(10, false)), Severity::Critical);
        assert_eq!(severity(&battery(25, false)), Severity::Low);
        assert_eq!(severity(&battery(26, false)), Severity::Normal);
        assert_eq!(severity(&battery(5, true)), Severity::Normal);
    }

    #[test]
    fn picks_an_icon_per_tenth() {
        assert_eq!(glyph(0, false), '\u{E850}');
        assert_eq!(glyph(55, false), '\u{E855}');
        assert_eq!(glyph(100, false), '\u{E83F}');
        assert_eq!(glyph(100, true), '\u{EA93}');
    }

    #[test]
    fn writes_time_naturally() {
        assert_eq!(natural_time(2700), "45 min");
        assert_eq!(natural_time(3600), "1 h");
        assert_eq!(natural_time(3900), "1 h 5 min");
    }
}
