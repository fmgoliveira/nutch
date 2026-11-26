//! GPU use and dedicated memory from the PDH counters Task Manager reads, the
//! adapters' names from DXGI, and the NVIDIA temperature and memory size from
//! NVML. Everything is opened only while the System view is on screen.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::time::Duration;

use nutch_core::gpu::{Luid, Sample, luid_of, rank, utilization};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::{PCWSTR, w};

use crate::poll::{Poller, Source};

/// The wait before the first figures: a rate needs two readings.
const FIRST: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct GpuProvider(Poller);

impl Provider for GpuProvider {
    fn id(&self) -> &'static str {
        "gpu"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let interval = Duration::from_millis(cfg.widgets.stats.gpu_interval.as_millis().max(500));
        self.0.start("gpu", move || {
            Ok(Sampler {
                tx,
                interval,
                open: None,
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

struct Adapter {
    luid: Luid,
    name: String,
    vendor: u32,
    /// Dedicated memory, and the system memory it may share.
    dedicated: u64,
    shared: u64,
}

/// The hardware adapters, Intel first.
fn adapters() -> windows::core::Result<Vec<Adapter>> {
    let mut found = Vec::new();
    // A virtual display driver makes DXGI list the card it renders on a second
    // time; one entry per card is enough.
    let mut seen = HashSet::new();
    // SAFETY: plain COM calls.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for index in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(index) else {
                break;
            };
            let description = adapter.GetDesc1()?;
            let card = (
                description.VendorId,
                description.DeviceId,
                description.SubSysId,
                description.Revision,
            );
            if description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || !seen.insert(card) {
                continue;
            }
            let name = String::from_utf16_lossy(&description.Description);
            found.push(Adapter {
                luid: Luid {
                    high: description.AdapterLuid.HighPart as u32,
                    low: description.AdapterLuid.LowPart,
                },
                name: name.trim_end_matches('\0').to_owned(),
                vendor: description.VendorId,
                dedicated: description.DedicatedVideoMemory as u64,
                shared: description.SharedSystemMemory as u64,
            });
        }
    }
    found.sort_by_key(|adapter| rank(adapter.vendor));
    Ok(found)
}

/// An open PDH query with its two wildcard counters.
struct Query {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    shared: PDH_HCOUNTER,
}

impl Query {
    fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: valid out pointer.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let add = |path: PCWSTR| {
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: the query is open and the path is static.
            let status = unsafe { PdhAddEnglishCounterW(query, path, 0, &mut counter) };
            (status == 0).then_some(counter)
        };
        let counters = (
            add(w!("\\GPU Engine(*)\\Utilization Percentage")),
            add(w!("\\GPU Adapter Memory(*)\\Dedicated Usage")),
            add(w!("\\GPU Adapter Memory(*)\\Shared Usage")),
        );
        match counters {
            (Some(engines), Some(memory), Some(shared)) => Some(Query {
                query,
                engines,
                memory,
                shared,
            }),
            _ => {
                // SAFETY: closes the query just opened.
                unsafe { PdhCloseQuery(query) };
                None
            }
        }
    }

    fn collect(&self) -> bool {
        // SAFETY: the query is open.
        unsafe { PdhCollectQueryData(self.query) == 0 }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: closes the query this value owns.
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Every instance of a wildcard counter with its value.
fn read(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let (mut size, mut count) = (0u32, 0u32);
    // SAFETY: a size query with no buffer.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None)
    };
    if status != PDH_MORE_DATA || size == 0 {
        return Vec::new();
    }
    // Items and then their names share one buffer, aligned for the items.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    // SAFETY: the buffer is `size` bytes, as asked for.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items))
    };
    if status != 0 {
        return Vec::new();
    }
    // SAFETY: the call wrote `count` items, whose names point into the buffer,
    // which outlives this block.
    unsafe {
        std::slice::from_raw_parts(items, count as usize)
            .iter()
            .filter(|item| item.FmtValue.CStatus <= 1)
            .filter_map(|item| {
                let name = item.szName.to_string().ok()?;
                Some((name, item.FmtValue.Anonymous.doubleValue))
            })
            .collect()
    }
}

/// What only the vendor's library knows.
#[derive(Default)]
struct Vendored {
    temperature: Option<u32>,
    total: Option<u64>,
    power: Option<f32>,
    fan: Option<u32>,
}

#[cfg(feature = "nvml")]
mod nvidia {
    use nvml_wrapper::Nvml;
    use nvml_wrapper::enum_wrappers::device::TemperatureSensor;

    pub struct Vendor(Nvml);

    impl Vendor {
        /// `None` without an NVIDIA driver.
        pub fn load() -> Option<Self> {
            Nvml::init()
                .inspect_err(|err| log::info!("no NVML: {err}"))
                .ok()
                .map(Vendor)
        }

        /// The `index`th NVIDIA adapter, or the one called `name`.
        pub fn read(&self, index: u32, name: &str) -> super::Vendored {
            let count = self.0.device_count().unwrap_or(0);
            let named = (0..count).find(|&i| {
                self.0
                    .device_by_index(i)
                    .and_then(|device| device.name())
                    .is_ok_and(|found| found == name)
            });
            let Ok(device) = self.0.device_by_index(named.unwrap_or(index)) else {
                return super::Vendored::default();
            };
            super::Vendored {
                temperature: device.temperature(TemperatureSensor::Gpu).ok(),
                total: device.memory_info().ok().map(|memory| memory.total),
                power: device.power_usage().ok().map(|mw| mw as f32 / 1000.0),
                fan: device.fan_speed(0).ok(),
            }
        }
    }
}

#[cfg(not(feature = "nvml"))]
mod nvidia {
    pub struct Vendor;

    impl Vendor {
        pub fn load() -> Option<Self> {
            None
        }

        pub fn read(&self, _index: u32, _name: &str) -> super::Vendored {
            super::Vendored::default()
        }
    }
}

struct Open {
    adapters: Vec<Adapter>,
    query: Query,
    nvidia: Option<nvidia::Vendor>,
    /// The first reading of the query was taken.
    primed: bool,
}

impl Open {
    fn new() -> Option<Self> {
        let adapters = adapters()
            .inspect_err(|err| log::warn!("no GPU list: {err}"))
            .ok()?;
        let query = Query::open()?;
        let has_nvidia = adapters.iter().any(|adapter| rank(adapter.vendor) == 1);
        let nvidia = has_nvidia.then(nvidia::Vendor::load).flatten();
        Some(Open {
            adapters,
            query,
            nvidia,
            primed: false,
        })
    }

    fn samples(&self) -> Vec<Sample> {
        let engines = read(self.query.engines);
        let busy = utilization(engines.iter().map(|(name, value)| (name.as_str(), *value)));
        let mut used: HashMap<Luid, u64> = HashMap::new();
        for (name, value) in read(self.query.memory) {
            if let Some(luid) = luid_of(&name) {
                *used.entry(luid).or_default() += value.max(0.0) as u64;
            }
        }
        let mut shared: HashMap<Luid, u64> = HashMap::new();
        for (name, value) in read(self.query.shared) {
            if let Some(luid) = luid_of(&name) {
                *shared.entry(luid).or_default() += value.max(0.0) as u64;
            }
        }
        let mut nvidia_index = 0;
        self.adapters
            .iter()
            .map(|adapter| {
                let mut vendor = Vendored::default();
                if rank(adapter.vendor) == 1 {
                    if let Some(nvml) = &self.nvidia {
                        vendor = nvml.read(nvidia_index, &adapter.name);
                    }
                    nvidia_index += 1;
                }
                Sample {
                    luid: adapter.luid,
                    name: adapter.name.clone(),
                    percent: busy.get(&adapter.luid).copied().unwrap_or(0.0),
                    used: used.get(&adapter.luid).copied().unwrap_or(0),
                    total: vendor
                        .total
                        .or_else(|| (adapter.dedicated > 0).then_some(adapter.dedicated)),
                    temperature: vendor.temperature,
                    shared: shared.get(&adapter.luid).copied().unwrap_or(0),
                    shared_total: adapter.shared,
                    power: vendor.power,
                    fan: vendor.fan,
                }
            })
            .collect()
    }
}

struct Sampler {
    tx: Sender<Msg>,
    interval: Duration,
    open: Option<Open>,
}

impl Source for Sampler {
    fn sample(&mut self) -> Option<Duration> {
        if self.open.is_none() {
            self.open = Open::new();
        }
        let Some(open) = &mut self.open else {
            return Some(self.interval);
        };
        if !open.query.collect() {
            return Some(self.interval);
        }
        if !open.primed {
            open.primed = true;
            return Some(FIRST);
        }
        self.tx.send(Msg::Gpu(open.samples())).ok()?;
        Some(self.interval)
    }

    fn rest(&mut self) {
        self.open = None;
    }
}
