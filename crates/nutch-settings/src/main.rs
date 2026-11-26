//! The settings app. A separate process that edits the YAML file; it exits when
//! its window closes. The island picks the changes up by watching the file.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod controls;
mod document;
mod pages;
mod system;
mod theme;

use std::path::PathBuf;

use nutch_core::config::file;

/// The window title, also how a second launch finds the first.
pub const TITLE: &str = "Nutch settings";

fn main() -> eframe::Result {
    if std::env::args().skip(1).any(|a| a == "--version") {
        println!("nutch-settings {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let Some(_instance) = system::claim_instance(TITLE) else {
        return Ok(());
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
