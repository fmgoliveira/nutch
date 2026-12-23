//! The notifications of an iPhone paired with Windows over Bluetooth: finds
//! it, keeps the link up and passes on what [`nutch_phone::ancs`] makes of it.
//!
//! One thread takes everything in turn. Windows calls back when a device is
//! paired, comes, goes or says something; nothing is polled.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::provider::Result;
use nutch_phone::Event;
use nutch_phone::ancs::{Ancs, Out, PREFIX};
use nutch_phone::plugins::Request;
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue,
    GattCommunicationStatus, GattDeviceService, GattSession, GattValueChangedEventArgs,
    GattWriteOption,
};
use windows::Devices::Bluetooth::{
    BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows::core::{GUID, HSTRING};

/// The service and its three characteristics.
const SERVICE: GUID = GUID::from_u128(0x7905F431_B5CE_4E99_A40F_4B1E122D00D0);
const SOURCE: GUID = GUID::from_u128(0x9FBF120D_6301_42D9_8C58_25E699A21DBD);
const CONTROL: GUID = GUID::from_u128(0x69D1D8F3_45E1_49A8_9821_9BBDFDAAD9D9);
const DATA: GUID = GUID::from_u128(0x22EAC6E9_24D6_4BB5_BE44_B36ACE7C7BFB);

enum In {
    Paired(String),
    Unpaired(String),
    /// Its link came up or went down, or it has other services now.
    Changed(String),
    Source(String, Vec<u8>),
    Data(String, Vec<u8>),
    Ask(String, Request),
    Stop,
}

/// Runs until dropped.
pub struct Watch(Sender<In>);

impl Watch {
    /// `tell` hears of the phones and what they say.
    pub fn start(tell: impl Fn(Event) + Send + 'static) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let own = tx.clone();
        thread::Builder::new()
            .name("iphone".into())
            .spawn(move || {
                // SAFETY: once on this thread; undone below.
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                if let Err(err) = run(&tell, own, &rx) {
                    log::warn!("iphone: {err}");
                }
                if com.is_ok() {
                    // SAFETY: undoes the call above.
                    unsafe { CoUninitialize() };
                }
            })?;
        Ok(Self(tx))
    }

    pub fn ask(&self, id: &str, request: Request) {
        // The receiver only goes away with an error, which is logged.
        let _ = self.0.send(In::Ask(id.to_owned(), request));
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.send(In::Stop);
    }
}

fn watch(own: &Sender<In>) -> Result<DeviceWatcher> {
    let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
    let watcher = DeviceInformation::CreateWatcherAqsFilter(&selector)?;
    let tx = own.clone();
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
        move |_, device| {
            if let Some(device) = device.as_ref() {
                let _ = tx.send(In::Paired(device.Id()?.to_string()));
            }
            Ok(())
        },
    ))?;
    // Without a handler for updates a watcher never finishes listing.
    watcher.Updated(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
    )?;
    let tx = own.clone();
    watcher.Removed(
        &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, device| {
            if let Some(device) = device.as_ref() {
                let _ = tx.send(In::Unpaired(device.Id()?.to_string()));
            }
            Ok(())
        }),
    )?;
    watcher.Start()?;
    Ok(watcher)
}

/// Listening to a phone. Dropping it lets go of the service.
struct Heard {
    ancs: Ancs,
    control: GattCharacteristic,
    source: GattCharacteristic,
    data: GattCharacteristic,
    service: GattDeviceService,
    tokens: (i64, i64),
}

impl Drop for Heard {
    fn drop(&mut self) {
        // Each fails if the phone has gone already.
        let _ = self.data.RemoveValueChanged(self.tokens.0);
        let _ = self.source.RemoveValueChanged(self.tokens.1);
        let _ = self.service.Close();
    }
}

/// A paired device. Most are no iPhones, and are only told apart once they
/// connect.
struct Device {
    device: BluetoothLEDevice,
    tokens: (i64, i64),
    /// Asks Windows to keep the link, once it is known to be an iPhone.
    session: Option<GattSession>,
    heard: Option<Heard>,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.heard = None;
        let _ = self.device.RemoveConnectionStatusChanged(self.tokens.0);
        let _ = self.device.RemoveGattServicesChanged(self.tokens.1);
        if let Some(session) = &self.session {
            let _ = session.Close();
        }
        let _ = self.device.Close();
    }
}

impl Device {
    fn open(id: &str, own: &Sender<In>) -> Result<Self> {
        let device = BluetoothLEDevice::FromIdAsync(&HSTRING::from(id))?.join()?;
        let changed = || {
            let (tx, id) = (own.clone(), id.to_owned());
            TypedEventHandler::new(move |_, _| {
                let _ = tx.send(In::Changed(id.clone()));
                Ok(())
            })
        };
        let tokens = (
            device.ConnectionStatusChanged(&changed())?,
            device.GattServicesChanged(&changed())?,
        );
        let mut this = Self {
            device,
            tokens,
            session: None,
            heard: None,
        };
        // Windows remembers the services of a paired device.
        if this.service(BluetoothCacheMode::Cached)?.is_some() {
            this.keep()?;
        }
        Ok(this)
    }

    fn is_connected(&self) -> bool {
        self.device.ConnectionStatus() == Ok(BluetoothConnectionStatus::Connected)
    }

    fn service(&self, cache: BluetoothCacheMode) -> Result<Option<GattDeviceService>> {
        let found = self
            .device
            .GetGattServicesForUuidWithCacheModeAsync(SERVICE, cache)?
            .join()?;
        if found.Status()? != GattCommunicationStatus::Success {
            return Ok(None);
        }
        Ok(found.Services()?.into_iter().next())
    }

    fn keep(&mut self) -> Result<()> {
        if self.session.is_none() {
            let session = GattSession::FromDeviceIdAsync(&self.device.BluetoothDeviceId()?)?;
            let session = session.join()?;
            session.SetMaintainConnection(true)?;
            self.session = Some(session);
        }
        Ok(())
    }

    /// Listens to its notifications, if it has any to tell.
    fn listen(&mut self, id: &str, own: &Sender<In>) -> Result<bool> {
        let Some(service) = self.service(BluetoothCacheMode::Uncached)? else {
            return Ok(false);
        };
        self.keep()?;
        let find = |uuid| -> Result<GattCharacteristic> {
            let found = service
                .GetCharacteristicsForUuidWithCacheModeAsync(uuid, BluetoothCacheMode::Uncached)?
                .join()?;
            let found = found.Characteristics()?.into_iter().next();
            Ok(found.ok_or("the phone does not share its notifications")?)
        };
        let (source, control, data) = (find(SOURCE)?, find(CONTROL)?, find(DATA)?);
        let hear = |of: &GattCharacteristic, make: fn(String, Vec<u8>) -> In| {
            let (tx, id) = (own.clone(), id.to_owned());
            of.ValueChanged(&TypedEventHandler::<
                GattCharacteristic,
                GattValueChangedEventArgs,
            >::new(move |_, args| {
                if let Some(args) = args.as_ref() {
                    let value = args.CharacteristicValue()?;
                    let mut bytes = vec![0; value.Length()? as usize];
                    DataReader::FromBuffer(&value)?.ReadBytes(&mut bytes)?;
                    let _ = tx.send(make(id.clone(), bytes));
                }
                Ok(())
            }))
        };
        let tokens = (hear(&data, In::Data)?, hear(&source, In::Source)?);
        let heard = Heard {
            ancs: Ancs::new(offset()),
            control,
            source,
            data,
            service,
            tokens,
        };
        // The answers first: the phone starts telling at once.
        for from in [&heard.data, &heard.source] {
            let status = from
                .WriteClientCharacteristicConfigurationDescriptorAsync(
                    GattClientCharacteristicConfigurationDescriptorValue::Notify,
                )?
                .join()?;
            if status != GattCommunicationStatus::Success {
                return Err("the phone does not share its notifications".into());
            }
        }
        self.heard = Some(heard);
        Ok(true)
    }
}

fn write(control: &GattCharacteristic, bytes: &[u8]) -> Result<()> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    let status = control
        .WriteValueWithOptionAsync(&writer.DetachBuffer()?, GattWriteOption::WriteWithResponse)?
        .join()?;
    if status == GattCommunicationStatus::Success {
        Ok(())
    } else {
        Err(format!("the phone refused ({})", status.0).into())
    }
}

/// What [`GetTimeZoneInformation`] says in summer.
const DAYLIGHT: u32 = 2;

/// Local time less UTC, in milliseconds.
fn offset() -> i64 {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: fills the structure.
    let season = unsafe { GetTimeZoneInformation(&mut zone) };
    let bias = if season == DAYLIGHT {
        zone.Bias + zone.DaylightBias
    } else {
        zone.Bias + zone.StandardBias
    };
    -i64::from(bias) * 60_000
}

fn named(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// Passes on what the phone's service came to.
fn pass(id: &str, heard: &mut Heard, out: Vec<Out>, tell: &impl Fn(Event)) {
    let mut left = std::collections::VecDeque::from(out);
    while let Some(out) = left.pop_front() {
        match out {
            Out::Say(message) => tell(Event::Said {
                id: named(id),
                message,
            }),
            Out::Write(bytes) => {
                if let Err(err) = write(&heard.control, &bytes) {
                    log::debug!("iphone: {err}");
                    left.extend(heard.ancs.refused());
                }
            }
        }
    }
}

/// The link of a phone changed: listens once it is there.
fn changed(id: &str, device: &mut Device, own: &Sender<In>, tell: &impl Fn(Event)) {
    if !device.is_connected() {
        if device.heard.take().is_some() {
            tell(Event::Disconnected { id: named(id) });
        }
        return;
    }
    if device.heard.is_some() {
        return;
    }
    match device.listen(id, own) {
        Ok(true) => {
            log::info!("iphone: hears its notifications");
            let name = device.device.Name().unwrap_or_default().to_string();
            tell(Event::Bluetooth {
                id: named(id),
                name,
            });
        }
        // Not an iPhone.
        Ok(false) => {}
        // Tried again when its link or its services change.
        Err(err) => log::warn!("iphone: {err}"),
    }
}

fn run(tell: &impl Fn(Event), own: Sender<In>, waiting: &Receiver<In>) -> Result<()> {
    let watcher = watch(&own)?;
    let mut devices: HashMap<String, Device> = HashMap::new();
    loop {
        match waiting.recv()? {
            In::Paired(id) => match Device::open(&id, &own) {
                Ok(mut device) => {
                    changed(&id, &mut device, &own, tell);
                    devices.insert(id, device);
                }
                Err(err) => log::debug!("iphone: a device does not open: {err}"),
            },
            In::Unpaired(id) => {
                if devices.remove(&id).is_some_and(|d| d.heard.is_some()) {
                    tell(Event::Disconnected { id: named(&id) });
                }
            }
            In::Changed(id) => {
                if let Some(device) = devices.get_mut(&id) {
                    changed(&id, device, &own, tell);
                }
            }
            In::Source(id, bytes) => {
                if let Some(heard) = devices.get_mut(&id).and_then(|d| d.heard.as_mut()) {
                    let out = heard.ancs.source(&bytes);
                    pass(&id, heard, out, tell);
                }
            }
            In::Data(id, bytes) => {
                if let Some(heard) = devices.get_mut(&id).and_then(|d| d.heard.as_mut()) {
                    let out = heard.ancs.data(&bytes);
                    pass(&id, heard, out, tell);
                }
            }
            In::Ask(id, request) => {
                let id = id.strip_prefix(PREFIX).unwrap_or(&id);
                if let Some(heard) = devices.get(id).and_then(|d| d.heard.as_ref())
                    && let Some(command) = heard.ancs.request(&request)
                    && let Err(err) = write(&heard.control, &command)
                {
                    log::warn!("iphone: {err}");
                }
            }
            In::Stop => {
                let _ = watcher.Stop();
                return Ok(());
            }
        }
    }
}
