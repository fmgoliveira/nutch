//! The pure part of monitor brightness: which monitors a slider moves, the
//! scale between a monitor's own range and percent, and what of a queue of
//! requests is still worth doing.

use std::collections::BTreeMap;

/// The lowest and highest value a monitor takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    min: u32,
    max: u32,
}

impl Range {
    /// `None` for a monitor that reports no room to move.
    pub fn new(min: u32, max: u32) -> Option<Self> {
        (max > min).then_some(Self { min, max })
    }

    /// Where a monitor's value lies in its range, 0 to 100.
    pub fn percent(self, value: u32) -> u8 {
        let span = u64::from(self.max - self.min);
        let above = u64::from(value.clamp(self.min, self.max) - self.min);
        ((above * 100 + span / 2) / span) as u8
    }

    /// The monitor's value at `percent` of its range.
    pub fn value(self, percent: u8) -> u32 {
        let span = u64::from(self.max - self.min);
        self.min + ((span * u64::from(percent.min(100)) + 50) / 100) as u32
    }
}

/// What a slider moves.
#[derive(Debug, PartialEq, Eq)]
pub struct Targets {
    /// The internal panel.
    pub panel: bool,
    /// External monitors, by device name.
    pub external: Vec<String>,
}

/// The monitors the slider of the island on `device` moves. `panel` is the
/// internal panel's monitor, `None` while it is not known: it then stands for
/// every monitor that cannot be set itself. With `all`, every slider moves
/// every monitor.
pub fn targets<T>(
    all: bool,
    device: &str,
    panel: Option<&str>,
    external: &BTreeMap<String, T>,
) -> Targets {
    if all {
        return Targets {
            panel: true,
            external: external.keys().cloned().collect(),
        };
    }
    if external.contains_key(device) {
        return Targets {
            panel: false,
            external: vec![device.to_owned()],
        };
    }
    Targets {
        panel: panel.is_none_or(|panel| panel == device),
        external: Vec::new(),
    }
}

/// One thing asked of the brightness thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// The slider of the monitor of this device name is at this percent.
    Set(String, u8),
    /// The sliders came on screen.
    Look,
    /// Monitors were added, removed or changed.
    Displays,
    Stop,
}

/// The requests that waited while the thread was busy, with what newer ones
/// overtook left out.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Batch {
    /// The newest percent asked for, by device name.
    pub sets: BTreeMap<String, u8>,
    pub look: bool,
    pub displays: bool,
    pub stop: bool,
}

impl Batch {
    /// With `all`, any slider speaks for every monitor, so only the last one
    /// counts.
    pub fn add(&mut self, request: Request, all: bool) {
        match request {
            Request::Set(device, percent) => {
                if all {
                    self.sets.clear();
                }
                self.sets.insert(device, percent);
            }
            Request::Look => self.look = true,
            Request::Displays => self.displays = true,
            Request::Stop => self.stop = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitors(names: &[&str]) -> BTreeMap<String, ()> {
        names.iter().map(|name| ((*name).to_owned(), ())).collect()
    }

    fn found(panel: bool, external: &[&str]) -> Targets {
        Targets {
            panel,
            external: external.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    #[test]
    fn a_range_scales_both_ways() {
        let range = Range::new(20, 220).unwrap();
        assert_eq!(range.percent(20), 0);
        assert_eq!(range.percent(120), 50);
        assert_eq!(range.percent(220), 100);
        assert_eq!(range.value(0), 20);
        assert_eq!(range.value(50), 120);
        assert_eq!(range.value(200), 220);
        // A monitor may report a value outside its own range.
        assert_eq!(range.percent(0), 0);
        assert_eq!(range.percent(999), 100);
        // A short range rounds to the nearest step.
        assert_eq!(Range::new(0, 3).unwrap().value(50), 2);
    }

    #[test]
    fn a_range_needs_room() {
        assert_eq!(Range::new(50, 50), None);
        assert_eq!(Range::new(60, 50), None);
    }

    #[test]
    fn each_island_moves_its_own_monitor() {
        let external = monitors(&["two"]);
        let at = |device, panel| targets(false, device, panel, &external);
        assert_eq!(at("two", Some("one")), found(false, &["two"]));
        assert_eq!(at("one", Some("one")), found(true, &[]));
        assert_eq!(at("three", Some("one")), found(false, &[]));
        assert_eq!(at("three", None), found(true, &[]));
    }

    #[test]
    fn all_moves_everything() {
        let external = monitors(&["three", "two"]);
        assert_eq!(
            targets(true, "one", Some("one"), &external),
            found(true, &["three", "two"])
        );
    }

    #[test]
    fn only_the_newest_value_is_kept() {
        let mut batch = Batch::default();
        batch.add(Request::Set("one".into(), 10), false);
        batch.add(Request::Set("two".into(), 20), false);
        batch.add(Request::Set("one".into(), 30), false);
        batch.add(Request::Look, false);
        assert_eq!(batch.sets.get("one"), Some(&30));
        assert_eq!(batch.sets.get("two"), Some(&20));
        assert!(batch.look && !batch.displays && !batch.stop);
    }

    #[test]
    fn with_all_the_last_slider_wins() {
        let mut batch = Batch::default();
        batch.add(Request::Set("two".into(), 20), true);
        batch.add(Request::Set("one".into(), 30), true);
        assert_eq!(batch.sets, BTreeMap::from([("one".to_owned(), 30)]));
    }
}
