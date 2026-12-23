//! Connected Bluetooth devices from two device queries (Classic and LE) and the
//! radio's state from `Radio`.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::bluetooth::{Bluetooth, Command, Device};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::GUID;

use crate::bt_devices::{Change, Devices, PROTOCOLS, Which};
use crate::bt_manage::{self, Manager};

enum Signal {
    Added {
        id: String,
        device: Device,
    },
    Battery {
        id: String,
        percent: u8,
    },
    Removed {
        id: String,
    },
    /// A watcher has listed what was already connected.
    Listed,
    Radio,
    Toggle,
    Manage(Command),
    Managed(bt_manage::Event),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    /// Turns the radio off if it is on, and on if it is off.
    pub fn toggle(&self) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Toggle);
    }

    pub fn manage(&self, command: Command) {
        let _ = self.0.send(Signal::Manage(command));
    }
}

pub struct BluetoothProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl BluetoothProvider {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for BluetoothProvider {
    fn id(&self) -> &'static str {
        "bluetooth"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        thread::Builder::new()
            .name("bluetooth".into())
            .spawn(move || {
                if let Err(err) = run(&tx, &signals, &receiver) {
                    log::warn!("bluetooth: {err}");
                }
            })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

/// Follows the connected devices of one protocol.
fn watch(protocol: GUID, signals: &Sender<Signal>) -> Result<Devices> {
    let signals = signals.clone();
    Devices::new(protocol, Which::Connected, move |change| {
        // The receiver only goes away on shutdown.
        let _ = signals.send(match change {
            Change::Added {
                id, name, battery, ..
            } => Signal::Added {
                id,
                device: Device { name, battery },
            },
            Change::Battery { id, percent } => Signal::Battery { id, percent },
            Change::Removed { id } => Signal::Removed { id },
            Change::Listed => Signal::Listed,
        });
    })
}

fn radio() -> Option<Radio> {
    Radio::GetRadiosAsync()
        .ok()?
        .join()
        .ok()?
        .into_iter()
        .find(|radio| radio.Kind().is_ok_and(|kind| kind == RadioKind::Bluetooth))
}

fn toggle(radio: &Radio) -> Result<()> {
    if Radio::RequestAccessAsync()?.join()? != RadioAccessStatus::Allowed {
        return Err("access to the radio was denied".into());
    }
    let wanted = if radio.State()? == RadioState::On {
        RadioState::Off
    } else {
        RadioState::On
    };
    radio.SetStateAsync(wanted)?.join()?;
    Ok(())
}

fn run(tx: &Sender<Msg>, signals: &Sender<Signal>, receiver: &Receiver<Signal>) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let radio = radio();
    if let Some(radio) = &radio {
        let changed = signals.clone();
        radio.StateChanged(&TypedEventHandler::new(move |_, _| {
            let _ = changed.send(Signal::Radio);
            Ok(())
        }))?;
    }
    let watchers: Vec<_> = PROTOCOLS
        .into_iter()
        .filter_map(|protocol| {
            watch(protocol, signals)
                .inspect_err(|err| log::warn!("bluetooth watcher: {err}"))
                .ok()
        })
        .collect();

    let mut devices: BTreeMap<String, Device> = BTreeMap::new();
    let mut listing = watchers.len();
    let mut last = None;
    // The management speaks on a channel of its own, passed on to this one.
    let mut manager = Manager::default();
    let (tell, told) = mpsc::channel();
    let forward = signals.clone();
    thread::spawn(move || {
        for event in told {
            if forward.send(Signal::Managed(event)).is_err() {
                break;
            }
        }
    });
    while let Ok(signal) = receiver.recv() {
        match signal {
            Signal::Manage(command) => manager.run(command, &tell),
            Signal::Managed(event) => manager.hear(event),
            Signal::Added { id, device } => {
                devices.insert(id, device);
            }
            Signal::Battery { id, percent } => {
                if let Some(device) = devices.get_mut(&id) {
                    device.battery = Some(percent);
                }
            }
            Signal::Removed { id } => {
                devices.remove(&id);
            }
            Signal::Listed => listing = listing.saturating_sub(1),
            Signal::Radio => {}
            Signal::Toggle => {
                if let Some(radio) = &radio
                    && let Err(err) = toggle(radio)
                {
                    log::warn!("cannot toggle Bluetooth: {err}");
                }
                continue;
            }
            Signal::Stop => break,
        }
        // Nothing is reported until both watchers have listed what is already
        // connected, so that it does not read as new connections.
        if listing > 0 {
            continue;
        }
        let connected = devices
            .iter()
            .map(|(id, device)| (id.clone(), device.battery))
            .collect();
        if let Some(manage) = manager.report(&connected)
            && tx.send(Msg::BluetoothManage(manage)).is_err()
        {
            break;
        }
        let state = Bluetooth {
            radio_on: radio
                .as_ref()
                .and_then(|radio| radio.State().ok())
                .map(|state| state == RadioState::On),
            devices: by_name(devices.values()),
        };
        if last.as_ref() != Some(&state) {
            last = Some(state.clone());
            if tx.send(Msg::Bluetooth(state)).is_err() {
                break;
            }
        }
    }
    Ok(())
}

/// A dual-mode device shows up in both watchers; it is listed once.
fn by_name<'a>(devices: impl Iterator<Item = &'a Device>) -> Vec<Device> {
    let mut by_name: BTreeMap<&str, Option<u8>> = BTreeMap::new();
    for device in devices {
        let battery = by_name.entry(&device.name).or_default();
        *battery = battery.or(device.battery);
    }
    by_name
        .into_iter()
        .map(|(name, battery)| Device {
            name: name.to_owned(),
            battery,
        })
        .collect()
}
