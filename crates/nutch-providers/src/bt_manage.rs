//! What the Controls view manages while it is open: the paired devices, what is
//! in range to pair, pairing with its questions, connecting and removing.
//! Lives on the Bluetooth provider's thread; anything slow runs aside.

use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::thread;

use nutch_core::bluetooth::{Command, Manage, Nearby, Paired, Prompt};
use nutch_core::provider::Result;
use nutch_core::secret::Secret;
use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DeviceInformationKind,
    DeviceInformationUpdate, DevicePairingKinds, DevicePairingRequestedEventArgs,
    DevicePairingResultStatus, DeviceWatcher,
};
use windows::Foundation::{Deferral, TypedEventHandler};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::HSTRING;

use crate::bt_link;

/// What the management hears, through the provider's channel.
pub enum Event {
    Found {
        paired: bool,
        id: String,
        name: String,
    },
    Lost {
        paired: bool,
        id: String,
    },
    /// Pairing wants an answer.
    Asked(DevicePairingRequestedEventArgs, Deferral),
    /// Something started for this id has ended.
    Done {
        id: String,
        succeeded: bool,
    },
}

/// The paired devices, and those that could be.
struct Known {
    name: String,
    audio: bool,
}

#[derive(Default)]
pub struct Manager {
    watching: bool,
    watchers: Vec<DeviceWatcher>,
    paired: BTreeMap<String, Known>,
    nearby: BTreeMap<String, String>,
    busy: Option<String>,
    failed: Option<String>,
    prompt: Option<Prompt>,
    question: Option<(DevicePairingRequestedEventArgs, Deferral)>,
    sent: Option<Manage>,
}

/// Whether Windows can be asked to connect it.
fn is_audio(id: &str) -> bool {
    BluetoothDevice::FromIdAsync(&HSTRING::from(id))
        .and_then(|operation| operation.join())
        .and_then(|device| device.ClassOfDevice()?.MajorClass())
        .is_ok_and(|class| class == BluetoothMajorClass::AudioVideo)
}

fn watch(selector: &HSTRING, paired: bool, tell: &Sender<Event>) -> Result<DeviceWatcher> {
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        selector,
        None,
        DeviceInformationKind::AssociationEndpoint,
    )?;
    let added = tell.clone();
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
        move |_, information| {
            if let Some(information) = information.as_ref() {
                let name = information.Name()?.to_string();
                if !name.is_empty() {
                    let _ = added.send(Event::Found {
                        paired,
                        id: information.Id()?.to_string(),
                        name,
                    });
                }
            }
            Ok(())
        },
    ))?;
    // Without a handler for updates a watcher never finishes listing.
    watcher.Updated(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
    )?;
    let removed = tell.clone();
    watcher.Removed(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
            if let Some(update) = update.as_ref() {
                let _ = removed.send(Event::Lost {
                    paired,
                    id: update.Id()?.to_string(),
                });
            }
            Ok(())
        }),
    )?;
    watcher.Start()?;
    Ok(watcher)
}

fn watchers(tell: &Sender<Event>) -> Result<Vec<DeviceWatcher>> {
    let selectors = [
        (
            BluetoothDevice::GetDeviceSelectorFromPairingState(true)?,
            true,
        ),
        (
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?,
            true,
        ),
        (
            BluetoothDevice::GetDeviceSelectorFromPairingState(false)?,
            false,
        ),
        (
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(false)?,
            false,
        ),
    ];
    Ok(selectors
        .iter()
        .filter_map(|(selector, paired)| {
            watch(selector, *paired, tell)
                .inspect_err(|err| log::warn!("bluetooth search: {err}"))
                .ok()
        })
        .collect())
}

/// Pairs, passing every question on. Blocks until it is over.
fn pair(id: &str, tell: &Sender<Event>) -> Result<bool> {
    let information = DeviceInformation::CreateFromIdAsyncWithKindAndAdditionalProperties(
        &HSTRING::from(id),
        None,
        DeviceInformationKind::AssociationEndpoint,
    )?
    .join()?;
    let custom: DeviceInformationCustomPairing = information.Pairing()?.Custom()?;
    let asked = tell.clone();
    let token = custom.PairingRequested(&TypedEventHandler::<
        DeviceInformationCustomPairing,
        DevicePairingRequestedEventArgs,
    >::new(move |_, arguments| {
        if let Some(arguments) = arguments.as_ref() {
            let deferral = arguments.GetDeferral()?;
            let _ = asked.send(Event::Asked(arguments.clone(), deferral));
        }
        Ok(())
    }))?;
    let kinds = DevicePairingKinds::ConfirmOnly
        | DevicePairingKinds::DisplayPin
        | DevicePairingKinds::ConfirmPinMatch
        | DevicePairingKinds::ProvidePin;
    let status = custom.PairAsync(kinds)?.join()?.Status()?;
    custom.RemovePairingRequested(token)?;
    log::info!("pairing ended: {status:?}");
    Ok(matches!(
        status,
        DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired
    ))
}

fn address(id: &str) -> Result<u64> {
    let id = HSTRING::from(id);
    let classic = BluetoothDevice::FromIdAsync(&id)
        .and_then(|operation| operation.join())
        .and_then(|device| device.BluetoothAddress());
    match classic {
        Ok(address) => Ok(address),
        Err(_) => Ok(BluetoothLEDevice::FromIdAsync(&id)?
            .join()?
            .BluetoothAddress()?),
    }
}

fn unpair(id: &str) -> Result<()> {
    let information = DeviceInformation::CreateFromIdAsyncWithKindAndAdditionalProperties(
        &HSTRING::from(id),
        None,
        DeviceInformationKind::AssociationEndpoint,
    )?
    .join()?;
    information.Pairing()?.UnpairAsync()?.join()?;
    Ok(())
}

/// Runs `work` aside and reports how it went.
fn aside(
    id: String,
    tell: &Sender<Event>,
    work: impl FnOnce(&str, &Sender<Event>) -> Result<bool> + Send + 'static,
) {
    let tell = tell.clone();
    thread::spawn(move || {
        // SAFETY: once on this thread, which only uses the multithreaded
        // apartment.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let succeeded = work(&id, &tell).unwrap_or_else(|err| {
            log::warn!("bluetooth: {err}");
            false
        });
        let _ = tell.send(Event::Done { id, succeeded });
    });
}

/// A dual-mode device is paired once as classic and once as low energy; it is
/// listed once, under the entry that can be connected. Connected first, then
/// by name.
fn merge(mut paired: Vec<Paired>) -> Vec<Paired> {
    paired
        .sort_by(|a, b| (&a.name, !a.audio, !a.connected).cmp(&(&b.name, !b.audio, !b.connected)));
    paired.dedup_by(|extra, kept| {
        let same = extra.name == kept.name;
        if same {
            kept.connected |= extra.connected;
            kept.battery = kept.battery.or(extra.battery);
        }
        same
    });
    paired.sort_by(|a, b| (!a.connected, &a.name).cmp(&(!b.connected, &b.name)));
    paired
}

impl Manager {
    fn name(&self, id: &str) -> String {
        self.paired
            .get(id)
            .map(|known| known.name.clone())
            .or_else(|| self.nearby.get(id).cloned())
            .unwrap_or_default()
    }

    /// Answers a pending question; `None` refuses it.
    fn answer(&mut self, answer: Option<Secret>) {
        let Some((arguments, deferral)) = self.question.take() else {
            self.prompt = None;
            return;
        };
        let accepted = match (&self.prompt, answer) {
            (Some(Prompt::Enter { .. }), Some(pin)) => {
                arguments.AcceptWithPin(&HSTRING::from(pin.reveal()))
            }
            (_, Some(_)) => arguments.Accept(),
            // Completing without accepting refuses.
            (_, None) => Ok(()),
        };
        if let Err(err) = accepted.and_then(|()| deferral.Complete()) {
            log::warn!("pairing answer: {err}");
        }
        self.prompt = None;
    }

    pub fn run(&mut self, command: Command, tell: &Sender<Event>) {
        match command {
            Command::Watch(true) => {
                self.watching = true;
                self.sent = None;
                self.failed = None;
                if self.watchers.is_empty() {
                    match watchers(tell) {
                        Ok(watchers) => self.watchers = watchers,
                        Err(err) => log::warn!("bluetooth search: {err}"),
                    }
                }
            }
            Command::Watch(false) => {
                self.watching = false;
                for watcher in self.watchers.drain(..) {
                    let _ = watcher.Stop();
                }
                // A question nobody can see any more is refused.
                self.answer(None);
                self.paired.clear();
                self.nearby.clear();
            }
            Command::Connect(id) => {
                let name = self.name(&id);
                self.busy = Some(id.clone());
                self.failed = None;
                aside(id, tell, move |_, _| {
                    bt_link::connect_audio(&name).map(|()| true)
                });
            }
            Command::Disconnect(id) => {
                self.busy = Some(id.clone());
                self.failed = None;
                aside(id, tell, |id, _| {
                    bt_link::disconnect(address(id)?).map(|()| true)
                });
            }
            Command::Remove(id) => {
                self.busy = Some(id.clone());
                aside(id, tell, |id, _| unpair(id).map(|()| true));
            }
            Command::Pair(id) => {
                if self.busy.is_none() {
                    self.busy = Some(id.clone());
                    self.failed = None;
                    aside(id, tell, pair);
                }
            }
            Command::Answer(answer) => self.answer(answer),
        }
    }

    pub fn hear(&mut self, event: Event) {
        match event {
            Event::Found { paired, id, name } => {
                if paired {
                    let audio = is_audio(&id);
                    self.nearby.remove(&id);
                    self.paired.insert(id, Known { name, audio });
                } else {
                    self.nearby.insert(id, name);
                }
            }
            Event::Lost { paired, id } => {
                if paired {
                    self.paired.remove(&id);
                } else {
                    self.nearby.remove(&id);
                }
            }
            Event::Asked(arguments, deferral) => {
                let name = self
                    .busy
                    .as_deref()
                    .map(|id| self.name(id))
                    .unwrap_or_default();
                let kind = arguments.PairingKind().unwrap_or_default();
                let pin = arguments
                    .Pin()
                    .map(|pin| pin.to_string())
                    .unwrap_or_default();
                self.question = Some((arguments, deferral));
                if kind == DevicePairingKinds::ConfirmPinMatch {
                    self.prompt = Some(Prompt::Confirm { name, pin });
                } else if kind == DevicePairingKinds::ProvidePin {
                    self.prompt = Some(Prompt::Enter { name });
                } else {
                    // Nothing to decide: the click on the device was the yes.
                    self.answer(Some(Secret::default()));
                    if kind == DevicePairingKinds::DisplayPin {
                        self.prompt = Some(Prompt::Show { name, pin });
                    }
                }
            }
            Event::Done { id, succeeded } => {
                if !succeeded {
                    self.failed = Some(self.name(&id));
                }
                if self.busy.as_deref() == Some(id.as_str()) {
                    self.busy = None;
                    self.prompt = None;
                    self.question = None;
                }
            }
        }
    }

    /// What there is now, if it changed since the last report. `connected`
    /// holds the ids and battery levels of the connected devices.
    pub fn report(&mut self, connected: &BTreeMap<String, Option<u8>>) -> Option<Manage> {
        if !self.watching {
            return None;
        }
        let mut paired: Vec<Paired> = self
            .paired
            .iter()
            .map(|(id, known)| Paired {
                id: id.clone(),
                name: known.name.clone(),
                connected: connected.contains_key(id),
                battery: connected.get(id).copied().flatten(),
                audio: known.audio,
            })
            .collect();
        let paired = merge(paired);
        let mut nearby: Vec<Nearby> = self
            .nearby
            .iter()
            .map(|(id, name)| Nearby {
                id: id.clone(),
                name: name.clone(),
            })
            .collect();
        nearby.sort_by(|a, b| a.name.cmp(&b.name));
        let manage = Manage {
            paired,
            nearby,
            busy: self.busy.clone(),
            failed: self.failed.clone(),
            prompt: self.prompt.clone(),
        };
        if self.sent.as_ref() == Some(&manage) {
            return None;
        }
        self.sent = Some(manage.clone());
        Some(manage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, audio: bool, connected: bool) -> Paired {
        Paired {
            id: id.into(),
            name: name.into(),
            connected,
            battery: None,
            audio,
        }
    }

    #[test]
    fn lists_a_dual_mode_device_once() {
        let list = merge(vec![
            device("le", "Buds", false, true),
            device("z", "Zed", false, false),
            device("classic", "Buds", true, false),
        ]);
        let shape: Vec<(&str, bool, bool)> = list
            .iter()
            .map(|d| (d.id.as_str(), d.audio, d.connected))
            .collect();
        assert_eq!(shape, [("classic", true, true), ("z", false, false)]);
    }
}
