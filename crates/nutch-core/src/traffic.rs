//! Network traffic: byte counters to speeds, and how a speed reads. Pure.

use std::collections::HashMap;
use std::time::Duration;

/// Bytes received and sent so far, per interface.
pub type Counters = HashMap<u64, (u64, u64)>;

/// Bytes a second, down and up, summed over the interfaces both readings have.
/// One that came or went, or whose counter restarted, adds nothing.
pub fn speeds(before: &Counters, now: &Counters, elapsed: Duration) -> (u64, u64) {
    let seconds = elapsed.as_secs_f64();
    if seconds <= 0.0 {
        return (0, 0);
    }
    let (mut down, mut up) = (0u64, 0u64);
    for (interface, &(received, sent)) in now {
        if let Some(&(was_received, was_sent)) = before.get(interface) {
            down += received.saturating_sub(was_received);
            up += sent.saturating_sub(was_sent);
        }
    }
    let rate = |bytes: u64| (bytes as f64 / seconds).round() as u64;
    (rate(down), rate(up))
}

/// A speed in a few characters: `850`, `12K`, `1.2M`, in binary units of bytes
/// a second.
pub fn short(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["K", "M", "G"];
    if bytes < 1000 {
        return bytes.to_string();
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value < 9.95 {
        format!("{value:.1}{}", UNITS[unit])
    } else {
        format!("{value:.0}{}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_what_both_readings_have() {
        let before = Counters::from([(1, (100, 10)), (2, (500, 500)), (3, (9, 9))]);
        let now = Counters::from([(1, (2100, 1010)), (2, (400, 600)), (4, (50, 50))]);
        assert_eq!(speeds(&before, &now, Duration::from_secs(2)), (1000, 550));
        assert_eq!(speeds(&before, &now, Duration::ZERO), (0, 0));
    }

    #[test]
    fn speeds_stay_short() {
        assert_eq!(short(0), "0");
        assert_eq!(short(850), "850");
        assert_eq!(short(12 * 1024), "12K");
        assert_eq!(short(1_258_291), "1.2M");
        assert_eq!(short(1023 * 1024), "1.0M");
        assert_eq!(short(250 << 20), "250M");
    }
}
