//! Connection lines (ratsnest) and net highlight on boards (Q-045; P-pcb-0800, P-pcb-0046, P-pcb-0121).
//!
//! Every board that is shown has a [`BoardConnections`]: the board's copper in the geometry core
//! (`tr_geom::GeomBoard` + `OnlineConn` – the touch model the Un-Routed Net check uses) and, per net that is still in
//! several pieces, the lines that would join the pieces (`tr_geom::ratsnest`, shortest tree). It follows the model
//! through the editor's change journal, and a drag in progress through the drag state: the dragged copper is put
//! into the geometry at its current place every frame, so the lines of a moved part follow the pointer and their
//! far ends jump to the nearest node at once.
//!
//! View › Connections (N, then S / H, then A / N / O; N alone opens the same commands as a menu at the pointer)
//! shows or hides the lines of all nets, one net or the nets of one component. Net and Component pick the object
//! with the next click on the board; a click on free space asks for the name (`?` or an empty name lists what the
//! board has). Right-click › Net Actions / Component Actions do the same for the selection. The switch is the net's
//! own Hide Connections (Q-093): saved with the board, one undo step per command.
//!
//! The lines take the colour of their net (the file's net colour), else the Connection Lines system colour. In
//! single-layer mode only the lines with an end on the active layer are drawn (unless View Configuration › All
//! Connections in Single Layer Mode is on). Boards with plane layers follow edits through the plane cache
//! (`tr_geom::plane::PlaneCache::update`) – only outline, rule, stack-up, net and class edits rebuild – and a drag
//! in progress moves the anti-pads / reliefs of the dragged copper in the plane copper (`update_moved`, Q-123).
//!
//! Ctrl+click on copper highlights its net: the rest of the board is dimmed and the copper of the highlighted nets
//! is drawn again on top. Shift+Ctrl+click adds or removes a net, Ctrl+click on free space, Shift+C or Esc end it.
//! The selection is not touched (Shift+click toggles it; Ctrl+click still toggles objects without a net).

use std::collections::{BTreeMap, BTreeSet};
use tr_geom::board::{GeomBoard, Obj};
use tr_geom::conn::OnlineConn;
use tr_geom::index::ObjId;
use tr_geom::plane::{PlaneCache, PlaneOpts};
use tr_geom::ratsnest::{self, Line};
use tr_model::{Board, ComponentId, NetId, ObjKind, ObjectId, Point};

/// Nets whose Hide Connections switch is on.
fn hidden_of(b: &Board) -> BTreeSet<NetId> {
    b.nets()
        .iter()
        .filter(|n| n.hide_connections)
        .map(|n| n.id)
        .collect()
}

/// What plane copper depends on besides the objects the journal names: an edit of any of it rebuilds the plane
/// cache ([`PlaneCache::update`] covers moved / added / removed / re-netted objects only).
#[derive(PartialEq)]
struct PlaneTag {
    rules: tr_model::Store<tr_model::Rule>,
    stackup: tr_model::Stackup,
    defaults: tr_model::Defaults,
    /// (id, name): a plane names its net by name in the stack-up
    nets: Vec<(NetId, String)>,
    classes: tr_model::Store<tr_model::NetClass>,
    shape: tr_model::BoardShape,
    keepouts: usize,
}

impl PlaneTag {
    fn of(b: &Board) -> PlaneTag {
        PlaneTag {
            rules: b.rules().clone(),
            stackup: b.stackup().clone(),
            defaults: *b.defaults(),
            nets: b.nets().iter().map(|n| (n.id, n.name.clone())).collect(),
            classes: b.net_classes().clone(),
            shape: b.shape().clone(),
            keepouts: b.keepouts().len(),
        }
    }
}

/// The drag the geometry currently shows.
struct Live {
    ids: Vec<ObjectId>,
    delta: Point,
    /// The dragged copper as the model has it.
    originals: Vec<Obj>,
}

impl Live {
    /// The dragged copper as model ids (plane cuts are made per model object).
    fn model_ids(&self) -> Vec<ObjectId> {
        self.originals.iter().map(|o| ObjectId(o.id)).collect()
    }
}

/// What tells a reloaded board from the one the state was built for when the revision is the same.
type Fingerprint = (u64, usize, usize, usize, usize, usize);

fn fingerprint(b: &Board) -> Fingerprint {
    (
        b.next_id(),
        b.pads().len(),
        b.tracks().len(),
        b.arcs().len(),
        b.vias().len(),
        b.nets().len(),
    )
}

/// Connection lines and net highlight of one loaded board (session state).
pub struct BoardConnections {
    geom: GeomBoard,
    conn: OnlineConn,
    /// `BoardEditor::revision` the geometry is current for.
    revision: u64,
    fp: Fingerprint,
    /// Plane copper of the board's plane layers (empty without plane layers), updated with the journal.
    planes: PlaneCache,
    /// What the plane cache was built for (None without plane layers).
    plane_tag: Option<PlaneTag>,
    lines: BTreeMap<NetId, Vec<Line>>,
    live: Option<Live>,
    /// Nets whose connection lines are hidden (the nets' Hide Connections switch, as of `revision`).
    hidden: BTreeSet<NetId>,
    /// Q-483: nets coloured in the schematic; their lines have that colour.
    pub(crate) net_colours: BTreeMap<NetId, egui::Color32>,
    /// Highlighted nets (Ctrl+click).
    highlight: BTreeSet<NetId>,
    /// The bright copper of the highlighted nets: (revision, nets) it was tessellated for.
    hl_scene: Option<(u64, BTreeSet<NetId>, tr_render::board::BoardScene)>,
    /// Frames in which a drag moved the lines (grows only; tests and ui-scripts read it).
    pub live_frames: u64,
    /// Model changes taken by a rebuild instead of the journal (tests).
    pub rebuilds: u64,
    /// Journal steps that updated the plane cache in place (tests).
    pub plane_updates: u64,
    /// Drag frames that moved the cuts of the dragged copper in the plane copper (Q-123; tests).
    pub plane_live: u64,
    /// What the plane layers are computed without, because it lies too far from the origin ([`tr_geom::reach`]).
    left_out: Option<String>,
    /// The `left_out` the user has read.
    left_out_told: Option<String>,
}

/// The copper objects a drag of `ids` moves: a component with everything it owns, a pad with its custom shape
/// regions, any other primitive alone. Polygons stay (a move leaves their pour where it is).
fn dragged_copper(board: &Board, ids: &[ObjectId]) -> Vec<ObjId> {
    let mut out: Vec<ObjId> = Vec::new();
    for id in ids {
        match board.kind_of(*id) {
            Some(ObjKind::Component) => {
                let c = Some(ComponentId(id.0));
                out.extend(
                    board
                        .pads()
                        .iter()
                        .filter(|x| x.component == c)
                        .map(|x| x.id.0),
                );
                out.extend(
                    board
                        .tracks()
                        .iter()
                        .filter(|x| x.component == c)
                        .map(|x| x.id.0),
                );
                out.extend(
                    board
                        .arcs()
                        .iter()
                        .filter(|x| x.component == c)
                        .map(|x| x.id.0),
                );
                out.extend(
                    board
                        .fills()
                        .iter()
                        .filter(|x| x.component == c)
                        .map(|x| x.id.0),
                );
                out.extend(
                    board
                        .regions()
                        .iter()
                        .filter(|x| x.component == c)
                        .map(|x| x.id.0),
                );
            }
            Some(ObjKind::Polygon) | None => {}
            Some(_) => {
                out.push(id.0);
                out.extend(
                    tr_geom::model::linked_ids(board, *id)
                        .into_iter()
                        .map(|l| l.0),
                );
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

impl BoardConnections {
    /// Build for the editor's board as it is now.
    pub fn new(ed: &tr_edit::BoardEditor) -> BoardConnections {
        let (near, left_out) = tr_geom::reach::plane_board(&ed.board);
        let board = &*near;
        let (geom, planes) = tr_geom::model::from_model_planes(board, PlaneOpts::default());
        let conn = OnlineConn::full(&geom);
        let lines = ratsnest::all_lines(&geom, &conn);
        let plane_tag = (!planes.is_empty()).then(|| PlaneTag::of(board));
        BoardConnections {
            geom,
            conn,
            revision: ed.revision,
            fp: fingerprint(&ed.board),
            planes,
            plane_tag,
            lines,
            live: None,
            hidden: hidden_of(board),
            highlight: BTreeSet::new(),
            hl_scene: None,
            net_colours: BTreeMap::new(),
            live_frames: 0,
            rebuilds: 0,
            plane_updates: 0,
            plane_live: 0,
            left_out,
            left_out_told: None,
        }
    }

    fn rebuild(&mut self, ed: &tr_edit::BoardEditor) {
        let fresh = BoardConnections::new(ed);
        self.geom = fresh.geom;
        self.conn = fresh.conn;
        self.lines = fresh.lines;
        self.fp = fresh.fp;
        self.planes = fresh.planes;
        self.plane_tag = fresh.plane_tag;
        self.left_out = fresh.left_out;
        self.hidden = fresh.hidden;
        self.revision = ed.revision;
        self.live = None;
        self.rebuilds += 1;
        // nets that no longer exist leave the highlight
        let board = &ed.board;
        self.highlight.retain(|n| board.net(*n).is_some());
    }

    /// Can the plane cache follow the journal (no plane layers, or nothing it depends on besides objects changed)?
    fn planes_follow(&self, board: &Board) -> bool {
        match &self.plane_tag {
            None => tr_geom::plane::plane_mask(board) == 0,
            Some(_) => self.planes_follow_drag(board) && tr_geom::reach::board_in_reach(board),
        }
    }

    /// The same during a drag: the board was looked at when its last edit was taken over.
    fn planes_follow_drag(&self, board: &Board) -> bool {
        let same = |t: &PlaneTag| *t == PlaneTag::of(board);
        self.left_out.is_none() && self.plane_tag.as_ref().is_some_and(same)
    }

    /// A message about what the connection lines of board `doc` do not know, once each time it changes.
    pub fn left_out_news(&mut self, doc: &str) -> Option<String> {
        if self.left_out == self.left_out_told {
            return None;
        }
        self.left_out_told = self.left_out.clone();
        let what = self.left_out.as_ref()?;
        Some(format!("[Warning] Connection lines of {doc}: {what}"))
    }

    /// Bring the lines in line with the editor: model changes since the last call (journal, or a rebuild when
    /// there is none) and the drag in progress. Cheap when nothing changed. Returns true when anything was
    /// brought up to date.
    pub fn poll(&mut self, ed: &tr_edit::BoardEditor) -> bool {
        let board = &ed.board;
        let drag: Option<(Vec<ObjectId>, Point)> = ed
            .drag_state()
            .map(|(ids, d)| (ids.to_vec(), d))
            .filter(|(_, d)| *d != Point::ORIGIN);
        let mut changed: Vec<ObjId> = Vec::new();
        let mut nets: BTreeSet<NetId> = BTreeSet::new();
        let mut rebuilt = false;
        // 1. the geometry shows a drag that is over, or of other objects, or of an older model: back to the model
        let same_live = match (&self.live, &drag) {
            (Some(l), Some((ids, _))) => l.ids == *ids && self.revision == ed.revision,
            (None, _) => true,
            (Some(_), None) => false,
        };
        if !same_live {
            if let Some(l) = self.live.take() {
                // the plane copper goes back to the model's places (an edit of the drop follows in step 2)
                if !self.planes.is_empty() && l.delta != Point::ORIGIN && self.planes_follow(board)
                {
                    self.planes.update(&mut self.geom, board, &l.model_ids());
                    let pc = self.planes.changes();
                    changed.extend(pc.replaced.iter().copied());
                    changed.extend(pc.regions.iter().map(|r| r.0));
                }
                for o in l.originals {
                    changed.push(o.id);
                    nets.extend(o.net);
                    self.geom.upsert(o);
                }
            }
        }
        // 2. the model changed
        let reloaded = self.revision == ed.revision && self.fp != fingerprint(board);
        let mut switches = false;
        if self.revision != ed.revision || reloaded {
            let journal = ed
                .changes_since(self.revision)
                .filter(|_| !reloaded && self.planes_follow(board));
            match journal {
                Some(ch) => {
                    let ids = tr_geom::model::changed_ids_linked(board, &ch);
                    tr_geom::model::sync_changes(&mut self.geom, board, &ch);
                    changed.extend(ids.iter().map(|(id, _)| id.0));
                    if !self.planes.is_empty() {
                        // plane pieces split, merged, grown or cut by the edit are re-joined like edited objects
                        let model_ids: Vec<ObjectId> = ids.iter().map(|(id, _)| *id).collect();
                        self.planes.update(&mut self.geom, board, &model_ids);
                        let pc = self.planes.changes();
                        changed.extend(pc.replaced.iter().copied());
                        changed.extend(pc.regions.iter().map(|r| r.0));
                        self.plane_updates += 1;
                    }
                    self.revision = ed.revision;
                    self.fp = fingerprint(board);
                    let h = hidden_of(board);
                    switches = h != self.hidden;
                    self.hidden = h;
                }
                None => {
                    self.rebuild(ed);
                    changed.clear();
                    nets.clear();
                    rebuilt = true;
                }
            }
        }
        // 3. the drag in progress
        if let Some((ids, d)) = drag {
            if self.live.is_none() {
                let originals: Vec<Obj> = dragged_copper(board, &ids)
                    .into_iter()
                    .filter_map(|id| self.geom.get(id).cloned())
                    .collect();
                self.live = Some(Live {
                    ids,
                    delta: Point::ORIGIN,
                    originals,
                });
            }
            // plane copper cannot be cut by what is dragged out of the range: it waits for the drop
            let near = |o: &Obj| {
                let b = o.translated(d.x, d.y).bbox();
                tr_geom::reach::in_reach(tr_model::Rect::new(b.min, b.max))
            };
            let follow = !self.planes.is_empty()
                && self.planes_follow_drag(board)
                && self.live.iter().flat_map(|l| &l.originals).all(near);
            let l = self.live.as_mut().expect("set above");
            if l.delta != d {
                for o in &l.originals {
                    self.geom.upsert(o.translated(d.x, d.y));
                    changed.push(o.id);
                    nets.extend(o.net);
                }
                l.delta = d;
                self.live_frames += 1;
                // Q-123: anti-pads and reliefs of the dragged pads / vias move with them, so plane pieces split
                // or joined by the drag change their lines at once (plane copper that changes takes part in the
                // line update like the moved objects)
                if follow {
                    let ids = l.model_ids();
                    self.planes
                        .update_moved(&mut self.geom, board, &ids, d.x, d.y);
                    let pc = self.planes.changes();
                    changed.extend(pc.replaced.iter().copied());
                    changed.extend(pc.regions.iter().map(|r| r.0));
                    self.plane_live += 1;
                }
            }
        }
        if changed.is_empty() {
            return rebuilt || switches;
        }
        changed.sort_unstable();
        changed.dedup();
        nets.extend(self.conn.update(&self.geom, &changed));
        nets.extend(
            changed
                .iter()
                .filter_map(|id| self.geom.get(*id).and_then(|o| o.net)),
        );
        for n in nets {
            let l = ratsnest::net_lines(&self.geom, &self.conn, n);
            if l.is_empty() {
                self.lines.remove(&n);
            } else {
                self.lines.insert(n, l);
            }
        }
        true
    }

    /// All connection lines by net (hidden nets included).
    pub fn lines(&self) -> &BTreeMap<NetId, Vec<Line>> {
        &self.lines
    }
    /// Does net `net` show its connection lines (its Hide Connections switch is off)?
    pub fn visible(&self, net: NetId) -> bool {
        !self.hidden.contains(&net)
    }
    /// Nets whose lines are hidden.
    pub fn hidden_nets(&self) -> &BTreeSet<NetId> {
        &self.hidden
    }
    /// Lines of the nets that are shown.
    pub fn visible_lines(&self) -> impl Iterator<Item = &Line> {
        self.lines
            .iter()
            .filter(|(n, _)| self.visible(**n))
            .flat_map(|(_, l)| l.iter())
    }
    /// Does line `l` start or end on copper layer `layer` (copper index; single-layer mode)?
    pub fn touches_layer(&self, l: &Line, layer: u8) -> bool {
        [l.obj_a, l.obj_b].iter().any(|id| {
            self.geom
                .get(*id)
                .is_some_and(|o| o.layers().has(layer as tr_geom::index::LayerId))
        })
    }
    /// Number of connections left to route (all nets).
    pub fn total(&self) -> usize {
        self.lines.values().map(|l| l.len()).sum()
    }
    /// Number of connections whose net is hidden.
    pub fn hidden_count(&self) -> usize {
        self.lines
            .iter()
            .filter(|(n, _)| !self.visible(**n))
            .map(|(_, l)| l.len())
            .sum()
    }
    /// Is a drag shown in the lines right now?
    pub fn live(&self) -> bool {
        self.live.is_some()
    }
    /// Q-371 (Select Connected Copper, P-pcb-0003): the board objects of the copper piece `seed` belongs to – all
    /// copper reached from it through touching copper (the graph of [`OnlineConn`], which crosses shorts and
    /// goes through plane copper), ascending by id. A pad of a component is listed on its own, never its component
    /// (measured, Q-394); the other copper of a footprint carries the connection but is not listed, the second
    /// value counts it. Empty when `seed` is no copper object.
    pub fn connected_copper(&self, board: &Board, seed: ObjectId) -> (Vec<ObjectId>, usize) {
        if self.geom.get(seed.0).is_none() {
            return (Vec::new(), 0);
        }
        let mut seen: BTreeSet<ObjId> = BTreeSet::from([seed.0]);
        let mut todo = vec![seed.0];
        while let Some(x) = todo.pop() {
            for n in self.conn.neighbours(x) {
                if seen.insert(*n) {
                    todo.push(*n);
                }
            }
        }
        let mut ids = Vec::new();
        let mut owned = 0;
        for g in seen {
            let id = ObjectId(g);
            let of_part = match board.kind_of(id) {
                // plane copper and other geometry without a board object
                None | Some(ObjKind::Component) => continue,
                Some(ObjKind::Track) => board
                    .track(tr_model::TrackId(g))
                    .is_some_and(|x| x.component.is_some()),
                Some(ObjKind::Arc) => board
                    .arc(tr_model::ArcId(g))
                    .is_some_and(|x| x.component.is_some()),
                Some(ObjKind::Via) => board
                    .via(tr_model::ViaId(g))
                    .is_some_and(|x| x.component.is_some()),
                Some(ObjKind::Fill) => board
                    .fill(tr_model::FillId(g))
                    .is_some_and(|x| x.component.is_some()),
                Some(ObjKind::Region) => board
                    .region(tr_model::RegionId(g))
                    .is_some_and(|x| x.component.is_some()),
                Some(_) => false,
            };
            if of_part {
                owned += 1;
            } else {
                ids.push(id);
            }
        }
        (ids, owned)
    }

    /// Q-371 / Q-394: one click of Select Connected Copper at `at` – the new selection and the Messages line. A
    /// click beside copper or on the copper of a pour finds nothing, the new selection is empty. `allow` = Selection
    /// Filter and a masked filter result.
    pub fn select_connected_click(
        &self,
        board: &Board,
        at: Point,
        tol: i64,
        current: Option<tr_model::Layer>,
        visible: &dyn Fn(tr_model::Layer) -> bool,
        allow: &dyn Fn(ObjectId) -> bool,
    ) -> (Vec<ObjectId>, String) {
        let Some(seed) = copper_under(self, board, at, tol, current, visible) else {
            let what = if tr_render::board_pick::polygons_at(board, at, visible).is_empty() {
                "no copper under the click"
            } else {
                "only a polygon pour under the click"
            };
            let t = format!(
                "Select Connected Copper: {what} – click a track, arc, pad, via or fill (Esc ends)"
            );
            return (Vec::new(), t);
        };
        let (ids, owned) = self.connected_copper(board, seed);
        let found = ids.len();
        let ids: Vec<ObjectId> = ids.into_iter().filter(|id| allow(*id)).collect();
        let msg = connected_copper_message(ids.len(), found - ids.len(), owned, false);
        (ids, msg)
    }

    /// Q-371 (right-click › Select Connected Copper): the selection `sel` plus the copper piece of each of its
    /// copper objects (every piece once), and the Messages line.
    pub fn grow_selection(
        &self,
        board: &Board,
        sel: &[ObjectId],
        allow: &dyn Fn(ObjectId) -> bool,
    ) -> (Vec<ObjectId>, String) {
        let mut ids: Vec<ObjectId> = sel.to_vec();
        let (mut found, mut owned) = (0, 0);
        let mut done: BTreeSet<ObjectId> = BTreeSet::new();
        for s in sel {
            let (piece, o) = self.connected_copper(board, *s);
            // no copper (a component), or a piece an earlier selected object already brought
            if piece.first().is_none_or(|x| done.contains(x)) {
                continue;
            }
            done.extend(piece.iter().copied());
            owned += o;
            for x in piece {
                if !ids.contains(&x) {
                    found += 1;
                    if allow(x) {
                        ids.push(x);
                    }
                }
            }
        }
        let added = ids.len() - sel.len();
        (
            ids,
            connected_copper_message(added, found - added, owned, true),
        )
    }

    /// Q-372 (Select Physical Connection, P-pcb-0004): the free tracks, arcs and vias that route the connection
    /// `seed` is part of – everything reached from it through touching free tracks / arcs / vias, ascending by id.
    /// Pads end the connection and are not listed: the walk does not go on from one object to the next where both
    /// end in the same pad (the routing that leaves the pad on its other side is another connection). Copper of
    /// components, fills, regions and pours is not walked through. `single_layer`: only tracks and arcs on the
    /// layer of `seed` – a via (the layer change) ends the walk too. Empty when `seed` is not such an object.
    pub fn physical_connection(
        &self,
        board: &Board,
        seed: ObjectId,
        single_layer: bool,
    ) -> Vec<ObjectId> {
        let Some(l0) = routing_layer(board, seed) else {
            return Vec::new();
        };
        if self.geom.get(seed.0).is_none() || (single_layer && l0.is_none()) {
            return Vec::new();
        }
        let is_pad = |g: &ObjId| board.kind_of(ObjectId(*g)) == Some(ObjKind::Pad);
        // the pads among the neighbours of `x` that an end of `x` lies in
        let end_pads = |x: ObjId| -> Vec<ObjId> {
            let ends = routing_ends(board, ObjectId(x));
            self.conn
                .neighbours(x)
                .iter()
                .filter(|g| is_pad(g))
                .filter(|g| {
                    ends.iter().any(|e| {
                        tr_render::board_pick::pad_at(board, *e, 0, None)
                            .is_some_and(|p| p.id.0 == **g)
                    })
                })
                .copied()
                .collect()
        };
        let mut seen: BTreeSet<ObjId> = BTreeSet::from([seed.0]);
        let mut todo = vec![seed.0];
        while let Some(x) = todo.pop() {
            let px = end_pads(x);
            for n in self.conn.neighbours(x) {
                let Some(l) = routing_layer(board, ObjectId(*n)) else {
                    continue;
                };
                if seen.contains(n) || (single_layer && l != l0) {
                    continue;
                }
                if !px.is_empty() && end_pads(*n).iter().any(|g| px.contains(g)) {
                    continue;
                }
                seen.insert(*n);
                todo.push(*n);
            }
        }
        seen.into_iter().map(ObjectId).collect()
    }

    /// Q-371 / Q-372: one click of a copper selection command (`cmd.copper_select()`) at `at` – the new selection
    /// (None: nothing the command takes is under the click, the selection stays) and the Messages line.
    #[allow(clippy::too_many_arguments)]
    pub fn select_click(
        &self,
        cmd: crate::PickCmd,
        board: &Board,
        at: Point,
        tol: i64,
        current: Option<tr_model::Layer>,
        visible: &dyn Fn(tr_model::Layer) -> bool,
        allow: &dyn Fn(ObjectId) -> bool,
    ) -> (Option<Vec<ObjectId>>, String) {
        let crate::PickCmd::SelectPhysicalConnection { single_layer } = cmd else {
            let (ids, msg) = self.select_connected_click(board, at, tol, current, visible, allow);
            return (Some(ids), msg);
        };
        let takes = |id: ObjectId| {
            self.geom.get(id.0).is_some()
                && routing_layer(board, id).is_some_and(|l| !single_layer || l.is_some())
        };
        let Some(seed) = tr_render::board_pick::pick_board_where(board, at, tol, visible, &takes)
        else {
            let what = if single_layer {
                "no track or arc under the click – a via or a pad ends the connection on a layer"
            } else {
                "no track, arc or via under the click – pads end a connection and are not selected"
            };
            return (None, format!("{}: {what} (Esc ends)", cmd.label()));
        };
        let all = self.physical_connection(board, seed, single_layer);
        let found = all.len();
        let ids: Vec<ObjectId> = all.into_iter().filter(|id| allow(*id)).collect();
        let msg = physical_message(cmd, ids.len(), found - ids.len(), false);
        (Some(ids), msg)
    }

    /// Q-371 / Q-372 (right-click › Select …): the selection `sel` plus what `cmd` selects from each of its objects.
    pub fn grow(
        &self,
        cmd: crate::PickCmd,
        board: &Board,
        sel: &[ObjectId],
        allow: &dyn Fn(ObjectId) -> bool,
    ) -> (Vec<ObjectId>, String) {
        let crate::PickCmd::SelectPhysicalConnection { single_layer } = cmd else {
            return self.grow_selection(board, sel, allow);
        };
        let mut ids: Vec<ObjectId> = sel.to_vec();
        let mut found = 0;
        let mut done: BTreeSet<ObjectId> = BTreeSet::new();
        for s in sel {
            if done.contains(s) {
                continue;
            }
            let piece = self.physical_connection(board, *s, single_layer);
            done.extend(piece.iter().copied());
            for x in piece {
                if !ids.contains(&x) {
                    found += 1;
                    if allow(x) {
                        ids.push(x);
                    }
                }
            }
        }
        let added = ids.len() - sel.len();
        (ids, physical_message(cmd, added, found - added, true))
    }

    pub fn highlight(&self) -> &BTreeSet<NetId> {
        &self.highlight
    }
    pub fn clear_highlight(&mut self) {
        self.highlight.clear();
    }
    /// Ctrl+click: `net` = the net under the pointer (None = free space or copper without a net), `add` = Shift
    /// held. Returns true when the set changed.
    pub fn highlight_click(&mut self, net: Option<NetId>, add: bool) -> bool {
        let before = self.highlight.clone();
        match (net, add) {
            (Some(n), true) => {
                if !self.highlight.remove(&n) {
                    self.highlight.insert(n);
                }
            }
            (Some(n), false) => self.highlight = BTreeSet::from([n]),
            (None, true) => {}
            (None, false) => self.highlight.clear(),
        }
        before != self.highlight
    }

    /// Show / hide the lines of `nets` (the nets' Hide Connections switch) as ONE undo step of `ed`, then bring
    /// the state up to date. Returns the number of nets whose switch changed (0 = no undo step).
    pub fn set_nets(
        &mut self,
        ed: &mut tr_edit::BoardEditor,
        nets: &BTreeSet<NetId>,
        show: bool,
    ) -> usize {
        let todo: Vec<NetId> = nets
            .iter()
            .copied()
            .filter(|n| ed.board.net(*n).is_some_and(|x| x.hide_connections == show))
            .collect();
        if !todo.is_empty() {
            let label = if show {
                "Show Connections"
            } else {
                "Hide Connections"
            };
            ed.edit_with(label, |b| {
                for n in &todo {
                    if let Some(x) = b.net_mut(*n) {
                        x.hide_connections = !show;
                    }
                }
            });
        }
        self.poll(ed);
        todo.len()
    }
}

/// Every net with a pad on component `c`.
pub fn component_nets(board: &Board, c: ComponentId) -> BTreeSet<NetId> {
    board.pads_of(c).filter_map(|p| p.net).collect()
}

/// The nets of the selected primitives (pads, tracks, vias … – Net Actions) and the nets of the selected components
/// (Component Actions).
pub fn selection_nets(board: &Board, sel: &[ObjectId]) -> (BTreeSet<NetId>, BTreeSet<NetId>) {
    let mut prims = BTreeSet::new();
    let mut comps = BTreeSet::new();
    for id in sel {
        match board.kind_of(*id) {
            Some(ObjKind::Component) => comps.extend(component_nets(board, ComponentId(id.0))),
            _ => prims.extend(tr_geom::model::copper_ref(board, *id).and_then(|c| c.net())),
        }
    }
    (prims, comps)
}

/// A View › Connections command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Net,
    Component,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub show: bool,
    pub scope: Scope,
}

impl Cmd {
    /// Menu / status text, e.g. "Show Net".
    pub fn name(&self) -> String {
        format!(
            "{} {}",
            if self.show { "Show" } else { "Hide" },
            match self.scope {
                Scope::All => "All",
                Scope::Net => "Net",
                Scope::Component => "Component Nets",
            }
        )
    }
    /// The six commands in menu order with their accelerator keys after N.
    pub const ALL: [(Cmd, &'static str); 6] = [
        (
            Cmd {
                show: true,
                scope: Scope::All,
            },
            "N, S, A",
        ),
        (
            Cmd {
                show: true,
                scope: Scope::Net,
            },
            "N, S, N",
        ),
        (
            Cmd {
                show: true,
                scope: Scope::Component,
            },
            "N, S, O",
        ),
        (
            Cmd {
                show: false,
                scope: Scope::All,
            },
            "N, H, A",
        ),
        (
            Cmd {
                show: false,
                scope: Scope::Net,
            },
            "N, H, N",
        ),
        (
            Cmd {
                show: false,
                scope: Scope::Component,
            },
            "N, H, O",
        ),
    ];
    /// The command of an accelerator chord ("NSA" …).
    pub fn of_chord(chord: &str) -> Option<Cmd> {
        Cmd::ALL
            .iter()
            .find(|(_, keys)| keys.replace(", ", "") == chord)
            .map(|(c, _)| *c)
    }
}

/// The name prompt of a Net / Component command (a click on free space opens it).
#[derive(Clone, Debug)]
pub struct Prompt {
    pub doc: String,
    pub cmd: Cmd,
    pub text: String,
    /// The list window ("Nets Loaded" / "Components Placed") is shown instead of the text prompt.
    pub list: bool,
    pub filter: String,
    pub picked: Option<String>,
    pub error: Option<String>,
    /// The text field takes the keyboard in the next frame.
    focus: bool,
}

/// Command state shared by the menu, the board view and the prompt windows.
#[derive(Default)]
pub struct ConnUi {
    /// A Net / Component command waits for a click on board `doc`.
    pub pick: Option<(String, Cmd)>,
    pub prompt: Option<Prompt>,
}

/// What the last frame drew on a board (tests and ui-scripts).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Painted {
    /// Connection lines drawn (shown nets, inside the view).
    pub drawn: usize,
    /// Lines of shown nets left out because no end is on the active layer (single-layer mode, Q-093).
    pub off_layer: usize,
    /// Connections left to route on the board (all nets).
    pub total: usize,
    /// Of those, connections of hidden nets.
    pub hidden: usize,
    /// Highlighted nets (0 = no dimming).
    pub highlight: usize,
    /// Frames in which a drag moved the lines so far.
    pub live_frames: u64,
}

fn painted_id(doc: &str) -> egui::Id {
    egui::Id::new(("connections_painted", doc))
}

/// What the last frame drew on board `doc` (None: the board was not painted yet).
pub fn painted(ctx: &egui::Context, doc: &str) -> Option<Painted> {
    ctx.data(|d| d.get_temp::<Painted>(painted_id(doc)))
}

/// Does a segment (screen) possibly cross the rectangle? (bounding boxes)
fn near(view: egui::Rect, a: egui::Pos2, b: egui::Pos2) -> bool {
    egui::Rect::from_two_pos(a, b).expand(1.0).intersects(view)
}

/// Net of the copper under a board point: the active layer first, then any layer.
pub fn net_under(
    board: &Board,
    at: Point,
    tol: i64,
    current: Option<tr_model::Layer>,
) -> Option<NetId> {
    current
        .and_then(|l| tr_render::board_pick::net_at(board, at, tol, Some(l)))
        .or_else(|| tr_render::board_pick::net_at(board, at, tol, None))
}

/// Q-371: the copper object under a board point that Select Connected Copper starts from – a pad (also a
/// component's; the active layer first), else the first free copper primitive the pick order gives on the visible
/// layers. Never a polygon pour (measured, Q-394). Only objects that are copper in `bc`.
pub fn copper_under(
    bc: &BoardConnections,
    board: &Board,
    at: Point,
    tol: i64,
    current: Option<tr_model::Layer>,
    visible: &dyn Fn(tr_model::Layer) -> bool,
) -> Option<ObjectId> {
    let has = |id: ObjectId| bc.geom.get(id.0).is_some();
    let pad = |l: Option<tr_model::Layer>| {
        tr_render::board_pick::pad_at(board, at, tol, l)
            .map(|p| ObjectId::from(p.id))
            .filter(|id| has(*id))
    };
    current
        .and_then(|l| pad(Some(l)))
        .or_else(|| pad(None))
        .or_else(|| {
            tr_render::board_pick::pick_board_where(board, at, tol, visible, &|id| {
                has(id) && board.kind_of(id) != Some(ObjKind::Polygon)
            })
        })
}

/// Q-394: the Messages line of a move that leaves objects behind (`BoardEditor::movable`) – pads selected without their
/// component stay in the footprint, so do its strings on a KiCad board, a free 3D body cannot be moved yet (Q-473). `None` when everything selected moves.
pub(crate) fn pads_stay_message(ed: &tr_edit::BoardEditor, sel: &[ObjectId]) -> Option<String> {
    let left = ed.left_behind(sel);
    let count = |kind| {
        let of_kind = |id: &&ObjectId| ed.board.kind_of(**id) == Some(kind);
        left.iter().filter(of_kind).count()
    };
    let (pads, texts, bodies) = (
        count(ObjKind::Pad),
        count(ObjKind::Text),
        count(ObjKind::Body),
    );
    let mut parts = Vec::new();
    if pads > 0 {
        parts.push(format!(
            "{pads} pad(s) of components not moved – a pad moves with its component, select that"
        ));
    }
    if texts > 0 {
        let why = if ed.strings_stay() {
            "moving one alone cannot be saved to a KiCad file yet"
        } else {
            "it moves with its component"
        };
        parts.push(format!(
            "{texts} text(s) of components not moved – {why}, select the component"
        ));
    }
    if bodies > 0 {
        let word = if bodies == 1 { "body" } else { "bodies" };
        parts.push(format!(
            "{bodies} free 3D {word} not moved – moving a 3D body without a component is not supported yet"
        ));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Q-371: the Messages line of one Select Connected Copper click – `selected` objects, `filtered` more kept out by
/// the Selection Filter / a masked filter result, `owned` tracks, arcs, fills … of footprints in the piece.
pub fn connected_copper_message(
    selected: usize,
    filtered: usize,
    owned: usize,
    grow: bool,
) -> String {
    let what = if grow {
        "added to the selection"
    } else {
        "selected"
    };
    let mut t = format!("Select Connected Copper: {selected} object(s) {what}");
    if owned > 0 {
        t.push_str(&format!(
            "; {owned} track(s) / fill(s) of footprints connect them and are not selected"
        ));
    }
    if filtered > 0 {
        t.push_str(&format!(
            "; {filtered} more left out by the Selection Filter or the active filter"
        ));
    }
    if !grow {
        t.push_str(" (click again, Esc ends)");
    }
    t
}

/// Q-372: is `id` routing a physical connection is made of – a free track or arc (`Some(Some(layer))`; not a
/// lattice track of a pour) or a free via (`Some(None)`)? `None` for everything else.
pub fn routing_layer(board: &Board, id: ObjectId) -> Option<Option<tr_model::Layer>> {
    match board.kind_of(id)? {
        ObjKind::Track => board
            .track(tr_model::TrackId(id.0))
            .filter(|t| t.component.is_none() && t.pour.is_none())
            .map(|t| Some(t.layer)),
        ObjKind::Arc => board
            .arc(tr_model::ArcId(id.0))
            .filter(|a| a.component.is_none())
            .map(|a| Some(a.layer)),
        ObjKind::Via => board
            .via(tr_model::ViaId(id.0))
            .filter(|v| v.component.is_none())
            .map(|_| None),
        _ => None,
    }
}

/// Q-372: the end points of a track or arc, the centre of a via.
fn routing_ends(board: &Board, id: ObjectId) -> Vec<Point> {
    if let Some(t) = board.track(tr_model::TrackId(id.0)) {
        vec![t.start, t.end]
    } else if let Some(a) = board.arc(tr_model::ArcId(id.0)) {
        vec![a.start_point(), a.end_point()]
    } else if let Some(v) = board.via(tr_model::ViaId(id.0)) {
        vec![v.position]
    } else {
        Vec::new()
    }
}

/// Q-372: the Messages line of one Select Physical Connection (Single Layer) click / right-click entry.
pub fn physical_message(
    cmd: crate::PickCmd,
    selected: usize,
    filtered: usize,
    grow: bool,
) -> String {
    let what = if grow {
        "added to the selection"
    } else {
        "selected"
    };
    let mut t = format!("{}: {selected} object(s) {what}", cmd.label());
    if filtered > 0 {
        t.push_str(&format!(
            "; {filtered} more left out by the Selection Filter or the active filter"
        ));
    }
    if !grow {
        t.push_str(" (click again, Esc ends)");
    }
    t
}

/// Q-371 / Q-372: the three copper selection commands of Edit › Select (menu order) with menu text and hover text.
const COPPER_SELECT: [(crate::PickCmd, &str, &str); 3] = [
    (
        crate::PickCmd::SelectConnectedCopper,
        "Connected Copper  Ctrl+H",
        "Click a track, arc, pad, via or fill: all copper connected to it is selected. Shift+click adds. Esc ends.",
    ),
    (
        crate::PickCmd::SelectPhysicalConnection { single_layer: false },
        "Physical Connection",
        "Click a track, arc or via: the tracks, arcs and vias of its connection from pad to pad are selected (the pads are not). Esc ends.",
    ),
    (
        crate::PickCmd::SelectPhysicalConnection { single_layer: true },
        "Physical Connection Single Layer",
        "Click a track or arc: the tracks and arcs of its connection on that layer are selected, up to the next via or pad. Esc ends.",
    ),
];

impl crate::PickCmd {
    /// Q-371 / Q-372: a board command of Edit › Select that selects copper click after click.
    pub fn copper_select(self) -> bool {
        COPPER_SELECT.iter().any(|(c, ..)| *c == self)
    }
    /// Name in Messages (`label`) of a copper selection command.
    pub(crate) fn copper_label(self) -> &'static str {
        match self {
            crate::PickCmd::SelectPhysicalConnection {
                single_layer: false,
            } => "Select Physical Connection",
            crate::PickCmd::SelectPhysicalConnection { single_layer: true } => {
                "Select Physical Connection Single Layer"
            }
            _ => "Select Connected Copper",
        }
    }
    /// What the next click is for (`prompt`) of a copper selection command.
    pub(crate) fn copper_prompt(self) -> &'static str {
        match self {
            crate::PickCmd::SelectPhysicalConnection { single_layer: false } => {
                "click a track, arc or via – the routing of its connection from pad to pad is selected (the pads are not); the next click starts again"
            }
            crate::PickCmd::SelectPhysicalConnection { single_layer: true } => {
                "click a track or arc – the routing of its connection on that layer is selected, up to the next via or pad; the next click starts again"
            }
            _ => "choose an object on signal layers (track, arc, pad, via or fill) – the copper connected to it is selected; the next click starts again, Shift+click adds",
        }
    }
}

/// Q-371 / Q-372 (desktop-ux-review D5): the right-click entries of selected copper – the chosen command grows the
/// selection at once.
pub fn grow_menu(ui: &mut egui::Ui) -> Option<crate::PickCmd> {
    let mut out = None;
    for (cmd, _, _) in COPPER_SELECT {
        let tip = match cmd {
            crate::PickCmd::SelectPhysicalConnection { single_layer: false } => {
                "Add the tracks, arcs and vias that route the selected tracks from pad to pad (Edit › Select › Physical Connection does it per click)."
            }
            crate::PickCmd::SelectPhysicalConnection { single_layer: true } => {
                "Add the tracks and arcs that continue the selected tracks on their layer, up to the next via or pad (Edit › Select › Physical Connection Single Layer does it per click)."
            }
            _ => "Add all copper connected to the selected copper to the selection (Edit › Select › Connected Copper, Ctrl+H, does it per click).",
        };
        if ui.button(cmd.label()).on_hover_text(tip).clicked() {
            out = Some(cmd);
        }
    }
    out
}

/// Component under a board point: the owner of a pad there, else the component the pointer is on.
pub fn component_under(
    board: &Board,
    at: Point,
    tol: i64,
    visible: &dyn Fn(tr_model::Layer) -> bool,
) -> Option<ComponentId> {
    if let Some(c) = tr_render::board_pick::pad_at(board, at, tol, None).and_then(|p| p.component) {
        return Some(c);
    }
    tr_render::board_pick::pick_board_where(board, at, tol, visible, &|id| {
        board.kind_of(id) == Some(ObjKind::Component)
    })
    .map(|id| ComponentId(id.0))
}

/// Apply a Net command to the net named `name` (case-insensitive). Returns the Messages line or the error.
pub fn apply_net_name(
    bc: &mut BoardConnections,
    ed: &mut tr_edit::BoardEditor,
    cmd: Cmd,
    name: &str,
) -> Result<String, String> {
    let want = name.trim();
    let (id, name) = ed
        .board
        .nets()
        .iter()
        .find(|n| n.name.eq_ignore_ascii_case(want))
        .map(|n| (n.id, n.name.clone()))
        .ok_or_else(|| format!("No net named {want} on this board"))?;
    bc.set_nets(ed, &BTreeSet::from([id]), cmd.show);
    Ok(net_message(bc, cmd, &name))
}

fn net_message(bc: &BoardConnections, cmd: Cmd, name: &str) -> String {
    format!(
        "Connection lines: net {name} {} – {}",
        if cmd.show { "shown" } else { "hidden" },
        count_text(bc)
    )
}

/// Apply a Component command to the component with designator `name` (case-insensitive).
pub fn apply_component_name(
    bc: &mut BoardConnections,
    ed: &mut tr_edit::BoardEditor,
    cmd: Cmd,
    name: &str,
) -> Result<String, String> {
    let want = name.trim();
    let (id, des) = ed
        .board
        .components()
        .iter()
        .find(|c| c.designator.eq_ignore_ascii_case(want))
        .map(|c| (c.id, c.designator.clone()))
        .ok_or_else(|| format!("No component {want} on this board"))?;
    let nets = component_nets(&ed.board, id);
    bc.set_nets(ed, &nets, cmd.show);
    Ok(component_message(bc, cmd, &des, nets.len()))
}

fn component_message(bc: &BoardConnections, cmd: Cmd, des: &str, nets: usize) -> String {
    format!(
        "Connection lines: {nets} net(s) of {des} {} – {}",
        if cmd.show { "shown" } else { "hidden" },
        count_text(bc)
    )
}

/// "3 to route" / "3 to route, 1 hidden".
pub fn count_text(bc: &BoardConnections) -> String {
    match (bc.total(), bc.hidden_count()) {
        (t, 0) => format!("{t} to route"),
        (t, h) => format!("{t} to route, {h} hidden"),
    }
}

/// A primary click on the board canvas, before the selection sees it. Returns true when the click was taken: a
/// Net / Component command was waiting for it, or Ctrl was held (net highlight).
#[allow(clippy::too_many_arguments)]
pub fn click(
    cu: &mut ConnUi,
    bc: &mut BoardConnections,
    ed: &mut tr_edit::BoardEditor,
    doc: &str,
    at: Point,
    tol: i64,
    mods: egui::Modifiers,
    visible: &dyn Fn(tr_model::Layer) -> bool,
    current: Option<tr_model::Layer>,
    messages: &mut Vec<String>,
) -> bool {
    if let Some((d, cmd)) = cu.pick.clone() {
        if d == doc {
            match cmd.scope {
                Scope::Net => match net_under(&ed.board, at, tol, current) {
                    Some(n) => {
                        bc.set_nets(ed, &BTreeSet::from([n]), cmd.show);
                        let name = ed.board.net_name(Some(n)).unwrap_or("?").to_string();
                        messages.push(net_message(bc, cmd, &name));
                    }
                    None => cu.prompt = Some(new_prompt(doc, cmd)),
                },
                Scope::Component => match component_under(&ed.board, at, tol, visible) {
                    Some(c) => {
                        let nets = component_nets(&ed.board, c);
                        bc.set_nets(ed, &nets, cmd.show);
                        let des = ed
                            .board
                            .component(c)
                            .map(|x| x.designator.clone())
                            .unwrap_or_default();
                        messages.push(component_message(bc, cmd, &des, nets.len()));
                    }
                    None => cu.prompt = Some(new_prompt(doc, cmd)),
                },
                Scope::All => {}
            }
            return true;
        }
    }
    if mods.ctrl || mods.command {
        // copper with a net: highlight it. Anything else ends a highlight; without one the click stays what it
        // was (Ctrl+click toggles objects that have no net – texts, dimensions – in the selection)
        let net = net_under(&ed.board, at, tol, current);
        if net.is_some() || !bc.highlight.is_empty() {
            bc.highlight_click(net, mods.shift);
            return true;
        }
    }
    false
}

fn new_prompt(doc: &str, cmd: Cmd) -> Prompt {
    Prompt {
        doc: doc.to_string(),
        cmd,
        text: String::new(),
        list: false,
        filter: String::new(),
        picked: None,
        error: None,
        focus: true,
    }
}

/// Draw the connection lines and the net highlight of board `doc` over its copper (after the board, before the
/// selection overlay), and handle the keys that end a pick command or the highlight while the pointer is on the
/// canvas.
#[allow(clippy::too_many_arguments)]
pub fn paint(
    ui: &egui::Ui,
    painter: &egui::Painter,
    view: &tr_render::View,
    resp: &egui::Response,
    doc: &str,
    cu: &mut ConnUi,
    bc: &mut BoardConnections,
    lb: &crate::project::LoadedBoard,
    visible: &dyn Fn(tr_model::Layer) -> bool,
    current: Option<tr_model::Layer>,
    tool_active: bool,
    look: LineLook,
) {
    let ed = &lb.ed;
    if bc.poll(ed) {
        // the status bar (drawn before the documents) shows the new count in the next frame
        ui.ctx().request_repaint();
    }
    // Esc / right-click end a pick command; Shift+C / Esc end the highlight (no tool, pointer on the board)
    let picking = cu.pick.as_ref().is_some_and(|(d, _)| d == doc);
    if resp.hovered() && !ui.ctx().egui_wants_keyboard_input() && !tool_active {
        let (esc, shift_c) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.modifiers.shift
                    && !i.modifiers.ctrl
                    && !i.modifiers.command
                    && !i.modifiers.alt
                    && i.key_pressed(egui::Key::C),
            )
        });
        if picking && cu.prompt.is_none() && (esc || resp.secondary_clicked()) {
            cu.pick = None;
        } else if !picking && (esc || shift_c) && !ed.dragging() {
            bc.clear_highlight();
        }
    }
    if picking {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    // nets that left the board (undo of an added net …) leave the highlight
    if !bc.highlight.is_empty() {
        let board = &ed.board;
        bc.highlight.retain(|n| board.net(*n).is_some());
    }
    let hl = !bc.highlight.is_empty();
    if hl {
        // dim everything, then the copper of the highlighted nets again at full colour
        painter.rect_filled(view.screen, 0.0, egui::Color32::from_black_alpha(DIM_ALPHA));
        let fresh = bc
            .hl_scene
            .as_ref()
            .is_some_and(|(r, nets, _)| *r == ed.revision && *nets == bc.highlight);
        if !fresh {
            let scene =
                tr_render::board_part::net_scene(&ed.board, lb.whole_scene(), &bc.highlight);
            bc.hl_scene = Some((ed.revision, bc.highlight.clone(), scene));
        }
        if let Some((_, _, scene)) = &bc.hl_scene {
            let mut st = tr_render::PaintStats::default();
            tr_render::board::paint_layers(painter, view, scene, visible, current, &mut st);
        }
    } else {
        bc.hl_scene = None;
    }
    // the colour of the net (the file's net colour), else the Connection Lines system colour
    let board = &ed.board;
    let mut drawn = 0usize;
    let mut off_layer = 0usize;
    let clip = view.screen.expand(2.0);
    for l in bc.visible_lines() {
        if let Some(only) = look.single_layer {
            if !only.is_some_and(|c| bc.touches_layer(l, c)) {
                off_layer += 1;
                continue;
            }
        }
        let (a, b) = (view.to_screen(l.a), view.to_screen(l.b));
        if !near(clip, a, b) {
            continue;
        }
        drawn += 1;
        let own = bc
            .net_colours
            .get(&l.net)
            .copied()
            .map(tr_render::net_colours::on_board);
        let base = own.unwrap_or_else(|| line_color(board, l.net, look.system));
        let col = if hl && !bc.highlight.contains(&l.net) {
            base.gamma_multiply(0.25)
        } else {
            base
        };
        painter.line_segment([a, b], egui::Stroke::new(1.0, col));
    }
    let p = Painted {
        drawn,
        off_layer,
        total: bc.total(),
        hidden: bc.hidden_count(),
        highlight: bc.highlight.len(),
        live_frames: bc.live_frames,
    };
    ui.ctx().data_mut(|d| d.insert_temp(painted_id(doc), p));
}

/// How the lines are drawn (View Configuration, Q-093).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineLook {
    /// Connection Lines system colour: the colour of nets without a colour of their own.
    pub system: egui::Color32,
    /// Single-layer mode without "All Connections in Single Layer Mode": only lines with an end on this copper
    /// layer are drawn (`Some(None)`: the active layer is no copper layer – no line).
    pub single_layer: Option<Option<u8>>,
}

impl Default for LineLook {
    fn default() -> Self {
        LineLook {
            system: tr_render::palette::PCB_CONNECTION,
            single_layer: None,
        }
    }
}

/// The connection-line options of View Configuration that are kept across sessions (Q-123): All Connections in
/// Single Layer Mode and the Connection Lines system colour. They belong to the view configuration, not to one
/// board: a change in the window of one board applies to every open board and to boards opened later, and with
/// [`crate::TracetiumApp::persist_conn`] on they are stored in [`CONN_PREFS_FILE`] in the per-user config folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ConnPrefs {
    pub all_connections_single: bool,
    /// RGB; `None` = the default system colour.
    pub connection_color: Option<[u8; 3]>,
}

/// File of [`ConnPrefs`] in the per-user config folder.
pub const CONN_PREFS_FILE: &str = "connections.json";

impl ConnPrefs {
    /// Read the stored options; `None` when the file is missing or broken (the defaults stay).
    pub fn load(dir: &std::path::Path) -> Option<ConnPrefs> {
        let t = std::fs::read_to_string(dir.join(CONN_PREFS_FILE)).ok()?;
        serde_json::from_str(&t).ok()
    }
    pub fn save(&self, dir: &std::path::Path) -> Result<(), String> {
        let t = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(dir.join(CONN_PREFS_FILE), t))
            .map_err(|e| {
                format!(
                    "Connection line options not saved ({}): {e}",
                    dir.join(CONN_PREFS_FILE).display()
                )
            })
    }
}

/// `#RRGGBB` → RGB (`#` optional, any case); `None` for anything else.
pub fn parse_hex(t: &str) -> Option<[u8; 3]> {
    let h = t.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// RGB → `#RRGGBB`.
pub fn hex_text([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// RefEDA colour value (0x00BBGGRR) as a colour.
pub fn refeda_color(c: u32) -> egui::Color32 {
    egui::Color32::from_rgb(
        (c & 0xff) as u8,
        ((c >> 8) & 0xff) as u8,
        ((c >> 16) & 0xff) as u8,
    )
}

/// Colour of the connection lines of `net`: the net's own colour, else `system`.
pub fn line_color(board: &Board, net: NetId, system: egui::Color32) -> egui::Color32 {
    board
        .net(net)
        .and_then(|n| n.color)
        .map_or(system, refeda_color)
}

/// The pop-up menu N opens at the pointer on a board (Q-093): the six View › Connections commands; the keys
/// S / H then A / N / O still work while it is open. Returns the command picked with the mouse.
pub fn popup_menu_ui(ui: &mut egui::Ui) -> Option<Cmd> {
    let mut out = None;
    ui.set_min_width(200.0);
    ui.label(egui::RichText::new("Connections").strong());
    for (k, (cmd, keys)) in Cmd::ALL.iter().enumerate() {
        if k == 3 {
            ui.separator();
        }
        // the last key of the accelerator, as the reference shows it in the menu (S / H already typed)
        let last = keys.rsplit(", ").next().unwrap_or("");
        if ui.button(format!("{}  ({last})", cmd.name())).clicked() {
            out = Some(*cmd);
        }
    }
    out
}

/// Black veil over the board while nets are highlighted (0 … 255).
pub const DIM_ALPHA: u8 = 185;

impl crate::TracetiumApp {
    /// Edit › Select › Connected Copper / Ctrl+H (Q-371, P-pcb-0003): the board in front waits for clicks on copper
    /// (`PickCmd::SelectConnectedCopper`). Returns false, with the reason in Messages, when no board is in front.
    pub fn start_select_connected_copper(&mut self) -> bool {
        if self.active_board.is_none() || self.active_doc != self.active_board {
            self.messages.push(
                "Select Connected Copper: open a board document first – the command selects copper on a board"
                    .to_string(),
            );
            return false;
        }
        self.start_pick(crate::PickCmd::SelectConnectedCopper)
    }

    /// Edit › Select › Physical Connection / Physical Connection Single Layer (Q-372, P-pcb-0004) and Connected
    /// Copper: the board in front waits for clicks. Returns false, with the reason in Messages, without a board.
    pub fn start_copper_select(&mut self, cmd: crate::PickCmd) -> bool {
        if self.active_board.is_none() || self.active_doc != self.active_board {
            self.messages.push(format!(
                "{}: open a board document first – the command selects copper on a board",
                cmd.label()
            ));
            return false;
        }
        self.start_pick(cmd)
    }

    /// The copper selection commands in Edit › Select: listed always, disabled with the reason off a board.
    pub(crate) fn copper_select_menu(&mut self, ui: &mut egui::Ui, board_front: bool) {
        for (cmd, text, tip) in COPPER_SELECT {
            if ui
                .add_enabled(board_front, egui::Button::new(text))
                .on_hover_text(tip)
                .on_disabled_hover_text(
                    "Open a board document – the command selects copper on a board.",
                )
                .clicked()
            {
                self.start_copper_select(cmd);
                ui.close();
            }
        }
    }

    /// The connection state of board `doc` (None until the board was shown once).
    pub fn connections(&self, doc: &str) -> Option<&BoardConnections> {
        self.project.as_ref()?.connections.get(doc)
    }

    /// The command waiting for a click on a board (document, command).
    pub fn connections_pick(&self) -> Option<(String, Cmd)> {
        self.project.as_ref()?.conn_ui.pick.clone()
    }

    /// Run a View › Connections command on the active board: Show / Hide All at once; Net and Component wait for
    /// the next click on the board.
    pub fn connections_command(&mut self, cmd: Cmd) {
        let Some(doc) = self.active_board.clone() else {
            self.messages
                .push("Connection lines: open a board first".to_string());
            return;
        };
        // a placement / routing command ends: the next click belongs to this command
        self.tool = None;
        match cmd.scope {
            Scope::All => {
                self.connections_all(&doc, cmd.show);
            }
            Scope::Net | Scope::Component => {
                if let Some(p) = self.project.as_mut() {
                    p.conn_ui.pick = Some((doc, cmd));
                }
            }
        }
    }

    /// View › Connections › Show All / Hide All on board `doc`: the Hide Connections switch of every net as one
    /// undo step. Returns the number of nets whose switch changed (0 = no undo step).
    pub fn connections_all(&mut self, doc: &str, show: bool) -> usize {
        let Some(p) = self.project.as_mut() else {
            return 0;
        };
        p.conn_ui.pick = None;
        let Some(Ok(lb)) = p.boards.get_mut(doc) else {
            return 0;
        };
        let bc = p
            .connections
            .entry(doc.to_string())
            .or_insert_with(|| BoardConnections::new(&lb.ed));
        bc.poll(&lb.ed);
        let all: BTreeSet<NetId> = lb.ed.board.nets().iter().map(|n| n.id).collect();
        let n = bc.set_nets(&mut lb.ed, &all, show);
        self.messages.push(format!(
            "Connection lines: all nets {} – {}",
            if show { "shown" } else { "hidden" },
            count_text(bc)
        ));
        n
    }

    /// The connection state of the loaded board `doc`, brought up to date with the editor (built when the board
    /// was never shown) – what the canvas draws in its next frame.
    pub fn connections_now(&mut self, doc: &str) -> Option<&BoardConnections> {
        let p = self.project.as_mut()?;
        let Some(Ok(lb)) = p.boards.get_mut(doc) else {
            return None;
        };
        let bc = p
            .connections
            .entry(doc.to_string())
            .or_insert_with(|| BoardConnections::new(&lb.ed));
        bc.poll(&lb.ed);
        Some(bc)
    }

    /// Right-click › Net Actions / Component Actions › Show Nets / Hide Nets on board `doc` (Q-093): the lines of
    /// `nets` (the nets of the selected objects / components) as one undo step.
    /// Returns the number of nets whose switch changed (0 = no undo step).
    pub fn connections_nets(&mut self, doc: &str, nets: &[NetId], show: bool, comp: bool) -> usize {
        let Some(p) = self.project.as_mut() else {
            return 0;
        };
        let Some(Ok(lb)) = p.boards.get_mut(doc) else {
            return 0;
        };
        let bc = p
            .connections
            .entry(doc.to_string())
            .or_insert_with(|| BoardConnections::new(&lb.ed));
        let set: BTreeSet<NetId> = nets.iter().copied().collect();
        let changed = bc.set_nets(&mut lb.ed, &set, show);
        let names: Vec<&str> = set
            .iter()
            .filter_map(|n| lb.ed.board.net_name(Some(*n)))
            .collect();
        self.messages.push(format!(
            "Connection lines: {} {} {} – {}",
            if comp {
                "nets of the selected components"
            } else {
                "net(s)"
            },
            names.join(", "),
            if show { "shown" } else { "hidden" },
            count_text(bc)
        ));
        changed
    }

    /// View › Connections submenu.
    pub(crate) fn connections_menu(&mut self, ui: &mut egui::Ui) {
        let board = self.active_board.is_some();
        ui.menu_button("Connections", |ui| {
            for (k, (cmd, keys)) in Cmd::ALL.iter().enumerate() {
                if k == 3 {
                    ui.separator();
                }
                if ui
                    .add_enabled(board, egui::Button::new(format!("{}  {keys}", cmd.name())))
                    .on_hover_text(match cmd.scope {
                        Scope::All => "Connection lines of every net",
                        Scope::Net => {
                            "Then click an object of the net – or free space to type its name"
                        }
                        Scope::Component => {
                            "Then click the component – or free space to type its designator"
                        }
                    })
                    .clicked()
                {
                    self.connections_command(*cmd);
                    ui.close();
                }
            }
        });
    }

    /// Status-bar part of the active board: connections left to route, how many are hidden, the highlighted nets
    /// and the command that waits for a click.
    pub(crate) fn connections_status(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.active_board.clone() else {
            return;
        };
        let Some(p) = self.project.as_ref() else {
            return;
        };
        // (a board without nets – a footprint in the library editor – has nothing to say here)
        if let (Some(bc), Some(Ok(lb))) = (p.connections.get(&doc), p.boards.get(&doc)) {
            if lb.ed.board.nets().is_empty() {
                return;
            }
            ui.separator();
            let (t, h) = (bc.total(), bc.hidden_count());
            // (lower case on purpose: ui-scripts find the View › Connections submenu by its capital C)
            let text = match (t, h) {
                (t, 0) => format!("{t} unrouted"),
                (t, h) => format!("{t} unrouted ({h} hidden)"),
            };
            let nh = bc.hidden_nets().len();
            let state = if nh == 0 {
                "Every net shows its connection lines.".to_string()
            } else if nh == lb.ed.board.nets().len() {
                "The connection lines of every net are hidden (View › Connections › Hide All)."
                    .to_string()
            } else {
                let names: Vec<&str> = bc
                    .hidden_nets()
                    .iter()
                    .filter_map(|n| lb.ed.board.net_name(Some(*n)))
                    .take(12)
                    .collect();
                let more = if nh > names.len() { " …" } else { "" };
                format!("Hidden nets ({nh}): {}{more}.", names.join(", "))
            };
            ui.label(text).on_hover_text(format!(
                "Connections left to route on {} (lines between unconnected copper of a net). {state} View › Connections shows / hides them.",
                crate::tab_name(&doc)
            ));
            if !bc.highlight().is_empty() {
                let names: Vec<&str> = bc
                    .highlight()
                    .iter()
                    .filter_map(|n| lb.ed.board.net_name(Some(*n)))
                    .collect();
                ui.separator();
                ui.label(format!("Highlight: {}", names.join(", ")))
                    .on_hover_text("Ctrl+click copper = highlight its net, Shift+Ctrl+click = add / remove a net, Ctrl+click free space / Shift+C / Esc = end");
            }
        }
        if let Some((d, cmd)) = &p.conn_ui.pick {
            if *d == doc {
                ui.separator();
                ui.label(format!(
                    "{}: click {} (free space = type the name, Esc = end)",
                    cmd.name(),
                    if cmd.scope == Scope::Net {
                        "an object of the net"
                    } else {
                        "the component"
                    }
                ));
            }
        }
    }

    /// The name prompt ("Net Name" / "Component Designator") and its list window ("Nets Loaded" / "Components
    /// Placed") of a Net / Component command.
    pub(crate) fn connections_windows(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(mut pr) = p.conn_ui.prompt.take() else {
            return;
        };
        let Some(Ok(lb)) = p.boards.get_mut(&pr.doc) else {
            return;
        };
        let board = &lb.ed.board;
        let net = pr.cmd.scope == Scope::Net;
        let mut open = true;
        // (name to apply, came from the list)
        let mut go: Option<String> = None;
        let mut cancel = false;
        if !pr.list {
            let title = if net {
                "Net Name"
            } else {
                "Component Designator"
            };
            let dlg = crate::dialog_window(ui.ctx(), title)
                .id(egui::Id::new("connections_prompt"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(format!(
                        "{} – {} (? lists them):",
                        pr.cmd.name(),
                        if net {
                            "name of the net"
                        } else {
                            "designator of the component"
                        }
                    ));
                    let r = ui.text_edit_singleline(&mut pr.text);
                    if pr.focus {
                        r.request_focus();
                        pr.focus = false;
                    }
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if let Some(e) = &pr.error {
                        ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || enter {
                            go = Some(pr.text.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            crate::esc_closes(ui.ctx(), &dlg, &mut open);
            if let Some(t) = &go {
                let t = t.trim();
                if t.is_empty() || t == "?" {
                    pr.list = true;
                    pr.error = None;
                    pr.focus = true;
                    go = None;
                }
            }
        } else {
            let title = if net {
                "Nets Loaded"
            } else {
                "Components Placed"
            };
            let mut names: Vec<String> = if net {
                board.nets().iter().map(|n| n.name.clone()).collect()
            } else {
                board
                    .components()
                    .iter()
                    .map(|c| c.designator.clone())
                    .collect()
            };
            names.sort_by_key(|n| n.to_ascii_lowercase());
            let dlg = crate::dialog_window(ui.ctx(), title)
                .id(egui::Id::new("connections_list"))
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_size([260.0, 320.0])
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Filter");
                        let r = ui.text_edit_singleline(&mut pr.filter);
                        if pr.focus {
                            r.request_focus();
                            pr.focus = false;
                        }
                    });
                    let f = pr.filter.trim().to_ascii_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for n in names
                                .iter()
                                .filter(|n| f.is_empty() || n.to_ascii_lowercase().contains(&f))
                            {
                                let on = pr.picked.as_deref() == Some(n.as_str());
                                let r = ui.selectable_label(on, n);
                                if r.clicked() {
                                    pr.picked = Some(n.clone());
                                }
                                if r.double_clicked() {
                                    go = Some(n.clone());
                                }
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(pr.picked.is_some(), egui::Button::new("OK"))
                            .clicked()
                        {
                            go = pr.picked.clone();
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            crate::esc_closes(ui.ctx(), &dlg, &mut open);
        }
        if let Some(name) = go {
            let bc = p
                .connections
                .entry(pr.doc.clone())
                .or_insert_with(|| BoardConnections::new(&lb.ed));
            let res = if net {
                apply_net_name(bc, &mut lb.ed, pr.cmd, &name)
            } else {
                apply_component_name(bc, &mut lb.ed, pr.cmd, &name)
            };
            match res {
                Ok(m) => {
                    self.messages.push(m);
                    return; // closed; the pick command stays for the next click
                }
                Err(e) => {
                    pr.error = Some(e);
                    pr.list = false;
                    pr.focus = true;
                }
            }
        }
        if open && !cancel {
            p.conn_ui.prompt = Some(pr);
        }
    }
}
