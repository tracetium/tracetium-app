//! After a save that adds or deletes records the board is read again from its file, and the object ids follow the
//! file. What the session keeps by id is taken along here: the pours that wait for Repour Modified, a masked or dimmed
//! filter result, highlighted nets, the last rule check and DFM check with their rows in Messages, a check that still
//! runs, and the open windows (Polygon Pour Manager, design rules, Edit Net, a pour
//! waiting for the click on its net). Else they would name other objects.
//!
//! A new field that keeps ids of board objects from one frame to the next belongs in one of the `follow…` functions.
use crate::messages::Target;
use crate::project::{LoadedBoard, OpenProject};
use crate::TracetiumApp;
use std::collections::BTreeMap;
use std::sync::Arc;
use tr_model::{
    Board, KeepoutGeom, NetId, ObjKind, ObjectId, Point, PolygonId, Rect, Rule, RuleId,
};
use tr_render::board_pick;

/// Old id → id in the board read again (objects, nets and rules).
#[derive(Debug, Default)]
pub(crate) struct NewIds(BTreeMap<ObjectId, ObjectId>);

/// Where an object is; the file may round by less than [`ROUNDING`]. `None`: it has no place to compare.
fn place(b: &Board, id: ObjectId) -> Option<Rect> {
    let at = |p: Point| Rect::new(p, p);
    let r = match b.kind_of(id)? {
        ObjKind::Component => at(b.component(tr_model::ComponentId(id.0))?.position),
        ObjKind::Polygon => b.polygon(PolygonId(id.0))?.outline.bbox(),
        ObjKind::Body => {
            let body = b.bodies().get(tr_model::BodyId(id.0))?;
            at(body.position).union(body.outline.bbox())
        }
        ObjKind::Keepout => match &b.keepouts().get(tr_model::KeepoutId(id.0))?.geom {
            KeepoutGeom::Area(s) => s.outer.bbox(),
            KeepoutGeom::Track { start, end, .. } => at(*start).union(at(*end)),
            KeepoutGeom::Arc { center, radius, .. } => at(*center).inflate(*radius),
        },
        _ => board_pick::object_box(b, id),
    };
    (!r.is_empty()).then_some(r)
}

const ROUNDING: tr_model::Coord = tr_model::units::UNITS_PER_NM * 100;

fn same_place(a: Option<Rect>, b: Option<Rect>) -> bool {
    let near = |p: Point, q: Point| p.x.abs_diff(q.x).max(p.y.abs_diff(q.y)) <= ROUNDING as u64;
    let same = |a: Rect, b: Rect| near(a.min, b.min) && near(a.max, b.max);
    a.zip(b).is_some_and(|(a, b)| same(a, b))
}

/// `a` paired with the rule of `new` that stands where `a` stands in `old`, among the rules `same` holds for. `None`
/// when the two boards have another number of such rules.
fn in_turn<'a>(
    a: &Rule,
    old: &[&Rule],
    new: &[&'a Rule],
    same: impl Fn(&Rule) -> bool,
) -> Option<&'a Rule> {
    let old = old.iter().filter(|r| same(r));
    let new: Vec<_> = new.iter().filter(|r| same(r)).collect();
    let at = old.clone().position(|r| r.id == a.id)?;
    (old.count() == new.len()).then(|| *new[at])
}

/// The rules of `old` and where they are in `new`. The order of the rules says nothing: the extra view rules of a
/// changed rule are made again behind all the others, and a saved file lists a new rule by its priority, not last.
/// A rule with a record goes by its `UNIQUEID`, one without (or with an id the board has twice, or a new one that got
/// its id in the save) by type and name; an extra view rule follows the rule it is generated from.
fn rule_pairs(old: &Board, new: &Board) -> Vec<(RuleId, RuleId)> {
    fn of_file(b: &Board) -> Vec<&Rule> {
        b.rules().iter().filter(|r| !r.is_derived()).collect()
    }
    fn views(b: &Board, of: RuleId) -> Vec<&Rule> {
        let views = b.rules().iter();
        views.filter(|r| r.derived_from == Some(of)).collect()
    }
    let (mut left_old, mut left_new) = (of_file(old), of_file(new));
    let mut pairs: Vec<(&Rule, &Rule)> = Vec::new();
    for by_id in [true, false] {
        let found = left_old.iter().filter_map(|a| {
            let same = |r: &Rule| {
                let key = if by_id {
                    r.unique_id == a.unique_id
                } else {
                    r.name == a.name
                };
                key && r.rule_type() == a.rule_type()
            };
            let once = |rules: &[&Rule]| {
                let with = rules.iter().filter(|r| r.unique_id == a.unique_id);
                with.count() == 1
            };
            if by_id && (a.unique_id.is_empty() || !once(&left_old) || !once(&left_new)) {
                return None;
            }
            Some((*a, in_turn(a, &left_old, &left_new, same)?))
        });
        let found: Vec<_> = found.collect();
        left_old.retain(|r| found.iter().all(|(a, _)| a.id != r.id));
        left_new.retain(|r| found.iter().all(|(_, b)| b.id != r.id));
        pairs.extend(found);
    }
    let mut ids: Vec<_> = pairs.iter().map(|(a, b)| (a.id, b.id)).collect();
    for (a, b) in pairs {
        let (va, vb) = (views(old, a.id), views(new, b.id));
        let pair = |v: &&Rule| {
            let same = |r: &Rule| r.rule_type() == v.rule_type();
            Some((v.id, in_turn(v, &va, &vb, same)?.id))
        };
        ids.extend(va.iter().filter_map(pair));
    }
    ids
}

impl NewIds {
    /// The objects of one kind come back in the same order. A kind with another number of objects, and an object that
    /// is not at its place, get no new id: better forgotten than mistaken for another one. Nets go by name, rules by
    /// their record (see [`rule_pairs`]).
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
        if old.nets().len() == new.nets().len() {
            let same = old.nets().iter().zip(new.nets().iter());
            let same = same.filter(|(a, b)| a.name == b.name);
            ids.extend(same.map(|(a, b)| (ObjectId::from(a.id), ObjectId::from(b.id))));
        }
        let rules = rule_pairs(old, new).into_iter();
        ids.extend(rules.map(|(a, b)| (ObjectId::from(a), ObjectId::from(b))));
        NewIds(ids)
    }

    fn of(&self, id: ObjectId) -> Option<ObjectId> {
        self.0.get(&id).copied()
    }

    fn objects(&self, ids: &mut Vec<ObjectId>) {
        *ids = ids.iter().filter_map(|id| self.of(*id)).collect();
    }

    pub(crate) fn polygon(&self, id: PolygonId) -> Option<PolygonId> {
        self.of(id.into()).map(|id| PolygonId(id.0))
    }

    pub(crate) fn rule(&self, id: RuleId) -> Option<RuleId> {
        self.of(id.into()).map(|id| RuleId(id.0))
    }

    pub(crate) fn net(&self, id: NetId) -> Option<NetId> {
        self.of(id.into()).map(|id| NetId(id.0))
    }
}

/// `board`, just read from the file `lb` was saved to, takes the place of the board of `lb`; the undo history starts
/// again. The caller hands the result to [`OpenProject::follow_new_ids`].
pub(crate) fn read_again(lb: &mut LoadedBoard, board: Board) -> NewIds {
    let ids = NewIds::between(&lb.ed.board, &board);
    let rev = lb.ed.revision + 1;
    let pads_stay = lb.ed.pads_stay.take();
    lb.ed = tr_edit::BoardEditor::new(board);
    (lb.ed.revision, lb.ed.pads_stay) = (rev, pads_stay);
    let waiting = lb.modified_pours.iter();
    lb.modified_pours = waiting.filter_map(|p| ids.polygon(*p)).collect();
    // the cutouts of the file are what the watch starts from, not a change
    crate::pour_edit::note_cutouts(lb);
    ids
}

impl OpenProject {
    /// What the session keeps by object id about the board `doc` (see the module). The windows and Messages follow
    /// in [`TracetiumApp::follow_moved_ids`].
    pub(crate) fn follow_new_ids(&mut self, doc: &str, ids: NewIds) {
        if let Some(sel) = self.board_selection.get_mut(doc) {
            sel.clear();
        }
        if let Some(f) = self.result_filter.get_mut(doc) {
            let new = f.ids.iter().filter_map(|id| ids.of(ObjectId(*id)));
            f.ids = new.map(|id| id.0).collect();
        }
        if let Some(c) = self.connections.get_mut(doc) {
            c.follow_new_ids(&ids);
        }
        self.drc_follows(doc, &ids);
        self.dfm_follows(doc, &ids);
        self.moved_ids.push((doc.to_string(), Arc::new(ids)));
    }

    fn drc_follows(&mut self, doc: &str, ids: &NewIds) {
        if let Some(d) = self.drc.get_mut(doc) {
            (d.result.violations.iter_mut()).for_each(|v| ids.objects(&mut v.objects));
        }
    }

    fn dfm_follows(&mut self, doc: &str, ids: &NewIds) {
        // (the objects of a check of fabrication files are not the board's)
        if let Some(d) = self.dfm.get_mut(doc).filter(|d| d.files.is_none()) {
            (d.result.findings.iter_mut()).for_each(|f| ids.objects(&mut f.violation.objects));
        }
    }
}

impl crate::rules_editor::RulesEditor {
    /// The board was read again after a save: the working copy, with the edits that wait, names the same rules by
    /// their new ids. It is stale only when the rules themselves differ. A rule without a new id cannot be edited on
    /// this board any more and leaves the window.
    pub(crate) fn follow_new_ids(&mut self, ids: &NewIds, board: &Board) {
        self.rules.retain_mut(|r| {
            let Some(old) = r.id else {
                return true;
            };
            r.id = ids.rule(old);
            r.id.is_some()
        });
        let same = |b: &tr_model::Rule| {
            let work = self.rules.iter().find(|r| r.id == Some(b.id));
            work.is_some_and(|r| r.original.as_ref().is_none_or(|o| *o == b.raw))
        };
        let of_board = board.rules().iter().filter(|r| !r.is_derived());
        if of_board.clone().all(same) {
            self.base = crate::rules_editor::rules_signature(board);
        }
        self.touch();
    }
}

/// Which check just finished.
pub(crate) enum Finished {
    Drc,
    Dfm,
}

impl TracetiumApp {
    /// The windows, the Messages rows and a running check follow the boards read again since the last call. Runs at
    /// the start of a frame and before anything new is made from the ids of the present board.
    pub(crate) fn follow_moved_ids(&mut self) {
        let moved = self
            .project
            .as_mut()
            .map(|p| std::mem::take(&mut p.moved_ids));
        for (doc, ids) in moved.unwrap_or_default() {
            self.messages_follow(&doc, &ids);
            if let Some(m) = self.pour_manager.as_mut().filter(|m| m.doc == doc) {
                m.follow_new_ids(&ids);
            }
            let board = self.project.as_ref().and_then(|p| p.boards.get(&doc));
            let board = board.and_then(|b| b.as_ref().ok()).map(|lb| lb.board());
            let rules = self.rules_editor.as_mut().filter(|w| w.doc == doc);
            if let (Some(w), Some(b)) = (rules, board) {
                w.follow_new_ids(&ids, b);
            }
            if self.edit_net.as_ref().is_some_and(|w| w.doc == doc) {
                self.edit_net = self.edit_net.take().and_then(|mut w| {
                    w.net = ids.net(w.net)?;
                    Some(w)
                });
            }
            if let Some((_, pours)) = self.pour_net_pick.as_mut().filter(|p| p.0 == doc) {
                *pours = pours.iter().filter_map(|p| ids.polygon(*p)).collect();
            }
            self.pour_net_pick.take_if(|p| p.1.is_empty());
            if let Some(run) = self.drc_run.as_mut().filter(|r| r.doc == doc) {
                run.moved.push(ids.clone());
            }
            if let Some(run) = self.dfm_run.as_mut().filter(|r| r.doc == doc) {
                run.moved.push(ids);
            }
        }
    }

    fn messages_follow(&mut self, doc: &str, ids: &NewIds) {
        for t in self.message_targets.iter_mut() {
            if let Target::Board {
                doc: d, objects, ..
            } = t
            {
                if d == doc {
                    ids.objects(objects);
                }
            }
        }
    }

    /// The result of a check of the board `doc` as it was before it was read again (`moved`, in that order): its
    /// findings and their rows, just listed, get the ids of the present board.
    pub(crate) fn finished_follows(&mut self, what: Finished, doc: &str, moved: &[Arc<NewIds>]) {
        for ids in moved {
            if let Some(p) = self.project.as_mut() {
                match what {
                    Finished::Drc => p.drc_follows(doc, ids),
                    Finished::Dfm => p.dfm_follows(doc, ids),
                }
            }
            self.messages_follow(doc, ids);
        }
    }
}
