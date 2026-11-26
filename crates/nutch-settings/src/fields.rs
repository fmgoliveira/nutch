//! Controls for values that are typed: text, numbers, durations and lists.
//!
//! What is being typed is kept aside until it reads as a value, so a half
//! written duration is not thrown away.

use std::fmt::Display;

use eframe::egui::{self, Ui, vec2};
use nutch_core::duration::Dur;

use crate::controls::row;
use crate::theme::palette;

/// A text box on a value that has to be read from the text. Returns the box.
pub fn typed<T: PartialEq + Clone>(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut T,
    width: f32,
    show: impl Fn(&T) -> String,
    read: impl Fn(&str) -> Option<T>,
) -> egui::Response {
    let id = ui.make_persistent_id(salt);
    let editing = ui.memory(|memory| memory.has_focus(id));
    let mut text = editing
        .then(|| ui.data_mut(|data| data.get_temp::<String>(id)))
        .flatten()
        .unwrap_or_else(|| show(value));
    let valid = read(&text).is_some();
    let mut edit = egui::TextEdit::singleline(&mut text)
        .id(id)
        .desired_width(width)
        .margin(vec2(8.0, 6.0));
    if !valid {
        edit = edit.text_color(ui.visuals().error_fg_color);
    }
    let response = ui.add(edit);
    if response.changed()
        && let Some(new) = read(&text)
    {
        *value = new;
    }
    ui.data_mut(|data| data.insert_temp(id, text));
    response
}

pub fn text(ui: &mut Ui, icon: char, name: &str, help: &str, value: &mut String, width: f32) {
    row(ui, icon, name, help, |ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(width)
                .margin(vec2(8.0, 6.0)),
        );
    });
}

/// A duration written as `250ms`, `2.5s`, `10m` or `4h`.
pub fn duration(ui: &mut Ui, icon: char, name: &str, help: &str, value: &mut Dur) {
    row(ui, icon, name, help, |ui| {
        typed(ui, name, value, 80.0, Dur::to_string, |text| {
            Dur::parse(text.trim()).ok()
        });
    });
}

/// Items separated by commas.
pub fn list(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut Vec<String>,
    width: f32,
) {
    typed(
        ui,
        salt,
        value,
        width,
        |items| items.join(", "),
        |text| Some(split(text)),
    );
}

pub fn split(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Levels from 0 to 100 separated by commas.
pub fn levels(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, value: &mut Vec<u8>) {
    typed(ui, salt, value, 120.0, |levels| join(levels), read_levels);
}

fn join(items: &[impl Display]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn read_levels(text: &str) -> Option<Vec<u8>> {
    split(text)
        .iter()
        .map(|item| item.parse().ok().filter(|&level| level <= 100))
        .collect()
}

/// A note under the rows of a card.
pub fn note(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().color(palette().dim));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists() {
        assert_eq!(split(" C, D,,E "), ["C", "D", "E"]);
        assert_eq!(read_levels("80, 95"), Some(vec![80, 95]));
        assert_eq!(read_levels(""), Some(vec![]));
        assert_eq!(read_levels("80, 200"), None);
    }
}
