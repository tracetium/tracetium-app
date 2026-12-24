//! After a save that adds or deletes records the board is read again from its file, and the object ids follow the
//! file. What the session keeps by id is taken along here: the pours that wait for Repour Modified, a masked or dimmed
//! filter result, and the objects of the last rule check and DFM check. Without this they would name other objects.
use crate::project::{LoadedBoard, OpenProject};
use std::collections::BTreeMap;
use tr_model::{Board, ObjKind, ObjectId, Rect};
use tr_render::board_pick;

/// Old object id → id in the board read again.
#[derive(Default)]
pub(crate) struct NewIds(BTreeMap<ObjectId, ObjectId>);

/// Where an object is; the file may round by less than [`ROUNDING`].
fn place(b: &Board, id: ObjectId) -> Rect {
    match b.kind_of(id) {
        Some(ObjKind::Component) => b
            .component(tr_model::ComponentId(id.0))
            .map_or(Rect::EMPTY, |c| Rect::new(c.position, c.position)),
        Some(ObjKind::Polygon) => b
            .polygon(tr_model::PolygonId(id.0))
            .map_or(Rect::EMPTY, |p| p.outline.bbox()),
        _ => board_pick::object_box(b, id),
    }
}

const ROUNDING: tr_model::Coord = tr_model::units::UNITS_PER_NM * 100;

fn same_place(a: Rect, b: Rect) -> bool {
    let near = |p: tr_model::Point, q: tr_model::Point| {
        (p.x - q.x).abs() <= ROUNDING && (p.y - q.y).abs() <= ROUNDING
    };
    a == b || (!a.is_empty() && !b.is_empty() && near(a.min, b.min) && near(a.max, b.max))
}

impl NewIds {
    /// The objects of one kind come back in the same order. A kind with another number of objects, and an object that
    /// is not at its place, get no new id: better forgotten than mistaken for another one.
    pub(crate) fn between(old: &Board, new: &Board) -> Self {
        let mut ids = BTreeMap::new();
        macro_rules! kinds {
            ($($store:ident),*) => {$(
                if old.$store().len() == new.$store().len() {
                    let pairs = old.$store().iter().zip(new.$store().iter());
                    ids.extend(pairs.map(|(a, b)| (ObjectId::from(a.id), ObjectId::from(b.id))));
                }
            )*};
        }
        kinds!(
            components, pads, tracks, arcs, vias, fills, regions, polygons, texts, bodies, keepouts
        );
        ids.retain(|a, b| same_place(place(old, *a), place(new, *b)));
        NewIds(ids)
    }

    fn of(&self, id: ObjectId) -> Option<ObjectId> {
        self.0.get(&id).copied()
    }

    fn follow(&self, v: &mut tr_check::Violation) {
        v.objects = v.objects.iter().filter_map(|id| self.of(*id)).collect();
    }
}

/// `board`, just read from the file `lb` was saved to, takes the place of the board of `lb`; the undo history starts
/// again. The caller hands the result to [`OpenProject::follow_new_ids`].
pub(crate) fn read_again(lb: &mut LoadedBoard, board: Board) -> NewIds {
    let ids = NewIds::between(&lb.ed.board, &board);
    let rev = lb.ed.revision + 1;
    lb.ed = tr_edit::BoardEditor::new(board);
    lb.ed.revision = rev;
    lb.modified_pours = (lb.modified_pours.iter())
        .filter_map(|p| ids.of((*p).into()))
        .map(|id| tr_model::PolygonId(id.0))
        .collect();
    // the cutouts of the file are what the watch starts from, not a change
    crate::pour_edit::note_cutouts(lb);
    ids
}

impl OpenProject {
    /// What the session keeps by object id about the board `doc` (see the module).
    pub(crate) fn follow_new_ids(&mut self, doc: &str, ids: &NewIds) {
        if let Some(sel) = self.board_selection.get_mut(doc) {
            sel.clear();
        }
        if let Some(f) = self.result_filter.get_mut(doc) {
            let new = f.ids.iter().filter_map(|id| ids.of(ObjectId(*id)));
            f.ids = new.map(|id| id.0).collect();
        }
        if let Some(d) = self.drc.get_mut(doc) {
            d.result.violations.iter_mut().for_each(|v| ids.follow(v));
        }
        // (the objects of a check of fabrication files are not the board's)
        if let Some(d) = self.dfm.get_mut(doc).filter(|d| d.files.is_none()) {
            (d.result.findings.iter_mut()).for_each(|f| ids.follow(&mut f.violation));
        }
    }
}
