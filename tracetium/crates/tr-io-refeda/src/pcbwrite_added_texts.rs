//! PcbDoc writer: the designator and comment strings of components that are not in the file yet. A child module of
//! `pcbwrite` (G23 split).
use tr_model::{Board, BoardBuilder, ComponentId, Text, TextRole};

/// The board to write when the strings of an added component need work; `None` = they are fine as they are.
///
/// A component without them gets both, hidden: RefEDA names one without a designator string "Designator1" and puts two
/// strings at (0, 0) (Q-137, measured). Whatever command added the component, it comes through here.
///
/// Change Component Footprint moves the placed strings of the old component to the new one: they keep their object ids,
/// but their records go with the old component and are written again with the new one, after every string of the file.
/// So every string of every added component gets a new id (same values), component by component.
pub(super) fn of_added_components(orig: &Board, edited: &Board) -> Option<Board> {
    let added = |c: ComponentId| orig.components().get(c).is_none();
    let of_added = |t: &&Text| t.component.is_some_and(added);
    let strings = || edited.texts().iter().filter(of_added);
    let moved = strings().any(|t| orig.texts().get(t.id).is_some());
    let has: std::collections::HashSet<(ComponentId, TextRole)> = strings()
        .filter(|t| t.is_component_string())
        .filter_map(|t| Some((t.component?, t.role)))
        .collect();
    let new = edited
        .components()
        .iter()
        .map(|c| c.id)
        .filter(|c| added(*c));
    let new: Vec<ComponentId> = new.collect();
    let both = [TextRole::Designator, TextRole::Comment];
    let lacks = |c: &&ComponentId| both.iter().any(|r| !has.contains(&(**c, *r)));
    let bare: Vec<ComponentId> = new.iter().filter(lacks).copied().collect();
    if !moved && bare.is_empty() {
        return None;
    }
    let mut b = BoardBuilder::from_board(edited.clone());
    for c in bare {
        b.complete_component_texts(c);
    }
    let mut texts: std::collections::HashMap<ComponentId, Vec<Text>> = Default::default();
    for t in b.board().texts().iter() {
        if let Some(c) = t.component.filter(|c| added(*c)) {
            texts.entry(c).or_default().push(t.clone());
        }
    }
    for t in new.iter().filter_map(|c| texts.remove(c)).flatten() {
        b.remove(t.id);
        let id = b.add_text(t.layer, t.position, t.height, &t.text);
        if let Some(x) = b.text_mut(id) {
            *x = Text { id, ..t };
        }
    }
    Some(b.build())
}
