//! Editing placed polygon pours on the board canvas (QUEUE Q-043, spec §3.2 / §4.2): the handles of the one selected
//! pour, what a press on them starts, and how an edited outline becomes ONE undo step together with its repour.
//!
//! The geometry of every drag lives in [`crate::outline_edit`] (no egui there); this module is the glue between it,
//! the board editor and the pour engine, plus the painting of the handles.
use crate::outline_edit::{self, Handle, OutlineDrag};
use crate::region_segments::{loses_arcs, region_shape};
use tr_model::{Board, Contour, Point, PolygonId, Rect};

/// Half the side of a handle square on the screen (px).
pub const HANDLE_PX: f32 = 3.5;
/// How near (px) the pointer must be to grab a handle or an edge.
pub const GRAB_PX: f32 = 6.0;

/// Whose outline the handles belong to: the one selected pour, or the board itself (Design › Board Shape › Edit
/// Board Shape, spec §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Pour(PolygonId),
    Board,
    /// The ONE selected free region – solid copper, polygon pour cutout or board cutout (Q-053 spec §4.1): its outer
    /// ring is edited with the same handles.
    Region(tr_model::RegionId),
}

impl Target {
    pub fn outline<'a>(&self, b: &'a Board) -> Option<&'a Contour> {
        match self {
            Target::Pour(id) => b.polygon(*id).map(|p| &p.outline),
            Target::Board => Some(b.outline()),
            Target::Region(id) => b.region(*id).map(|r| &r.shape.outer),
        }
    }
    /// Put the outline into a running edit (no repour).
    pub fn set(&self, b: &mut tr_model::BoardBuilder, c: Contour) {
        match self {
            Target::Pour(id) => {
                if let Some(p) = b.polygon_mut(*id) {
                    p.outline = c;
                }
            }
            Target::Board => {
                b.outline(c);
            }
            Target::Region(id) => {
                if let Some(r) = b.region_mut(*id) {
                    // region records store the outer ring clockwise
                    r.shape.outer = c.cw();
                }
            }
        }
    }
    /// Undo labels: (reshape, add a corner, delete a corner).
    pub fn labels(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            Target::Pour(_) => (
                "Edit Polygon Outline",
                "Add Polygon Vertex",
                "Delete Polygon Vertex",
            ),
            Target::Board => (
                "Edit Board Shape",
                "Add Board Shape Vertex",
                "Delete Board Shape Vertex",
            ),
            Target::Region(_) => (
                "Edit Region Outline",
                "Add Region Vertex",
                "Delete Region Vertex",
            ),
        }
    }
    pub fn locked(&self, b: &Board) -> bool {
        match self {
            Target::Pour(id) => b.polygon(*id).is_some_and(|p| p.flags.locked),
            Target::Board => false,
            Target::Region(id) => b.region(*id).is_some_and(|r| r.flags.locked),
        }
    }
}

/// A handle of an outline held by the mouse (kept in egui memory while the button is down).
#[derive(Debug, Clone, PartialEq)]
pub struct HandleDrag {
    pub target: Target,
    pub drag: OutlineDrag,
    /// Undo depth at the press: the live preview is rolled back to it before every new position.
    pub depth: usize,
    /// The pointer is where no valid outline exists (it would cross itself); the last valid one is shown.
    pub refused: bool,
    /// The pointer left the press point far enough to count as a drag (a plain click on a corner selects it).
    pub moved: bool,
}

/// The corner of an outline picked by a click – Delete removes it (the keyboard path of "hold + Delete").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickedVertex {
    pub target: Target,
    pub index: usize,
}

/// Bounding box of an outline (arcs flattened).
pub fn outline_box(c: &Contour) -> Rect {
    let mut bb = Rect::EMPTY;
    for p in c.flatten(tr_model::units::mm(0.05)) {
        bb.include(p);
    }
    bb
}

/// The pours to pour again after the pours `changed` changed inside `area` (old and new outline boxes): the changed
/// ones and, on the same layer, every pour that is poured LATER (pour order) and reaches into the area – it pours
/// around the changed copper – and then the pours after those, and so on. In pour order.
pub fn repour_set(board: &Board, changed: &[PolygonId], area: Rect) -> Vec<PolygonId> {
    let order = tr_geom::model::pour_order(board);
    let mut out: Vec<PolygonId> = Vec::new();
    // per layer: the area whose copper may have changed so far
    let mut dirty: Vec<(tr_model::Layer, Rect)> = Vec::new();
    for id in order {
        let Some(p) = board.polygon(id) else { continue };
        let bb = outline_box(&p.outline);
        if changed.contains(&id) {
            let a = if area.is_empty() { bb } else { area.union(bb) };
            match dirty.iter_mut().find(|(l, _)| *l == p.layer) {
                Some((_, r)) => *r = r.union(a),
                None => dirty.push((p.layer, a)),
            }
            out.push(id);
        } else if let Some((_, r)) = dirty.iter_mut().find(|(l, _)| *l == p.layer) {
            if r.intersects(&bb) {
                *r = r.union(bb);
                out.push(id);
            }
        }
    }
    out
}

/// Pour `ids` again inside a running edit (`b`) – the fills go into the builder. Returns how many were poured.
pub fn repour_in(b: &mut tr_model::BoardBuilder, ids: &[PolygonId]) -> usize {
    if ids.is_empty() {
        return 0;
    }
    let (poured, n) = crate::repour(b.board(), Some(ids));
    drop_pour_tracks(b, ids);
    for id in ids {
        let fill = poured.polygon(*id).and_then(|p| p.fill.clone());
        if let Some(p) = b.polygon_mut(*id) {
            p.fill = fill;
        }
    }
    n
}

/// Q-121: the tracks a hatched / outline-only pour of the file holds as its copper (`Track::pour`) go when the pour
/// is poured again – its new copper replaces them (a shelved pour, or one that cannot be computed, is not poured and
/// keeps them).
pub(crate) fn drop_pour_tracks(b: &mut tr_model::BoardBuilder, ids: &[PolygonId]) {
    let poured =
        |p: PolygonId| ids.contains(&p) && b.board().polygon(p).is_some_and(|p| !p.shelved);
    let mut gone: Vec<(tr_model::TrackId, PolygonId)> = b
        .board()
        .tracks()
        .iter()
        .filter_map(|t| t.pour.filter(|p| poured(*p)).map(|p| (t.id, p)))
        .collect();
    if !gone.is_empty() {
        let left = crate::pour_left::left_pours(b.board());
        gone.retain(|(_, p)| !left.contains_key(p));
    }
    for (t, _) in gone {
        b.remove(t);
    }
}

/// Put the pours `ids` behind all others in the pour order of `b`, each group keeping its own order. The pour index
/// decides only between pours that are poured together: the copper of a pour that stays as it is is an obstacle also
/// when its index is higher (measured with Repour Selected and Repour Modified, Q-438).
pub(crate) fn pour_after_the_others(b: &mut tr_model::BoardBuilder, ids: &[PolygonId]) {
    let order = tr_geom::model::pour_order(b.board());
    let (again, others): (Vec<PolygonId>, Vec<PolygonId>) =
        order.into_iter().partition(|id| ids.contains(id));
    if again.is_empty() || others.is_empty() {
        return;
    }
    for (n, id) in others.into_iter().chain(again).enumerate() {
        if let Some(p) = b.polygon_mut(id) {
            p.settings.priority = n as u32;
        }
    }
}

/// Where the copper of the pours `ids` can be: layer and outline box of each.
fn pour_places(board: &Board, ids: &[PolygonId]) -> Vec<(tr_model::Layer, Rect)> {
    ids.iter()
        .filter_map(|id| board.polygon(*id))
        .map(|x| (x.layer, outline_box(&x.outline)))
        .collect()
}

/// The pours to pour again after an edit of the pours `ids` that stood at `before` ([`pour_places`]): the pours
/// that poured around the old copper, the edited ones and what pours around them now. In pour order.
fn repour_around(
    board: &Board,
    ids: &[PolygonId],
    before: &[(tr_model::Layer, Rect)],
) -> Vec<PolygonId> {
    let mut set: Vec<PolygonId> = Vec::new();
    for (layer, area) in before {
        for q in board.polygons().iter() {
            if q.layer == *layer
                && !ids.contains(&q.id)
                && !set.contains(&q.id)
                && outline_box(&q.outline).intersects(area)
            {
                set.push(q.id);
            }
        }
    }
    set.extend(ids.iter().copied());
    let area = before.iter().fold(Rect::EMPTY, |a, (_, r)| a.union(*r));
    repour_set(board, &set, area)
}

/// Move the board objects `ids` by `d` as ONE undo step "Move", with what the window does after the drop of moved
/// polygon pours inside that step: with `auto_repour` they and the pours around their old and new place are poured
/// again, without it they are listed as modified. Returns the pours whose copper the repour changed.
pub fn move_objects(
    lb: &mut crate::project::LoadedBoard,
    auto_repour: bool,
    ids: &[tr_model::ObjectId],
    d: Point,
) -> Vec<PolygonId> {
    let pours: Vec<PolygonId> = ids
        .iter()
        .filter(|i| lb.board().kind_of(**i) == Some(tr_model::ObjKind::Polygon))
        .map(|i| PolygonId(i.0))
        .collect();
    let before = pour_places(lb.board(), &pours);
    let depth = lb.ed.undo_depth();
    lb.ed.move_by(ids, d, "Move");
    if pours.is_empty() || lb.ed.undo_depth() <= depth {
        return Vec::new();
    }
    if !auto_repour {
        lb.modified_pours.extend(pours);
        return Vec::new();
    }
    let mut set = repour_around(lb.board(), &pours, &before);
    let fill = |b: &Board, id: PolygonId| b.polygon(id).and_then(|p| p.fill.clone());
    let was: Vec<_> = set.iter().map(|id| fill(lb.board(), *id)).collect();
    lb.ed.amend_last(|b| repour_in(b, &set));
    crate::pour_left::poured(lb, &set);
    let mut was = was.into_iter();
    set.retain(|id| was.next() != Some(fill(lb.board(), *id)));
    set
}

/// Apply a change `f` of the pours `ids` (net, layer, settings, outline, order, shelving …) as ONE undo step
/// `label`. With `auto_repour` the step also holds the repour of the pours that poured around the old copper, of
/// the changed pours and of what pours around them now; without it the copper stays and the pours are listed as
/// modified (Tools › Polygon Pours › Repour Modified). A pour with Auto Naming gets the name of its new net / layer.
/// The polygon pours among the objects `new` a paste just added (QUEUE Q-023), poured again at their new place when
/// `auto_repour` is on (with the pours later in the pour order that they reach); returns the pasted pours.
pub(crate) fn repour_pasted(
    b: &mut tr_model::BoardBuilder,
    new: &[tr_model::ObjectId],
    auto_repour: bool,
) -> Vec<PolygonId> {
    let ids: Vec<PolygonId> = new
        .iter()
        .filter(|o| b.board().kind_of(**o) == Some(tr_model::ObjKind::Polygon))
        .map(|o| PolygonId(o.0))
        .collect();
    if auto_repour && !ids.is_empty() {
        let set = repour_set(b.board(), &ids, Rect::EMPTY);
        repour_in(b, &set);
    }
    ids
}

pub(crate) fn apply(
    lb: &mut crate::project::LoadedBoard,
    auto_repour: bool,
    label: &str,
    ids: &[PolygonId],
    f: impl FnOnce(&mut tr_model::BoardBuilder),
) {
    // where the pours' copper could be before the edit (outline moved, layer changed)
    let before = pour_places(lb.board(), ids);
    lb.ed.edit_with(label, |b| {
        f(b);
        for id in ids {
            auto_rename(b, *id);
        }
        if auto_repour {
            let all = repour_around(b.board(), ids, &before);
            repour_in(b, &all);
        }
    });
    if auto_repour {
        crate::pour_left::poured(lb, ids);
    } else {
        lb.modified_pours.extend(ids.iter().copied());
    }
}

/// The automatic name of a pour: `<net>_L<layer no>_P<index>` (the scheme of a new pour, `crate::new_polygon_name`).
/// A pour with Auto Naming whose name does not start with the prefix of its net and layer is renamed.
pub fn auto_rename(b: &mut tr_model::BoardBuilder, id: PolygonId) {
    let Some(p) = b.board().polygon(id) else {
        return;
    };
    if !p.auto_name {
        return;
    }
    let fresh = crate::new_polygon_name(b.board(), p.layer, p.net);
    // "<net>_L<nn>_P" – the part before the running number
    let prefix = &fresh[..fresh.len() - 3];
    let keeps = p
        .name
        .strip_prefix(prefix)
        .is_some_and(|n| n.len() == 3 && n.bytes().all(|c| c.is_ascii_digit()));
    if !keeps {
        if let Some(x) = b.polygon_mut(id) {
            x.name = fresh;
        }
    }
}

/// Store a pour's new outline as ONE undo step `label`. With `auto_repour` the pour and the pours that pour around
/// it ([`repour_set`]) are poured again in the same step and returned; without it the old copper stays until the
/// user repours (the caller marks the pour modified).
pub fn commit_outline(
    ed: &mut tr_edit::BoardEditor,
    id: PolygonId,
    outline: Contour,
    auto_repour: bool,
    label: &str,
) -> Vec<PolygonId> {
    let Some(old) = ed.board.polygon(id).map(|p| outline_box(&p.outline)) else {
        return Vec::new();
    };
    let outline = outline_edit::on_file_grid(&outline);
    let area = old.union(outline_box(&outline));
    ed.edit_with(label, |b| {
        if let Some(p) = b.polygon_mut(id) {
            p.outline = outline;
        }
        if !auto_repour {
            return Vec::new();
        }
        let set = repour_set(b.board(), &[id], area);
        repour_in(b, &set);
        set
    })
}

/// Is `p` inside the closed outline `c` (arcs flattened to 0.02 mm)?
pub fn inside(c: &Contour, p: Point) -> bool {
    let pts = c.flatten(tr_model::units::mm(0.02));
    let n = pts.len();
    let mut odd = false;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            if (p.x as f64) < x {
                odd = !odd;
            }
        }
    }
    odd
}

/// How far inside a board edge a pour must stay on BOTH shapes to be left alone when the board shape changes (more
/// than any usual board-outline clearance).
pub const EDGE_MARGIN_MM: f64 = 2.0;

/// The pours a change of the board shape from `old` to `new` can touch: every pour with an outline corner outside
/// either shape or nearer than [`EDGE_MARGIN_MM`] to an edge of either – their copper is cut by the board edge
/// clearance, so they are poured again (or listed as modified).
pub fn pours_at_edge(board: &Board, old: &Contour, new: &Contour) -> Vec<PolygonId> {
    let margin = tr_model::units::mm(EDGE_MARGIN_MM) as f64;
    let safe = |c: &Contour, p: Point| {
        inside(c, p) && c.nearest_edge(p).is_none_or(|(_, _, d)| d >= margin)
    };
    board
        .polygons()
        .iter()
        .filter(|g| {
            g.outline
                .flatten(tr_model::units::mm(0.05))
                .into_iter()
                .any(|p| !safe(old, p) || !safe(new, p))
        })
        .map(|g| g.id)
        .collect()
}

/// Store a new board shape as ONE undo step `label` (Redefine / Edit Board Shape). With `auto_repour` the pours the
/// edge can touch ([`pours_at_edge`]) and the pours that pour around them are poured again in the same step.
/// Returns those pours (to be listed as modified when nothing was poured).
pub fn commit_board_shape(
    ed: &mut tr_edit::BoardEditor,
    outline: Contour,
    auto_repour: bool,
    label: &str,
) -> Vec<PolygonId> {
    commit_board_shape_removing(ed, outline, auto_repour, label, &[])
}

/// The board cutouts (either home, [`Board::board_cutouts`]) that are not wholly inside the board shape `shape`: a
/// corner of the cutout is outside it, or a corner of the shape is inside the cutout (QUEUE Q-099, Q-043 spec §5).
pub fn cutouts_outside(board: &Board, shape: &Contour) -> Vec<tr_model::ObjectId> {
    let tol = tr_model::units::mm(0.02);
    let corners = shape.flatten(tol);
    board
        .board_cutouts()
        .filter(|(_, c)| {
            c.flatten(tol).into_iter().any(|p| !inside(shape, p))
                || corners.iter().any(|p| inside(c, *p))
        })
        .map(|(id, _)| id)
        .collect()
}

/// [`commit_board_shape`] that also removes the objects `remove` (the board cutouts left outside the new shape,
/// when the user chose Remove) in the SAME undo step.
pub fn commit_board_shape_removing(
    ed: &mut tr_edit::BoardEditor,
    outline: Contour,
    auto_repour: bool,
    label: &str,
    remove: &[tr_model::ObjectId],
) -> Vec<PolygonId> {
    let outline = outline_edit::on_file_grid(&outline);
    let touched = pours_at_edge(&ed.board, ed.board.outline(), &outline);
    ed.edit_with(label, |b| {
        for id in remove {
            b.remove(*id);
        }
        b.outline(outline);
        if auto_repour {
            let set = repour_set(b.board(), &touched, Rect::EMPTY);
            repour_in(b, &set);
        }
    });
    touched
}

/// [`commit_outline`] / [`commit_board_shape`] by target; the pours the caller lists as modified when `auto_repour`
/// is off.
pub fn commit(
    ed: &mut tr_edit::BoardEditor,
    target: Target,
    outline: Contour,
    auto_repour: bool,
    label: &str,
) -> Vec<PolygonId> {
    match target {
        Target::Pour(id) => {
            commit_outline(ed, id, outline, auto_repour, label);
            vec![id]
        }
        Target::Board => commit_board_shape(ed, outline, auto_repour, label),
        Target::Region(id) => {
            // the pours around a cutout follow through the cutout watch ([`watch_cutouts`])
            ed.edit_with(label, |b| {
                if let Some(r) = b.region_mut(id) {
                    r.shape = region_shape(&outline, &r.shape.holes).0;
                }
            });
            Vec::new()
        }
    }
}

/// [`commit`] on a loaded board: the pours that wait for a repour are listed as modified. Returns the Messages line
/// when the step turned arc edges into segments (Q-520).
pub fn commit_edit(
    lb: &mut crate::project::LoadedBoard,
    target: Target,
    outline: Contour,
    auto_repour: bool,
    label: &str,
) -> Option<String> {
    let segments = match target {
        Target::Region(id) => lb
            .board()
            .region(id)
            .is_some_and(|r| loses_arcs(&r.shape.holes)),
        _ => false,
    };
    let touched = commit(&mut lb.ed, target, outline, auto_repour, label);
    if !auto_repour {
        lb.modified_pours.extend(touched);
    }
    segments.then(|| crate::region_segments::note(label))
}

// ------------------------------------------------------------------------------------------- cutouts (Q-053)

/// The outer ring a region stores for the outline `c`: arc edges are kept (stored shape-based, Q-109); every corner
/// and arc centre on the file's 1e-4 mil grid; clockwise (every corpus region record).
pub fn region_ring(c: &Contour) -> Contour {
    outline_edit::on_file_grid(c).normalised().cw()
}

/// The outline-handle target of a selected object when it is a free region (no component, no pad shape).
pub fn region_target(b: &Board, id: tr_model::ObjectId) -> Option<Target> {
    let r = b.region(tr_model::RegionId(id.0))?;
    (b.kind_of(id) == Some(tr_model::ObjKind::Region) && r.component.is_none() && r.pad.is_none())
        .then_some(Target::Region(r.id))
}

/// Properties › Kind of a free region (Q-053 spec §4.1): Board Cutout puts the region on Multi-Layer and drops its
/// net; leaving Board Cutout puts it on `copper` (the current copper layer; top when there is none); Polygon Cutout
/// drops the net too – only solid copper carries one – and stays on copper (R-Q-126: a cutout on a mechanical or
/// overlay layer cuts no pour, so a region off copper moves to `copper` too).
pub fn set_region_kind(
    r: &mut tr_model::Region,
    kind: tr_model::RegionKind,
    copper: Option<tr_model::Layer>,
) {
    use tr_model::{Layer, RegionKind};
    if r.kind == kind {
        return;
    }
    match kind {
        RegionKind::BoardCutout => {
            r.layer = Layer::MultiLayer;
            r.net = None;
        }
        RegionKind::PolygonCutout | RegionKind::Copper | RegionKind::Cavity | RegionKind::Named => {
            let off_copper = kind == RegionKind::PolygonCutout && !r.layer.is_copper();
            if r.layer == Layer::MultiLayer || off_copper {
                r.layer = copper.filter(|l| l.is_copper()).unwrap_or(Layer::Copper(0));
            }
            if kind != RegionKind::Copper {
                r.net = None;
            }
        }
    }
    if kind != RegionKind::Cavity {
        // Q-126: only a cavity has a depth (a height left behind would reach the file of another kind)
        r.cavity_height = 0;
    }
    r.kind = kind;
}

/// What the cutout watch remembers of one cutout region: enough to see that it changed and where.
#[derive(Debug, Clone, PartialEq)]
pub struct CutoutSeen {
    pub id: tr_model::RegionId,
    pub kind: tr_model::RegionKind,
    pub layer: tr_model::Layer,
    pub shape: tr_model::Shape,
}

/// The cutouts of a board as the watch last saw them, and the editor's edit count then.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CutoutWatch {
    seen: Vec<CutoutSeen>,
    edits: u64,
    primed: bool,
}

/// The kinds the watch follows: the cutouts, and a named region, which a pour keeps its clearance from.
fn shapes_pours(kind: tr_model::RegionKind) -> bool {
    use tr_model::RegionKind as K;
    matches!(kind, K::PolygonCutout | K::BoardCutout | K::Named)
}

fn cutouts_now(b: &Board) -> Vec<CutoutSeen> {
    b.regions()
        .iter()
        .filter(|r| shapes_pours(r.kind))
        .map(|r| CutoutSeen {
            id: r.id,
            kind: r.kind,
            layer: r.layer,
            shape: r.shape.clone(),
        })
        .collect()
}

/// The poured pours a change of cutouts from `old` to `new` reaches: a polygon pour cutout cuts the pours of its
/// own layer, a board cutout the pours of every layer (it keeps the board-edge clearance, so the reach is wider by
/// [`EDGE_MARGIN_MM`]), a named region those of its layer with the same margin. Returns them with the area that changed.
pub fn pours_at_cutouts(
    board: &Board,
    old: &[CutoutSeen],
    new: &[CutoutSeen],
) -> (Vec<PolygonId>, Rect) {
    let mut changed: Vec<&CutoutSeen> = Vec::new();
    for o in old {
        if !new.contains(o) {
            changed.push(o);
        }
    }
    for n in new {
        if !old.contains(n) {
            changed.push(n);
        }
    }
    let margin = tr_model::units::mm(EDGE_MARGIN_MM);
    let mut area = Rect::EMPTY;
    let mut ids: Vec<PolygonId> = Vec::new();
    for c in &changed {
        let board_cut = c.kind == tr_model::RegionKind::BoardCutout;
        let close = c.kind == tr_model::RegionKind::PolygonCutout;
        let bb = outline_box(&c.shape.outer).inflate(if close { 0 } else { margin });
        area = area.union(bb);
        for p in board.polygons().iter() {
            if p.shelved || p.fill.is_none() || ids.contains(&p.id) {
                continue;
            }
            if (board_cut || p.layer == c.layer) && outline_box(&p.outline).intersects(&bb) {
                ids.push(p.id);
            }
        }
    }
    (ids, area)
}

/// A command that changed cutout regions and handled the pours itself tells the watch: what is there now is seen.
pub fn note_cutouts(lb: &mut crate::project::LoadedBoard) {
    lb.cutout_watch = CutoutWatch {
        seen: cutouts_now(lb.board()),
        edits: lb.ed.edit_count(),
        primed: true,
    };
}

/// The cutout watch, once per frame after the edits of a board (Q-053 spec §4.1): when an EDIT (not an undo / redo)
/// added, removed, moved, reshaped or re-kinded a cutout region, the pours it reaches are poured again inside that
/// same undo step (Repour Polygons After Modification on) or listed as modified (off). Whatever made the change –
/// the cutout tools, Delete, a drag, the arrow keys, paste, Properties – needs no code of its own. `busy` (a mouse
/// gesture is running) postpones the look until the gesture is over.
pub fn watch_cutouts(lb: &mut crate::project::LoadedBoard, auto_repour: bool, busy: bool) {
    if busy || lb.ed.dragging() {
        return;
    }
    let edits = lb.ed.edit_count();
    if lb.cutout_watch.primed
        && lb.cutout_watch.edits == edits
        && lb.cutout_watch.seen.len()
            == lb
                .board()
                .regions()
                .iter()
                .filter(|r| shapes_pours(r.kind))
                .count()
        && lb.cutout_watch.seen.iter().all(|s| {
            lb.board()
                .region(s.id)
                .is_some_and(|r| r.kind == s.kind && r.layer == s.layer && r.shape == s.shape)
        })
    {
        return;
    }
    let now = cutouts_now(lb.board());
    let was = std::mem::take(&mut lb.cutout_watch.seen);
    let act = lb.cutout_watch.primed && lb.cutout_watch.edits != edits && was != now;
    if act {
        let (ids, area) = pours_at_cutouts(lb.board(), &was, &now);
        if !ids.is_empty() {
            if auto_repour {
                let set = repour_set(lb.board(), &ids, area);
                lb.ed.amend_last(|b| repour_in(b, &set));
            } else {
                lb.modified_pours.extend(ids);
            }
        }
    }
    lb.cutout_watch = CutoutWatch {
        seen: now,
        edits: lb.ed.edit_count(),
        primed: true,
    };
}

/// Objects left outside a board shape (spec §5, KB-0142): components, free pads, vias, tracks, arcs, fills, texts
/// and pours with a reference point outside `shape`. They are never moved or deleted – the caller reports them.
pub fn objects_outside(board: &Board, shape: &Contour) -> Vec<tr_model::ObjectId> {
    let out = |p: Point| !inside(shape, p);
    let mut v: Vec<tr_model::ObjectId> = Vec::new();
    v.extend(
        board
            .components()
            .iter()
            .filter(|c| out(c.position))
            .map(|c| tr_model::ObjectId::from(c.id)),
    );
    v.extend(
        board
            .pads()
            .iter()
            .filter(|p| p.component.is_none() && out(p.position))
            .map(|p| tr_model::ObjectId::from(p.id)),
    );
    v.extend(
        board
            .vias()
            .iter()
            .filter(|x| out(x.position))
            .map(|x| tr_model::ObjectId::from(x.id)),
    );
    v.extend(
        board
            .tracks()
            .iter()
            .filter(|t| {
                t.component.is_none() && !t.flags.polygon_fill && (out(t.start) || out(t.end))
            })
            .map(|t| tr_model::ObjectId::from(t.id)),
    );
    v.extend(
        board
            .polygons()
            .iter()
            .filter(|g| g.outline.vertices.iter().any(|q| out(q.p)))
            .map(|g| tr_model::ObjectId::from(g.id)),
    );
    v
}

/// The sentence for Messages after the board shape changed: how many objects now lie outside it (none = `None`).
pub fn outside_message(board: &Board) -> Option<String> {
    let n = objects_outside(board, board.outline()).len();
    (n > 0).then(|| {
        format!(
            "Board shape: {n} object(s) are outside the board shape – they were not moved or deleted (Edit › Select › Outside Board Shape selects them)"
        )
    })
}

/// What a press at `at` (world) grabs on `outline`: a corner, an edge handle or the edge itself within `tol`.
pub fn grab(outline: &Contour, at: Point, tol: f64) -> Option<Handle> {
    outline_edit::hit(outline, at, tol)
}

/// Paint the handles of a selected outline: solid squares on the corners (the picked one blue), hollow squares in
/// the edge middles. Returns the handle under `hover` (for the cursor shape).
pub fn paint_handles(
    painter: &egui::Painter,
    view: &tr_render::View,
    outline: &Contour,
    picked: Option<usize>,
    hover: Option<egui::Pos2>,
) -> Option<Handle> {
    let dark = egui::Color32::from_rgb(40, 40, 40);
    let mut under = None;
    for (h, q) in outline_edit::handles(outline) {
        let c = view.to_screen(q);
        let r = egui::Rect::from_center_size(c, egui::vec2(2.0 * HANDLE_PX, 2.0 * HANDLE_PX));
        match h {
            Handle::Vertex(i) => {
                let fill = if picked == Some(i) {
                    egui::Color32::from_rgb(60, 130, 255)
                } else {
                    egui::Color32::WHITE
                };
                painter.rect_filled(r, 0.0, fill);
                painter.rect_stroke(
                    r,
                    0.0,
                    egui::Stroke::new(1.0, dark),
                    egui::StrokeKind::Middle,
                );
            }
            _ => {
                painter.rect_filled(r, 0.0, egui::Color32::from_black_alpha(90));
                painter.rect_stroke(
                    r,
                    0.0,
                    egui::Stroke::new(1.0, egui::Color32::WHITE),
                    egui::StrokeKind::Middle,
                );
            }
        }
        if under.is_none() && hover.is_some_and(|p| p.distance(c) <= GRAB_PX) {
            under = Some(h);
        }
    }
    under
}

/// Paint an outline as a polyline (arcs flattened) – the live shape while a handle is dragged.
pub fn paint_outline(
    painter: &egui::Painter,
    view: &tr_render::View,
    outline: &Contour,
    stroke: egui::Stroke,
) {
    let mut pts: Vec<egui::Pos2> = outline
        .flatten(tr_model::units::mm(0.02))
        .into_iter()
        .map(|p| view.to_screen(p))
        .collect();
    if let Some(f) = pts.first().copied() {
        pts.push(f);
    }
    painter.add(egui::Shape::line(pts, stroke));
}

// ───────────────────────────── Properties of polygon pours (spec §4.1) ─────────────────────────────

/// Copper area of a pour's fill in mm² (0 when not poured).
pub fn fill_area_mm2(p: &tr_model::Polygon) -> f64 {
    let u = tr_model::units::UNITS_PER_MM as f64;
    p.fill
        .iter()
        .flatten()
        .map(|s| {
            s.outer.signed_area().abs() - s.holes.iter().map(|h| h.signed_area().abs()).sum::<f64>()
        })
        .sum::<f64>()
        / (u * u)
}

/// The pours of copper layer `layer` in pour order: the first is poured first and wins every overlap with the
/// pours after it.
pub fn layer_order(board: &Board, layer: tr_model::Layer) -> Vec<PolygonId> {
    tr_geom::model::pour_order(board)
        .into_iter()
        .filter(|id| board.polygon(*id).is_some_and(|p| p.layer == layer))
        .collect()
}

/// The priorities that make `ids` the first (`front`: they win every overlap – poured first) or the last pours of
/// their layers, every other pour keeping its relative order. Only pours whose priority changes are returned.
pub fn reorder(board: &Board, ids: &[PolygonId], front: bool) -> Vec<(PolygonId, u32)> {
    let mut out = Vec::new();
    let mut layers: Vec<tr_model::Layer> = ids
        .iter()
        .filter_map(|id| board.polygon(*id).map(|p| p.layer))
        .collect();
    layers.sort();
    layers.dedup();
    for layer in layers {
        let order = layer_order(board, layer);
        let (mine, rest): (Vec<PolygonId>, Vec<PolygonId>) =
            order.iter().partition(|id| ids.contains(id));
        let new: Vec<PolygonId> = if front {
            mine.into_iter().chain(rest).collect()
        } else {
            rest.into_iter().chain(mine).collect()
        };
        for (k, id) in new.into_iter().enumerate() {
            if board.polygon(id).map(|p| p.settings.priority) != Some(k as u32) {
                out.push((id, k as u32));
            }
        }
    }
    out
}

/// QUEUE Q-097: the priorities that put pour `id` directly before (`front`: it wins over `target` and over every pour
/// `target` wins over) or directly after `target` in the pour order of their layer, the other pours keeping their
/// relative order. Only pours whose priority changes are returned. `Err` = why it cannot be done.
pub fn reorder_relative(
    board: &Board,
    id: PolygonId,
    target: PolygonId,
    front: bool,
) -> Result<Vec<(PolygonId, u32)>, String> {
    let (Some(a), Some(b)) = (board.polygon(id), board.polygon(target)) else {
        return Err("both objects must be polygon pours".into());
    };
    if id == target {
        return Err("click another polygon pour".into());
    }
    if a.layer != b.layer {
        return Err(format!(
            "{} and {} are on different layers – the pour order is per layer",
            a.name, b.name
        ));
    }
    let mut order: Vec<PolygonId> = tr_geom::model::pour_order(board)
        .into_iter()
        .filter(|x| *x != id && board.polygon(*x).is_some_and(|p| p.layer == a.layer))
        .collect();
    let k = order.iter().position(|x| *x == target).unwrap_or(0);
    order.insert(if front { k } else { k + 1 }, id);
    Ok(order
        .into_iter()
        .enumerate()
        .filter(|(k, x)| board.polygon(*x).map(|p| p.settings.priority) != Some(*k as u32))
        .map(|(k, x)| (x, k as u32))
        .collect())
}

impl crate::TracetiumApp {
    /// Q-101: the confirmation after a press on a handle of a locked pour / region – Unlock And Edit clears its
    /// Locked flag (one undo step "Unlock Polygon" / "Unlock Region"), the next drag reshapes it; Cancel / Esc keeps it.
    pub(crate) fn locked_ask_window(&mut self, ui: &mut egui::Ui) {
        let Some((doc, target)) = self.locked_ask.clone() else {
            return;
        };
        let name = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(&doc))
            .and_then(|b| b.as_ref().ok())
            .map(|lb| match target {
                Target::Pour(id) => lb
                    .board()
                    .polygon(id)
                    .map(|p| format!("polygon pour {}", p.name))
                    .unwrap_or_default(),
                Target::Region(_) => "region".to_string(),
                Target::Board => "board shape".to_string(),
            })
            .unwrap_or_default();
        let mut open = true;
        let (mut unlock, mut cancel) = (false, false);
        let dlg = crate::prompt_window(ui.ctx(), "Locked Object".to_string())
            .id(egui::Id::new("locked_ask"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(format!(
                    "The {name} is locked – its outline is not edited while it is locked."
                ));
                ui.label("Unlock it and edit the outline?");
                ui.horizontal(|ui| {
                    if ui.button("Unlock And Edit").clicked() {
                        unlock = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    unlock = true;
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if unlock {
            if let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&doc)) {
                match target {
                    Target::Pour(id) => lb.ed.edit_with("Unlock Polygon", |b| {
                        if let Some(p) = b.polygon_mut(id) {
                            p.flags.locked = false;
                        }
                    }),
                    Target::Region(id) => lb.ed.edit_with("Unlock Region", |b| {
                        if let Some(r) = b.region_mut(id) {
                            r.flags.locked = false;
                        }
                    }),
                    Target::Board => {}
                }
                self.messages.push(format!(
                    "Unlocked the {name} – drag a handle to edit its outline"
                ));
            }
        }
        if unlock || cancel || !open {
            self.locked_ask = None;
        }
    }

    /// The end of Edit › Move › Bring To Front / Send To Back (Of) on a board: the new priorities applied and the
    /// Messages line of the command.
    pub fn pour_order_command(&mut self, doc: &str, new: Vec<(PolygonId, u32)>, label: &str) {
        let n = new.len();
        self.pour_reorder_apply(doc, new, label);
        self.messages.push(format!(
            "{label}: {n} pour(s) of the layer took a new place in the pour order"
        ));
    }

    /// Q-097: give the pours of board `doc` the priorities `new` (one undo step `label`; the pours whose place in the
    /// order changed are poured again unless Repour Polygons After Modification is off).
    pub fn pour_reorder_apply(&mut self, doc: &str, new: Vec<(PolygonId, u32)>, label: &str) {
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc)) else {
            return;
        };
        let all: Vec<PolygonId> = new.iter().map(|(id, _)| *id).collect();
        apply(lb, auto, label, &all, move |b| {
            for (id, k) in &new {
                if let Some(x) = b.polygon_mut(*id) {
                    x.settings.priority = *k;
                }
            }
        });
    }
}

/// Fill Mode of the pour form: Solid / Hatched / None (outline only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillKind {
    Solid,
    Hatched,
    OutlineOnly,
}

impl FillKind {
    pub const ALL: [FillKind; 3] = [FillKind::Solid, FillKind::Hatched, FillKind::OutlineOnly];
    pub fn label(self) -> &'static str {
        match self {
            FillKind::Solid => "Solid",
            FillKind::Hatched => "Hatched",
            FillKind::OutlineOnly => "None (outline only)",
        }
    }
    pub fn of(f: &tr_model::PourFill) -> FillKind {
        match f {
            tr_model::PourFill::Solid => FillKind::Solid,
            tr_model::PourFill::Hatched { .. } => FillKind::Hatched,
            tr_model::PourFill::None => FillKind::OutlineOnly,
        }
    }
}

/// The area the field Remove Islands Less Than stores for a typed value in mm²: whole file units² (so it saves
/// exactly), in internal units².
pub fn island_area(mm2_value: f64) -> f64 {
    let unit2 = 254.0f64 * 254.0;
    let mm2 = (tr_model::units::UNITS_PER_MM as f64).powi(2);
    (mm2_value * mm2 / unit2).round() * unit2
}

/// The track width a pour's Track Width field shows: of the lattice (hatched) or of the outline band.
pub fn track_width_of(s: &tr_model::PourSettings) -> tr_model::Coord {
    match s.fill {
        tr_model::PourFill::Hatched { track_width, .. } => track_width,
        _ => s.outline_width,
    }
}

/// One field of the Properties form of the selected polygon pours with its new value. The form builds its change
/// from this ([`PourProp::change`]) and a caller without the form applies it with [`set_prop`]: the undo label, the
/// values written (with the form's clamps) and whether the pours are poured again inside the step are ONE
/// implementation.
#[derive(Debug, Clone, PartialEq)]
pub enum PourProp {
    Net(Option<tr_model::NetId>),
    Layer(tr_model::Layer),
    AutoNaming(bool),
    /// Name of ONE pour (the form offers the field only for one pour without Auto Naming).
    Name(String),
    FillMode(FillKind),
    TrackWidth(tr_model::Coord),
    GridSize(tr_model::Coord),
    HatchMode(tr_model::HatchMode),
    PourOver(tr_model::PourOver),
    RemoveDeadCopper(bool),
    /// Area in internal units² (see [`island_area`]).
    RemoveIslands(f64),
    NecksObeyRules(bool),
    RemoveNecks(tr_model::Coord),
    ArcApproximation(tr_model::Coord),
    Locked(bool),
    IgnoreOnlineDrc(bool),
    /// Actions › Shelve (true) / Restore (false).
    Shelved(bool),
}

impl PourProp {
    /// The undo label of the step.
    pub fn label(&self) -> &'static str {
        match self {
            PourProp::Net(_) => "Change Polygon Net",
            PourProp::Layer(_) => "Change Polygon Layer",
            PourProp::AutoNaming(_) => "Change Polygon Auto Naming",
            PourProp::Name(_) => "Rename Polygon",
            PourProp::FillMode(_) => "Change Polygon Fill Mode",
            PourProp::TrackWidth(_) => "Change Polygon Track Width",
            PourProp::GridSize(_) => "Change Polygon Grid Size",
            PourProp::HatchMode(_) => "Change Polygon Hatch Mode",
            PourProp::PourOver(_) => "Change Pour Over",
            PourProp::RemoveDeadCopper(_) => "Change Remove Dead Copper",
            PourProp::RemoveIslands(_) => "Change Remove Islands",
            PourProp::NecksObeyRules(_) | PourProp::RemoveNecks(_) => "Change Remove Necks",
            PourProp::ArcApproximation(_) => "Change Arc Approximation",
            PourProp::Locked(_) => "Change Polygon Locked",
            PourProp::IgnoreOnlineDrc(_) => "Change Polygon Ignore Violations",
            PourProp::Shelved(true) => "Shelve Polygon",
            PourProp::Shelved(false) => "Restore Polygon",
        }
    }

    /// The field changes the copper: its step is a pour step ([`apply`] – repour inside the step, or the pours
    /// marked modified). The others (name, Auto Naming, Locked, Ignore On-Line DRC) are plain edits.
    pub fn repours(&self) -> bool {
        !matches!(
            self,
            PourProp::AutoNaming(_)
                | PourProp::Name(_)
                | PourProp::Locked(_)
                | PourProp::IgnoreOnlineDrc(_)
        )
    }

    /// The pour already holds this value (the form does not make a step for an unchanged choice).
    pub fn holds(&self, p: &tr_model::Polygon) -> bool {
        let s = &p.settings;
        match self {
            PourProp::Net(n) => p.net == *n,
            PourProp::Layer(l) => p.layer == *l,
            PourProp::AutoNaming(v) => p.auto_name == *v,
            PourProp::Name(t) => p.name == *t,
            PourProp::FillMode(k) => FillKind::of(&s.fill) == *k,
            PourProp::TrackWidth(v) => track_width_of(s) == *v,
            PourProp::GridSize(v) => {
                matches!(s.fill, tr_model::PourFill::Hatched { grid, .. } if grid == *v)
            }
            PourProp::HatchMode(v) => s.fill.hatch_mode() == Some(*v),
            PourProp::PourOver(v) => s.pour_over() == *v,
            PourProp::RemoveDeadCopper(v) => s.remove_dead_copper == *v,
            PourProp::RemoveIslands(a) => s.min_island_area == *a,
            PourProp::NecksObeyRules(v) => s.neck_from_rule == *v,
            PourProp::RemoveNecks(v) => s.min_neck == *v,
            PourProp::ArcApproximation(v) => s.arc_tolerance == *v,
            PourProp::Locked(v) => p.flags.locked == *v,
            PourProp::IgnoreOnlineDrc(v) => p.ignore_violations == *v,
            PourProp::Shelved(v) => p.shelved == *v,
        }
    }

    /// Write the value into the pours `ids` (inside a running edit).
    pub fn write(&self, b: &mut tr_model::BoardBuilder, ids: &[PolygonId]) {
        // Obey Rules: the typed width takes the rule's value (in whole file units), so the record keeps a width
        // above 0
        let rule_widths: Vec<Option<tr_model::Coord>> =
            if matches!(self, PourProp::NecksObeyRules(true)) {
                ids.iter()
                    .map(|id| {
                        let board = b.board();
                        board
                            .polygon(*id)
                            .and_then(|p| tr_geom::model::width_rule_min(board, p))
                            .filter(|w| *w > 0)
                            .map(crate::route::file_len)
                    })
                    .collect()
            } else {
                Vec::new()
            };
        for (k, id) in ids.iter().enumerate() {
            let Some(x) = b.polygon_mut(*id) else {
                continue;
            };
            let s = &mut x.settings;
            match self {
                PourProp::Net(n) => x.net = *n,
                PourProp::Layer(l) => x.layer = *l,
                PourProp::AutoNaming(v) => x.auto_name = *v,
                PourProp::Name(t) => x.name = t.clone(),
                PourProp::FillMode(kind) => {
                    // the lattice of the pour is kept through Solid / None in the outline width
                    let (tw, grid, d45, lines) = match s.fill {
                        tr_model::PourFill::Hatched {
                            track_width,
                            grid,
                            hatch_45,
                            lines,
                        } => (track_width, grid, hatch_45, lines),
                        _ => (
                            s.outline_width,
                            tr_model::units::mil(20.0).max(s.outline_width * 2),
                            false,
                            tr_model::HatchLines::Both,
                        ),
                    };
                    s.fill = match kind {
                        FillKind::Solid => tr_model::PourFill::Solid,
                        FillKind::Hatched => tr_model::PourFill::Hatched {
                            track_width: tw,
                            grid,
                            hatch_45: d45,
                            lines,
                        },
                        FillKind::OutlineOnly => tr_model::PourFill::None,
                    };
                    s.outline_width = tw;
                }
                PourProp::TrackWidth(v) => {
                    s.outline_width = *v;
                    if let tr_model::PourFill::Hatched {
                        track_width, grid, ..
                    } = &mut s.fill
                    {
                        *track_width = *v;
                        // the lattice always leaves openings
                        *grid = (*grid).max(*v + tr_model::units::mil(1.0));
                    }
                }
                PourProp::GridSize(v) => {
                    if let tr_model::PourFill::Hatched {
                        track_width, grid, ..
                    } = &mut s.fill
                    {
                        *grid = (*v).max(*track_width + tr_model::units::mil(1.0));
                    }
                }
                PourProp::HatchMode(v) => s.fill.set_hatch_mode(*v),
                PourProp::PourOver(v) => s.set_pour_over(*v),
                PourProp::RemoveDeadCopper(v) => s.remove_dead_copper = *v,
                PourProp::RemoveIslands(a) => s.min_island_area = *a,
                PourProp::NecksObeyRules(v) => {
                    s.neck_from_rule = *v;
                    if *v {
                        if let Some(w) = rule_widths.get(k).copied().flatten() {
                            s.min_neck = w;
                        } else if s.min_neck <= 0 {
                            s.min_neck = tr_model::units::mil(5.0);
                        }
                    }
                }
                PourProp::RemoveNecks(v) => s.min_neck = *v,
                PourProp::ArcApproximation(v) => s.arc_tolerance = *v,
                PourProp::Locked(v) => x.flags.locked = *v,
                PourProp::IgnoreOnlineDrc(v) => x.ignore_violations = *v,
                PourProp::Shelved(v) => {
                    x.shelved = *v;
                    if *v {
                        x.fill = None;
                    }
                }
            }
        }
        if matches!(self, PourProp::AutoNaming(_)) {
            for id in ids {
                auto_rename(b, *id);
            }
        }
    }

    /// The form's change for this field on the pours `ids`.
    pub(crate) fn change(self, ids: Vec<PolygonId>) -> crate::BoardPropChange {
        let label = self.label();
        if self.repours() {
            let ids2 = ids.clone();
            crate::BoardPropChange::Pour(
                label.to_string(),
                ids,
                Box::new(move |b| self.write(b, &ids2)),
            )
        } else {
            crate::BoardPropChange::edit(label, move |b| self.write(b, &ids))
        }
    }
}

/// Set one field of the Properties form on the pours `ids`: ONE undo step with the form's label – what the form's
/// own change does when the panel applies it (`auto_repour` = Tools › PCB Preferences › Repour Polygons After
/// Modification).
pub fn set_prop(
    lb: &mut crate::project::LoadedBoard,
    auto_repour: bool,
    ids: &[PolygonId],
    prop: &PourProp,
) {
    if prop.repours() {
        apply(lb, auto_repour, prop.label(), ids, |b| prop.write(b, ids));
    } else {
        lb.ed.edit_with(prop.label(), |b| prop.write(b, ids));
    }
}

/// A typed pour name the form accepts (already trimmed): not empty, no `|` (the file's separator).
pub fn name_ok(t: &str) -> bool {
    !t.is_empty() && !t.contains('|')
}

/// The Properties form of one or more selected polygon pours: every field applies at once to all of them as ONE
/// undo step (mixed values show `*`), followed by their repour unless the preference is off.
pub(crate) fn properties(
    ui: &mut egui::Ui,
    board: &Board,
    polys: &[&tr_model::Polygon],
) -> Option<crate::BoardPropChange> {
    use crate::BoardPropChange as C;
    let mut change = None;
    let ids: Vec<PolygonId> = polys.iter().map(|p| p.id).collect();
    let key = ids
        .iter()
        .fold(7u64, |h, i| h.wrapping_mul(31).wrapping_add(i.0));
    // one field with its new value → the change of the panel (label, values, repour: `PourProp`)
    let set = |prop: PourProp| Some(prop.change(ids.clone()));
    fn common<T: PartialEq + Clone>(v: impl Iterator<Item = T>) -> Option<T> {
        let v: Vec<T> = v.collect();
        v.first().cloned().filter(|x| v.iter().all(|y| y == x))
    }
    let mm_text = |c: tr_model::Coord| {
        let s = format!("{:.4}", tr_model::units::to_mm(c));
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{}mm", if s == "-0" { "0" } else { s })
    };
    let len_in = |t: &str| crate::propfield::board_length_reason(t);
    ui.strong(if polys.len() == 1 {
        "Polygon Pour".to_string()
    } else {
        format!("{} Polygon Pours", polys.len())
    });
    crate::inspector_section(ui, "NET AND LAYER");
    egui::Grid::new(("pour_general", key))
        .num_columns(2)
        .show(ui, |ui| {
            // Net
            let net = common(polys.iter().map(|p| p.net));
            ui.label("Net");
            let name =
                |n: Option<tr_model::NetId>| board.net_name(n).unwrap_or("No Net").to_string();
            egui::ComboBox::from_id_salt(("pour_net", key))
                .selected_text(net.map_or("*".to_string(), name))
                .height(320.0)
                .show_ui(ui, |ui| {
                    let mut pick = |ui: &mut egui::Ui, n: Option<tr_model::NetId>, text: &str| {
                        if ui.selectable_label(net == Some(n), text).clicked() && net != Some(n) {
                            change = set(PourProp::Net(n));
                        }
                    };
                    pick(ui, None, "No Net");
                    for n in board.nets().iter() {
                        pick(ui, Some(n.id), &n.name);
                    }
                });
            ui.end_row();
            ui.label("");
            if ui
                .button("Assign Net…")
                .on_hover_text("Then click copper on the board (a pad, a track, a via): the pour takes its net. Esc or right-click cancels.")
                .clicked()
            {
                change = Some(C::PickPourNet(ids.clone()));
            }
            ui.end_row();
            // Layer (copper)
            let layer = common(polys.iter().map(|p| p.layer));
            ui.label("Layer");
            egui::ComboBox::from_id_salt(("pour_layer", key))
                .selected_text(layer.map_or("*".to_string(), |l| board.stackup().layer_name(l)))
                .show_ui(ui, |ui| {
                    for l in (0..board.copper_count()).map(tr_model::Layer::Copper) {
                        if ui
                            .selectable_label(layer == Some(l), board.stackup().layer_name(l))
                            .clicked()
                            && layer != Some(l)
                        {
                            change = set(PourProp::Layer(l));
                        }
                    }
                });
            ui.end_row();
            // Name (one pour)
            ui.label("Name");
            if let Some(p) = polys.first().filter(|p| polys.len() == 1 && !p.auto_name) {
                if let Some(t) = crate::prop_value(ui, ("pour_name", key), &p.name, "Name", |t| crate::text_reason(t.trim(), crate::TextLimits::POUR_NAME)) {
                        change = set(PourProp::Name(t));
                }
            } else if let [p] = polys {
                // Auto Naming: the name is made from the net and the layer and cannot be typed
                ui.label(&p.name)
                    .on_hover_text("Auto Naming is on: the name follows the net and the layer.");
            } else {
                ui.weak("*");
            }
            ui.end_row();
            ui.label("");
            {
                let cur = common(polys.iter().map(|p| p.auto_name));
                let mut v = cur.unwrap_or(false);
                if ui
                    .add(egui::Checkbox::new(&mut v, "Auto Naming").indeterminate(cur.is_none()))
                    .on_hover_text("On: the name is <net>_L<layer number>_P<index> and follows a change of the net or the layer.")
                    .changed()
                {
                    change = set(PourProp::AutoNaming(v));
                }
            }
            ui.end_row();
            ui.label("Area");
            ui.label(format!(
                "{:.3} mm²",
                polys.iter().map(|p| fill_area_mm2(p)).sum::<f64>()
            ));
            ui.end_row();
        });
    crate::inspector_section(ui, "FILL");
    // Fill Mode: Solid / Hatched (90° or 45° lattice of tracks) / None (the band along the outline only)
    let mode = common(polys.iter().map(|p| FillKind::of(&p.settings.fill)));
    egui::Grid::new(("pour_mode", key)).num_columns(2).show(ui, |ui| {
        ui.label("Fill Mode").on_hover_text(
            "Solid: one copper area. Hatched: a lattice of tracks. None: only a band along the outline. Hatched and outline-only pours are saved as their tracks (an outline with arcs: not yet).",
        );
        egui::ComboBox::from_id_salt(("pour_fill_mode", key))
            .selected_text(mode.map_or("*", |m| m.label()))
            .show_ui(ui, |ui| {
                for k in FillKind::ALL {
                    if ui.selectable_label(mode == Some(k), k.label()).clicked()
                        && mode != Some(k)
                    {
                        change = set(PourProp::FillMode(k));
                    }
                }
            });
        ui.end_row();
        // the lattice of hatched pours / the band of outline-only pours
        let hatch = common(polys.iter().map(|p| p.settings.fill.hatch_mode()));
        let all_hatched = polys
            .iter()
            .all(|p| matches!(p.settings.fill, tr_model::PourFill::Hatched { .. }));
        let all_none = polys
            .iter()
            .all(|p| matches!(p.settings.fill, tr_model::PourFill::None));
        if all_hatched || all_none {
            let tw = common(polys.iter().map(|p| track_width_of(&p.settings)));
            ui.label("Track Width")
                .on_hover_text("Width of the lattice tracks / of the band along the outline.");
            if let Some(v) = crate::prop_value(ui, ("pour_track_width", key), &tw.map_or("*".to_string(), mm_text), "Track Width", |t| crate::propfield::unless_star(t, |t| len_in(t).and_then(crate::propfield::above_zero))).flatten().filter(|v| Some(*v) != tw)
            {
                change = set(PourProp::TrackWidth(v));
            }
            ui.end_row();
        }
        if all_hatched {
            let grid = common(polys.iter().map(|p| match p.settings.fill {
                tr_model::PourFill::Hatched { grid, .. } => grid,
                _ => 0,
            }));
            ui.label("Grid Size")
                .on_hover_text("Distance between the centre lines of the lattice tracks (larger than the track width).");
            if let Some(v) = crate::prop_value(ui, ("pour_grid", key), &grid.map_or("*".to_string(), mm_text), "Grid Size", |t| crate::propfield::unless_star(t, len_in)).flatten().filter(|v| Some(*v) != grid)
            {
                change = set(PourProp::GridSize(v));
            }
            ui.end_row();
            let hm = hatch.flatten();
            ui.label("Hatch Mode").on_hover_text(
                "90 Degree / 45 Degree: a lattice of tracks. Horizontal / Vertical: parallel tracks of one direction (with the border along the outline box).",
            );
            egui::ComboBox::from_id_salt(("pour_hatch_mode", key))
                .selected_text(hm.map_or("*", |m| m.label()))
                .show_ui(ui, |ui| {
                    for v in tr_model::HatchMode::ALL {
                        if ui.selectable_label(hm == Some(v), v.label()).clicked() && hm != Some(v)
                        {
                            change = set(PourProp::HatchMode(v));
                        }
                    }
                });
            ui.end_row();
        }
    });
    // Pour Over Same Net: the three states of the reference (Q-099)
    egui::Grid::new(("pour_over", key)).num_columns(2).show(ui, |ui| {
        let po = common(polys.iter().map(|p| p.settings.pour_over()));
        ui.label("Pour Over Same Net").on_hover_text(
            "All Same Net Objects: the pour covers tracks, arcs, fills, regions and other pours of its net. Same Net Polygons Only: it covers other pours of its net and keeps the clearance to the rest (pads and vias still connect by the connect style). Don't Pour Over: other pours of its net keep their clearance too – this setting cannot be saved into the board file yet.",
        );
        egui::ComboBox::from_id_salt(("pour_over_mode", key))
            .selected_text(po.map_or("*", |m| m.label()))
            .width(230.0)
            .show_ui(ui, |ui| {
                for v in tr_model::PourOver::ALL {
                    if ui.selectable_label(po == Some(v), v.label()).clicked() && po != Some(v) {
                        change = set(PourProp::PourOver(v));
                    }
                }
            });
        ui.end_row();
    });
    // a tick box over all selected pours: mixed = the indeterminate mark; a click sets all
    {
        let cur = common(polys.iter().map(|p| p.settings.remove_dead_copper));
        let mut v = cur.unwrap_or(false);
        if ui
            .add(egui::Checkbox::new(&mut v, "Remove Dead Copper").indeterminate(cur.is_none()))
            .on_hover_text("Copper islands that touch no pad or via of the pour's net are removed.")
            .changed()
        {
            change = set(PourProp::RemoveDeadCopper(v));
        }
    }
    egui::Grid::new(("pour_fill", key)).num_columns(2).show(ui, |ui| {
        // Remove Islands Less Than (area, mm²; 0 = keep all) – stored in whole file units² so it saves exactly
        let mm2 = (tr_model::units::UNITS_PER_MM as f64).powi(2);
        let isl = common(polys.iter().map(|p| p.settings.min_island_area.to_bits()))
            .map(f64::from_bits);
        ui.label("Remove Islands Less Than")
            .on_hover_text("Area in mm²; 0 keeps every island.");
        let shown = isl.map_or("*".to_string(), |a| {
            let s = format!("{:.6}", a / mm2);
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        });
        if let Some(v) = crate::prop_value(ui, ("pour_isl", key), &shown, "Remove Islands Less Than", |t| {
            crate::propfield::unless_star(t, |t| {
                crate::propfield::number_reason(t, "mm²", "type an area in mm², e.g. 0.5")
                    .and_then(crate::propfield::num_check(|v| v >= 0.0, "must not be below 0"))
            })
        }).flatten()
        {
            let a = island_area(v);
            if isl != Some(a) {
                change = set(PourProp::RemoveIslands(a));
            }
        }
        ui.end_row();
        // Remove Necks Less Than (width; 0 = off); "Obey Rules" = the Min Width of the Width rule of the pour's net
        let neck = common(polys.iter().map(|p| p.settings.min_neck));
        let obey = common(polys.iter().map(|p| p.settings.neck_from_rule));
        // what the pours' rules say (per pour; `None` = no Width rule for it)
        let rule_w = |p: &tr_model::Polygon| tr_geom::model::width_rule_min(board, p);
        ui.label("Remove Necks Less Than")
            .on_hover_text("Width; 0 switches the neck removal off. With Obey Rules the width is the Min Width of the Width rule of the pour's net.");
        if obey == Some(true) {
            let w = common(polys.iter().map(|p| rule_w(p)));
            ui.label(match w {
                Some(Some(v)) => format!("{} (Width rule)", mm_text(v)),
                Some(None) => format!(
                    "{} (no Width rule)",
                    neck.map_or("*".to_string(), mm_text)
                ),
                None => "* (Width rule)".to_string(),
            });
        } else if let Some(v) = crate::prop_value(ui, ("pour_neck", key), &neck.map_or("*".to_string(), mm_text), "Remove Necks Less Than", |t| crate::propfield::unless_star(t, |t| len_in(t).and_then(crate::propfield::len_check(|v| v >= 0, "must not be below 0")))).flatten().filter(|v| Some(*v) != neck)
        {
            change = set(PourProp::RemoveNecks(v));
        }
        ui.end_row();
        ui.label("");
        let mut v = obey.unwrap_or(false);
        if ui
            .add(egui::Checkbox::new(&mut v, "Obey Rules").indeterminate(obey.is_none()))
            .on_hover_text("Remove Necks takes its width from the Width rule (Min Width) that applies to the pour's net on its layer.")
            .changed()
        {
            change = set(PourProp::NecksObeyRules(v));
        }
        ui.end_row();
        // Arc Approximation
        let arc = common(polys.iter().map(|p| p.settings.arc_tolerance));
        ui.label("Arc Approximation")
            .on_hover_text("Largest distance between a round shape and the straight copper edges that replace it.");
        if let Some(v) = crate::prop_value(ui, ("pour_arc", key), &arc.map_or("*".to_string(), mm_text), "Arc Approximation", |t| crate::propfield::unless_star(t, |t| len_in(t).and_then(crate::propfield::above_zero))).flatten().filter(|v| Some(*v) != arc)
        {
            change = set(PourProp::ArcApproximation(v));
        }
        ui.end_row();
    });
    crate::inspector_section(ui, "STATE");
    for (text, hover, get, prop) in [
        (
            "Locked",
            "A locked pour is not reshaped by its handles.",
            (|p: &tr_model::Polygon| p.flags.locked) as fn(&tr_model::Polygon) -> bool,
            PourProp::Locked as fn(bool) -> PourProp,
        ),
        (
            "Ignore On-Line DRC Violations",
            "The online rule check does not report violations of this pour (the batch check still does).",
            |p: &tr_model::Polygon| p.ignore_violations,
            PourProp::IgnoreOnlineDrc,
        ),
    ] {
        let cur = common(polys.iter().map(|p| get(p)));
        let mut v = cur.unwrap_or(false);
        if ui
            .add(egui::Checkbox::new(&mut v, text).indeterminate(cur.is_none()))
            .on_hover_text(hover)
            .changed()
        {
            change = set(prop(v));
        }
    }
    if polys.iter().any(|p| p.shelved) {
        ui.weak(if polys.iter().all(|p| p.shelved) {
            "Shelved: no copper until restored."
        } else {
            "Some of these pours are shelved."
        });
    }
    crate::inspector_section(ui, "ACTIONS");
    ui.horizontal_wrapped(|ui| {
        // Shelve takes the copper away (the outline and the settings stay); Restore pours again
        let shelved = polys.iter().all(|p| p.shelved);
        let (text, hover) = if shelved {
            ("Restore", "Pour the shelved pours again.")
        } else {
            (
                "Shelve",
                "Take the copper of the selected pours away – outline and settings stay; connectivity and the rule check see no copper – until Restore.",
            )
        };
        if ui.button(text).on_hover_text(hover).clicked() {
            change = set(PourProp::Shelved(!shelved));
        }
        if ui
            .button("Repour")
            .on_hover_text("Pour the selected pours again (and the pours that pour around them).")
            .clicked()
        {
            change = Some(C::Repour(ids.clone()));
        }
        for (text, front, hover) in [
            (
                "Bring to Front",
                true,
                "Poured first on its layer: this pour wins where pours overlap.",
            ),
            (
                "Send to Back",
                false,
                "Poured last on its layer: it gives way to every pour it overlaps.",
            ),
        ] {
            let new = reorder(board, &ids, front);
            if ui
                .add_enabled(!new.is_empty(), egui::Button::new(text))
                .on_hover_text(hover)
                .clicked()
            {
                // every pour of the layer whose place in the order changes is poured again
                let all: Vec<PolygonId> = new.iter().map(|(id, _)| *id).collect();
                change = Some(C::Pour(
                    text.to_string(),
                    all,
                    Box::new(move |b| {
                        for (id, k) in &new {
                            if let Some(x) = b.polygon_mut(*id) {
                                x.settings.priority = *k;
                            }
                        }
                    }),
                ));
            }
        }
    });
    // Outline Vertices (one pour): X / Y editable, a corner added after a row or removed
    if let [p] = polys {
        crate::inspector_section(ui, "OUTLINE VERTICES");
        let org = board.origin();
        let n = p.outline.len();
        let id = p.id;
        let apply = |c: Contour| -> Option<C> {
            let c = outline_edit::on_file_grid(&c);
            c.is_simple(outline_edit::SIMPLE_TOL).then(|| {
                C::Pour(
                    "Edit Polygon Outline".to_string(),
                    vec![id],
                    Box::new(move |b| {
                        if let Some(x) = b.polygon_mut(id) {
                            x.outline = c;
                        }
                    }),
                )
            })
        };
        egui::Grid::new(("pour_vertices", key))
            .num_columns(5)
            .striped(true)
            .show(ui, |ui| {
                ui.weak("#");
                ui.weak("X");
                ui.weak("Y");
                ui.weak("Arc");
                ui.weak("");
                ui.end_row();
                for i in 0..n {
                    let v = p.outline.vertices[i];
                    ui.label(format!("{}", i + 1));
                    for (axis, cur) in [(0, v.p.x - org.x), (1, v.p.y - org.y)] {
                        let label =
                            format!("Corner {} {}", i + 1, if axis == 0 { "X" } else { "Y" });
                        if let Some(t) =
                            len_in_field(ui, ("pour_v", key, i, axis), (&label, cur), &mm_text)
                        {
                            let mut c = p.outline.clone();
                            let q = if axis == 0 {
                                Point::new(t + org.x, v.p.y)
                            } else {
                                Point::new(v.p.x, t + org.y)
                            };
                            if c.move_vertex(i, q) {
                                change = apply(c).or(change.take());
                            }
                        }
                    }
                    // sweep of the arc edge that leaves this corner, in degrees (counter-clockwise positive;
                    // 0 = a straight edge) – typed: the edge is bent to that arc between the same two corners
                    let sweep = p.outline.edge_sweep(i).map_or(0.0, f64::to_degrees);
                    let shown = {
                        let t = format!("{sweep:.2}");
                        let t = t.trim_end_matches('0').trim_end_matches('.').to_string();
                        format!("{}°", if t == "-0" { "0".to_string() } else { t })
                    };
                    if let Some(deg) = crate::prop_value(
                        ui,
                        ("pour_v_arc", key, i),
                        &shown,
                        &format!("Corner {} Arc Angle", i + 1),
                        crate::propfield::angle_reason,
                    )
                    .filter(|d| (d - sweep).abs() > 0.005)
                    {
                        let mut c = p.outline.clone();
                        if c.set_edge_sweep(i, deg) {
                            change = apply(c).or(change.take());
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .small_button("+")
                            .on_hover_text("Add a corner in the middle of the edge after this one")
                            .clicked()
                        {
                            let mut c = p.outline.clone();
                            let mid = c.edge_mid(i);
                            if c.insert_vertex(i, mid).is_some() {
                                change = apply(c).or(change.take());
                            }
                        }
                        if ui
                            .add_enabled(n > 3, egui::Button::new("−").small())
                            .on_hover_text("Remove this corner")
                            .clicked()
                        {
                            if let Some(c) = outline_edit::remove_at(&p.outline, i) {
                                change = apply(c).or(change.take());
                            }
                        }
                    });
                    ui.end_row();
                }
            });
    }
    change
}

/// A length field of the vertex grid: the typed value in internal units when it changed.
fn len_in_field(
    ui: &mut egui::Ui,
    salt: (&str, u64, usize, i32),
    (label, cur): (&str, tr_model::Coord),
    mm_text: &dyn Fn(tr_model::Coord) -> String,
) -> Option<tr_model::Coord> {
    crate::prop_value(
        ui,
        salt,
        &mm_text(cur),
        label,
        crate::propfield::board_length_reason,
    )
    .filter(|v| *v != cur)
}

/// How a pour is turned while it is moved (spec §4.2): Space / Shift+Space, X, Y, L.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Ccw,
    Cw,
    /// X: mirrored left ↔ right.
    MirrorX,
    /// Y: mirrored top ↔ bottom.
    MirrorY,
    /// L: to the copper layer of the other board side, mirrored left ↔ right.
    Flip,
}

impl Turn {
    pub fn label(self) -> &'static str {
        match self {
            Turn::Ccw | Turn::Cw => "Rotate Polygon",
            Turn::MirrorX | Turn::MirrorY => "Mirror Polygon",
            Turn::Flip => "Flip Polygon",
        }
    }
}

/// The outline and layer of a pour after a turn about the centre of its outline box (on the file grid).
pub fn turned(board: &Board, p: &tr_model::Polygon, t: Turn) -> (Contour, tr_model::Layer) {
    let bb = outline_box(&p.outline);
    let g = |v: tr_model::Coord| crate::route::file_len(v);
    let c = Point::new(g((bb.min.x + bb.max.x) / 2), g((bb.min.y + bb.max.y) / 2));
    let o = match t {
        Turn::Ccw => p.outline.rotated(c, 90.0),
        Turn::Cw => p.outline.rotated(c, -90.0),
        Turn::MirrorX | Turn::Flip => p.outline.mirrored_x(c.x),
        Turn::MirrorY => p.outline.rotated(c, 180.0).mirrored_x(c.x),
    };
    let layer = match (t, p.layer) {
        (Turn::Flip, tr_model::Layer::Copper(i)) => {
            tr_model::Layer::Copper(board.copper_count().saturating_sub(1).saturating_sub(i))
        }
        (_, l) => l,
    };
    (outline_edit::on_file_grid(&o), layer)
}

/// Turn the pours `ids`. While they are dragged (`in_drag`) the turn is a step of its own without copper – the
/// drop makes the whole move one step with its repour ([`after_drag`]); otherwise it is one step with the repour.
pub(crate) fn turn(
    lb: &mut crate::project::LoadedBoard,
    auto_repour: bool,
    ids: &[PolygonId],
    t: Turn,
    in_drag: bool,
) {
    let new: Vec<(PolygonId, Contour, tr_model::Layer)> = ids
        .iter()
        .filter_map(|id| lb.board().polygon(*id))
        .filter(|p| !p.flags.locked)
        .map(|p| {
            let (c, l) = turned(lb.board(), p, t);
            (p.id, c, l)
        })
        .collect();
    if new.is_empty() {
        return;
    }
    let ids: Vec<PolygonId> = new.iter().map(|x| x.0).collect();
    let set = move |b: &mut tr_model::BoardBuilder| {
        for (id, c, l) in &new {
            if let Some(x) = b.polygon_mut(*id) {
                x.outline = c.clone();
                x.layer = *l;
                x.fill = None;
            }
        }
    };
    if in_drag {
        lb.ed.edit_with(t.label(), set);
    } else {
        apply(lb, auto_repour, t.label(), &ids, set);
    }
}

/// Q-109: turn / mirror the free regions `ids` (solid copper, cutouts) about the centre of their outline box while
/// they are dragged or selected (Space / Shift+Space / X / Y, as pours and parts). Rings stay clockwise and on the
/// file grid; the pours around a cutout follow through the cutout watch. Locked regions stay. One step. Returns the
/// Messages line when arc edges became segments (Q-520).
pub(crate) fn turn_regions(
    lb: &mut crate::project::LoadedBoard,
    ids: &[tr_model::RegionId],
    t: Turn,
) -> Option<String> {
    let g = |v: tr_model::Coord| crate::route::file_len(v);
    let xf = |c: &Contour, ctr: Point| match t {
        Turn::Ccw => c.rotated(ctr, 90.0),
        Turn::Cw => c.rotated(ctr, -90.0),
        Turn::MirrorX | Turn::Flip => c.mirrored_x(ctr.x),
        Turn::MirrorY => c.rotated(ctr, 180.0).mirrored_x(ctr.x),
    };
    let mut segments = false;
    let new: Vec<(tr_model::RegionId, tr_model::Shape)> = ids
        .iter()
        .filter_map(|id| lb.board().region(*id))
        .filter(|r| !r.flags.locked && r.component.is_none() && r.pad.is_none())
        .map(|r| {
            let bb = outline_box(&r.shape.outer);
            let ctr = Point::new(g((bb.min.x + bb.max.x) / 2), g((bb.min.y + bb.max.y) / 2));
            let holes: Vec<Contour> = r.shape.holes.iter().map(|h| xf(h, ctr)).collect();
            let (shape, changed) = region_shape(&xf(&r.shape.outer, ctr), &holes);
            segments |= changed;
            (r.id, shape)
        })
        .collect();
    if new.is_empty() {
        return None;
    }
    let label = match t {
        Turn::Ccw | Turn::Cw => "Rotate Region",
        _ => "Mirror Region",
    };
    lb.ed.edit_with(label, move |b| {
        for (id, sh) in &new {
            if let Some(x) = b.region_mut(*id) {
                x.shape = sh.clone();
            }
        }
    });
    segments.then(|| crate::region_segments::note(label))
}

/// After the drop of a drag that moved the pours `ids`: with `all_pours` (nothing else was dragged) and auto
/// repour the steps since `depth0` – the move and the turns made during it – become ONE step "Move Polygon" that
/// also holds the repour; otherwise the pours are poured again as a step of their own (auto repour) or listed as
/// modified.
pub(crate) fn after_drag(
    lb: &mut crate::project::LoadedBoard,
    auto_repour: bool,
    depth0: Option<usize>,
    ids: &[PolygonId],
    all_pours: bool,
) {
    if ids.is_empty() || depth0.is_some_and(|d| lb.ed.undo_depth() <= d) {
        return;
    }
    if !auto_repour {
        lb.modified_pours.extend(ids.iter().copied());
        return;
    }
    match depth0.filter(|_| all_pours) {
        Some(depth) => {
            let now: Vec<(PolygonId, Contour, tr_model::Layer)> = ids
                .iter()
                .filter_map(|id| lb.board().polygon(*id))
                .map(|p| (p.id, p.outline.clone(), p.layer))
                .collect();
            lb.ed.rollback_to(depth);
            let changed: Vec<(PolygonId, Contour, tr_model::Layer)> = now
                .into_iter()
                .filter(|(id, c, l)| {
                    lb.board()
                        .polygon(*id)
                        .is_some_and(|p| &p.outline != c || p.layer != *l)
                })
                .collect();
            if changed.is_empty() {
                return;
            }
            let ids: Vec<PolygonId> = changed.iter().map(|x| x.0).collect();
            apply(lb, true, "Move Polygon", &ids, move |b| {
                for (id, c, l) in &changed {
                    if let Some(x) = b.polygon_mut(*id) {
                        x.outline = c.clone();
                        x.layer = *l;
                        x.fill = None;
                    }
                }
            });
        }
        None => {
            let set = repour_set(lb.board(), ids, Rect::EMPTY);
            lb.ed
                .edit_with("Repour Moved Polygons", |b| repour_in(b, &set));
            crate::pour_left::poured(lb, &set);
        }
    }
}

/// A new board shape waiting for the answer about the board cutouts it leaves outside (QUEUE Q-099).
#[derive(Debug, Clone, PartialEq)]
pub struct ShapePending {
    pub doc: String,
    pub outline: Contour,
    /// How many board cutouts are not wholly inside the new shape.
    pub outside: usize,
}

/// Title of the window that asks about board cutouts outside a new board shape.
pub const SHAPE_CUTOUTS_TITLE: &str = "Board Cutouts Outside The New Shape";

impl crate::TracetiumApp {
    /// Close of Design › Board Shape › Redefine Board Shape when board cutouts would be left outside the new
    /// shape: nothing changes yet – the window of [`Self::shape_cutouts_window`] asks Keep / Remove / Cancel.
    pub(crate) fn redefine_shape_command(&mut self, doc: &str, outline: Contour) {
        let Some(Some(Ok(lb))) = self.project.as_ref().map(|p| p.boards.get(doc)) else {
            return;
        };
        let outside = cutouts_outside(lb.board(), &outline_edit::on_file_grid(&outline)).len();
        self.shape_pending = Some(ShapePending {
            doc: doc.to_string(),
            outline,
            outside,
        });
    }

    /// Keep (Enter) stores the shape and leaves the cutouts; Remove stores the shape and removes the cutouts
    /// outside it in the same undo step; Cancel (Esc) changes nothing.
    pub(crate) fn shape_cutouts_window(&mut self, ui: &mut egui::Ui) {
        let Some(pend) = self.shape_pending.clone() else {
            return;
        };
        let mut open = true;
        // Some(true) = Remove, Some(false) = Keep
        let mut answer: Option<bool> = None;
        let mut cancel = false;
        let dlg = crate::dialog_window(ui.ctx(), SHAPE_CUTOUTS_TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(if pend.outside == 1 {
                    "1 board cutout lies outside the new board shape.".to_string()
                } else {
                    format!(
                        "{} board cutouts lie outside the new board shape.",
                        pend.outside
                    )
                });
                ui.label(
                    "Keep them where they are, or remove them together with the change of the shape?",
                );
                ui.horizontal(|ui| {
                    if ui
                        .button("Keep")
                        .on_hover_text("The board shape changes, the cutouts stay (Enter).")
                        .clicked()
                    {
                        answer = Some(false);
                    }
                    if ui
                        .button("Remove")
                        .on_hover_text("The board shape changes and the cutouts outside it are removed – one undo step.")
                        .clicked()
                    {
                        answer = Some(true);
                    }
                    if ui
                        .button("Cancel")
                        .on_hover_text("The board shape stays as it is (Esc).")
                        .clicked()
                    {
                        cancel = true;
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    answer = Some(false);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel || answer.is_some() {
            self.shape_pending = None;
        }
        let Some(remove) = answer else {
            if !open || cancel {
                // like the other commands with a window: the answer starts the Messages list anew
                self.messages = vec![
                    "Redefine Board Shape: cancelled – the board shape was not changed".to_string(),
                ];
            }
            return;
        };
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&pend.doc)) else {
            return;
        };
        let gone = if remove {
            cutouts_outside(lb.board(), &outline_edit::on_file_grid(&pend.outline))
        } else {
            Vec::new()
        };
        let touched = commit_board_shape_removing(
            &mut lb.ed,
            pend.outline,
            auto,
            "Redefine Board Shape",
            &gone,
        );
        if !auto {
            lb.modified_pours.extend(touched);
        }
        let outside = outside_message(lb.board());
        self.messages = vec![if remove {
            format!(
                "Redefine Board Shape: {} board cutout(s) outside the new shape removed (one undo step with the shape)",
                gone.len()
            )
        } else {
            format!(
                "Redefine Board Shape: {} board cutout(s) outside the new shape kept",
                pend.outside
            )
        }];
        self.messages.extend(outside);
    }
}

/// A polygon pour command of Tools › Polygon Pours and of the board's right-click › Polygon Actions (spec §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PourCmd {
    RepourSelected,
    RepourAll,
    RepourModified,
    RepourViolating,
    /// Shelve the selected pours.
    Shelve,
    /// Restore the selected shelved pours – or, with none selected, every shelved pour of the board.
    Restore,
    BringToFront,
    SendToBack,
    /// Combine the selected pours that overlap (Q-053 spec §4.4).
    CombineSelected,
    /// Start Subtract Polygons From Selected with the ONE selected pour as the base (Q-053 spec §4.5).
    SubtractFromSelected,
    /// Explode the selected pours to free regions (Q-053 spec §4.6).
    ExplodeSelected,
}

impl PourCmd {
    pub const ALL: [PourCmd; 11] = [
        PourCmd::RepourSelected,
        PourCmd::RepourAll,
        PourCmd::RepourModified,
        PourCmd::RepourViolating,
        PourCmd::Shelve,
        PourCmd::Restore,
        PourCmd::BringToFront,
        PourCmd::SendToBack,
        PourCmd::CombineSelected,
        PourCmd::SubtractFromSelected,
        PourCmd::ExplodeSelected,
    ];
    pub fn label(self) -> &'static str {
        match self {
            PourCmd::RepourSelected => "Repour Selected",
            PourCmd::RepourAll => "Repour All",
            PourCmd::RepourModified => "Repour Modified",
            PourCmd::RepourViolating => "Repour Violating Polygons",
            PourCmd::Shelve => "Shelve Selected",
            PourCmd::Restore => "Restore Shelved",
            PourCmd::BringToFront => "Bring To Front",
            PourCmd::SendToBack => "Send To Back",
            PourCmd::CombineSelected => "Combine Selected Polygons",
            PourCmd::SubtractFromSelected => "Subtract Polygons From Selected",
            PourCmd::ExplodeSelected => "Explode Selected Polygons To Free Primitives",
        }
    }
}

impl crate::TracetiumApp {
    /// The pours of `doc` named in a violation of the board's last design rule check or of the online check, in
    /// id order. `None` = no check has run on this board (the command says so instead of doing nothing).
    pub fn violating_polygons(&self, doc: &str) -> Option<Vec<PolygonId>> {
        let p = self.project.as_ref()?;
        let Some(Ok(lb)) = p.boards.get(doc) else {
            return None;
        };
        let batch = p.drc.get(doc).map(|d| d.result.violations.as_slice());
        let online = p.online.get(doc).map(|o| o.listed.as_slice());
        if batch.is_none() && online.is_none() {
            return None;
        }
        let mut out: std::collections::BTreeSet<PolygonId> = Default::default();
        for v in batch.into_iter().chain(online).flatten() {
            for o in &v.objects {
                if lb.board().kind_of(*o) == Some(tr_model::ObjKind::Polygon) {
                    out.insert(PolygonId(o.0));
                }
            }
        }
        Some(out.into_iter().collect())
    }

    /// Why a pour command cannot run on `doc` now (`None` = it can) – the hover text of its disabled menu entry.
    pub fn pour_cmd_refused(&self, doc: &str, cmd: PourCmd) -> Option<String> {
        let sel = self.selected_polygons(doc);
        let board = match self.project.as_ref().and_then(|p| p.boards.get(doc)) {
            Some(Ok(lb)) => lb.board(),
            _ => return Some("Open a board first.".into()),
        };
        let shelved = |id: &PolygonId| board.polygon(*id).is_some_and(|p| p.shelved);
        match cmd {
            PourCmd::RepourAll => None,
            PourCmd::RepourSelected | PourCmd::BringToFront | PourCmd::SendToBack
                if sel.is_empty() =>
            {
                Some("Select a polygon pour first.".into())
            }
            PourCmd::BringToFront if reorder(board, &sel, true).is_empty() => {
                Some("The selected pours are already the first of their layer.".into())
            }
            PourCmd::SendToBack if reorder(board, &sel, false).is_empty() => {
                Some("The selected pours are already the last of their layer.".into())
            }
            PourCmd::RepourModified if self.modified_polygons(doc).is_empty() => Some(
                "No polygon pour was edited since its last pour (pours are poured again after every edit unless Tools › PCB Preferences › Repour Polygons After Modification is off).".into(),
            ),
            PourCmd::RepourViolating => match self.violating_polygons(doc) {
                None => Some(
                    "No rule check has run on this board yet – run Tools › Design Rule Check… or switch Online DRC on."
                        .into(),
                ),
                Some(v) if v.is_empty() => {
                    Some("No polygon pour is named in a violation of the last rule check.".into())
                }
                Some(_) => None,
            },
            // Q-053 spec §4.4–4.6
            PourCmd::CombineSelected
                if !sel.iter().filter(|id| !shelved(id)).any(|a| {
                    sel.iter().any(|b| {
                        a != b
                            && !shelved(b)
                            && board.polygon(*a).map(|p| p.layer)
                                == board.polygon(*b).map(|p| p.layer)
                    })
                }) =>
            {
                Some("Select two or more polygon pours of one layer that overlap.".into())
            }
            PourCmd::SubtractFromSelected if sel.len() != 1 || shelved(&sel[0]) => Some(
                "Select exactly one polygon pour (the base) first – then click the pours to subtract from it."
                    .into(),
            ),
            PourCmd::ExplodeSelected
                if !sel.iter().any(|id| {
                    !shelved(id)
                        && board
                            .polygon(*id)
                            .is_some_and(|p| p.fill.as_ref().is_some_and(|f| !f.is_empty()))
                }) =>
            {
                Some("Select a polygon pour that has copper (poured, not shelved).".into())
            }
            PourCmd::Shelve if !sel.iter().any(|id| !shelved(id)) => {
                Some("Select a polygon pour that is not shelved.".into())
            }
            PourCmd::Restore
                if !(sel.iter().any(shelved)
                    || sel.is_empty() && board.polygons().iter().any(|p| p.shelved)) =>
            {
                Some("No shelved polygon pour (selected, or on the board when nothing is selected).".into())
            }
            _ => None,
        }
    }

    /// Run a polygon pour command on board `doc`; a command that cannot run leaves its reason in Messages.
    pub fn pour_cmd(&mut self, doc: &str, cmd: PourCmd) {
        if let Some(why) = self.pour_cmd_refused(doc, cmd) {
            self.messages.push(format!("{}: {why}", cmd.label()));
            return;
        }
        let sel = self.selected_polygons(doc);
        let auto = !self.board_defaults.no_auto_repour;
        match cmd {
            PourCmd::CombineSelected => self.combine_polygons(doc),
            PourCmd::ExplodeSelected => self.explode_polygons(doc),
            PourCmd::SubtractFromSelected => {
                if let Some(base) = sel.first() {
                    self.tool = Some(crate::Tool::BoardSubtract(*base));
                }
            }
            PourCmd::RepourAll => self.repour_all(doc),
            PourCmd::RepourSelected => self.repour_selected(doc),
            PourCmd::RepourModified => self.repour_modified(doc),
            PourCmd::RepourViolating => {
                let ids = self.violating_polygons(doc).unwrap_or_default();
                let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc))
                else {
                    return;
                };
                let set = repour_set(lb.board(), &ids, Rect::EMPTY);
                let n = lb
                    .ed
                    .edit_with("Repour Violating Polygons", |b| repour_in(b, &set));
                let line = format!(
                    "Repour Violating Polygons {doc}: {} pour(s) named in a violation, {n} polygon(s) poured – run the rule check again to see what is left",
                    ids.len()
                );
                self.messages = vec![crate::pour_left::after_repour(lb, &set, line)];
            }
            PourCmd::Shelve | PourCmd::Restore => {
                let shelve = cmd == PourCmd::Shelve;
                let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc))
                else {
                    return;
                };
                let ids: Vec<PolygonId> = lb
                    .board()
                    .polygons()
                    .iter()
                    .filter(|p| {
                        p.shelved != shelve && (sel.contains(&p.id) || !shelve && sel.is_empty())
                    })
                    .map(|p| p.id)
                    .collect();
                let ids2 = ids.clone();
                apply(
                    lb,
                    auto,
                    if shelve {
                        "Shelve Polygon"
                    } else {
                        "Restore Polygon"
                    },
                    &ids,
                    move |b| {
                        for id in &ids2 {
                            if let Some(x) = b.polygon_mut(*id) {
                                x.shelved = shelve;
                                if shelve {
                                    x.fill = None;
                                }
                            }
                        }
                    },
                );
                self.messages = vec![format!(
                    "{} {doc}: {} polygon pour(s) {}",
                    cmd.label(),
                    ids.len(),
                    if shelve {
                        "shelved – no copper until restored"
                    } else {
                        "restored"
                    }
                )];
            }
            PourCmd::BringToFront | PourCmd::SendToBack => {
                let front = cmd == PourCmd::BringToFront;
                let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc))
                else {
                    return;
                };
                let new = reorder(lb.board(), &sel, front);
                let all: Vec<PolygonId> = new.iter().map(|(id, _)| *id).collect();
                apply(lb, auto, cmd.label(), &all, move |b| {
                    for (id, k) in &new {
                        if let Some(x) = b.polygon_mut(*id) {
                            x.settings.priority = *k;
                        }
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{BoardBuilder, Layer, PourSettings};

    fn sq(x: f64, y: f64, s: f64) -> Contour {
        Contour::from_points([
            Point::mm(x, y),
            Point::mm(x + s, y),
            Point::mm(x + s, y + s),
            Point::mm(x, y + s),
        ])
    }

    /// Pours are poured again only where the changed copper can reach them: later in the pour order, same layer,
    /// overlapping (also through a pour in between).
    #[test]
    fn repour_set_follows_pour_order_layer_and_overlap() {
        let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
        let st = |priority| PourSettings {
            priority,
            ..Default::default()
        };
        let first = b.add_polygon("first", Layer::Copper(0), sq(0.0, 0.0, 10.0), None, st(0));
        let a = b.add_polygon("a", Layer::Copper(0), sq(5.0, 0.0, 10.0), None, st(1));
        let chained = b.add_polygon(
            "chained",
            Layer::Copper(0),
            sq(14.0, 0.0, 10.0),
            None,
            st(2),
        );
        let far = b.add_polygon("far", Layer::Copper(0), sq(100.0, 0.0, 10.0), None, st(3));
        let other = b.add_polygon("other", Layer::Copper(1), sq(5.0, 0.0, 10.0), None, st(4));
        let board = b.build();
        // `a` changed: `first` is poured before it and stays; `chained` overlaps `a`; `far` and the other layer do not
        assert_eq!(
            repour_set(&board, &[a], Rect::EMPTY),
            vec![a, chained],
            "first = {first:?}, far = {far:?}, other = {other:?}"
        );
        // the area the outline left counts too: `a` used to reach the far pour
        let old = outline_box(&sq(5.0, 0.0, 100.0));
        assert_eq!(repour_set(&board, &[a], old), vec![a, chained, far]);
        assert_eq!(
            repour_set(&board, &[first], Rect::EMPTY),
            vec![first, a, chained]
        );
    }

    /// Repour Selected as measured (Q-438): a 400 × 300 mil pour with the lower pour index and a 400 × 100 one,
    /// overlapping by 100 × 100, both whole before. The selected ones follow the index among themselves and give way
    /// to the copper of the other one, whatever its index; the other one stays as it is.
    #[test]
    fn repour_selected_gives_way_to_the_copper_of_the_others() {
        for one_net in [true, false] {
            let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
            let gap = tr_model::units::mil(10.0);
            b.add_rule(
                "gap",
                1,
                tr_model::Scope::All,
                tr_model::Scope::All,
                tr_model::RuleKind::Clearance { gap },
            );
            let gnd = b.net("GND");
            let nets = [gnd, if one_net { gnd } else { b.net("VCC") }];
            let mut add = |name: &str, i: usize, c: [f64; 4], index| {
                let mut set = PourSettings {
                    priority: index,
                    remove_dead_copper: false,
                    ..Default::default()
                };
                set.set_pour_over(tr_model::PourOver::Nothing);
                let (x0, y0) = (tr_model::units::mil(c[0]), tr_model::units::mil(c[1]));
                let (x1, y1) = (tr_model::units::mil(c[2]), tr_model::units::mil(c[3]));
                let o = Contour::rect(Rect::new(Point::new(x0, y0), Point::new(x1, y1)));
                let whole = vec![tr_model::Shape::new(o.clone())];
                let id = b.add_polygon(name, Layer::Copper(0), o, Some(nets[i]), set);
                b.polygon_mut(id).unwrap().fill = Some(whole);
                id
            };
            let large = add("large", 0, [0.0, 0.0, 400.0, 300.0], 3);
            let small = add("small", 1, [300.0, 100.0, 700.0, 200.0], 4);
            let board = b.build();
            let mil2 = |b: &Board, id| {
                let ring = |c: &Contour| c.signed_area().abs();
                let of =
                    |s: &tr_model::Shape| ring(&s.outer) - s.holes.iter().map(ring).sum::<f64>();
                let fill = b.polygon(id).unwrap().fill.iter().flatten();
                fill.map(of).sum::<f64>() / (tr_model::units::mil(1.0) as f64).powi(2)
            };
            for (ids, want) in [
                (vec![large, small], [120000.0, 28980.0]),
                (vec![small], [120000.0, 28980.0]),
                (vec![large], [106782.0, 40000.0]),
            ] {
                let (out, n) = crate::repour(&board, Some(&ids));
                assert_eq!(n, ids.len());
                for (id, want) in [(large, want[0]), (small, want[1])] {
                    let got = mil2(&out, id);
                    assert!((got - want).abs() < 60.0, "{ids:?}: {got}, measured {want}");
                    // the pour order of the board itself stays
                    let index = |b: &Board| b.polygon(id).unwrap().settings.priority;
                    assert_eq!(index(&out), index(&board));
                }
            }
        }
    }

    /// A pour turned while it is moved: about the centre of its outline box; L goes to the other side mirrored.
    #[test]
    fn turned_rotates_mirrors_and_flips() {
        let mut b = BoardBuilder::new(4, tr_model::units::mm(1.6));
        let c = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(20.0, 0.0),
            Point::mm(20.0, 10.0),
        ]);
        let id = b.add_polygon(
            "p",
            Layer::Copper(1),
            c.clone(),
            None,
            PourSettings::default(),
        );
        let board = b.build();
        let p = board.polygon(id).unwrap();
        let near = |a: Point, x: f64, y: f64| (a - Point::mm(x, y)).len() < 2000.0;
        let pts = |c: &Contour| c.vertices.iter().map(|v| v.p).collect::<Vec<_>>();
        // centre (10, 5): 90° counter-clockwise takes (0,0) to (15,-5)
        let (r, l) = turned(&board, p, Turn::Ccw);
        assert!(near(r.vertices[0].p, 15.0, -5.0), "{:?}", pts(&r));
        assert_eq!(l, Layer::Copper(1));
        let (r, _) = turned(&board, p, Turn::Cw);
        assert!(near(r.vertices[0].p, 5.0, 15.0), "{:?}", pts(&r));
        let (r, _) = turned(&board, p, Turn::MirrorX);
        assert!(near(r.vertices[0].p, 20.0, 0.0) && near(r.vertices[2].p, 0.0, 10.0));
        let (r, _) = turned(&board, p, Turn::MirrorY);
        assert!(near(r.vertices[0].p, 0.0, 10.0) && near(r.vertices[2].p, 20.0, 0.0));
        // L: the second of four copper layers ↔ the third, mirrored left ↔ right
        let (r, l) = turned(&board, p, Turn::Flip);
        assert_eq!(l, Layer::Copper(2));
        assert!(near(r.vertices[0].p, 20.0, 0.0));
    }

    /// Auto Naming: the name follows the net and the layer; a name that already fits stays.
    #[test]
    fn auto_rename_follows_net_and_layer() {
        let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
        let gnd = b.net("GND");
        let id = b.add_polygon(
            "NONET_L01_P000",
            Layer::Copper(0),
            sq(0.0, 0.0, 10.0),
            None,
            PourSettings::default(),
        );
        auto_rename(&mut b, id);
        assert_eq!(
            b.board().polygon(id).unwrap().name,
            "NONET_L01_P000",
            "Auto Naming is off"
        );
        b.polygon_mut(id).unwrap().auto_name = true;
        auto_rename(&mut b, id);
        assert_eq!(
            b.board().polygon(id).unwrap().name,
            "NONET_L01_P000",
            "the name fits already"
        );
        b.polygon_mut(id).unwrap().net = Some(gnd);
        b.polygon_mut(id).unwrap().layer = Layer::Copper(1);
        auto_rename(&mut b, id);
        assert_eq!(b.board().polygon(id).unwrap().name, "GND_L02_P000");
    }

    /// Bring to Front = poured first on its layer (it wins the overlaps), Send to Back = poured last; the other pours
    /// keep their order, other layers are not renumbered.
    #[test]
    fn reorder_front_and_back() {
        let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
        let st = |priority| PourSettings {
            priority,
            ..Default::default()
        };
        let a = b.add_polygon("a", Layer::Copper(0), sq(0.0, 0.0, 10.0), None, st(0));
        let c = b.add_polygon("c", Layer::Copper(0), sq(5.0, 0.0, 10.0), None, st(1));
        let d = b.add_polygon("d", Layer::Copper(0), sq(9.0, 0.0, 10.0), None, st(2));
        let o = b.add_polygon("o", Layer::Copper(1), sq(0.0, 0.0, 10.0), None, st(7));
        let board = b.build();
        assert_eq!(reorder(&board, &[d], true), vec![(d, 0), (a, 1), (c, 2)]);
        assert_eq!(reorder(&board, &[a], false), vec![(c, 0), (d, 1), (a, 2)]);
        assert!(reorder(&board, &[a], true).is_empty(), "already first");
        assert!(reorder(&board, &[d], false).is_empty(), "already last");
        // the other layer: only its own numbering is made dense
        assert_eq!(reorder(&board, &[o], true), vec![(o, 0)]);
    }
}
