//! What stopping and starting a provider again leaves behind, as every change
//! of a setting does. Takes the provider's name; one per run.

use std::sync::{Arc, mpsc};
use std::thread::sleep;
use std::time::Duration;

use nutch_core::config::Config;
use nutch_core::provider::{Demand, Host, Provider};
use nutch_providers::{
    audio, bluetooth, brightness, dnd, gpu, media, network, notifications, power, privacy, stats,
    traffic, wyndow,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

const ROUNDS: usize = 15;

fn report(what: &str) {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let mut handles = 0;
    // SAFETY: valid out pointers, the structure with its size.
    let _ = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&memory) as u32,
        )
        .and_then(|()| GetProcessHandleCount(GetCurrentProcess(), &mut handles))
    };
    println!(
        "{what:<24} {:>7.2} MiB private, {handles} handles",
        memory.PrivateUsage as f64 / 1_048_576.0
    );
}

fn provider(name: &str) -> Option<Box<dyn Provider>> {
    Some(match name {
        "audio" => Box::new(audio::AudioProvider::new(32).0),
        "bluetooth" => Box::new(bluetooth::BluetoothProvider::new().0),
        "brightness" => Box::new(brightness::BrightnessProvider::new().0),
        "dnd" => Box::new(dnd::DndProvider::new().0),
        "gpu" => Box::new(gpu::GpuProvider::default()),
        "media" => Box::new(media::MediaProvider::new((32, 144)).0),
        "network" => Box::new(network::NetworkProvider::new().0),
        "notifications" => Box::new(notifications::NotificationsProvider::new(32).0),
        "power" => Box::new(power::PowerProvider::new().0),
        "camera" => Box::new(privacy::CameraProvider::new(32)),
        "stats" => Box::new(stats::StatsProvider::default()),
        "traffic" => Box::new(traffic::TrafficProvider::default()),
        "wyndow" => Box::new(wyndow::Wyndow::new().0),
        _ => return None,
    })
}

fn main() {
    // The GPU provider starts this program as its helper.
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(gpu::HELPER_ARG) {
        return gpu::run_helper(args);
    }
    let name = std::env::args().nth(1).unwrap_or_default();
    // Without it the multithreaded apartment ends with a provider's last
    // thread; `bare` as a second argument shows what that does.
    if std::env::args().nth(2).as_deref() != Some("bare") {
        // SAFETY: held until the process ends.
        if let Err(err) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } {
            println!("{err}");
        }
    }
    let (tx, rx) = mpsc::channel();
    // Nothing piles up here.
    std::thread::spawn(move || for _ in rx {});
    let config: Arc<Config> = Arc::default();
    let mut host = Host::default();
    report(&format!("{name}: start"));
    for round in 0..=ROUNDS {
        host.stop_all();
        let Some(provider) = provider(&name) else {
            println!("no such provider");
            return;
        };
        if let Err(err) = host.start(provider, tx.clone(), &config) {
            println!("{name}: {err}");
            return;
        }
        host.set_demand(&name, Demand::Visible);
        sleep(Duration::from_millis(if round == 0 { 3000 } else { 1500 }));
        if [0, 1, 2, 5, 10, 15].contains(&round) {
            report(&format!("{name}: round {round}"));
        }
    }
    host.stop_all();
    sleep(Duration::from_secs(5));
    report(&format!("{name}: stopped"));
}
