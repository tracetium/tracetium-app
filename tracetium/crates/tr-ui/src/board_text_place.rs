//! Properties of one or more board components: the automatic place of the designator and comment (Q-137).
use super::BoardPropChange;
use std::collections::BTreeSet;
use tr_model::auto_text::AutoPlace;
use tr_model::{Board, ComponentId, TextRole};

const MANUAL: &str = "Manual";
const HOVER: &str = "Where the string stands around the component. An automatic place is worked out again when the \
component is rotated or flipped; Manual leaves the string where it is and it turns with the component.";

/// "Designator Position" and "Comment Position": Manual or one of nine automatic places. Different values in a
/// selection show "*"; a choice applies to all components in one undo step.
pub(crate) fn rows(
    ui: &mut egui::Ui,
    board: &Board,
    comps: &[ComponentId],
) -> Option<BoardPropChange> {
    let mut change = None;
    let of: BTreeSet<ComponentId> = comps.iter().copied().collect();
    let key = key_of(comps);
    // a KiCad board has no such places
    if tr_model::units::file_unit() == tr_model::units::FILE_UNIT_KICAD {
        return None;
    }
    egui::Grid::new(("bp_text_place", key))
        .num_columns(2)
        .show(ui, |ui| {
            for (role, label) in [
                (TextRole::Designator, "Designator Position"),
                (TextRole::Comment, "Comment Position"),
            ] {
                change = row(ui, board, (&of, key), role, label).or(change.take());
            }
        });
    change
}

fn row(
    ui: &mut egui::Ui,
    board: &Board,
    (comps, key): (&BTreeSet<ComponentId>, u64),
    role: TextRole,
    label: &'static str,
) -> Option<BoardPropChange> {
    let strings = board.strings_of(comps, role);
    let (with, places): (Vec<ComponentId>, Vec<Option<AutoPlace>>) =
        strings.map(|(c, t)| (c, t.auto_place)).unzip();
    let first = *places.first()?;
    let same = places.iter().all(|p| *p == first);
    let name = |p: Option<AutoPlace>| p.map_or(MANUAL, AutoPlace::name);
    let mut picked = None;
    ui.label(label).on_hover_text(HOVER);
    egui::ComboBox::from_id_salt(("bp_text_place", key, label))
        .selected_text(if same { name(first) } else { "*" })
        .height(320.0)
        .show_ui(ui, |ui| {
            // the outlines of the components are worked out only while the list is open
            let refused = board.auto_places_refused(&with, role);
            let why = refused.values().next();
            let all: BTreeSet<ComponentId> = with.iter().copied().collect();
            let some = refused.len() < all.len();
            let now = |p| same && p == first;
            if ui.selectable_label(now(None), MANUAL).clicked() {
                picked = Some(None);
            }
            for p in AutoPlace::all().map(Some) {
                let item = egui::Button::selectable(now(p), name(p));
                let mut r = ui.add_enabled(some, item);
                if let Some(why) = why {
                    r = r.on_disabled_hover_text(*why);
                }
                if r.clicked() {
                    picked = Some(p);
                }
            }
            if let Some(why) = why.filter(|_| some) {
                ui.weak(format!("{} of {} would stay", refused.len(), all.len()))
                    .on_hover_text(*why);
            }
        })
        .response
        .on_hover_text(HOVER);
    ui.end_row();
    let place = picked.filter(|p| !(same && *p == first))?;
    let change = move |b: &mut tr_model::BoardBuilder| {
        b.set_text_places(&with, role, place);
    };
    Some(BoardPropChange::edit(&format!("Change {label}"), change))
}

fn key_of(comps: &[ComponentId]) -> u64 {
    comps
        .iter()
        .fold(0, |h, c| h.wrapping_mul(31).wrapping_add(c.0))
}
