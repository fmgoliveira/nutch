//! The forecast from Open-Meteo for the place of the config, or for where
//! Windows says the machine is (D15, D25).
//!
//! One position request per refresh at most, never a subscription, and no IP
//! lookup. Both the position and the last answer are cached, so a restart or a
//! saved config asks nothing it asked less than an interval ago.

use std::sync::mpsc::Sender;
use std::time::Duration;

use nutch_core::config::{Location, Units};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::weather::{
    RENAME_KM, Weather, distance_km, forecast_url, parse, place_name, reverse_url,
};
use serde::{Deserialize, Serialize};
use windows::Devices::Geolocation::{Geolocator, PositionAccuracy};
use windows::Foundation::TimeSpan;
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::PWSTR;

use crate::http;
use crate::poll::{Poller, Source};

const LOCATION_CACHE: &str = "location.json";
const FORECAST_CACHE: &str = "weather.json";
/// Positions are never asked for more often than this, whatever the interval.
const LOCATE_EVERY: u64 = 600;
/// The wait after a failed request, such as before the network is back.
const RETRY: Duration = Duration::from_secs(60);
/// Shown while the position has no name.
const UNNAMED: &str = "Current location";

#[derive(Default)]
pub struct WeatherProvider(Poller);

impl Provider for WeatherProvider {
    fn id(&self) -> &'static str {
        "weather"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let weather = &cfg.widgets.weather;
        let (units, location) = (weather.units, weather.location.clone());
        let interval = Duration::from_millis(weather.interval.as_millis().max(60_000));
        self.0.start("weather", move || {
            // SAFETY: once on this thread, which only uses the multithreaded
            // apartment.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
            Ok(Poll {
                tx,
                units,
                location,
                interval,
                shown: false,
            })
        })
    }

    fn set_demand(&mut self, demand: Demand) {
        self.0.demand(demand);
    }

    fn stop(&mut self) {
        self.0.stop();
    }
}

/// The last position found and its name.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Position {
    lat: f64,
    lon: f64,
    name: Option<String>,
    /// Where the name was looked up for.
    named_at: Option<(f64, f64)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Located {
    position: Option<Position>,
    /// When a position was last asked for, found or not.
    asked_at: u64,
}

#[derive(Serialize, Deserialize)]
struct Forecast {
    url: String,
    place: String,
    fetched_at: u64,
    body: String,
}

/// Where Windows says the machine is, city level.
fn locate() -> windows::core::Result<(f64, f64)> {
    let locator = Geolocator::new()?;
    // A coarse position even with precise location off, as Windows widgets do.
    locator.AllowFallbackToConsentlessPositions()?;
    locator.SetDesiredAccuracy(PositionAccuracy::Default)?;
    let seconds = |s: i64| TimeSpan {
        Duration: s * 10_000_000,
    };
    let position = locator
        .GetGeopositionAsyncWithAgeAndTimeout(seconds(LOCATE_EVERY as i64), seconds(10))?
        .join()?
        .Coordinate()?
        .Point()?
        .Position()?;
    Ok((position.Latitude, position.Longitude))
}

/// The system's display language, such as `pt-PT`.
fn language() -> String {
    let mut count = 0;
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer and its length are passed together.
    let read = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    };
    let first = buffer.split(|&c| c == 0).next().unwrap_or_default();
    if read.is_err() || first.is_empty() {
        return "en".to_owned();
    }
    String::from_utf16_lossy(first)
}

/// Why there is no position.
enum Unlocated {
    /// Windows refuses location to Nutch.
    Denied,
    Unknown,
}

/// The current position, from Windows or the cache, with its name.
fn current_position() -> std::result::Result<Position, Unlocated> {
    let mut cache: Located = http::read_cache(LOCATION_CACHE).unwrap_or_default();
    let now = http::unix_now();
    if now.saturating_sub(cache.asked_at) < LOCATE_EVERY
        && let Some(position) = cache.position
    {
        return Ok(position);
    }
    let mut denied = false;
    cache.asked_at = now;
    match locate() {
        Ok((lat, lon)) => {
            let before = cache.position.take().unwrap_or_default();
            let mut position = Position { lat, lon, ..before };
            let moved = position
                .named_at
                .is_none_or(|at| distance_km(at, (lat, lon)) > RENAME_KM);
            if moved || position.name.is_none() {
                match http::get(&reverse_url(lat, lon, &language()), &[]) {
                    Ok(body) => {
                        if let Some(name) = place_name(&body) {
                            position.name = Some(name);
                            position.named_at = Some((lat, lon));
                        }
                    }
                    // The last name stays.
                    Err(err) => log::debug!("no place name: {err}"),
                }
            }
            cache.position = Some(position);
        }
        Err(err) => {
            denied = err.code() == E_ACCESSDENIED;
            log::info!("no position: {err}");
        }
    }
    http::write_cache(LOCATION_CACHE, &cache);
    match cache.position {
        Some(position) => Ok(position),
        None if denied => Err(Unlocated::Denied),
        None => Err(Unlocated::Unknown),
    }
}

struct Poll {
    tx: Sender<Msg>,
    units: Units,
    location: Location,
    interval: Duration,
    /// Something was sent to the island.
    shown: bool,
}

impl Poll {
    fn send(&mut self, weather: Weather) -> Option<()> {
        self.shown = true;
        self.tx.send(Msg::Weather(weather)).ok()
    }

    /// Sends what a cached or fresh answer says.
    fn show(&mut self, forecast: &Forecast) -> Option<bool> {
        match parse(&forecast.body, &forecast.place, None) {
            Some(report) => {
                self.send(Weather::Ready(report))?;
                Some(true)
            }
            None => Some(false),
        }
    }
}

impl Source for Poll {
    fn sample(&mut self) -> Option<Duration> {
        let (lat, lon, place) = match &self.location {
            Location::Place(place) => (place.lat, place.lon, place.name.clone()),
            Location::Auto(_) => {
                let position = match current_position() {
                    Ok(position) => position,
                    Err(why) => {
                        self.send(match why {
                            Unlocated::Denied => Weather::LocationDenied,
                            Unlocated::Unknown => Weather::Unlocated,
                        })?;
                        return Some(self.interval);
                    }
                };
                let name = position.name.unwrap_or_else(|| UNNAMED.to_owned());
                (position.lat, position.lon, name)
            }
        };
        let url = forecast_url(lat, lon, self.units);
        let cached: Option<Forecast> = http::read_cache(FORECAST_CACHE);
        // The name may have been found or changed since.
        let cached = cached
            .filter(|forecast| forecast.url == url)
            .map(|forecast| Forecast {
                place: place.clone(),
                ..forecast
            });
        let now = http::unix_now();
        if let Some(forecast) = &cached {
            let age = Duration::from_secs(now.saturating_sub(forecast.fetched_at));
            if age < self.interval && self.show(forecast)? {
                return Some(self.interval - age);
            }
            // Better than nothing while the new one is on its way.
            if !self.shown {
                self.show(forecast)?;
            }
        }
        let fresh = http::get(&url, &[]).map(|body| Forecast {
            url,
            place,
            fetched_at: now,
            body,
        });
        match fresh {
            Ok(forecast) => {
                if !self.show(&forecast)? {
                    log::warn!("weather: an answer that cannot be read");
                    return Some(self.interval);
                }
                http::write_cache(FORECAST_CACHE, &forecast);
                Some(self.interval)
            }
            Err(err) => {
                log::info!("weather: {err}");
                Some(RETRY.min(self.interval))
            }
        }
    }
}
