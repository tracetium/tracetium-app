//! # tr-edit – edit commands with undo / redo (R2: schematic sheets)
//!
//! Every edit is a transaction of object snapshots (before / after); undo and redo swap them back. A drag is ONE
//! transaction however many frames it lasts ([`SheetEditor::drag_begin`] … [`SheetEditor::drag_to`] …
//! [`SheetEditor::drag_end`]). Edited objects are `touch()`ed so the file writer re-serialises them; everything else is
//! written byte for byte as read.
//!
//! Moving a component moves its children (pins, parameters, body graphics, designator) – they are stored with absolute
//! coordinates. Wires attached to a moved object stretch (rubber band): a wire vertex that sits on a moved hot spot (pin
//! end, port / power port / net label / junction location, sheet entry) moves with it; the rest of the wire stays.
//!
//! Licence: MIT OR Apache-2.0.

pub mod annotate;
pub mod assembly;
pub mod autotext;
pub mod board;
mod contacts;
pub mod junctions;
pub mod libupdate;
pub mod paste_array;
pub mod turning;
pub mod was;
pub mod wiring;
pub use assembly::{AssemblyCommand, AssemblyEditor, AssemblyTxn};
pub use board::{next_free_designator, BoardClip, BoardEditor, ClipComponent, PasteOptions};
pub use contacts::{connection_points, ContactChange};
pub use paste_array::{PasteArray, Pasted, Spread};
pub use turning::Turn;

use std::collections::{BTreeMap, BTreeSet};
use tr_model::sch::{SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mirrored_arc, turned_arc, Coord, Point};

/// One undoable step.
#[derive(Debug, Clone)]
pub struct Txn {
    pub label: String,
    /// (object index, before, after) – `None` = the object did not exist (added) / was removed.
    pub changes: Vec<(usize, Option<SchObject>, Option<SchObject>)>,
}

#[derive(Debug, Clone, Default)]
struct Drag {
    /// Objects moved rigidly (with their descendants): index → snapshot.
    rigid: BTreeMap<usize, SchObject>,
    /// Wires stretched: index → (snapshot, vertex indices that follow the drag).
    stretch: BTreeMap<usize, (SchObject, Vec<usize>)>,
    /// Hot spots of objects that stay (pins, junctions, other wires' vertices): a stretched wire never slides a vertex
    /// that sits on one of them.
    pinned: BTreeSet<(i64, i64)>,
    label: String,
    /// Vertex / segment drag of a wire: the stretched vertices move by the plain delta (no orthogonal re-routing);
    /// `Some(true)` = only x follows (vertical segment), `Some(false)` = only y (horizontal segment).
    vertex: Option<Option<bool>>,
    /// Resize of a rectangle-like object by one of its 8 handles ([`resize_handles`] order).
    resize: Option<u8>,
    /// Electrical grid while dragging (QUEUE Q-033): hot spots that travel with the drag, where they were at its start.
    hot_moving: Vec<Point>,
    /// Hot spots of everything that stays put (see [`SheetEditor::drag_hotspot_snap`]).
    hot_fixed: Vec<Point>,
    /// The wires on the moved objects stay where they are ([`SheetEditor::drag_begin_alone`]).
    alone: bool,
}

/// A sheet with an undo history.
#[derive(Debug, Clone)]
pub struct SheetEditor {
    pub sheet: Sheet,
    undo: Vec<Txn>,
    redo: Vec<Txn>,
    /// Undo depth at the last save (dirty = depth differs or redo history was cut).
    saved_depth: Option<usize>,
    drag: Option<Drag>,
    /// Rubber band mode while dragging: `true` (default, RefEDA "Drag") keeps stretched wires horizontal / vertical
    /// by sliding the next vertex or inserting corners; `false` = any angle (only the attached vertex moves).
    pub orthogonal_drag: bool,
    /// Keep auto-junctions in step after every edit (QUEUE Q-018, [`junctions`]); on by default.
    pub auto_junctions: bool,
    /// Preference "Break Wires At Autojunctions" (Schematic – General): a wire passing through a new auto-junction is
    /// cut there. Off by default (UNVERIFIED factory value).
    pub break_wires: bool,
    /// Counts every change of the sheet (an edit, an undo, a redo) – a list made from the sheet at one revision is
    /// stale at another (Q-050: the change order of Update Schematics).
    pub revision: u64,
}

impl SheetEditor {
    pub fn new(sheet: Sheet) -> SheetEditor {
        SheetEditor {
            sheet,
            undo: Vec::new(),
            redo: Vec::new(),
            saved_depth: Some(0),
            drag: None,
            orthogonal_drag: true,
            auto_junctions: true,
            break_wires: false,
            revision: 0,
        }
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

    fn index(&self, id: SchId) -> Option<usize> {
        self.sheet.objects.iter().position(|o| o.id == id)
    }

    fn apply(&mut self, idx: usize, v: Option<SchObject>) {
        match v {
            Some(o) => {
                if idx < self.sheet.objects.len() {
                    self.sheet.objects[idx] = o;
                } else {
                    self.sheet.objects.push(o);
                }
                // the sheet record carries the font table: keep the decoded table in step (Properties › Font)
                if idx == 0 && self.sheet.objects[0].kind == SchKind::Sheet {
                    self.sheet.fonts = SchFont::table_from(&self.sheet.objects[0].props);
                    self.sheet.refresh_page();
                }
            }
            None => {
                // only the most recently added object can disappear (adds are appended)
                if idx + 1 == self.sheet.objects.len() {
                    self.sheet.objects.pop();
                }
            }
        }
    }

    fn push(&mut self, mut t: Txn) {
        if t.changes.is_empty() {
            return;
        }
        // auto-junctions (Q-018): re-evaluate the points the edited wires / pins / power ports / junctions touch, in
        // the same undo step
        if self.auto_junctions {
            let objs: Vec<&SchObject> = t
                .changes
                .iter()
                .flat_map(|(_, b, a)| [b.as_ref(), a.as_ref()])
                .flatten()
                .collect();
            let pts = junctions::candidates(&self.sheet, &objs);
            if !pts.is_empty() {
                let extra = self.sync_auto_junctions(&pts, &t.changes);
                t.changes.extend(extra);
            }
        }
        if let Some(d) = self.saved_depth {
            if d > self.undo.len() {
                self.saved_depth = None; // the saved state was in the redo history that is now cut
            }
        }
        self.redo.clear();
        self.undo.push(t);
        self.revision += 1;
    }

    /// The sheet continues under another file name (File › Save As, Q-362): `=DocumentName` in the title block follows
    /// at once. Not an undo step; the saved state is unchanged.
    pub fn set_file_name(&mut self, name: &str) {
        if self.sheet.file_name != name {
            self.sheet.file_name = name.to_string();
            self.revision += 1;
        }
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
        for (i, before, _) in t.changes.iter().rev() {
            self.apply(*i, before.clone());
        }
        // typed grid fields follow the restored sheet record (Q-348 / Q-016: snap grid edits and their undo)
        self.sheet.refresh_grids();
        self.redo.push(t);
        self.revision += 1;
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(t) = self.redo.pop() else {
            return false;
        };
        for (i, _, after) in t.changes.iter() {
            self.apply(*i, after.clone());
        }
        self.sheet.refresh_grids();
        self.undo.push(t);
        self.revision += 1;
        true
    }

    /// The objects plus all their descendants (children, grandchildren …), as indices.
    pub fn with_descendants(&self, ids: &[SchId]) -> BTreeSet<usize> {
        let mut set: BTreeSet<SchId> = ids.iter().copied().collect();
        loop {
            let n = set.len();
            for o in self.sheet.objects.iter().filter(|o| !o.deleted) {
                if o.owner.is_some_and(|w| set.contains(&w)) {
                    set.insert(o.id);
                }
            }
            if set.len() == n {
                break;
            }
        }
        set.iter().filter_map(|id| self.index(*id)).collect()
    }

    /// Connection hot spots of an object (where a wire end attaches).
    fn hot_spots(sheet: &Sheet, o: &SchObject) -> Vec<Point> {
        match o.kind {
            SchKind::Pin => vec![o.pin_end()],
            // an entry's own location is not used – it sits on its sheet symbol's edge
            SchKind::SheetEntry => sheet_entry_point(sheet, o).into_iter().collect(),
            SchKind::PowerPort | SchKind::NetLabel | SchKind::Junction | SchKind::Port => {
                vec![o.location]
            }
            SchKind::Wire | SchKind::Bus => o.points.clone(),
            _ => Vec::new(),
        }
    }

    /// Start dragging `ids` (selection). Their descendants move along; wires that are not selected but touch a moved
    /// hot spot stretch.
    pub fn drag_begin(&mut self, ids: &[SchId], label: &str) {
        self.begin_drag(ids, label, false);
    }

    /// Like [`SheetEditor::drag_begin`], but no wire follows: `ids` (with their descendants) move, everything that is
    /// attached to them stays where it is (QUEUE Q-293, Ctrl held when the drag starts).
    pub fn drag_begin_alone(&mut self, ids: &[SchId], label: &str) {
        self.begin_drag(ids, label, true);
    }

    fn begin_drag(&mut self, ids: &[SchId], label: &str, alone: bool) {
        let rigid_idx = self.with_descendants(ids);
        let mut hot: BTreeSet<(i64, i64)> = BTreeSet::new();
        for &i in &rigid_idx {
            for p in Self::hot_spots(&self.sheet, &self.sheet.objects[i]) {
                hot.insert((p.x, p.y));
            }
        }
        let mut stretch = BTreeMap::new();
        for (i, o) in self.sheet.objects.iter().enumerate() {
            if alone
                || o.deleted
                || rigid_idx.contains(&i)
                || !matches!(o.kind, SchKind::Wire | SchKind::Bus)
            {
                continue;
            }
            let vs: Vec<usize> = o
                .points
                .iter()
                .enumerate()
                .filter(|(_, p)| hot.contains(&(p.x, p.y)))
                .map(|(k, _)| k)
                .collect();
            if !vs.is_empty() {
                stretch.insert(i, (o.clone(), vs));
            }
        }
        let mut pinned: BTreeSet<(i64, i64)> = BTreeSet::new();
        for (i, o) in self.sheet.objects.iter().enumerate() {
            if o.deleted || rigid_idx.contains(&i) {
                continue;
            }
            let pts: Vec<Point> = match o.kind {
                SchKind::Wire | SchKind::Bus => {
                    if stretch.contains_key(&i) {
                        // only its end vertices that do not move can pin other wires
                        let moved: &Vec<usize> = &stretch[&i].1;
                        let n = o.points.len();
                        [0, n.saturating_sub(1)]
                            .iter()
                            .filter(|k| !moved.contains(k))
                            .filter_map(|k| o.points.get(*k).copied())
                            .collect()
                    } else {
                        o.points.clone()
                    }
                }
                _ => Self::hot_spots(&self.sheet, o),
            };
            for p in pts {
                pinned.insert((p.x, p.y));
            }
        }
        // electrical grid (Q-033): the hot spots of the moved objects – not an entry that slides along its sheet
        // symbol's edge (it does not follow the pointer delta) and not a pin of a hidden part
        let rigid_ids: BTreeSet<SchId> = rigid_idx
            .iter()
            .map(|&i| self.sheet.objects[i].id)
            .collect();
        let mut hot_moving = Vec::new();
        for &i in &rigid_idx {
            let o = &self.sheet.objects[i];
            if o.deleted
                || (o.kind == SchKind::Pin && !self.sheet.child_visible(o))
                || (o.kind == SchKind::SheetEntry
                    && !o.owner.is_some_and(|w| rigid_ids.contains(&w)))
            {
                continue;
            }
            hot_moving.extend(Self::hot_spots(&self.sheet, o));
        }
        let hot_fixed = self.fixed_hot_spots(&rigid_idx, &stretch, &hot_moving, true);
        self.drag = Some(Drag {
            pinned,
            rigid: rigid_idx
                .iter()
                .map(|&i| (i, self.sheet.objects[i].clone()))
                .collect(),
            stretch,
            label: label.to_string(),
            vertex: None,
            resize: None,
            hot_moving,
            hot_fixed,
            alone,
        });
    }

    /// Hot spots that stay put during a drag (Q-033): every electrical hot spot of the sheet except those of the moved
    /// objects (`moved`), the vertices of stretched wires that follow (with `slide` – the orthogonal rubber band may
    /// also slide a wire's inner corners – only a stretched wire's end vertices that do not follow are kept) and any
    /// point where a moving hot spot starts (what sits there travels or stretches along).
    fn fixed_hot_spots(
        &self,
        moved: &BTreeSet<usize>,
        stretch: &BTreeMap<usize, (SchObject, Vec<usize>)>,
        moving: &[Point],
        slide: bool,
    ) -> Vec<Point> {
        let away: BTreeSet<(i64, i64)> = moving.iter().map(|p| (p.x, p.y)).collect();
        let mut v = Vec::new();
        for (i, o) in self.sheet.objects.iter().enumerate() {
            if o.deleted
                || moved.contains(&i)
                || (o.kind == SchKind::Pin && !self.sheet.child_visible(o))
            {
                continue;
            }
            match stretch.get(&i) {
                Some((_, vs)) => {
                    let n = o.points.len();
                    v.extend(o.points.iter().enumerate().filter_map(|(k, p)| {
                        let keep = !vs.contains(&k) && (!slide || k == 0 || k + 1 == n);
                        keep.then_some(*p)
                    }));
                }
                None => v.extend(Self::hot_spots(&self.sheet, o)),
            }
        }
        v.retain(|p| !away.contains(&(p.x, p.y)));
        v.sort_by_key(|p| (p.x, p.y));
        v.dedup();
        v
    }

    /// Electrical grid while dragging placed objects (QUEUE Q-033, P-schematic-0283 – as during placement, Q-016):
    /// the drag delta that puts one of the dragged hot spots (pin ends of the shown part, wire vertices, ports, net
    /// labels, power ports, junctions, sheet entries moved with their symbol) onto the nearest hot spot of an object
    /// that stays, within `range` of where that dragged hot spot is at the unsnapped pointer delta `raw`. A dragged
    /// wire segment follows one axis only, so only hot spots on its line count. `None` = nothing in range, no drag,
    /// or a handle resize (the snap grid applies). Returns `(delta, hot spot)`.
    pub fn drag_hotspot_snap(&self, raw: Point, range: Coord) -> Option<(Point, Point)> {
        let d = self.drag.as_ref()?;
        if d.resize.is_some() || range <= 0 {
            return None;
        }
        match d.vertex {
            Some(Some(only_x)) => {
                let mut best: Option<(Coord, Point, Point)> = None;
                for m in &d.hot_moving {
                    for h in &d.hot_fixed {
                        let (on_line, dist, delta) = if only_x {
                            (
                                h.y == m.y,
                                (h.x - m.x - raw.x).abs(),
                                Point::new(h.x - m.x, 0),
                            )
                        } else {
                            (
                                h.x == m.x,
                                (h.y - m.y - raw.y).abs(),
                                Point::new(0, h.y - m.y),
                            )
                        };
                        if on_line && dist <= range && best.is_none_or(|b| dist < b.0) {
                            best = Some((dist, delta, *h));
                        }
                    }
                }
                best.map(|(_, c, h)| (c, h))
            }
            _ => hotspot_snap(&d.hot_fixed, raw, &d.hot_moving, range),
        }
    }

    /// Start dragging vertices `verts` of wire / bus `id` (RefEDA: drag a vertex of the selected wire; drag a segment
    /// = both its vertices, moving perpendicular to it). Other wires with a vertex on a moved vertex follow; nothing
    /// else moves. One undo step at [`SheetEditor::drag_end`].
    pub fn drag_vertices_begin(&mut self, id: SchId, verts: &[usize], label: &str) {
        let Some(i) = self.index(id) else {
            return;
        };
        let o = &self.sheet.objects[i];
        // wires / buses, and the graphic polylines / polygons (UX baseline gap 4: vertex editing by handles)
        if !matches!(
            o.kind,
            SchKind::Wire | SchKind::Bus | SchKind::Polyline | SchKind::Polygon
        ) {
            return;
        }
        let wire = matches!(o.kind, SchKind::Wire | SchKind::Bus);
        let verts: Vec<usize> = verts
            .iter()
            .copied()
            .filter(|k| *k < o.points.len())
            .collect();
        if verts.is_empty() {
            return;
        }
        let axis = if verts.len() == 2 {
            let (a, b) = (o.points[verts[0]], o.points[verts[1]]);
            if a.x == b.x {
                Some(true)
            } else if a.y == b.y {
                Some(false)
            } else {
                None
            }
        } else {
            None
        };
        let moved: BTreeSet<(i64, i64)> = verts
            .iter()
            .map(|k| (o.points[*k].x, o.points[*k].y))
            .collect();
        // electrical grid (Q-033): a wire's / bus's dragged vertices snap; a graphic line has no hot spots
        let hot_moving: Vec<Point> = if wire {
            verts.iter().map(|k| o.points[*k]).collect()
        } else {
            Vec::new()
        };
        let mut stretch = BTreeMap::new();
        stretch.insert(i, (o.clone(), verts));
        for (j, w) in self.sheet.objects.iter().enumerate() {
            // only wires drag connected wires along; a graphic line moves alone
            if !wire || j == i || w.deleted || !matches!(w.kind, SchKind::Wire | SchKind::Bus) {
                continue;
            }
            let vs: Vec<usize> = w
                .points
                .iter()
                .enumerate()
                .filter(|(_, p)| moved.contains(&(p.x, p.y)))
                .map(|(k, _)| k)
                .collect();
            if !vs.is_empty() {
                stretch.insert(j, (w.clone(), vs));
            }
        }
        let hot_fixed = if wire {
            // the dragged wire itself is in `stretch`: its other vertices stay put
            self.fixed_hot_spots(&BTreeSet::new(), &stretch, &hot_moving, false)
        } else {
            Vec::new()
        };
        self.drag = Some(Drag {
            pinned: BTreeSet::new(),
            rigid: BTreeMap::new(),
            stretch,
            label: label.to_string(),
            vertex: Some(axis),
            resize: None,
            hot_moving,
            hot_fixed,
            alone: false,
        });
    }

    /// Can everything the drag takes along go by `delta`? Not when a place in a damaged file is so far away that the sum
    /// leaves the coordinate range.
    fn drag_fits(&self, delta: Point) -> bool {
        let Some(d) = &self.drag else {
            return true;
        };
        let stretched = d.stretch.values().map(|(o, _)| o);
        d.rigid.values().chain(stretched).all(|o| fits(o, delta))
    }

    /// Move the dragged objects to snapshot + `delta` (absolute from the drag start – no drift). They stay together
    /// where they are when one of them would leave the coordinate range.
    pub fn drag_to(&mut self, delta: Point) {
        if !self.drag_fits(delta) {
            return;
        }
        let Some(d) = self.drag.as_ref() else {
            return;
        };
        if let Some(h) = d.resize {
            if let Some((i, o)) = d.rigid.iter().next().map(|(i, o)| (*i, o.clone())) {
                let mut n = o.clone();
                resize_rect(&mut n, h, delta);
                if n != self.sheet.objects[i] {
                    n.touch();
                    self.sheet.objects[i] = n;
                }
            }
            return;
        }
        let rigid: Vec<(usize, SchObject)> = d.rigid.iter().map(|(i, o)| (*i, o.clone())).collect();
        let stretch: Vec<(usize, SchObject, Vec<usize>)> = d
            .stretch
            .iter()
            .map(|(i, (o, v))| (*i, o.clone(), v.clone()))
            .collect();
        let rigid_set: BTreeSet<SchId> = rigid.iter().map(|(_, o)| o.id).collect();
        // A sheet entry dragged without its sheet symbol slides along the symbol's edges (owner click-test #2 item 4):
        // it keeps to the 100 mil grid of the symbol and changes side when the pointer crosses the middle. The wires
        // on it follow the entry's real move, not the raw pointer delta.
        let mut delta = delta;
        let mut entry_moves = Vec::new();
        for (i, o) in &rigid {
            if o.kind == SchKind::SheetEntry && !o.owner.is_some_and(|w| rigid_set.contains(&w)) {
                if let Some(moved) = slide_entry(&self.sheet, o, delta) {
                    entry_moves.push((*i, moved));
                }
            }
        }
        if let Some((_, first)) = entry_moves.first() {
            let before = &rigid
                .iter()
                .find(|(i, _)| *i == entry_moves[0].0)
                .unwrap()
                .1;
            if let (Some(a), Some(b)) = (
                sheet_entry_point(&self.sheet, before),
                sheet_entry_point(&self.sheet, first),
            ) {
                delta = b - a;
            }
        }
        for (i, mut o) in rigid {
            if let Some((_, m)) = entry_moves.iter().find(|(k, _)| *k == i) {
                self.sheet.objects[i] = m.clone();
                continue;
            }
            translate(&mut o, delta);
            self.sheet.objects[i] = o;
        }
        let grid = if self.sheet.snap_grid > 0 {
            self.sheet.snap_grid
        } else {
            tr_model::units::mil(100.0)
        };
        let pinned = d.pinned.clone();
        let vertex = d.vertex;
        let delta = match vertex {
            Some(Some(true)) => Point::new(delta.x, 0),
            Some(Some(false)) => Point::new(0, delta.y),
            _ => delta,
        };
        for (i, mut o, vs) in stretch {
            o.points = if vertex.is_none() {
                stretch_keep_connections(&o.points, &vs, delta, grid, &pinned, self.orthogonal_drag)
            } else {
                let mut p = o.points.clone();
                for k in vs {
                    p[k] = p[k] + delta;
                }
                p
            };
            o.touch();
            self.sheet.objects[i] = o;
        }
    }

    /// Finish the drag: one transaction (nothing recorded when the objects did not move).
    pub fn drag_end(&mut self) {
        let Some(d) = self.drag.take() else {
            return;
        };
        if d.vertex.is_some() {
            // a vertex dragged onto its neighbour leaves no zero-length segment
            for i in d.stretch.keys() {
                let o = &mut self.sheet.objects[*i];
                let mut p = o.points.clone();
                p.dedup();
                if p.len() >= 2 && p.len() != o.points.len() {
                    o.points = p;
                    o.touch();
                }
            }
        }
        let mut changes = Vec::new();
        for (i, before) in d
            .rigid
            .into_iter()
            .chain(d.stretch.into_iter().map(|(i, (o, _))| (i, o)))
        {
            let after = self.sheet.objects[i].clone();
            if after.location != before.location
                || after.points != before.points
                || after.corner != before.corner
                || after.radius != before.radius
                || after.style != before.style
            {
                changes.push((i, Some(before), Some(after)));
            }
        }
        self.push(Txn {
            label: d.label,
            changes,
        });
    }

    /// Start resizing a text frame / rectangle / image by handle `handle` (0 top-left, 1 top, 2 top-right, 3 right,
    /// 4 bottom-right, 5 bottom, 6 bottom-left, 7 left – RefEDA: a corner handle resizes both axes, a side handle one).
    /// [`SheetEditor::drag_to`] then moves that handle by the delta; [`SheetEditor::drag_end`] records ONE step.
    pub fn resize_begin(&mut self, id: SchId, handle: u8, label: &str) {
        self.drag_end();
        let Some(i) = self.index(id) else {
            return;
        };
        if resize_handles(&self.sheet.objects[i]).is_none() || handle > 7 {
            return;
        }
        let mut rigid = BTreeMap::new();
        rigid.insert(i, self.sheet.objects[i].clone());
        self.drag = Some(Drag {
            rigid,
            label: label.to_string(),
            resize: Some(handle),
            ..Drag::default()
        });
    }

    /// Change the font of objects (Properties › Font) as ONE step: an equal entry of the sheet font table is reused,
    /// otherwise the font is appended to the table (sheet record `FontIdCount` / `FontName<n>` / `Size<n>` …).
    pub fn set_font(&mut self, ids: &[SchId], font: &SchFont, label: &str) {
        let mut changes = Vec::new();
        let fid = match self.sheet.fonts.iter().position(|f| f == font) {
            Some(k) => (k + 1) as u16,
            None => {
                if self.sheet.objects.first().map(|o| o.kind) != Some(SchKind::Sheet) {
                    return;
                }
                let before = self.sheet.objects[0].clone();
                let mut after = before.clone();
                let id = font.append_to(&mut after.props);
                after.touch();
                self.sheet.objects[0] = after.clone();
                self.sheet.fonts = SchFont::table_from(&after.props);
                changes.push((0, Some(before), Some(after)));
                id
            }
        };
        for id in ids {
            let Some(i) = self.index(*id) else {
                continue;
            };
            let before = self.sheet.objects[i].clone();
            if before.font_id == fid {
                continue;
            }
            let mut after = before.clone();
            after.font_id = fid;
            after.props.set("FontID", fid.to_string());
            after.touch();
            self.sheet.objects[i] = after.clone();
            changes.push((i, Some(before), Some(after)));
        }
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
    }

    /// Delete vertex `k` of a polyline / polygon / wire / bus as ONE step (RefEDA: click-hold a vertex + Delete). A line
    /// keeps at least 2 vertices, a polygon at least 3; returns whether the vertex was removed.
    pub fn delete_vertex(&mut self, id: SchId, k: usize, label: &str) -> bool {
        let Some(i) = self.index(id) else {
            return false;
        };
        let before = self.sheet.objects[i].clone();
        let min = match before.kind {
            SchKind::Polygon => 3,
            SchKind::Polyline | SchKind::Wire | SchKind::Bus => 2,
            _ => return false,
        };
        if k >= before.points.len() || before.points.len() <= min {
            return false;
        }
        let mut after = before.clone();
        after.points.remove(k);
        after.touch();
        self.sheet.objects[i] = after.clone();
        self.push(Txn {
            label: label.to_string(),
            changes: vec![(i, Some(before), Some(after))],
        });
        true
    }

    /// Abort a drag (Esc): restore the snapshots.
    pub fn drag_cancel(&mut self) {
        if let Some(d) = self.drag.take() {
            for (i, o) in d
                .rigid
                .into_iter()
                .chain(d.stretch.into_iter().map(|(i, (o, _))| (i, o)))
            {
                self.sheet.objects[i] = o;
            }
        }
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    /// The drag in progress leaves the wires where they are ([`SheetEditor::drag_begin_alone`]).
    pub fn dragging_alone(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.alone)
    }
    /// A handle resize ([`SheetEditor::resize_begin`]) is in progress.
    pub fn resizing(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.resize.is_some())
    }

    /// Move objects by `delta` as one step (keyboard nudge, Move dialog). `false`: they would leave the coordinate range
    /// and stay where they are.
    pub fn move_by(&mut self, ids: &[SchId], delta: Point, label: &str) -> bool {
        self.drag_begin(ids, label);
        let fits = self.drag_fits(delta);
        self.drag_to(delta);
        self.drag_end();
        fits
    }

    /// Change one object with a closure as one step (properties panel).
    pub fn modify(&mut self, id: SchId, label: &str, f: impl FnOnce(&mut SchObject)) {
        let Some(i) = self.index(id) else {
            return;
        };
        let before = self.sheet.objects[i].clone();
        let mut after = before.clone();
        f(&mut after);
        if after == before {
            return;
        }
        after.touch();
        self.sheet.objects[i] = after.clone();
        if i == 0 {
            self.sheet.refresh_page(); // Document Options edit the sheet record (Q-347)
        }
        self.push(Txn {
            label: label.to_string(),
            changes: vec![(i, Some(before), Some(after))],
        });
    }

    /// Change several objects with the same closure as ONE step (Properties of a multi-selection).
    pub fn modify_many(&mut self, ids: &[SchId], label: &str, f: impl Fn(&mut SchObject)) {
        let mut changes = Vec::new();
        for id in ids {
            let Some(i) = self.index(*id) else {
                continue;
            };
            let before = self.sheet.objects[i].clone();
            let mut after = before.clone();
            f(&mut after);
            if after == before {
                continue;
            }
            after.touch();
            self.sheet.objects[i] = after.clone();
            changes.push((i, Some(before), Some(after)));
        }
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
    }

    /// Delete objects with their descendants as one step (tombstones – IDs of the other objects do not move).
    pub fn delete(&mut self, ids: &[SchId], label: &str) {
        let idx = self.with_descendants(ids);
        let mut changes = Vec::new();
        for i in idx {
            let before = self.sheet.objects[i].clone();
            if before.deleted {
                continue;
            }
            let mut after = before.clone();
            after.deleted = true;
            self.sheet.objects[i] = after.clone();
            changes.push((i, Some(before), Some(after)));
        }
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
    }

    /// Clipboard copy: the objects with their descendants, owners re-expressed as positions inside the returned list
    /// (`owner = Some(SchId(k))` = the k-th clipboard object). Top-level objects come first.
    pub fn copy(&self, ids: &[SchId]) -> Vec<SchObject> {
        let idx: Vec<usize> = self.with_descendants(ids).into_iter().collect();
        let pos: std::collections::HashMap<SchId, usize> = idx
            .iter()
            .enumerate()
            .map(|(k, i)| (self.sheet.objects[*i].id, k))
            .collect();
        idx.iter()
            .map(|i| {
                let mut o = self.sheet.objects[*i].clone();
                o.owner = o.owner.and_then(|w| pos.get(&w).map(|k| SchId(*k as u32)));
                o
            })
            .collect()
    }

    /// Paste clipboard objects moved by `offset` as ONE step; returns the new IDs of the top-level objects.
    pub fn paste(&mut self, clip: &[SchObject], offset: Point, label: &str) -> Vec<SchId> {
        let base = self.sheet.objects.len();
        let mut changes = Vec::new();
        let mut tops = Vec::new();
        for (k, o) in clip.iter().enumerate() {
            let mut n = o.clone();
            n.id = SchId((base + k) as u32);
            n.owner = o.owner.map(|w| SchId(base as u32 + w.0));
            n.deleted = false;
            translate(&mut n, offset);
            if n.owner.is_none() {
                tops.push(n.id);
            }
            self.sheet.objects.push(n.clone());
            changes.push((base + k, None, Some(n)));
        }
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
        tops
    }

    /// Rotate objects (with descendants) 90° counter-clockwise about `center` as one step (Space in RefEDA). Attached
    /// wires are not rubber-banded by a rotation (the reference tool behaves the same: pins leave their wires).
    pub fn rotate90(&mut self, ids: &[SchId], center: Point, label: &str) {
        self.rotate_quarters(ids, center, 1, label);
    }

    /// Rotate 90° clockwise (Shift+Space) as one step – three quarter turns counter-clockwise.
    pub fn rotate90_cw(&mut self, ids: &[SchId], center: Point, label: &str) {
        self.rotate_quarters(ids, center, 3, label);
    }

    /// Rotate `turns` × 90° counter-clockwise about `center` as ONE step (Properties › Rotation).
    pub fn rotate_quarters(&mut self, ids: &[SchId], center: Point, turns: u8, label: &str) {
        self.turn(ids, center, Turn::Quarters(turns), label);
    }

    /// One step that turns or mirrors objects with their descendants ([`turning::turn_objects`]).
    fn turn(&mut self, ids: &[SchId], center: Point, turn: Turn, label: &str) {
        let idx: Vec<usize> = self.with_descendants(ids).into_iter().collect();
        let mut turned: Vec<SchObject> =
            idx.iter().map(|i| self.sheet.objects[*i].clone()).collect();
        turning::turn_objects(&mut turned, &self.sheet.fonts, center, turn);
        let mut changes = Vec::new();
        for (i, mut o) in idx.into_iter().zip(turned) {
            let before = self.sheet.objects[i].clone();
            if before.kind == SchKind::SheetEntry && o == before {
                // an entry without its symbol does not turn
                continue;
            }
            o.touch();
            self.sheet.objects[i] = o.clone();
            changes.push((i, Some(before), Some(o)));
        }
        if !matches!(turn, Turn::Quarters(n) if n.is_multiple_of(4)) {
            self.settle_texts(&mut changes);
        }
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
    }

    /// After a turn or mirror of whole parts: put their texts with automatic position where the sides with pins leave
    /// room (Q-466). `changes` holds the turned objects with all their children.
    fn settle_texts(&mut self, changes: &mut [(usize, Option<SchObject>, Option<SchObject>)]) {
        let turned: Vec<&SchObject> = changes
            .iter()
            .filter_map(|c| self.sheet.objects.get(c.0))
            .collect();
        for (k, at) in autotext::after_turn(&self.sheet, &turned) {
            let Some((i, _, after)) = changes.get_mut(k) else {
                continue;
            };
            autotext::put(&mut self.sheet.objects[*i], at);
            *after = Some(self.sheet.objects[*i].clone());
        }
    }

    /// Mirror objects (with descendants) about the vertical line through `center` (`horizontal = true`, RefEDA key X)
    /// or the horizontal line (`false`, key Y) as one step. Derived from the corpus (16 mirrored parts compared with
    /// unmirrored twins of the same library part and orientation): `IsMirrored` toggles, the part's primitives are
    /// stored flipped in WORLD x, pin orientation 0 ↔ 2. A Y mirror = X mirror + 180° (orientation + 2), pins 1 ↔ 3.
    /// Text children (designator, parameters) move with the flip and keep orientation / justification (UNVERIFIED);
    /// those with automatic position are placed anew ([`autotext`], measured).
    pub fn mirror(&mut self, ids: &[SchId], center: Point, horizontal: bool, label: &str) {
        let turn = if horizontal {
            Turn::MirrorX
        } else {
            Turn::MirrorY
        };
        self.turn(ids, center, turn, label);
    }

    /// Drawing order (QUEUE Q-025, Edit › Move › Bring To Front / Send To Back): objects are drawn in record order,
    /// newest on top. Move the top-level objects `ids` (with their descendants) to the end of the record list, keeping
    /// their relative order, as ONE undo step: the old records become tombstones and copies with new IDs are appended
    /// (owners re-pointed, `UniqueID` kept – it is the same object). Returns `(old, new)` ID pairs of the moved
    /// top-level objects (callers re-point their selection).
    pub fn move_to_front(&mut self, ids: &[SchId], label: &str) -> Vec<(SchId, SchId)> {
        let sorted: BTreeSet<SchId> = ids.iter().copied().collect();
        let sorted: Vec<SchId> = sorted.into_iter().collect();
        self.move_to_end_in_order(&sorted, label)
    }

    /// [`Self::move_to_front`] with the order given by the caller (QUEUE Q-097, Bring To Front Of / Send To Back
    /// Of): the top-level objects `ids` (with their descendants) are appended in THIS order (duplicates, children,
    /// tombstones and the sheet header are skipped), ONE undo step. Returns `(old, new)` ID pairs in that order.
    pub fn move_to_end_in_order(&mut self, ids: &[SchId], label: &str) -> Vec<(SchId, SchId)> {
        let mut tops: Vec<SchId> = Vec::new();
        for id in ids {
            let ok = self
                .sheet
                .get(*id)
                .is_some_and(|o| !o.deleted && o.owner.is_none() && id.0 != 0);
            if ok && !tops.contains(id) {
                tops.push(*id);
            }
        }
        if tops.is_empty() {
            return Vec::new();
        }
        let mut idx: Vec<usize> = Vec::new();
        for t in &tops {
            for i in self.with_descendants(&[*t]) {
                if !idx.contains(&i) {
                    idx.push(i);
                }
            }
        }
        let base = self.sheet.objects.len();
        let map: BTreeMap<SchId, SchId> = idx
            .iter()
            .enumerate()
            .map(|(k, i)| (self.sheet.objects[*i].id, SchId((base + k) as u32)))
            .collect();
        let mut changes = Vec::new();
        let mut added = Vec::new();
        for (k, i) in idx.iter().enumerate() {
            let before = self.sheet.objects[*i].clone();
            let mut n = before.clone();
            n.id = SchId((base + k) as u32);
            n.owner = before.owner.map(|w| map.get(&w).copied().unwrap_or(w));
            let mut gone = before.clone();
            gone.deleted = true;
            self.sheet.objects[*i] = gone.clone();
            changes.push((*i, Some(before), Some(gone)));
            added.push(n);
        }
        for n in added {
            let i = self.sheet.objects.len();
            self.sheet.objects.push(n.clone());
            changes.push((i, None, Some(n)));
        }
        self.push(Txn {
            label: label.to_string(),
            changes,
        });
        tops.iter().map(|t| (*t, map[t])).collect()
    }

    /// Replace existing objects by `changed` (matched by ID) and append `added` as ONE undo step; returns the IDs of
    /// the added objects. Nothing is recorded when nothing differs.
    pub fn change_and_add(
        &mut self,
        changed: Vec<SchObject>,
        added: Vec<SchObject>,
        label: &str,
    ) -> Vec<SchId> {
        let mut changes = Vec::new();
        for mut n in changed {
            let Some(i) = self.index(n.id) else {
                continue;
            };
            let before = self.sheet.objects[i].clone();
            if before == n {
                continue;
            }
            n.touch();
            self.sheet.objects[i] = n.clone();
            changes.push((i, Some(before), Some(n)));
        }
        let mut ids = Vec::new();
        for mut o in added {
            let i = self.sheet.objects.len();
            o.id = SchId(i as u32);
            o.touch();
            self.sheet.objects.push(o.clone());
            changes.push((i, None, Some(o)));
            ids.push(SchId(i as u32));
        }
        if !changes.is_empty() {
            self.push(Txn {
                label: label.to_string(),
                changes,
            });
        }
        ids
    }

    /// Add a new object (appended; its ID = the next record index). Returns the ID.
    pub fn add(&mut self, mut o: SchObject, label: &str) -> SchId {
        let i = self.sheet.objects.len();
        o.id = SchId(i as u32);
        o.touch();
        self.sheet.objects.push(o.clone());
        self.push(Txn {
            label: label.to_string(),
            changes: vec![(i, None, Some(o))],
        });
        SchId(i as u32)
    }
}

/// Translate an object rigidly and mark it edited.
/// Rubber band that keeps a wire orthogonal (owner click-test #2 item 2, RefEDA "Drag"): the vertices in `moved`
/// follow `d`; when an END vertex moves and its segment was horizontal / vertical, the next vertex slides along with
/// it (so that segment keeps its direction and the following perpendicular segment stays perpendicular) unless that
/// vertex is pinned by something that stays; otherwise corners are inserted (a Z with its middle leg on the grid, or an
/// L when the run is too short). Both ends moving = the whole wire moves. Diagonal segments stay any-angle.
/// Kinds resized by handles: text frames, rectangles, rounded rectangles, images, compile masks (location + corner).
pub fn resizable(k: SchKind) -> bool {
    matches!(
        k,
        SchKind::TextFrame
            | SchKind::Rectangle
            | SchKind::RoundRect
            | SchKind::Image
            | SchKind::CompileMask
    )
}

/// The 8 resize handles of a rectangle-like object in world coordinates: top-left, top, top-right, right,
/// bottom-right, bottom, bottom-left, left (y grows upwards).
pub fn resize_handles(o: &SchObject) -> Option<[Point; 8]> {
    if !resizable(o.kind) {
        return None;
    }
    // a collapsed compile mask only moves (reference documentation; key `Collapsed=T` MEASURED, Q-133)
    if o.kind == SchKind::CompileMask
        && o.props
            .get("Collapsed")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("T"))
    {
        return None;
    }
    let c = o.corner?;
    let (x0, x1) = (o.location.x.min(c.x), o.location.x.max(c.x));
    let (y0, y1) = (o.location.y.min(c.y), o.location.y.max(c.y));
    let (xm, ym) = ((x0 + x1) / 2, (y0 + y1) / 2);
    Some([
        Point::new(x0, y1),
        Point::new(xm, y1),
        Point::new(x1, y1),
        Point::new(x1, ym),
        Point::new(x1, y0),
        Point::new(xm, y0),
        Point::new(x0, y0),
        Point::new(x0, ym),
    ])
}

/// Smallest side a handle resize leaves (10 mil).
const MIN_SIDE: Coord = tr_model::units::UNITS_PER_MIL * 10;

/// Move handle `h` of a rectangle-like object by `d` (see [`resize_handles`]); the opposite side stays, the box never
/// gets narrower than 10 mil. The coordinate that holds a side (location or corner) keeps that role, so an untouched
/// side is written exactly as read.
pub fn resize_rect(o: &mut SchObject, h: u8, d: Point) {
    let Some(mut c) = o.corner else {
        return;
    };
    let mut l = o.location;
    let (left, right, top, bottom) = match h {
        0 => (true, false, true, false),
        1 => (false, false, true, false),
        2 => (false, true, true, false),
        3 => (false, true, false, false),
        4 => (false, true, false, true),
        5 => (false, false, false, true),
        6 => (true, false, false, true),
        _ => (true, false, false, false),
    };
    // x: the smaller of location.x / corner.x is the left side
    {
        let (lo, hi) = if l.x <= c.x {
            (&mut l.x, &mut c.x)
        } else {
            (&mut c.x, &mut l.x)
        };
        if left {
            *lo = (*lo + d.x).min(*hi - MIN_SIDE);
        }
        if right {
            *hi = (*hi + d.x).max(*lo + MIN_SIDE);
        }
    }
    {
        let (lo, hi) = if l.y <= c.y {
            (&mut l.y, &mut c.y)
        } else {
            (&mut c.y, &mut l.y)
        };
        if bottom {
            *lo = (*lo + d.y).min(*hi - MIN_SIDE);
        }
        if top {
            *hi = (*hi + d.y).max(*lo + MIN_SIDE);
        }
    }
    o.location = l;
    o.corner = Some(c);
}

pub fn stretch_orthogonal(
    orig: &[Point],
    moved: &[usize],
    d: Point,
    grid: tr_model::units::Coord,
    pinned: &BTreeSet<(i64, i64)>,
) -> Vec<Point> {
    let n = orig.len();
    let mut pts = orig.to_vec();
    for &k in moved {
        if k < n {
            pts[k] = pts[k] + d;
        }
    }
    if n < 2 || d == Point::ORIGIN {
        return pts;
    }
    if moved.contains(&0) && moved.contains(&(n - 1)) {
        // Both ends follow the part. The wire moves rigidly unless an interior vertex that does not move is held by
        // something that stays (a junction, another wire's end – a T into this wire): moving it would leave that
        // branch behind (part drag with a wire looping from pin to pin through junctions). Then each end is
        // stretched on its own and the held vertices stay where they are.
        let held =
            (1..n - 1).any(|k| !moved.contains(&k) && pinned.contains(&(orig[k].x, orig[k].y)));
        if !held {
            return orig.iter().map(|p| *p + d).collect();
        }
        // the far end first: that keeps vertex 0 at index 0, so the near end is then stretched on the result
        let tail_moved: Vec<usize> = moved.iter().copied().filter(|&k| k != 0).collect();
        let tail = stretch_orthogonal(orig, &tail_moved, d, grid, pinned);
        let mut out = stretch_orthogonal(&tail, &[0], d, grid, pinned);
        out.dedup();
        return out;
    }
    let k = if moved.contains(&0) {
        0
    } else if moved.contains(&(n - 1)) {
        n - 1
    } else {
        return pts; // only interior vertices on hot spots (e.g. a junction): plain stretch
    };
    let nb = if k == 0 { 1 } else { n - 2 };
    if moved.contains(&nb) {
        return pts;
    }
    let (e, o) = (orig[k], orig[nb]);
    let horiz = e.y == o.y && e.x != o.x;
    let vert = e.x == o.x && e.y != o.y;
    if !(horiz || vert) {
        return pts;
    }
    if (horiz && d.y == 0) || (vert && d.x == 0) {
        return pts; // moving along the segment keeps it straight
    }
    // slide the next vertex when the segment after it is perpendicular and nothing holds it
    if n >= 3 && !pinned.contains(&(o.x, o.y)) {
        let m = if k == 0 { orig[2] } else { orig[n - 3] };
        let next_perp = if horiz {
            m.x == o.x && m.y != o.y
        } else {
            m.y == o.y && m.x != o.x
        };
        if next_perp {
            if horiz {
                pts[nb].y += d.y;
            } else {
                pts[nb].x += d.x;
            }
            return pts;
        }
    }
    // insert corners between the fixed vertex `o` and the moved end `e2`
    let e2 = e + d;
    let snap = |v: i64| (v as f64 / grid as f64).round() as i64 * grid;
    let corners: Vec<Point> = if horiz {
        let mx = o.x + snap((e2.x - o.x) / 2);
        if (mx - o.x).signum() * (e2.x - mx).signum() > 0 {
            vec![Point::new(mx, o.y), Point::new(mx, e2.y)]
        } else {
            vec![Point::new(o.x, e2.y)]
        }
    } else {
        let my = o.y + snap((e2.y - o.y) / 2);
        if (my - o.y).signum() * (e2.y - my).signum() > 0 {
            vec![Point::new(o.x, my), Point::new(e2.x, my)]
        } else {
            vec![Point::new(e2.x, o.y)]
        }
    };
    // path from the fixed side: …, o, corners…, e2
    let mut out = Vec::with_capacity(n + 2);
    if k == n - 1 {
        out.extend_from_slice(&orig[..n - 1]);
        out.extend(corners);
        out.push(e2);
    } else {
        out.push(e2);
        out.extend(corners.into_iter().rev());
        out.extend_from_slice(&orig[1..]);
    }
    out.dedup();
    out
}

/// `p` lies on the segment `a`–`b` (ends included).
fn on_segment(p: Point, a: Point, b: Point) -> bool {
    let cross =
        (b.x - a.x) as i128 * (p.y - a.y) as i128 - (b.y - a.y) as i128 * (p.x - a.x) as i128;
    cross == 0
        && p.x >= a.x.min(b.x)
        && p.x <= a.x.max(b.x)
        && p.y >= a.y.min(b.y)
        && p.y <= a.y.max(b.y)
}

/// Rubber band of a part drag that never drops a connection (R2 RefEDA project compile R20261103T1909: a wire whose
/// end followed a pin slid past a T-junction in its middle and the T's branch lost its net). The wire is stretched as
/// usual (`stretch_orthogonal`, or the plain any-angle move); if a pinned hot spot (junction, another wire's end, a
/// pin end) that lay INSIDE one of its segments is no longer on the stretched wire, that point becomes a fixed vertex
/// of the wire and the stretch is redone – the wire keeps passing through it (the moved end runs to it, or doubles
/// back over its old run when it moved along the segment).
pub fn stretch_keep_connections(
    orig: &[Point],
    moved: &[usize],
    d: Point,
    grid: tr_model::units::Coord,
    pinned: &BTreeSet<(i64, i64)>,
    orthogonal: bool,
) -> Vec<Point> {
    let base = |pts: &[Point], mv: &[usize]| -> Vec<Point> {
        if orthogonal {
            stretch_orthogonal(pts, mv, d, grid, pinned)
        } else {
            let mut p = pts.to_vec();
            for &k in mv {
                if k < p.len() {
                    p[k] = p[k] + d;
                }
            }
            p
        }
    };
    let out = base(orig, moved);
    if d == Point::ORIGIN || orig.len() < 2 {
        return out;
    }
    let keeps = |pts: &[Point], q: Point| pts.windows(2).any(|w| on_segment(q, w[0], w[1]));
    // segment index → interior pinned points lost by the plain stretch
    let mut lost: Vec<(usize, Point)> = Vec::new();
    for (k, w) in orig.windows(2).enumerate() {
        for &(x, y) in pinned {
            let q = Point::new(x, y);
            if q != w[0] && q != w[1] && on_segment(q, w[0], w[1]) && !keeps(&out, q) {
                lost.push((k, q));
            }
        }
    }
    if lost.is_empty() {
        return out;
    }
    let mut aug: Vec<Point> = Vec::with_capacity(orig.len() + lost.len());
    let mut map: Vec<usize> = Vec::with_capacity(orig.len());
    for (k, &v) in orig.iter().enumerate() {
        map.push(aug.len());
        aug.push(v);
        if k + 1 < orig.len() {
            let mut inside: Vec<Point> = lost
                .iter()
                .filter(|(s, _)| *s == k)
                .map(|(_, q)| *q)
                .collect();
            let dist = |q: &Point| (q.x - v.x).abs() + (q.y - v.y).abs();
            inside.sort_by_key(dist);
            inside.dedup();
            aug.extend(inside);
        }
    }
    let mv: Vec<usize> = moved.iter().filter_map(|&k| map.get(k).copied()).collect();
    let mut r = base(&aug, &mv);
    r.dedup();
    r
}

/// Hot spot of a sheet entry: on its sheet symbol's edge given by its side (0 left, 1 right, 2 top, 3 bottom),
/// `radius` (DistanceFromTop) below the top edge (left / right) or right of the left edge (top / bottom).
pub fn sheet_entry_point(sheet: &Sheet, e: &SchObject) -> Option<Point> {
    let sym = e.owner.and_then(|s| sheet.get(s))?;
    let c = sym.corner?;
    Some(match e.style {
        1 => Point::new(c.x, sym.location.y - e.radius),
        2 => Point::new(sym.location.x + e.radius, sym.location.y),
        3 => Point::new(sym.location.x + e.radius, c.y),
        _ => Point::new(sym.location.x, sym.location.y - e.radius),
    })
}

/// `e` (snapshot) slid by `delta` along its sheet symbol: left / right entries take the side the moved point is
/// nearer to and the DistanceFromTop of its y; top / bottom entries the side by y and the distance of its x – on the
/// 100 mil grid, never on a corner. `None` when the entry has no symbol.
pub fn slide_entry(sheet: &Sheet, e: &SchObject, delta: Point) -> Option<SchObject> {
    let sym = e.owner.and_then(|s| sheet.get(s))?;
    let c = sym.corner?;
    let p = sheet_entry_point(sheet, e)? + delta;
    let step = tr_model::units::mil(100.0);
    let (x0, x1) = (sym.location.x.min(c.x), sym.location.x.max(c.x));
    let (y0, y1) = (sym.location.y.min(c.y), sym.location.y.max(c.y));
    let snap = |v: Coord, len: Coord| -> Coord {
        let n = ((v as f64) / step as f64).round() as Coord * step;
        n.clamp(step.min(len / 2), (len - step).max(len / 2))
    };
    let mut o = e.clone();
    if e.style >= 2 {
        o.style = if p.y > (y0 + y1) / 2 { 2 } else { 3 };
        o.radius = snap(p.x - sym.location.x, x1 - x0);
    } else {
        o.style = if p.x > (x0 + x1) / 2 { 1 } else { 0 };
        o.radius = snap(sym.location.y - p.y, y1 - y0);
    }
    if o.style != e.style || o.radius != e.radius {
        o.touch();
    }
    Some(o)
}

/// Where Place › Sheet Entry puts an entry for the cursor `p`: (sheet symbol, side, distance along the side).
/// The symbol is the one whose rectangle – grown by 100 mil, so that the edge itself can be aimed at from outside –
/// holds `p` (the smallest one when several do); the side is the edge `p` is nearest to (0 left, 1 right, 2 top,
/// 3 bottom; with `all_sides` false only left / right are offered); the distance is on the 100 mil grid and never
/// on a corner – the same clamp [`slide_entry`] uses. `None` away from every sheet symbol.
pub fn entry_slot(sheet: &Sheet, p: Point, all_sides: bool) -> Option<(SchId, i32, Coord)> {
    let step = tr_model::units::mil(100.0);
    let mut best: Option<(i128, SchId, i32, Coord)> = None;
    for sym in sheet.of_kind(SchKind::SheetSymbol) {
        let Some(c) = sym.corner else { continue };
        let (x0, x1) = (sym.location.x.min(c.x), sym.location.x.max(c.x));
        let (y0, y1) = (sym.location.y.min(c.y), sym.location.y.max(c.y));
        if x1 == x0 || y1 == y0 {
            continue;
        }
        if p.x < x0 - step || p.x > x1 + step || p.y < y0 - step || p.y > y1 + step {
            continue;
        }
        let area = (x1 - x0) as i128 * (y1 - y0) as i128;
        if best.as_ref().is_some_and(|b| b.0 <= area) {
            continue;
        }
        // nearest edge; left / right win a tie (the sides every format has)
        let mut sides = vec![(0, (p.x - x0).abs()), (1, (p.x - x1).abs())];
        if all_sides {
            sides.push((2, (p.y - y1).abs()));
            sides.push((3, (p.y - y0).abs()));
        }
        let side = sides.iter().min_by_key(|s| s.1).map_or(0, |s| s.0);
        let snap = |v: Coord, len: Coord| -> Coord {
            let n = ((v as f64) / step as f64).round() as Coord * step;
            n.clamp(step.min(len / 2), (len - step).max(len / 2))
        };
        // distances are measured from the symbol's own location (its top-left corner in every reader)
        let dist = if side >= 2 {
            snap(p.x - sym.location.x, x1 - x0)
        } else {
            snap(sym.location.y - p.y, y1 - y0)
        };
        best = Some((area, sym.id, side, dist));
    }
    best.map(|b| (b.1, b.2, b.3))
}

/// The location of `o` is a place on the sheet. A wire is drawn from its points: its location is unused (the sheet origin)
/// unless the reader set it to one of them, and moving an unused one would write a stray location into the file. A location
/// at the origin counts as unused even when a point lies there too: the two cannot be told apart, and nothing reads it.
fn has_location(o: &SchObject) -> bool {
    !o.kind.is_drawn_by_points()
        || o.points.is_empty()
        || (o.location != Point::default() && o.points.contains(&o.location))
}

/// Does every place of `o` stay in the coordinate range when it goes by `d`?
fn fits(o: &SchObject, d: Point) -> bool {
    let places = o.points.iter().chain(&o.corner).chain([&o.location]);
    places
        .into_iter()
        .all(|p| p.x.checked_add(d.x).is_some() && p.y.checked_add(d.y).is_some())
}

/// Move `o` by `d`. An object that would leave the coordinate range stays as it is.
pub fn translate(o: &mut SchObject, d: Point) {
    if !fits(o, d) {
        return;
    }
    if has_location(o) {
        o.location = o.location + d;
    }
    if let Some(c) = o.corner {
        o.corner = Some(c + d);
    }
    for p in &mut o.points {
        *p = *p + d;
    }
    o.touch();
}

/// Rotate one object `turns` × 90° counter-clockwise about `center` (the geometry part of
/// `SheetEditor::rotate_quarters`, also used for the part on the cursor during Place › Part – UX baseline gap 17 slice 8).
/// A group with sheet symbols and their entries turns by [`turning::turn_objects`].
pub fn rotate_object_quarters(o: &mut SchObject, center: Point, turns: u8) {
    let r1 = |p: Point| Point::new(center.x - (p.y - center.y), center.y + (p.x - center.x));
    let r = |p: Point| (0..turns).fold(p, |q, _| r1(q));
    if has_location(o) {
        o.location = r(o.location);
    }
    if let (Some(c), SchKind::BusEntry | SchKind::Line) = (o.corner, o.kind) {
        // a bus entry and a line are segments: both ends turn, a sorted box would lose which way they slope
        o.corner = Some(r(c));
    } else if let Some(c) = o.corner {
        let c = r(c);
        // keep location = lower-left, corner = upper-right
        let (a, b) = (o.location, c);
        o.location = Point::new(a.x.min(b.x), a.y.min(b.y));
        o.corner = Some(Point::new(a.x.max(b.x), a.y.max(b.y)));
    }
    for p in &mut o.points {
        *p = r(*p);
    }
    // an ellipse without a second radius is a circle
    if matches!(o.kind, SchKind::Ellipse | SchKind::EllipticalArc)
        && !turns.is_multiple_of(2)
        && o.radius.min(o.radius2) > 0
    {
        std::mem::swap(&mut o.radius, &mut o.radius2);
    }
    if matches!(
        o.kind,
        SchKind::Component
            | SchKind::Pin
            | SchKind::PowerPort
            | SchKind::NetLabel
            | SchKind::Label
            | SchKind::Designator
            | SchKind::Parameter
    ) {
        o.orientation = (o.orientation + turns) % 4;
    }
    keep_readable(o);
    if matches!(
        o.kind,
        SchKind::Arc | SchKind::EllipticalArc | SchKind::Piechart
    ) {
        (o.start_angle, o.end_angle) =
            turned_arc(o.start_angle, o.end_angle, 90.0 * f64::from(turns));
    }
}

/// A designator or parameter string with Autoposition on (the default, see [`autotext::placed_by_hand`]) stays readable
/// when its part turns: 180° is drawn as 0° and 270° as 90°, the justification turned with it (j → 8 − j), so the string covers
/// the same box upright instead of standing on its head (RefEDA notes schematic__parameters.md "Autoposition (default
/// on): component parameter strings keep readable orientation when component rotated"; KB "why is my text upside
/// down": upright at the same anchor; QUEUE Q-364). A string with Autoposition off keeps the turned orientation.
pub fn keep_readable(o: &mut SchObject) {
    if matches!(o.kind, SchKind::Designator | SchKind::Parameter)
        && o.orientation >= 2
        && !autotext::placed_by_hand(o)
    {
        o.orientation -= 2;
        if o.justification <= 8 {
            o.justification = 8 - o.justification;
        }
    }
}

/// Mirror one object about the vertical (`horizontal = true`, key X) or horizontal line through `center` (the geometry
/// part of `SheetEditor::mirror`, also used for the part on the cursor during Place › Part).
pub fn mirror_object(o: &mut SchObject, center: Point, horizontal: bool) {
    let f = |p: Point| {
        if horizontal {
            Point::new(2 * center.x - p.x, p.y)
        } else {
            Point::new(p.x, 2 * center.y - p.y)
        }
    };
    if has_location(o) {
        o.location = f(o.location);
    }
    if let (Some(c), SchKind::BusEntry | SchKind::Line) = (o.corner, o.kind) {
        o.corner = Some(f(c));
    } else if let Some(c) = o.corner {
        let c = f(c);
        let (a, b) = (o.location, c);
        o.location = Point::new(a.x.min(b.x), a.y.min(b.y));
        o.corner = Some(Point::new(a.x.max(b.x), a.y.max(b.y)));
    }
    for p in &mut o.points {
        *p = f(*p);
    }
    match o.kind {
        SchKind::Component => {
            o.mirrored = !o.mirrored;
            if !horizontal {
                o.orientation = (o.orientation + 2) % 4;
            }
        }
        // QUEUE Q-171: a Parameter Set / Differential Pair directive is a flag like a power port – X turns a
        // flag pointing left / right round, Y one pointing up / down (OUR rule: the documentation names X / Y for
        // directives without a picture of the result)
        SchKind::Pin | SchKind::PowerPort | SchKind::ParameterSet => {
            let flip = if horizontal {
                o.orientation.is_multiple_of(2)
            } else {
                o.orientation % 2 == 1
            };
            if flip {
                o.orientation = (o.orientation + 2) % 4;
            }
        }
        SchKind::Arc | SchKind::EllipticalArc | SchKind::Piechart => {
            let (start, end) = mirrored_arc(o.start_angle, o.end_angle);
            // a mirror in Y is the one in X turned by half a turn
            let turn = if horizontal { 0.0 } else { 180.0 };
            (o.start_angle, o.end_angle) = turned_arc(start, end, turn);
        }
        _ => {}
    }
}

/// Electrical hot spots of a sheet – the points an electrical object being placed snaps to when the electrical grid is
/// on (QUEUE Q-016, P-schematic-0036): pin ends of the shown part of every component, wire / bus vertices, net
/// labels, power ports, ports, junctions and sheet entries. Points along a wire segment are not hot spots here
/// (UNVERIFIED whether the reference tool also snaps to the middle of a segment).
pub fn electrical_hotspots(sheet: &Sheet) -> Vec<Point> {
    let mut v = Vec::new();
    for o in sheet.objects.iter().filter(|o| !o.deleted) {
        if o.kind == SchKind::Pin && !sheet.child_visible(o) {
            continue;
        }
        v.extend(SheetEditor::hot_spots(sheet, o));
    }
    v.sort_by_key(|p| (p.x, p.y));
    v.dedup();
    v
}

/// Electrical hot spots of objects about to be pasted (`clip`, clipboard form: owners are clip indices) – QUEUE Q-033,
/// the paste handle snaps like a part being placed. Only the clip's own objects give hot spots.
pub fn clip_hotspots(clip: &[SchObject]) -> Vec<Point> {
    let objects = clip
        .iter()
        .enumerate()
        .map(|(k, o)| {
            let mut n = o.clone();
            n.id = SchId(k as u32);
            n.deleted = false;
            n
        })
        .collect();
    let tmp = Sheet {
        file_name: String::new(),
        width: 0,
        height: 0,
        fonts: Vec::new(),
        snap_grid: 0,
        visible_grid: 0,
        area_color: 0,
        border: false,
        objects,
        header: tr_model::sch::Props::default(),
        raw_header: None,
        additional: Vec::new(),
    };
    electrical_hotspots(&tmp)
}

/// Electrical grid snap: the cursor position that puts one of the `moving` hot spots (offsets from the cursor – `[0,0]`
/// for a wire end, net label or port; the pin ends of a part on the cursor) onto a fixed hot spot `spots` within
/// `range` of where that moving hot spot is now (`raw` = the unsnapped pointer). The nearest pair wins; `None` when no
/// hot spot is in range (the snap grid applies). Returns `(cursor, hot spot)`.
pub fn hotspot_snap(
    spots: &[Point],
    raw: Point,
    moving: &[Point],
    range: Coord,
) -> Option<(Point, Point)> {
    if range <= 0 {
        return None;
    }
    let r2 = range as f64 * range as f64;
    let mut best: Option<(f64, Point, Point)> = None;
    for m in moving {
        let at = Point::new(raw.x + m.x, raw.y + m.y);
        for h in spots {
            let (dx, dy) = ((h.x - at.x) as f64, (h.y - at.y) as f64);
            let d2 = dx * dx + dy * dy;
            if d2 <= r2 && best.is_none_or(|b| d2 < b.0) {
                best = Some((d2, Point::new(h.x - m.x, h.y - m.y), *h));
            }
        }
    }
    best.map(|(_, c, h)| (c, h))
}
