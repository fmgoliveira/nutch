//! The Phone page: linking one, and what it may bring over.

use std::time::{Duration, Instant};

use eframe::egui::{RichText, Ui};
use nutch_core::config::Config;
use nutch_core::phone_desk::{Desk, Order};

use crate::controls::{choice, divider, row, section, toggle};
use crate::fields::text;
use crate::phone_link::Talk;
use crate::theme::palette;

/// How often an island that is not there is looked for.
const LOOK: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct State {
    talk: Option<Talk>,
    tried: Option<Instant>,
    /// What the island said last.
    desk: Desk,
    /// The phone whose unlinking waits for a second click.
    armed: Option<String>,
}

impl State {
    /// Keeps in touch with the island while this page is open.
    fn follow(&mut self, ui: &Ui) {
        if self.talk.as_ref().is_some_and(|talk| !talk.is_alive()) {
            self.talk = None;
        }
        if self.talk.is_none() && self.tried.is_none_or(|at| at.elapsed() >= LOOK) {
            self.desk = Desk::default();
            self.talk = Talk::start(ui.ctx());
            self.tried = Some(Instant::now());
        }
        if let Some(desk) = self.talk.as_ref().and_then(Talk::heard) {
            self.desk = desk;
        }
        // Sees an island that came or went.
        ui.ctx().request_repaint_after(LOOK);
    }

    fn say(&mut self, order: &Order) {
        if self.talk.as_ref().is_some_and(|talk| !talk.say(order)) {
            self.talk = None;
        }
    }
}

/// The linked phones, and linking one.
fn phones(ui: &mut Ui, state: &mut State) {
    let desk = state.desk.clone();
    let mut order = None;
    for phone in &desk.paired {
        let level = phone.percent.map(|percent| format!(", battery {percent}%"));
        let near = if phone.connected {
            "Linked"
        } else {
            "Linked, out of reach"
        };
        let help = format!("{near}{}", level.unwrap_or_default());
        row(ui, PHONE, &phone.name, &help, |ui| {
            let armed = state.armed.as_ref() == Some(&phone.id);
            let label = if armed { "Unlink for good?" } else { "Unlink" };
            if ui.button(label).clicked() {
                if armed {
                    state.armed = None;
                    order = Some(Order::Unpair(phone.id.clone()));
                } else {
                    state.armed = Some(phone.id.clone());
                }
            }
        });
        divider(ui);
    }
    if state.talk.is_none() {
        let help = "Start Nutch, or update it, to link a phone";
        row(ui, '\u{E7BA}', "Nutch does not answer", help, |_| {});
    } else if let Some(prompt) = &desk.prompt {
        let help = if prompt.asked {
            format!("Does {} show the same code?", prompt.name)
        } else {
            format!("Accept on {} if it shows the same code", prompt.name)
        };
        row(ui, '\u{E72E}', &prompt.code, &help, |ui| {
            // From the right.
            if ui
                .button(if prompt.asked { "No" } else { "Cancel" })
                .clicked()
            {
                order = Some(Order::Answer(false));
            }
            if prompt.asked && ui.button("Yes").clicked() {
                order = Some(Order::Answer(true));
            }
        });
    } else if desk.pairing {
        for (id, name) in &desk.nearby {
            row(ui, PHONE, name, "Found on this network", |ui| {
                if ui.button("Link").clicked() {
                    order = Some(Order::Pair(id.clone()));
                }
            });
            divider(ui);
        }
        let help = desk.failed.as_deref().unwrap_or("For five minutes");
        row(ui, '\u{E721}', "Looking for phones\u{2026}", help, |ui| {
            if ui.button("Stop").clicked() {
                order = Some(Order::Pairing(false));
            }
        });
        if desk.nearby.is_empty() {
            for step in [
                "1. Install KDE Connect on the phone (free) and open it.",
                "2. Put the phone on the same Wi-Fi or network as this PC.",
                "3. If Windows asks about Nutch, allow private networks.",
            ] {
                ui.label(RichText::new(step).color(palette().dim));
            }
        }
    } else {
        row(ui, '\u{E710}', "Link a phone", "", |ui| {
            if ui.button("Link").clicked() {
                order = Some(Order::Pairing(true));
            }
        });
    }
    if let Some(order) = order {
        state.say(&order);
    }
}

const PHONE: char = '\u{E8EA}';
const PATH: f32 = 260.0;

pub fn page(ui: &mut Ui, config: &mut Config, state: &mut State) {
    state.follow(ui);
    let phone = &mut config.widgets.phone;
    section(ui, "", |ui| {
        toggle(
            ui,
            '\u{E8EA}',
            "Phone linking",
            "Android and iPhone, through the free KDE Connect app",
            &mut phone.enabled,
        );
        divider(ui);
        text(
            ui,
            '\u{E7F8}',
            "Name of this PC",
            "As the phone shows it; empty for Windows' name",
            &mut phone.name,
            PATH,
        );
    });
    if phone.enabled {
        section(ui, "Phones", |ui| phones(ui, state));
    }
    section(ui, "What comes over", |ui| {
        let switches = [
            (
                '\u{EA8F}',
                "Notifications",
                "In the Inbox and as popups, with replies",
                &mut phone.notifications,
            ),
            (
                '\u{E8C8}',
                "Hide duplicates",
                "A message that Windows shows too is listed once",
                &mut phone.hide_duplicates,
            ),
            (
                '\u{E77F}',
                "Clipboard",
                "Text copied on one is there on the other",
                &mut phone.clipboard,
            ),
            ('\u{E8A5}', "Files", "Both ways", &mut phone.files),
            (
                '\u{E8D6}',
                "Music",
                "What the phone plays, with its buttons",
                &mut phone.music,
            ),
            (
                '\u{E8BD}',
                "Text messages",
                "Read and answered in the Phone view",
                &mut phone.texts,
            ),
            (
                '\u{E717}',
                "Calls",
                "Says who calls, and silences the ringing",
                &mut phone.calls,
            ),
        ];
        for (index, (icon, name, help, on)) in switches.into_iter().enumerate() {
            if index > 0 {
                divider(ui);
            }
            toggle(ui, icon, name, help, on);
        }
    });
    section(ui, "iPhone", |ui| {
        toggle(
            ui,
            '\u{E702}',
            "Notifications over Bluetooth",
            "Experimental: no app needed, and no replies",
            &mut phone.iphone,
        );
        if phone.iphone {
            for step in [
                "1. Open Settings, Bluetooth on the iPhone and leave it open.",
                "2. Pair the iPhone in Windows' Bluetooth settings.",
                "3. On the iPhone, tap the i beside this PC and turn on Share System Notifications.",
            ] {
                ui.label(RichText::new(step).color(palette().dim));
            }
        }
    });
    section(ui, "Files and hotspot", |ui| {
        let before = phone.drag;
        choice(
            ui,
            '\u{E7B8}',
            "Drag to the shelf",
            "The key held while dropping",
            &mut phone.drag.shelf,
        );
        divider(ui);
        choice(
            ui,
            '\u{E724}',
            "Drag to the phone",
            "The key held while dropping",
            &mut phone.drag.phone,
        );
        // One key cannot mean both, so the other one gives way.
        if phone.drag.shelf == phone.drag.phone {
            if phone.drag.shelf == before.shelf {
                phone.drag.shelf = before.phone;
            } else {
                phone.drag.phone = before.shelf;
            }
        }
        divider(ui);
        text(
            ui,
            '\u{E896}',
            "Received files",
            "A folder; empty for Downloads",
            &mut phone.downloads,
            PATH,
        );
        divider(ui);
        text(
            ui,
            '\u{E704}',
            "Hotspot name",
            "Empty for the phone's own name",
            &mut phone.hotspot,
            PATH,
        );
    });
    ui.add_space(10.0);
    let more = "Battery and unread icons for the closed island are on the Layout page; \
                popups and the low battery level are on Activities.";
    ui.label(RichText::new(more).color(palette().dim));
}
