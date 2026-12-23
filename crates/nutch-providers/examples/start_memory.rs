//! What single things Nutch does soon after its start cost, one per run in a
//! fresh process: `icons`, `radio`, `watchers`, `https`, `toasts`, `location`;
//! and what replaced two of them: `icon-helper`, and `query` for `watchers`.
//! `compare` says whether `query` finds what `watchers` finds.

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use nutch_providers::bt_connected::{Change, Connected, PROTOCOLS};
use nutch_providers::icon_helper::{self, Shell};
use nutch_providers::shell_icon;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Devices::Geolocation::Geolocator;
use windows::Devices::Radios::Radio;
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::UI::Notifications::ToastNotificationManager;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::{HSTRING, Interface, h};

type Outcome = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// Desktop apps that every Windows 11 has.
const APPS: [&str; 4] = [
    "Microsoft.Windows.Explorer",
    "MSEdge",
    "Microsoft.Windows.ControlPanel",
    "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
];

fn report(what: &str) {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: the structure is passed with its size.
    let _ = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&memory) as u32,
        )
    };
    println!(
        "{what:<34} {:>7.2} MiB private",
        memory.PrivateUsage as f64 / 1_048_576.0
    );
}

fn icons() -> Outcome {
    for app in APPS {
        let began = Instant::now();
        let found = shell_icon::of_app(app, 45).is_ok();
        let took = began.elapsed().as_millis();
        report(&format!("app icon (found: {found}, {took} ms)"));
    }
    let path = "C:\\Windows\\notepad.exe";
    let found = shell_icon::of_path(path, 45, true).is_ok();
    report(&format!("file icon (found: {found})"));
    Ok(())
}

fn helper_icons() -> Outcome {
    for _ in 0..3 {
        let began = Instant::now();
        let mut shell = Shell::default();
        let found = APPS.map(|app| shell.of_app(app, 45).is_ok());
        let path = shell.of_path("C:\\Windows\\notepad.exe", 45).is_ok();
        println!("  found: {found:?}, file: {path}");
        drop(shell);
        report(&format!("a round ({} ms)", began.elapsed().as_millis()));
    }
    let same = Shell::default().of_app(APPS[0], 45)? == shell_icon::of_app(APPS[0], 45)?;
    println!("  the same pixels as without the helper: {same}");
    Ok(())
}

type Devices = BTreeMap<String, (String, Option<u8>)>;

/// The connected devices, and whether both queries finished listing them.
fn queried() -> Result<(Devices, usize), Box<dyn std::error::Error + Send + Sync>> {
    let (tx, rx) = mpsc::channel();
    let mut kept = Vec::new();
    for protocol in PROTOCOLS {
        let tx = tx.clone();
        kept.push(Connected::new(protocol, move |change| {
            let _ = tx.send(change);
        })?);
    }
    sleep(Duration::from_secs(4));
    report("queries");
    drop(kept);
    drop(tx);
    let (mut devices, mut listed) = (Devices::new(), 0);
    for change in rx {
        match change {
            Change::Added { id, name, battery } => {
                devices.insert(id, (name, battery));
            }
            Change::Listed => listed += 1,
            Change::Battery { .. } | Change::Removed { .. } => {}
        }
    }
    Ok((devices, listed))
}

fn query() -> Outcome {
    for _ in 0..3 {
        let (devices, listed) = queried()?;
        println!("  {} devices, {listed} lists finished", devices.len());
    }
    report("closed");
    Ok(())
}

/// Counts only: device names stay on this computer.
fn compare() -> Outcome {
    let (ours, _) = queried()?;
    let mut theirs = Devices::new();
    let connected = BluetoothConnectionStatus::Connected;
    for selector in [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
    ] {
        const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
        let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &selector,
            &windows_collections::IIterable::<HSTRING>::from(vec![BATTERY.clone()]),
            DeviceInformationKind::AssociationEndpoint,
        )?
        .join()?;
        for device in &found {
            let battery = device
                .Properties()?
                .Lookup(BATTERY)
                .and_then(|value| value.cast::<IPropertyValue>())
                .and_then(|value| value.GetUInt8())
                .ok();
            let name = device.Name()?.to_string();
            if !name.is_empty() {
                theirs.insert(device.Id()?.to_string(), (name, battery));
            }
        }
    }
    let batteries = |all: &Devices| all.values().filter(|(_, b)| b.is_some()).count();
    println!(
        "  query: {} ({} with battery), Windows' own: {} ({} with battery), equal: {}",
        ours.len(),
        batteries(&ours),
        theirs.len(),
        batteries(&theirs),
        ours == theirs
    );
    Ok(())
}

fn radio() -> Outcome {
    let radios = Radio::GetRadiosAsync()?.join()?;
    report(&format!("{} radios", radios.Size()?));
    sleep(Duration::from_secs(5));
    Ok(())
}

fn watchers() -> Outcome {
    let connected = BluetoothConnectionStatus::Connected;
    let mut kept = Vec::new();
    for selector in [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
    ] {
        report("selector");
        let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            &selector,
            None,
            DeviceInformationKind::AssociationEndpoint,
        )?;
        watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
            |_, _| Ok(()),
        ))?;
        watcher.Updated(
            &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
        )?;
        watcher.Start()?;
        sleep(Duration::from_secs(4));
        report("watcher");
        kept.push(watcher);
    }
    Ok(())
}

fn https() -> Outcome {
    for _ in 0..3 {
        let status = ureq::get("https://api.open-meteo.com/v1/forecast?latitude=0&longitude=0")
            .call()?
            .status();
        report(&format!("request ({status})"));
    }
    Ok(())
}

fn toasts() -> Outcome {
    let history = ToastNotificationManager::History()?;
    report("history");
    for app in APPS {
        let count = history
            .GetHistoryWithId(&HSTRING::from(app))
            .and_then(|toasts| {
                for toast in &toasts {
                    toast.Content()?.SelectNodes(h!("/toast"))?;
                }
                toasts.Size()
            });
        report(
            &format!("{count:?} toasts")
                .chars()
                .take(34)
                .collect::<String>(),
        );
    }
    Ok(())
}

fn location() -> Outcome {
    let locator = Geolocator::new()?;
    report("locator");
    let found = locator
        .GetGeopositionAsync()
        .and_then(|wait| wait.join())
        .is_ok();
    report(&format!("position (found: {found})"));
    drop(locator);
    Ok(())
}

fn main() -> Outcome {
    if std::env::args().nth(1).as_deref() == Some(icon_helper::HELPER_ARG) {
        icon_helper::run_helper();
        return Ok(());
    }
    // SAFETY: once, held until the process ends.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let what = std::env::args().nth(1).unwrap_or_default();
    report(&format!("{what}: start"));
    match what.as_str() {
        "icons" => icons()?,
        "icon-helper" => helper_icons()?,
        "query" => query()?,
        "compare" => compare()?,
        "radio" => radio()?,
        "watchers" => watchers()?,
        "https" => https()?,
        "toasts" => toasts()?,
        "location" => location()?,
        _ => return Err("nothing of that name".into()),
    }
    sleep(Duration::from_secs(20));
    report("20 s later");
    Ok(())
}
