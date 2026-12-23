//! What listing the paired and nearby devices leaves in memory: with
//! `DeviceWatcher` (`old`), with device queries (`new`), or asking for the
//! class of each paired device (`class`). `compare` lists both ways.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::Duration;

use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass};
use windows::Devices::Enumeration::*;
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::HSTRING;

#[allow(dead_code)]
#[path = "../src/bt_devices.rs"]
mod bt_devices;
use bt_devices::{Change, Devices, PROTOCOLS, Which};

type Found = Arc<Mutex<BTreeMap<(bool, String), (String, bool)>>>;

fn say(when: &str) {
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    let mut handles = vec![HMODULE::default(); 1024];
    let mut needed = 0;
    unsafe {
        let me = GetCurrentProcess();
        GetProcessMemoryInfo(me, (&raw mut c).cast(), size_of_val(&c) as u32).unwrap();
        let _ = K32EnumProcessModules(me, handles.as_mut_ptr(), 8192, &mut needed);
        handles.truncate(needed as usize / 8);
        let names: Vec<String> = handles
            .iter()
            .map(|m| {
                let mut n = [0u16; 260];
                let l = GetModuleBaseNameW(me, Some(*m), &mut n);
                String::from_utf16_lossy(&n[..l as usize]).to_lowercase()
            })
            .collect();
        let search: Vec<_> = names
            .iter()
            .filter(|n| {
                [
                    "structuredquery",
                    "naturallanguage",
                    "mswb7",
                    "mls6",
                    "nlsdata",
                    "icu",
                    "devices.",
                ]
                .iter()
                .any(|w| n.contains(w))
            })
            .collect();
        println!(
            "{when}: private {:.2} MiB, {} libraries, {search:?}",
            c.PrivateUsage as f64 / 1048576.0,
            names.len()
        );
    }
}

fn old(found: &Found, seconds: u64) {
    let mut watchers = Vec::new();
    for paired in [true, false] {
        for selector in [
            BluetoothDevice::GetDeviceSelectorFromPairingState(paired).unwrap(),
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired).unwrap(),
        ] {
            println!("selector: {selector}");
            let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
                &selector,
                None,
                DeviceInformationKind::AssociationEndpoint,
            )
            .unwrap();
            let f = found.clone();
            w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
                move |_, i| {
                    if let Some(i) = i.as_ref() {
                        let name = i.Name()?.to_string();
                        if !name.is_empty() {
                            f.lock()
                                .unwrap()
                                .insert((paired, i.Id()?.to_string()), (name, false));
                        }
                    }
                    Ok(())
                },
            ))
            .unwrap();
            w.Updated(
                &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
            )
            .unwrap();
            w.Removed(
                &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
            )
            .unwrap();
            w.Start().unwrap();
            watchers.push(w);
        }
    }
    sleep(Duration::from_secs(seconds));
    say("old, open");
    for w in watchers {
        let _ = w.Stop();
    }
}

fn new(found: &Found, seconds: u64) {
    let mut open = Vec::new();
    for which in [Which::Paired, Which::Nearby] {
        for protocol in PROTOCOLS {
            let f = found.clone();
            open.push(
                Devices::new(protocol, which, move |change| {
                    if let Change::Added {
                        id, name, audio, ..
                    } = change
                    {
                        f.lock()
                            .unwrap()
                            .insert((which == Which::Paired, id), (name, audio));
                    }
                })
                .unwrap(),
            );
        }
    }
    sleep(Duration::from_secs(seconds));
    say("new, open");
}

fn class(id: &str) -> bool {
    BluetoothDevice::FromIdAsync(&HSTRING::from(id))
        .and_then(|o| o.join())
        .and_then(|d| d.ClassOfDevice()?.MajorClass())
        .is_ok_and(|c| c == BluetoothMajorClass::AudioVideo)
}

fn main() {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
    let mode = std::env::args().nth(1).unwrap_or_default();
    let (a, b) = (Found::default(), Found::default());
    say("start");
    if mode == "old" || mode == "compare" {
        old(&a, 30);
        sleep(Duration::from_secs(5));
        say("old, closed");
    }
    if mode != "old" {
        new(&b, 30);
        sleep(Duration::from_secs(5));
        say("new, closed");
    }
    if mode == "class" || mode == "compare" {
        for ((_, id), (_, audio)) in b.lock().unwrap().iter().filter(|((p, _), _)| *p) {
            println!("audio: by class {}, by property {audio}", class(id));
        }
        sleep(Duration::from_secs(5));
        say("classes asked");
    }
    for (name, found) in [("old", &a), ("new", &b)] {
        let f = found.lock().unwrap();
        println!(
            "{name}: paired {}, nearby {}",
            f.keys().filter(|k| k.0).count(),
            f.keys().filter(|k| !k.0).count()
        );
    }
    let paired = |f: &Found| {
        f.lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.0)
            .map(|(k, v)| (k.1.clone(), v.0.clone()))
            .collect::<Vec<_>>()
    };
    println!("paired equal: {}", paired(&a) == paired(&b));
    let (a, b) = (a.lock().unwrap(), b.lock().unwrap());
    println!(
        "nearby in both: {}",
        a.keys().filter(|k| !k.0 && b.contains_key(*k)).count()
    );
}
