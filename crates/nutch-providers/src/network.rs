//! Wi-Fi and wired status, pushed by WLAN notifications and
//! `NetworkInformation.NetworkStatusChanged`.
//!
//! No location permission is asked for. Where Windows refuses the exact signal
//! without it, the connection profile's signal bars are used instead.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::msg::Msg;
use nutch_core::network::{Link, Network};
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::{
    ConnectionProfile, NetworkInformation, NetworkStatusChangedEventHandler,
};
use windows::Networking::HostNameType;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::{
    L2_NOTIFICATION_DATA, WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
    WLAN_NOTIFICATION_SOURCE_ACM, WLAN_NOTIFICATION_SOURCE_MSM, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    WlanRegisterNotification, wlan_interface_state_connected, wlan_intf_opcode_current_connection,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// `ERROR_ACCESS_DENIED`.
const ERROR_ACCESS_DENIED: u32 = 5;

enum Signal {
    Changed,
    /// Turns the Wi-Fi radio off if it is on, and on if it is off.
    Toggle,
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    pub fn toggle_radio(&self) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Toggle);
    }
}

pub struct NetworkProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl NetworkProvider {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for NetworkProvider {
    fn id(&self) -> &'static str {
        "network"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        thread::Builder::new()
            .name("network".into())
            .spawn(move || {
                if let Err(err) = run(&tx, signals, &receiver) {
                    log::warn!("network: {err}");
                }
            })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

/// A WLAN client handle, closed on drop (which also ends its notifications).
struct Wlan(HANDLE);

impl Wlan {
    fn open() -> Option<Self> {
        let mut version = 0;
        let mut handle = HANDLE::default();
        // SAFETY: valid out pointers.
        let status = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
        (status == 0).then_some(Wlan(handle))
    }

    /// The signal of the first connected interface, if Windows will tell.
    fn quality(&self) -> Option<u8> {
        // SAFETY: the list and each answer are allocated by the API and freed
        // here after their last use.
        unsafe {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(self.0, None, &mut list) != 0 || list.is_null() {
                return None;
            }
            let count = (*list).dwNumberOfItems as usize;
            let interfaces = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), count);
            let mut quality = None;
            for interface in interfaces {
                if interface.isState != wlan_interface_state_connected {
                    continue;
                }
                let mut size = 0;
                let mut data: *mut c_void = std::ptr::null_mut();
                let status = WlanQueryInterface(
                    self.0,
                    &interface.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    None,
                    &mut size,
                    &mut data,
                    None,
                );
                if status == 0 && !data.is_null() {
                    if size as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
                        let attributes = &*data.cast::<WLAN_CONNECTION_ATTRIBUTES>();
                        let signal = attributes.wlanAssociationAttributes.wlanSignalQuality;
                        quality = Some(signal.min(100) as u8);
                    }
                    WlanFreeMemory(data);
                }
                break;
            }
            WlanFreeMemory(list.cast());
            quality
        }
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        // SAFETY: closes the handle this value owns.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

unsafe extern "system" fn wlan_changed(_data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    // SAFETY: the context is the sender boxed by `run`, alive until the handle
    // is closed.
    let signals = unsafe { &*context.cast::<Sender<Signal>>() };
    let _ = signals.send(Signal::Changed);
}

fn run(tx: &Sender<Msg>, signals: Sender<Signal>, receiver: &Receiver<Signal>) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    // Declared before the handle, so it is dropped after it.
    let context = Box::new(signals.clone());
    let wlan = Wlan::open();
    if let Some(wlan) = &wlan {
        let register = |sources| {
            // SAFETY: `context` outlives the handle.
            unsafe {
                WlanRegisterNotification(
                    wlan.0,
                    sources,
                    true,
                    Some(wlan_changed),
                    Some((&raw const *context).cast()),
                    None,
                    None,
                )
            }
        };
        let mut status = register(WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM);
        // With a package identity, the media events want a location consent
        // that the connection events do not.
        if status == ERROR_ACCESS_DENIED {
            status = register(WLAN_NOTIFICATION_SOURCE_ACM);
        }
        if status != 0 {
            log::warn!("WLAN notifications: error {status}");
        }
    }
    let changed = signals.clone();
    let token = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(
        move |_| {
            let _ = changed.send(Signal::Changed);
            Ok(())
        },
    ))?;

    let radio = radio();
    if let Some(radio) = &radio {
        let changed = signals.clone();
        radio.StateChanged(&TypedEventHandler::new(move |_, _| {
            let _ = changed.send(Signal::Changed);
            Ok(())
        }))?;
    }

    let mut last = None;
    let mut last_radio = None;
    loop {
        let on = radio
            .as_ref()
            .and_then(|radio| radio.State().ok())
            .map(|state| state == RadioState::On);
        if last_radio != Some(on) {
            last_radio = Some(on);
            if tx.send(Msg::WifiRadio(on)).is_err() {
                break;
            }
        }
        let network = read(wlan.as_ref());
        if last.as_ref() != Some(&network) {
            last = Some(network.clone());
            if tx.send(Msg::Network(network)).is_err() {
                break;
            }
        }
        match receiver.recv() {
            Ok(Signal::Changed) => {}
            Ok(Signal::Toggle) => {
                if let Some(radio) = &radio
                    && let Err(err) = toggle(radio)
                {
                    log::warn!("cannot toggle Wi-Fi: {err}");
                }
            }
            Ok(Signal::Stop) | Err(_) => break,
        }
    }
    let _ = NetworkInformation::RemoveNetworkStatusChanged(token);
    drop(wlan);
    drop(context);
    Ok(())
}

fn radio() -> Option<Radio> {
    Radio::GetRadiosAsync()
        .ok()?
        .join()
        .ok()?
        .into_iter()
        .find(|radio| radio.Kind().is_ok_and(|kind| kind == RadioKind::WiFi))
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

fn read(wlan: Option<&Wlan>) -> Network {
    let offline = Network {
        link: Link::Offline,
        ssid: String::new(),
        quality: 0,
        ip: String::new(),
    };
    // Without a connection this is an error.
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return offline;
    };
    let ip = address_of(&profile).unwrap_or_default();
    if !profile.IsWlanConnectionProfile().unwrap_or(false) {
        return Network {
            link: Link::Ethernet,
            ip,
            ..offline
        };
    }
    let bars = || {
        let bars = profile.GetSignalBars().ok()?.Value().ok()?;
        Some(bars.min(5) * 20)
    };
    Network {
        link: Link::Wifi,
        ssid: profile
            .ProfileName()
            .map(|name| name.to_string())
            .unwrap_or_default(),
        quality: wlan.and_then(Wlan::quality).or_else(bars).unwrap_or(0),
        ip,
    }
}

/// The IPv4 address on the profile's adapter.
fn address_of(profile: &ConnectionProfile) -> Result<String> {
    let adapter = profile.NetworkAdapter()?.NetworkAdapterId()?;
    for host in NetworkInformation::GetHostNames()? {
        if host.Type()? != HostNameType::Ipv4 {
            continue;
        }
        let on_adapter = host
            .IPInformation()
            .and_then(|information| information.NetworkAdapter())
            .and_then(|network| network.NetworkAdapterId())
            .is_ok_and(|id| id == adapter);
        if on_adapter {
            return Ok(host.CanonicalName()?.to_string());
        }
    }
    Err("no address".into())
}
