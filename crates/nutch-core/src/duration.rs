//! Durations written as `250ms`, `2.5s`, `10m` or `4h`.

use std::borrow::Cow;
use std::time::Duration;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dur(pub Duration);

impl Dur {
    pub const fn millis(ms: u64) -> Self {
        Dur(Duration::from_millis(ms))
    }

    pub const fn secs(s: u64) -> Self {
        Dur(Duration::from_secs(s))
    }

    pub fn as_millis(self) -> u64 {
        self.0.as_millis() as u64
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = || format!("{text:?} is not a duration like 250ms, 2.5s, 10m or 4h");
        let unit_at = text
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .ok_or_else(bad)?;
        let (number, unit) = text.split_at(unit_at);
        let number: f64 = number.parse().map_err(|_| bad())?;
        let milliseconds = number
            * match unit {
                "ms" => 1.0,
                "s" => 1_000.0,
                "m" => 60_000.0,
                "h" => 3_600_000.0,
                _ => return Err(bad()),
            };
        // A year is far beyond anything a setting means.
        if !(0.0..=31_536_000_000.0).contains(&milliseconds) {
            return Err(bad());
        }
        Ok(Dur::millis(milliseconds.round() as u64))
    }
}

impl std::fmt::Display for Dur {
    /// The largest unit that writes the value exactly.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ms = self.as_millis();
        match ms {
            0 => write!(f, "0ms"),
            _ if ms.is_multiple_of(3_600_000) => write!(f, "{}h", ms / 3_600_000),
            _ if ms.is_multiple_of(60_000) => write!(f, "{}m", ms / 60_000),
            _ if ms.is_multiple_of(1_000) => write!(f, "{}s", ms / 1_000),
            _ if ms > 1_000 && ms.is_multiple_of(100) => write!(f, "{}s", ms as f64 / 1_000.0),
            _ => write!(f, "{ms}ms"),
        }
    }
}

impl<'de> Deserialize<'de> for Dur {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Dur::parse(&text).map_err(D::Error::custom)
    }
}

impl Serialize for Dur {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl JsonSchema for Dur {
    fn schema_name() -> Cow<'static, str> {
        "Duration".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^[0-9]+(\\.[0-9]+)?(ms|s|m|h)$"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_unit() {
        assert_eq!(Dur::parse("250ms"), Ok(Dur::millis(250)));
        assert_eq!(Dur::parse("2.5s"), Ok(Dur::millis(2_500)));
        assert_eq!(Dur::parse("10m"), Ok(Dur::secs(600)));
        assert_eq!(Dur::parse("4h"), Ok(Dur::secs(14_400)));
    }

    #[test]
    fn rejects_other_text() {
        for text in ["", "5", "ms", "5d", "-1s", "1..5s", "5 s"] {
            assert!(Dur::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn writes_what_it_reads() {
        for text in ["0ms", "250ms", "2.5s", "40s", "10m", "4h", "1.2s"] {
            assert_eq!(Dur::parse(text).unwrap().to_string(), text);
        }
    }
}
