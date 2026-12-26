//! Claude usage (D14): what the OAuth usage endpoint answers, when a limit was
//! crossed and how a reset time reads. Pure.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::{ClaudeRing, Config};

/// One limit: how much of it is used and when it starts over.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    /// 0 to 100.
    pub percent: f32,
    /// RFC 3339.
    pub resets_at: Option<String>,
}

impl Limit {
    fn expire(&mut self, now: DateTime<Utc>) {
        let passed = self
            .resets_at
            .as_deref()
            .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
            .is_some_and(|at| at.with_timezone(&Utc) <= now);
        if passed {
            *self = Limit::default();
        }
    }
}

/// A per-model weekly limit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub name: String,
    pub limit: Limit,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub five_hour: Limit,
    pub seven_day: Limit,
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// `None` until a figure was ever fetched.
    pub record: Option<Record>,
    /// Claude Code's token has expired, so the figures cannot be renewed until
    /// Claude Code renews it.
    pub stale: bool,
}

impl Record {
    pub fn ring(&self, ring: ClaudeRing) -> &Limit {
        match ring {
            ClaudeRing::FiveHour => &self.five_hour,
            ClaudeRing::SevenDay => &self.seven_day,
        }
    }

    /// The record as it stands at `now`, in seconds since 1970: a limit whose reset time has passed
    /// has started over, so it reads 0 % with no reset time until the next
    /// answer says otherwise.
    pub fn as_of(mut self, now: u64) -> Self {
        let Some(now) = DateTime::from_timestamp(i64::try_from(now).unwrap_or(i64::MAX), 0) else {
            return self;
        };
        let models = self.models.iter_mut().map(|m| &mut m.limit);
        for limit in [&mut self.five_hour, &mut self.seven_day]
            .into_iter()
            .chain(models)
        {
            limit.expire(now);
        }
        self
    }

    /// Every limit with its short name.
    pub fn limits(&self) -> impl Iterator<Item = (&str, &Limit)> {
        [("5 h", &self.five_hour), ("7 d", &self.seven_day)]
            .into_iter()
            .chain(self.models.iter().map(|m| (m.name.as_str(), &m.limit)))
    }
}

/// How long the five-hour window is, and the weekly ones (the per-model ones
/// too).
const FIVE_HOURS: Duration = Duration::from_secs(5 * 60 * 60);
const SEVEN_DAYS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The length of the window of the limit that [`Record::limits`] calls `name`.
pub fn length(name: &str) -> Duration {
    if name == "5 h" {
        FIVE_HOURS
    } else {
        SEVEN_DAYS
    }
}

/// How long until `limit`, over a window of `length`, is used up at the average
/// pace of the window so far. `None` when it lasts until it starts over, when
/// it is used up already, and while there is too little to go by: no reset
/// time, less than 5 % of the window gone, or 1 % of use or less.
pub fn runs_out(limit: &Limit, length: Duration, now: DateTime<Utc>) -> Option<Duration> {
    let at = DateTime::parse_from_rfc3339(limit.resets_at.as_deref()?).ok()?;
    // Fails once the reset has passed.
    let left = (at.with_timezone(&Utc) - now).to_std().ok()?;
    let elapsed = length.checked_sub(left)?;
    let percent = f64::from(limit.percent);
    if elapsed < length / 20 || percent <= 1.0 || percent >= 100.0 {
        return None;
    }
    let full = elapsed.as_secs_f64() * (100.0 - percent) / percent;
    (full < left.as_secs_f64()).then(|| Duration::from_secs_f64(full))
}

/// `Runs out in 1 h 20 m`, to say in place of the time to the reset. Nothing
/// where [`runs_out`] has nothing to say, or for figures that are `stale`.
pub fn forecast(limit: &Limit, name: &str, stale: bool, now: DateTime<Utc>) -> Option<String> {
    if stale {
        return None;
    }
    let left = runs_out(limit, length(name), now)?;
    let seconds = i64::try_from(left.as_secs()).ok()?;
    // An estimate that far off is not good to the minute, and a narrow tile has
    // no room for one.
    let hours = (seconds + 1800) / 3600;
    let left = if (5..24).contains(&hours) {
        format!("{hours} h")
    } else {
        span(seconds)
    };
    Some(format!("Runs out in {left}"))
}

/// The longest wait after being told to ask less often, in seconds.
const LONGEST_HOLD: u64 = 15 * 60;

/// How long not to ask after the `refusals`th "too many requests" in a row:
/// `first` seconds, then twice as long each time, up to a quarter of an hour.
pub fn hold(first: u64, refusals: u32) -> u64 {
    let doubled = 1u64 << refusals.saturating_sub(1).min(16);
    first.max(60).saturating_mul(doubled).min(LONGEST_HOLD)
}

/// The record of an answer of `api/oauth/usage`.
pub fn parse(body: &str) -> Option<Record> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let limit = |value: &serde_json::Value, percent: &str| {
        Some(Limit {
            percent: value.get(percent)?.as_f64()? as f32,
            resets_at: value
                .get("resets_at")
                .and_then(|v| v.as_str())
                .map(str::to_owned),
        })
    };
    // A model's weekly limit only appears in `limits`, by its display name.
    let models = value
        .get("limits")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter(|entry| entry.get("kind").and_then(|v| v.as_str()) == Some("weekly_scoped"))
        .filter_map(|entry| {
            Some(Model {
                name: entry
                    .pointer("/scope/model/display_name")?
                    .as_str()?
                    .to_owned(),
                limit: limit(entry, "percent")?,
            })
        })
        .collect();
    Some(Record {
        five_hour: limit(value.get("five_hour")?, "utilization")?,
        seven_day: limit(value.get("seven_day")?, "utilization")?,
        models,
    })
}

/// The levels that announce themselves: the activity's own `at` when set, else
/// the widget's.
pub fn thresholds(config: &Config) -> &[u8] {
    config
        .activities
        .claude_threshold
        .at
        .as_deref()
        .unwrap_or(&config.widgets.claude.thresholds)
}

/// The limits that went past a level since `before`, with their use now and
/// the highest level they passed.
pub fn crossed<'a>(before: &Record, now: &'a Record, at: &[u8]) -> Vec<(&'a str, f32, u8)> {
    now.limits()
        .filter_map(|(name, limit)| {
            let was = before.limits().find(|(other, _)| *other == name)?.1.percent;
            let level = at
                .iter()
                .copied()
                .filter(|&level| was < f32::from(level) && limit.percent >= f32::from(level))
                .max()?;
            Some((name, limit.percent, level))
        })
        .collect()
}

/// The time left until `resets_at`, in its two largest units: `3 d 4 h`,
/// `2 h 10 m`, `5 m`.
pub fn until(resets_at: Option<&str>, now: DateTime<Utc>) -> Option<String> {
    let at = DateTime::parse_from_rfc3339(resets_at?).ok()?;
    Some(span((at.with_timezone(&Utc) - now).num_seconds().max(0)))
}

/// A time in its two largest units.
fn span(seconds: i64) -> String {
    // Rounded up, so that it never says 0 m while there is time left.
    let minutes = (seconds + 59) / 60;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {minutes} m")
    } else {
        format!("{minutes} m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_longer_each_time_it_is_refused() {
        let waits: Vec<u64> = (1..=5).map(|n| hold(120, n)).collect();
        assert_eq!(waits, [120, 240, 480, 900, 900]);
        assert_eq!(hold(0, 1), 60);
        assert_eq!(hold(120, u32::MAX), 900);
    }

    const BODY: &str = r#"{
        "five_hour": {"utilization": 42.4, "resets_at": "2026-11-26T22:00:00+00:00"},
        "seven_day": {"utilization": 80, "resets_at": null},
        "seven_day_opus": null,
        "limits": [
            {"kind": "weekly_scoped", "percent": 12, "resets_at": "2026-11-30T00:00:00Z",
             "scope": {"model": {"display_name": "Opus"}}},
            {"kind": "weekly_all", "percent": 80}
        ]
    }"#;

    #[test]
    fn reads_the_answer() {
        let record = parse(BODY).unwrap();
        assert_eq!(record.five_hour.percent, 42.4);
        assert_eq!(record.seven_day.resets_at, None);
        assert_eq!(record.models.len(), 1);
        assert_eq!(record.models[0].name, "Opus");
        assert_eq!(record.models[0].limit.percent, 12.0);
        assert_eq!(parse("{\"five_hour\": null}"), None);
    }

    #[test]
    fn only_upward_crossings_count() {
        let before = parse(BODY).unwrap();
        let mut now = before.clone();
        now.five_hour.percent = 96.0;
        now.seven_day.percent = 85.0;
        now.models[0].limit.percent = 80.0;
        assert_eq!(
            crossed(&before, &now, &[80, 95]),
            [("5 h", 96.0, 95), ("Opus", 80.0, 80)]
        );
        assert!(crossed(&now, &before, &[80, 95]).is_empty());
    }

    #[test]
    fn the_activity_levels_win() {
        let mut config = Config::default();
        assert_eq!(thresholds(&config), [80, 95]);
        config.activities.claude_threshold.at = Some(vec![50]);
        assert_eq!(thresholds(&config), [50]);
    }

    #[test]
    fn says_how_long_until_a_reset() {
        let now = DateTime::parse_from_rfc3339("2026-11-26T19:50:30Z")
            .unwrap()
            .with_timezone(&Utc);
        let at = |text| until(Some(text), now);
        assert_eq!(at("2026-11-26T22:00:00+00:00").as_deref(), Some("2 h 10 m"));
        assert_eq!(at("2026-11-30T00:00:00Z").as_deref(), Some("3 d 4 h"));
        assert_eq!(at("2026-11-26T19:51:00Z").as_deref(), Some("1 m"));
        assert_eq!(at("2026-11-26T19:00:00Z").as_deref(), Some("0 m"));
        assert_eq!(until(None, now), None);
    }

    #[test]
    fn a_passed_reset_starts_the_limit_over() {
        let now = DateTime::parse_from_rfc3339("2026-11-26T19:50:30Z")
            .unwrap()
            .timestamp() as u64;
        let limit = |percent, at: Option<&str>| Limit {
            percent,
            resets_at: at.map(str::to_owned),
        };
        let record = Record {
            five_hour: limit(31.0, Some("2026-11-26T19:50:00Z")),
            seven_day: limit(26.0, Some("2026-12-01T18:00:00Z")),
            models: vec![Model {
                name: "Opus".to_owned(),
                limit: limit(12.0, Some("2026-11-26T19:00:00+00:00")),
            }],
        }
        .as_of(now);
        assert_eq!(record.five_hour, Limit::default());
        assert_eq!(record.seven_day.percent, 26.0);
        assert_eq!(record.models[0].limit, Limit::default());
        // No reset time, or one that cannot be read, leaves it be.
        let kept = Record {
            five_hour: limit(5.0, None),
            seven_day: limit(6.0, Some("soon")),
            models: Vec::new(),
        };
        assert_eq!(kept.clone().as_of(now), kept);
    }

    const NOON: &str = "2026-11-26T12:00:00Z";

    fn noon() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(NOON)
            .unwrap()
            .with_timezone(&Utc)
    }

    /// A limit `percent` used that starts over `minutes` after noon.
    fn resets_in(percent: f32, minutes: i64) -> Limit {
        let at = noon() + chrono::Duration::minutes(minutes);
        Limit {
            percent,
            resets_at: Some(at.to_rfc3339()),
        }
    }

    fn minutes(limit: &Limit, length: Duration) -> Option<u64> {
        runs_out(limit, length, noon()).map(|left| left.as_secs() / 60)
    }

    #[test]
    fn forecasts_from_the_pace_so_far() {
        // Half used two hours into five: the other half takes two hours more.
        assert_eq!(minutes(&resets_in(50.0, 180), FIVE_HOURS), Some(120));
        // Three quarters used three days into seven: one more day.
        assert_eq!(minutes(&resets_in(75.0, 4 * 1440), SEVEN_DAYS), Some(1440));
        assert_eq!(
            forecast(&resets_in(50.0, 180), "5 h", false, noon()).as_deref(),
            Some("Runs out in 2 h 0 m")
        );
        assert_eq!(
            forecast(&resets_in(75.0, 4 * 1440), "Opus", false, noon()).as_deref(),
            Some("Runs out in 1 d 0 h")
        );
        // 80 % in 2.5 days: another 15 hours, so without minutes.
        assert_eq!(
            forecast(&resets_in(80.0, 9 * 720), "Opus", false, noon()).as_deref(),
            Some("Runs out in 15 h")
        );
    }

    #[test]
    fn says_nothing_without_grounds() {
        let none = |limit: Limit| assert_eq!(minutes(&limit, FIVE_HOURS), None, "{limit:?}");
        // No reset time, one that cannot be read, or one that has passed.
        none(Limit {
            percent: 50.0,
            resets_at: None,
        });
        none(Limit {
            percent: 50.0,
            resets_at: Some("soon".to_owned()),
        });
        none(resets_in(50.0, -1));
        // 14 of 300 minutes gone, and a reset further off than the window.
        none(resets_in(50.0, 286));
        none(resets_in(50.0, 301));
        // Hardly used, and used up.
        none(resets_in(1.0, 180));
        none(resets_in(100.0, 180));
        // It lasts until the reset, also when only just.
        none(resets_in(20.0, 180));
        none(resets_in(40.0, 180));
        // Old figures give no forecast.
        assert_eq!(forecast(&resets_in(50.0, 180), "5 h", true, noon()), None);
    }
}
