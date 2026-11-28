//! GPU figures: what the PDH counter instances mean and how they add up. Pure.

use std::collections::HashMap;

use crate::stats::History;

/// A DXGI adapter's locally unique id, as PDH writes it in instance names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Luid {
    pub high: u32,
    pub low: u32,
}

/// One adapter now.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub luid: Luid,
    pub name: String,
    /// Busiest engine type, 0 to 100.
    pub percent: f32,
    /// Dedicated memory in use, in bytes.
    pub used: u64,
    /// All of it, where the vendor says.
    pub total: Option<u64>,
    /// Degrees Celsius.
    pub temperature: Option<u32>,
    /// Shared system memory in use.
    pub shared: u64,
    /// All the adapter may share.
    pub shared_total: u64,
    /// Watts, where the vendor says.
    pub power: Option<f32>,
    /// Percent of full speed.
    pub fan: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Gpu {
    pub sample: Sample,
    pub history: History,
    pub temperature: History,
}

/// The adapter of an instance such as
/// `pid_4_luid_0x00000000_0x0000D1B3_phys_0_eng_0_engtype_3D`.
pub fn luid_of(instance: &str) -> Option<Luid> {
    let rest = &instance[instance.find("luid_")? + 5..];
    let mut parts = rest.split('_');
    let mut half = || u32::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok();
    let high = half()?;
    let low = half()?;
    Some(Luid { high, low })
}

/// The engine type of an engine instance, such as `3D` or `VideoDecode`.
pub fn engine_type(instance: &str) -> Option<&str> {
    instance
        .split_once("engtype_")
        .map(|(_, engine)| engine)
        .filter(|engine| !engine.is_empty())
}

/// Per adapter: each engine type adds up over every process and engine, and the
/// adapter is as busy as its busiest type, as Task Manager and YASB count it.
pub fn utilization<'a>(counters: impl IntoIterator<Item = (&'a str, f64)>) -> HashMap<Luid, f32> {
    let mut by_type: HashMap<(Luid, &str), f64> = HashMap::new();
    for (instance, value) in counters {
        if let (Some(luid), Some(engine)) = (luid_of(instance), engine_type(instance)) {
            *by_type.entry((luid, engine)).or_default() += value.max(0.0);
        }
    }
    let mut busiest: HashMap<Luid, f32> = HashMap::new();
    for ((luid, _), value) in by_type {
        let value = value.min(100.0) as f32;
        let slot = busiest.entry(luid).or_default();
        *slot = slot.max(value);
    }
    busiest
}

/// Where an adapter goes: the Intel one first, then NVIDIA (D21), then the
/// rest.
pub fn rank(vendor: u32) -> u8 {
    match vendor {
        0x8086 => 0,
        0x10DE => 1,
        _ => 2,
    }
}

/// Degrees Celsius from the kernel's adapter reading
/// (`D3DKMT_ADAPTER_PERFDATA::Temperature`, tenths of a degree). Zero means the
/// driver does not report it.
pub fn celsius(deci: u32) -> Option<u32> {
    (deci > 0).then(|| (deci + 5) / 10)
}

/// Fan speed as a percent of its top speed, when both are known.
pub fn fan_percent(rpm: u32, max_rpm: u32) -> Option<u32> {
    (rpm > 0 && max_rpm > 0).then(|| (rpm.min(max_rpm) * 100 + max_rpm / 2) / max_rpm)
}

/// Power draw as a percent of the adapter's limit, from tenths of a percent.
/// Zero means the driver does not report it.
pub fn power_percent(tenths: u32) -> Option<f32> {
    (tenths > 0).then(|| tenths as f32 / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "pid_10_luid_0x00000000_0x0000D1B3_phys_0_eng_0_engtype_3D";
    const B: &str = "pid_20_luid_0x00000000_0x0000D1B3_phys_0_eng_0_engtype_3D";
    const C: &str = "pid_10_luid_0x00000000_0x0000D1B3_phys_0_eng_3_engtype_VideoDecode";

    #[test]
    fn reads_instance_names() {
        let luid = Luid {
            high: 0,
            low: 0xD1B3,
        };
        assert_eq!(luid_of(A), Some(luid));
        assert_eq!(luid_of("luid_0x00000000_0x0000D1B3_phys_0"), Some(luid));
        assert_eq!(engine_type(C), Some("VideoDecode"));
        assert_eq!(luid_of("_Total"), None);
    }

    #[test]
    fn the_busiest_engine_type_counts() {
        let busy = utilization([(A, 10.0), (B, 15.0), (C, 20.0)]);
        assert_eq!(busy.values().copied().collect::<Vec<_>>(), [25.0]);
        let busy = utilization([(A, 80.0), (B, 40.0)]);
        assert_eq!(busy.values().copied().collect::<Vec<_>>(), [100.0]);
    }

    #[test]
    fn kernel_readings() {
        assert_eq!(celsius(0), None);
        assert_eq!(celsius(550), Some(55));
        assert_eq!(celsius(554), Some(55));
        assert_eq!(celsius(555), Some(56));
        assert_eq!(fan_percent(0, 3000), None);
        assert_eq!(fan_percent(1200, 0), None);
        assert_eq!(fan_percent(1500, 3000), Some(50));
        assert_eq!(fan_percent(4000, 3000), Some(100));
        assert_eq!(power_percent(0), None);
        assert_eq!(power_percent(634), Some(63.4));
    }
}
