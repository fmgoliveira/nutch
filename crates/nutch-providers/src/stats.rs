//! CPU and memory use, from `GetSystemTimes` and `GlobalMemoryStatusEx`. At
//! the configured intervals while something shows them, else every 5 s so
//! that the sparklines are full when the System view opens.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::stats::{Memory, Processor, cpu_percent};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Power::{
    CallNtPowerInformation, PROCESSOR_POWER_INFORMATION, ProcessorInformation,
};
use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationProcessorCore,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetSystemTimes,
};

use crate::poll::{Poller, Source};

/// The wait before the first CPU figure, which needs two readings.
const FIRST: Duration = Duration::from_millis(500);
/// Between readings nobody sees (`docs/ARCHITECTURE.md#data-sources`).
const SLOW: Duration = Duration::from_secs(5);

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
                slow: false,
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
    slow: bool,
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
    let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
    let mut performance = PERFORMANCE_INFORMATION {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the structure and its size.
    let cached = unsafe { K32GetPerformanceInfo(&mut performance, size) }
        .as_bool()
        .then(|| performance.SystemCache as u64 * performance.PageSize as u64);
    // The commit limit and what is left of it include physical memory; what
    // is beyond it is the page file's, as `psutil` and YASB count swap.
    let swap = status.ullTotalPageFile.saturating_sub(status.ullTotalPhys);
    let swap_free = status.ullAvailPageFile.saturating_sub(status.ullAvailPhys);
    Some(Memory {
        used: status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        total: status.ullTotalPhys,
        cached: cached.unwrap_or(0),
        swap_used: swap.saturating_sub(swap_free),
    })
}

/// The number of physical cores.
fn cores() -> u32 {
    let mut length = 0u32;
    // SAFETY: a size query; it fails and sets the length.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut length) };
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    let first = buffer
        .as_mut_ptr()
        .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: the buffer holds `length` bytes.
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(first), &mut length) }
        .is_err()
    {
        return 0;
    }
    // One record per core, each saying its own size.
    let bytes = buffer.as_ptr().cast::<u8>();
    let (mut at, mut count) = (0usize, 0);
    while at + 8 <= length as usize {
        // SAFETY: a record starts at `at`; its second field is its size.
        let size = unsafe { bytes.add(at + 4).cast::<u32>().read_unaligned() };
        if size == 0 {
            break;
        }
        at += size as usize;
        count += 1;
    }
    count
}

/// The highest rated clock of the logical processors. The "current" one that
/// comes with it never moves, so it is not shown.
fn base_clock(threads: u32) -> u32 {
    let mut all = vec![PROCESSOR_POWER_INFORMATION::default(); threads as usize];
    // SAFETY: one record per processor, and the size says so.
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(all.as_mut_ptr().cast()),
            size_of_val(all.as_slice()) as u32,
        )
    };
    if status.is_err() {
        return 0;
    }
    all.iter().map(|p| p.MaxMhz).max().unwrap_or(0)
}

fn processor() -> Processor {
    // SAFETY: no pointers.
    let threads = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    Processor {
        cores: cores(),
        threads,
        base_mhz: base_clock(threads),
    }
}

impl Source for Sampler {
    fn sample(&mut self) -> Option<Duration> {
        let now = Instant::now();
        if self.ram_due.is_none_or(|due| due <= now) {
            if let Some(memory) = memory() {
                self.tx.send(Msg::Memory(memory)).ok()?;
            }
            self.ram_due = Some(now + if self.slow { SLOW } else { self.ram });
        }
        if self.cpu_due.is_none_or(|due| due <= now) {
            let reading = times();
            let mut wait = if self.slow { SLOW } else { self.cpu };
            match (self.before, reading) {
                (Some(before), Some(reading)) => {
                    if let Some(percent) = cpu_percent(before, reading) {
                        self.tx.send(Msg::Cpu(percent, processor())).ok()?;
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

    fn background(&mut self, slow: bool) {
        if self.slow == slow {
            return;
        }
        self.slow = slow;
        // The new pace starts now; a CPU figure needs a moment to average.
        self.ram_due = None;
        self.cpu_due = self.before.map(|_| Instant::now() + FIRST);
    }

    fn rest(&mut self) {
        // An average over the time away would be a wrong figure.
        self.before = None;
        self.cpu_due = None;
        self.ram_due = None;
    }
}
