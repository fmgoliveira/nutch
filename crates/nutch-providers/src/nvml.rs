//! What only NVIDIA's library knows: temperature, memory size, power and fan.
//!
//! NVML keeps about 13 MB once loaded and never gives it back, so it is not
//! loaded in the island. Nutch starts itself again as a small helper that
//! loads it and prints one line of JSON per reading; the helper runs only
//! while the System view is open.

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::job::Job;

/// The argument that makes Nutch the helper, followed by the interval in
/// milliseconds.
pub const HELPER_ARG: &str = "--nvml-helper";

/// One card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Reading {
    pub name: String,
    pub temperature: Option<u32>,
    /// Bytes of memory.
    pub total: Option<u64>,
    pub power: Option<f32>,
    pub fan: Option<u32>,
}

/// The helper's loop: prints a line per interval until nobody reads, or at
/// once returns without an NVIDIA driver.
#[cfg(feature = "nvml")]
pub fn run_helper(interval: Duration) {
    use std::io::Write;

    use nvml_wrapper::Nvml;
    use nvml_wrapper::enum_wrappers::device::TemperatureSensor;

    let Ok(nvml) = Nvml::init() else {
        return;
    };
    let mut out = std::io::stdout();
    loop {
        let cards: Vec<Reading> = (0..nvml.device_count().unwrap_or(0))
            .filter_map(|index| nvml.device_by_index(index).ok())
            .map(|device| Reading {
                name: device.name().unwrap_or_default(),
                temperature: device.temperature(TemperatureSensor::Gpu).ok(),
                total: device.memory_info().ok().map(|memory| memory.total),
                power: device.power_usage().ok().map(|mw| mw as f32 / 1000.0),
                fan: device.fan_speed(0).ok(),
            })
            .collect();
        let Ok(line) = serde_json::to_string(&cards) else {
            return;
        };
        if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
            return;
        }
        thread::sleep(interval);
    }
}

#[cfg(not(feature = "nvml"))]
pub fn run_helper(_interval: Duration) {}

/// A running helper and its last line. Dropping it ends the process.
pub(crate) struct Helper {
    child: Child,
    latest: Arc<Mutex<Vec<Reading>>>,
    /// Ends the helper even if the island does not get to.
    _job: Job,
}

impl Helper {
    /// `None` if it cannot be started; the tiles then show no temperature.
    pub fn start(interval: Duration) -> Option<Self> {
        let start = || -> std::io::Result<Self> {
            let job = Job::new().map_err(std::io::Error::other)?;
            let mut child = Command::new(std::env::current_exe()?)
                .arg(HELPER_ARG)
                .arg(interval.as_millis().to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()?;
            job.adopt(&child);
            let latest: Arc<Mutex<Vec<Reading>>> = Arc::default();
            if let Some(stdout) = child.stdout.take() {
                let latest = latest.clone();
                thread::Builder::new()
                    .name("nvml".into())
                    .spawn(move || read_lines(BufReader::new(stdout), &latest))?;
            }
            Ok(Helper {
                child,
                latest,
                _job: job,
            })
        };
        start()
            .inspect_err(|err| log::warn!("no NVIDIA helper: {err}"))
            .ok()
    }

    /// The `index`th card, or the one called `name`.
    pub fn read(&self, index: usize, name: &str) -> Option<Reading> {
        let cards = self.latest.lock().ok()?;
        cards
            .iter()
            .find(|card| card.name == name)
            .or_else(|| cards.get(index))
            .cloned()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // It may have exited already.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Keeps the last readable line until the helper ends.
fn read_lines(stdout: impl BufRead, latest: &Mutex<Vec<Reading>>) {
    for line in stdout.lines().map_while(Result::ok) {
        if let Ok(cards) = serde_json::from_str(&line)
            && let Ok(mut slot) = latest.lock()
        {
            *slot = cards;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_line_it_can_read() {
        let latest = Mutex::default();
        let lines = "[{\"name\":\"A\",\"temperature\":50}]\nnoise\n";
        read_lines(lines.as_bytes(), &latest);
        let cards = latest.lock().unwrap();
        assert_eq!(cards[0].temperature, Some(50));
        assert_eq!(cards[0].fan, None);
    }
}
