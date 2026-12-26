//! The Layout page: for each profile, widgets dragged between the closed
//! island's slots, and the views it opens, in order.

use eframe::egui::{self, ComboBox, CornerRadius, CursorIcon, Frame, Margin, RichText, Ui};
use nutch_core::config::{
    CompactSlots, Config, Profile, View, WIDGET_NAMES, Widgets, default_profiles,
};

use crate::controls::{divider, row, section, switch};
use crate::fields::note;
use crate::theme::{self, PILL, palette};

const VIEWS: [(View, &str, char); 12] = [
    (View::Home, "Home", '\u{E80F}'),
    (View::Calendar, "Calendar", '\u{E787}'),
    (View::System, "System", '\u{E9D9}'),
    (View::Controls, "Controls", '\u{E9E9}'),
    (View::Tray, "Tray", '\u{E8A9}'),
    (View::Inbox, "Inbox", '\u{EA8F}'),
    (View::Claude, "Claude Code", '\u{E99A}'),
    (View::Call, "Call", '\u{E717}'),
    (View::Timer, "Timer", '\u{E916}'),
    (View::Phone, "Phone", '\u{E8EA}'),
    (View::Shelf, "File shelf", '\u{E7B8}'),
    (View::Apps, "Open apps", '\u{E7C4}'),
];

const CHIP_PADDING: f32 = 12.0;
/// The widgets that join a slot by themselves: the dots of the camera and the
/// microphone, and the time left of a timer.
const JOINING: [&str; 2] = ["privacy", "timer"];

/// Where a widget can be dragged: a slot, or off the island.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lane {
    Left,
    Center,
    Right,
    Unused,
}

#[derive(Default)]
pub struct State {
    /// The profile being edited.
    profile: String,
    /// The name typed for a new one.
    new: String,
}

fn label(name: &str) -> &str {
    match name {
        "workspaces" => "Workspaces",
        "media" => "Media bars",
        "active_window" => "Active window",
        "clock" => "Clock",
        "wifi" => "Wi-Fi",
        "bluetooth" => "Bluetooth",
        "language" => "Language",
        "battery" => "Battery",
        "claude" => "Claude usage",
        "shelf" => "File shelf",
        "phone_battery" => "Phone battery",
        "phone_badge" => "Phone notifications",
        "privacy" => "Privacy dots",
        "timer" => "Timer",
        "cpu" => "CPU ring",
        "ram" => "RAM ring",
        "notifications_badge" => "Notifications",
        "updates_badge" => "Updates",
        script => script,
    }
}

fn names(slots: &mut CompactSlots, lane: Lane) -> Option<&mut Vec<String>> {
    match lane {
        Lane::Left => Some(&mut slots.left),
        Lane::Center => Some(&mut slots.center),
        Lane::Right => Some(&mut slots.right),
        Lane::Unused => None,
    }
}

/// Moves `widget` to `lane`, before `before` or at the end.
pub fn move_widget(slots: &mut CompactSlots, widget: &str, lane: Lane, before: Option<&str>) {
    if before == Some(widget) {
        return;
    }
    for list in [&mut slots.left, &mut slots.center, &mut slots.right] {
        list.retain(|name| name != widget);
    }
    if let Some(list) = names(slots, lane) {
        let at = before
            .and_then(|before| list.iter().position(|name| name == before))
            .unwrap_or(list.len());
        list.insert(at, widget.to_owned());
    }
}

/// What a drop on the page does. The privacy dots and the timer join a slot by
/// themselves, so they are written into the profile once they, or something
/// beside them, is moved, and off the island means hidden.
fn place(
    profile: &mut Profile,
    widgets: &mut Widgets,
    widget: &str,
    lane: Lane,
    before: Option<&str>,
) {
    let joins = JOINING.contains(&widget);
    if joins {
        widgets.hidden.retain(|name| name != widget);
    }
    if before.is_some_and(|before| before != widget && JOINING.contains(&before)) {
        profile.compact = on_island(&profile.compact, widgets);
    }
    move_widget(&mut profile.compact, widget, lane, before);
    if joins && lane == Lane::Unused {
        widgets.hidden.push(widget.to_owned());
    }
}

/// The slots with what joins them by itself, and without what of it is hidden.
fn on_island(compact: &CompactSlots, widgets: &Widgets) -> CompactSlots {
    let mut compact = compact.clone().joined(widgets);
    for name in JOINING {
        if widgets.hidden.iter().any(|hidden| hidden == name) {
            move_widget(&mut compact, name, Lane::Unused, None);
        }
    }
    compact
}

/// One draggable widget. Returns the name dropped on it, to go before it.
fn chip(ui: &mut Ui, lane: Lane, name: &str) -> Option<String> {
    let p = palette();
    let id = ui.make_persistent_id(("widget", format!("{lane:?}"), name));
    let response = ui
        .dnd_drag_source(id, name.to_owned(), |ui| {
            Frame::new()
                .fill(p.tile_hover)
                .corner_radius(CornerRadius::same(PILL))
                .inner_margin(Margin::symmetric(CHIP_PADDING as i8, 4))
                .show(ui, |ui| ui.add(egui::Label::new(label(name)).extend()));
        })
        .response
        .on_hover_cursor(CursorIcon::Grab);
    response
        .dnd_release_payload::<String>()
        .map(|dropped| dropped.as_ref().clone())
}

/// A row of chips that takes drops. Returns what was dropped, and before
/// which widget.
fn lane(
    ui: &mut Ui,
    lane: Lane,
    title: &str,
    widgets: &[String],
) -> Option<(String, Option<String>)> {
    let p = palette();
    let mut on_chip = None;
    ui.label(RichText::new(title).small().color(p.dim));
    let frame = Frame::new()
        .fill(p.tile)
        .corner_radius(CornerRadius::same(theme::card_radius()))
        .inner_margin(Margin::symmetric(10, 8));
    let (_, dropped) = ui.dnd_drop_zone::<String, ()>(frame, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(26.0);
        // Rows are cut by hand: a framed chip's width is not known to egui's
        // wrapping before it is laid out.
        let room = ui.available_width();
        let width = |name: &str| {
            let font = egui::TextStyle::Body.resolve(ui.style());
            let text = ui
                .painter()
                .layout_no_wrap(label(name).to_owned(), font, p.ink);
            text.size().x + 2.0 * CHIP_PADDING + ui.spacing().item_spacing.x
        };
        let mut rows: Vec<Vec<&String>> = vec![Vec::new()];
        let mut used = 0.0;
        for name in widgets {
            let wide = width(name);
            if used > 0.0 && used + wide > room {
                rows.push(Vec::new());
                used = 0.0;
            }
            used += wide;
            if let Some(row) = rows.last_mut() {
                row.push(name);
            }
        }
        for row in rows {
            ui.horizontal(|ui| {
                for name in row {
                    if let Some(dropped) = chip(ui, lane, name) {
                        on_chip = Some((dropped, Some(name.clone())));
                    }
                }
            });
        }
    });
    on_chip.or_else(|| dropped.map(|name| (name.as_ref().clone(), None)))
}

fn slots(ui: &mut Ui, config: &mut Config, profile: &mut Profile) {
    let compact = on_island(&profile.compact, &config.widgets);
    let unused: Vec<String> = WIDGET_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .chain(
            config
                .scripts
                .iter()
                // One with a slot of its own is on the island already.
                .filter(|script| script.slot.is_none())
                .map(|script| script.id.clone()),
        )
        .filter(|name| !compact.lists(name))
        .collect();
    let mut moved = None;
    for (to, title, widgets) in [
        (Lane::Left, "Left", &compact.left),
        (Lane::Center, "Center", &compact.center),
        (Lane::Right, "Right", &compact.right),
        (Lane::Unused, "Not on the island", &unused),
    ] {
        if let Some((widget, before)) = lane(ui, to, title, widgets) {
            moved = Some((widget, to, before));
        }
    }
    if let Some((widget, to, before)) = moved {
        place(profile, &mut config.widgets, &widget, to, before.as_deref());
    }
}

/// The shown views in their order with arrows, then the hidden ones.
fn views(ui: &mut Ui, profile: &mut Profile) {
    // With those that come on their own where they would turn up.
    let shown = profile.arranged_views();
    let rest = VIEWS
        .iter()
        .map(|(view, ..)| *view)
        .filter(|view| !shown.contains(view));
    let count = shown.len();
    let mut change = None;
    for (index, view) in shown.iter().copied().chain(rest).enumerate() {
        let Some(&(_, name, icon)) = VIEWS.iter().find(|(v, ..)| *v == view) else {
            continue;
        };
        if index > 0 {
            divider(ui);
        }
        let on = index < count;
        row(ui, icon, name, "", |ui| {
            let mut wanted = on;
            if switch(ui, &mut wanted).changed() {
                change = Some((view, if wanted { Some(count) } else { None }));
            }
            if on {
                for (arrow, to, enabled) in [
                    ('\u{E70D}', index + 1, index + 1 < count),
                    ('\u{E70E}', index.wrapping_sub(1), index > 0),
                ] {
                    let text = RichText::new(arrow).font(theme::icon(12.0));
                    if ui.add_enabled(enabled, egui::Button::new(text)).clicked() {
                        change = Some((view, Some(to)));
                    }
                }
            }
        });
    }
    if let Some((view, to)) = change {
        profile.arrange_view(view, to);
    }
}

pub fn page(ui: &mut Ui, config: &mut Config, state: &mut State) {
    if !config.profiles.contains_key(&state.profile) {
        state.profile = config
            .monitors
            .get("primary")
            .filter(|name| config.profiles.contains_key(*name))
            .cloned()
            .or_else(|| config.profiles.keys().next().cloned())
            .unwrap_or_default();
    }
    let used = config.monitors.values().any(|name| *name == state.profile);
    let builtin = default_profiles().contains_key(&state.profile);
    let mut add = None;
    let mut remove = false;
    section(ui, "Profile", |ui| {
        row(ui, '\u{E7F4}', "Editing", "", |ui| {
            if ui
                .add_enabled(!used && !builtin, egui::Button::new("Delete"))
                .on_disabled_hover_text("Built in, or used by a monitor")
                .clicked()
            {
                remove = true;
            }
            ComboBox::from_id_salt("profile")
                .width(140.0)
                .selected_text(state.profile.clone())
                .show_ui(ui, |ui| {
                    for name in config.profiles.keys() {
                        ui.selectable_value(&mut state.profile, name.clone(), name);
                    }
                });
        });
        divider(ui);
        row(ui, '\u{E710}', "New profile", "A copy of this one", |ui| {
            let name = state.new.trim().to_owned();
            let free = !name.is_empty() && !config.profiles.contains_key(&name);
            if ui.add_enabled(free, egui::Button::new("Add")).clicked() {
                add = Some(name);
            }
            ui.add(
                egui::TextEdit::singleline(&mut state.new)
                    .hint_text("name")
                    .desired_width(140.0),
            );
        });
    });
    if remove {
        config.profiles.remove(&state.profile);
        return;
    }
    if let Some(name) = add {
        let copy = config
            .profiles
            .get(&state.profile)
            .cloned()
            .unwrap_or_default();
        config.profiles.insert(name.clone(), copy);
        state.profile = name;
        state.new.clear();
    }
    let Some(mut profile) = config.profiles.get(&state.profile).cloned() else {
        return;
    };
    section(ui, "Closed island", |ui| {
        slots(ui, config, &mut profile);
        note(
            ui,
            "Drag a widget to a slot, or onto another to go before it.",
        );
        note(
            ui,
            "The file shelf and the call timer join on their own; Widgets hides them.",
        );
        note(
            ui,
            "Privacy dots show only while an app uses the camera or microphone, and Timer only while one runs. Off the island hides them on every monitor.",
        );
        if config.scripts.iter().any(|script| script.slot.is_some()) {
            note(
                ui,
                "A script with a slot of its own also joins it on every profile.",
            );
        }
    });
    section(
        ui,
        "Views, in the order the wheel goes through them",
        |ui| {
            views(ui, &mut profile);
            note(
                ui,
                "Call, Phone, File shelf and Claude Code show only while they have something.",
            );
        },
    );
    config.profiles.insert(state.profile.clone(), profile);
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOTS: &str = "privacy";

    #[test]
    fn the_privacy_dots_go_where_they_are_dropped() {
        let mut widgets = Widgets::default();
        let mut profile = Profile::default();
        profile.compact.right = vec!["wifi".into(), "battery".into()];
        // Beside them, while they are there by themselves.
        let dots = Some(DOTS);
        place(&mut profile, &mut widgets, "battery", Lane::Right, dots);
        assert_eq!(profile.compact.right, ["battery", DOTS, "wifi"]);
        place(&mut profile, &mut widgets, DOTS, Lane::Left, None);
        assert_eq!(profile.compact.left, [DOTS]);
        assert_eq!(profile.compact.right, ["battery", "wifi"]);
        place(&mut profile, &mut widgets, DOTS, Lane::Unused, None);
        assert!(profile.compact.left.is_empty());
        assert_eq!(widgets.hidden, [DOTS]);
        let wifi = Some("wifi");
        place(&mut profile, &mut widgets, DOTS, Lane::Right, wifi);
        assert_eq!(profile.compact.right, ["battery", DOTS, "wifi"]);
        assert!(widgets.hidden.is_empty());
    }

    #[test]
    fn the_timer_stands_beside_the_clock_until_it_is_moved() {
        let mut widgets = Widgets::default();
        let mut profile = Profile::default();
        profile.compact.center = vec!["clock".into()];
        let shown = |profile: &Profile, widgets: &Widgets| on_island(&profile.compact, widgets);
        assert_eq!(shown(&profile, &widgets).center, ["clock", "timer"]);
        place(&mut profile, &mut widgets, "timer", Lane::Unused, None);
        assert_eq!(widgets.hidden, ["timer"]);
        assert!(!shown(&profile, &widgets).lists("timer"));
        place(&mut profile, &mut widgets, "timer", Lane::Left, None);
        assert!(widgets.hidden.is_empty());
        assert_eq!(shown(&profile, &widgets).left, ["timer"]);
        // Off in Widgets: nowhere to be seen, so nothing to place.
        widgets.timer.enabled = false;
        profile.compact.left.clear();
        assert!(!shown(&profile, &widgets).lists("timer"));
    }

    #[test]
    fn moves_between_slots() {
        let mut slots = CompactSlots {
            left: vec!["workspaces".into()],
            center: vec!["clock".into()],
            right: vec!["wifi".into(), "battery".into()],
        };
        move_widget(&mut slots, "clock", Lane::Right, Some("battery"));
        assert!(slots.center.is_empty());
        assert_eq!(slots.right, ["wifi", "clock", "battery"]);
        move_widget(&mut slots, "wifi", Lane::Right, None);
        assert_eq!(slots.right, ["clock", "battery", "wifi"]);
        move_widget(&mut slots, "workspaces", Lane::Unused, None);
        assert!(slots.left.is_empty());
        move_widget(&mut slots, "clock", Lane::Right, Some("clock"));
        assert_eq!(slots.right, ["clock", "battery", "wifi"]);
    }
}
