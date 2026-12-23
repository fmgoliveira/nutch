//! The Phone page: linking one, and what it may bring over.

use eframe::egui::{RichText, Ui};
use nutch_core::config::Config;

use crate::controls::{choice, divider, row, section, toggle};
use crate::fields::text;
use crate::system;
use crate::theme::palette;

#[derive(Default)]
pub struct State {
    /// The island is not running, so it cannot link a phone.
    unanswered: bool,
}

const PATH: f32 = 260.0;

pub fn page(ui: &mut Ui, config: &mut Config, state: &mut State) {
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
        let help = if state.unanswered {
            "Nutch is not running"
        } else {
            "The island shows the steps"
        };
        row(ui, '\u{E710}', "Link a phone", help, |ui| {
            ui.add_enabled_ui(phone.enabled, |ui| {
                if ui.button("Link").clicked() {
                    state.unanswered = !system::link_phone();
                }
            });
        });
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
    section(ui, "What comes over", |ui| {
        let switches = [
            (
                '\u{EA8F}',
                "Notifications",
                "In the Inbox and as popups, with replies",
                &mut phone.notifications,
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
