//! Properties of one or more board components: the automatic place of the designator and comment (Q-137).
use super::BoardPropChange;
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
    let key = comps.first()?.0;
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
                change = row(ui, board, comps, role, label).or(change.take());
            }
        });
    change
}

fn row(
    ui: &mut egui::Ui,
    board: &Board,
    comps: &[ComponentId],
    role: TextRole,
    label: &'static str,
) -> Option<BoardPropChange> {
    let with: Vec<ComponentId> = comps
        .iter()
        .copied()
        .filter(|c| board.component_strings(*c, role).next().is_some())
        .collect();
    let strings = with.iter().flat_map(|c| board.component_strings(*c, role));
    let places: Vec<Option<AutoPlace>> = strings.map(|t| t.auto_place).collect();
    let first = *places.first()?;
    let same = places.iter().all(|p| *p == first);
    let refused: Vec<&str> = with
        .iter()
        .filter_map(|c| board.auto_place_refused(*c, role))
        .collect();
    let name = |p: Option<AutoPlace>| p.map_or(MANUAL, AutoPlace::name);
    let mut picked = None;
    ui.label(label).on_hover_text(HOVER);
    egui::ComboBox::from_id_salt(("bp_text_place", key_of(comps), label))
        .selected_text(if same { name(first) } else { "*" })
        .height(320.0)
        .show_ui(ui, |ui| {
            let now = |p| same && p == first;
            if ui.selectable_label(now(None), MANUAL).clicked() {
                picked = Some(None);
            }
            for p in AutoPlace::all().map(Some) {
                let item = egui::Button::selectable(now(p), name(p));
                let mut r = ui.add_enabled(refused.len() < with.len(), item);
                if let Some(why) = refused.first() {
                    r = r.on_disabled_hover_text(*why);
                }
                if r.clicked() {
                    picked = Some(p);
                }
            }
        })
        .response
        .on_hover_text(HOVER);
    ui.end_row();
    if let Some(why) = refused.first().filter(|_| refused.len() < with.len()) {
        ui.label("");
        let n = refused.len();
        ui.weak(format!("{n} of {} stay as they are", with.len()))
            .on_hover_text(*why);
        ui.end_row();
    }
    let place = picked.filter(|p| !(same && *p == first))?;
    Some(BoardPropChange::edit(
        &format!("Change {label}"),
        move |b| {
            for c in with {
                b.set_text_place(c, role, place);
            }
        },
    ))
}

fn key_of(comps: &[ComponentId]) -> u64 {
    comps
        .iter()
        .fold(0, |h, c| h.wrapping_mul(31).wrapping_add(c.0))
}
