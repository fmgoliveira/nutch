//! CPU and memory use, from `GetSystemTimes` and `GlobalMemoryStatusEx`.
//! Sampled only while something shows them.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::stats::{Memory, cpu_percent};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::poll::{Poller, Source};

/// The wait before the first CPU figure, which needs two readings.
const FIRST: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct StatsProvider(Poller);

impl Provider for StatsProvider {
    fn id(&self) -> &'static str {
        "stats"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let stats = &cfg.widgets.stats;
        let interval = |ms: u64| Duration::from_millis(ms.max(200));
        let cpu = interval(stats.cpu_interval.as_millis());
        let ram = interval(stats.ram_interval.as_millis());
        self.0.start("stats", move || {
            Ok(Sampler {
                tx,
                cpu,
                ram,
                before: None,
                cpu_due: None,
                ram_due: None,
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

struct Sampler {
    tx: Sender<Msg>,
    cpu: Duration,
    ram: Duration,
    /// The previous idle, kernel and user times.
    before: Option<(u64, u64, u64)>,
    cpu_due: Option<Instant>,
    ram_due: Option<Instant>,
}

fn times() -> Option<(u64, u64, u64)> {
    let (mut idle, mut kernel, mut user) = Default::default();
    // SAFETY: three valid out pointers.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some((ticks(idle), ticks(kernel), ticks(user)))
}

fn memory() -> Option<Memory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure carries its own size.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(Memory {
        used: status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        total: status.ullTotalPhys,
    })
}

impl Source for Sampler {
    fn sample(&mut self) -> Option<Duration> {
        let now = Instant::now();
        if self.ram_due.is_none_or(|due| due <= now) {
            if let Some(memory) = memory() {
                self.tx.send(Msg::Memory(memory)).ok()?;
            }
            self.ram_due = Some(now + self.ram);
        }
        if self.cpu_due.is_none_or(|due| due <= now) {
            let reading = times();
            let mut wait = self.cpu;
            match (self.before, reading) {
                (Some(before), Some(reading)) => {
                    if let Some(percent) = cpu_percent(before, reading) {
                        self.tx.send(Msg::Cpu(percent)).ok()?;
                    }
                }
                _ => wait = FIRST,
            }
            self.before = reading;
            self.cpu_due = Some(now + wait);
        }
        let due = self.cpu_due.into_iter().chain(self.ram_due).min()?;
        Some(due.saturating_duration_since(Instant::now()))
    }

    fn rest(&mut self) {
        // An average over the time away would be a wrong figure.
        self.before = None;
        self.cpu_due = None;
        self.ram_due = None;
    }
}
