//! The Appearance, Behavior, Monitors and About pages.

use eframe::egui::{
    self, Align2, ComboBox, CornerRadius, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};
use nutch_core::config::{AppMode, AppRule, Config, Shape};

use crate::controls::{
    card, choice, choice_control, divider, duration, hotkey, link, number, row, section, switch,
    toggle,
};
use crate::fields::typed;
use crate::system::{self, Monitor, Usage};
use crate::theme::{self, card_radius, palette};

/// A drawing of the island as these settings shape it.
fn preview(ui: &mut Ui, config: &Config) {
    let p = palette();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(card_radius()), p.accent_tile);
    painter.rect_stroke(
        rect,
        CornerRadius::same(card_radius()),
        Stroke::new(1.0, p.stroke),
        StrokeKind::Inside,
    );
    let notch = config.appearance.shape == Shape::Notch;
    let top = rect.top()
        + if notch {
            0.0
        } else {
            config.appearance.offset_top
        };
    let island =
        egui::Rect::from_min_size(egui::pos2(rect.center().x - 150.0, top), vec2(300.0, 36.0));
    let radius = if notch {
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 18,
            se: 18,
        }
    } else {
        CornerRadius::same(18)
    };
    let fill = nutch_core::tokens::get().color.glass.fallback.channels();
    painter.rect_filled(
        island,
        radius,
        egui::Color32::from_rgb(fill.0, fill.1, fill.2),
    );
    let y = island.center().y;
    for (index, width) in [16.0, 6.0, 6.0].into_iter().enumerate() {
        let x = island.left() + 16.0 + [0.0, 21.0, 32.0][index];
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, y - 3.0), vec2(width, 6.0)),
            3.0,
            if index == 0 { p.ink } else { p.track },
        );
    }
    painter.text(
        island.center(),
        Align2::CENTER_CENTER,
        "12:34",
        theme::semibold(13.0),
        p.ink,
    );
    painter.text(
        egui::pos2(island.right() - 16.0, y),
        Align2::RIGHT_CENTER,
        "\u{E701}  \u{E702}",
        theme::icon(13.0),
        p.dim,
    );
}

pub fn appearance(ui: &mut Ui, config: &mut Config) {
    preview(ui, config);
    let a = &mut config.appearance;
    section(ui, "Island", |ui| {
        choice(
            ui,
            '\u{E8A9}',
            "Shape",
            "A floating pill, or attached to the screen edge",
            &mut a.shape,
        );
        divider(ui);
        number(
            ui,
            '\u{E74A}',
            "Distance from the top",
            "For the floating pill, in pixels",
            &mut a.offset_top,
            0.0..=32.0,
            1.0,
        );
        divider(ui);
        number(
            ui,
            '\u{E8E2}',
            "Spacing",
            "Between the items of the closed island, in pixels",
            &mut a.spacing,
            0.0..=32.0,
            1.0,
        );
        divider(ui);
        choice(
            ui,
            '\u{E727}',
            "Surface",
            "Auto turns solid on battery saver",
            &mut a.surface,
        );
        divider(ui);
        choice(
            ui,
            '\u{E771}',
            "Theme",
            "Dark or light glass, calm hyperglass, solid graphite or OLED black",
            &mut a.theme,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E81E}',
            "Shadow",
            "A soft shadow under the island",
            &mut a.shadow,
        );
    });
    section(ui, "Color", |ui| {
        row(
            ui,
            '\u{E790}',
            "Accent",
            "Marks what is on or active",
            |ui| {
                let mut system = a.accent == "system";
                if !system {
                    ui.add(egui::TextEdit::singleline(&mut a.accent).desired_width(80.0));
                    ui.add_space(8.0);
                }
                if switch(ui, &mut system).changed() {
                    a.accent = if system { "system" } else { "#4C9AFF" }.to_owned();
                }
                ui.label(RichText::new("Use Windows accent").color(palette().dim));
            },
        );
        divider(ui);
        toggle(
            ui,
            '\u{E8D6}',
            "Tint from album art",
            "While something plays",
            &mut a.media_tint,
        );
        divider(ui);
        // Shown in percent; written only when moved.
        let before = (a.tint_amount * 100.0).round();
        let mut percent = before;
        number(
            ui,
            '\u{E706}',
            "Tint strength",
            "How much of the album color the island takes, in percent",
            &mut percent,
            0.0..=60.0,
            1.0,
        );
        if percent != before {
            a.tint_amount = percent / 100.0;
        }
        divider(ui);
        toggle(
            ui,
            '\u{E790}',
            "Accent from album art",
            "Switches and highlights follow the album color too",
            &mut a.media_tint_accent,
        );
    });
    section(ui, "Motion", |ui| {
        number(
            ui,
            '\u{E916}',
            "Speed",
            "Higher is slower",
            &mut a.motion_scale,
            0.5..=2.0,
            0.1,
        );
        divider(ui);
        choice(
            ui,
            '\u{E7B3}',
            "Reduced motion",
            "Auto follows Windows",
            &mut a.reduced_motion,
        );
    });
    section(ui, "Design tokens", |ui| tokens(ui, &mut a.tokens));
}

/// Overrides of `docs/design/tokens.yaml` by dotted key.
fn tokens(ui: &mut Ui, overrides: &mut nutch_core::tokens::Overrides) {
    let mut change = None;
    for (key, value) in overrides.iter() {
        ui.push_id(key, |ui| {
            row(ui, '\u{E8EC}', key, "", |ui| {
                let trash = RichText::new('\u{E74D}').font(theme::icon(14.0));
                if ui.button(trash).on_hover_text("Remove").clicked() {
                    change = Some((key.clone(), None));
                }
                let mut new = value.clone();
                typed(ui, "value", &mut new, 140.0, ToString::to_string, |text| {
                    serde_yaml_ng::from_str(text).ok()
                });
                if new != *value {
                    change = Some((key.clone(), Some(new)));
                }
            });
        });
        divider(ui);
    }
    match change {
        Some((key, Some(value))) => {
            overrides.insert(key, value);
        }
        Some((key, None)) => {
            overrides.remove(&key);
        }
        None => {}
    }
    row(
        ui,
        '\u{E710}',
        "Override a token",
        "By its dotted key",
        |ui| {
            let id = ui.make_persistent_id("new token");
            let mut key = ui
                .data_mut(|data| data.get_temp::<String>(id))
                .unwrap_or_default();
            let known = current(&key);
            if ui
                .add_enabled(known.is_some(), egui::Button::new("Add"))
                .clicked()
                && let Some(value) = known
            {
                overrides.insert(std::mem::take(&mut key), value);
            }
            ui.add(
                egui::TextEdit::singleline(&mut key)
                    .hint_text("key")
                    .desired_width(220.0),
            );
            ui.data_mut(|data| data.insert_temp(id, key));
        },
    );
}

/// The default of a token, if there is one of that dotted key.
fn current(key: &str) -> Option<serde_json::Value> {
    let embedded = include_str!("../../../docs/design/tokens.yaml");
    let mut value: serde_json::Value = serde_yaml_ng::from_str(embedded).ok()?;
    for part in key.split('.') {
        value = value.get_mut(part)?.take();
    }
    (!value.is_object()).then_some(value)
}

pub fn behavior(
    ui: &mut Ui,
    config: &mut Config,
    capturing: &mut Option<&'static str>,
    autostart: &mut bool,
) {
    let b = &mut config.behavior;
    section(ui, "Startup", |ui| {
        row(ui, '\u{E7E8}', "Start with Windows", "", |ui| {
            if switch(ui, autostart).changed()
                && let Err(err) = system::set_autostart(*autostart)
            {
                log::warn!("autostart: {err}");
                *autostart = system::autostart();
            }
        });
    });
    section(ui, "Opening", |ui| {
        choice(
            ui,
            '\u{E962}',
            "Open on",
            "A click always opens",
            &mut b.open_on,
        );
        divider(ui);
        duration(
            ui,
            '\u{E916}',
            "Hover delay",
            "Rest time before it opens",
            &mut b.hover_delay,
            2000,
        );
        divider(ui);
        duration(
            ui,
            '\u{E916}',
            "Close delay",
            "After the pointer leaves",
            &mut b.collapse_delay,
            2000,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E740}',
            "Stay open when the island shrinks",
            "When it gets shorter under a still pointer; moving or clicking below it lets go",
            &mut b.keep_open_on_shrink,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E7ED}',
            "Popups during Do not disturb",
            "Windows' banners stay away but notifications still pop up in Nutch; a right click on the bell flips it and is remembered",
            &mut b.dnd_popups,
        );
        divider(ui);
        hotkey(ui, '\u{E765}', "Open hotkey", &mut b.open_hotkey, capturing);
    });
    section(ui, "Getting out of the way", |ui| {
        toggle(
            ui,
            '\u{E7B3}',
            "Ghost mode",
            "Hold the key over the island to click through it",
            &mut b.ghost.enabled,
        );
        divider(ui);
        choice(ui, '\u{E765}', "Ghost key", "", &mut b.ghost.modifier);
        divider(ui);
        toggle(
            ui,
            '\u{E7C2}',
            "Ghost while dragging",
            "",
            &mut b.drag_through,
        );
        divider(ui);
        hotkey(
            ui,
            '\u{E74A}',
            "Stash hotkey",
            &mut b.stash_hotkey,
            capturing,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E740}',
            "Hide in fullscreen",
            "",
            &mut b.hide_in_fullscreen,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E70E}',
            "Reveal at the top edge",
            "Brings a hidden island back",
            &mut b.edge_reveal,
        );
        divider(ui);
        duration(
            ui,
            '\u{E916}',
            "Push time",
            "How long to push the edge to pull out a stashed island",
            &mut b.reveal_delay,
            1500,
        );
    });
    section(ui, "Popups and media", |ui| {
        let lock = &mut config.activities.keyboard_lock_keys.enabled;
        let mut shown = lock.unwrap_or(true);
        row(
            ui,
            '\u{E72E}',
            "Lock key popups",
            "Caps Lock, Num Lock and Insert",
            |ui| {
                if switch(ui, &mut shown).changed() {
                    *lock = Some(shown);
                }
            },
        );
        divider(ui);
        toggle(
            ui,
            '\u{E769}',
            "Pause other players",
            "When one starts playing",
            &mut config.widgets.media.pause_others,
        );
    });
    let b = &mut config.behavior;
    section(ui, "Scrolling", |ui| {
        choice(
            ui,
            '\u{E8CB}',
            "Wheel on the island",
            "",
            &mut b.scroll.compact,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E8CB}',
            "Invert the wheel",
            "Towards you goes to the next page or workspace",
            &mut b.scroll.invert,
        );
        divider(ui);
        choice(
            ui,
            '\u{E8CB}',
            "Wheel when open",
            "",
            &mut b.scroll.expanded,
        );
    });
    section(ui, "App rules", |ui| {
        let mut removed = None;
        for (index, rule) in b.app_rules.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(40.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut rule.exe)
                            .hint_text("program.exe")
                            .desired_width(220.0)
                            .margin(vec2(8.0, 6.0)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let trash = RichText::new('\u{E74D}').font(theme::icon(14.0));
                        if ui.button(trash).on_hover_text("Remove").clicked() {
                            removed = Some(index);
                        }
                        choice_control(ui, "mode", &mut rule.mode);
                    });
                });
            });
            divider(ui);
        }
        if let Some(index) = removed {
            b.app_rules.remove(index);
        }
        row(
            ui,
            '\u{E71D}',
            "Per program",
            "What the island does while one is in front",
            |ui| {
                if ui.button("Add rule").clicked() {
                    b.app_rules.push(AppRule {
                        exe: String::new(),
                        mode: AppMode::Hide,
                    });
                }
            },
        );
    });
}

/// A dropdown of profile names for one key of `monitors`. With `default`,
/// choosing it removes the key.
fn profile_row(
    ui: &mut Ui,
    config: &mut Config,
    label: &str,
    help: &str,
    key: &str,
    default: Option<&str>,
) {
    let current = config.monitors.get(key).cloned();
    let shown = current
        .clone()
        .or_else(|| default.map(str::to_owned))
        .unwrap_or_default();
    let names: Vec<String> = config.profiles.keys().cloned().collect();
    row(ui, '\u{E7F4}', label, help, |ui| {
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
    });
}

pub fn monitors(ui: &mut Ui, config: &mut Config, detected: &[Monitor]) {
    section(ui, "Defaults", |ui| {
        profile_row(ui, config, "Primary monitor", "", "primary", None);
        divider(ui);
        profile_row(ui, config, "Other monitors", "", "*", None);
    });
    section(ui, "Detected monitors", |ui| {
        for (index, monitor) in detected.iter().enumerate() {
            if index > 0 {
                divider(ui);
            }
            let name = monitor.device.trim_start_matches(r"\\.\");
            let size = format!(
                "{} \u{d7} {}{}",
                monitor.width,
                monitor.height,
                if monitor.primary { ", primary" } else { "" }
            );
            let default = if monitor.primary {
                "as primary"
            } else {
                "as other monitors"
            };
            profile_row(ui, config, name, &size, &monitor.device, Some(default));
        }
    });
}

fn stat(ui: &mut Ui, caption: &str, value: &str) {
    card(ui, |ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(caption).small().color(palette().dim));
        ui.label(RichText::new(value).font(theme::semibold(24.0)));
        ui.add_space(6.0);
    });
}

/// Returns whether the page of Nutch's updates was asked for.
pub fn about(ui: &mut Ui, usage: Option<Usage>) -> bool {
    let updates = section(ui, "", |ui| {
        row(
            ui,
            '\u{E946}',
            "Nutch",
            concat!("Version ", env!("CARGO_PKG_VERSION")),
            |_| {},
        );
        divider(ui);
        link(
            ui,
            '\u{E895}',
            "Updates",
            "Check now, and how often Nutch looks",
        )
        .clicked()
    });
    ui.add_space(10.0);
    ui.label(RichText::new("Island process").font(theme::semibold(14.0)));
    let Some(usage) = usage else {
        card(ui, |ui| {
            ui.label("Nutch is not running.");
        });
        return updates;
    };
    ui.columns(2, |columns| {
        let memory = format!("{:.1} MB", usage.private_bytes as f64 / 1048576.0);
        stat(&mut columns[0], "Private memory", &memory);
        let cpu = usage.cpu_percent.map_or_else(
            || "\u{2026}".to_owned(),
            |percent| format!("{percent:.2} %"),
        );
        stat(&mut columns[1], "CPU", &cpu);
    });
    updates
}
