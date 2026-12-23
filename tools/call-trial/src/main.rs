//! Tries whether Windows lets a program other than Phone Link be the
//! hands-free set of a phone (`Windows.ApplicationModel.Calls`), step by step,
//! and undoes its registration at the end. It never dials, and prints no
//! names and no numbers.
//!
//! `call-trial probe` stops after the connection. `call-trial call` then waits
//! for a call and takes `a` (answer), `p` (sound to the PC), `m` (sound to the
//! phone), `e` (end) and `q` (quit), each followed by Enter.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use windows::ApplicationModel::Calls::{
    PhoneCall, PhoneCallAudioDevice, PhoneCallManager, PhoneCallStatus, PhoneLine,
    PhoneLineTransport, PhoneLineTransportDevice, PhoneLineWatcher,
};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Foundation::TypedEventHandler;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::Result;

/// How long it waits for a phone line, and for a call.
const LINE: Duration = Duration::from_secs(15);
const CALL: Duration = Duration::from_secs(300);

fn has_identity() -> bool {
    const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;
    let mut length = 0;
    // SAFETY: only asks for the length.
    let status = unsafe { GetCurrentPackageFullName(&mut length, None) };
    status.0 != APPMODEL_ERROR_NO_PACKAGE
}

fn say<T: std::fmt::Debug>(step: &str, result: Result<T>) -> Option<T> {
    match result {
        Ok(value) => {
            println!("{step}: {value:?}");
            Some(value)
        }
        Err(err) => {
            println!("{step}: FAILED {:?} {}", err.code(), err.message());
            None
        }
    }
}

/// The phone's line, once Windows knows it.
fn line_of(device: &str) -> Result<Option<PhoneLine>> {
    let store = PhoneCallManager::RequestStoreAsync()?.join()?;
    let watcher = store.RequestLineWatcher()?;
    let (tx, rx) = mpsc::channel();
    watcher.LineAdded(&TypedEventHandler::<PhoneLineWatcher, _>::new(
        move |_,
              args: windows::core::Ref<
            windows::ApplicationModel::Calls::PhoneLineWatcherEventArgs,
        >| {
            if let Some(args) = args.as_ref() {
                let _ = tx.send(args.LineId()?);
            }
            Ok(())
        },
    ))?;
    watcher.Start()?;
    let until = Instant::now() + LINE;
    let mut found = None;
    while found.is_none() {
        let left = until.saturating_duration_since(Instant::now());
        let Ok(id) = rx.recv_timeout(left) else {
            break;
        };
        let line = PhoneLine::FromIdAsync(id)?.join()?;
        if line.Transport()? == PhoneLineTransport::Bluetooth
            && line
                .TransportDeviceId()?
                .to_string()
                .eq_ignore_ascii_case(device)
        {
            found = Some(line);
        }
    }
    watcher.Stop()?;
    Ok(found)
}

fn state(call: &PhoneCall) -> Result<(&'static str, &'static str)> {
    let status = match call.Status()? {
        PhoneCallStatus::Incoming => "incoming",
        PhoneCallStatus::Dialing => "dialing",
        PhoneCallStatus::Talking => "talking",
        PhoneCallStatus::Held => "held",
        PhoneCallStatus::Ended => "ended",
        _ => "lost",
    };
    let sound = match call.AudioDevice()? {
        PhoneCallAudioDevice::LocalDevice => "sound on the PC",
        PhoneCallAudioDevice::RemoteDevice => "sound on the phone",
        _ => "sound unknown",
    };
    Ok((status, sound))
}

fn wait_for_calls(line: &PhoneLine) -> Result<()> {
    let (tx, keys) = mpsc::channel();
    std::thread::spawn(move || {
        for typed in std::io::stdin().lines().map_while(std::io::Result::ok) {
            if tx.send(typed).is_err() {
                return;
            }
        }
    });
    println!("waiting for a call: ring the phone now (a, p, m, e, q + Enter)");
    let until = Instant::now() + CALL;
    let mut shown = None;
    while Instant::now() < until {
        let calls = line.GetAllActivePhoneCalls()?.AllActivePhoneCalls()?;
        let call = calls.into_iter().next();
        let now = call.as_ref().map(state).transpose()?;
        if now != shown {
            println!("call: {now:?}");
            shown = now;
        }
        let key = match keys.recv_timeout(Duration::from_millis(250)) {
            Ok(key) => key,
            Err(RecvTimeoutError::Timeout) => continue,
            // Without a console it only watches.
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        };
        if key.trim() == "q" {
            break;
        }
        let Some(call) = call else {
            println!("no call");
            continue;
        };
        match key.trim() {
            "a" => say("answer", call.AcceptIncoming()).map(drop),
            "p" => say(
                "sound to the PC",
                call.ChangeAudioDevice(PhoneCallAudioDevice::LocalDevice),
            )
            .map(drop),
            "m" => say(
                "sound to the phone",
                call.ChangeAudioDevice(PhoneCallAudioDevice::RemoteDevice),
            )
            .map(drop),
            "e" => say("end", call.End()).map(drop),
            _ => None,
        };
    }
    Ok(())
}

fn trial(device: &PhoneLineTransportDevice, id: &str, call: bool) -> Result<()> {
    say("RequestAccess", device.RequestAccessAsync()?.join());
    say("RegisterApp", device.RegisterApp());
    let registered = say("IsRegistered", device.IsRegistered()) == Some(true);
    let connected = say("Connect", device.ConnectAsync()?.join()) == Some(true);
    say("AudioRoutingStatus", device.AudioRoutingStatus());
    if !registered || !connected {
        println!("RESULT: Windows does not let this program take the calls");
        return Ok(());
    }
    let Some(line) = line_of(id)? else {
        println!("RESULT: connected, but Windows shows no phone line");
        return Ok(());
    };
    say("CanDial", line.CanDial());
    println!("RESULT: this program is the phone's hands-free set");
    if call {
        wait_for_calls(&line)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let call = match std::env::args().nth(1).as_deref() {
        Some("call") => true,
        Some("probe") => false,
        _ => {
            println!("call-trial probe | call");
            return Ok(());
        }
    };
    // SAFETY: once, on the main thread, before any use of WinRT.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    println!("package identity: {}", has_identity());
    let selector = PhoneLineTransportDevice::GetDeviceSelectorForPhoneLineTransport(
        PhoneLineTransport::Bluetooth,
    )?;
    let devices = DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()?;
    println!(
        "phones paired over Bluetooth that offer calls: {}",
        devices.Size()?
    );
    for info in devices {
        let id = info.Id()?;
        let Some(device) = say("FromId", PhoneLineTransportDevice::FromId(&id).map(drop))
            .and_then(|()| PhoneLineTransportDevice::FromId(&id).ok())
        else {
            continue;
        };
        let before = device.IsRegistered().unwrap_or(false);
        let result = trial(&device, &id.to_string(), call);
        say("trial", result);
        if !before {
            // Leaves the phone as it was found.
            say("UnregisterApp", device.UnregisterApp());
        }
    }
    Ok(())
}
