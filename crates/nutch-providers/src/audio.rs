//! Volume and microphone from Core Audio: the default output and input, their
//! volume callbacks and default-device changes.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::{Audio, Level};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eConsole,
    eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{PCWSTR, implement};

#[derive(Clone, Copy)]
pub enum Command {
    /// Output volume, 0 to 100.
    SetVolume(u8),
    SetMute(bool),
    SetMicMute(bool),
}

enum Signal {
    /// A volume or mute changed.
    Changed,
    /// A default device changed.
    Devices,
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
struct VolumeCallback(Sender<Signal>);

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
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

pub struct AudioProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl AudioProvider {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for AudioProvider {
    fn id(&self) -> &'static str {
        "audio"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        thread::Builder::new().name("audio".into()).spawn(move || {
            if let Err(err) = run(&tx, &signals, &receiver) {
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

fn run(tx: &Sender<Msg>, signals: &Sender<Signal>, receiver: &Receiver<Signal>) -> Result<()> {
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
    let mut switched = true;
    loop {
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
        match receiver.recv() {
            Ok(Signal::Changed) => {}
            Ok(Signal::Devices) => {
                output = open(eRender);
                input = open(eCapture);
                switched = true;
            }
            Ok(Signal::Command(command)) => match command {
                Command::SetVolume(percent) => {
                    if let Some(output) = &output {
                        output.set_percent(percent);
                    }
                }
                Command::SetMute(muted) => {
                    if let Some(output) = &output {
                        output.set_mute(muted);
                    }
                }
                Command::SetMicMute(muted) => {
                    if let Some(input) = &input {
                        input.set_mute(muted);
                    }
                }
            },
            Ok(Signal::Stop) | Err(_) => break,
        }
    }
    // SAFETY: unregisters the callback registered above.
    let _ = unsafe { enumerator.UnregisterEndpointNotificationCallback(&devices) };
    Ok(())
}
