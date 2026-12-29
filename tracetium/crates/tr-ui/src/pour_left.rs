//! Pours the polygon engine cannot compute, because the board or an object in or beside them lies too far from the
//! origin ([`tr_geom::reach`]). They keep the copper they have, wait in Repour Modified, and the user reads which ones
//! and why.
use crate::project::LoadedBoard;
use std::collections::{BTreeMap, BTreeSet};
use tr_geom::reach::{contours_in_reach, pourable, LeftWhy, REACH_TEXT};
use tr_model::{Board, Contour, PolygonId};

/// The pours in use (not the shelved ones) that cannot be computed, and why.
pub fn left_pours(b: &Board) -> BTreeMap<PolygonId, LeftWhy> {
    let mut left = pourable(b).left;
    left.retain(|id, _| b.polygon(*id).is_some_and(|p| !p.shelved));
    left
}

/// The pours the user was told about, and the editor's edit count then.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeftWatch {
    told: BTreeSet<PolygonId>,
    edits: u64,
}

/// `NAME (why); NAME (why)`, at most five by name.
fn list(b: &Board, left: &[(PolygonId, LeftWhy)]) -> String {
    let name = |id| b.polygon(id).map_or("?", |p| p.name.as_str());
    let mut parts: Vec<String> = left
        .iter()
        .take(5)
        .map(|(id, why)| format!("{} ({why})", name(*id)))
        .collect();
    if left.len() > 5 {
        parts.push(format!("and {} more", left.len() - 5));
    }
    parts.join("; ")
}

/// After a repour command on the pours `set`: those that were poured are no longer modified, those that could not be
/// are. `line` = the result line of the command; the pours that were not poured are added to it.
pub fn after_repour(lb: &mut LoadedBoard, set: &[PolygonId], line: String) -> String {
    let left = left_pours(lb.board());
    lb.modified_pours.retain(|id| !set.contains(id));
    let asked: Vec<(PolygonId, LeftWhy)> = left
        .iter()
        .filter(|(id, _)| set.contains(id))
        .map(|(id, why)| (*id, *why))
        .collect();
    lb.modified_pours.extend(asked.iter().map(|(id, _)| *id));
    lb.left_watch.told.extend(asked.iter().map(|(id, _)| *id));
    if asked.is_empty() {
        return line;
    }
    format!(
        "[Warning] {line}; {} polygon(s) NOT poured, they keep their old copper: {}",
        asked.len(),
        list(lb.board(), &asked)
    )
}

/// The pours `ids` were poured again on their own: those that could be are no longer modified.
pub fn poured(lb: &mut LoadedBoard, ids: &[PolygonId]) {
    if lb.modified_pours.is_empty() {
        return;
    }
    let left = left_pours(lb.board());
    lb.modified_pours
        .retain(|id| !ids.contains(id) || left.contains_key(id));
}

/// Once per frame after the edits of a board, when pours are poured again on their own: the message about pours that
/// an edit put (or found) out of range, once for each pour. They wait in Repour Modified.
pub fn watch(lb: &mut LoadedBoard, auto_repour: bool, busy: bool) -> Option<String> {
    let edits = lb.ed.edit_count();
    if !auto_repour || busy || lb.ed.dragging() || lb.left_watch.edits == edits {
        return None;
    }
    lb.left_watch.edits = edits;
    let left = left_pours(lb.board());
    lb.left_watch.told.retain(|id| left.contains_key(id));
    let told = &mut lb.left_watch.told;
    let new: Vec<(PolygonId, LeftWhy)> = left
        .into_iter()
        .filter(|(id, _)| told.insert(*id))
        .collect();
    if new.is_empty() {
        return None;
    }
    lb.modified_pours.extend(new.iter().map(|(id, _)| *id));
    Some(format!(
        "[Warning] {} polygon(s) cannot be poured, they keep their old copper: {}",
        new.len(),
        list(lb.board(), &new)
    ))
}

/// Why a command cannot compute with the outlines of the pours `ids`, `None` = it can.
pub fn outlines_refused(b: &Board, ids: &[PolygonId]) -> Option<String> {
    let far: Vec<&str> = ids
        .iter()
        .filter_map(|id| b.polygon(*id))
        .filter(|p| !contours_in_reach([&p.outline]))
        .map(|p| p.name.as_str())
        .collect();
    (!far.is_empty()).then(|| refusal(&far.join(", ")))
}

/// Why `contours` (called `what`) cannot be computed with, `None` = they can.
pub fn contours_refused<'a>(
    what: &str,
    contours: impl IntoIterator<Item = &'a Contour>,
) -> Option<String> {
    (!contours_in_reach(contours)).then(|| refusal(what))
}

fn refusal(what: &str) -> String {
    format!("{what} reaches farther than {REACH_TEXT} – nothing changed")
}
