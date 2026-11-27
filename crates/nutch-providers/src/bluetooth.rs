//! Connected Bluetooth devices from two `DeviceWatcher`s (Classic and LE) and
//! the radio's state from `Radio`.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::bluetooth::{Bluetooth, Command, Device};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, IInspectable, Interface};
use windows_collections::{IIterable, IMapView};

use crate::bt_manage::{self, Manager};

/// The device battery level, in the property-key form the query syntax accepts.
/// It is present only where Windows knows it.
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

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

fn percent(properties: &IMapView<HSTRING, IInspectable>) -> Option<u8> {
    let value = properties.Lookup(&HSTRING::from(BATTERY)).ok()?;
    let value: IPropertyValue = value.cast().ok()?;
    value.GetUInt8().ok().filter(|percent| *percent <= 100)
}

/// Watches the devices a selector matches, until stopped.
fn watch(selector: &HSTRING, signals: &Sender<Signal>) -> Result<DeviceWatcher> {
    let properties = IIterable::<HSTRING>::from(vec![HSTRING::from(BATTERY)]);
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        selector,
        &properties,
        DeviceInformationKind::AssociationEndpoint,
    )?;
    let added = signals.clone();
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
        move |_, information| {
            if let Some(information) = information.as_ref() {
                let name = information.Name()?.to_string();
                if !name.is_empty() {
                    let battery = information.Properties().ok().and_then(|p| percent(&p));
                    let _ = added.send(Signal::Added {
                        id: information.Id()?.to_string(),
                        device: Device { name, battery },
                    });
                }
            }
            Ok(())
        },
    ))?;
    let updated = signals.clone();
    watcher.Updated(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
            if let Some(update) = update.as_ref()
                && let Some(percent) = update.Properties().ok().and_then(|p| percent(&p))
            {
                let _ = updated.send(Signal::Battery {
                    id: update.Id()?.to_string(),
                    percent,
                });
            }
            Ok(())
        }),
    )?;
    let removed = signals.clone();
    watcher.Removed(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
            if let Some(update) = update.as_ref() {
                let _ = removed.send(Signal::Removed {
                    id: update.Id()?.to_string(),
                });
            }
            Ok(())
        }),
    )?;
    let listed = signals.clone();
    watcher.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
        let _ = listed.send(Signal::Listed);
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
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
    let selectors = [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
            BluetoothConnectionStatus::Connected,
        )?,
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
            BluetoothConnectionStatus::Connected,
        )?,
    ];
    let watchers: Vec<_> = selectors
        .iter()
        .filter_map(|selector| {
            watch(selector, signals)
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
    for watcher in watchers {
        let _ = watcher.Stop();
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
