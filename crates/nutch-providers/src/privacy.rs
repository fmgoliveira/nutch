//! Which apps use the camera and the microphone, from the records Windows
//! keeps for its own privacy settings (D46). Changes come from registry
//! notifications; nothing is polled, and neither device is opened.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;

use nutch_core::config::Config;
use nutch_core::msg::Msg;
use nutch_core::privacy::{Sensor, Use, file_name, in_use, is_recorded_as};
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::Pixels;
use windows::ApplicationModel::Package;
use windows::Foundation::Size;
use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME,
    RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegNotifyChangeKeyValue,
    RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, PWSTR, w};

use crate::calls::{description, path_of};
use crate::{image, processes, shell_icon};

const RECORDS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
/// Desktop apps are under this key, packaged ones beside it.
const DESKTOP: &str = "NonPackaged";

/// An event, closed with its last owner.
struct Event(HANDLE);

// SAFETY: an event handle may be used from any thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Self> {
        // SAFETY: an unnamed auto-reset event.
        Ok(Self(unsafe { CreateEventW(None, false, false, None)? }))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: opened by `new` and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, path: &str) -> Result<Self> {
        let mut key = HKEY::default();
        // SAFETY: a valid name and out pointer.
        unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), None, KEY_READ, &mut key).ok()? };
        Ok(Self(key))
    }

    fn children(&self) -> Vec<String> {
        // The longest name a key can have, and its end.
        let mut name = [0u16; 256];
        let mut found = Vec::new();
        loop {
            let mut length = name.len() as u32;
            // SAFETY: the buffer is as long as told.
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    found.len() as u32,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut length,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status.is_err() {
                return found;
            }
            found.push(String::from_utf16_lossy(&name[..length as usize]));
        }
    }

    /// When the app of the key `app` took and let go of the device.
    fn times(&self, app: &str) -> Option<(u64, u64)> {
        let app = HSTRING::from(app);
        let read = |name| {
            let (mut value, mut size) = (0u64, size_of::<u64>() as u32);
            // SAFETY: the value is as large as told.
            unsafe {
                RegGetValueW(
                    self.0,
                    &app,
                    name,
                    RRF_RT_REG_QWORD,
                    None,
                    Some((&raw mut value).cast()),
                    Some(&mut size),
                )
            }
            .is_ok()
            .then_some(value)
        };
        Some((
            read(w!("LastUsedTimeStart"))?,
            read(w!("LastUsedTimeStop"))?,
        ))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by `open` and closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// The records of one device, and the event of their changes.
struct Records {
    sensor: Sensor,
    key: Key,
    changed: Event,
}

impl Records {
    fn open(sensor: Sensor) -> Result<Self> {
        let name = match sensor {
            Sensor::Camera => "webcam",
            Sensor::Microphone => "microphone",
        };
        Ok(Self {
            sensor,
            key: Key::open(HKEY_CURRENT_USER, &format!(r"{RECORDS}\{name}"))?,
            changed: Event::new()?,
        })
    }

    /// Asks for the next change, which Windows tells once.
    fn arm(&self) -> Result<()> {
        // SAFETY: the key and the event live as long as `self`, on this
        // thread.
        unsafe {
            RegNotifyChangeKeyValue(
                self.key.0,
                true,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                Some(self.changed.0),
                true,
            )
            .ok()?;
        }
        Ok(())
    }

    /// The apps using the device: their key, and whether they are packaged.
    fn active(&self) -> Vec<(String, bool)> {
        // SAFETY: plain calls.
        let (now, uptime) = unsafe { (GetSystemTimeAsFileTime(), GetTickCount64()) };
        let now = u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime);
        let of = |key: &Key, packaged: bool| -> Vec<(String, bool)> {
            key.children()
                .into_iter()
                .filter(|app| {
                    key.times(app)
                        .is_some_and(|(taken, released)| in_use(taken, released, now, uptime))
                })
                .map(|app| (app, packaged))
                .collect()
        };
        let mut found = of(&self.key, true);
        // Absent until a desktop app first used the device.
        if let Ok(desktop) = Key::open(self.key.0, DESKTOP) {
            found.extend(of(&desktop, false));
        }
        found
    }
}

/// What does not change while an app keeps a device.
#[derive(Clone)]
struct App {
    name: String,
    path: String,
    icon: Option<Arc<Pixels>>,
}

fn package_logo(package: &Package, side: u32) -> Result<Pixels> {
    let size = Size {
        Width: side as f32,
        Height: side as f32,
    };
    let stream = package
        .GetLogoAsRandomAccessStreamReference(size)?
        .OpenReadAsync()?
        .join()?;
    image::read(&stream, side)
}

/// The app of a package family, if any of it runs: a record can outlive an app
/// that crashed.
fn packaged(family: &str, side: u32) -> Option<App> {
    let find = || -> windows::core::Result<(Package, String)> {
        let packages = PackageManager::new()?.FindPackagesByUserSecurityIdPackageFamilyName(
            &HSTRING::new(),
            &HSTRING::from(family),
        )?;
        let package = packages.First()?.Current()?;
        let path = package.InstalledPath()?.to_string();
        Ok((package, path))
    };
    let (package, path) = find()
        .inspect_err(|err| log::debug!("privacy: no package {family}: {err}"))
        .ok()?;
    let folder = format!("{}\\", path.to_lowercase());
    let runs = processes::snapshot()
        .into_keys()
        .any(|id| path_of(id).to_lowercase().starts_with(&folder));
    runs.then(|| App {
        name: package
            .DisplayName()
            .map(|name| name.to_string())
            .ok()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| family.split('_').next().unwrap_or(family).to_owned()),
        path,
        icon: package_logo(&package, side)
            .inspect_err(|err| log::debug!("privacy: no logo for {family}: {err}"))
            .ok()
            .map(Arc::new),
    })
}

/// The desktop app of a record, if it runs.
fn desktop(key: &str, side: u32) -> Option<App> {
    let lower = key.to_lowercase();
    let path = processes::snapshot()
        .into_iter()
        .filter(|(_, process)| lower.ends_with(&format!("#{}", process.name.to_lowercase())))
        .find_map(|(id, _)| {
            let path = path_of(id);
            // One that may not be asked is taken by its name.
            if path.is_empty() {
                return Some(key.replace('#', "\\"));
            }
            is_recorded_as(&path, key).then_some(path)
        })?;
    let file = file_name(&path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    Some(App {
        name: description(&path).unwrap_or_else(|| stem.to_owned()),
        icon: shell_icon::of_path(&path, side, true)
            .inspect_err(|err| log::debug!("privacy: no icon for {path}: {err}"))
            .ok()
            .map(Arc::new),
        path,
    })
}

/// Whether `list` has the app: by its executable, or any in a package's
/// folder.
fn listed(list: &[String], app: &App, packaged: bool) -> bool {
    list.iter().any(|name| match packaged {
        true => Path::new(&app.path).join(name).is_file(),
        false => file_name(&app.path).eq_ignore_ascii_case(name),
    })
}

pub struct PrivacyProvider {
    stop: Option<Arc<Event>>,
    /// The side of an app's icon, in pixels.
    icon: u32,
}

impl PrivacyProvider {
    pub fn new(icon: u32) -> Self {
        Self { stop: None, icon }
    }
}

impl Provider for PrivacyProvider {
    fn id(&self) -> &'static str {
        "privacy"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let stop = Arc::new(Event::new()?);
        self.stop = Some(stop.clone());
        let (cfg, side) = (cfg.clone(), self.icon);
        thread::Builder::new()
            .name("privacy".into())
            .spawn(move || {
                if let Err(err) = run(&tx, &stop, &cfg, side) {
                    log::warn!("privacy: {err}");
                }
            })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            // SAFETY: the event is open while `stop` is held.
            let _ = unsafe { SetEvent(stop.0) };
        }
    }
}

fn run(tx: &Sender<Msg>, stop: &Event, cfg: &Config, side: u32) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let settings = &cfg.widgets.privacy;
    let records: Vec<Records> = [
        (settings.camera, Sensor::Camera),
        (settings.microphone, Sensor::Microphone),
    ]
    .into_iter()
    .filter(|(wanted, _)| *wanted)
    .filter_map(|(_, sensor)| {
        Records::open(sensor)
            .inspect_err(|err| log::warn!("privacy: {sensor:?} cannot be watched: {err}"))
            .ok()
    })
    .collect();
    let mut waits = vec![stop.0];
    for one in &records {
        // Before the first read, so that no change falls between.
        one.arm()?;
        waits.push(one.changed.0);
    }
    let mut known: HashMap<String, App> = HashMap::new();
    let mut last = None;
    loop {
        let mut uses: Vec<Use> = Vec::new();
        for one in &records {
            for (key, is_packaged) in one.active() {
                let index = match uses.iter().position(|other| other.key == key) {
                    Some(index) => index,
                    None => {
                        let found = known.get(&key).cloned().or_else(|| match is_packaged {
                            true => packaged(&key, side),
                            false => desktop(&key, side),
                        });
                        let Some(app) = found else { continue };
                        if listed(&settings.ignore, &app, is_packaged) {
                            continue;
                        }
                        let call = &cfg.widgets.call;
                        uses.push(Use {
                            call_app: call.enabled
                                && listed(&call.apps, &app, is_packaged)
                                && !listed(&call.ignore, &app, is_packaged),
                            key: key.clone(),
                            name: app.name.clone(),
                            path: app.path.clone(),
                            icon: app.icon.clone(),
                            camera: false,
                            microphone: false,
                        });
                        known.insert(key, app);
                        uses.len() - 1
                    }
                };
                match one.sensor {
                    Sensor::Camera => uses[index].camera = true,
                    Sensor::Microphone => uses[index].microphone = true,
                }
            }
        }
        // Forgotten once let go: it may be updated or gone the next time.
        known.retain(|key, _| uses.iter().any(|one| one.key == *key));
        if last.as_ref() != Some(&uses) {
            if tx.send(Msg::Privacy(uses.clone())).is_err() {
                break;
            }
            last = Some(uses);
        }
        // SAFETY: every handle outlives the wait.
        let WAIT_EVENT(woken) = unsafe { WaitForMultipleObjects(&waits, false, INFINITE) };
        match (woken - WAIT_OBJECT_0.0) as usize {
            0 => break,
            index if index <= records.len() => records[index - 1].arm()?,
            _ => return Err(windows::core::Error::from_thread().into()),
        }
    }
    Ok(())
}
