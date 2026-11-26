//! Form controls. Choices come from the config schema, so a new option value
//! shows up here by itself.

use eframe::egui::{self, ComboBox, Slider, Ui};
use nutch_core::duration::Dur;
use nutch_core::hotkey::Hotkey;
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The strings a unit enum takes, read from its schema.
fn choices<T: JsonSchema>() -> Vec<String> {
    fn collect(value: &serde_json::Value, found: &mut Vec<String>) {
        if let Some(text) = value.get("const").and_then(|v| v.as_str()) {
            found.push(text.to_owned());
        }
        if let Some(values) = value.get("enum").and_then(|v| v.as_array()) {
            found.extend(values.iter().filter_map(|v| v.as_str().map(str::to_owned)));
        }
        if let Some(options) = value.get("oneOf").and_then(|v| v.as_array()) {
            for option in options {
                collect(option, found);
            }
        }
    }
    let schema = schemars::schema_for!(T);
    let mut found = Vec::new();
    collect(schema.as_value(), &mut found);
    found
}

fn text_of<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A dropdown for a unit enum of the config.
pub fn choice<T>(ui: &mut Ui, label: &str, value: &mut T)
where
    T: JsonSchema + Serialize + DeserializeOwned,
{
    ui.label(label);
    let current = text_of(value);
    ComboBox::from_id_salt(label)
        .selected_text(&current)
        .show_ui(ui, |ui| {
            for option in choices::<T>() {
                if ui.selectable_label(option == current, &option).clicked()
                    && let Ok(chosen) = serde_json::from_value(option.into())
                {
                    *value = chosen;
                }
            }
        });
    ui.end_row();
}

pub fn toggle(ui: &mut Ui, label: &str, value: &mut bool) {
    ui.label(label);
    ui.checkbox(value, "");
    ui.end_row();
}

/// A slider in milliseconds with the value as text beside it.
pub fn duration(ui: &mut Ui, label: &str, value: &mut Dur, max_ms: u64) {
    ui.label(label);
    let mut ms = value.as_millis();
    if ui
        .add(Slider::new(&mut ms, 0..=max_ms).suffix(" ms"))
        .changed()
    {
        *value = Dur::millis(ms);
    }
    ui.end_row();
}

pub fn number(ui: &mut Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.label(label);
    ui.add(Slider::new(value, range).fixed_decimals(1));
    ui.end_row();
}

/// The combination of a key press, if the config can express it.
fn pressed(ui: &Ui, win: bool) -> Option<String> {
    ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let mut parts = Vec::new();
                for (on, name) in [
                    (win, "Win"),
                    (modifiers.ctrl, "Ctrl"),
                    (modifiers.alt, "Alt"),
                    (modifiers.shift, "Shift"),
                ] {
                    if on {
                        parts.push(name);
                    }
                }
                parts.push(key.name());
                let text = parts.join("+");
                Hotkey::parse(&text).is_ok().then_some(text)
            }
            _ => None,
        })
    })
}

/// A hotkey as editable text with a button that captures the next combination.
/// `capturing` holds the label of the field that is capturing.
pub fn hotkey(
    ui: &mut Ui,
    label: &'static str,
    value: &mut String,
    capturing: &mut Option<&'static str>,
) {
    ui.label(label);
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(value).desired_width(160.0));
        let active = *capturing == Some(label);
        let button = if active {
            "Press keys\u{2026}"
        } else {
            "Capture"
        };
        if ui.button(button).clicked() {
            *capturing = (!active).then_some(label);
        }
        if active {
            if let Some(text) = pressed(ui, crate::system::windows_key_down()) {
                *value = text;
                *capturing = None;
            }
            ui.ctx().request_repaint();
        }
        if let Err(err) = Hotkey::parse(value) {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
    });
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use nutch_core::config::{AppMode, ReducedMotion, Shape};

    use super::*;

    #[test]
    fn reads_the_choices_from_the_schema() {
        assert_eq!(choices::<Shape>(), ["pill", "notch"]);
        assert_eq!(choices::<ReducedMotion>(), ["auto", "on", "off"]);
        assert_eq!(choices::<AppMode>(), ["strip", "hide", "normal"]);
        assert_eq!(text_of(&Shape::Notch), "notch");
    }
}
