//! What Open-Meteo and Nominatim answer, and what of it the island shows. Pure.

use serde::{Deserialize, Serialize};

use crate::config::Units;

const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";
const REVERSE: &str = "https://nominatim.openstreetmap.org/reverse";
const SEARCH: &str = "https://geocoding-api.open-meteo.com/v1/search";

/// The variables YASB asks for (`open_meteo/api.py`).
const HOURLY: &str = "temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m,\
                      precipitation_probability,rain,snowfall";
const DAILY: &str = "weather_code,temperature_2m_max,temperature_2m_min,\
                     apparent_temperature_max,apparent_temperature_min,precipitation_sum,\
                     precipitation_probability_max,wind_speed_10m_max,\
                     wind_direction_10m_dominant,sunrise,sunset,uv_index_max";
const CURRENT: &str = "temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,\
                       wind_speed_10m,wind_direction_10m,is_day,precipitation,pressure_msl,\
                       cloud_cover";

/// Hours in the row of the tile.
pub const HOURS: usize = 6;
/// A move below this keeps the place's name (D25).
pub const RENAME_KM: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Clear,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
}

/// Of a WMO weather code.
pub fn condition(code: u8) -> Condition {
    match code {
        0 | 1 => Condition::Clear,
        45 | 48 => Condition::Fog,
        51..=57 => Condition::Drizzle,
        61..=67 | 80..=82 => Condition::Rain,
        71..=77 | 85 | 86 => Condition::Snow,
        95..=99 => Condition::Thunder,
        _ => Condition::Cloudy,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hour {
    /// 0 to 23, local to the place.
    pub hour: u8,
    pub temperature: f32,
    pub code: u8,
    pub day: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub place: String,
    pub temperature: f32,
    pub high: f32,
    pub low: f32,
    pub code: u8,
    pub day: bool,
    /// The next hours, at most [`HOURS`].
    pub hours: Vec<Hour>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Weather {
    /// There is no position to ask about: the user has to set one.
    Unlocated,
    /// Windows refuses Nutch the position: the user has to allow location.
    LocationDenied,
    Ready(Report),
}

/// `17°`; never `-0°`.
pub fn degrees(temperature: f32) -> String {
    let rounded = temperature.round();
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{rounded:.0}\u{b0}")
}

pub fn forecast_url(lat: f64, lon: f64, units: Units) -> String {
    let (temperature, wind) = match units {
        Units::Metric => ("celsius", "kmh"),
        Units::Imperial => ("fahrenheit", "mph"),
    };
    format!(
        "{FORECAST}?latitude={lat:.4}&longitude={lon:.4}&hourly={HOURLY}&daily={DAILY}\
         &current={CURRENT}&timezone=auto&forecast_days=2&temperature_unit={temperature}\
         &wind_speed_unit={wind}"
    )
}

pub fn reverse_url(lat: f64, lon: f64, language: &str) -> String {
    let language: String = language
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    format!("{REVERSE}?format=jsonv2&lat={lat:.4}&lon={lon:.4}&zoom=10&accept-language={language}")
}

/// The city of a Nominatim answer, or the nearest thing to one.
pub fn place_name(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let address = value.get("address")?;
    ["city", "town", "village", "municipality"]
        .iter()
        .find_map(|key| address.get(key)?.as_str())
        .map(str::to_owned)
}

/// One result of Open-Meteo's place search, for the settings app.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// Region and country, to tell same names apart.
    pub region: String,
    pub lat: f64,
    pub lon: f64,
}

pub fn search_url(query: &str) -> String {
    let encoded: String = query
        .trim()
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    format!("{SEARCH}?name={encoded}&count=8&language=en&format=json")
}

/// The places of a search answer; `None` if it cannot be read.
pub fn places(body: &str) -> Option<Vec<Found>> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    if !value.is_object() {
        return None;
    }
    // No `results` key means nothing was found.
    let Some(results) = value.get("results") else {
        return Some(Vec::new());
    };
    let found = results
        .as_array()?
        .iter()
        .filter_map(|place| {
            let text = |key: &str| place.get(key).and_then(|v| v.as_str());
            Some(Found {
                name: text("name")?.to_owned(),
                region: [text("admin1"), text("country")]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(", "),
                lat: place.get("latitude")?.as_f64()?,
                lon: place.get("longitude")?.as_f64()?,
            })
        })
        .collect();
    Some(found)
}

/// Great-circle distance.
pub fn distance_km(from: (f64, f64), to: (f64, f64)) -> f64 {
    let (lat1, lon1) = (from.0.to_radians(), from.1.to_radians());
    let (lat2, lon2) = (to.0.to_radians(), to.1.to_radians());
    let half = |a: f64, b: f64| ((b - a) / 2.0).sin().powi(2);
    let h = half(lat1, lat2) + lat1.cos() * lat2.cos() * half(lon1, lon2);
    2.0 * 6371.0 * h.sqrt().min(1.0).asin()
}

#[derive(Deserialize, Serialize)]
struct Answer {
    current: Current,
    hourly: Hourly,
    daily: Daily,
}

#[derive(Deserialize, Serialize)]
struct Current {
    /// `2026-11-26T20:15`, local to the place.
    time: String,
    temperature_2m: f32,
    weather_code: u8,
    is_day: u8,
}

#[derive(Deserialize, Serialize)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f32>>,
    weather_code: Vec<Option<u8>>,
}

#[derive(Deserialize, Serialize)]
struct Daily {
    temperature_2m_max: Vec<Option<f32>>,
    temperature_2m_min: Vec<Option<f32>>,
    sunrise: Vec<String>,
    sunset: Vec<String>,
}

/// Reads a forecast answer. The hours are those after `now`, a local time of
/// the place such as the answer's own, or after the answer's time without it.
pub fn parse(body: &str, place: &str, now: Option<&str>) -> Option<Report> {
    let answer: Answer = serde_json::from_str(body).ok()?;
    let now = now
        .filter(|now| *now > answer.current.time.as_str())
        .unwrap_or(&answer.current.time);
    // Times of one format order as text.
    let daylight = |time: &str| {
        answer
            .daily
            .sunrise
            .iter()
            .zip(&answer.daily.sunset)
            .any(|(rise, set)| time >= rise.as_str() && time < set.as_str())
    };
    let hourly = &answer.hourly;
    let hours = hourly
        .time
        .iter()
        .enumerate()
        .filter(|(_, time)| time.as_str() > now)
        .filter_map(|(index, time)| {
            Some(Hour {
                hour: time.get(11..13)?.parse().ok()?,
                temperature: (*hourly.temperature_2m.get(index)?)?,
                code: (*hourly.weather_code.get(index)?)?,
                day: daylight(time),
            })
        })
        .take(HOURS)
        .collect();
    Some(Report {
        place: place.to_owned(),
        temperature: answer.current.temperature_2m,
        high: (*answer.daily.temperature_2m_max.first()?)?,
        low: (*answer.daily.temperature_2m_min.first()?)?,
        code: answer.current.weather_code,
        day: answer.current.is_day != 0,
        hours,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"{
        "current": {"time": "2026-11-26T20:15", "temperature_2m": 14.4,
                    "weather_code": 61, "is_day": 0},
        "hourly": {"time": ["2026-11-26T20:00", "2026-11-26T21:00", "2026-11-26T22:00"],
                   "temperature_2m": [14.5, 14.0, null], "weather_code": [61, 3, 0]},
        "daily": {"temperature_2m_max": [19.2], "temperature_2m_min": [12.1],
                  "sunrise": ["2026-11-26T07:30"], "sunset": ["2026-11-26T17:18"]}
    }"#;

    #[test]
    fn reads_the_forecast_after_now() {
        let report = parse(BODY, "Lisbon", None).unwrap();
        assert_eq!(report.place, "Lisbon");
        assert_eq!((report.high, report.low), (19.2, 12.1));
        assert!(!report.day);
        assert_eq!(
            report.hours,
            [Hour {
                hour: 21,
                temperature: 14.0,
                code: 3,
                day: false
            }]
        );
        let later = parse(BODY, "Lisbon", Some("2026-11-26T21:30")).unwrap();
        assert!(later.hours.is_empty());
        assert_eq!(parse("{}", "", None), None);
    }

    #[test]
    fn maps_weather_codes() {
        assert_eq!(condition(0), Condition::Clear);
        assert_eq!(condition(3), Condition::Cloudy);
        assert_eq!(condition(81), Condition::Rain);
        assert_eq!(condition(86), Condition::Snow);
        assert_eq!(condition(96), Condition::Thunder);
    }

    #[test]
    fn picks_the_city_or_what_stands_for_it() {
        let body = r#"{"address": {"town": "Almada", "county": "x"}}"#;
        assert_eq!(place_name(body).as_deref(), Some("Almada"));
        assert_eq!(place_name(r#"{"address": {}}"#), None);
    }

    #[test]
    fn searches_places() {
        assert!(search_url(" S\u{e3}o Paulo&x ").contains("name=S%C3%A3o%20Paulo%26x&"));
        let body = r#"{"results": [{"name": "Porto", "country": "Portugal",
                       "latitude": 41.1, "longitude": -8.6}]}"#;
        let found = places(body).unwrap();
        assert_eq!(found[0].name, "Porto");
        assert_eq!(found[0].region, "Portugal");
        assert_eq!(places("{}"), Some(Vec::new()));
        assert_eq!(places("x"), None);
    }

    #[test]
    fn measures_distance() {
        let lisbon = (38.72, -9.14);
        let porto = (41.15, -8.61);
        assert!((distance_km(lisbon, porto) - 274.0).abs() < 5.0);
        assert_eq!(distance_km(lisbon, lisbon), 0.0);
    }

    #[test]
    fn formats_degrees() {
        assert_eq!(degrees(-0.4), "0\u{b0}");
        assert_eq!(degrees(16.5), "17\u{b0}");
    }

    #[test]
    fn builds_the_addresses() {
        let url = forecast_url(38.7, -9.1, Units::Imperial);
        assert!(url.contains("latitude=38.7000&longitude=-9.1000"));
        assert!(url.contains("temperature_unit=fahrenheit"));
        assert!(!url.contains(' '));
        assert!(reverse_url(1.0, 2.0, "pt-PT&x=1").ends_with("accept-language=pt-PTx1"));
    }
}
