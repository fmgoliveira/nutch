//! The Widgets page: a list that opens a page per widget or view, for the
//! `widgets.<name>` blocks, the script widgets and the hook endpoint. A new
//! block gets a page of its own in [`SUBS`], not a card on another's.

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui::{self, RichText, Ui};
use nutch_core::config::{Auto, Config, Location, Place, Script, Slot, View, Widgets};
use nutch_core::duration::Dur;
use nutch_core::weather::{Found, places, search_url};

use crate::claude;
use crate::controls::{choice, choice_control, divider, link, row, section, switch, toggle};
use crate::fields::{duration, levels, list, note, split, text, typed};
use crate::theme;

/// The widgets that can be left off the closed island.
const HIDEABLE: [(&str, &str, char); 14] = [
    ("call", "Call timer", '\u{E717}'),
    ("privacy", "Privacy dots", '\u{E722}'),
    ("timer", "Timer", '\u{E916}'),
    ("shelf", "File shelf", '\u{E7B8}'),
    ("workspaces", "Workspaces", '\u{E8A9}'),
    ("media", "Media bars", '\u{E8D6}'),
    ("clock", "Clock", '\u{E823}'),
    ("claude", "Claude usage", '\u{E99A}'),
    ("cpu", "CPU ring", '\u{EEA1}'),
    ("ram", "RAM ring", '\u{EEA0}'),
    ("wifi", "Wi-Fi", '\u{E701}'),
    ("bluetooth", "Bluetooth", '\u{E702}'),
    ("language", "Keyboard language", '\u{E765}'),
    ("battery", "Battery", '\u{E83F}'),
];

type Search = Receiver<Result<Vec<Found>, String>>;

#[derive(Default)]
pub struct State {
    /// The page that is open; none is the list of them.
    pub open: Option<Sub>,
    /// The page was opened from elsewhere, to be shown from its top.
    pub to_top: bool,
    query: String,
    /// A search under way.
    waiting: Option<Search>,
    found: Vec<Found>,
    message: String,
    alias: String,
    /// A keyboard name typed for a new layout label.
    keyboard: String,
    /// Whether Claude Code has Nutch's hooks; read once, then after a button.
    connected: Option<bool>,
    /// Why the last try failed.
    claude_error: String,
}

impl State {
    /// With a page open already.
    pub fn at(open: Option<Sub>) -> Self {
        Self {
            open,
            ..Self::default()
        }
    }
}

/// The file shelf.
fn shelf(ui: &mut Ui, widgets: &mut Widgets) {
    let shelf = &mut widgets.shelf;
    row(
        ui,
        '\u{E7B8}',
        "Catch distance",
        "Pixels around the island; 0 is over it",
        |ui| {
            ui.add(egui::DragValue::new(&mut shelf.radius).range(0.0..=100.0));
        },
    );
    divider(ui);
    toggle(
        ui,
        '\u{E74E}',
        "Keep it across restarts",
        "",
        &mut shelf.persist,
    );
    divider(ui);
    choice(
        ui,
        '\u{E8DE}',
        "Leaves when dragged out",
        "Only when moved, always, or never",
        &mut shelf.remove_on_drag_out,
    );
    divider(ui);
    row(
        ui,
        '\u{E71D}',
        "Most files",
        "The oldest leave first",
        |ui| {
            ui.add(egui::DragValue::new(&mut shelf.max_items).range(1..=200));
        },
    );
    divider(ui);
    row(
        ui,
        '\u{EDA2}',
        "Room for saved files",
        "MB, for images and attachments",
        |ui| {
            ui.add(egui::DragValue::new(&mut shelf.max_saved_mb).range(0..=100_000));
        },
    );
}

/// Call mode: what counts as a call and how to mute.
fn call(ui: &mut Ui, widgets: &mut Widgets) {
    let call = &mut widgets.call;
    toggle(
        ui,
        '\u{E717}',
        "Call mode",
        "A timer and a mute button while an app of the list uses the microphone",
        &mut call.enabled,
    );
    divider(ui);
    row(ui, '\u{E71D}', "Call apps", "Programs, with commas", |ui| {
        list(ui, "call apps", &mut call.apps, 300.0);
    });
    divider(ui);
    row(ui, '\u{E711}', "Never", "Programs, with commas", |ui| {
        list(ui, "call ignore", &mut call.ignore, 300.0);
    });
    divider(ui);
    duration(
        ui,
        '\u{E916}',
        "Starts after",
        "Of microphone use",
        &mut call.start_after,
    );
    divider(ui);
    duration(
        ui,
        '\u{E916}',
        "Ends after",
        "Without it",
        &mut call.end_after,
    );
    divider(ui);
    text(
        ui,
        '\u{E765}',
        "Mute hotkey",
        "Such as Ctrl+Alt+M",
        &mut call.mute_hotkey,
        160.0,
    );
    divider(ui);
    choice(
        ui,
        '\u{E765}',
        "Hotkey works",
        "In a call, or always",
        &mut call.hotkey_scope,
    );
    divider(ui);
    toggle(ui, '\u{E916}', "Show the timer", "", &mut call.show_timer);
    divider(ui);
    choice(
        ui,
        '\u{E916}',
        "Position",
        "Where the chip sits in the closed island",
        &mut call.slot,
    );
}

/// The camera and microphone dots.
fn privacy(ui: &mut Ui, widgets: &mut Widgets) {
    let privacy = &mut widgets.privacy;
    toggle(
        ui,
        '\u{E722}',
        "Camera",
        "A green dot while an app uses it",
        &mut privacy.camera,
    );
    divider(ui);
    toggle(
        ui,
        '\u{E720}',
        "Microphone",
        "An amber dot while an app uses it; in a call, the call timer stands for it",
        &mut privacy.microphone,
    );
    divider(ui);
    row(
        ui,
        '\u{E711}',
        "Never",
        "App names as shown, or programs like obs64.exe; with commas",
        |ui| {
            list(ui, "privacy ignore", &mut privacy.ignore, 300.0);
        },
    );
    divider(ui);
    choice(
        ui,
        '\u{E8A9}',
        "Position",
        "Unless the Layout page places them",
        &mut privacy.slot,
    );
}

fn screenshots(ui: &mut Ui, widgets: &mut Widgets) {
    let shots = &mut widgets.screenshots;
    toggle(
        ui,
        '\u{E722}',
        "Show new screenshots",
        "Drag one out of the popup, or click to put it on the shelf",
        &mut shots.enabled,
    );
    divider(ui);
    text(
        ui,
        '\u{E8B7}',
        "Folder",
        "Where they are saved; empty for Windows' own",
        &mut shots.folder,
        300.0,
    );
}

fn timer(ui: &mut Ui, widgets: &mut Widgets) {
    let timer = &mut widgets.timer;
    toggle(
        ui,
        '\u{E916}',
        "Timer",
        "The Timer view, and the time left beside the clock",
        &mut timer.enabled,
    );
    divider(ui);
    row(
        ui,
        '\u{E916}',
        "Presets",
        "Up to four, such as 5m, 1h",
        |ui| {
            typed(
                ui,
                "timer presets",
                &mut timer.presets,
                220.0,
                |presets| {
                    let words: Vec<String> = presets.iter().map(Dur::to_string).collect();
                    words.join(", ")
                },
                |text| {
                    let presets: Option<Vec<Dur>> = split(text)
                        .iter()
                        .map(|word| Dur::parse(word).ok())
                        .collect();
                    presets.filter(|presets| presets.len() <= 4)
                },
            );
        },
    );
    divider(ui);
    duration(ui, '\u{E708}', "Focus for", "", &mut timer.focus);
    divider(ui);
    duration(ui, '\u{EC32}', "Break of", "", &mut timer.rest);
    divider(ui);
    toggle(
        ui,
        '\u{E708}',
        "Do not disturb during focus",
        "It goes back to what it was afterwards",
        &mut timer.focus_dnd,
    );
    divider(ui);
    toggle(ui, '\u{E767}', "Sound at the end", "", &mut timer.sound);
}

/// Claude Code's sessions: the rows, and the hooks that feed them.
fn sessions(ui: &mut Ui, config: &mut Config, state: &mut State) {
    let settings = &mut config.widgets.claude.sessions;
    toggle(
        ui,
        '\u{E756}',
        "Show sessions",
        "What each Claude Code session is doing",
        &mut settings.enabled,
    );
    divider(ui);
    row(ui, '\u{E8FD}', "Rows", "At most", |ui| {
        ui.add(egui::DragValue::new(&mut settings.max_rows).range(1..=4));
    });
    divider(ui);
    duration(
        ui,
        '\u{E916}',
        "Forget after",
        "A session silent this long leaves; at least 1m",
        &mut settings.stale_after,
    );
    divider(ui);
    let connected = *state.connected.get_or_insert_with(claude::connected);
    let help = if connected {
        "Its settings.json has Nutch's hooks"
    } else {
        "Adds hooks to its settings.json, after a backup"
    };
    row(ui, '\u{E99A}', "Claude Code", help, |ui| {
        let label = if connected {
            "Disconnect"
        } else {
            "Connect Claude Code"
        };
        if ui.button(label).clicked() {
            let result = if connected {
                claude::disconnect()
            } else {
                claude::connect(config.hooks.port)
            };
            match result {
                Ok(()) => {
                    state.claude_error.clear();
                    // The hooks have nobody to talk to otherwise.
                    config.hooks.enabled |= !connected;
                }
                Err(err) => state.claude_error = err,
            }
            state.connected = None;
        }
    });
    if !state.claude_error.is_empty() {
        note(ui, &state.claude_error);
    }
}

fn search(ctx: egui::Context, query: String) -> Search {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .user_agent(concat!("Nutch/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        let found = agent
            .get(search_url(&query))
            .call()
            .and_then(|mut response| response.body_mut().read_to_string())
            .map_err(|err| format!("The search failed: {err}"))
            .and_then(|body| places(&body).ok_or_else(|| "The answer cannot be read".to_owned()));
        // The page may have been closed.
        let _ = tx.send(found);
        ctx.request_repaint();
    });
    rx
}

fn weather(ui: &mut Ui, w: &mut Widgets, state: &mut State) {
    let weather = &mut w.weather;
    choice(ui, '\u{E9CA}', "Units", "", &mut weather.units);
    divider(ui);
    duration(
        ui,
        '\u{E916}',
        "Refresh every",
        "At least 1m",
        &mut weather.interval,
    );
    divider(ui);
    let auto = matches!(weather.location, Location::Auto(_));
    let help = match &weather.location {
        Location::Auto(_) => "Found by Windows".to_owned(),
        Location::Place(place) => {
            format!("{} ({:.2}, {:.2})", place.name, place.lat, place.lon)
        }
    };
    row(ui, '\u{E707}', "Location", &help, |ui| {
        if !auto && ui.button("Find automatically").clicked() {
            weather.location = Location::Auto(Auto::Auto);
        }
    });
    divider(ui);
    row(ui, '\u{E721}', "Set a place", "Search by name", |ui| {
        let busy = state.waiting.is_some();
        let clicked = ui.add_enabled(!busy, egui::Button::new("Search")).clicked();
        let entered = ui
            .add(
                egui::TextEdit::singleline(&mut state.query)
                    .hint_text("city")
                    .desired_width(180.0),
            )
            .lost_focus()
            && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if (clicked || entered) && !busy && !state.query.trim().is_empty() {
            state.found.clear();
            state.message = "Searching\u{2026}".to_owned();
            state.waiting = Some(search(ui.ctx().clone(), state.query.clone()));
        }
    });
    if let Some(waiting) = &state.waiting
        && let Ok(answer) = waiting.try_recv()
    {
        state.waiting = None;
        match answer {
            Ok(found) => {
                state.message = if found.is_empty() {
                    "Nothing by that name".to_owned()
                } else {
                    String::new()
                };
                state.found = found;
            }
            Err(message) => state.message = message,
        }
    }
    if !state.message.is_empty() {
        note(ui, &state.message);
    }
    let mut chosen = None;
    for (index, place) in state.found.iter().enumerate() {
        ui.push_id(index, |ui| {
            row(ui, '\u{E707}', &place.name, &place.region, |ui| {
                if ui.button("Use").clicked() {
                    chosen = Some(place.clone());
                }
            });
        });
    }
    if let Some(place) = chosen {
        weather.location = Location::Place(Place {
            lat: place.lat,
            lon: place.lon,
            name: place.name,
        });
        state.found.clear();
    }
}

/// The labels set for keyboard layouts, by the keyboard's name.
fn layout_labels(ui: &mut Ui, w: &mut Widgets, state: &mut State) {
    let labels = &mut w.language.labels;
    let mut removed = None;
    for (keyboard, label) in labels.iter_mut() {
        divider(ui);
        ui.push_id(keyboard, |ui| {
            row(ui, '\u{E765}', keyboard, "Its label", |ui| {
                let trash = RichText::new('\u{E74D}').font(theme::icon(14.0));
                if ui.button(trash).on_hover_text("Remove").clicked() {
                    removed = Some(keyboard.clone());
                }
                ui.add(egui::TextEdit::singleline(label).desired_width(110.0));
            });
        });
    }
    if let Some(keyboard) = removed {
        labels.remove(&keyboard);
    }
    divider(ui);
    row(
        ui,
        '\u{E710}',
        "Keyboard label",
        "The keyboard's name as Windows has it, such as United Kingdom",
        |ui| {
            let name = state.keyboard.trim().to_owned();
            if ui
                .add_enabled(!name.is_empty(), egui::Button::new("Add"))
                .clicked()
            {
                let label = nutch_core::layout_label::short(&name);
                labels.insert(name, label);
                state.keyboard.clear();
            }
            ui.add(egui::TextEdit::singleline(&mut state.keyboard).desired_width(180.0));
        },
    );
}

fn bluetooth(ui: &mut Ui, w: &mut Widgets, state: &mut State) {
    let bluetooth = &mut w.bluetooth;
    toggle(
        ui,
        '\u{E702}',
        "Only when connected",
        "A click on it turns the radio off, so it leaves too",
        &mut bluetooth.only_connected,
    );
    let mut removed = None;
    for (device, icon) in &mut bluetooth.aliases {
        divider(ui);
        ui.push_id(device, |ui| {
            row(ui, '\u{E7F6}', device, "Its icon", |ui| {
                let trash = RichText::new('\u{E74D}').font(theme::icon(14.0));
                if ui.button(trash).on_hover_text("Remove").clicked() {
                    removed = Some(device.clone());
                }
                ui.add(egui::TextEdit::singleline(icon).desired_width(110.0));
            });
        });
    }
    if let Some(device) = removed {
        bluetooth.aliases.remove(&device);
    }
    divider(ui);
    row(
        ui,
        '\u{E710}',
        "Device alias",
        "Name, or part of it",
        |ui| {
            let name = state.alias.trim().to_owned();
            if ui
                .add_enabled(!name.is_empty(), egui::Button::new("Add"))
                .clicked()
            {
                bluetooth.aliases.insert(name, "headphones".to_owned());
                state.alias.clear();
            }
            ui.add(egui::TextEdit::singleline(&mut state.alias).desired_width(180.0));
        },
    );
}

/// A dropdown with a "none" entry.
fn optional<T: PartialEq + Copy>(
    ui: &mut Ui,
    salt: &str,
    value: &mut Option<T>,
    options: &[(T, &str)],
) {
    let shown = options
        .iter()
        .find(|(option, _)| Some(*option) == *value)
        .map_or("None", |(_, name)| name);
    egui::ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "None");
            for &(option, name) in options {
                ui.selectable_value(value, Some(option), name);
            }
        });
}

fn script(ui: &mut Ui, script: &mut Script) -> bool {
    let mut removed = false;
    row(ui, '\u{E756}', "Id", "Letters, digits, - and _", |ui| {
        let trash = RichText::new('\u{E74D}').font(theme::icon(14.0));
        removed = ui.button(trash).on_hover_text("Remove").clicked();
        ui.add(egui::TextEdit::singleline(&mut script.id).desired_width(180.0));
    });
    row(
        ui,
        '\u{E756}',
        "Command",
        "Empty: fed by the hook only",
        |ui| {
            let mut command = script.command.clone().unwrap_or_default();
            if ui
                .add(egui::TextEdit::singleline(&mut command).desired_width(360.0))
                .changed()
            {
                script.command = (!command.trim().is_empty()).then_some(command);
            }
        },
    );
    row(
        ui,
        '\u{E916}',
        "Mode",
        "Run now and then, or keep reading",
        |ui| {
            choice_control(ui, "mode", &mut script.mode);
        },
    );
    duration(ui, '\u{E916}', "Interval", "", &mut script.interval);
    row(ui, '\u{E7B3}', "Shows as", "", |ui| {
        choice_control(ui, "render", &mut script.render);
    });
    row(ui, '\u{E80A}', "Slot", "On every profile", |ui| {
        let slots = [
            (Slot::Left, "Left"),
            (Slot::Center, "Center"),
            (Slot::Right, "Right"),
        ];
        optional(ui, "slot", &mut script.slot, &slots);
    });
    row(ui, '\u{E9D9}', "View tile", "", |ui| {
        optional(ui, "view", &mut script.view, &[(View::System, "System")]);
    });
    removed
}

fn scripts(ui: &mut Ui, config: &mut Config) {
    let mut removed = None;
    for (index, entry) in config.scripts.iter_mut().enumerate() {
        section(ui, if index == 0 { "Script widgets" } else { "" }, |ui| {
            ui.push_id(("script", index), |ui| {
                if script(ui, entry) {
                    removed = Some(index);
                }
            });
        });
        ui.add_space(4.0);
    }
    if let Some(index) = removed {
        config.scripts.remove(index);
    }
    section(
        ui,
        if config.scripts.is_empty() {
            "Script widgets"
        } else {
            ""
        },
        |ui| {
            row(
                ui,
                '\u{E710}',
                "Your own widget",
                "A program that prints JSON (docs/SCRIPTS.md)",
                |ui| {
                    if ui.button("Add script").clicked() {
                        let id = (1..)
                            .map(|n| format!("script{n}"))
                            .find(|id| config.scripts.iter().all(|s| s.id != *id))
                            .unwrap_or_default();
                        config.scripts.push(Script {
                            id,
                            command: None,
                            mode: Default::default(),
                            interval: Dur::secs(30),
                            render: Default::default(),
                            slot: Some(Slot::Right),
                            view: None,
                        });
                    }
                },
            );
        },
    );
    section(ui, "Hook endpoint", |ui| {
        toggle(
            ui,
            '\u{E968}',
            "Listen on this machine",
            "Other programs can post popups and widget values",
            &mut config.hooks.enabled,
        );
        divider(ui);
        row(ui, '\u{E968}', "Port", "On 127.0.0.1 only", |ui| {
            typed(
                ui,
                "port",
                &mut config.hooks.port,
                70.0,
                u16::to_string,
                |text| text.trim().parse().ok().filter(|&port| port > 0),
            );
        });
    });
}

/// Which widgets the closed island leaves out.
fn closed_island(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        for (index, (name, label, icon)) in HIDEABLE.into_iter().enumerate() {
            if index > 0 {
                divider(ui);
            }
            row(ui, icon, label, "", |ui| {
                let mut shown = !w.hidden.iter().any(|hidden| hidden == name);
                if switch(ui, &mut shown).changed() {
                    w.hidden.retain(|hidden| hidden != name);
                    if !shown {
                        w.hidden.push(name.to_owned());
                    }
                }
            });
        }
        // Names the switches above do not cover.
        row(ui, '\u{E71D}', "Also hidden", "Names, with commas", |ui| {
            let known = |name: &String| HIDEABLE.iter().any(|(n, ..)| n == name);
            let mut others: Vec<String> = w.hidden.iter().filter(|n| !known(n)).cloned().collect();
            let before = others.clone();
            typed(
                ui,
                "hidden",
                &mut others,
                220.0,
                |names| names.join(", "),
                |text| Some(split(text)),
            );
            if others != before {
                w.hidden.retain(known);
                w.hidden.extend(others);
            }
        });
    });
}

/// How the clock reads.
fn clock(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        text(
            ui,
            '\u{E916}',
            "Format",
            "strftime, such as %H:%M",
            &mut w.clock.format,
            220.0,
        );
        divider(ui);
        text(
            ui,
            '\u{E787}',
            "After a right-click",
            "",
            &mut w.clock.alt_format,
            220.0,
        );
    });
}

/// What a player that starts does to the others.
fn media(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        toggle(
            ui,
            '\u{E769}',
            "Pause other players",
            "When one starts playing",
            &mut w.media.pause_others,
        );
    });
}

/// The window manager's workspaces.
fn workspaces(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        choice(
            ui,
            '\u{E8A9}',
            "Window manager",
            "Auto follows whichever runs",
            &mut w.workspaces.wm,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E8A9}',
            "Hide when it is not running",
            "",
            &mut w.workspaces.hide_if_offline,
        );
        divider(ui);
        choice(
            ui,
            '\u{E8A9}',
            "Show",
            "Dots, or the workspaces' names",
            &mut w.workspaces.show,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E8A9}',
            "Hide empty workspaces",
            "The displayed and focused ones stay",
            &mut w.workspaces.hide_empty_workspaces,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E8A9}',
            "Mark workspaces with windows",
            "Brighter than the empty ones",
            &mut w.workspaces.mark_occupied,
        );
        divider(ui);
        choice(
            ui,
            '\u{E8A9}',
            "Wheel switches",
            "With Komorebi: the focused monitor, or the island's",
            &mut w.workspaces.wheel_monitor,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E8A9}',
            "Wheel wraps around",
            "From the last workspace to the first",
            &mut w.workspaces.wrap,
        );
    });
}

/// Claude's limits.
fn usage(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "Claude usage", |ui| {
        duration(ui, '\u{E916}', "Ask every", "", &mut w.claude.interval);
        divider(ui);
        duration(
            ui,
            '\u{E916}',
            "Keep an answer for",
            "",
            &mut w.claude.cache_ttl,
        );
        divider(ui);
        choice(ui, '\u{E99A}', "Ring shows", "", &mut w.claude.ring);
        divider(ui);
        row(ui, '\u{E7BA}', "Warn at", "Percent, with commas", |ui| {
            levels(ui, "claude levels", &mut w.claude.thresholds);
        });
        divider(ui);
        toggle(
            ui,
            '\u{E916}',
            "Forecast",
            "When a limit will run out, if before it starts over",
            &mut w.claude.forecast,
        );
    });
}

/// The System view's figures.
fn system(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        duration(ui, '\u{EEA1}', "CPU every", "", &mut w.stats.cpu_interval);
        divider(ui);
        duration(ui, '\u{EEA0}', "RAM every", "", &mut w.stats.ram_interval);
        divider(ui);
        duration(ui, '\u{F211}', "GPU every", "", &mut w.stats.gpu_interval);
        divider(ui);
        row(
            ui,
            '\u{F211}',
            "GPU order",
            "Parts of adapter names, with commas",
            |ui| {
                list(ui, "gpus", &mut w.stats.gpus, 160.0);
            },
        );
        divider(ui);
        duration(ui, '\u{E8CB}', "Network every", "", &mut w.traffic.interval);
        divider(ui);
        row(ui, '\u{E9D9}', "History", "Samples in a sparkline", |ui| {
            ui.add(egui::DragValue::new(&mut w.stats.history).range(2..=600));
        });
        divider(ui);
        row(
            ui,
            '\u{EDA2}',
            "Disks",
            "Drive letters, with commas",
            |ui| {
                list(ui, "disks", &mut w.stats.disk_volumes, 160.0);
            },
        );
    });
}

/// The battery and the keyboard layout.
fn battery(ui: &mut Ui, w: &mut Widgets, state: &mut State) {
    section(ui, "", |ui| {
        choice(
            ui,
            '\u{E83F}',
            "Battery",
            "A ring, or the percentage",
            &mut w.battery.style,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E83F}',
            "Green battery",
            "Off, it is white until the low thresholds",
            &mut w.battery.green,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E765}',
            "Always show the keyboard code",
            "Off, it shows only away from your first layout",
            &mut w.language.always_show,
        );
        divider(ui);
        toggle(
            ui,
            '\u{E765}',
            "Tell apart layouts of one language",
            "Short keyboard names, such as UK and INTL, where two layouts share a country code",
            &mut w.language.auto_labels,
        );
        layout_labels(ui, w, state);
    });
}

/// Nutch's own updates, and those of everything else.
fn updates(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "Nutch updates", |ui| {
        let nutch = &mut w.updates.nutch;
        toggle(
            ui,
            '\u{E895}',
            "Look for new versions",
            "Asks GitHub; off, it is never asked",
            &mut nutch.enabled,
        );
        if nutch.enabled {
            divider(ui);
            duration(
                ui,
                '\u{E916}',
                "Look every",
                "At least 1h",
                &mut nutch.interval,
            );
            divider(ui);
            check_now(ui);
            divider(ui);
            toggle(
                ui,
                '\u{E896}',
                "Install them by itself",
                "While you are away; off, with a click in the Inbox. Only for a Nutch from the installer",
                &mut nutch.auto_install,
            );
        }
    });
    section(ui, "Update checks", |ui| {
        duration(
            ui,
            '\u{E895}',
            "winget every",
            "",
            &mut w.updates.winget.interval,
        );
        row(ui, '\u{E711}', "winget skips", "Ids, with commas", |ui| {
            list(ui, "winget", &mut w.updates.winget.exclude, 260.0);
        });
        duration(
            ui,
            '\u{E895}',
            "Scoop every",
            "",
            &mut w.updates.scoop.interval,
        );
        row(ui, '\u{E711}', "Scoop skips", "Names, with commas", |ui| {
            list(ui, "scoop", &mut w.updates.scoop.exclude, 260.0);
        });
        duration(
            ui,
            '\u{E895}',
            "Windows Update every",
            "",
            &mut w.updates.windows_update.interval,
        );
        row(
            ui,
            '\u{E711}',
            "Windows skips",
            "Parts of titles, with commas",
            |ui| {
                list(
                    ui,
                    "windows_update",
                    &mut w.updates.windows_update.exclude,
                    260.0,
                );
            },
        );
    });
}

/// Asks the running Nutch to look at once; it says what it found.
fn check_now(ui: &mut Ui) {
    let id = ui.scope_id().with("check now");
    let missing = ui.data(|data| data.get_temp::<bool>(id)) == Some(true);
    let help = if missing {
        "Nutch is not running"
    } else {
        "Nutch says on the island what it found"
    };
    row(ui, '\u{E72C}', "Check now", help, |ui| {
        if ui.button("Check now").clicked() {
            let sent = crate::system::check_for_update();
            ui.data_mut(|data| data.insert_temp(id, !sent));
        }
    });
}

/// The icons of the tray.
fn tray(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        toggle(
            ui,
            '\u{E8A9}',
            "Show the icons here",
            "Loads a small library into Explorer; off opens Windows' own overflow",
            &mut w.tray.hook,
        );
    });
}

/// The Apps view.
fn apps(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        note(
            ui,
            "Add the view to a profile on the Layout page; nothing is tracked otherwise.",
        );
        let apps = &mut w.apps;
        for (icon, label, hint, value) in [
            (
                '\u{E8A1}',
                "Group by workspace",
                "This monitor's windows by komorebi workspace",
                &mut apps.group_by_workspace,
            ),
            (
                '\u{E7F4}',
                "Other monitors",
                "A row for each other monitor",
                &mut apps.other_monitors,
            ),
            (
                '\u{E8A0}',
                "Untiled windows apart",
                "In a row of their own; off, with their monitor",
                &mut apps.untiled_row,
            ),
            (
                '\u{E921}',
                "Minimized windows",
                "Listed, dimmed",
                &mut apps.show_minimized,
            ),
            (
                '\u{E8BB}',
                "Middle click closes",
                "Asks the window to close",
                &mut apps.middle_click_closes,
            ),
            (
                '\u{E712}',
                "Right-click menu",
                "Close or minimize the window",
                &mut apps.right_click_menu,
            ),
        ] {
            toggle(ui, icon, label, hint, value);
        }
    });
}

/// The Controls view.
fn sliders(ui: &mut Ui, w: &mut Widgets) {
    section(ui, "", |ui| {
        note(
            ui,
            "Toggles: wifi, bluetooth, dnd, mic_mute, caffeine. Sliders: volume, brightness, mic. \
             Power: lock, sleep, restart, shutdown. What the machine lacks is left out.",
        );
        for (name, value) in [
            ("Toggles", &mut w.controls.toggles),
            ("Sliders", &mut w.controls.sliders),
            ("Power buttons", &mut w.controls.power),
        ] {
            row(ui, '\u{E9E9}', name, "With commas, in order", |ui| {
                list(ui, name, value, 300.0);
            });
        }
        toggle(
            ui,
            '\u{E767}',
            "Volume of each app",
            "Under the output devices",
            &mut w.controls.app_volumes,
        );
        divider(ui);
        toggle(
            ui,
            '\u{EC32}',
            "Caffeine keeps the screen on",
            "Off: only the PC stays awake",
            &mut w.controls.caffeine_screen,
        );
        divider(ui);
        choice(
            ui,
            '\u{E706}',
            "Brightness slider moves",
            "The monitor its island is on, or all of them",
            &mut w.controls.brightness_monitor,
        );
    });
}

/// A page of settings for one widget or view, or a few that belong together.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Sub {
    ClosedIsland,
    Clock,
    Weather,
    Workspaces,
    Battery,
    Bluetooth,
    System,
    Controls,
    Apps,
    Tray,
    Timer,
    Media,
    Calls,
    Privacy,
    Screenshots,
    Shelf,
    Claude,
    Updates,
    Scripts,
}

type Entry = (Sub, &'static str, char, &'static str);

/// The pages as the list shows them, under the headings of its cards.
const SUBS: [(&str, &[Entry]); 4] = [
    (
        "Closed island",
        &[
            (
                Sub::ClosedIsland,
                "Shown and hidden",
                '\u{E7B3}',
                "Which widgets the closed island has",
            ),
            (Sub::Clock, "Clock", '\u{E823}', "Its two formats"),
            (
                Sub::Workspaces,
                "Workspaces",
                '\u{E8A9}',
                "Window manager, dots or names, and the wheel",
            ),
            (
                Sub::Bluetooth,
                "Bluetooth",
                '\u{E702}',
                "When it shows, and your devices' icons",
            ),
            (
                Sub::Battery,
                "Battery and keyboard",
                '\u{E83F}',
                "Their looks, and the layouts' labels",
            ),
        ],
    ),
    (
        "Views",
        &[
            (
                Sub::Weather,
                "Weather",
                '\u{E9CA}',
                "Place, units and how often",
            ),
            (
                Sub::System,
                "System",
                '\u{E9D9}',
                "How often it measures, GPUs and disks",
            ),
            (
                Sub::Controls,
                "Controls",
                '\u{E9E9}',
                "Toggles, sliders, app volumes and brightness",
            ),
            (
                Sub::Timer,
                "Timer and focus",
                '\u{E916}',
                "Presets, focus and break, sound",
            ),
            (
                Sub::Apps,
                "Open apps",
                '\u{E7C4}',
                "Rows, and what a click does",
            ),
            (Sub::Tray, "Tray", '\u{E8A9}', "Where its icons show"),
        ],
    ),
    (
        "What is going on",
        &[
            (
                Sub::Media,
                "Media",
                '\u{E8D6}',
                "When a second player starts",
            ),
            (
                Sub::Calls,
                "Calls",
                '\u{E717}',
                "Which apps count, the timer and muting",
            ),
            (
                Sub::Privacy,
                "Privacy dots",
                '\u{E722}',
                "Camera and microphone in use",
            ),
            (
                Sub::Screenshots,
                "Screenshots",
                '\u{E91B}',
                "A popup with the new picture",
            ),
            (
                Sub::Shelf,
                "File shelf",
                '\u{E7B8}',
                "Catching, keeping and dropping files",
            ),
            (
                Sub::Claude,
                "Claude",
                '\u{E99A}',
                "Usage limits, and Claude Code's sessions",
            ),
        ],
    ),
    (
        "More",
        &[
            (
                Sub::Updates,
                "Updates",
                '\u{E895}',
                "Nutch, winget, Scoop and Windows",
            ),
            (
                Sub::Scripts,
                "Scripts and hooks",
                '\u{E756}',
                "Widgets of your own",
            ),
        ],
    ),
];

impl Sub {
    /// Its name and the line under the title.
    pub fn title(self) -> (&'static str, &'static str) {
        SUBS.iter()
            .flat_map(|(_, entries)| *entries)
            .find(|(sub, ..)| *sub == self)
            .map_or(("", ""), |(_, name, _, about)| (*name, *about))
    }

    /// The page called `name`, for `--page Widgets/name`.
    pub fn named(name: &str) -> Option<Self> {
        SUBS.iter()
            .flat_map(|(_, entries)| *entries)
            .find(|(_, own, ..)| *own == name)
            .map(|(sub, ..)| *sub)
    }
}

/// The list the pages are opened from.
fn index(ui: &mut Ui, open: &mut Option<Sub>) {
    for (heading, entries) in SUBS {
        section(ui, heading, |ui| {
            for (sub, name, icon, about) in entries {
                if link(ui, *icon, name, about).clicked() {
                    *open = Some(*sub);
                }
            }
        });
    }
}

pub fn page(ui: &mut Ui, config: &mut Config, state: &mut State) {
    if std::mem::take(&mut state.to_top) {
        ui.scroll_to_cursor(Some(egui::Align::TOP));
    }
    let w = &mut config.widgets;
    match state.open {
        None => index(ui, &mut state.open),
        Some(Sub::ClosedIsland) => closed_island(ui, w),
        Some(Sub::Clock) => clock(ui, w),
        Some(Sub::Weather) => section(ui, "", |ui| weather(ui, w, state)),
        Some(Sub::Workspaces) => workspaces(ui, w),
        Some(Sub::Battery) => battery(ui, w, state),
        Some(Sub::Bluetooth) => section(ui, "", |ui| bluetooth(ui, w, state)),
        Some(Sub::System) => system(ui, w),
        Some(Sub::Controls) => sliders(ui, w),
        Some(Sub::Apps) => apps(ui, w),
        Some(Sub::Tray) => tray(ui, w),
        Some(Sub::Timer) => section(ui, "", |ui| timer(ui, w)),
        Some(Sub::Media) => media(ui, w),
        Some(Sub::Calls) => section(ui, "", |ui| call(ui, w)),
        Some(Sub::Privacy) => section(ui, "", |ui| privacy(ui, w)),
        Some(Sub::Screenshots) => section(ui, "", |ui| screenshots(ui, w)),
        Some(Sub::Shelf) => section(ui, "", |ui| shelf(ui, w)),
        Some(Sub::Claude) => {
            usage(ui, w);
            section(ui, "Claude Code", |ui| sessions(ui, config, state));
        }
        Some(Sub::Updates) => updates(ui, w),
        Some(Sub::Scripts) => scripts(ui, config),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_listed_once_and_found_by_its_name() {
        let all: Vec<&Entry> = SUBS.iter().flat_map(|(_, entries)| *entries).collect();
        // One more than the last, so that a page left out of the list shows.
        assert_eq!(all.len(), Sub::Scripts as usize + 1);
        for (sub, name, ..) in all {
            assert_eq!(Sub::named(name), Some(*sub));
            assert_eq!(sub.title().0, *name);
        }
    }
}
