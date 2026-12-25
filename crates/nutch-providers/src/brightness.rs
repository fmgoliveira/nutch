//! The internal panel's brightness, from WMI `WmiMonitorBrightnessEvent`.
//! External monitors do not report it.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Variant::{VARIANT, VariantToString};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemObjectSink, IWbemObjectSink_Impl, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_FLAG_SEND_STATUS, WBEM_INFINITE,
};
use windows::core::{BSTR, HRESULT, Ref, implement, w};

use crate::wmi;

const NAMESPACE: &str = "ROOT\\WMI";

enum Signal {
    Set(u8),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    /// Sets the brightness of the monitor of this device name, 0 to 100.
    pub fn set(&self, _device: String, percent: u8) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Set(percent));
    }
}

#[implement(IWbemObjectSink)]
struct Sink(Sender<Msg>);

impl IWbemObjectSink_Impl for Sink_Impl {
    fn Indicate(
        &self,
        count: i32,
        objects: *const Option<IWbemClassObject>,
    ) -> windows::core::Result<()> {
        if objects.is_null() || count <= 0 {
            return Ok(());
        }
        // SAFETY: WMI passes `count` objects, valid for the call.
        let objects = unsafe { std::slice::from_raw_parts(objects, count as usize) };
        for object in objects.iter().flatten() {
            if let Some(percent) = wmi::number(object, "Brightness") {
                // Fails only on shutdown.
                let _ = self.0.send(Msg::Brightness(percent.min(100) as u8, true));
            }
        }
        Ok(())
    }

    fn SetStatus(
        &self,
        _flags: i32,
        result: HRESULT,
        _parameter: &BSTR,
        _object: Ref<IWbemClassObject>,
    ) -> windows::core::Result<()> {
        if result.is_err() {
            log::debug!("brightness events ended: {result}");
        }
        Ok(())
    }
}

pub struct BrightnessProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl BrightnessProvider {
    pub fn new() -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
        };
        (provider, Commands(tx))
    }
}

impl Provider for BrightnessProvider {
    fn id(&self) -> &'static str {
        "brightness"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        thread::Builder::new()
            .name("brightness".into())
            .spawn(move || {
                if let Err(err) = run(&tx, &receiver) {
                    // Desktops have no internal panel.
                    log::info!("no brightness: {err}");
                }
            })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

fn run(tx: &Sender<Msg>, receiver: &Receiver<Signal>) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let services = wmi::connect(NAMESPACE)?;
    if let Some(percent) = current(&services)? {
        tx.send(Msg::Brightness(percent, false))?;
    }
    let sink: IWbemObjectSink = Sink(tx.clone()).into();
    // SAFETY: the sink stays alive until the call is cancelled below.
    unsafe {
        services.ExecNotificationQueryAsync(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"),
            WBEM_FLAG_SEND_STATUS,
            None,
            &sink,
        )?;
    }
    while let Ok(Signal::Set(mut percent)) = receiver.recv() {
        let mut stop = false;
        // A dragged slider sends more than the panel can follow.
        for signal in receiver.try_iter() {
            match signal {
                Signal::Set(newer) => percent = newer,
                Signal::Stop => stop = true,
            }
        }
        if stop {
            break;
        }
        if let Err(err) = set(&services, percent) {
            log::warn!("cannot set the brightness: {err}");
        }
    }
    // SAFETY: cancels the query started above.
    let _ = unsafe { services.CancelAsyncCall(&sink) };
    Ok(())
}

/// The first object a query returns.
fn first(services: &IWbemServices, query: &str) -> Result<Option<IWbemClassObject>> {
    // SAFETY: plain COM calls; one slot is offered for one object.
    unsafe {
        let found = services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(query),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )?;
        let mut objects = [None];
        let mut returned = 0;
        found
            .Next(WBEM_INFINITE, &mut objects, &mut returned)
            .ok()?;
        let [object] = objects;
        Ok(object)
    }
}

fn current(services: &IWbemServices) -> Result<Option<u8>> {
    Ok(first(
        services,
        "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active=TRUE",
    )?
    .and_then(|object| wmi::number(&object, "CurrentBrightness"))
    .map(|percent| percent.min(100) as u8))
}

fn set(services: &IWbemServices, percent: u8) -> Result<()> {
    let methods = first(
        services,
        "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE",
    )?
    .ok_or("no panel")?;
    // SAFETY: plain COM calls with valid strings and variants.
    unsafe {
        let mut path = VARIANT::default();
        methods.Get(w!("__PATH"), 0, &mut path, None, None)?;
        let mut text = [0u16; 512];
        VariantToString(&path, &mut text)?;
        let length = text.iter().position(|&c| c == 0).unwrap_or(0);
        let path = BSTR::from(String::from_utf16_lossy(&text[..length]).as_str());
        let mut class = None;
        services.GetObject(
            &BSTR::from("WmiMonitorBrightnessMethods"),
            Default::default(),
            None,
            Some(&mut class),
            None,
        )?;
        let class = class.ok_or("no class")?;
        let mut signature = None;
        class.GetMethod(
            w!("WmiSetBrightness"),
            0,
            &mut signature,
            std::ptr::null_mut(),
        )?;
        let arguments = signature.ok_or("no signature")?.SpawnInstance(0)?;
        arguments.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
        arguments.Put(w!("Brightness"), 0, &VARIANT::from(percent.min(100)), 0)?;
        services.ExecMethod(
            &path,
            &BSTR::from("WmiSetBrightness"),
            Default::default(),
            None,
            &arguments,
            None,
            None,
        )?;
    }
    Ok(())
}
