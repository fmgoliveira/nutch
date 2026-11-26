//! strftime formats and when a clock showing one next changes.

use chrono::format::{Item, Numeric, StrftimeItems};

/// How often what a format shows can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tick {
    Minute,
    Second,
}

/// Whether chrono can use the format; formatting with a bad one panics.
pub fn is_valid(format: &str) -> bool {
    !StrftimeItems::new(format).any(|item| item == Item::Error)
}

pub fn tick(format: &str) -> Tick {
    let seconds = StrftimeItems::new(format).any(|item| match item {
        Item::Numeric(numeric, _) => matches!(
            numeric,
            Numeric::Second | Numeric::Nanosecond | Numeric::Timestamp
        ),
        Item::Fixed(fixed) => format!("{fixed:?}").contains("Nanosecond"),
        _ => false,
    });
    if seconds { Tick::Second } else { Tick::Minute }
}

/// Milliseconds from `second` and `millisecond` of the current minute until the
/// next change.
pub fn until_next(tick: Tick, second: u32, millisecond: u32) -> u32 {
    let millisecond = millisecond.min(999);
    match tick {
        Tick::Second => 1000 - millisecond,
        Tick::Minute => 60_000 - (second.min(59) * 1000 + millisecond),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_formats_with_seconds_tick_every_second() {
        assert_eq!(tick("%H:%M"), Tick::Minute);
        assert_eq!(tick("%A, %d %B %Y %H:%M:%S"), Tick::Second);
        for format in ["%T", "%X", "%s", "%c", "%.3f"] {
            assert_eq!(tick(format), Tick::Second, "{format}");
        }
        assert_eq!(tick("100%% %M"), Tick::Minute);
    }

    #[test]
    fn rejects_formats_chrono_cannot_use() {
        assert!(is_valid("%H:%M"));
        assert!(!is_valid("%"));
        assert!(!is_valid("%Q"));
    }

    #[test]
    fn waits_until_the_boundary() {
        assert_eq!(until_next(Tick::Minute, 0, 0), 60_000);
        assert_eq!(until_next(Tick::Minute, 59, 999), 1);
        assert_eq!(until_next(Tick::Second, 12, 400), 600);
    }
}
