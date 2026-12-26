//! The island process.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bus;
mod config_boot;
mod crash;
#[cfg(debug_assertions)]
mod debug_keys;
#[cfg(debug_assertions)]
mod debug_pipe;
#[cfg(debug_assertions)]
mod debug_provider;
mod drop_target;
mod foreground;
mod gestures;
mod hotkeys;
mod hud;
mod icon;
mod input;
mod instance;
mod island_window;
mod keys;
mod language;
mod lock_keys;
mod logger;
mod menu;
mod monitors;
mod open_app;
mod paint;
mod phone_desk;
mod pick_files;
mod power_actions;
mod providers;
mod session;
mod sharp;
mod shelf_files;
mod system;
mod text_input;
mod tray;
mod ui;
mod update_all;
mod window;
mod winevents;

use nutch_providers::{gpu, icon_helper, updates};

fn main() {
    if std::env::args().skip(1).any(|a| a == "--version") {
        attach_parent_console();
        println!("nutch {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if std::env::args().skip(1).any(|a| a == "--print-schema") {
        attach_parent_console();
        println!("{}", nutch_core::config::Config::schema());
        return;
    }

    // The island starts itself again to ask Windows Update; see `nutch_providers::updates`.
    if std::env::args().nth(1).as_deref() == Some(updates::HELPER_ARG) {
        updates::run_helper();
        return;
    }

    // And to draw app icons; see `nutch_providers::icon_helper`.
    if std::env::args().nth(1).as_deref() == Some(icon_helper::HELPER_ARG) {
        icon_helper::run_helper();
        return;
    }

    // And to read the GPUs; see `nutch_providers::gpu`.
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(gpu::HELPER_ARG) {
        gpu::run_helper(args);
        return;
    }

    crash::wait_for_crashed();

    // A second launch hands over to the running one. The guard lives as long
    // as this process runs the island.
    // A debug build can be told to run beside another, to look at it. It neither
    // claims the place nor asks the running one for its settings.
    let beside = cfg!(debug_assertions) && std::env::var_os("NUTCH_SECOND").is_some();
    let _instance = if beside {
        None
    } else {
        let Some(instance) = instance::claim() else {
            return;
        };
        Some(instance)
    };

    // A missing log file must not stop the island from starting.
    if let Err(err) = logger::init() {
        eprintln!("nutch: logging disabled: {err}");
    }
    log::info!("nutch {} starting", env!("CARGO_PKG_VERSION"));
    crash::watch();
    match package() {
        Some(name) => log::info!("package identity: {name}"),
        None => log::info!("no package identity (see tools/dev-cert.ps1)"),
    }
    let (config, config_error) = config_boot::load();
    if let Err(err) = app::run(config, config_error) {
        log::error!("nutch stopped: {err}");
        crash::restart();
        std::process::exit(1);
    }
}

/// The sparse package this process runs with, if it is registered.
fn package() -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    let mut name = [0u16; 256];
    let mut length = name.len() as u32;
    // SAFETY: a buffer with its length. Without a package this is an error.
    let status = unsafe {
        GetCurrentPackageFullName(&mut length, Some(windows::core::PWSTR(name.as_mut_ptr())))
    };
    (status.0 == 0).then(|| String::from_utf16_lossy(&name[..length.saturating_sub(1) as usize]))
}

/// A release build has no console of its own. Borrow the caller's so `--version`
/// is visible in a terminal. Redirected output already has a handle and is kept.
fn attach_parent_console() {
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    };
    // SAFETY: neither call takes a pointer and both are valid at any time.
    unsafe {
        let has_stdout =
            GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|h| !h.is_invalid() && !h.0.is_null());
        if !has_stdout {
            // Fails when there is no parent console; there is nowhere to print then.
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
