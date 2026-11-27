//! Battery and power, pushed only: power setting notifications, the battery
//! report event and the effective power mode.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::controls::Overlay;
use nutch_core::msg::Msg;
use nutch_core::power::{Battery, Mode};
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Devices::Power::Battery as WinBattery;
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, EFFECTIVE_POWER_MODE, EFFECTIVE_POWER_MODE_V2,
    EffectivePowerModeBalanced, EffectivePowerModeBatterySaver, EffectivePowerModeBetterBattery,
    EffectivePowerModeGameMode, EffectivePowerModeHighPerformance,
    EffectivePowerModeMaxPerformance, EffectivePowerModeMixedReality, GetSystemPowerStatus,
    HPOWERNOTIFY, PowerRegisterForEffectivePowerModeNotifications,
    PowerSettingRegisterNotification, PowerSettingUnregisterNotification,
    PowerUnregisterFromEffectivePowerModeNotifications, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_POWER_SAVING_STATUS,
};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;
use windows::core::GUID;

/// The overlay schemes of the Windows 11 power mode; balanced is no overlay.
const EFFICIENCY: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);

windows::core::link!("powrprof.dll" "system" fn PowerGetEffectiveOverlayScheme(scheme: *mut GUID) -> u32);
windows::core::link!("powrprof.dll" "system" fn PowerSetActiveOverlayScheme(scheme: GUID) -> u32);

enum Signal {
    Changed,
    Mode(Mode),
    Overlay(Overlay),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    pub fn set_mode(&self, mode: Overlay) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Overlay(mode));
    }
}

fn overlay() -> Option<Overlay> {
    let mut scheme = GUID::zeroed();
    // SAFETY: a valid out pointer.
    if unsafe { PowerGetEffectiveOverlayScheme(&mut scheme) } != 0 {
        return None;
    }
    Some(if scheme == EFFICIENCY {
        Overlay::Efficiency
    } else if scheme == PERFORMANCE {
        Overlay::Performance
    } else {
        Overlay::Balanced
    })
}

fn set_overlay(mode: Overlay) {
    let scheme = match mode {
        Overlay::Efficiency => EFFICIENCY,
        Overlay::Balanced => GUID::zeroed(),
        Overlay::Performance => PERFORMANCE,
    };
    // SAFETY: the GUID is passed by value.
    let status = unsafe { PowerSetActiveOverlayScheme(scheme) };
    if status != 0 {
        log::warn!("cannot change the power mode: error {status}");
    }
}

pub struct PowerProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl PowerProvider {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for PowerProvider {
    fn id(&self) -> &'static str {
        "power"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        thread::Builder::new().name("power".into()).spawn(move || {
            if let Err(err) = run(&tx, signals, &receiver) {
                log::warn!("power: {err}");
            }
        })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

unsafe extern "system" fn setting_changed(
    context: *const c_void,
    _type: u32,
    _setting: *const c_void,
) -> u32 {
    // SAFETY: the context is the sender boxed by `run`, alive until it has
    // unregistered.
    let signals = unsafe { &*context.cast::<Sender<Signal>>() };
    let _ = signals.send(Signal::Changed);
    0
}

unsafe extern "system" fn mode_changed(mode: EFFECTIVE_POWER_MODE, context: *const c_void) {
    // SAFETY: as above.
    let signals = unsafe { &*context.cast::<Sender<Signal>>() };
    #[allow(non_upper_case_globals)]
    let mode = match mode {
        EffectivePowerModeBatterySaver => Mode::BatterySaver,
        EffectivePowerModeBetterBattery => Mode::BetterBattery,
        EffectivePowerModeBalanced => Mode::Balanced,
        EffectivePowerModeHighPerformance
        | EffectivePowerModeGameMode
        | EffectivePowerModeMixedReality => Mode::HighPerformance,
        EffectivePowerModeMaxPerformance => Mode::MaxPerformance,
        _ => return,
    };
    let _ = signals.send(Signal::Mode(mode));
}

fn run(tx: &Sender<Msg>, signals: Sender<Signal>, receiver: &Receiver<Signal>) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    // The callbacks borrow the sender through a raw pointer, so it stays boxed
    // until they are unregistered.
    let context = Box::new(signals.clone());
    let context_pointer: *const c_void = (&raw const *context).cast();
    let parameters = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(setting_changed),
        Context: context_pointer.cast_mut(),
    };
    let mut registrations = Vec::new();
    let mut mode_handle = std::ptr::null_mut();
    // SAFETY: `parameters` and `context` outlive the registrations, which are
    // removed before this function returns.
    unsafe {
        for guid in [
            &GUID_ACDC_POWER_SOURCE,
            &GUID_BATTERY_PERCENTAGE_REMAINING,
            &GUID_POWER_SAVING_STATUS,
        ] {
            let mut registration = std::ptr::null_mut();
            let status = PowerSettingRegisterNotification(
                guid,
                DEVICE_NOTIFY_CALLBACK,
                HANDLE((&raw const parameters).cast_mut().cast()),
                &mut registration,
            );
            if status.is_ok() {
                registrations.push(HPOWERNOTIFY(registration as isize));
            } else {
                log::warn!("power notification: {status:?}");
            }
        }
        if let Err(err) = PowerRegisterForEffectivePowerModeNotifications(
            EFFECTIVE_POWER_MODE_V2,
            Some(mode_changed),
            Some(context_pointer),
            &mut mode_handle,
        ) {
            log::debug!("no power mode: {err}");
        }
    }
    let battery = WinBattery::AggregateBattery().ok();
    if let Some(battery) = &battery {
        let updated = signals.clone();
        battery.ReportUpdated(&TypedEventHandler::new(move |_, _| {
            let _ = updated.send(Signal::Changed);
            Ok(())
        }))?;
    }

    let mut mode = None;
    let mut last = None;
    let mut last_overlay = None;
    loop {
        let current = overlay();
        if last_overlay != Some(current) {
            last_overlay = Some(current);
            if tx.send(Msg::Overlay(current)).is_err() {
                break;
            }
        }
        let state = read(battery.as_ref(), mode);
        if state != last {
            last = state;
            if tx.send(Msg::Battery(state)).is_err() {
                break;
            }
        }
        match receiver.recv() {
            Ok(Signal::Changed) => {}
            Ok(Signal::Mode(new)) => mode = Some(new),
            Ok(Signal::Overlay(wanted)) => set_overlay(wanted),
            Ok(Signal::Stop) | Err(_) => break,
        }
    }
    // SAFETY: removes the registrations made above.
    unsafe {
        for registration in registrations {
            let _ = PowerSettingUnregisterNotification(registration);
        }
        if !mode_handle.is_null() {
            let _ = PowerUnregisterFromEffectivePowerModeNotifications(mode_handle);
        }
    }
    drop(context);
    Ok(())
}

/// `None` on a machine without a battery.
fn read(battery: Option<&WinBattery>, mode: Option<Mode>) -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a valid out structure.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // 128: no system battery. 255: unknown.
    if status.BatteryFlag & 128 != 0 || status.BatteryLifePercent > 100 {
        return None;
    }
    let watts = battery
        .and_then(|battery| battery.GetReport().ok())
        .and_then(|report| report.ChargeRateInMilliwatts().ok())
        .and_then(|rate| rate.Value().ok())
        .map(|milliwatts| milliwatts as f32 / 1000.0);
    Some(Battery {
        percent: status.BatteryLifePercent,
        on_ac: status.ACLineStatus == 1,
        charging: status.BatteryFlag & 8 != 0,
        watts,
        seconds_left: (status.BatteryLifeTime != u32::MAX).then_some(status.BatteryLifeTime),
        mode,
    })
}
