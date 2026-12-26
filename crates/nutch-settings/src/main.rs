//! The settings app. A separate process that edits the YAML file; it exits when
//! its window closes. The island picks the changes up by watching the file.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activities;
mod app;
mod claude;
mod controls;
mod document;
mod fields;
mod layout;
mod pages;
mod phone;
mod phone_link;
mod system;
mod theme;
mod widgets;

use std::path::PathBuf;

use nutch_core::config::file;

/// The window title, also how a second launch finds the first.
pub const TITLE: &str = "Nutch settings";

fn main() -> eframe::Result {
    if std::env::args().skip(1).any(|a| a == "--version") {
        println!("nutch-settings {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // The uninstallers run this, so that Claude Code keeps no hook to Nutch.
    if std::env::args().nth(1).as_deref() == Some("--disconnect-claude") {
        if let Err(err) = claude::disconnect() {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    // A debug build started on a given page, to look at it, may run beside an
    // open window.
    let looking = cfg!(debug_assertions) && std::env::var_os("NUTCH_SETTINGS_PAGE").is_some();
    let _instance = match system::claim_instance(TITLE) {
        None if !looking => return Ok(()),
        instance => instance,
    };
    let path = file::path().unwrap_or_else(|| PathBuf::from("config.yaml"));
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([880.0, 640.0])
            .with_min_inner_size([720.0, 480.0])
            // So that the system backdrop shows through.
            .with_transparent(true),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(|context| Ok(Box::new(app::Settings::new(context, path)))),
    )
}
