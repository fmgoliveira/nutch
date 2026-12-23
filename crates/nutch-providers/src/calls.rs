//! The capture sessions of every active microphone, watched through Core
//! Audio's session events (D28), and the mute of the ones a call uses. Part of
//! the audio provider's thread; nothing is polled.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use nutch_core::call::{Call, Change, Tracker, counts};
use nutch_core::config::Call as Settings;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback};
use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive, DEVICE_STATE_ACTIVE,
    IAudioSessionControl, IAudioSessionControl2, IAudioSessionEvents, IAudioSessionEvents_Impl,
    IAudioSessionManager2, IAudioSessionNotification, IAudioSessionNotification_Impl,
    IMMDeviceEnumerator, eCapture,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR, Ref, implement, w};

use crate::audio::{Signal, VolumeCallback, id_of};
use crate::processes;

#[implement(IAudioSessionNotification)]
struct Created(Sender<Signal>);

impl IAudioSessionNotification_Impl for Created_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Sessions);
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct Events(Sender<Signal>);

impl IAudioSessionEvents_Impl for Events_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnChannelVolumeChanged(
        &self,
        _: u32,
        _: *const f32,
        _: u32,
        _: *const GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, _: AudioSessionState) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Sessions);
        Ok(())
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Sessions);
        Ok(())
    }
}

/// The app a session counts for.
#[derive(Clone)]
struct App {
    name: String,
    path: String,
}

struct Session {
    control: IAudioSessionControl2,
    events: IAudioSessionEvents,
    /// `None` for a process that is not a call app.
    app: Option<App>,
    process: u32,
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: unregisters what was registered; fails if the session has
        // gone, which is fine.
        let _ = unsafe {
            self.control
                .UnregisterAudioSessionNotification(&self.events)
        };
    }
}

/// One active microphone.
struct Endpoint {
    manager: IAudioSessionManager2,
    created: IAudioSessionNotification,
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
    sessions: BTreeMap<String, Session>,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.sessions.clear();
        // SAFETY: unregisters what `open` registered; fails if the device has
        // gone, which is fine.
        unsafe {
            let _ = self.manager.UnregisterSessionNotification(&self.created);
            let _ = self.volume.UnregisterControlChangeNotify(&self.callback);
        }
    }
}

/// The executable of a process.
pub(crate) fn path_of(process: u32) -> String {
    // SAFETY: a buffer with its length; the handle is closed before return.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return String::new();
        };
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        match read {
            Ok(()) => String::from_utf16_lossy(&buffer[..length as usize]),
            Err(_) => String::new(),
        }
    }
}

/// The description in an executable's version resource, such as
/// "Google Chrome".
pub(crate) fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: the block is as large as asked for, and the pointers into it
    // are read only while it lives, within the lengths given.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()).ok()?;
        let mut value = std::ptr::null_mut();
        let mut length = 0u32;
        let found = VerQueryValueW(
            block.as_ptr().cast(),
            w!("\\VarFileInfo\\Translation"),
            &mut value,
            &mut length,
        );
        if !found.as_bool() || length < 4 {
            return None;
        }
        let [language, page] = *value.cast::<[u16; 2]>();
        let name = HSTRING::from(format!(
            "\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"
        ));
        let found = VerQueryValueW(block.as_ptr().cast(), &name, &mut value, &mut length);
        if !found.as_bool() || length == 0 {
            return None;
        }
        let text = std::slice::from_raw_parts(value.cast::<u16>(), length as usize);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// The app of a capturing process, if it counts.
fn app_of(process: u32, settings: &Settings) -> Option<App> {
    if process == 0 || process == std::process::id() {
        return None;
    }
    let all = processes::snapshot();
    let chain = processes::lineage(&all, process);
    let names: Vec<String> = chain
        .iter()
        .filter_map(|id| all.get(id).map(|found| found.name.clone()))
        .collect();
    let index = counts(&names, &settings.apps, &settings.ignore)?;
    let path = path_of(*chain.get(index)?);
    let name = description(&path).unwrap_or_else(|| {
        let file = names[index].as_str();
        file.rsplit_once('.')
            .map_or(file, |(stem, _)| stem)
            .to_owned()
    });
    Some(App { name, path })
}

pub struct Watch {
    settings: Settings,
    signals: Sender<Signal>,
    endpoints: BTreeMap<String, Endpoint>,
    tracker: Tracker,
    /// The app of the call, kept through the gap before it ends.
    app: Option<App>,
    /// The microphones the call captures from.
    used: BTreeSet<String>,
    /// The ones muted by Nutch, to be unmuted when the call ends.
    muted_here: BTreeSet<String>,
    /// How the last call ended, until it is told.
    pub ended: Option<(Call, Duration)>,
}

impl Watch {
    pub fn new(settings: &Settings, signals: Sender<Signal>) -> Self {
        let time = |dur: nutch_core::duration::Dur| Duration::from_millis(dur.as_millis());
        Self {
            tracker: Tracker::new(time(settings.start_after), time(settings.end_after)),
            settings: settings.clone(),
            signals,
            endpoints: BTreeMap::new(),
            app: None,
            used: BTreeSet::new(),
            muted_here: BTreeSet::new(),
            ended: None,
        }
    }

    fn open(
        &self,
        device: &windows::Win32::Media::Audio::IMMDevice,
    ) -> windows::core::Result<Endpoint> {
        // SAFETY: plain COM calls on live interfaces; what is registered is
        // unregistered when the endpoint is dropped.
        unsafe {
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let created: IAudioSessionNotification = Created(self.signals.clone()).into();
            manager.RegisterSessionNotification(&created)?;
            let callback: IAudioEndpointVolumeCallback =
                VolumeCallback(self.signals.clone()).into();
            volume.RegisterControlChangeNotify(&callback)?;
            Ok(Endpoint {
                manager,
                created,
                volume,
                callback,
                sessions: BTreeMap::new(),
            })
        }
    }

    /// Follows the microphones that come and go.
    pub fn devices(&mut self, enumerator: &IMMDeviceEnumerator) {
        // SAFETY: plain COM calls on live interfaces.
        let found = unsafe {
            enumerator
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
                .and_then(|devices| {
                    (0..devices.GetCount()?)
                        .map(|index| devices.Item(index))
                        .collect::<windows::core::Result<Vec<_>>>()
                })
        }
        .unwrap_or_default();
        let now: BTreeMap<String, _> = found
            .iter()
            .filter_map(|device| Some((id_of(device)?, device)))
            .collect();
        self.endpoints.retain(|id, _| now.contains_key(id));
        for (id, device) in now {
            if self.endpoints.contains_key(&id) {
                continue;
            }
            match self.open(device) {
                Ok(endpoint) => {
                    self.endpoints.insert(id, endpoint);
                }
                Err(err) => log::debug!("calls: a microphone cannot be watched: {err}"),
            }
        }
        self.sessions();
    }

    /// Picks up new sessions and forgets the ones gone.
    pub fn sessions(&mut self) {
        let (settings, signals) = (&self.settings, &self.signals);
        for endpoint in self.endpoints.values_mut() {
            // SAFETY: plain COM calls on live interfaces; the identifier is
            // ours to free. Enumerating is also what arms the notification of
            // new sessions.
            let listed: windows::core::Result<Vec<(String, IAudioSessionControl2)>> = unsafe {
                endpoint
                    .manager
                    .GetSessionEnumerator()
                    .and_then(|sessions| {
                        (0..sessions.GetCount()?)
                            .map(|index| {
                                let control: IAudioSessionControl2 =
                                    sessions.GetSession(index)?.cast()?;
                                let id =
                                    crate::audio::take(control.GetSessionInstanceIdentifier()?);
                                Ok((id, control))
                            })
                            .collect()
                    })
            };
            let listed = listed.unwrap_or_default();
            endpoint
                .sessions
                .retain(|id, _| listed.iter().any(|(other, _)| other == id));
            for (id, control) in listed {
                if endpoint.sessions.contains_key(&id) {
                    continue;
                }
                let events: IAudioSessionEvents = Events(signals.clone()).into();
                // SAFETY: as above; unregistered when the session is dropped.
                unsafe {
                    if control.RegisterAudioSessionNotification(&events).is_err() {
                        continue;
                    }
                    let process = control.GetProcessId().unwrap_or(0);
                    let app = app_of(process, settings);
                    endpoint.sessions.insert(
                        id,
                        Session {
                            control,
                            events,
                            app,
                            process,
                        },
                    );
                }
            }
        }
    }

    /// The apps capturing now, with the microphone each uses.
    fn capturing(&self) -> Vec<(&str, &App)> {
        self.endpoints
            .iter()
            .flat_map(|(id, endpoint)| {
                endpoint.sessions.values().filter_map(move |session| {
                    let app = session.app.as_ref()?;
                    // SAFETY: a plain COM call on a live interface.
                    let state = unsafe { session.control.GetState() };
                    (state.ok()? == AudioSessionStateActive).then_some((id.as_str(), app))
                })
            })
            .collect()
    }

    /// Every process capturing now, call app or not.
    pub fn processes(&self) -> Vec<u32> {
        let mut found: Vec<u32> = self
            .endpoints
            .values()
            .flat_map(|endpoint| endpoint.sessions.values())
            .filter(|session| {
                // SAFETY: a plain COM call on a live interface.
                unsafe { session.control.GetState() }
                    .is_ok_and(|state| state == AudioSessionStateActive)
            })
            .map(|session| session.process)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    fn muted(&self, id: &str) -> bool {
        self.endpoints.get(id).is_some_and(|endpoint| {
            // SAFETY: a plain COM call on a live interface.
            unsafe { endpoint.volume.GetMute() }.is_ok_and(|muted| muted.as_bool())
        })
    }

    fn set_one(&self, id: &str, muted: bool) {
        let Some(endpoint) = self.endpoints.get(id) else {
            return;
        };
        // SAFETY: a null context means the change is not tagged.
        if let Err(err) = unsafe { endpoint.volume.SetMute(muted, std::ptr::null()) } {
            log::warn!("calls: SetMute: {err}");
        }
    }

    /// Mutes or unmutes the microphones of the call.
    pub fn set_mute(&mut self, muted: bool) {
        for id in self.used.clone() {
            if muted && !self.muted(&id) {
                self.muted_here.insert(id.clone());
            }
            if !muted {
                self.muted_here.remove(&id);
            }
            self.set_one(&id, muted);
        }
    }

    /// Gives back what was muted here and is still muted.
    pub fn release(&mut self) {
        for id in std::mem::take(&mut self.muted_here) {
            if self.muted(&id) {
                self.set_one(&id, false);
            }
        }
    }

    /// The call as it is now, after whatever happened up to `now`.
    pub fn state(&mut self, now: Instant) -> Option<Call> {
        let capturing = self.capturing();
        let on = !capturing.is_empty();
        let used: BTreeSet<String> = capturing.iter().map(|(id, _)| (*id).to_owned()).collect();
        // The app that was in the call stays the call's while it captures.
        let kept = self
            .app
            .as_ref()
            .filter(|app| capturing.iter().any(|(_, other)| other.path == app.path));
        let app = kept
            .cloned()
            .or_else(|| capturing.first().map(|(_, app)| (*app).clone()));
        if on {
            self.used = used;
            self.app = app;
        }
        let since = self.tracker.since();
        let change = self.tracker.update(now, on);
        if let (Some(Change::Ended { length }), Some(app), Some(started)) =
            (change, &self.app, since)
        {
            let call = Call {
                app: app.name.clone(),
                path: app.path.clone(),
                started,
                muted: false,
            };
            self.ended = Some((call, length));
            self.release();
            self.used.clear();
        }
        let (started, app) = (self.tracker.since()?, self.app.as_ref()?);
        Some(Call {
            app: app.name.clone(),
            path: app.path.clone(),
            started,
            muted: !self.used.is_empty() && self.used.iter().all(|id| self.muted(id)),
        })
    }

    /// How long until the call's state changes with nothing else happening.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.tracker
            .deadline()
            .map(|at| at.saturating_duration_since(now) + Duration::from_millis(1))
    }
}

impl Drop for Watch {
    /// Nutch leaving, or a config change, must not leave a microphone muted.
    fn drop(&mut self) {
        self.release();
    }
}
