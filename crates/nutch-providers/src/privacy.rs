//! Which apps use the camera, from Media Foundation's sensor activity monitor
//! (D46), and who is behind a process that uses it or the microphone. The
//! microphone comes from the capture sessions `calls` watches. Nothing is
//! polled, and neither device is opened.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use nutch_core::call::counts;
use nutch_core::config::Config;
use nutch_core::msg::Msg;
use nutch_core::privacy::{App, Sensor, file_name, host, package_of};
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::Pixels;
use windows::Foundation::Size;
use windows::Management::Deployment::PackageManager;
use windows::Win32::Media::MediaFoundation::{
    IMFSensorActivitiesReport, IMFSensorActivitiesReportCallback,
    IMFSensorActivitiesReportCallback_Impl, MF_VERSION, MFCreateSensorActivityMonitor,
    MFSTARTUP_LITE, MFShutdown, MFStartup,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, Ref, implement};

use crate::calls::{description, path_of};
use crate::{image, processes, shell_icon};

/// The name and logo of a packaged app, whose executable often has neither.
fn packaged(name: &str, side: u32) -> Result<(String, Option<Pixels>)> {
    let package = PackageManager::new()?
        .FindPackageByUserSecurityIdPackageFullName(&HSTRING::new(), &HSTRING::from(name))?;
    let logo = || -> Result<Pixels> {
        let size = Size {
            Width: side as f32,
            Height: side as f32,
        };
        let stream = package
            .GetLogoAsRandomAccessStreamReference(size)?
            .OpenReadAsync()?
            .join()?;
        image::read(&stream, side)
    };
    Ok((
        package.DisplayName()?.to_string(),
        logo()
            .inspect_err(|err| log::debug!("privacy: no logo for {name}: {err}"))
            .ok(),
    ))
}

/// The app behind `process`; `None` for Nutch, for one that has gone and for
/// the ones to ignore.
fn identify(process: u32, cfg: &Config, side: u32) -> Option<App> {
    if process == 0 || process == std::process::id() {
        return None;
    }
    let all = processes::snapshot();
    let chain = processes::lineage(&all, process);
    let names: Vec<String> = chain
        .iter()
        .filter_map(|id| all.get(id).map(|found| found.name.clone()))
        .collect();
    let call = &cfg.widgets.call;
    // The app call mode names, so that the two agree.
    let in_call = counts(&names, &call.apps, &call.ignore).filter(|_| call.enabled);
    let index = in_call.unwrap_or_else(|| host(&names));
    let file = names.get(index)?;
    let ignored = |name: &String| {
        let ignore = &cfg.widgets.privacy.ignore;
        ignore.iter().any(|entry| entry.eq_ignore_ascii_case(name))
    };
    if ignored(file) || ignored(&names[0]) {
        return None;
    }
    let mut path = path_of(chain[index]);
    // One that may not be asked still has a name.
    if path.is_empty() {
        path.clone_from(file);
    }
    let (name, logo) = package_of(&path)
        .and_then(|package| {
            packaged(package, side)
                .inspect_err(|err| log::debug!("privacy: no package {package}: {err}"))
                .ok()
        })
        .unwrap_or_default();
    let icon = logo.or_else(|| {
        shell_icon::of_path(&path, side, true)
            .inspect_err(|err| log::debug!("privacy: no icon for {path}: {err}"))
            .ok()
    });
    let stem = file_name(&path);
    let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
    Some(App {
        name: Some(name)
            .filter(|name| !name.is_empty())
            .or_else(|| description(&path))
            .unwrap_or_else(|| stem.to_owned()),
        icon: icon.map(Arc::new),
        call_app: in_call.is_some(),
        path,
    })
}

/// Turns the processes using a device into apps, each looked up once.
pub(crate) struct Users {
    sensor: Sensor,
    side: u32,
    known: BTreeMap<u32, Option<App>>,
    last: Vec<App>,
}

impl Users {
    pub fn new(sensor: Sensor, side: u32) -> Self {
        Self {
            sensor,
            side,
            known: BTreeMap::new(),
            last: Vec::new(),
        }
    }

    /// What to send now that `processes` are the ones using the device, if
    /// that is a change. The calling thread must have COM initialized.
    pub fn update(&mut self, processes: &[u32], cfg: &Config) -> Option<Msg> {
        // Forgotten once let go: its number may be another's the next time.
        self.known.retain(|id, _| processes.contains(id));
        let mut apps: Vec<App> = Vec::new();
        for &id in processes {
            let app = self
                .known
                .entry(id)
                .or_insert_with(|| identify(id, cfg, self.side));
            if let Some(app) = app
                && !apps.iter().any(|other| other.path == app.path)
            {
                apps.push(app.clone());
            }
        }
        if apps == self.last {
            return None;
        }
        self.last.clone_from(&apps);
        Some(Msg::Privacy(self.sensor, apps))
    }
}

enum Signal {
    /// The processes the cameras stream to.
    Cameras(Vec<u32>),
    Stop,
}

#[implement(IMFSensorActivitiesReportCallback)]
struct Reports(Sender<Signal>);

impl IMFSensorActivitiesReportCallback_Impl for Reports_Impl {
    fn OnActivitiesReport(
        &self,
        report: Ref<IMFSensorActivitiesReport>,
    ) -> windows::core::Result<()> {
        let processes = streaming(report.ok()?)?;
        let _ = self.0.send(Signal::Cameras(processes));
        Ok(())
    }
}

/// The processes that get pictures. Others only have a camera open, as
/// programs that list the cameras do.
fn streaming(report: &IMFSensorActivitiesReport) -> windows::core::Result<Vec<u32>> {
    let mut found = Vec::new();
    // SAFETY: plain COM calls on live interfaces.
    unsafe {
        for camera in 0..report.GetCount()? {
            let camera = report.GetActivityReport(camera)?;
            for process in 0..camera.GetProcessCount()? {
                let process = camera.GetProcessActivity(process)?;
                if process.GetStreamingState()?.as_bool() {
                    found.push(process.GetProcessId()?);
                }
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

pub struct CameraProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
    /// The side of an app's icon, in pixels.
    icon: u32,
}

impl CameraProvider {
    pub fn new(icon: u32) -> Self {
        let (signals, receiver) = mpsc::channel();
        Self {
            signals,
            receiver: Some(receiver),
            icon,
        }
    }
}

impl Provider for CameraProvider {
    fn id(&self) -> &'static str {
        "camera"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let (signals, cfg, side) = (self.signals.clone(), cfg.clone(), self.icon);
        thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                if let Err(err) = run(&tx, signals, &receiver, &cfg, side) {
                    log::warn!("camera: {err}");
                }
            })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

fn run(
    tx: &Sender<Msg>,
    signals: Sender<Signal>,
    receiver: &Receiver<Signal>,
    cfg: &Config,
    side: u32,
) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
    }
    let watched = watch(tx, signals, receiver, cfg, side);
    // SAFETY: matches the start above; what used it has been dropped.
    let _ = unsafe { MFShutdown() };
    watched
}

fn watch(
    tx: &Sender<Msg>,
    signals: Sender<Signal>,
    receiver: &Receiver<Signal>,
    cfg: &Config,
    side: u32,
) -> Result<()> {
    let callback: IMFSensorActivitiesReportCallback = Reports(signals).into();
    // SAFETY: plain COM calls; the monitor is stopped below.
    let monitor = unsafe {
        let monitor = MFCreateSensorActivityMonitor(&callback)?;
        monitor.Start()?;
        monitor
    };
    let mut users = Users::new(Sensor::Camera, side);
    while let Ok(Signal::Cameras(processes)) = receiver.recv() {
        if let Some(msg) = users.update(&processes, cfg)
            && tx.send(msg).is_err()
        {
            break;
        }
    }
    // SAFETY: started above.
    let _ = unsafe { monitor.Stop() };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Prints what both sources say for 40 s. Opens neither device.
    #[test]
    #[ignore = "needs somebody to use the camera and the microphone"]
    fn tells_who_uses_the_camera_and_the_microphone() {
        let (tx, rx) = mpsc::channel();
        let cfg = Arc::new(Config::default());
        let mut camera = CameraProvider::new(34);
        let (mut audio, _commands) = crate::audio::AudioProvider::new(34);
        camera.start(tx.clone(), &cfg).unwrap();
        audio.start(tx, &cfg).unwrap();
        let start = Instant::now();
        while let Some(left) = Duration::from_secs(40).checked_sub(start.elapsed()) {
            let Ok(Msg::Privacy(sensor, apps)) = rx.recv_timeout(left) else {
                continue;
            };
            let apps: Vec<_> = apps
                .iter()
                .map(|app| (&app.name, &app.path, app.icon.is_some(), app.call_app))
                .collect();
            println!("{:?} {sensor:?}: {apps:#?}", start.elapsed());
        }
        camera.stop();
        audio.stop();
    }
}
