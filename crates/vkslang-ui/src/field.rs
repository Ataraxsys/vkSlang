//! Number fields that apply what was typed only once it is finished.
//!
//! A DragValue applies every keystroke: typing 320 first sets 3, and the
//! settings recomputed from that 3 rewrite the field before the 2 arrives.
//! Here the text stays as typed while the field has focus, and the value is
//! applied on Enter or when the field loses focus.

use eframe::egui;
use std::fmt::Display;
use std::ops::RangeInclusive;
use std::str::FromStr;

/// An integer field; true when a new value was applied this frame.
pub fn number<T>(ui: &mut egui::Ui, value: &mut T, range: RangeInclusive<T>) -> bool
where
    T: FromStr + Display + PartialOrd + Copy + Send + Sync + 'static,
{
    let id = ui.next_auto_id();
    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.to_string());
    let response = ui.add(egui::TextEdit::singleline(&mut text).id(id).desired_width(48.0));
    let done = response.lost_focus() || (response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
    if response.has_focus() && !done {
        ui.data_mut(|d| d.insert_temp(id, text));
        return false;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    if !done {
        return false;
    }
    match text.trim().parse::<T>() {
        Ok(v) => {
            let v = if v < *range.start() {
                *range.start()
            } else if v > *range.end() {
                *range.end()
            } else {
                v
            };
            let changed = v != *value;
            *value = v;
            changed
        }
        Err(_) => false,
    }
}
