//! Typed fields of the rules editor: text that is taken when the field is left, lengths in the window's units.

use super::{fmt_len, labeled, Coord};

/// A text field that keeps what is typed until it is left; Enter or leaving returns the text when it differs from
/// `value`. `ok` tells whether the typed text could be taken (else it is drawn red).
pub(super) fn commit_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &str,
    width: f32,
    label: &str,
    ok: impl Fn(&str) -> bool,
) -> Option<String> {
    // a global id: a line that appears above the field (an error text) must not move the keyboard focus away
    let id = egui::Id::new(("rules_editor_field", salt));
    let mut buf = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let bad = buf != value && !ok(&buf);
    let mut edit = egui::TextEdit::singleline(&mut buf)
        .id(id.with("edit"))
        .desired_width(width);
    if bad {
        edit = edit.text_color(ui.visuals().error_fg_color);
    }
    let r = ui.add(edit);
    labeled(&r, egui::WidgetType::TextEdit, &format!("{label} field"));
    if r.has_focus() || r.changed() || buf != value {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if buf != value && ok(&buf) {
            return Some(buf);
        }
    }
    None
}

/// A length typed for a rule: not negative and not longer than a file can hold (a longer one would read back as 0).
pub(super) fn rule_length(text: &str, unit: Coord) -> Option<Coord> {
    crate::parse_length(text, unit).filter(|v| (0..=tr_model::units::MAX_REFEDA).contains(v))
}

/// A length in the window's units; `Some` = a new value was entered.
pub(super) fn length_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    value: Coord,
    mil: bool,
) -> Option<Coord> {
    length_or_na_field(ui, salt, label, Some(value), mil)
}

/// [`length_field`]; without a value it shows "N/A", and every length typed is a new one.
pub(super) fn length_or_na_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    value: Option<Coord>,
    mil: bool,
) -> Option<Coord> {
    let unit = if mil {
        tr_model::units::UNITS_PER_MIL
    } else {
        tr_model::units::UNITS_PER_MM
    };
    let parse = move |s: &str| rule_length(s, unit);
    let shown = value.map_or_else(|| "N/A".to_string(), |v| fmt_len(v, mil));
    commit_field(ui, (salt, mil), &shown, 110.0, label, |s| {
        parse(s).is_some()
    })
    .and_then(|s| parse(&s))
    .filter(|v| Some(*v) != value)
}
