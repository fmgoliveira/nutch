//! What only NVIDIA's library knows: temperature, memory size, power and fan.
//!
//! NVML keeps about 13 MB once loaded and never gives it back, so only the GPU
//! helper process loads it; see `crate::gpu`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One card.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reading {
    pub name: String,
    pub temperature: Option<u32>,
    /// Bytes of memory.
    pub total: Option<u64>,
    pub power: Option<f32>,
    pub fan: Option<u32>,
}

/// The last readings, taken on a thread of their own for as long as the
/// process lives: loading the library takes a while, and what is known without
/// it need not wait.
#[derive(Default)]
pub(crate) struct Cards(Arc<Mutex<Vec<Reading>>>);

impl Cards {
    /// Without an NVIDIA driver there are no readings.
    #[cfg(feature = "nvml")]
    pub fn watch(interval: Duration) -> Self {
        let cards = Cards::default();
        let latest = cards.0.clone();
        std::thread::spawn(move || {
            let Ok(nvml) = nvml_wrapper::Nvml::init() else {
                return;
            };
            loop {
                let now = read(&nvml);
                if let Ok(mut slot) = latest.lock() {
                    *slot = now;
                }
                std::thread::sleep(interval);
            }
        });
        cards
    }

    #[cfg(not(feature = "nvml"))]
    pub fn watch(_interval: Duration) -> Self {
        Cards::default()
    }

    /// The `index`th card, or the one called `name`.
    pub fn read(&self, index: usize, name: &str) -> Option<Reading> {
        let cards = self.0.lock().ok()?;
        cards
            .iter()
            .find(|card| card.name == name)
            .or_else(|| cards.get(index))
            .cloned()
    }
}

#[cfg(feature = "nvml")]
fn read(nvml: &nvml_wrapper::Nvml) -> Vec<Reading> {
    use nvml_wrapper::enum_wrappers::device::TemperatureSensor;

    (0..nvml.device_count().unwrap_or(0))
        .filter_map(|index| nvml.device_by_index(index).ok())
        .map(|device| Reading {
            name: device.name().unwrap_or_default(),
            temperature: device.temperature(TemperatureSensor::Gpu).ok(),
            total: device.memory_info().ok().map(|memory| memory.total),
            power: device.power_usage().ok().map(|mw| mw as f32 / 1000.0),
            fan: device.fan_speed(0).ok(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_card_by_name_before_place() {
        let card = |name: &str| Reading {
            name: name.into(),
            ..Reading::default()
        };
        let cards = Cards(Arc::new(Mutex::new(vec![card("A"), card("B")])));
        assert_eq!(cards.read(0, "B").unwrap().name, "B");
        assert_eq!(cards.read(1, "C").unwrap().name, "B");
        assert_eq!(cards.read(2, "C"), None);
    }
}
