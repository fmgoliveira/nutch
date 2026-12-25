//! The audio sessions of the default output, for the volume of each app (D49).
//! Followed through Core Audio's session events only while the volume sheet is
//! open, on the audio provider's thread; nothing is polled.

use std::collections::BTreeMap;
use std::sync::mpsc::Sender;

use nutch_core::mixer::{self, SYSTEM_KEY, SYSTEM_NAME};
use nutch_core::store::AppVolume;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive,
    AudioSessionStateExpired, IAudioSessionControl, IAudioSessionControl2, IAudioSessionEvents,
    IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDeviceEnumerator, ISimpleAudioVolume, eConsole, eRender,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::core::{BOOL, GUID, Interface, PCWSTR, Ref, implement};

use crate::audio::{Signal, take};
use crate::calls::{description, path_of};
use crate::processes;

#[implement(IAudioSessionNotification)]
struct Created(Sender<Signal>);

impl IAudioSessionNotification_Impl for Created_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Apps);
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
        // The level is read back on the provider thread.
        let _ = self.0.send(Signal::Changed);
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
        let _ = self.0.send(Signal::Apps);
        Ok(())
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> windows::core::Result<()> {
        let _ = self.0.send(Signal::Apps);
        Ok(())
    }
}

struct Session {
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
    events: IAudioSessionEvents,
    key: String,
    name: String,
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

/// The key and name of the app a session belongs to.
fn app_of(control: &IAudioSessionControl2) -> (String, String) {
    // SAFETY: plain COM calls on a live interface.
    let (system, process) = unsafe {
        (
            control.IsSystemSoundsSession() == S_OK,
            control.GetProcessId().unwrap_or(0),
        )
    };
    if system {
        return (SYSTEM_KEY.to_owned(), SYSTEM_NAME.to_owned());
    }
    let path = path_of(process);
    // A process that cannot be opened still has its file name in the list of
    // processes.
    let file = if path.is_empty() {
        processes::snapshot()
            .remove(&process)
            .map_or_else(|| format!("Process {process}"), |found| found.name)
    } else {
        path.rsplit('\\').next().unwrap_or(&path).to_owned()
    };
    let name = description(&path).unwrap_or_else(|| {
        file.rsplit_once('.')
            .map_or(file.as_str(), |(stem, _)| stem)
            .to_owned()
    });
    let key = if path.is_empty() { &file } else { &path };
    (key.to_lowercase(), name)
}

/// The sessions of one output device.
pub struct Mixer {
    signals: Sender<Signal>,
    manager: IAudioSessionManager2,
    created: IAudioSessionNotification,
    /// By the identifier of the session instance.
    sessions: BTreeMap<String, Session>,
}

impl Mixer {
    /// Follows the sessions of the default output.
    pub fn open(
        enumerator: &IMMDeviceEnumerator,
        signals: &Sender<Signal>,
    ) -> windows::core::Result<Self> {
        // SAFETY: plain COM calls on live interfaces; what is registered is
        // unregistered on drop.
        let (manager, created) = unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let created: IAudioSessionNotification = Created(signals.clone()).into();
            manager.RegisterSessionNotification(&created)?;
            (manager, created)
        };
        let mut mixer = Self {
            signals: signals.clone(),
            manager,
            created,
            sessions: BTreeMap::new(),
        };
        mixer.sessions();
        log::debug!("app volumes: watching");
        Ok(mixer)
    }

    /// Picks up new sessions and forgets the ones gone or expired.
    pub fn sessions(&mut self) {
        // SAFETY: plain COM calls on live interfaces; the identifier is ours
        // to free. Enumerating is also what arms the notification of new
        // sessions.
        let listed: windows::core::Result<Vec<(String, IAudioSessionControl2)>> = unsafe {
            self.manager.GetSessionEnumerator().and_then(|sessions| {
                (0..sessions.GetCount()?)
                    .map(|index| {
                        let control: IAudioSessionControl2 = sessions.GetSession(index)?.cast()?;
                        let id = take(control.GetSessionInstanceIdentifier()?);
                        Ok((id, control))
                    })
                    .collect()
            })
        };
        let mut listed = listed
            .inspect_err(|err| log::debug!("app volumes: {err}"))
            .unwrap_or_default();
        listed.retain(|(_, control)| {
            // SAFETY: a plain COM call on a live interface.
            unsafe { control.GetState() }.is_ok_and(|state| state != AudioSessionStateExpired)
        });
        self.sessions
            .retain(|id, _| listed.iter().any(|(other, _)| other == id));
        for (id, control) in listed {
            if self.sessions.contains_key(&id) {
                continue;
            }
            let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let events: IAudioSessionEvents = Events(self.signals.clone()).into();
            // SAFETY: unregistered when the session is dropped.
            if unsafe { control.RegisterAudioSessionNotification(&events) }.is_err() {
                continue;
            }
            let (key, name) = app_of(&control);
            self.sessions.insert(
                id,
                Session {
                    control,
                    volume,
                    events,
                    key,
                    name,
                },
            );
        }
    }

    /// The apps and their volumes, in the order to list them.
    pub fn apps(&self) -> Vec<AppVolume> {
        mixer::group(self.sessions.values().filter_map(|session| {
            // SAFETY: plain COM calls on live interfaces.
            let (volume, muted, state) = unsafe {
                (
                    session.volume.GetMasterVolume().ok()?,
                    session.volume.GetMute().ok()?.as_bool(),
                    session.control.GetState().ok()?,
                )
            };
            Some(mixer::Session {
                key: session.key.clone(),
                name: session.name.clone(),
                volume,
                muted,
                playing: state == AudioSessionStateActive,
            })
        }))
    }

    fn of<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a ISimpleAudioVolume> {
        self.sessions
            .values()
            .filter(move |session| session.key == key)
            .map(|session| &session.volume)
    }

    /// Sets every session of an app. Moving the slider of a muted app is
    /// asking to hear it.
    pub fn set_percent(&self, key: &str, percent: u8) {
        let level = f32::from(percent.min(100)) / 100.0;
        for volume in self.of(key) {
            // SAFETY: plain COM calls; a null context means the change is not
            // tagged.
            let result = unsafe {
                volume.GetMute().and_then(|muted| {
                    if muted.as_bool() {
                        volume.SetMute(false, std::ptr::null())?;
                    }
                    volume.SetMasterVolume(level, std::ptr::null())
                })
            };
            if let Err(err) = result {
                log::warn!("app volumes: {err}");
            }
        }
    }

    pub fn set_mute(&self, key: &str, muted: bool) {
        for volume in self.of(key) {
            // SAFETY: as above.
            if let Err(err) = unsafe { volume.SetMute(muted, std::ptr::null()) } {
                log::warn!("app volumes: SetMute: {err}");
            }
        }
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        self.sessions.clear();
        // SAFETY: unregisters what `open` registered; fails if the device has
        // gone, which is fine.
        let _ = unsafe { self.manager.UnregisterSessionNotification(&self.created) };
        log::debug!("app volumes: stopped watching");
    }
}
