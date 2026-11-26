//! The window: a list of pages on the left, the page on the right.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32};
use nutch_core::config::file::Watcher;
use nutch_core::tokens::{self, Rgb};

use crate::document::Document;
use crate::pages;
use crate::system::{self, Monitor, Sampler, Usage};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Appearance,
    Behavior,
    Monitors,
    About,
}

const PAGES: [(Page, &str); 4] = [
    (Page::Appearance, "Appearance"),
    (Page::Behavior, "Behavior"),
    (Page::Monitors, "Monitors"),
    (Page::About, "About"),
];

/// How often the About page reads the island process.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);

pub struct Settings {
    document: Document,
    page: Page,
    capturing: Option<&'static str>,
    autostart: bool,
    monitors: Vec<Monitor>,
    sampler: Sampler,
    usage: Option<Usage>,
    sampled: Option<Instant>,
    /// Set when the file changes on disk.
    changed: Receiver<()>,
    _watcher: Option<Watcher>,
    /// The warning about comments was dismissed.
    warned: bool,
}

fn color(rgb: Rgb, opacity: f32) -> Color32 {
    let (r, g, b) = rgb.channels();
    Color32::from_rgba_unmultiplied(r, g, b, (opacity * 255.0).round() as u8)
}

/// Dark, with the colors of the island.
fn visuals() -> egui::Visuals {
    let t = tokens::get();
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(color(t.color.ink.primary, 1.0));
    // Mostly the tint, so that the system backdrop still shows.
    visuals.panel_fill = color(t.color.glass.tint, t.color.glass.tint_opacity);
    visuals.window_fill = color(t.color.glass.fallback, 1.0);
    visuals.extreme_bg_color = color(t.color.glass.fallback, 1.0);
    if let Some(accent) = system::accent() {
        visuals.selection.bg_fill = color(accent, t.color.accent_tile_opacity);
    }
    visuals
}

impl Settings {
    pub fn new(context: &eframe::CreationContext, path: PathBuf) -> Self {
        context.egui_ctx.set_visuals(visuals());
        system::apply_backdrop(context);
        if let Err(err) = nutch_core::config::file::prepare(&path) {
            log::warn!("cannot prepare {}: {err}", path.display());
        }
        let document = Document::open(path);
        let (tx, changed) = mpsc::channel();
        let repaint = context.egui_ctx.clone();
        let watcher = Watcher::new(document.path.clone(), document.config.clone(), move |_| {
            // The receiver only goes away on shutdown.
            let _ = tx.send(());
            repaint.request_repaint();
        })
        .ok();
        Self {
            document,
            page: Page::Appearance,
            capturing: None,
            autostart: system::autostart(),
            monitors: system::monitors(),
            sampler: Sampler::default(),
            usage: None,
            sampled: None,
            changed,
            _watcher: watcher,
            warned: false,
        }
    }

    fn sample(&mut self, ctx: &egui::Context) {
        if self.page != Page::About {
            self.sampled = None;
            return;
        }
        if self.sampled.is_none_or(|at| at.elapsed() >= SAMPLE_EVERY) {
            self.usage = self.sampler.sample();
            self.sampled = Some(Instant::now());
        }
        ctx.request_repaint_after(SAMPLE_EVERY);
    }
}

impl eframe::App for Settings {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // An outside edit replaces what is shown. Our own writes come back as
        // the same config.
        if self.changed.try_iter().count() > 0 {
            self.document.reload();
        }
        self.sample(&ctx);

        egui::Panel::left("pages").resizable(false).show(ui, |ui| {
            ui.add_space(8.0);
            for (page, name) in PAGES {
                ui.selectable_value(&mut self.page, page, name);
            }
        });
        egui::CentralPanel::default_margins().show(ui, |ui| {
            if let Some(error) = &self.document.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
                if ui.button("Reload the file").clicked() {
                    self.document.reload();
                }
                ui.separator();
            }
            if self.document.has_comments && !self.warned {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Your config has comments. Saving from here drops them.",
                    );
                    if ui.button("Understood").clicked() {
                        self.warned = true;
                    }
                });
                ui.separator();
            }
            // Nothing can be changed until the warning is read.
            let locked = self.document.has_comments && !self.warned;
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if locked && self.page != Page::About {
                        ui.disable();
                    }
                    let config = &mut self.document.config;
                    match self.page {
                        Page::Appearance => pages::appearance(ui, config),
                        Page::Behavior => {
                            pages::behavior(ui, config, &mut self.capturing, &mut self.autostart);
                        }
                        Page::Monitors => pages::monitors(ui, config, &self.monitors),
                        Page::About => pages::about(ui, self.usage),
                    }
                });
        });

        // A rule without a program is still being typed.
        let incomplete = self
            .document
            .config
            .behavior
            .app_rules
            .iter()
            .any(|rule| rule.exe.is_empty());
        if !incomplete && let Some(wait) = self.document.save_when_settled(Instant::now()) {
            ctx.request_repaint_after(wait);
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            self.document.save();
        }
    }
}
