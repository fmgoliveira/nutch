//! The Controls view: what it can show, and the arithmetic of its sliders and
//! power buttons.

use crate::power::{Battery, natural_time};

/// One notch of a classic wheel.
const WHEEL_DELTA: i32 = 120;
/// `docs/DESIGN.md#components`: the wheel over a slider moves it by this much.
const WHEEL_STEP: i32 = 2;
/// How long a restart or shutdown button waits for its second click.
pub const CONFIRM_MS: u64 = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Wifi,
    Bluetooth,
    Dnd,
    MicMute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Volume,
    Brightness,
    Mic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Shutdown,
}

/// The Windows 11 power mode, an overlay on the power plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Efficiency,
    Balanced,
    Performance,
}

impl Toggle {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "wifi" => Some(Toggle::Wifi),
            "bluetooth" => Some(Toggle::Bluetooth),
            "dnd" => Some(Toggle::Dnd),
            "mic_mute" => Some(Toggle::MicMute),
            _ => None,
        }
    }
}

impl Slider {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "volume" => Some(Slider::Volume),
            "brightness" => Some(Slider::Brightness),
            "mic" => Some(Slider::Mic),
            _ => None,
        }
    }
}

impl Power {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "lock" => Some(Power::Lock),
            "sleep" => Some(Power::Sleep),
            "restart" => Some(Power::Restart),
            "shutdown" => Some(Power::Shutdown),
            _ => None,
        }
    }

    /// Whether a first click only arms the button.
    pub fn confirms(self) -> bool {
        matches!(self, Power::Restart | Power::Shutdown)
    }
}

/// The known names of a config list, each once, in its order.
pub fn parse<T: PartialEq>(names: &[String], read: impl Fn(&str) -> Option<T>) -> Vec<T> {
    let mut found = Vec::new();
    for name in names {
        if let Some(item) = read(name)
            && !found.contains(&item)
        {
            found.push(item);
        }
    }
    found
}

/// Whether a click now runs what was armed at `armed_ms`.
pub fn confirmed(armed_ms: Option<u64>, now_ms: u64) -> bool {
    armed_ms.is_some_and(|armed| now_ms.saturating_sub(armed) <= CONFIRM_MS)
}

/// The value of a track from `left` and `width` pixels wide at `x`.
pub fn value_at(x: f32, left: f32, width: f32) -> u8 {
    if width <= 0.0 {
        return 0;
    }
    (((x - left) / width).clamp(0.0, 1.0) * 100.0).round() as u8
}

/// The value after the wheel turned; away from the user raises it.
pub fn wheeled(value: u8, delta: i32) -> u8 {
    // A touchpad sends parts of a notch; each still moves one step.
    let notches = match delta / WHEEL_DELTA {
        0 => delta.signum(),
        whole => whole,
    };
    (i32::from(value) + notches * WHEEL_STEP).clamp(0, 100) as u8
}

/// `87% · −12 W · 3 h 20 min`, leaving out what is not known.
pub fn battery_line(battery: &Battery) -> String {
    let mut parts = vec![format!("{}%", battery.percent)];
    if let Some(watts) = battery.watts.filter(|watts| watts.abs() >= 0.5) {
        let sign = if watts < 0.0 { "\u{2212}" } else { "+" };
        parts.push(format!("{sign}{:.0} W", watts.abs()));
    }
    if let Some(seconds) = battery.seconds_left.filter(|_| !battery.on_ac) {
        parts.push(natural_time(seconds));
    }
    parts.join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_known_name_once() {
        let names = ["dnd", "nope", "wifi", "dnd"].map(str::to_owned);
        assert_eq!(
            parse(&names, Toggle::from_name),
            [Toggle::Dnd, Toggle::Wifi]
        );
    }

    #[test]
    fn a_second_click_counts_for_three_seconds() {
        assert!(!confirmed(None, 10));
        assert!(confirmed(Some(1000), 4000));
        assert!(!confirmed(Some(1000), 4001));
    }

    #[test]
    fn a_track_reads_from_end_to_end() {
        assert_eq!(value_at(5.0, 10.0, 200.0), 0);
        assert_eq!(value_at(110.0, 10.0, 200.0), 50);
        assert_eq!(value_at(500.0, 10.0, 200.0), 100);
    }

    #[test]
    fn the_wheel_moves_by_two() {
        assert_eq!(wheeled(50, 120), 52);
        assert_eq!(wheeled(50, -240), 46);
        assert_eq!(wheeled(50, 30), 52);
        assert_eq!(wheeled(99, 120), 100);
        assert_eq!(wheeled(1, -120), 0);
    }

    #[test]
    fn says_what_the_battery_is_doing() {
        let battery = Battery {
            percent: 87,
            on_ac: false,
            charging: false,
            watts: Some(-12.3),
            seconds_left: Some(12000),
            mode: None,
        };
        assert_eq!(
            battery_line(&battery),
            "87% \u{b7} \u{2212}12 W \u{b7} 3 h 20 min"
        );
        let plugged = Battery {
            on_ac: true,
            watts: Some(0.0),
            ..battery
        };
        assert_eq!(battery_line(&plugged), "87%");
    }
}
