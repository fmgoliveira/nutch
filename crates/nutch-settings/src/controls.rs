//! Cards, rows and form controls. Choices come from the config schema, so a new
//! option value shows up here by itself.

use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, CornerRadius, CursorIcon, Frame, Layout, Margin,
    Response, RichText, Sense, Stroke, Ui, vec2,
};
use nutch_core::duration::Dur;
use nutch_core::hotkey::Hotkey;
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::theme::{self, PILL, card_radius, palette};

/// Up to this many choices show side by side instead of in a dropdown.
const SEGMENTS: usize = 3;
const SEGMENT: f32 = 68.0;
const ROW_HEIGHT: f32 = 40.0;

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

/// `five_hour` reads as `Five hour`.
fn title(option: &str) -> String {
    if option == "oled" {
        return "OLED".to_owned();
    }
    let words = option.replace('_', " ");
    let mut letters = words.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// A heading above a card, then the card.
pub fn section<R>(ui: &mut Ui, heading: &str, rows: impl FnOnce(&mut Ui) -> R) -> R {
    if !heading.is_empty() {
        ui.add_space(10.0);
        ui.label(RichText::new(heading).font(theme::semibold(14.0)));
        ui.add_space(2.0);
    }
    card(ui, rows)
}

pub fn card<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette();
    let shown = Frame::new()
        .fill(p.tile)
        .corner_radius(CornerRadius::same(card_radius()))
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            contents(ui)
        });
    // The island's top highlight.
    let rect = shown.response.rect;
    let inset = f32::from(card_radius());
    ui.painter().hline(
        (rect.left() + inset)..=(rect.right() - inset),
        rect.top() + 0.5,
        Stroke::new(1.0, p.highlight),
    );
    shown.inner
}

/// Space between the rows of a card: the island has no lines inside.
pub fn divider(ui: &mut Ui) {
    ui.add_space(4.0);
}

/// A setting: icon, title and explanation on the left, its control on the
/// right.
pub fn row<R>(
    ui: &mut Ui,
    icon: char,
    name: &str,
    help: &str,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = palette();
    ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(vec2(24.0, ROW_HEIGHT), Sense::hover());
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon,
            theme::icon(16.0),
            p.dim,
        );
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let lines = if help.is_empty() { 20.0 } else { 36.0 };
            ui.add_space((ROW_HEIGHT - lines).max(0.0) / 2.0);
            ui.label(name);
            if !help.is_empty() {
                ui.label(RichText::new(help).small().color(p.dim));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control)
            .inner
    })
    .inner
}

/// A row that opens a page: it answers the pointer as a whole.
pub fn link(ui: &mut Ui, icon: char, name: &str, help: &str) -> Response {
    let p = palette();
    let size = vec2(ui.available_width(), ROW_HEIGHT + 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Room for the hover around the text, which lines up with other rows.
    let shown = rect.expand2(vec2(8.0, 0.0));
    let painter = ui.painter();
    if response.hovered() || response.has_focus() {
        painter.rect_filled(shown, 10.0, p.tile_hover);
    }
    let y = rect.center().y;
    let text = |x: f32, at: Align2, y: f32, words: String, font, color| {
        painter.text(egui::pos2(x, y), at, words, font, color);
    };
    let left = rect.left();
    let glyph = Align2::CENTER_CENTER;
    text(left + 12.0, glyph, y, icon.into(), theme::icon(16.0), p.dim);
    let small = egui::TextStyle::Small.resolve(ui.style());
    let body = egui::TextStyle::Body.resolve(ui.style());
    let x = left + 38.0;
    text(x, Align2::LEFT_CENTER, y - 9.0, name.into(), body, p.ink);
    text(x, Align2::LEFT_CENTER, y + 9.0, help.into(), small, p.dim);
    let end = rect.right() - 8.0;
    text(end, glyph, y, '\u{E76C}'.into(), theme::icon(11.0), p.dim);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// An on/off switch.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let p = palette();
    let (rect, mut response) = ui.allocate_exact_size(vec2(42.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let radius = rect.height() / 2.0;
    let track = if *on {
        p.active
    } else if response.hovered() {
        p.track.gamma_multiply(1.3)
    } else {
        p.track
    };
    let painter = ui.painter();
    painter.rect_filled(rect, radius, track);
    let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
    let knob = if *on { p.on_active } else { p.dim };
    let grow = if response.hovered() { 1.0 } else { 0.0 };
    painter.circle_filled(egui::pos2(x, rect.center().y), 6.5 + grow, knob);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn toggle(ui: &mut Ui, icon: char, name: &str, help: &str, value: &mut bool) {
    row(ui, icon, name, help, |ui| {
        switch(ui, value);
    });
}

/// A control for a unit enum of the config: segments for a few values, a
/// dropdown for more.
pub fn choice_control<T>(ui: &mut Ui, id: &str, value: &mut T)
where
    T: JsonSchema + Serialize + DeserializeOwned,
{
    let options = choices::<T>();
    let current = text_of(value);
    let mut chosen = None;
    if options.len() <= SEGMENTS {
        // Sized up front: a frame in a right-to-left row would take it all.
        let count = options.len() as f32;
        let size = vec2(count * SEGMENT + (count - 1.0) * 2.0 + 4.0, 28.0);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            let p = palette();
            ui.painter().rect_filled(ui.max_rect(), PILL, p.tile_hover);
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding = vec2(0.0, 2.0);
            ui.spacing_mut().interact_size.y = 24.0;
            // The track shows 2 px around the segments.
            ui.add_space(2.0);
            for option in &options {
                let selected = *option == current;
                let text =
                    RichText::new(title(option)).color(if selected { p.on_active } else { p.dim });
                let fill = if selected {
                    p.active
                } else {
                    Color32::TRANSPARENT
                };
                let button = egui::Button::new(text).fill(fill);
                if ui
                    .add_sized(vec2(SEGMENT, 24.0), button)
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    chosen = Some(option.clone());
                }
            }
        });
    } else {
        ComboBox::from_id_salt(id)
            .selected_text(title(&current))
            .show_ui(ui, |ui| {
                for option in &options {
                    if ui
                        .selectable_label(*option == current, title(option))
                        .clicked()
                    {
                        chosen = Some(option.clone());
                    }
                }
            });
    }
    if let Some(chosen) = chosen
        && let Ok(new) = serde_json::from_value(chosen.into())
    {
        *value = new;
    }
}

pub fn choice<T>(ui: &mut Ui, icon: char, name: &str, help: &str, value: &mut T)
where
    T: JsonSchema + Serialize + DeserializeOwned,
{
    row(ui, icon, name, help, |ui| choice_control(ui, name, value));
}

/// The island's slider (`docs/DESIGN.md#components`): a 6 px track filled in
/// ink with a 14 px thumb. Arrow keys step it while focused.
fn slider(ui: &mut Ui, value: &mut f64, range: (f64, f64), step: f64) -> Response {
    let p = palette();
    let (low, high) = range;
    let (rect, mut response) = ui.allocate_exact_size(vec2(180.0, 20.0), Sense::click_and_drag());
    let (left, right) = (rect.left() + 7.0, rect.right() - 7.0);
    let mut wanted = None;
    if let Some(pointer) = response.interact_pointer_pos() {
        let fraction = f64::from(((pointer.x - left) / (right - left)).clamp(0.0, 1.0));
        wanted = Some(low + fraction * (high - low));
        response.request_focus();
    }
    if response.has_focus() {
        let steps = ui.input(|input| {
            f64::from(input.num_presses(egui::Key::ArrowRight) as u32)
                - f64::from(input.num_presses(egui::Key::ArrowLeft) as u32)
        });
        if steps != 0.0 {
            wanted = Some(*value + steps * step);
        }
    }
    if let Some(wanted) = wanted {
        let snapped = ((wanted / step).round() * step).clamp(low, high);
        if (snapped - *value).abs() > step / 2.0 {
            *value = snapped;
            response.mark_changed();
        }
    }
    let fraction = ((*value - low) / (high - low)).clamp(0.0, 1.0) as f32;
    let x = egui::lerp(left..=right, fraction);
    let y = rect.center().y;
    let bar = |from: f32, to: f32| {
        egui::Rect::from_min_max(egui::pos2(from, y - 3.0), egui::pos2(to, y + 3.0))
    };
    let painter = ui.painter();
    painter.rect_filled(bar(rect.left(), rect.right()), 3.0, p.track);
    painter.rect_filled(bar(rect.left(), x), 3.0, p.active);
    let grow = if response.hovered() || response.dragged() {
        1.0
    } else {
        0.0
    };
    painter.circle_filled(egui::pos2(x, y), 6.0 + grow, p.active);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The value of a slider, beside it.
fn value_pill(ui: &mut Ui, text: String) {
    let p = palette();
    let (rect, _) = ui.allocate_exact_size(vec2(64.0, 26.0), Sense::hover());
    ui.painter().rect_filled(rect, PILL, p.tile);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(13.0),
        p.ink,
    );
}

/// A slider in milliseconds.
pub fn duration(ui: &mut Ui, icon: char, name: &str, help: &str, value: &mut Dur, max_ms: u64) {
    row(ui, icon, name, help, |ui| {
        let mut ms = value.as_millis() as f64;
        if slider(ui, &mut ms, (0.0, max_ms as f64), 10.0).changed() {
            *value = Dur::millis(ms as u64);
        }
        value_pill(ui, format!("{} ms", value.as_millis()));
    });
}

pub fn number(
    ui: &mut Ui,
    icon: char,
    name: &str,
    help: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
) {
    // Whole steps need no decimals.
    let decimals = usize::from(step < 1.0);
    row(ui, icon, name, help, |ui| {
        let mut wide = f64::from(*value);
        let bounds = (f64::from(*range.start()), f64::from(*range.end()));
        if slider(ui, &mut wide, bounds, step).changed() {
            // One decimal, so that the file stays tidy.
            *value = ((wide * 10.0).round() / 10.0) as f32;
        }
        value_pill(ui, format!("{value:.decimals$}"));
    });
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
/// `capturing` holds the name of the field that is capturing.
pub fn hotkey(
    ui: &mut Ui,
    icon: char,
    name: &'static str,
    value: &mut String,
    capturing: &mut Option<&'static str>,
) {
    let error = Hotkey::parse(value).err();
    row(ui, icon, name, error.as_deref().unwrap_or(""), |ui| {
        let active = *capturing == Some(name);
        let button = if active {
            "Press keys\u{2026}"
        } else {
            "Record"
        };
        if ui.button(button).clicked() {
            *capturing = (!active).then_some(name);
        }
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(150.0)
                .margin(vec2(8.0, 6.0)),
        );
        if active {
            if let Some(text) = pressed(ui, crate::system::windows_key_down()) {
                *value = text;
                *capturing = None;
            }
            ui.ctx().request_repaint();
        }
    });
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
        assert_eq!(title("five_hour"), "Five hour");
    }
}
