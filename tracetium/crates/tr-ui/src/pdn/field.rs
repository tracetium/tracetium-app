//! A text field for a number with a unit: Enter or leaving the field takes the value, Esc drops what was typed, and a
//! text that is no value keeps the old one and says why below the fields.

use egui::{Id, Key, TextEdit, Ui};

use super::value::Unit;

/// Smallest and largest stored number a field takes.
pub type Range = (i64, i64);

/// The largest number the setup holds, both ways.
pub const ANY: Range = (-(1 << 53), 1 << 53);
pub const NOT_NEGATIVE: Range = (0, 1 << 53);

const WIDTH: f32 = 76.0;
/// Where the field that had the keyboard last is kept.
const EDITED: &str = "pdn_field_edited";

/// The parts of a field that stay the same.
pub struct Spec<'a> {
    /// Drawn in front of the field.
    pub label: &'a str,
    /// Accessible name: the label with what it belongs to.
    pub name: &'a str,
    pub unit: Unit,
    pub range: Range,
    /// Drawn in the empty field.
    pub empty: &'a str,
}

/// Draws the field. `Some` when the user has given another value (`Some(None)`: emptied it).
pub fn show(
    ui: &mut Ui,
    id: Id,
    spec: &Spec<'_>,
    stored: Option<i64>,
) -> (egui::Response, Option<Option<i64>>) {
    ui.label(spec.label);
    let (draft_id, note_id) = (id.with("draft"), id.with("note"));
    let draft: Option<String> = ui.data(|d| d.get_temp(draft_id));
    let mut text = draft
        .clone()
        .unwrap_or_else(|| stored.map_or_else(String::new, |v| spec.unit.text(v)));
    let field = ui
        .add(
            TextEdit::singleline(&mut text)
                .id(id)
                .desired_width(WIDTH)
                // a table gives a new field only the width of its heading
                .min_size(egui::vec2(WIDTH, 0.0))
                .hint_text(spec.empty),
        )
        .on_hover_text(spec.unit.hint());
    name(ui, &field, spec.name);
    if field.changed() {
        ui.data_mut(|d| {
            d.insert_temp(draft_id, text.clone());
            d.remove_temp::<String>(note_id);
        });
    }
    if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(Id::new(EDITED), id));
    }
    let typed = field.changed() || draft.is_some();
    if field.has_focus() || !typed {
        return (field, None);
    }
    ui.data_mut(|d| d.remove_temp::<String>(draft_id));
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        return (field, None);
    }
    match read(spec, &text) {
        Ok(v) if v != stored => (field, Some(v)),
        Ok(_) => (field, None),
        Err(e) => {
            ui.data_mut(|d| d.insert_temp(note_id, format!("{}: {e}", spec.label)));
            (field, None)
        }
    }
}

/// Takes the keyboard from a field of the panel, so that it gives its value the next time it is drawn. False: no field
/// of the panel has the keyboard.
pub fn leave(ctx: &egui::Context) -> bool {
    let id: Option<Id> = ctx.data(|d| d.get_temp(Id::new(EDITED)));
    let Some(id) = id.filter(|id| ctx.memory(|m| m.has_focus(*id))) else {
        return false;
    };
    ctx.memory_mut(|m| m.surrender_focus(id));
    true
}

/// Gives a control the name a screen reader says.
pub fn name(ui: &Ui, r: &egui::Response, name: &str) {
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(name));
}

/// The value of a text, in the range of the field.
fn read(spec: &Spec<'_>, text: &str) -> Result<Option<i64>, String> {
    let v = spec.unit.parse(text)?;
    let (low, high) = spec.range;
    match v {
        Some(v) if v < low && low == 0 => Err(format!("{} is below 0", text.trim())),
        Some(v) if v < low || v > high => Err(format!(
            "{} is outside {} to {}",
            text.trim(),
            spec.unit.text(low),
            spec.unit.text(high)
        )),
        v => Ok(v),
    }
}

/// Why the last text of a field was not taken, until it is typed into again.
pub fn note(ui: &Ui, id: Id) -> Option<String> {
    ui.data(|d| d.get_temp(id.with("note")))
}
