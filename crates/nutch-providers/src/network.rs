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
use nutch_core::wifi::{self, Scan};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::{
    ConnectionProfile, NetworkInformation, NetworkStatusChangedEventHandler,
};
use windows::Networking::HostNameType;
use windows::Win32::NetworkManagement::WiFi::{
    L2_NOTIFICATION_DATA, WLAN_CONNECTION_NOTIFICATION_DATA, WLAN_NOTIFICATION_SOURCE_ACM,
    WLAN_NOTIFICATION_SOURCE_MSM, WlanRegisterNotification,
    wlan_notification_acm_connection_attempt_fail, wlan_notification_acm_connection_complete,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

use crate::wlan::{Failure, Wlan};

/// `ERROR_ACCESS_DENIED`.
const ERROR_ACCESS_DENIED: u32 = 5;

enum Signal {
    Changed,
    /// Turns the Wi-Fi radio off if it is on, and on if it is off.
    Toggle,
    /// What the Controls view asks of the networks.
    Wifi(wifi::Command),
    /// Nobody looks at the networks any more.
    Close,
    /// A network was joined (`true`) or could not be.
    Joined(bool),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    pub fn toggle_radio(&self) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Toggle);
    }

    pub fn wifi(&self, command: wifi::Command) {
        let _ = self.0.send(Signal::Wifi(command));
    }

    /// The list of networks is no longer on screen.
    pub fn close(&self) {
        let _ = self.0.send(Signal::Close);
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

unsafe extern "system" fn wlan_changed(data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    // SAFETY: the context is the sender boxed by `run`, alive until the handle
    // is closed.
    let signals = unsafe { &*context.cast::<Sender<Signal>>() };
    // SAFETY: the system passes a notification that is valid for the call.
    if let Some(data) = unsafe { data.as_ref() }
        && data.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM
    {
        let code = data.NotificationCode as i32;
        let finished = code == wlan_notification_acm_connection_complete.0;
        let failed = code == wlan_notification_acm_connection_attempt_fail.0;
        if (finished || failed)
            && data.dwDataSize as usize >= size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>()
        {
            // SAFETY: these two notifications carry this structure.
            let connection = unsafe { &*data.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>() };
            if finished {
                let _ = signals.send(Signal::Joined(connection.wlanReasonCode == 0));
            }
        }
    }
    let _ = signals.send(Signal::Changed);
}

/// A network being joined: its name, and the profile made for it, which is
/// deleted again if the password turns out wrong.
struct Joining {
    ssid: String,
    made: Option<String>,
}

/// The state behind the list of networks.
#[derive(Default)]
struct Looking {
    open: bool,
    joining: Option<Joining>,
    failed: Option<String>,
    sent: Option<Scan>,
}

impl Looking {
    fn run(&mut self, wlan: Option<&Wlan>, command: wifi::Command) {
        let Some(wlan) = wlan else { return };
        match command {
            wifi::Command::Scan => {
                self.open = true;
                self.sent = None;
                wlan.scan();
            }
            wifi::Command::Connect { ssid, password } => {
                self.failed = None;
                let network = wlan
                    .networks()
                    .ok()
                    .and_then(|list| list.into_iter().find(|n| n.ssid == ssid));
                let Some(network) = network else {
                    self.failed = Some(ssid);
                    return;
                };
                let made = password.is_some() || network.profile.is_none();
                let profile = match &network.profile {
                    Some(profile) if !made => Ok(profile.clone()),
                    _ => wlan.save(&network, password.as_ref()),
                };
                let started = profile.and_then(|profile| {
                    wlan.connect(&profile)?;
                    Ok(profile)
                });
                match started {
                    Ok(profile) => {
                        self.joining = Some(Joining {
                            ssid,
                            made: made.then_some(profile),
                        });
                    }
                    Err(err) => {
                        log::warn!("cannot join a network: {err}");
                        self.failed = Some(ssid);
                    }
                }
            }
            wifi::Command::Disconnect => wlan.disconnect(),
            wifi::Command::Forget(profile) => wlan.forget(&profile),
        }
    }

    fn joined(&mut self, wlan: Option<&Wlan>, succeeded: bool) {
        let Some(joining) = self.joining.take() else {
            return;
        };
        if !succeeded {
            if let (Some(wlan), Some(profile)) = (wlan, &joining.made) {
                wlan.forget(profile);
            }
            self.failed = Some(joining.ssid);
        }
    }

    /// The list as it is now, if it differs from the last one sent.
    fn report(&mut self, wlan: Option<&Wlan>) -> Option<Scan> {
        if !self.open {
            return None;
        }
        let mut scan = Scan {
            joining: self.joining.as_ref().map(|joining| joining.ssid.clone()),
            failed: self.failed.clone(),
            ..Scan::default()
        };
        match wlan.map(Wlan::networks) {
            Some(Ok(networks)) => scan.networks = networks,
            Some(Err(Failure::Denied)) => scan.denied = true,
            Some(Err(Failure::Other(status))) => log::debug!("wifi list: error {status}"),
            None => {}
        }
        if self.sent.as_ref() == Some(&scan) {
            return None;
        }
        self.sent = Some(scan.clone());
        Some(scan)
    }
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
    let mut looking = Looking::default();
    loop {
        if let Some(scan) = looking.report(wlan.as_ref())
            && tx.send(Msg::WifiScan(scan)).is_err()
        {
            break;
        }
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
            Ok(Signal::Wifi(command)) => looking.run(wlan.as_ref(), command),
            Ok(Signal::Close) => {
                looking = Looking {
                    // A join under way is still watched.
                    joining: looking.joining.take(),
                    ..Looking::default()
                }
            }
            Ok(Signal::Joined(succeeded)) => looking.joined(wlan.as_ref(), succeeded),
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
        name: String::new(),
        speed: 0,
    };
    // Without a connection this is an error.
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return offline;
    };
    let ip = address_of(&profile).unwrap_or_default();
    if !profile.IsWlanConnectionProfile().unwrap_or(false) {
        // Wi-Fi usually stays joined beside a wire.
        let (ssid, quality) = wlan.and_then(Wlan::connected).unwrap_or_default();
        return Network {
            link: Link::Ethernet,
            ssid,
            quality,
            ip,
            name: profile
                .ProfileName()
                .map(|name| name.to_string())
                .unwrap_or_default(),
            speed: profile
                .NetworkAdapter()
                .and_then(|adapter| adapter.InboundMaxBitsPerSecond())
                .unwrap_or(0),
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
        name: String::new(),
        speed: 0,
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
