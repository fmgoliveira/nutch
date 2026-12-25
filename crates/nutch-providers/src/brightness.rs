//! The brightness of the monitors. The internal panel is followed through WMI
//! `WmiMonitorBrightnessEvent`; external monitors, which report nothing by
//! themselves, are read over DDC/CI when somebody looks.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::brightness::{Batch, Range, Request, targets};
use nutch_core::config::BrightnessOf;
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Variant::{VARIANT, VariantToString};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemObjectSink, IWbemObjectSink_Impl, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_FLAG_SEND_STATUS, WBEM_INFINITE,
};
use windows::core::{BSTR, HRESULT, Ref, implement, w};

use crate::{ddc, wmi};

const NAMESPACE: &str = "ROOT\\WMI";

#[derive(Clone)]
pub struct Commands(Sender<Request>);

impl Commands {
    /// Sets the brightness of the monitor of this device name, 0 to 100.
    pub fn set(&self, device: String, percent: u8) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Request::Set(device, percent));
    }

    /// Looks again at which monitors there are and what they can do.
    pub fn displays_changed(&self) {
        let _ = self.0.send(Request::Displays);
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
    requests: Sender<Request>,
    receiver: Option<Receiver<Request>>,
    /// External monitors are wanted: there is a slider to show them.
    external: bool,
}

impl BrightnessProvider {
    pub fn new(external: bool) -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            requests: tx.clone(),
            receiver: Some(rx),
            external,
        };
        (provider, Commands(tx))
    }
}

impl Provider for BrightnessProvider {
    fn id(&self) -> &'static str {
        "brightness"
    }

    fn start(&mut self, tx: Sender<Msg>, config: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let external = self.external;
        let all = config.widgets.controls.brightness_monitor == BrightnessOf::All;
        thread::Builder::new()
            .name("brightness".into())
            .spawn(move || {
                if let Err(err) = run(&tx, &receiver, external, all) {
                    log::info!("no brightness: {err}");
                }
            })?;
        Ok(())
    }

    /// Visible while a Controls view is on screen.
    fn set_demand(&mut self, demand: Demand) {
        if demand == Demand::Visible {
            let _ = self.requests.send(Request::Look);
        }
    }

    fn stop(&mut self) {
        let _ = self.requests.send(Request::Stop);
    }
}

/// The internal panel over WMI, with its events.
struct Panel {
    services: IWbemServices,
    sink: IWbemObjectSink,
}

impl Panel {
    /// Sends the present value and follows the changes. Desktops have none.
    fn watch(tx: &Sender<Msg>) -> Result<Self> {
        let services = wmi::connect(NAMESPACE)?;
        if let Some(percent) = current(&services)? {
            tx.send(Msg::Brightness(percent, false))?;
        }
        let sink: IWbemObjectSink = Sink(tx.clone()).into();
        // SAFETY: the sink stays alive until the call is cancelled on drop.
        unsafe {
            services.ExecNotificationQueryAsync(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"),
                WBEM_FLAG_SEND_STATUS,
                None,
                &sink,
            )?;
        }
        Ok(Self { services, sink })
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        // SAFETY: cancels the query started in `watch`.
        let _ = unsafe { self.services.CancelAsyncCall(&self.sink) };
    }
}

/// What is known of the external monitors.
#[derive(Default)]
struct External {
    /// The internal panel's device name, which is never driven over DDC.
    panel: Option<String>,
    /// Those that answered, with their range and percent.
    known: BTreeMap<String, (Range, u8)>,
    /// Those that stopped answering, until the displays change.
    failed: BTreeSet<String>,
}

impl External {
    /// Reads every monitor. Takes tens of milliseconds each.
    fn read(&mut self, internal: Option<&Panel>) {
        self.panel = ddc::panel().or_else(|| {
            // With no internal output in use, a panel that WMI still reports
            // is one Windows does not mark as such. Otherwise none is on.
            let reported = internal.and_then(|panel| current(&panel.services).ok().flatten());
            reported.is_none().then(String::new)
        });
        let before = std::mem::take(&mut self.known);
        for (device, monitor) in ddc::monitors() {
            if self.panel.as_ref() == Some(&device) || self.failed.contains(&device) {
                continue;
            }
            match ddc::read(monitor) {
                Some((range, value)) => {
                    self.known.insert(device, (range, range.percent(value)));
                }
                None => {
                    log::debug!("{device}: no brightness over DDC/CI");
                    if before.contains_key(&device) {
                        self.failed.insert(device);
                    }
                }
            }
        }
    }

    fn write(&mut self, devices: &[String], percent: u8) {
        if devices.is_empty() {
            return;
        }
        let monitors = ddc::monitors();
        for device in devices {
            let Some((range, shown)) = self.known.get_mut(device) else {
                continue;
            };
            let value = range.value(percent);
            let taken = monitors
                .iter()
                .find(|(name, _)| name == device)
                .is_some_and(|&(_, monitor)| ddc::write(monitor, value));
            if taken {
                *shown = percent;
            } else {
                log::warn!("{device}: cannot set the brightness");
                self.known.remove(device);
                self.failed.insert(device.clone());
            }
        }
    }

    fn message(&self) -> Msg {
        let percents = self
            .known
            .iter()
            .map(|(device, &(_, percent))| (device.clone(), percent))
            .collect();
        Msg::Monitors(self.panel.clone(), percents)
    }
}

fn run(tx: &Sender<Msg>, receiver: &Receiver<Request>, external: bool, all: bool) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let panel = Panel::watch(tx)
        .inspect_err(|err| log::info!("no internal panel to set: {err}"))
        .ok();
    if panel.is_none() && !external {
        return Ok(());
    }
    let mut monitors = External::default();
    // The first read is what a change of displays does.
    let mut next = external.then_some(Request::Displays);
    // There is something the UI has not been told.
    let mut untold = false;
    loop {
        let first = match next.take() {
            Some(request) => request,
            None => receiver.recv()?,
        };
        // A dragged slider sends more than a monitor can follow.
        let mut batch = Batch::default();
        batch.add(first, all);
        for request in receiver.try_iter() {
            batch.add(request, all);
        }
        if batch.stop {
            return Ok(());
        }
        if batch.displays {
            monitors.failed.clear();
        }
        for (device, percent) in batch.sets {
            let found = targets(all, &device, monitors.panel.as_deref(), &monitors.known);
            if found.panel
                && let Some(panel) = &panel
                && let Err(err) = set(&panel.services, percent)
            {
                log::warn!("cannot set the brightness: {err}");
            }
            untold |= !found.external.is_empty();
            monitors.write(&found.external, percent);
        }
        if external && (batch.look || batch.displays) {
            monitors.read(panel.as_ref());
            untold = true;
        }
        // While more is waiting, what was just read or written is already
        // old, and would pull a slider back.
        next = receiver.try_recv().ok();
        if untold && next.is_none() {
            tx.send(monitors.message())?;
            untold = false;
        }
    }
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
