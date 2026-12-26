//! Volume and microphone from Core Audio: the default output and input, their
//! volume callbacks and default-device changes.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Instant;

use nutch_core::config::Config;
use nutch_core::msg::Msg;
use nutch_core::privacy::Sensor;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::{Audio, Device, Devices, Level};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMDevice,
    IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    eCapture, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::core::{GUID, PCWSTR, PWSTR, implement};

use crate::calls;
use crate::mixer::Mixer;
use crate::policy;
use crate::privacy::Users;

/// `PKEY_Device_FriendlyName`.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

#[derive(Clone)]
pub enum Command {
    /// Output volume, 0 to 100.
    SetVolume(u8),
    SetMute(bool),
    /// Microphone level, 0 to 100.
    SetMicVolume(u8),
    SetMicMute(bool),
    /// Makes the device of this id the default one for its direction.
    SetDefault(String),
    /// Mutes the microphones the call captures from.
    SetCallMute(bool),
    /// Follow the volumes of the apps, or stop.
    WatchApps(bool),
    /// The volume of an app by its key, 0 to 100.
    SetAppVolume(String, u8),
    SetAppMute(String, bool),
}

pub(crate) enum Signal {
    /// A volume or mute changed.
    Changed,
    /// A capture session came, went or changed.
    Sessions,
    /// A default device changed.
    Devices,
    /// An app's session came, went or changed.
    Apps,
    Command(Command),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    pub fn run(&self, command: Command) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Command(command));
    }
}

#[implement(IAudioEndpointVolumeCallback)]
pub(crate) struct VolumeCallback(pub(crate) Sender<Signal>);

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        // Reading back from the endpoint is done on the provider thread.
        let _ = self.0.send(Signal::Changed);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceCallback(Sender<Signal>);

impl IMMNotificationClient_Impl for DeviceCallback_Impl {
    fn OnDefaultDeviceChanged(
        &self,
        _flow: EDataFlow,
        role: ERole,
        _id: &PCWSTR,
    ) -> windows::core::Result<()> {
        if role == eConsole {
            let _ = self.0.send(Signal::Devices);
        }
        Ok(())
    }

    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Devices);
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Devices);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Devices);
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

pub struct AudioProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
    /// The side of the icon of an app that captures, in pixels.
    icon: u32,
}

impl AudioProvider {
    pub fn new(icon: u32) -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
            icon,
        };
        (provider, Commands(tx))
    }
}

impl Provider for AudioProvider {
    fn id(&self) -> &'static str {
        "audio"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        let (cfg, side) = (cfg.clone(), self.icon);
        thread::Builder::new().name("audio".into()).spawn(move || {
            if let Err(err) = run(&tx, &signals, &receiver, &cfg, side) {
                log::warn!("audio: {err}");
            }
        })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

/// One endpoint with its callback, unregistered on drop.
struct Endpoint {
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Endpoint {
    fn new(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
        signals: &Sender<Signal>,
    ) -> Result<Self> {
        // SAFETY: plain COM calls on live interfaces.
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(flow, eConsole)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback = VolumeCallback(signals.clone()).into();
            volume.RegisterControlChangeNotify(&callback)?;
            Ok(Self { volume, callback })
        }
    }

    fn level(&self) -> Option<Level> {
        // SAFETY: plain COM calls on a live interface.
        unsafe {
            let volume = self.volume.GetMasterVolumeLevelScalar().ok()?;
            let muted = self.volume.GetMute().ok()?.as_bool();
            Some(Level {
                percent: (volume * 100.0).round().clamp(0.0, 100.0) as u8,
                muted,
            })
        }
    }

    fn set_mute(&self, muted: bool) {
        // SAFETY: a null context means the change is not tagged.
        if let Err(err) = unsafe { self.volume.SetMute(muted, std::ptr::null()) } {
            log::warn!("SetMute: {err}");
        }
    }

    fn set_percent(&self, percent: u8) {
        let scalar = f32::from(percent.min(100)) / 100.0;
        // SAFETY: as above.
        let result = unsafe {
            self.volume
                .SetMasterVolumeLevelScalar(scalar, std::ptr::null())
        };
        if let Err(err) = result {
            log::warn!("SetMasterVolumeLevelScalar: {err}");
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: unregisters what `new` registered. Fails if the device is
        // gone, which is fine.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) };
    }
}

/// A string the system allocated, which this frees.
pub(crate) fn take(text: PWSTR) -> String {
    // SAFETY: a null-terminated string from the system, freed once.
    unsafe {
        let owned = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        owned
    }
}

pub(crate) fn id_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: a plain COM call; the string is ours to free.
    unsafe { device.GetId().ok().map(take) }
}

pub(crate) fn name_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: plain COM calls on a live device.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&FRIENDLY_NAME).ok()?;
        let name = value.to_string();
        (!name.is_empty()).then_some(name)
    }
}

/// The devices of one direction that can be used now, by name.
fn list(enumerator: &IMMDeviceEnumerator, flow: EDataFlow) -> Vec<Device> {
    // SAFETY: plain COM calls on live interfaces.
    let found = unsafe {
        enumerator
            .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
            .and_then(|devices| {
                (0..devices.GetCount()?)
                    .map(|index| devices.Item(index))
                    .collect::<windows::core::Result<Vec<_>>>()
            })
    };
    let mut listed: Vec<Device> = found
        .unwrap_or_default()
        .iter()
        .filter_map(|device| {
            Some(Device {
                id: id_of(device)?,
                name: name_of(device)?,
            })
        })
        .collect();
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    listed
}

fn describe(enumerator: &IMMDeviceEnumerator) -> Devices {
    let default = |flow| {
        // SAFETY: a plain COM call on a live interface.
        unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }
            .ok()
            .and_then(|device| id_of(&device))
    };
    Devices {
        outputs: list(enumerator, eRender),
        inputs: list(enumerator, eCapture),
        output: default(eRender),
        input: default(eCapture),
        switchable: policy::available(),
    }
}

fn run(
    tx: &Sender<Msg>,
    signals: &Sender<Signal>,
    receiver: &Receiver<Signal>,
    cfg: &Config,
    side: u32,
) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    // SAFETY: plain COM creation and registration; both are undone below.
    let (enumerator, devices) = unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices: IMMNotificationClient = DeviceCallback(signals.clone()).into();
        enumerator.RegisterEndpointNotificationCallback(&devices)?;
        (enumerator, devices)
    };
    let open = |flow| Endpoint::new(&enumerator, flow, signals).ok();
    let mut output = open(eRender);
    let mut input = open(eCapture);
    let mut last = Audio::default();
    let mut last_devices = Devices::default();
    let mut switched = true;
    // What arrived while a newer value of the same slider was already waiting.
    let mut queued = None;
    let mut calls = cfg.widgets.call.clone();
    if !calls.enabled {
        // The sessions are then watched for the privacy dots alone.
        calls.apps.clear();
    }
    let microphone = cfg.widgets.privacy.microphone;
    let mut users = microphone.then(|| Users::new(Sensor::Microphone, side));
    let mut watch =
        (calls.enabled || microphone).then(|| calls::Watch::new(&calls, signals.clone()));
    if let Some(watch) = &mut watch {
        watch.devices(&enumerator);
    }
    let mut last_call = None;
    // Whether the volumes of the apps are followed, and what was told of them.
    let mut watching = false;
    let mut mixer = None;
    let mut last_apps = None;
    let open_mixer = || {
        Mixer::open(&enumerator, signals)
            .inspect_err(|err| log::warn!("app volumes: {err}"))
            .ok()
    };
    loop {
        if watching {
            let apps = mixer.as_ref().map(Mixer::apps).unwrap_or_default();
            if last_apps.as_ref() != Some(&apps) {
                last_apps = Some(apps.clone());
                if tx.send(Msg::AppVolumes(apps)).is_err() {
                    break;
                }
            }
        }
        if let Some(watch) = &mut watch {
            let call = watch.state(Instant::now());
            if let Some((ended, length)) = watch.ended.take()
                && tx.send(Msg::CallEnded(ended, length)).is_err()
            {
                break;
            }
            if call != last_call {
                last_call = call.clone();
                if tx.send(Msg::Call(call)).is_err() {
                    break;
                }
            }
            if let Some(users) = &mut users
                && let Some(msg) = users.update(&watch.processes(), cfg)
                && tx.send(msg).is_err()
            {
                break;
            }
        }
        if switched {
            let now = describe(&enumerator);
            if now != last_devices {
                last_devices = now.clone();
                if tx.send(Msg::Devices(now)).is_err() {
                    break;
                }
            }
        }
        let audio = Audio {
            output: output.as_ref().and_then(Endpoint::level),
            input: input.as_ref().and_then(Endpoint::level),
        };
        // After a device switch the new levels are state, not a change the
        // user made.
        if (audio != last || switched) && tx.send(Msg::Audio(audio, switched)).is_err() {
            break;
        }
        last = audio;
        switched = false;
        // A call starts and ends a while after its capture does.
        let wait = watch.as_ref().and_then(|watch| watch.wait(Instant::now()));
        let next = match (queued.take(), wait) {
            (Some(signal), _) => Ok(signal),
            (None, None) => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
            (None, Some(wait)) => receiver.recv_timeout(wait),
        };
        match next {
            Ok(Signal::Changed) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Signal::Sessions) => {
                if let Some(watch) = &mut watch {
                    watch.sessions();
                }
            }
            Ok(Signal::Devices) => {
                if let Some(watch) = &mut watch {
                    watch.devices(&enumerator);
                }
                output = open(eRender);
                input = open(eCapture);
                switched = true;
                if watching {
                    // The old one is unregistered before the new one opens.
                    drop(mixer.take());
                    mixer = open_mixer();
                }
            }
            Ok(Signal::Apps) => {
                if let Some(mixer) = &mut mixer {
                    mixer.sessions();
                }
            }
            Ok(Signal::Command(command)) => match command {
                Command::SetVolume(mut percent) => {
                    // A dragged slider sends more than Windows needs.
                    for signal in receiver.try_iter() {
                        match signal {
                            Signal::Command(Command::SetVolume(newer)) => percent = newer,
                            Signal::Changed => {}
                            other => {
                                queued = Some(other);
                                break;
                            }
                        }
                    }
                    if let Some(output) = &output {
                        output.set_percent(percent);
                    }
                }
                Command::SetMute(muted) => {
                    if let Some(output) = &output {
                        output.set_mute(muted);
                    }
                }
                Command::SetMicVolume(percent) => {
                    if let Some(input) = &input {
                        input.set_percent(percent);
                    }
                }
                Command::SetMicMute(muted) => {
                    if let Some(input) = &input {
                        input.set_mute(muted);
                    }
                }
                Command::SetDefault(id) => {
                    let roles: [ERole; 3] = [eConsole, eMultimedia, eCommunications];
                    if let Err(err) = policy::set_default(&id, &roles) {
                        log::warn!("cannot change the audio device: {err}");
                        if tx.send(Msg::AudioSwitchFailed).is_err() {
                            break;
                        }
                    }
                }
                Command::SetCallMute(muted) => {
                    if let Some(watch) = &mut watch {
                        watch.set_mute(muted);
                    }
                }
                Command::WatchApps(on) => {
                    watching = on;
                    mixer = None;
                    last_apps = None;
                    if on {
                        mixer = open_mixer();
                    }
                }
                Command::SetAppVolume(key, mut percent) => {
                    // A dragged slider sends more than Windows needs.
                    for signal in receiver.try_iter() {
                        match signal {
                            Signal::Command(Command::SetAppVolume(other, newer))
                                if other == key =>
                            {
                                percent = newer;
                            }
                            Signal::Changed => {}
                            other => {
                                queued = Some(other);
                                break;
                            }
                        }
                    }
                    if let Some(mixer) = &mixer {
                        mixer.set_percent(&key, percent);
                    }
                }
                Command::SetAppMute(key, muted) => {
                    if let Some(mixer) = &mixer {
                        mixer.set_mute(&key, muted);
                    }
                }
            },
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // SAFETY: unregisters the callback registered above.
    let _ = unsafe { enumerator.UnregisterEndpointNotificationCallback(&devices) };
    Ok(())
}
