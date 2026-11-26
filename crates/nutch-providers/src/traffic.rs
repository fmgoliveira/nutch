//! Network speeds from `GetIfTable2` byte counters over every interface that is
//! up and not the loopback: at the configured interval while the System view is
//! on screen, else every 5 s for its history.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::stats::Traffic;
use nutch_core::traffic::{Counters, speeds};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

use crate::poll::{Poller, Source};

/// Between readings nobody sees.
const SLOW: Duration = Duration::from_secs(5);
/// A speed over less than this is mostly noise.
const SHORTEST: Duration = Duration::from_millis(500);
/// `InterfaceAndOperStatusFlags.FilterInterface`.
const FILTER_INTERFACE: u8 = 0b10;

#[derive(Default)]
pub struct TrafficProvider(Poller);

impl Provider for TrafficProvider {
    fn id(&self) -> &'static str {
        "traffic"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let interval = Duration::from_millis(cfg.widgets.traffic.interval.as_millis().max(500));
        self.0.start("traffic", move || {
            Ok(Sampler {
                tx,
                interval,
                before: None,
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

fn counters() -> Option<Counters> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: the table is allocated by the call and freed below.
    unsafe {
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return None;
        }
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let counters = rows
            .iter()
            .filter(|row| {
                // Filter layers repeat the counters of the adapter under them.
                row.OperStatus == IfOperStatusUp
                    && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                    && row.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE == 0
            })
            .map(|row| (row.InterfaceLuid.Value, (row.InOctets, row.OutOctets)))
            .collect();
        FreeMibTable(table.cast());
        Some(counters)
    }
}

struct Sampler {
    tx: Sender<Msg>,
    interval: Duration,
    before: Option<(Instant, Counters)>,
    slow: bool,
}

impl Source for Sampler {
    fn sample(&mut self) -> Option<Duration> {
        let interval = if self.slow { SLOW } else { self.interval };
        let now = Instant::now();
        if let Some((at, _)) = &self.before
            && now - *at < SHORTEST
        {
            return Some(SHORTEST - (now - *at));
        }
        let Some(reading) = counters() else {
            return Some(self.interval);
        };
        if let Some((at, before)) = &self.before {
            let (down, up) = speeds(before, &reading, now - *at);
            let (received, sent) = reading
                .values()
                .fold((0u64, 0u64), |(r, s), &(received, sent)| {
                    (r.saturating_add(received), s.saturating_add(sent))
                });
            let traffic = Traffic {
                down,
                up,
                received,
                sent,
            };
            self.tx.send(Msg::Traffic(traffic)).ok()?;
        }
        self.before = Some((now, reading));
        Some(interval)
    }

    fn background(&mut self, slow: bool) {
        self.slow = slow;
    }

    fn rest(&mut self) {
        self.before = None;
    }
}
