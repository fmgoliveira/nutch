//! The Appearance, Behavior, Monitors and About pages.

use eframe::egui::{self, ComboBox, Grid, Ui};
use nutch_core::config::{AppMode, AppRule, Config};

use crate::controls::{choice, duration, hotkey, number, toggle};
use crate::system::{self, Monitor, Usage};

fn grid(ui: &mut Ui, id: &str, rows: impl FnOnce(&mut Ui)) {
    Grid::new(id)
        .num_columns(2)
        .spacing([24.0, 10.0])
        .show(ui, rows);
}

pub fn appearance(ui: &mut Ui, config: &mut Config) {
    let a = &mut config.appearance;
    grid(ui, "appearance", |ui| {
        choice(ui, "Shape", &mut a.shape);
        number(ui, "Offset from the top", &mut a.offset_top, 4.0..=6.0);
        choice(ui, "Surface", &mut a.surface);

        ui.label("Accent");
        ui.horizontal(|ui| {
            let mut system = a.accent == "system";
            if ui.checkbox(&mut system, "Windows accent").changed() {
                a.accent = if system { "system" } else { "#4C9AFF" }.to_owned();
            }
            if !system {
                ui.add(egui::TextEdit::singleline(&mut a.accent).desired_width(90.0));
            }
        });
        ui.end_row();

        toggle(ui, "Tint from album art", &mut a.media_tint);
        number(ui, "Motion scale", &mut a.motion_scale, 0.5..=2.0);
        choice(ui, "Reduced motion", &mut a.reduced_motion);
    });
}

pub fn behavior(
    ui: &mut Ui,
    config: &mut Config,
    capturing: &mut Option<&'static str>,
    autostart: &mut bool,
) {
    let b = &mut config.behavior;
    grid(ui, "behavior", |ui| {
        ui.label("Start with Windows");
        if ui.checkbox(autostart, "").changed()
            && let Err(err) = system::set_autostart(*autostart)
        {
            log::warn!("autostart: {err}");
            *autostart = system::autostart();
        }
        ui.end_row();

        choice(ui, "Open on", &mut b.open_on);
        duration(ui, "Hover delay", &mut b.hover_delay, 2000);
        duration(ui, "Collapse delay", &mut b.collapse_delay, 2000);
        hotkey(ui, "Open hotkey", &mut b.open_hotkey, capturing);
        hotkey(ui, "Stash hotkey", &mut b.stash_hotkey, capturing);
        toggle(ui, "Ghost mode", &mut b.ghost.enabled);
        choice(ui, "Ghost modifier", &mut b.ghost.modifier);
        toggle(ui, "Ghost while dragging", &mut b.drag_through);
        toggle(ui, "Hide in fullscreen", &mut b.hide_in_fullscreen);
        toggle(ui, "Reveal at the top edge", &mut b.edge_reveal);
        choice(ui, "Wheel on the island", &mut b.scroll.compact);
        choice(ui, "Wheel when open", &mut b.scroll.expanded);
    });

    ui.add_space(16.0);
    ui.strong("App rules");
    ui.label("While a listed program is in front.");
    let mut removed = None;
    for (index, rule) in b.app_rules.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut rule.exe)
                    .hint_text("program.exe")
                    .desired_width(200.0),
            );
            ui.push_id(index, |ui| {
                Grid::new("rule").num_columns(2).show(ui, |ui| {
                    choice(ui, "Mode", &mut rule.mode);
                });
            });
            if ui.button("Remove").clicked() {
                removed = Some(index);
            }
        });
    }
    if let Some(index) = removed {
        b.app_rules.remove(index);
    }
    if ui.button("Add rule").clicked() {
        b.app_rules.push(AppRule {
            exe: String::new(),
            mode: AppMode::Hide,
        });
    }
}

/// A dropdown of profile names for one key of `monitors`. With `default`,
/// choosing it removes the key.
fn profile_row(ui: &mut Ui, config: &mut Config, label: &str, key: &str, default: Option<&str>) {
    ui.label(label);
    let current = config.monitors.get(key).cloned();
    let shown = current
        .clone()
        .or_else(|| default.map(str::to_owned))
        .unwrap_or_default();
    let names: Vec<String> = config.profiles.keys().cloned().collect();
    ComboBox::from_id_salt(key)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            if let Some(default) = default
                && ui.selectable_label(current.is_none(), default).clicked()
            {
                config.monitors.remove(key);
            }
            for name in names {
                if ui
                    .selectable_label(current.as_ref() == Some(&name), &name)
                    .clicked()
                {
                    config.monitors.insert(key.to_owned(), name);
                }
            }
        });
    ui.end_row();
}

pub fn monitors(ui: &mut Ui, config: &mut Config, detected: &[Monitor]) {
    grid(ui, "defaults", |ui| {
        profile_row(ui, config, "Primary monitor", "primary", None);
        profile_row(ui, config, "Other monitors", "*", None);
    });
    ui.add_space(16.0);
    ui.strong("Detected monitors");
    grid(ui, "detected", |ui| {
        for monitor in detected {
            let label = format!(
                "{}  {}\u{d7}{}{}",
                monitor.device.trim_start_matches(r"\\.\"),
                monitor.width,
                monitor.height,
                if monitor.primary { "  (primary)" } else { "" }
            );
            let default = if monitor.primary {
                "as primary"
            } else {
                "as other monitors"
            };
            profile_row(ui, config, &label, &monitor.device, Some(default));
        }
    });
}

pub fn about(ui: &mut Ui, usage: Option<Usage>) {
    ui.label(format!("Nutch {}", env!("CARGO_PKG_VERSION")));
    ui.add_space(12.0);
    ui.strong("Island process");
    match usage {
        Some(usage) => grid(ui, "usage", |ui| {
            ui.label("Private memory");
            ui.label(format!("{:.1} MB", usage.private_bytes as f64 / 1048576.0));
            ui.end_row();
            ui.label("CPU");
            ui.label(match usage.cpu_percent {
                Some(percent) => format!("{percent:.2} %"),
                None => "measuring\u{2026}".to_owned(),
            });
            ui.end_row();
        }),
        None => {
            ui.label("Nutch is not running.");
        }
    }
}
