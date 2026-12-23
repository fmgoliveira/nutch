//! What single things Nutch does soon after its start cost, one per run in a
//! fresh process: `icons`, `radio`, `watchers`, `https`, `toasts`, `location`.

use std::thread::sleep;
use std::time::{Duration, Instant};

use nutch_providers::shell_icon;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Devices::Geolocation::Geolocator;
use windows::Devices::Radios::Radio;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::ToastNotificationManager;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::{HSTRING, h};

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
    // SAFETY: once, held until the process ends.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let what = std::env::args().nth(1).unwrap_or_default();
    report(&format!("{what}: start"));
    match what.as_str() {
        "icons" => icons()?,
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
