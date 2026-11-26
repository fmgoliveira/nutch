//! Used and total space of the configured volumes, every minute while the
//! System view is on screen.

use std::sync::mpsc::Sender;
use std::time::Duration;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::stats::Volume;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::core::HSTRING;

use crate::poll::{Poller, Source};

const EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct DiskProvider(Poller);

impl Provider for DiskProvider {
    fn id(&self) -> &'static str {
        "disk"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let letters = cfg.widgets.stats.disk_volumes.clone();
        self.0.start("disk", move || Ok(Sampler { tx, letters }))
    }

    fn set_demand(&mut self, demand: Demand) {
        self.0.demand(demand);
    }

    fn stop(&mut self) {
        self.0.stop();
    }
}

/// `None` for a drive that is not there.
fn volume(letter: &str) -> Option<Volume> {
    let letter = letter.trim_end_matches([':', '\\']);
    let root = HSTRING::from(format!("{letter}:\\"));
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: valid string and out pointers.
    unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }.ok()?;
    (total > 0).then(|| Volume {
        letter: letter.to_ascii_uppercase(),
        used: total.saturating_sub(free),
        total,
    })
}

struct Sampler {
    tx: Sender<Msg>,
    letters: Vec<String>,
}

impl Source for Sampler {
    fn sample(&mut self) -> Option<Duration> {
        let volumes = self.letters.iter().filter_map(|l| volume(l)).collect();
        self.tx.send(Msg::Disks(volumes)).ok()?;
        Some(EVERY)
    }
}
