//! The System view's numbers: sample histories and the thresholds that color
//! them. Pure.

use std::collections::VecDeque;

use crate::tokens::Thresholds;

/// The last samples of one measure, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    values: VecDeque<f32>,
    /// How many samples were ever pushed, so that a redraw can tell two equal
    /// windows apart.
    pushed: u64,
}

impl History {
    /// Appends a sample and keeps at most `length` of them.
    pub fn push(&mut self, value: f32, length: usize) {
        self.values.push_back(value);
        while self.values.len() > length.max(2) {
            self.values.pop_front();
        }
        self.pushed += 1;
    }

    pub fn values(&self) -> impl ExactSizeIterator<Item = f32> + '_ {
        self.values.iter().copied()
    }

    pub fn last(&self) -> Option<f32> {
        self.values.back().copied()
    }

    pub fn pushed(&self) -> u64 {
        self.pushed
    }

    pub fn max(&self) -> f32 {
        self.values.iter().copied().fold(0.0, f32::max)
    }
}

/// Points of a sparkline in a box of `width` by `height`: one step per sample
/// of a window of `length`, the newest at the right edge, `top` at the top.
pub fn spark_points(
    history: &History,
    length: usize,
    top: f32,
    width: f32,
    height: f32,
) -> Vec<(f32, f32)> {
    let step = width / (length.max(2) - 1) as f32;
    let count = history.values().len();
    history
        .values()
        .enumerate()
        .map(|(index, value)| {
            let x = width - (count - 1 - index) as f32 * step;
            let y = height - (value / top.max(f32::EPSILON)).clamp(0.0, 1.0) * height;
            (x, y)
        })
        .collect()
}

/// How alarming a percentage is (`color.thresholds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Normal,
    Warn,
    Critical,
}

pub fn level(percent: f32, thresholds: &Thresholds) -> Level {
    if percent >= f32::from(thresholds.high) {
        Level::Critical
    } else if percent >= f32::from(thresholds.medium) {
        Level::Warn
    } else {
        Level::Normal
    }
}

/// Physical memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
    /// The system file cache.
    pub cached: u64,
    /// Page file in use.
    pub swap_used: u64,
}

impl Memory {
    pub fn percent(self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.used as f64 / self.total as f64 * 100.0) as f32
        }
    }
}

/// Busy share from two readings of the idle, kernel and user times, where the
/// kernel time includes the idle time.
pub fn cpu_percent(before: (u64, u64, u64), now: (u64, u64, u64)) -> Option<f32> {
    let idle = now.0.checked_sub(before.0)?;
    let total = now.1.checked_sub(before.1)? + now.2.checked_sub(before.2)?;
    (total > 0).then(|| (total.saturating_sub(idle) as f64 / total as f64 * 100.0) as f32)
}

/// What the processor is, beside how busy it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Processor {
    pub cores: u32,
    pub threads: u32,
    /// The rated clock in MHz.
    pub base_mhz: u32,
}

/// Network speeds in bytes a second, and the bytes the adapters have counted
/// since they started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    pub down: u64,
    pub up: u64,
    pub received: u64,
    pub sent: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub cpu: History,
    /// `None` until first read.
    pub processor: Option<Processor>,
    pub upload: History,
    /// `None` until first read.
    pub memory: Option<Memory>,
    pub ram: History,
    pub gpus: Vec<crate::gpu::Gpu>,
    /// `None` until first read.
    pub traffic: Option<Traffic>,
    pub download: History,
    pub volumes: Vec<Volume>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// Such as `C`.
    pub letter: String,
    pub used: u64,
    pub total: u64,
}

impl Stats {
    /// Replaces the adapters, each keeping its history.
    pub fn set_gpus(&mut self, samples: Vec<crate::gpu::Sample>, length: usize) {
        let before = std::mem::take(&mut self.gpus);
        self.gpus = samples
            .into_iter()
            .map(|sample| {
                let mut history = before
                    .iter()
                    .find(|gpu| gpu.sample.luid == sample.luid)
                    .map(|gpu| gpu.history.clone())
                    .unwrap_or_default();
                history.push(sample.percent, length);
                let mut temperature = before
                    .iter()
                    .find(|gpu| gpu.sample.luid == sample.luid)
                    .map(|gpu| gpu.temperature.clone())
                    .unwrap_or_default();
                if let Some(degrees) = sample.temperature {
                    temperature.push(degrees as f32, length);
                }
                crate::gpu::Gpu {
                    sample,
                    history,
                    temperature,
                }
            })
            .collect();
    }
}

/// `3.4 GB`, `512 MB` or `4 KB`, in binary units.
pub fn bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = count as f64;
    let mut unit = 0;
    while value >= 1023.5 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 99.95 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `2.1 GB`, in binary units as Task Manager counts them; `/` joins a total.
pub fn gigabytes(used: u64, total: Option<u64>) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    let figure = |bytes: u64| {
        let value = bytes as f64 / GB;
        if value < 10.0 {
            format!("{value:.1}")
        } else {
            format!("{value:.0}")
        }
    };
    match total {
        // Cards are sold in whole gigabytes.
        Some(total) => format!("{}/{:.0} GB", figure(used), total as f64 / GB),
        None => format!("{} GB", figure(used)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens;

    #[test]
    fn keeps_the_newest_samples() {
        let mut history = History::default();
        for value in 0..5 {
            history.push(value as f32, 3);
        }
        assert_eq!(history.values().collect::<Vec<_>>(), [2.0, 3.0, 4.0]);
        assert_eq!(history.last(), Some(4.0));
        assert_eq!(history.pushed(), 5);
        assert_eq!(history.max(), 4.0);
    }

    #[test]
    fn the_newest_point_is_at_the_right() {
        let mut history = History::default();
        history.push(0.0, 3);
        history.push(100.0, 3);
        assert_eq!(
            spark_points(&history, 3, 100.0, 10.0, 20.0),
            [(5.0, 20.0), (10.0, 0.0)]
        );
    }

    #[test]
    fn colors_from_the_medium_threshold_on() {
        let t = &tokens::get().color.thresholds;
        assert_eq!(level(49.0, t), Level::Normal);
        assert_eq!(level(50.0, t), Level::Warn);
        assert_eq!(level(90.0, t), Level::Critical);
    }

    #[test]
    fn byte_counts_pick_their_unit() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(4096), "4.0 KB");
        assert_eq!(bytes(300 << 20), "300 MB");
        assert_eq!(bytes(3 << 29), "1.5 GB");
    }

    #[test]
    fn memory_reads_in_binary_units() {
        assert_eq!(gigabytes(3 << 29, Some(8 << 30)), "1.5/8 GB");
        assert_eq!(gigabytes(12 << 30, None), "12 GB");
    }

    #[test]
    fn cpu_share_of_the_time_that_passed() {
        assert_eq!(cpu_percent((0, 0, 0), (50, 70, 30)), Some(50.0));
        assert_eq!(cpu_percent((5, 10, 10), (5, 10, 10)), None);
    }
}
