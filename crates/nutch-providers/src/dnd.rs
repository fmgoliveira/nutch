//! Do not disturb. Windows has no public API: the state is read and written
//! through the shell's `IQuietHoursSettings`, and changes arrive on a Windows
//! Notification Facility state, both as YASB does.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR, interface};

use crate::wnf::Subscription;

const QUIET_HOURS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
/// `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED`.
const CHANGED: u64 = 0x0D83_063E_A3BF_1C75;
/// The profile that lets every notification through.
const OFF: &str = "Microsoft.QuietHoursProfile.Unrestricted";
/// What the Windows 11 Do not disturb switch selects.
const ON: &str = "Microsoft.QuietHoursProfile.PriorityOnly";

#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    unsafe fn get_user_selected_profile(&self, profile: *mut PWSTR) -> HRESULT;
    unsafe fn put_user_selected_profile(&self, profile: PCWSTR) -> HRESULT;
}

enum Signal {
    Changed,
    Toggle,
    Set(bool),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    pub fn toggle(&self) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Toggle);
    }

    pub fn set(&self, on: bool) {
        let _ = self.0.send(Signal::Set(on));
    }
}

pub struct DndProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl DndProvider {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for DndProvider {
    fn id(&self) -> &'static str {
        "dnd"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        thread::Builder::new().name("dnd".into()).spawn(move || {
            if let Err(err) = run(&tx, signals, &receiver) {
                log::warn!("do not disturb: {err}");
            }
        })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

/// The object is made afresh for each use, so it never goes stale.
fn settings() -> windows::core::Result<IQuietHoursSettings> {
    // SAFETY: plain COM creation on a thread that initialized COM.
    unsafe { CoCreateInstance(&QUIET_HOURS, None, CLSCTX_LOCAL_SERVER) }
}

/// Whether anything is being held back.
fn read() -> windows::core::Result<bool> {
    let settings = settings()?;
    let mut text = PWSTR::null();
    // SAFETY: a valid out pointer; the string returned is freed below.
    unsafe {
        settings.get_user_selected_profile(&mut text).ok()?;
        if text.is_null() {
            return Ok(false);
        }
        let on = text.to_string().is_ok_and(|profile| profile != OFF);
        CoTaskMemFree(Some(text.0.cast_const().cast::<c_void>()));
        Ok(on)
    }
}

fn write(on: bool) -> windows::core::Result<()> {
    let profile = HSTRING::from(if on { ON } else { OFF });
    // SAFETY: the string outlives the call.
    unsafe {
        settings()?
            .put_user_selected_profile(PCWSTR(profile.as_ptr()))
            .ok()
    }
}

fn run(tx: &Sender<Msg>, signals: Sender<Signal>, receiver: &Receiver<Signal>) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let _watch = Subscription::new(CHANGED, move || {
        let _ = signals.send(Signal::Changed);
    })
    .inspect_err(|err| log::warn!("cannot watch do not disturb: {err}"));
    let mut last = None;
    loop {
        let on = read()
            .inspect_err(|err| log::debug!("do not disturb: {err}"))
            .ok();
        if last != Some(on) {
            last = Some(on);
            if tx.send(Msg::Dnd(on)).is_err() {
                break;
            }
        }
        match receiver.recv() {
            Ok(Signal::Changed) => {}
            Ok(Signal::Toggle) => {
                if let Err(err) = write(!on.unwrap_or(false)) {
                    log::warn!("cannot change do not disturb: {err}");
                }
            }
            Ok(Signal::Set(wanted)) => {
                if on != Some(wanted)
                    && let Err(err) = write(wanted)
                {
                    log::warn!("cannot change do not disturb: {err}");
                }
            }
            Ok(Signal::Stop) | Err(_) => break,
        }
    }
    Ok(())
}
