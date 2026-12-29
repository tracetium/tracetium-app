//! Board editing (R3): selection-independent move commands with undo / redo on an [`tr_model::Board`].
//!
//! Structural edits (since R3 writer v1): tracks / vias added ([`BoardEditor::add_tracks`], [`BoardEditor::add_via`])
//! and free tracks / vias deleted ([`BoardEditor::delete`]) – one snapshot step each.
//!
//! v0 edits are MOVES (components with everything they own, free pads / tracks / arcs / vias / fills / regions /
//! texts) and ROTATIONS of components – exactly what the PcbDoc writer v0 can save. A move is stored as (objects, delta) and undone by the
//! opposite delta, so a step costs a few bytes even on a large board. A drag is ONE step: [`BoardEditor::drag_to`]
//! only records the delta (the UI draws the dragged objects' outlines at the delta), [`BoardEditor::drag_end`]
//! applies it once.

use std::sync::Arc;
use tr_io_refeda::pcbdoc::{follow_associative, follow_edit};
use tr_model::{
    Board, BoardBuilder, Coord, Layer, NetId, ObjKind, ObjectId, Point, TrackId, ViaId,
};

/// What a step did (undone by its inverse).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoardOp {
    /// Move by a delta.
    Move(Point),
    /// Rotate every listed COMPONENT by degrees (CCW) about its own reference point; other objects are ignored.
    Rotate(f64),
    /// Flip every listed COMPONENT to the other board side about this vertical line, `None` = the one through its own
    /// reference point; its own inverse.
    Flip(Option<Coord>),
    /// Structural step (objects added / deleted): undone / redone by swapping whole-board snapshots (since R3
    /// writer v1; boards are shared `Arc`s, so a step costs one board copy).
    Snapshot,
}

#[derive(Debug, Clone)]
pub struct BoardTxn {
    pub label: String,
    pub objects: Vec<ObjectId>,
    pub op: BoardOp,
    /// (before, after) for [`BoardOp::Snapshot`].
    pub snap: Option<(Arc<Board>, Arc<Board>)>,
}

#[derive(Debug, Clone)]
struct BoardDrag {
    objects: Vec<ObjectId>,
    /// Dimensions dragged along (indices into `Board::dimensions`, UX baseline gap 8e slice 2).
    dims: Vec<usize>,
    delta: Point,
    label: String,
}

/// A free region the board editors may copy / delete: no component, no custom pad shape – a solid copper region
/// (Place › Solid Region), a polygon pour cutout or a board cutout.
fn free_region(r: &tr_model::Region) -> bool {
    r.component.is_none() && r.pad.is_none()
}

/// A component on the board clipboard (UX baseline gap 7b): the component, everything it owns and the nets of its
/// copper parts by NAME (pads, tracks, arcs, fills, regions – in the order of `parts`).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipComponent {
    pub comp: tr_model::Component,
    pub parts: tr_model::ComponentParts,
    pub pad_nets: Vec<Option<String>>,
    pub track_nets: Vec<Option<String>>,
    pub arc_nets: Vec<Option<String>>,
    pub fill_nets: Vec<Option<String>>,
    pub region_nets: Vec<Option<String>>,
    /// User component classes the original was a member of when copied (Paste Special › Add to component
    /// class).
    pub classes: Vec<String>,
}

/// The next designator after `d` that is not in `taken` (RefEDA paste without "Duplicate designator"): the trailing
/// number counts up from the copied one (`R7` → `R8`, `R9` …); a designator without a number gets one (`J` → `J1`).
pub fn next_free_designator(d: &str, taken: &std::collections::HashSet<String>) -> String {
    let digits = d.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    let (stem, num) = d.split_at(d.len() - digits);
    let mut n: u64 = num.parse().unwrap_or(0);
    loop {
        n += 1;
        let cand = format!("{stem}{n}");
        if !taken.contains(&cand) {
            return cand;
        }
    }
}

/// Edit › Paste Special options on a board (P-pcb-0514). [`Default`] is the plain Edit › Paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteOptions {
    /// Paste on current layer: free single-layer primitives (tracks, arcs, fills, strings, regions) land on this layer
    /// instead of their own (a copy that leaves copper loses its net). Pads, vias, components and dimensions keep
    /// their layers.
    pub current_layer: Option<Layer>,
    /// Keep net name: copper keeps the net of the same name where this board has it. Off = every copy has no net.
    pub keep_nets: bool,
    /// Duplicate designator: pasted components keep the copied designator (no next free number).
    pub duplicate_designator: bool,
    /// With `keep_nets`: a net the board lacks is created (Paste Special › Keep net name, KB-0078); off =
    /// such a copy has no net (the plain Edit › Paste).
    pub create_nets: bool,
    /// Add to component class: each pasted component joins the user component classes its original was a
    /// member of (by class name; a class this board lacks is created).
    pub add_to_class: bool,
}

impl Default for PasteOptions {
    fn default() -> Self {
        Self {
            current_layer: None,
            keep_nets: true,
            duplicate_designator: false,
            create_nets: false,
            add_to_class: false,
        }
    }
}

/// `p` as the clipboard holds it: a pad closed by the SolderMaskExpansion rule keeps "from rule", so a paste
/// re-derives its opening at the new place instead of keeping a closed mask as its own setting.
fn own_mask(b: &Board, p: &tr_model::Pad) -> tr_model::Pad {
    let mut p = p.clone();
    if p.solder_mask == tr_model::Expansion::None && b.rule_tented_pads().contains(&p.id) {
        p.solder_mask = tr_model::Expansion::FromRules;
    }
    p
}

/// Board clipboard ([`BoardEditor::copy`] / [`BoardEditor::paste`]): free primitives with their nets by name.
#[derive(Debug, Clone, Default)]
pub struct BoardClip {
    /// Free tracks with their net names.
    pub tracks: Vec<(tr_model::Track, Option<String>)>,
    pub arcs: Vec<(tr_model::Arc, Option<String>)>,
    pub vias: Vec<(tr_model::Via, Option<String>)>,
    pub pads: Vec<(tr_model::Pad, Option<String>)>,
    /// Free fills (UX baseline gap 8).
    pub fills: Vec<(tr_model::Fill, Option<String>)>,
    /// Free texts (UX baseline gap 8).
    pub texts: Vec<tr_model::Text>,
    /// Free copper solid regions (UX baseline gap 8).
    pub regions: Vec<(tr_model::Region, Option<String>)>,
    /// Free dimensions (UX baseline gap 8e slice 3): graphics + `Dimensions6` record (key / value pairs) – a paste
    /// adds a copy with both shifted.
    pub dimensions: Vec<(tr_model::Dimension, Vec<(String, String)>)>,
    /// Components with everything they own (UX baseline gap 7b): a paste adds a copy with the next free designator.
    pub components: Vec<ClipComponent>,
    /// Polygon pours with outline, settings and copper; a paste adds a copy with a free name, last in
    /// the pour order of its layer, moved with its copper (the editor pours it again at the new place).
    pub polygons: Vec<(tr_model::Polygon, Option<String>)>,
    /// Paste reference point (first copied object's reference point).
    pub anchor: Option<Point>,
    /// The anchor was picked with Copy / Cut With Reference (Q-479): a paste puts it exactly on the snapped cursor
    /// instead of moving the copy by whole grid steps.
    pub picked: bool,
}

impl BoardClip {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
            && self.arcs.is_empty()
            && self.vias.is_empty()
            && self.pads.is_empty()
            && self.fills.is_empty()
            && self.texts.is_empty()
            && self.regions.is_empty()
            && self.dimensions.is_empty()
            && self.components.is_empty()
            && self.polygons.is_empty()
    }
    /// Net names the clipboard's copper carries that `board` does not have (a paste with
    /// [`PasteOptions::create_nets`] creates them, else those copies have no net), sorted, without repeats.
    pub fn missing_nets(&self, board: &Board) -> Vec<String> {
        let mut names: Vec<&Option<String>> = Vec::new();
        names.extend(self.tracks.iter().map(|x| &x.1));
        names.extend(self.arcs.iter().map(|x| &x.1));
        names.extend(self.vias.iter().map(|x| &x.1));
        names.extend(self.pads.iter().map(|x| &x.1));
        names.extend(self.fills.iter().map(|x| &x.1));
        names.extend(self.regions.iter().map(|x| &x.1));
        names.extend(self.polygons.iter().map(|x| &x.1));
        for c in &self.components {
            names.extend(c.pad_nets.iter());
            names.extend(c.track_nets.iter());
            names.extend(c.arc_nets.iter());
            names.extend(c.fill_nets.iter());
            names.extend(c.region_nets.iter());
        }
        let mut out: Vec<String> = names
            .into_iter()
            .flatten()
            .filter(|n| board.net_by_name(n).is_none())
            .cloned()
            .collect();
        out.sort();
        out.dedup();
        out
    }
    pub fn len(&self) -> usize {
        self.tracks.len()
            + self.arcs.len()
            + self.vias.len()
            + self.pads.len()
            + self.fills.len()
            + self.texts.len()
            + self.regions.len()
            + self.components.len()
            + self.polygons.len()
    }
}

/// A pasted copy of a keep-out is a keep-out with the same restrictions, not copper. Pasted onto a layer that is
/// neither copper nor the Keep-Out layer it is plain artwork.
fn keep_out(copy: &mut tr_model::PrimFlags, layer: Layer, from: &tr_model::PrimFlags) {
    if from.keepout && (layer.is_copper() || layer == Layer::KeepOut) {
        copy.keepout = true;
        copy.keepout_allows = from.keepout_allows;
    }
}

/// A board with an undo history (moves).
#[derive(Debug, Clone)]
pub struct BoardEditor {
    pub board: Board,
    undo: Vec<BoardTxn>,
    redo: Vec<BoardTxn>,
    saved_depth: Option<usize>,
    drag: Option<BoardDrag>,
    /// Number of undo steps ever recorded (never goes back: undo / redo do not count) – see
    /// [`BoardEditor::edit_count`].
    edits: u64,
    /// Incremented on every model change (the UI rebuilds its scene when it differs).
    pub revision: u64,
    /// Why no pad can be deleted from the file of this board, if so (Q-518): a list in it that is not understood.
    pub pads_stay: Option<String>,
    /// What the last model changes touched: (revision reached, the model's edit journal of that step – `None`
    /// when the step swapped whole boards, i.e. undo / redo of a snapshot step). See
    /// [`BoardEditor::changes_since`].
    journal: std::collections::VecDeque<(u64, Option<Vec<tr_model::Change>>)>,
    /// See [`BoardEditor::take_lost_references`].
    lost_references: usize,
}

/// [`BoardEditor::strings_stay`] for a board without its editor.
pub fn strings_stay(board: &Board) -> bool {
    let ext = std::path::Path::new(board.name()).extension();
    ext.is_some_and(|e| e.eq_ignore_ascii_case("kicad_pcb"))
}

/// How many revision steps [`BoardEditor::changes_since`] can look back.
const JOURNAL_STEPS: usize = 64;

impl BoardEditor {
    pub fn new(board: Board) -> BoardEditor {
        BoardEditor {
            board,
            undo: Vec::new(),
            redo: Vec::new(),
            saved_depth: Some(0),
            drag: None,
            edits: 0,
            revision: 0,
            pads_stay: None,
            journal: std::collections::VecDeque::new(),
            lost_references: 0,
        }
    }

    /// The board continues under another file name (File › Save As): the name changes in the model and in every
    /// whole-board snapshot of the undo / redo history (an undo does not bring the old name back). Not an undo step;
    /// the saved state is unchanged.
    pub fn set_name(&mut self, name: &str) {
        if self.board.name() == name {
            return;
        }
        self.board.set_name(name);
        for t in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if let Some((before, after)) = t.snap.as_mut() {
                Arc::make_mut(before).set_name(name);
                Arc::make_mut(after).set_name(name);
            }
        }
        self.bump(None);
    }

    /// One model change happened: the next revision, with the objects it touched when they are known.
    fn bump(&mut self, changes: Option<Vec<tr_model::Change>>) {
        self.revision += 1;
        if self.journal.len() == JOURNAL_STEPS {
            self.journal.pop_front();
        }
        self.journal.push_back((self.revision, changes));
    }

    /// The objects added, changed or removed since the board was at `revision` (the model's edit journal of every
    /// step since, in order; an object can be named more than once) – consumers that keep data derived from the
    /// board (the online design rule check) update from it instead of reading the whole board again. `None` when
    /// that is not known: a step in between swapped whole boards (undo / redo of a structural edit), `revision` is
    /// too old or is not a revision of this editor. An empty list = nothing changed.
    pub fn changes_since(&self, revision: u64) -> Option<Vec<tr_model::Change>> {
        if revision == self.revision {
            return Some(Vec::new());
        }
        if revision > self.revision {
            return None;
        }
        let steps: Vec<_> = self.journal.iter().filter(|(r, _)| *r > revision).collect();
        // every revision in between must be recorded (the field is public: a revision set from outside is a gap)
        if steps.len() as u64 != self.revision - revision
            || steps.last().is_none_or(|(r, _)| *r != self.revision)
        {
            return None;
        }
        let mut out = Vec::new();
        for (_, c) in steps {
            out.extend(c.as_ref()?.iter().copied());
        }
        Some(out)
    }
    pub fn is_dirty(&self) -> bool {
        self.saved_depth != Some(self.undo.len())
    }
    pub fn mark_saved(&mut self) {
        self.saved_depth = Some(self.undo.len());
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|t| t.label.as_str())
    }
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|t| t.label.as_str())
    }

    fn translate(&mut self, ids: &[ObjectId], d: Point) {
        if d == Point::ORIGIN || ids.is_empty() {
            return;
        }
        let empty = BoardBuilder::new(2, 0).build();
        let mut b = BoardBuilder::from_board(std::mem::replace(&mut self.board, empty));
        for id in ids {
            b.translate(*id, d);
        }
        let changes = b.take_changes();
        self.board = b.build();
        self.bump(Some(changes));
    }

    fn rotate(&mut self, ids: &[ObjectId], deg: f64) -> bool {
        let comps: Vec<tr_model::ComponentId> = ids
            .iter()
            .filter(|i| self.board.kind_of(**i) == Some(tr_model::ObjKind::Component))
            .map(|i| tr_model::ComponentId(i.0))
            .collect();
        if comps.is_empty() || deg == 0.0 {
            return false;
        }
        let empty = BoardBuilder::new(2, 0).build();
        let mut b = BoardBuilder::from_board(std::mem::replace(&mut self.board, empty));
        for c in comps {
            let at = b
                .board()
                .component(c)
                .map(|x| x.position)
                .unwrap_or_default();
            b.rotate_component(c, at, deg);
        }
        let changes = b.take_changes();
        self.board = b.build();
        self.bump(Some(changes));
        true
    }

    fn apply(&mut self, t: &BoardTxn, inverse: bool) {
        let (ids, op) = (&t.objects[..], t.op);
        match op {
            BoardOp::Snapshot => {
                if let Some((before, after)) = &t.snap {
                    self.board = if inverse { before } else { after }.as_ref().clone();
                    self.bump(None);
                }
            }
            BoardOp::Move(d) => self.translate(ids, if inverse { Point::ORIGIN - d } else { d }),
            BoardOp::Rotate(a) => {
                self.rotate(ids, if inverse { -a } else { a });
            }
            BoardOp::Flip(axis) => {
                self.flip(ids, axis);
            }
        }
    }

    fn flip(&mut self, ids: &[ObjectId], axis: Option<Coord>) -> bool {
        let comps: Vec<tr_model::ComponentId> = ids
            .iter()
            .filter(|i| self.board.kind_of(**i) == Some(tr_model::ObjKind::Component))
            .map(|i| tr_model::ComponentId(i.0))
            .collect();
        if comps.is_empty() {
            return false;
        }
        let empty = BoardBuilder::new(2, 0).build();
        let mut b = BoardBuilder::from_board(std::mem::replace(&mut self.board, empty));
        for c in comps {
            let own = b.board().component(c).map(|x| x.position.x);
            b.flip_component(c, axis.or(own).unwrap_or(0));
        }
        let changes = b.take_changes();
        self.board = b.build();
        self.bump(Some(changes));
        true
    }

    /// Flip the selected components to the other board side (mirrored about their reference points), one step.
    pub fn flip_by(&mut self, ids: &[ObjectId], label: &str) -> bool {
        self.flip_step(ids, None, label)
    }

    /// Flip the selected components to the other board side, all mirrored about the vertical line at `axis_x`, one
    /// step.
    pub fn flip_about(&mut self, ids: &[ObjectId], axis_x: Coord, label: &str) -> bool {
        self.flip_step(ids, Some(axis_x), label)
    }

    fn flip_step(&mut self, ids: &[ObjectId], axis: Option<Coord>, label: &str) -> bool {
        let before = self.before_edit();
        if !self.flip(ids, axis) {
            return false;
        }
        self.push(BoardTxn {
            label: label.into(),
            objects: ids.to_vec(),
            op: BoardOp::Flip(axis),
            snap: None,
        });
        self.follow_step(before);
        true
    }

    /// Rotate the selected components by `deg` (CCW, RefEDA Space = 90°) about their reference points, one step.
    pub fn rotate_by(&mut self, ids: &[ObjectId], deg: f64, label: &str) -> bool {
        let before = self.before_edit();
        if !self.rotate(ids, deg) {
            return false;
        }
        self.push(BoardTxn {
            label: label.into(),
            objects: ids.to_vec(),
            op: BoardOp::Rotate(deg),
            snap: None,
        });
        self.follow_step(before);
        true
    }

    /// The board before an edit, when it holds a dimension attached to an object. Every step ends in
    /// `follow_edit` with it: the dimensions follow the objects they measure, whoever makes the edit.
    fn before_edit(&self) -> Option<Board> {
        let dimensions = 0..self.board.dimensions().len();
        let attached = dimensions
            .into_iter()
            .any(|k| self.board.dimension_is_associative(k));
        attached.then(|| self.board.clone())
    }

    /// Lets the dimensions follow the step just pushed, as part of that step.
    fn follow_step(&mut self, before: Option<Board>) {
        let Some(before) = before else {
            return;
        };
        if follow_associative(&before, &self.board).is_empty() {
            return;
        }
        let lost = self.amend(|b| follow_edit(&before, b));
        self.lost_references += lost.unwrap_or(0);
    }

    /// How many dimensions lost an object they measured in the steps since the last call: the object was deleted and
    /// the dimension stays with free points. For a message to the user.
    pub fn take_lost_references(&mut self) -> usize {
        std::mem::take(&mut self.lost_references)
    }

    fn push(&mut self, t: BoardTxn) {
        if let Some(d) = self.saved_depth {
            if d > self.undo.len() {
                self.saved_depth = None;
            }
        }
        self.redo.clear();
        self.undo.push(t);
        self.edits += 1;
    }

    /// How many undo steps were ever recorded. It grows with every new edit and stays where it is on undo / redo,
    /// so a watcher can tell "the user edited" from "the user went through the history".
    pub fn edit_count(&self) -> u64 {
        self.edits
    }

    /// Fold a follow-up change into the LAST undo step: `f` edits the board as it is now, and the last step then
    /// undoes / redoes both – its own change and `f`'s – as one (label kept; a move / rotate / flip step becomes a
    /// snapshot step). `None` (and nothing done) when there is no step to amend. For what an edit drags along by
    /// rule, e.g. the repour of the pours around a moved cutout.
    pub fn amend_last<R>(&mut self, f: impl FnOnce(&mut BoardBuilder) -> R) -> Option<R> {
        let before = self.before_edit();
        let r = self.amend(f);
        if r.is_some() {
            self.follow_step(before);
        }
        r
    }

    fn amend<R>(&mut self, f: impl FnOnce(&mut BoardBuilder) -> R) -> Option<R> {
        let t = self.undo.pop()?;
        let before = match (&t.op, &t.snap) {
            (BoardOp::Snapshot, Some((before, _))) => before.clone(),
            _ => {
                // back and forth through the step itself, so the change journal stays true
                self.apply(&t, true);
                let before = Arc::new(self.board.clone());
                self.apply(&t, false);
                before
            }
        };
        let empty = BoardBuilder::new(2, 0).build();
        let mut b = BoardBuilder::from_board(std::mem::replace(&mut self.board, empty));
        let r = f(&mut b);
        let changes = b.take_changes();
        self.board = b.build();
        self.bump(Some(changes));
        if self.saved_depth == Some(self.undo.len() + 1) {
            // the file was saved after the step: the board no longer is what was saved
            self.saved_depth = None;
        }
        self.undo.push(BoardTxn {
            label: t.label,
            objects: t.objects,
            op: BoardOp::Snapshot,
            snap: Some((before, Arc::new(self.board.clone()))),
        });
        Some(r)
    }

    /// Move objects by `d` as one undo step.
    ///
    /// Pads of components are left out ([`BoardEditor::movable`]).
    pub fn move_by(&mut self, ids: &[ObjectId], d: Point, label: &str) {
        let ids = self.movable(ids);
        if d == Point::ORIGIN || ids.is_empty() {
            return;
        }
        if ids.iter().any(|id| self.is_own_string(*id)) {
            // the board notes that the string was placed by hand; an undo takes the note back with the move
            self.structural(label, |b| {
                for id in &ids {
                    b.translate(*id, d);
                }
            });
            return;
        }
        let before = self.before_edit();
        self.translate(&ids, d);
        self.push(BoardTxn {
            label: label.into(),
            objects: ids,
            op: BoardOp::Move(d),
            snap: None,
        });
        self.follow_step(before);
    }
    /// Move objects and the dimensions at the indices `dims` by `d` as ONE undo step (UX baseline gap 8e slice 2);
    /// without dimensions the same as [`BoardEditor::move_by`].
    pub fn move_with_dimensions(
        &mut self,
        ids: &[ObjectId],
        dims: &[usize],
        d: Point,
        label: &str,
    ) {
        if dims.is_empty() {
            self.move_by(ids, d, label);
            return;
        }
        if d == Point::ORIGIN {
            return;
        }
        let ids = self.movable(ids);
        let dims = dims.to_vec();
        self.structural(label, |b| {
            for id in &ids {
                b.translate(*id, d);
            }
            for k in &dims {
                b.translate_dimension(*k, d);
            }
        });
    }
    /// The objects among `ids` a move takes. A pad of a component can be selected on its own (Select Connected Copper,
    /// Find Similar), but it moves only with the component. The designator / comment string does move on its own, and
    /// only once when its component moves as well; on a KiCad board it stays ([`strings_stay`]). A free 3D body stays:
    /// the PcbDoc writer cannot save a changed one, and one moved body made the whole board unsaveable (Q-473).
    pub fn movable(&self, ids: &[ObjectId]) -> Vec<ObjectId> {
        let takes = |id: &ObjectId| match self.part_of(*id) {
            Some(c) => self.is_own_string(*id) && !self.strings_stay() && !ids.contains(&c.into()),
            None => !self.is_free_body(*id),
        };
        ids.iter().copied().filter(takes).collect()
    }

    /// Do the designator / comment strings of this board move only with their component? The writer of KiCad boards
    /// refuses the whole board when one was moved on its own.
    pub fn strings_stay(&self) -> bool {
        strings_stay(&self.board)
    }

    /// The component the pad or string `id` belongs to.
    fn part_of(&self, id: ObjectId) -> Option<tr_model::ComponentId> {
        match self.board.kind_of(id)? {
            ObjKind::Pad => self.board.pad(tr_model::PadId(id.0))?.component,
            ObjKind::Text => self.board.texts().get(tr_model::TextId(id.0))?.component,
            _ => None,
        }
    }

    /// Is `id` the designator / comment string of a component (not another text of its footprint)?
    fn is_own_string(&self, id: ObjectId) -> bool {
        let t = self.board.texts().get(tr_model::TextId(id.0));
        t.is_some_and(|t| t.component.is_some() && t.role != tr_model::TextRole::Free)
    }

    fn is_free_body(&self, id: ObjectId) -> bool {
        let body = self.board.bodies().get(tr_model::BodyId(id.0));
        body.is_some_and(|b| b.component.is_none())
    }

    /// The objects among `ids` a move leaves where they are: what [`BoardEditor::movable`] leaves out and no component
    /// among `ids` takes along.
    pub fn left_behind(&self, ids: &[ObjectId]) -> Vec<ObjectId> {
        let movable = self.movable(ids);
        let along = |id: &ObjectId| self.part_of(*id).is_some_and(|c| ids.contains(&c.into()));
        ids.iter()
            .copied()
            .filter(|id| !movable.contains(id) && !along(id))
            .collect()
    }

    /// Number of undo steps (a cancelled gesture rolls back to the depth it started at).
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Cancel a gesture (right-click / Esc during a drag): end any drag without recording it and drop every undo step
    /// recorded since `depth` (e.g. a Space rotation during the drag) – the model is back where it was, no undo step,
    /// nothing new in the redo history.
    pub fn rollback_to(&mut self, depth: usize) {
        self.drag_cancel();
        while self.undo.len() > depth {
            if self.undo() {
                self.redo.pop();
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(t) = self.undo.pop() else {
            return false;
        };
        self.apply(&t, true);
        self.redo.push(t);
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(t) = self.redo.pop() else {
            return false;
        };
        self.apply(&t, false);
        self.undo.push(t);
        true
    }

    /// Run a structural edit as one snapshot step; returns what `f` returned.
    fn structural<R>(&mut self, label: &str, f: impl FnOnce(&mut BoardBuilder) -> R) -> R {
        let before = Arc::new(self.board.clone());
        let mut b = BoardBuilder::from_board(self.board.clone());
        let r = f(&mut b);
        self.lost_references += follow_edit(&before, &mut b);
        let changes = b.take_changes();
        self.board = b.build();
        self.bump(Some(changes));
        let after = Arc::new(self.board.clone());
        self.push(BoardTxn {
            label: label.into(),
            objects: Vec::new(),
            op: BoardOp::Snapshot,
            snap: Some((before, after)),
        });
        r
    }

    /// Any structural edit as ONE undo step (snapshot) – e.g. an interactive-routing commit (router edit applied to
    /// the builder). Returns what `f` returned. The PcbDoc writer v1 saves added / deleted tracks and vias only.
    pub fn edit_with<R>(&mut self, label: &str, f: impl FnOnce(&mut BoardBuilder) -> R) -> R {
        self.structural(label, f)
    }

    /// Lock / unlock a component (Properties › Locked, RefEDA) as one undo step; false when nothing changes.
    pub fn set_component_locked(&mut self, c: tr_model::ComponentId, locked: bool) -> bool {
        match self.board.component(c) {
            Some(x) if x.locked != locked => {}
            _ => return false,
        }
        self.structural(if locked { "Lock" } else { "Unlock" }, |b| {
            if let Some(x) = b.component_mut(c) {
                x.locked = locked;
            }
        });
        true
    }

    /// Designators of the LOCKED components among `ids` (RefEDA asks before a locked part is moved with the mouse).
    pub fn locked_designators(&self, ids: &[ObjectId]) -> Vec<String> {
        ids.iter()
            .filter(|i| self.board.kind_of(**i) == Some(ObjKind::Component))
            .filter_map(|i| self.board.component(tr_model::ComponentId(i.0)))
            .filter(|c| c.locked)
            .map(|c| c.designator.clone())
            .collect()
    }

    /// The LOCKED objects among `ids` as phrases for the move confirmation: "Component R1" for a component, "Track" /
    /// "Arc" / "Via" / "Fill" for a locked free primitive (head flag bit, R3).
    pub fn locked_objects(&self, ids: &[ObjectId]) -> Vec<String> {
        let b = &self.board;
        ids.iter()
            .filter_map(|i| match b.kind_of(*i)? {
                ObjKind::Component => b
                    .component(tr_model::ComponentId(i.0))
                    .filter(|c| c.locked)
                    .map(|c| format!("Component {}", c.designator)),
                ObjKind::Track => b
                    .track(tr_model::TrackId(i.0))
                    .filter(|x| x.component.is_none() && x.flags.locked)
                    .map(|_| "Track".to_string()),
                ObjKind::Arc => b
                    .arcs()
                    .get(tr_model::ArcId(i.0))
                    .filter(|x| x.component.is_none() && x.flags.locked)
                    .map(|_| "Arc".to_string()),
                ObjKind::Via => b
                    .via(tr_model::ViaId(i.0))
                    .filter(|x| x.component.is_none() && x.flags.locked)
                    .map(|_| "Via".to_string()),
                ObjKind::Fill => b
                    .fills()
                    .get(tr_model::FillId(i.0))
                    .filter(|x| x.component.is_none() && x.flags.locked)
                    .map(|_| "Fill".to_string()),
                ObjKind::Region => b
                    .regions()
                    .get(tr_model::RegionId(i.0))
                    .filter(|x| free_region(x) && x.flags.locked)
                    .map(|_| "Region".to_string()),
                ObjKind::Pad => b
                    .pads()
                    .get(tr_model::PadId(i.0))
                    .filter(|x| x.component.is_none() && x.flags.locked)
                    .map(|x| format!("Pad {}", x.name)),
                _ => None,
            })
            .collect()
    }

    /// Show / hide a component's designator or comment text (RefEDA "Show" switch in the component properties) as
    /// one undo step; returns false when the component has no such text or nothing changes.
    pub fn set_component_text_shown(
        &mut self,
        c: tr_model::ComponentId,
        role: tr_model::TextRole,
        shown: bool,
        label: &str,
    ) -> bool {
        let ids: Vec<tr_model::TextId> = self
            .board
            .texts()
            .iter()
            .filter(|t| {
                t.component == Some(c)
                    && t.role == role
                    && !t.text.starts_with('.')
                    && t.hidden == shown
            })
            .map(|t| t.id)
            .collect();
        if ids.is_empty() {
            return false;
        }
        self.structural(label, |b| {
            for id in &ids {
                if let Some(t) = b.text_mut(*id) {
                    t.hidden = !shown;
                }
            }
        });
        true
    }

    /// New designator or comment of a component typed in the Properties panel as one
    /// undo step: the component's flagged designator / comment text (not a special string such as ".Designator")
    /// gets the new string and the component its new designator / comment. A board designator that differs from the
    /// schematic one keeps the schematic designator as parameter `SourceDesignator` (the PcbDoc reader's rule:
    /// `SOURCEDESIGNATOR` of the component record stays the schematic link). Returns false for an empty text, a
    /// component without such a text, or no change.
    pub fn set_component_text(
        &mut self,
        c: tr_model::ComponentId,
        role: tr_model::TextRole,
        text: &str,
        label: &str,
    ) -> bool {
        let text = text.trim();
        if text.is_empty() || text.starts_with('.') {
            return false;
        }
        let ids: Vec<tr_model::TextId> = self
            .board
            .texts()
            .iter()
            .filter(|t| t.component == Some(c) && t.role == role && !t.text.starts_with('.'))
            .map(|t| t.id)
            .collect();
        let Some(comp) = self.board.component(c) else {
            return false;
        };
        let current = match role {
            tr_model::TextRole::Designator => &comp.designator,
            _ => &comp.comment,
        };
        if ids.is_empty() || current == text {
            return false;
        }
        let text = text.to_string();
        self.structural(label, |b| {
            let mut renamed: Option<String> = None;
            for id in &ids {
                if let Some(t) = b.text_mut(*id) {
                    t.text = text.clone();
                }
            }
            if let Some(cm) = b.component_mut(c) {
                if role == tr_model::TextRole::Designator {
                    let src = cm
                        .parameters
                        .get("SourceDesignator")
                        .cloned()
                        .unwrap_or_else(|| cm.designator.clone());
                    renamed = Some(std::mem::replace(&mut cm.designator, text.clone()));
                    if src != text {
                        cm.parameters.insert("SourceDesignator".into(), src);
                    } else {
                        cm.parameters.remove("SourceDesignator");
                    }
                } else {
                    cm.comment = text.clone();
                }
            }
            // component classes list designators: the classes of the component follow its new name
            if let Some(old) = renamed {
                b.rename_component_class_member(&old, &text);
            }
        });
        true
    }

    /// Add tracks (one interactive route = one undo step): `(layer, start, end, width, net)` each.
    pub fn add_tracks(
        &mut self,
        segs: &[(Layer, Point, Point, Coord, Option<NetId>)],
        label: &str,
    ) -> Vec<TrackId> {
        let segs: Vec<_> = segs.iter().filter(|s| s.1 != s.2).copied().collect();
        if segs.is_empty() {
            return Vec::new();
        }
        self.structural(label, |b| {
            segs.iter()
                .map(|(l, a, e, w, n)| b.add_track(*l, *a, *e, *w, *n))
                .collect()
        })
    }

    /// Add a free arc (Place › Arc, one undo step). Angles in degrees CCW from +X, `start` → `end` counter-clockwise.
    #[allow(clippy::too_many_arguments)]
    pub fn add_arc(
        &mut self,
        layer: Layer,
        center: Point,
        radius: Coord,
        start: f64,
        end: f64,
        width: Coord,
        net: Option<NetId>,
        label: &str,
    ) -> tr_model::ArcId {
        self.structural(label, |b| {
            b.add_arc(layer, center, radius, start, end, width, net)
        })
    }

    /// Add a free rectangular fill between two opposite corners, no net (board Place › Fill, P, F; one undo step).
    pub fn add_fill(
        &mut self,
        layer: Layer,
        corner1: Point,
        corner2: Point,
        label: &str,
    ) -> tr_model::FillId {
        let (a, b) = (
            Point::new(corner1.x.min(corner2.x), corner1.y.min(corner2.y)),
            Point::new(corner1.x.max(corner2.x), corner1.y.max(corner2.y)),
        );
        self.structural(label, |bd| bd.add_fill(layer, a, b, 0.0, None))
    }

    /// Add a free solid copper region with the outline `pts` (board Place › Solid Region, P, R; one undo step).
    pub fn add_region(
        &mut self,
        layer: Layer,
        pts: &[Point],
        net: Option<NetId>,
        label: &str,
    ) -> tr_model::RegionId {
        // outer ring clockwise – the orientation the PcbDoc writer stores (every corpus region record), so the
        // saved file reads back equal to the model
        let mut outer = tr_model::Contour::from_points(pts.iter().copied());
        if outer.signed_area2() > 0 {
            outer.vertices.reverse();
        }
        let shape = tr_model::Shape {
            outer,
            holes: Vec::new(),
        };
        self.structural(label, |bd| {
            bd.add_region(layer, shape, tr_model::RegionKind::Copper, net)
        })
    }

    /// Add a solid polygon pour with the outline `pts` on `layer` (board Place › Polygon Pour, P, G – UX baseline gap
    /// 8): default pour settings ([`tr_model::PourSettings::default`]), poured last (pour order = highest + 1);
    /// `pour` computes its fill on the board with the polygon added – ONE undo step for placing + pouring.
    pub fn add_polygon(
        &mut self,
        layer: Layer,
        pts: &[Point],
        net: Option<NetId>,
        name: &str,
        pour: impl FnOnce(&Board, tr_model::PolygonId) -> Option<Vec<tr_model::Shape>>,
        label: &str,
    ) -> tr_model::PolygonId {
        self.add_polygon_outline(
            layer,
            tr_model::Contour::from_points(pts.iter().copied()),
            net,
            name,
            pour,
            label,
        )
    }

    /// [`BoardEditor::add_polygon`] with any outline – straight and arc edges (the outline editor's corner
    /// modes).
    pub fn add_polygon_outline(
        &mut self,
        layer: Layer,
        outline: tr_model::Contour,
        net: Option<NetId>,
        name: &str,
        pour: impl FnOnce(&Board, tr_model::PolygonId) -> Option<Vec<tr_model::Shape>>,
        label: &str,
    ) -> tr_model::PolygonId {
        let priority = self
            .board
            .polygons()
            .iter()
            .map(|p| p.settings.priority + 1)
            .max()
            .unwrap_or(0);
        let settings = tr_model::PourSettings {
            priority,
            ..Default::default()
        };
        self.structural(label, |bd| {
            let id = bd.add_polygon(name, layer, outline, net, settings);
            let fill = pour(bd.board(), id);
            if let Some(p) = bd.polygon_mut(id) {
                p.fill = fill;
                // a new pour is named by the scheme and keeps following its net and layer (Auto Naming)
                p.auto_name = true;
            }
            id
        })
    }

    /// Add a dimension placed in the editor (board Place › Dimension › Linear – UX baseline gap 8) with its file
    /// record (one undo step); returns its index in `Board::dimensions`.
    pub fn add_dimension(
        &mut self,
        dim: tr_model::Dimension,
        record: Vec<(String, String)>,
        label: &str,
    ) -> usize {
        self.structural(label, |bd| bd.add_dimension(dim, record))
    }

    /// Add a free stroke-font string on `layer` with its anchor (bottom-left of the text box) at `at` (board Place ›
    /// String, P, S; one undo step).
    pub fn add_text(
        &mut self,
        layer: Layer,
        at: Point,
        height: Coord,
        stroke_width: Coord,
        text: &str,
        label: &str,
    ) -> tr_model::TextId {
        self.structural(label, |bd| {
            let id = bd.add_text(layer, at, height, text);
            if let Some(t) = bd.text_mut(id) {
                t.stroke_width = stroke_width;
            }
            id
        })
    }

    /// Add a through via (one undo step).
    pub fn add_via(
        &mut self,
        at: Point,
        diameter: Coord,
        hole: Coord,
        net: Option<NetId>,
        label: &str,
    ) -> ViaId {
        self.structural(label, |b| b.add_via(at, diameter, hole, net))
    }

    /// Objects among `ids` that [`BoardEditor::delete`] removes: free tracks (not part of a component or a polygon
    /// pour), vias, free pads / fills / strings / copper regions and polygon pours (UX baseline gap 8d – the pour with
    /// its fill) – what the PcbDoc writer can save.
    pub fn deletable(&self, ids: &[ObjectId]) -> Vec<ObjectId> {
        let mut free = self.free(ids);
        if self.pads_stay.is_some() {
            free.retain(|id| self.board.kind_of(*id) != Some(ObjKind::Pad));
        }
        free
    }

    /// Why a free pad among `ids` cannot be deleted from this board ([`BoardEditor::pads_stay`]).
    pub fn pads_kept(&self, ids: &[ObjectId]) -> Option<&str> {
        let why = self.pads_stay.as_deref()?;
        let pad = |id: &ObjectId| self.board.kind_of(*id) == Some(ObjKind::Pad);
        self.free(ids).iter().any(pad).then_some(why)
    }

    /// Objects among `ids` that belong to no component and no pour.
    fn free(&self, ids: &[ObjectId]) -> Vec<ObjectId> {
        ids.iter()
            .copied()
            .filter(|id| match self.board.kind_of(*id) {
                Some(ObjKind::Polygon) => true,
                // a via of a footprint goes only with its component
                Some(ObjKind::Via) => self
                    .board
                    .via(ViaId(id.0))
                    .is_some_and(|v| v.component.is_none()),
                // a pad of a component goes only with it
                Some(ObjKind::Pad) => self
                    .board
                    .pad(tr_model::PadId(id.0))
                    .is_some_and(|p| p.component.is_none()),
                Some(ObjKind::Track) => self
                    .board
                    .track(TrackId(id.0))
                    .is_some_and(|t| t.component.is_none() && !t.flags.polygon_fill),
                Some(ObjKind::Arc) => self
                    .board
                    .arcs()
                    .get(tr_model::ArcId(id.0))
                    .is_some_and(|a| a.component.is_none() && !a.flags.polygon_fill),
                Some(ObjKind::Fill) => self
                    .board
                    .fills()
                    .get(tr_model::FillId(id.0))
                    .is_some_and(|f| f.component.is_none() && !f.flags.polygon_fill),
                Some(ObjKind::Text) => self
                    .board
                    .texts()
                    .get(tr_model::TextId(id.0))
                    .is_some_and(|t| t.component.is_none()),
                Some(ObjKind::Region) => self
                    .board
                    .regions()
                    .get(tr_model::RegionId(id.0))
                    .is_some_and(free_region),
                _ => false,
            })
            .collect()
    }

    /// Objects among `ids` that Edit › Cut and Copy take to the board clipboard ([`BoardEditor::copy`]; polygon pours
    /// too). Cut then removes those of them that are [`BoardEditor::deletable`].
    pub fn cuttable(&self, ids: &[ObjectId]) -> Vec<ObjectId> {
        self.free(ids)
    }

    /// Delete the deletable objects among `ids` as one undo step; returns how many were deleted (others stay).
    pub fn delete(&mut self, ids: &[ObjectId], label: &str) -> usize {
        let del = self.deletable(ids);
        if del.is_empty() {
            return 0;
        }
        self.structural(label, |b| {
            for id in &del {
                b.remove(*id);
            }
        });
        del.len()
    }

    /// Delete the deletable objects among `ids` (see [`BoardEditor::delete`]) and the dimensions at the indices `dims`
    /// (`Board::dimensions`) as ONE undo step (UX baseline gap 8e); returns the number of objects + dimensions
    /// removed.
    pub fn delete_with_dimensions(
        &mut self,
        ids: &[ObjectId],
        dims: &[usize],
        label: &str,
    ) -> usize {
        let del = self.deletable(ids);
        let n = self.board.dimensions().len();
        let mut dims: Vec<usize> = dims.iter().copied().filter(|&k| k < n).collect();
        dims.sort_unstable();
        dims.dedup();
        if del.is_empty() && dims.is_empty() {
            return 0;
        }
        self.structural(label, |b| {
            for id in &del {
                b.remove(*id);
            }
            for k in dims.iter().rev() {
                b.remove_dimension(*k);
            }
        });
        del.len() + dims.len()
    }

    /// Copy the free tracks, arcs, vias and free pads among `ids` (Edit › Copy / Ctrl+C on a board or footprint –
    /// the objects [`BoardEditor::delete`] can remove; component primitives stay, see TASKS gap 7b). Nets travel by
    /// NAME so a paste into another board keeps a net only where that board has it. The anchor (paste reference) is
    /// the first copied object's reference point (track start, arc centre, via / pad position).
    pub fn copy(&self, ids: &[ObjectId]) -> BoardClip {
        let b = &self.board;
        let name = |n: Option<NetId>| b.net_name(n).map(str::to_string);
        let mut c = BoardClip::default();
        for id in self.free(ids) {
            match b.kind_of(id) {
                Some(ObjKind::Track) => {
                    if let Some(t) = b.track(TrackId(id.0)) {
                        c.anchor.get_or_insert(t.start);
                        c.tracks.push((t.clone(), name(t.net)));
                    }
                }
                Some(ObjKind::Arc) => {
                    if let Some(a) = b.arcs().get(tr_model::ArcId(id.0)) {
                        c.anchor.get_or_insert(a.center);
                        c.arcs.push((a.clone(), name(a.net)));
                    }
                }
                Some(ObjKind::Via) => {
                    if let Some(v) = b.via(ViaId(id.0)).filter(|v| v.component.is_none()) {
                        c.anchor.get_or_insert(v.position);
                        c.vias.push((v.clone(), name(v.net)));
                    }
                }
                Some(ObjKind::Pad) => {
                    if let Some(p) = b.pad(tr_model::PadId(id.0)) {
                        c.anchor.get_or_insert(p.position);
                        c.pads.push((own_mask(b, p), name(p.net)));
                    }
                }
                Some(ObjKind::Fill) => {
                    if let Some(f) = b.fills().get(tr_model::FillId(id.0)) {
                        c.anchor.get_or_insert(f.corner1);
                        c.fills.push((f.clone(), name(f.net)));
                    }
                }
                Some(ObjKind::Text) => {
                    if let Some(t) = b.texts().get(tr_model::TextId(id.0)) {
                        c.anchor.get_or_insert(t.position);
                        c.texts.push(t.clone());
                    }
                }
                Some(ObjKind::Region) => {
                    if let Some(r) = b.regions().get(tr_model::RegionId(id.0)) {
                        if let Some(v) = r.shape.outer.vertices.first() {
                            c.anchor.get_or_insert(v.p);
                        }
                        c.regions.push((r.clone(), name(r.net)));
                    }
                }
                Some(ObjKind::Polygon) => {
                    if let Some(p) = b.polygon(tr_model::PolygonId(id.0)) {
                        if let Some(v) = p.outline.vertices.first() {
                            c.anchor.get_or_insert(v.p);
                        }
                        c.polygons.push((p.clone(), name(p.net)));
                    }
                }
                _ => {}
            }
        }
        // components with everything they own (UX baseline gap 7b): not deletable here, copied whole
        for id in ids {
            if b.kind_of(*id) != Some(ObjKind::Component) {
                continue;
            }
            let cid = tr_model::ComponentId(id.0);
            if c.components.iter().any(|x| x.comp.id == cid) {
                continue;
            }
            let Some(comp) = b.component(cid) else {
                continue;
            };
            let mut parts = b.component_parts(cid);
            for p in parts.pads.iter_mut() {
                *p = own_mask(b, p);
            }
            c.anchor.get_or_insert(comp.position);
            c.components.push(ClipComponent {
                comp: comp.clone(),
                pad_nets: parts.pads.iter().map(|x| name(x.net)).collect(),
                track_nets: parts.tracks.iter().map(|x| name(x.net)).collect(),
                arc_nets: parts.arcs.iter().map(|x| name(x.net)).collect(),
                fill_nets: parts.fills.iter().map(|x| name(x.net)).collect(),
                region_nets: parts.regions.iter().map(|x| name(x.net)).collect(),
                classes: b
                    .component_classes_of(&comp.designator)
                    .map(str::to_string)
                    .collect(),
                parts,
            });
        }
        c
    }

    /// [`BoardEditor::copy`] plus the dimensions at the indices `dims` (`Board::dimensions`; UX baseline gap 8e slice 3).
    /// A dimension is copied with its file record (editor record or the record read from the file); associative
    /// dimensions (references naming pads / tracks) and dimensions without a record are not copied. Returns the
    /// clipboard and the number of dimensions left out.
    pub fn copy_with_dimensions(&self, ids: &[ObjectId], dims: &[usize]) -> (BoardClip, usize) {
        let b = &self.board;
        let mut c = self.copy(ids);
        let mut left = 0usize;
        let mut ks: Vec<usize> = dims
            .iter()
            .copied()
            .filter(|&k| k < b.dimensions().len())
            .collect();
        ks.sort_unstable();
        ks.dedup();
        for k in ks {
            let d = &b.dimensions()[k];
            let rec = if b.dimension_is_associative(k) {
                None
            } else {
                b.dimension_record(k).or_else(|| b.dimension_file_record(k))
            };
            match rec {
                Some(r) => {
                    let a = d
                        .lines
                        .first()
                        .map(|l| l.start)
                        .or(d.text.as_ref().map(|t| t.position));
                    if let Some(a) = a {
                        c.anchor.get_or_insert(a);
                    }
                    c.dimensions.push((d.clone(), r.to_vec()));
                }
                None => left += 1,
            }
        }
        (c, left)
    }

    /// Paste a clipboard moved by `offset` (snapped onto the file's 1e-4 mil grid) as ONE undo step (Edit › Paste /
    /// Ctrl+V); returns the new objects (the
    /// new selection). Copies keep layer, width, size, hole, span and pad definition; a net is kept when this board
    /// has a net of that name, else the copy has no net.
    pub fn paste(&mut self, clip: &BoardClip, offset: Point, label: &str) -> Vec<ObjectId> {
        self.paste_with_dimensions(clip, offset, label, |_, _| {}).0
    }

    /// [`BoardEditor::paste`] including the clipboard's dimensions (UX baseline gap 8e slice 3), ONE undo step:
    /// each dimension is added with its graphics moved by the (snapped) offset and its record passed through
    /// `shift_record` (the caller shifts the file's coordinate keys, e.g. tr-io-refeda `shift_dimension_record`).
    /// Returns the new objects and the indices of the new dimensions in `Board::dimensions`.
    pub fn paste_with_dimensions(
        &mut self,
        clip: &BoardClip,
        offset: Point,
        label: &str,
        shift_record: impl Fn(&mut [(String, String)], Point),
    ) -> (Vec<ObjectId>, Vec<usize>) {
        self.paste_special(clip, offset, label, PasteOptions::default(), shift_record)
    }

    /// Edit › Paste Special (P-pcb-0514): [`BoardEditor::paste_with_dimensions`] with `opts` – paste on
    /// the current layer, keep net names or not, keep the copied designators. ONE undo step.
    pub fn paste_special(
        &mut self,
        clip: &BoardClip,
        offset: Point,
        label: &str,
        opts: PasteOptions,
        shift_record: impl Fn(&mut [(String, String)], Point),
    ) -> (Vec<ObjectId>, Vec<usize>) {
        self.paste_special_then(clip, offset, label, opts, shift_record, |_, _| {})
    }

    /// [`BoardEditor::paste_special`] with `then` run on the builder after the copies are added, inside the SAME undo
    /// step (the editor pours pasted polygon pours again at their new place). `then` gets the new objects.
    pub fn paste_special_then(
        &mut self,
        clip: &BoardClip,
        offset: Point,
        label: &str,
        opts: PasteOptions,
        shift_record: impl Fn(&mut [(String, String)], Point),
        then: impl FnOnce(&mut BoardBuilder, &[ObjectId]),
    ) -> (Vec<ObjectId>, Vec<usize>) {
        if clip.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let keep = opts.keep_nets;
        let create = opts.create_nets;
        // Keep net name: the net of that name; a missing one is created with `create_nets` (KB-0078), else
        // the copy has no net; off = no net
        let net = move |b: &mut BoardBuilder, n: &Option<String>| -> Option<NetId> {
            let n = n.as_deref().filter(|n| keep && !n.is_empty())?;
            match b.board().net_by_name(n) {
                Some(x) => Some(x.id),
                None if create => Some(b.net(n)),
                None => None,
            }
        };
        // paste on current layer: single-layer free primitives move there; a copy that leaves copper has no net
        let lay = |l: Layer| opts.current_layer.unwrap_or(l);
        let lnet = |l: Layer, n: Option<NetId>| if lay(l).is_copper() { n } else { None };
        // a net is only created for a copy that keeps copper (paste on a non-copper layer drops it)
        let cu = |l: Layer| lay(l).is_copper();
        // onto the file's own length grid (1e-4 mil for a PcbDoc, 1 nm for a KiCad board): a pasted object must be
        // stored exactly (the PcbDoc writer's self-check compares the written file with the model) – e.g. a 1 mm
        // menu offset is not a whole number of 1e-4 mil
        let q = |v: Coord| tr_model::units::file_len(v);
        let offset = Point::new(q(offset.x), q(offset.y));
        let mv = |p: Point| Point::new(p.x + offset.x, p.y + offset.y);
        let dims: Vec<(tr_model::Dimension, Vec<(String, String)>)> = clip
            .dimensions
            .iter()
            .map(|(d, r)| {
                let mut r = r.clone();
                shift_record(&mut r, offset);
                (d.clone(), r)
            })
            .collect();
        self.structural(label, |b| {
            let pads0: std::collections::HashSet<tr_model::PadId> =
                b.board().pads().iter().map(|p| p.id).collect();
            let none = None;
            let nets: (Vec<_>, Vec<_>, Vec<_>, Vec<_>, Vec<_>, Vec<_>) = (
                clip.tracks
                    .iter()
                    .map(|t| net(b, if cu(t.0.layer) { &t.1 } else { &none }))
                    .collect(),
                clip.arcs
                    .iter()
                    .map(|a| net(b, if cu(a.0.layer) { &a.1 } else { &none }))
                    .collect(),
                clip.vias.iter().map(|v| net(b, &v.1)).collect(),
                clip.pads.iter().map(|p| net(b, &p.1)).collect(),
                clip.fills
                    .iter()
                    .map(|f| net(b, if cu(f.0.layer) { &f.1 } else { &none }))
                    .collect(),
                clip.regions
                    .iter()
                    .map(|r| net(b, if cu(r.0.layer) { &r.1 } else { &none }))
                    .collect(),
            );
            let mut out: Vec<ObjectId> = Vec::new();
            let mut added: Vec<usize> = Vec::new();
            for ((t, _), n) in clip.tracks.iter().zip(&nets.0) {
                let (start, end) = (mv(t.start), mv(t.end));
                let id = b.add_track(lay(t.layer), start, end, t.width, lnet(t.layer, *n));
                if let Some(x) = b.track_mut(id) {
                    keep_out(&mut x.flags, x.layer, &t.flags);
                }
                out.push(id.into());
            }
            for ((a, _), n) in clip.arcs.iter().zip(&nets.1) {
                let id = b.add_arc(
                    lay(a.layer),
                    mv(a.center),
                    a.radius,
                    a.start_angle,
                    a.end_angle,
                    a.width,
                    lnet(a.layer, *n),
                );
                if let Some(x) = b.arc_mut(id) {
                    keep_out(&mut x.flags, x.layer, &a.flags);
                }
                out.push(id.into());
            }
            for ((v, _), n) in clip.vias.iter().zip(&nets.2) {
                out.push(
                    b.add_via_span(mv(v.position), v.diameter, v.hole, v.from, v.to, *n)
                        .into(),
                );
            }
            for ((p, _), n) in clip.pads.iter().zip(&nets.3) {
                let mut like = p.clone();
                like.net = *n;
                out.push(b.add_pad_like(&like, mv(p.position), &p.name).into());
            }
            for t in &clip.texts {
                let id = b.add_text(lay(t.layer), mv(t.position), t.height, &t.text);
                if let Some(x) = b.text_mut(id) {
                    let keep = x.id;
                    *x = t.clone();
                    x.id = keep;
                    x.position = mv(t.position);
                    x.layer = lay(t.layer);
                }
                out.push(id.into());
            }
            for ((f, _), n) in clip.fills.iter().zip(&nets.4) {
                let id = b.add_fill(
                    lay(f.layer),
                    mv(f.corner1),
                    mv(f.corner2),
                    f.rotation,
                    lnet(f.layer, *n),
                );
                if let Some(x) = b.fill_mut(id) {
                    keep_out(&mut x.flags, x.layer, &f.flags);
                }
                out.push(id.into());
            }
            for ((r, _), n) in clip.regions.iter().zip(&nets.5) {
                let mut sh = r.shape.clone();
                for c in std::iter::once(&mut sh.outer).chain(sh.holes.iter_mut()) {
                    for v in &mut c.vertices {
                        v.p = mv(v.p);
                        if let Some(a) = v.arc.as_mut() {
                            a.center = mv(a.center);
                        }
                    }
                }
                let id = b.add_region(lay(r.layer), sh, r.kind, lnet(r.layer, *n));
                if let Some(x) = b.region_mut(id) {
                    keep_out(&mut x.flags, x.layer, &r.flags);
                }
                out.push(id.into());
            }
            // components (UX baseline gap 7b): a copy with every part, nets by name, the next free designator
            let mut taken: std::collections::HashSet<String> = b
                .board()
                .components()
                .iter()
                .map(|c| c.designator.clone())
                .collect();
            for cc in &clip.components {
                let des = if opts.duplicate_designator {
                    cc.comp.designator.clone()
                } else {
                    next_free_designator(&cc.comp.designator, &taken)
                };
                taken.insert(des.clone());
                let netn = net;
                let mut parts = cc.parts.clone();
                for (x, n) in parts.pads.iter_mut().zip(&cc.pad_nets) {
                    x.net = netn(b, n);
                }
                // nets by name; a copy is no SmartUnion member
                for (x, n) in parts.tracks.iter_mut().zip(&cc.track_nets) {
                    x.net = netn(b, n);
                    x.union_index = 0;
                }
                for (x, n) in parts.arcs.iter_mut().zip(&cc.arc_nets) {
                    x.net = netn(b, n);
                    x.union_index = 0;
                }
                for (x, n) in parts.fills.iter_mut().zip(&cc.fill_nets) {
                    x.net = netn(b, n);
                }
                for (x, n) in parts.regions.iter_mut().zip(&cc.region_nets) {
                    x.net = netn(b, n);
                }
                for t in parts.texts.iter_mut() {
                    // a designator text holding the designator itself follows the new one (".Designator" stays)
                    if t.role == tr_model::TextRole::Designator && t.text == cc.comp.designator {
                        t.text = des.clone();
                    }
                }
                if opts.add_to_class {
                    for cl in &cc.classes {
                        b.add_to_component_class(cl, &des);
                    }
                }
                let mut comp = cc.comp.clone();
                comp.designator = des;
                let id = b.add_component_copy(&comp, &parts);
                b.translate(id, offset);
                // a PcbDoc needs both strings of a component; a KiCad footprint keeps its name without them
                if tr_model::units::file_unit() == tr_model::units::FILE_UNIT_REFEDA {
                    b.complete_component_texts(id);
                }
                out.push(id.into());
            }
            for (d, r) in dims {
                let k = b.add_dimension(d, r);
                b.translate_dimension(k, offset);
                added.push(k);
            }
            // polygon pours: outline, settings, flags and copper of the source; net by name (paste on
            // the current layer: a pour that leaves copper has no net); an auto-named copy is named by the scheme,
            // another name gets the first free `_<n>` suffix (ASSUMPTION: the reference's naming of a pasted pour is
            // UNVERIFIED); the copy is the last of its layer's pour order
            for (p, n) in &clip.polygons {
                let layer = lay(p.layer);
                let netid = if cu(p.layer) { net(b, n) } else { None };
                let netid = lnet(p.layer, netid);
                let name = if p.auto_name {
                    b.board().free_polygon_name(layer, netid)
                } else {
                    let taken = |x: &str| b.board().polygons().iter().any(|q| q.name == x);
                    if taken(&p.name) {
                        (1..)
                            .map(|k| format!("{}_{k}", p.name))
                            .find(|x| !taken(x))
                            .expect("free name")
                    } else {
                        p.name.clone()
                    }
                };
                let last = b
                    .board()
                    .polygons()
                    .iter()
                    .filter(|q| q.layer == layer)
                    .map(|q| q.settings.priority + 1)
                    .max()
                    .unwrap_or(0);
                let mut settings = p.settings;
                settings.priority = last;
                let id = b.add_polygon(&name, layer, p.outline.clone(), netid, settings);
                if let Some(x) = b.polygon_mut(id) {
                    x.fill = if layer == p.layer {
                        p.fill.clone()
                    } else {
                        None
                    };
                    x.flags = p.flags;
                    x.shelved = p.shelved;
                    x.auto_name = p.auto_name;
                    x.ignore_violations = p.ignore_violations;
                }
                b.translate(id, offset);
                out.push(id.into());
            }
            // a "from rule" pad takes what the rule gives its new place (side, layer, scope): what a reader gives it
            // when the saved file is read again (review PR 189 r1-2)
            let new_pads: Vec<tr_model::PadId> = b
                .board()
                .pads()
                .iter()
                .map(|p| p.id)
                .filter(|id| !pads0.contains(id))
                .collect();
            b.refresh_rule_tenting_of_pads(&new_pads);
            then(b, &out);
            (out, added)
        })
    }

    pub fn drag_begin(&mut self, ids: &[ObjectId], label: &str) {
        self.drag = Some(BoardDrag {
            objects: self.movable(ids),
            dims: Vec::new(),
            delta: Point::ORIGIN,
            label: label.into(),
        });
    }
    /// Like [`BoardEditor::drag_begin`] with dimensions (indices into `Board::dimensions`) dragged along; the drop is
    /// ONE undo step for objects and dimensions (UX baseline gap 8e slice 2).
    pub fn drag_begin_with_dimensions(&mut self, ids: &[ObjectId], dims: &[usize], label: &str) {
        self.drag = Some(BoardDrag {
            objects: self.movable(ids),
            dims: dims.to_vec(),
            delta: Point::ORIGIN,
            label: label.into(),
        });
    }
    /// Dimensions of the drag in progress (for the ghost outline).
    pub fn drag_dimensions(&self) -> &[usize] {
        self.drag.as_ref().map_or(&[], |d| d.dims.as_slice())
    }
    /// Total delta since the drag began (the model is not touched until [`BoardEditor::drag_end`]).
    pub fn drag_to(&mut self, delta: Point) {
        if let Some(d) = self.drag.as_mut() {
            d.delta = delta;
        }
    }
    pub fn drag_end(&mut self) {
        if let Some(d) = self.drag.take() {
            if d.dims.is_empty() {
                self.move_by(&d.objects, d.delta, &d.label);
            } else {
                self.move_with_dimensions(&d.objects, &d.dims, d.delta, &d.label);
            }
        }
    }
    pub fn drag_cancel(&mut self) {
        self.drag = None;
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    /// Objects + delta of the drag in progress (for the ghost outline).
    pub fn drag_state(&self) -> Option<(&[ObjectId], Point)> {
        self.drag.as_ref().map(|d| (d.objects.as_slice(), d.delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{mil, Layer};

    /// QUEUE Q-394: a pad of a component selected on its own is not moved out of its footprint, and one selected
    /// together with its component moves once; undo brings everything back.
    #[test]
    fn a_pad_of_a_component_moves_only_with_the_component() {
        let mut b = BoardBuilder::new(2, 0);
        let comp = b.add_component("R1", "R0603", Point::ORIGIN, 0.0, tr_model::Side::Top);
        let shape = tr_model::PadShape::rect(mil(20.0), mil(20.0));
        let at0 = Point::mil(30.0, 0.0);
        let pad = b.add_smd_pad(Some(comp), "1", at0, Layer::Copper(0), shape, None);
        let track = b.add_track(
            Layer::Copper(0),
            Point::mil(30.0, 0.0),
            Point::mil(90.0, 0.0),
            mil(10.0),
            None,
        );
        let mut e = BoardEditor::new(b.build());
        let at = |e: &BoardEditor| e.board.pad(pad).unwrap().position;
        let d = Point::mil(5.0, 0.0);
        e.move_by(&[pad.into()], d, "Move");
        assert_eq!(e.undo_depth(), 0, "nothing to move, no undo step");
        e.move_by(&[pad.into(), track.into()], d, "Move");
        assert_eq!(at(&e), Point::mil(30.0, 0.0));
        assert_eq!(e.board.track(track).unwrap().start, Point::mil(35.0, 0.0));
        e.drag_begin(&[pad.into(), comp.into()], "Move");
        e.drag_to(d);
        e.drag_end();
        assert_eq!(at(&e), Point::mil(35.0, 0.0), "once, with its component");
        assert!(e.undo() && e.undo());
        assert_eq!(at(&e), Point::mil(30.0, 0.0));
        assert_eq!(e.board.track(track).unwrap().start, Point::mil(30.0, 0.0));
    }

    /// The designator string of a component moves on its own, and once when its component is selected with it.
    #[test]
    fn a_designator_string_moves_alone_and_once_with_its_component() {
        let mut b = BoardBuilder::new(2, 0);
        let top = tr_model::Side::Top;
        let comp = b.add_component("R1", "R0603", Point::ORIGIN, 0.0, top);
        let text = b.add_text(Layer::Overlay(top), Point::ORIGIN, mil(60.0), "R1");
        let t = b.text_mut(text).unwrap();
        (t.component, t.role) = (Some(comp), tr_model::TextRole::Designator);
        let mut e = BoardEditor::new(b.build());
        let at = |e: &BoardEditor| {
            let part = e.board.component(comp).unwrap().position;
            (part.x, e.board.texts().get(text).unwrap().position.x)
        };
        let d = Point::mil(5.0, 0.0);
        e.move_by(&[text.into()], d, "Move");
        assert_eq!(at(&e), (0, mil(5.0)));
        e.move_by(&[text.into(), comp.into()], d, "Move");
        assert_eq!(at(&e), (mil(5.0), mil(10.0)));
        assert!(e.undo() && e.undo());
        assert_eq!(at(&e), (0, 0));
        assert_eq!(e.delete(&[text.into()], "Delete"), 0, "it stays");
        // a KiCad board cannot be saved with a string moved on its own: it moves only with its component
        e.board.set_name("demo.kicad_pcb");
        assert_eq!(e.left_behind(&[text.into()]), [text.into()]);
        e.move_by(&[text.into()], d, "Move");
        assert_eq!(at(&e), (0, 0));
        assert!(e.left_behind(&[text.into(), comp.into()]).is_empty());
        e.move_by(&[text.into(), comp.into()], d, "Move");
        assert_eq!(at(&e), (mil(5.0), mil(5.0)));
    }

    /// Q-473: the PcbDoc writer refuses a board with a changed free 3D body, so a move leaves it, and says so.
    #[test]
    fn a_free_3d_body_stays_and_the_body_of_a_component_goes_with_it() {
        let mut b = BoardBuilder::new(2, 0);
        let top = tr_model::Side::Top;
        let comp = b.add_component("R1", "R0603", Point::ORIGIN, 0.0, top);
        let mut body = |c| {
            let model = tr_model::BodyModel::Extruded;
            let layer = Layer::Mechanical(1);
            b.add_body(c, layer, top, model, Point::ORIGIN, [0.0; 3], 0)
        };
        let (free, own) = (body(None), body(Some(comp)));
        let mut e = BoardEditor::new(b.build());
        let at = |e: &BoardEditor, id| e.board.bodies().get(id).unwrap().position;
        let d = Point::mil(5.0, 0.0);
        e.move_by(&[free.into()], d, "Move");
        assert_eq!(e.undo_depth(), 0, "nothing to move, no undo step");
        assert_eq!(e.left_behind(&[free.into(), comp.into()]), [free.into()]);
        e.move_by(&[free.into(), comp.into()], d, "Move");
        assert_eq!((at(&e, free), at(&e, own)), (Point::ORIGIN, d));
    }

    /// A follow-up change folded into the last step – a move step and a snapshot step alike undo and
    /// redo both changes as one, the label stays, undo / redo do not count as edits, cutouts are deletable.
    #[test]
    fn amend_last_folds_a_follow_up_into_the_last_step() {
        let mut b = BoardBuilder::new(2, 0);
        let t = b.add_track(
            Layer::Copper(0),
            Point::mil(0.0, 0.0),
            Point::mil(50.0, 0.0),
            mil(10.0),
            None,
        );
        let ring = tr_model::Contour::from_points([
            Point::mil(0.0, 0.0),
            Point::mil(0.0, 10.0),
            Point::mil(10.0, 10.0),
            Point::mil(10.0, 0.0),
        ]);
        let cut = b.add_region(
            Layer::Copper(0),
            tr_model::Shape::new(ring),
            tr_model::RegionKind::PolygonCutout,
            None,
        );
        let mut e = BoardEditor::new(b.build());
        assert_eq!(e.amend_last(|_| ()), None, "no step, nothing to amend");
        assert_eq!(e.edit_count(), 0);
        // a move step …
        e.move_by(&[cut.into()], Point::mil(5.0, 0.0), "Move");
        assert_eq!(e.edit_count(), 1);
        let rev = e.revision;
        // … amended by a change of another object
        let r = e.amend_last(|b| {
            b.translate(t, Point::mil(0.0, 7.0));
            42
        });
        assert_eq!(r, Some(42));
        assert_eq!((e.undo_depth(), e.undo_label()), (1, Some("Move")));
        assert_eq!(e.edit_count(), 1, "an amended step is still that one edit");
        assert!(e.revision > rev);
        let first = |e: &BoardEditor| e.board.region(cut).unwrap().shape.outer.vertices[0].p;
        assert_eq!(first(&e), Point::mil(5.0, 0.0));
        assert_eq!(e.board.track(t).unwrap().start, Point::mil(0.0, 7.0));
        assert!(e.undo());
        assert_eq!(first(&e), Point::mil(0.0, 0.0));
        assert_eq!(e.board.track(t).unwrap().start, Point::mil(0.0, 0.0));
        assert!(!e.is_dirty(), "back at the saved state");
        assert!(e.redo());
        assert_eq!(first(&e), Point::mil(5.0, 0.0));
        assert_eq!(e.board.track(t).unwrap().start, Point::mil(0.0, 7.0));
        assert_eq!(e.edit_count(), 1, "undo / redo are no edits");
        // a snapshot step (Delete of the cutout – cutouts are deletable) amended the same way
        assert_eq!(e.deletable(&[cut.into()]), vec![ObjectId::from(cut)]);
        e.mark_saved();
        assert_eq!(e.delete(&[cut.into()], "Delete"), 1);
        e.amend_last(|b| {
            b.translate(t, Point::mil(1.0, 0.0));
        });
        assert_eq!((e.undo_depth(), e.undo_label()), (2, Some("Delete")));
        assert!(e.is_dirty());
        assert!(e.undo());
        assert!(e.board.region(cut).is_some());
        assert_eq!(e.board.track(t).unwrap().start, Point::mil(0.0, 7.0));
        assert!(!e.is_dirty());
        // saved AFTER a step, then the step amended: the board is not what was saved any more
        assert!(e.redo());
        e.mark_saved();
        e.amend_last(|b| {
            b.translate(t, Point::mil(1.0, 0.0));
        });
        assert!(e.is_dirty());
    }

    /// The board remembers a string moved by hand, not one that went along with its component; undo takes that back.
    #[test]
    fn a_string_moved_by_hand_is_noted_until_the_move_is_undone() {
        let mut b = BoardBuilder::new(2, 0);
        let part = b.add_component("R1", "R0603", Point::ORIGIN, 0.0, tr_model::Side::Top);
        b.complete_component_texts(part);
        let text = b.board().component_parts(part).texts[0].id;
        let mut e = BoardEditor::new(b.build());
        let noted = |e: &BoardEditor| e.board.hand_placed_strings().contains(&text);
        let step = Point::mil(0.001, 0.0);
        e.move_by(&[part.into()], step, "Move");
        e.move_by(&[part.into(), text.into()], step, "Move");
        e.rotate_by(&[part.into()], 1.7, "Rotate");
        assert!(!noted(&e));
        let before = e.board.texts().get(text).unwrap().position;
        e.move_by(&[text.into()], step, "Move");
        assert!(noted(&e));
        assert_eq!(e.undo_depth(), 4);
        assert!(e.undo());
        assert!(!noted(&e));
        assert_eq!(e.board.texts().get(text).unwrap().position, before);
        assert!(e.redo());
        assert!(noted(&e));
        // a pasted copy keeps it for its own string
        let clip = e.copy(&[part.into()]);
        e.paste(&clip, Point::mil(100.0, 0.0), "Paste");
        let copy = e.board.components().iter().last().unwrap().id;
        assert_ne!(copy, part);
        let own = e.board.component_parts(copy);
        assert_eq!(
            own.hand_placed.into_iter().collect::<Vec<_>>(),
            [own.texts[0].id]
        );
    }

    #[test]
    fn move_component_undo_redo_dirty() {
        let mut b = BoardBuilder::new(2, mil(62.0));
        let n = b.net("N");
        let c = b.add_component(
            "R1",
            "R0603",
            Point::mil(100.0, 100.0),
            0.0,
            tr_model::Side::Top,
        );
        let t = b.add_track(
            Layer::Copper(0),
            Point::mil(0.0, 0.0),
            Point::mil(50.0, 0.0),
            mil(10.0),
            Some(n),
        );
        let mut e = BoardEditor::new(b.build());
        assert!(!e.is_dirty());
        e.drag_begin(&[c.into(), t.into()], "Move");
        e.drag_to(Point::mil(10.0, 0.0));
        assert_eq!(
            e.board.component(c).unwrap().position,
            Point::mil(100.0, 100.0),
            "model untouched while dragging"
        );
        e.drag_to(Point::mil(25.0, -5.0));
        e.drag_end();
        assert_eq!(
            e.board.component(c).unwrap().position,
            Point::mil(125.0, 95.0)
        );
        assert_eq!(e.board.track(t).unwrap().end, Point::mil(75.0, -5.0));
        assert!(e.is_dirty());
        assert_eq!(e.undo_label(), Some("Move"));
        assert!(e.undo());
        assert_eq!(
            e.board.component(c).unwrap().position,
            Point::mil(100.0, 100.0)
        );
        assert!(!e.is_dirty());
        assert!(e.redo());
        assert_eq!(e.board.track(t).unwrap().start, Point::mil(25.0, -5.0));
        e.mark_saved();
        assert!(!e.is_dirty());
        e.drag_begin(&[c.into()], "Move");
        e.drag_cancel();
        assert!(!e.is_dirty() && !e.can_redo());
        // Space: rotate 90° about the part's reference point, one step, undo restores
        let pos = e.board.component(c).unwrap().position;
        assert!(e.rotate_by(&[c.into(), t.into()], 90.0, "Rotate"));
        assert_eq!(e.board.component(c).unwrap().rotation, 90.0);
        assert_eq!(e.board.component(c).unwrap().position, pos);
        assert_eq!(e.undo_label(), Some("Rotate"));
        assert!(e.undo());
        assert_eq!(e.board.component(c).unwrap().rotation, 0.0);
        assert!(
            !e.rotate_by(&[t.into()], 90.0, "Rotate"),
            "free tracks do not rotate"
        );
    }

    #[test]
    fn add_and_delete_tracks_and_vias_undo_redo() {
        let mut b = BoardBuilder::new(2, mil(62.0));
        let n = b.net("N");
        let c = b.add_component(
            "R1",
            "R0603",
            Point::mil(0.0, 0.0),
            0.0,
            tr_model::Side::Top,
        );
        let mut e = BoardEditor::new(b.build());
        let ts = e.add_tracks(
            &[
                (
                    Layer::Copper(0),
                    Point::mil(0.0, 0.0),
                    Point::mil(50.0, 0.0),
                    mil(10.0),
                    Some(n),
                ),
                (
                    Layer::Copper(0),
                    Point::mil(50.0, 0.0),
                    Point::mil(80.0, 30.0),
                    mil(10.0),
                    Some(n),
                ),
                (
                    Layer::Copper(0),
                    Point::mil(80.0, 30.0),
                    Point::mil(80.0, 30.0),
                    mil(10.0),
                    Some(n),
                ),
            ],
            "Place Track",
        );
        assert_eq!(ts.len(), 2, "zero-length segment dropped");
        assert_eq!(e.board.tracks().len(), 2);
        let v = e.add_via(
            Point::mil(80.0, 30.0),
            mil(24.0),
            mil(12.0),
            Some(n),
            "Place Via",
        );
        assert_eq!(e.undo_label(), Some("Place Via"));
        assert!(e.is_dirty());
        assert_eq!(
            e.delete(&[c.into()], "Delete"),
            0,
            "components are not deletable (writer v1)"
        );
        assert_eq!(e.delete(&[ts[0].into(), v.into(), c.into()], "Delete"), 2);
        assert_eq!(e.board.tracks().len(), 1);
        assert!(e.board.via(v).is_none());
        assert!(e.undo());
        assert!(e.board.via(v).is_some() && e.board.tracks().len() == 2);
        assert!(e.undo() && e.undo());
        assert!(e.board.tracks().is_empty() && e.board.vias().is_empty());
        assert!(!e.is_dirty());
        assert!(e.redo() && e.redo() && e.redo());
        assert_eq!(e.board.tracks().len(), 1);
        // a move after structural steps still undoes on the current board
        e.move_by(&[ts[1].into()], Point::mil(5.0, 0.0), "Move");
        assert_eq!(e.board.track(ts[1]).unwrap().start, Point::mil(55.0, 0.0));
        assert!(e.undo());
        assert_eq!(e.board.track(ts[1]).unwrap().start, Point::mil(50.0, 0.0));
    }

    /// The change journal per revision (online design rule check).
    #[test]
    fn changes_since_names_the_touched_objects() {
        use tr_model::{Change, ObjKind};
        let mut b = BoardBuilder::new(2, mil(62.0));
        let n = b.net("N");
        let t = b.add_track(
            Layer::Copper(0),
            Point::mil(0.0, 0.0),
            Point::mil(50.0, 0.0),
            mil(10.0),
            Some(n),
        );
        let mut e = BoardEditor::new(b.build());
        let r0 = e.revision;
        assert_eq!(e.changes_since(r0), Some(Vec::new()), "nothing changed");
        assert_eq!(e.changes_since(r0 + 1), None, "a revision of the future");
        // a move names the moved object
        e.move_by(&[t.into()], Point::mil(5.0, 0.0), "Move");
        let c = e.changes_since(r0).expect("journal of the move");
        assert!(
            c.contains(&Change::Modified(t.into(), ObjKind::Track)),
            "{c:?}"
        );
        // a structural edit names what it added; both steps together are still known
        let r1 = e.revision;
        let added = e.add_tracks(
            &[(
                Layer::Copper(0),
                Point::mil(0.0, 100.0),
                Point::mil(50.0, 100.0),
                mil(10.0),
                Some(n),
            )],
            "Place Track",
        );
        let c = e.changes_since(r1).expect("journal of the new track");
        assert_eq!(c, vec![Change::Added(added[0].into(), ObjKind::Track)]);
        let both = e.changes_since(r0).expect("two steps");
        assert!(both.len() >= 2 && both.ends_with(&c));
        // undo of the structural step swaps whole boards: unknown; undo of the move is a move again
        let r2 = e.revision;
        assert!(e.undo());
        assert_eq!(e.changes_since(r2), None, "snapshot undo has no journal");
        let r3 = e.revision;
        assert!(e.undo());
        let c = e.changes_since(r3).expect("undo of a move is journaled");
        assert!(c.contains(&Change::Modified(t.into(), ObjKind::Track)));
        assert_eq!(e.changes_since(r2), None, "the gap stays a gap");
        // a revision set from outside is a gap too
        let r4 = e.revision;
        e.revision += 1;
        assert_eq!(e.changes_since(r4), None);
        // old revisions fall out of the window
        let r5 = e.revision;
        for _ in 0..JOURNAL_STEPS + 1 {
            e.move_by(&[t.into()], Point::mil(1.0, 0.0), "Move");
        }
        assert_eq!(e.changes_since(r5), None);
        assert!(e.changes_since(e.revision - 3).is_some());
    }
}
