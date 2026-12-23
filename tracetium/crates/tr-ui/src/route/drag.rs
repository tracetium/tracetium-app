//! Dragging routed copper through the router (Q-042 spec §3, interactive sliding): a press-drag on a free track
//! segment, a track corner or a via slides it with the neighbours re-attached; other copper is pushed aside
//! (Push), stops the motion (Stop At Obstacle) or is only reported (Ignore). Differential pair members move together
//! while Keep Coupled is on. Releasing the button places the result as ONE undo step, Esc / right-click cancels.
//!
//! The board canvas owns the gesture (press, hold, release); this module owns the session: the tr-route `World` of
//! the board as it was at the press, the target picked there, the carried `DragCache` (a fresh tr-route
//! `DragSession` every frame – it borrows world and rules – gives exactly the previews of one long session), the
//! preview for the painter and the wall time of every update.

use super::{Outcome, Seg};
use crate::project::LoadedBoard;
use tr_route::drag::{DragCache, DragSession, DragSettings, DragTarget};

/// What happens to copper in the way of a drag (Shift+R cycles).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DragMode {
    /// The copper goes where the cursor asks; conflicts are shown and nothing is placed while there are any.
    Ignore,
    /// Movable tracks and vias in the way are pushed aside.
    #[default]
    Push,
    /// The dragged copper hugs an obstacle (stops at it) while the cursor goes at most one track width past the
    /// contact; further on the obstacle is pushed (Q-102).
    HugNPush,
    /// The motion stops at the first obstacle.
    Stop,
}

impl DragMode {
    pub const ALL: [DragMode; 4] = [
        DragMode::Ignore,
        DragMode::Push,
        DragMode::HugNPush,
        DragMode::Stop,
    ];
    pub fn label(self) -> &'static str {
        match self {
            DragMode::Ignore => "Ignore Obstacles",
            DragMode::Push => "Push",
            DragMode::HugNPush => "HugNPush Obstacles",
            DragMode::Stop => "Stop At Obstacle",
        }
    }
    /// What the mode does (hover text of the preference).
    pub fn what(self) -> &'static str {
        match self {
            DragMode::Ignore => "The copper goes where the cursor asks; conflicts are shown and nothing is placed.",
            DragMode::Push => "Free tracks and vias in the way are pushed aside.",
            DragMode::HugNPush => {
                "The copper stops at an obstacle while the cursor is at most one track width past it; further on the obstacle is pushed."
            }
            DragMode::Stop => "The motion stops at the first obstacle.",
        }
    }
    pub fn next(self) -> DragMode {
        match self {
            DragMode::Ignore => DragMode::Push,
            DragMode::Push => DragMode::HugNPush,
            DragMode::HugNPush => DragMode::Stop,
            DragMode::Stop => DragMode::Ignore,
        }
    }
    pub fn router(self) -> tr_route::router::RouteMode {
        match self {
            DragMode::Ignore => tr_route::router::RouteMode::HighlightCollisions,
            DragMode::Push => tr_route::router::RouteMode::Shove,
            DragMode::HugNPush => tr_route::router::RouteMode::HugAndPush,
            DragMode::Stop => tr_route::router::RouteMode::Walkaround,
        }
    }
}

/// What happens to the two legs of a dragged corner (Space while dragging a corner cycles; Q-095).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VertexAction {
    /// Each leg is re-shaped with a 45° piece and a straight piece (the legs keep 45° / 90° directions).
    #[default]
    Keep45,
    /// Each leg goes straight from its other end to the corner (any angle).
    Deform,
    /// The legs are re-shaped like Keep 45° and every corner of the re-shaped chain gets a tangent arc (radius twice
    /// the track width, half / quarter where the legs or the clearance leave less room; Q-125).
    Smooth,
}

impl VertexAction {
    pub const ALL: [VertexAction; 3] = [
        VertexAction::Keep45,
        VertexAction::Deform,
        VertexAction::Smooth,
    ];
    pub fn label(self) -> &'static str {
        match self {
            VertexAction::Keep45 => "Keep 45°",
            VertexAction::Deform => "Deform",
            VertexAction::Smooth => "Smooth",
        }
    }
    pub fn what(self) -> &'static str {
        match self {
            VertexAction::Keep45 => "the two legs keep 45° / 90° directions (a 45° piece each)",
            VertexAction::Deform => "the two legs go straight to the corner at any angle",
            VertexAction::Smooth => "arcs are inserted at the corners of the two legs",
        }
    }
    pub fn next(self) -> VertexAction {
        match self {
            VertexAction::Keep45 => VertexAction::Deform,
            VertexAction::Deform => VertexAction::Smooth,
            VertexAction::Smooth => VertexAction::Keep45,
        }
    }
}

/// Hugging Style while dragging (Shift+Space cycles; Q-129): how the corners the drag makes in the dragged copper and
/// in the copper it pushes are shaped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HuggingStyle {
    /// 45° corners.
    #[default]
    Deg45,
    /// Arcs where the copper wraps a round obstacle (via, round pad, track end), 45° at straight edges.
    Mixed,
    /// An arc at every corner.
    Rounded,
}

impl HuggingStyle {
    pub const ALL: [HuggingStyle; 3] = [
        HuggingStyle::Deg45,
        HuggingStyle::Mixed,
        HuggingStyle::Rounded,
    ];
    pub fn label(self) -> &'static str {
        match self {
            HuggingStyle::Deg45 => "45 Degree",
            HuggingStyle::Mixed => "Mixed",
            HuggingStyle::Rounded => "Rounded",
        }
    }
    pub fn what(self) -> &'static str {
        match self {
            HuggingStyle::Deg45 => "45° corners",
            HuggingStyle::Mixed => {
                "arcs where the copper wraps a round obstacle (via, round pad, track end), 45° at straight edges"
            }
            HuggingStyle::Rounded => "an arc at every corner of the dragged and pushed copper",
        }
    }
    pub fn next(self) -> HuggingStyle {
        match self {
            HuggingStyle::Deg45 => HuggingStyle::Mixed,
            HuggingStyle::Mixed => HuggingStyle::Rounded,
            HuggingStyle::Rounded => HuggingStyle::Deg45,
        }
    }
    pub fn router(self) -> tr_route::drag::Hugging {
        match self {
            HuggingStyle::Deg45 => tr_route::drag::Hugging::Deg45,
            HuggingStyle::Mixed => tr_route::drag::Hugging::Mixed,
            HuggingStyle::Rounded => tr_route::drag::Hugging::Rounded,
        }
    }
}

/// Tools › PCB Preferences › Dragging – kept with the placement defaults (`placement.json`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DragPrefs {
    /// Conflict mode of a drag.
    pub mode: DragMode,
    /// A member of a differential pair takes its coupled partner along.
    pub keep_coupled: bool,
    /// Push mode: free vias in the way are pushed too.
    pub push_vias: bool,
    /// Moved arcs get arcs again (off: their chords stay as straight pieces).
    pub reround_arcs: bool,
    /// A press-drag on an unselected track / via: `false` = drag it through the router (the default), `true` = the
    /// plain move without connectivity (what Ctrl+drag always does).
    pub unselected_moves: bool,
    /// Vertex action of a dragged corner (Space while dragging).
    pub vertex: VertexAction,
    /// Hugging Style of the corners of the dragged and pushed copper (Shift+Space while dragging).
    pub hugging: HuggingStyle,
}

impl Default for DragPrefs {
    fn default() -> Self {
        DragPrefs {
            mode: DragMode::default(),
            keep_coupled: true,
            push_vias: true,
            reround_arcs: true,
            unselected_moves: false,
            vertex: VertexAction::default(),
            hugging: HuggingStyle::default(),
        }
    }
}

impl DragPrefs {
    /// tr-route settings of a drag with these preferences.
    pub fn settings(&self) -> DragSettings {
        DragSettings {
            mode: self.mode.router(),
            push_vias: self.push_vias,
            reround_arcs: self.reround_arcs,
            hugging: self.hugging.router(),
            ..DragSettings::default()
        }
    }

    /// tr-route settings of a drag of `target` in `world`: a corner drag gets the vertex action (Deform = any-angle
    /// legs, Smooth = tangent arcs of twice the width of the grabbed track on the corners of the re-shaped chain).
    pub fn settings_for(&self, target: DragTarget, world: &tr_route::world::World) -> DragSettings {
        let mut s = self.settings();
        let (DragTarget::Corner { id, .. } | DragTarget::PairCorner { id, .. }) = target else {
            return s;
        };
        match self.vertex {
            VertexAction::Keep45 => {}
            VertexAction::Deform => s.corner = tr_route::line::CornerMode::AnyAngle,
            VertexAction::Smooth => {
                if let Some(tr_route::item::Shape::Track { width, .. }) =
                    world.get(id).map(|it| &it.shape)
                {
                    s.smooth_radius = width.saturating_mul(2);
                }
            }
        }
        s
    }
}

/// A via of the preview: centre, diameter.
pub type Disc = (tr_model::Point, tr_model::Coord);

/// A drag in progress on one board.
pub struct DragState {
    pub doc: String,
    /// The board as it was at the press (every preview starts from it).
    pub world: tr_route::world::World,
    /// Editor revision at the press; another edit ends the drag.
    pub rev: u64,
    pub target: DragTarget,
    /// Net of the grabbed copper.
    pub net: Option<tr_model::NetId>,
    /// Copper layer the grab was made on.
    pub layer: u8,
    pub cache: DragCache,
    /// Last cursor handed to the router (board coordinates, on the snap grid).
    pub cursor: Option<tr_model::Point>,
    /// New geometry of the preview.
    pub added: Vec<Seg>,
    pub added_vias: Vec<Disc>,
    /// The copper it replaces (drawn dimmed while the drag runs).
    pub removed: Vec<Seg>,
    pub removed_vias: Vec<Disc>,
    /// Ignore mode: objects the dragged copper would violate clearance to.
    pub collisions: usize,
    /// Part of the asked motion the router could give (1 = all).
    pub applied: f64,
    /// Why the motion was limited (heads-up display).
    pub blocked: Option<String>,
    /// Objects the preview would replace that the board editor cannot replace (part of a component, pour copper):
    /// with any, the release places nothing.
    pub unreplaceable: usize,
    /// The preview is final (an unsettled one is refined on the following frames).
    pub settled: bool,
    /// Wall times of the preview updates (see [`super::FrameProf`]).
    pub prof: super::FrameProf,
    /// The drag broke a track at its centre handle ([`begin_break`]).
    pub broken: bool,
    /// Where locked copper stopped the motion (a lock glyph is drawn there, Q-095).
    pub locked_at: Option<tr_model::Point>,
    /// Arcs of the preview (vertex action Smooth puts them on the corners, Q-125; re-rounded moved arcs too).
    pub arcs: usize,
}

impl DragState {
    /// What is being dragged, for the heads-up display and the undo step.
    pub fn what(&self) -> &'static str {
        if self.broken {
            return "Track (Break)";
        }
        match self.target {
            DragTarget::Segment(_) => "Track",
            DragTarget::Corner { .. } => "Track Corner",
            DragTarget::End { .. } => "Track End",
            DragTarget::Via(_) => "Via",
            DragTarget::PairSegment { .. } | DragTarget::PairCorner { .. } => "Differential Pair",
            DragTarget::PairVia { .. } => "Via Pair",
        }
    }

    /// Something of the board would change if the button were released now.
    pub fn moves(&self) -> bool {
        !(self.added.is_empty() && self.added_vias.is_empty())
            || !(self.removed.is_empty() && self.removed_vias.is_empty())
    }
}

fn shapes(items: &[tr_route::item::Item]) -> (Vec<Seg>, Vec<Disc>) {
    let (mut segs, mut discs) = (Vec::new(), Vec::new());
    for it in items {
        match it.shape {
            tr_route::item::Shape::Track { a, b, width, layer } => segs.push((a, b, width, layer)),
            tr_route::item::Shape::Via { p, diameter, .. } => discs.push((p, diameter)),
            tr_route::item::Shape::Poly { .. } => {}
        }
    }
    (segs, discs)
}

/// The point of segment `a`–`b` nearest to `p`.
fn nearest_on(a: tr_model::Point, b: tr_model::Point, p: tr_model::Point) -> tr_model::Point {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let l2 = dx * dx + dy * dy;
    if l2 < 1.0 {
        return a;
    }
    let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / l2).clamp(0.0, 1.0);
    tr_model::Point::new(
        a.x + (dx * t).round() as tr_model::Coord,
        a.y + (dy * t).round() as tr_model::Coord,
    )
}

/// Start a router drag of board object `picked` grabbed at `grab` (board coordinates, not snapped): a free track
/// (its segment, or the corner of its chain within one track width of the grab) or a free via; with Keep Coupled a
/// pair member takes its partner along when the partner copper is in reach. `None` = not for the router (another
/// kind of object, part of a component, locked, a pad …) – the caller falls back to the plain move.
pub fn begin(
    doc: &str,
    lb: &LoadedBoard,
    picked: tr_model::ObjectId,
    grab: tr_model::Point,
    prefs: &DragPrefs,
) -> Option<DragState> {
    let board = lb.board();
    // free copper the editor can replace, not locked
    if lb.ed.deletable(&[picked]).is_empty() || !lb.ed.locked_objects(&[picked]).is_empty() {
        return None;
    }
    let (at, layer, net) = match board.kind_of(picked)? {
        tr_model::ObjKind::Track => {
            let t = board.track(tr_model::TrackId(picked.0))?;
            let tr_model::Layer::Copper(l) = t.layer else {
                return None;
            };
            if t.component.is_some() {
                return None;
            }
            (nearest_on(t.start, t.end, grab), l, t.net)
        }
        tr_model::ObjKind::Via => {
            let v = board.via(tr_model::ViaId(picked.0))?;
            (v.position, v.from.min(v.to), v.net)
        }
        _ => return None,
    };
    let world = tr_route::model::import(board);
    let coupled = tr_route::model::pick_pair_of(board, layer);
    let alone = |_: tr_route::item::NetId| None;
    let pair_of: &dyn Fn(tr_route::item::NetId) -> Option<tr_route::drag::PickPair> =
        if prefs.keep_coupled { &coupled } else { &alone };
    let target = tr_route::drag::pick_target(&world, at, layer, pair_of)?;
    // the grabbed object itself, not other copper under the same point
    let id = match target {
        DragTarget::Segment(id)
        | DragTarget::Corner { id, .. }
        | DragTarget::End { id, .. }
        | DragTarget::Via(id)
        | DragTarget::PairSegment { id, .. }
        | DragTarget::PairCorner { id, .. }
        | DragTarget::PairVia { id, .. } => id,
    };
    if world.origin(id) != Some(picked) {
        return None;
    }
    {
        let rules = tr_route::model::BoardRules::with_overrides(board, &world);
        DragSession::new(&world, &rules, prefs.settings_for(target, &world))
            .start(target)
            .ok()?;
    }
    Some(DragState {
        doc: doc.to_string(),
        world,
        rev: lb.ed.revision,
        target,
        net,
        layer,
        cache: DragCache::default(),
        cursor: None,
        added: Vec::new(),
        added_vias: Vec::new(),
        removed: Vec::new(),
        removed_vias: Vec::new(),
        collisions: 0,
        applied: 1.0,
        blocked: None,
        unreplaceable: 0,
        settled: true,
        prof: super::FrameProf::default(),
        broken: false,
        locked_at: None,
        arcs: 0,
    })
}

/// The centre handle of a selected track (Q-042 spec §3, Q-095): its middle, when the track is free routed copper the
/// router can drag (copper layer, not part of a component, not locked) and long enough to be broken in two (three
/// track widths). A press-drag on it breaks the track there and drags the new corner ([`begin_break`]).
pub fn break_handle(lb: &LoadedBoard, picked: tr_model::ObjectId) -> Option<tr_model::Point> {
    let board = lb.board();
    if board.kind_of(picked)? != tr_model::ObjKind::Track
        || lb.ed.deletable(&[picked]).is_empty()
        || !lb.ed.locked_objects(&[picked]).is_empty()
    {
        return None;
    }
    let t = board.track(tr_model::TrackId(picked.0))?;
    if !matches!(t.layer, tr_model::Layer::Copper(_)) || t.component.is_some() {
        return None;
    }
    use tr_route::geom::PtExt;
    (t.start.dist(t.end) >= 3.0 * t.width.max(1) as f64).then(|| {
        super::snap_point(tr_model::Point::new(
            (t.start.x + t.end.x) / 2,
            (t.start.y + t.end.y) / 2,
        ))
    })
}

/// Start a drag that breaks track `picked` at its centre handle: in the router's copy of the board the track becomes
/// two tracks meeting at the handle, and that new corner follows the cursor (both halves re-shaped with the vertex
/// action of `prefs`). Released, the old track is replaced by the dragged pieces – ONE undo step "Drag Track Corner"
/// (labelled "Break Track"). `None` = no centre handle there (see [`break_handle`]).
pub fn begin_break(
    doc: &str,
    lb: &LoadedBoard,
    picked: tr_model::ObjectId,
    prefs: &DragPrefs,
) -> Option<DragState> {
    let mid = break_handle(lb, picked)?;
    let board = lb.board();
    let t = board.track(tr_model::TrackId(picked.0))?;
    let tr_model::Layer::Copper(layer) = t.layer else {
        return None;
    };
    let mut world = tr_route::model::import(board);
    let old = world
        .iter()
        .find(|it| {
            world.origin(it.id) == Some(picked)
                && matches!(it.shape, tr_route::item::Shape::Track { .. })
        })?
        .clone();
    let tr_route::item::Shape::Track {
        a,
        b,
        width,
        layer: wl,
    } = old.shape
    else {
        return None;
    };
    if a == mid || b == mid {
        return None;
    }
    world.remove(old.id)?;
    let half = |p: tr_model::Point, q: tr_model::Point| tr_route::item::Item {
        id: 0,
        net: old.net,
        shape: tr_route::item::Shape::Track {
            a: p,
            b: q,
            width,
            layer: wl,
        },
        locked: false,
    };
    let first = world.insert_with_origin(half(a, mid), picked);
    world.insert_with_origin(half(mid, b), picked);
    let target = DragTarget::Corner {
        id: first,
        grab: mid,
    };
    {
        let rules = tr_route::model::BoardRules::with_overrides(board, &world);
        DragSession::new(&world, &rules, prefs.settings_for(target, &world))
            .start(target)
            .ok()?;
    }
    Some(DragState {
        doc: doc.to_string(),
        world,
        rev: lb.ed.revision,
        target,
        net: t.net,
        layer,
        cache: DragCache::default(),
        cursor: None,
        added: Vec::new(),
        added_vias: Vec::new(),
        removed: Vec::new(),
        removed_vias: Vec::new(),
        collisions: 0,
        applied: 1.0,
        blocked: None,
        unreplaceable: 0,
        settled: true,
        prof: super::FrameProf::default(),
        broken: true,
        locked_at: None,
        arcs: 0,
    })
}

/// The end handles of a selected track (Q-125): its two ends, when the track is free routed copper the router can drag
/// (the same conditions as the centre handle, any length). A press-drag on one moves that end ([`begin_end`]).
pub fn end_handles(lb: &LoadedBoard, picked: tr_model::ObjectId) -> Vec<tr_model::Point> {
    let board = lb.board();
    if board.kind_of(picked) != Some(tr_model::ObjKind::Track)
        || lb.ed.deletable(&[picked]).is_empty()
        || !lb.ed.locked_objects(&[picked]).is_empty()
    {
        return Vec::new();
    }
    let Some(t) = board.track(tr_model::TrackId(picked.0)) else {
        return Vec::new();
    };
    if !matches!(t.layer, tr_model::Layer::Copper(_)) || t.component.is_some() {
        return Vec::new();
    }
    vec![t.start, t.end]
}

/// Start a drag of the end handle `at` of track `picked` (Q-125): an end of its chain moves on its own (the last leg
/// re-shaped, tr-route `DragTarget::End`), an end where the next track of the chain joins is the corner drag of that
/// vertex (with the vertex action). Released: ONE undo step "Drag Track End" / "Drag Track Corner".
pub fn begin_end(
    doc: &str,
    lb: &LoadedBoard,
    picked: tr_model::ObjectId,
    at: tr_model::Point,
    prefs: &DragPrefs,
) -> Option<DragState> {
    if !end_handles(lb, picked).contains(&at) {
        return None;
    }
    let board = lb.board();
    let t = board.track(tr_model::TrackId(picked.0))?;
    let tr_model::Layer::Copper(layer) = t.layer else {
        return None;
    };
    let world = tr_route::model::import(board);
    let item = world
        .iter()
        .find(|it| {
            world.origin(it.id) == Some(picked)
                && matches!(it.shape, tr_route::item::Shape::Track { .. })
        })?
        .id;
    let target = tr_route::drag::end_target(&world, item, at)?;
    {
        let rules = tr_route::model::BoardRules::with_overrides(board, &world);
        DragSession::new(&world, &rules, prefs.settings_for(target, &world))
            .start(target)
            .ok()?;
    }
    Some(DragState {
        doc: doc.to_string(),
        world,
        rev: lb.ed.revision,
        target,
        net: t.net,
        layer,
        cache: DragCache::default(),
        cursor: None,
        added: Vec::new(),
        added_vias: Vec::new(),
        removed: Vec::new(),
        removed_vias: Vec::new(),
        collisions: 0,
        applied: 1.0,
        blocked: None,
        unreplaceable: 0,
        settled: true,
        prof: super::FrameProf::default(),
        broken: false,
        locked_at: None,
        arcs: 0,
    })
}

/// One preview update at `cursor`. An update that stopped at its frame budget leaves `settled` false: the canvas
/// asks for another frame and calls again with the same cursor.
pub fn update(ds: &mut DragState, lb: &LoadedBoard, cursor: tr_model::Point, prefs: &DragPrefs) {
    let t0 = std::time::Instant::now();
    let rules = tr_route::model::BoardRules::with_overrides(lb.board(), &ds.world);
    let mut s = DragSession::new(&ds.world, &rules, prefs.settings_for(ds.target, &ds.world))
        .with_cache(std::mem::take(&mut ds.cache), ds.rev);
    if s.start(ds.target).is_err() {
        return;
    }
    if let Ok(r) = s.update(cursor) {
        (ds.added, ds.added_vias) = shapes(&r.added);
        ds.arcs = r.arcs.len();
        let old: Vec<tr_route::item::Item> = r
            .removed
            .iter()
            .filter_map(|id| ds.world.get(*id).cloned())
            .collect();
        (ds.removed, ds.removed_vias) = shapes(&old);
        ds.collisions = r.collisions.len();
        ds.applied = r.applied;
        let mut origins: Vec<tr_model::ObjectId> = r
            .removed
            .iter()
            .filter_map(|id| ds.world.origin(*id))
            .collect();
        origins.sort_unstable();
        origins.dedup();
        ds.unreplaceable = origins
            .iter()
            .filter(|o| lb.ed.deletable(&[**o]).is_empty())
            .count();
        let moved = !(r.added.is_empty() && r.removed.is_empty());
        let fallback = r.shove_fallback.clone();
        ds.locked_at = fallback
            .as_ref()
            .and_then(|e| locked_point(&ds.world, lb, e, cursor));
        ds.blocked = fallback.as_ref().map(|e| {
            if ds.locked_at.is_some() {
                "Stopped by locked copper (the lock mark) – unlock it in Properties to push it"
                    .to_string()
            } else {
                blocked_text(e, ds, lb.board(), moved)
            }
        });
    }
    ds.settled = s.is_settled();
    ds.cache = s.take_cache();
    ds.cursor = Some(cursor);
    ds.prof.record(t0.elapsed());
}

/// Where a push stopped at LOCKED copper (a locked track or via – not a pad, not a keep-out): the point of that
/// object nearest to `near`; the canvas draws a lock glyph there (Q-042 spec §2, Q-095).
pub fn locked_point(
    world: &tr_route::world::World,
    lb: &LoadedBoard,
    e: &tr_route::shove::ShoveError,
    near: tr_model::Point,
) -> Option<tr_model::Point> {
    let tr_route::shove::ShoveError::HitFixed(id) = e else {
        return None;
    };
    let it = world.get(*id)?;
    // free copper the user locked (pads and component copper are fixed too, but they are not "locked")
    let origin = world.origin(*id)?;
    let free = matches!(
        lb.board().kind_of(origin),
        Some(tr_model::ObjKind::Track | tr_model::ObjKind::Arc | tr_model::ObjKind::Via)
    );
    if !free || lb.ed.locked_objects(&[origin]).is_empty() {
        return None;
    }
    match it.shape {
        tr_route::item::Shape::Track { a, b, .. } => Some(nearest_on(a, b, near)),
        tr_route::item::Shape::Via { p, .. } => Some(p),
        tr_route::item::Shape::Poly { .. } => None,
    }
}

/// Why a push stopped, in the user's words (the object that would not give way is named when it has a net).
fn blocked_text(
    e: &tr_route::shove::ShoveError,
    ds: &DragState,
    board: &tr_model::Board,
    moved: bool,
) -> String {
    match e {
        tr_route::shove::ShoveError::HitFixed(id) => {
            let net = ds
                .world
                .get(*id)
                .and_then(|it| tr_route::item::model_net(it.net));
            // tr-route drags the inner legs and corners of a coupled pair; an END leg (next to the pads / vias) is
            // refused – it reports the pair's own copper as what stopped it
            let pair = matches!(
                ds.target,
                DragTarget::PairSegment { .. } | DragTarget::PairCorner { .. }
            );
            let own = net.is_some_and(|n| {
                Some(n) == ds.net
                    || board
                        .diff_pair_of(n)
                        .is_some_and(|p| Some(p.positive) == ds.net || Some(p.negative) == ds.net)
            });
            if pair && own && !moved {
                return "An end leg of a pair cannot be dragged as a pair – drag an inner leg or a corner, or switch Keep Coupled off (Tools › PCB Preferences › Dragging)".to_string();
            }
            match net.and_then(|n| board.net_name(Some(n)).map(str::to_string)) {
                Some(n) => format!(
                    "Stopped by copper of {n} that cannot move (pad, locked or part of a component)"
                ),
                None => "Stopped by an object that cannot move (pad, keep-out, board edge, locked copper)"
                    .to_string(),
            }
        }
        _ => "Stopped: no room to push the copper in the way".to_string(),
    }
}

/// The button was released: place the settled result at the last cursor as ONE undo step. Nothing is placed when
/// nothing moved, when Ignore mode shows conflicts, or when the result would replace an object the board editor
/// cannot replace (part of a component, pour copper) – the Messages line says why.
pub fn finish(mut ds: DragState, lb: &mut LoadedBoard, prefs: &DragPrefs) -> Outcome {
    let mut out = Outcome::default();
    let Some(cursor) = ds.cursor else {
        return out;
    };
    if ds.rev != lb.ed.revision {
        return out;
    }
    let what = ds.what();
    let tx = {
        let rules = tr_route::model::BoardRules::with_overrides(lb.board(), &ds.world);
        let mut s = DragSession::new(&ds.world, &rules, prefs.settings_for(ds.target, &ds.world))
            .with_cache(std::mem::take(&mut ds.cache), ds.rev);
        if s.start(ds.target).is_err() || s.update(cursor).is_err() {
            return out;
        }
        s.commit()
    };
    let Some(tx) = tx else {
        if ds.collisions > 0 {
            out.messages.push(format!(
                "Drag {what}: not placed – it would violate clearance to {} object(s) (Ignore Obstacles only shows the conflicts)",
                ds.collisions
            ));
        }
        return out;
    };
    let hole = lb.board().via_style(ds.net).1.preferred;
    let mut edit = tr_route::model::to_model_edit(&tx, &ds.world, hole);
    if ds.broken {
        // the two halves of a broken track carry the track as their origin under new item ids, which the export takes
        // for the widened chords of an imported arc and narrows by twice the chord tolerance: the broken track's own
        // width again (Q-125; the Break Track of Q-095 lost 2 µm of width)
        let narrow = 2 * tr_route::model::arc_tolerance();
        let widths: Vec<tr_model::Coord> = edit
            .removed
            .iter()
            .filter_map(|id| lb.board().track(tr_model::TrackId(id.0)).map(|t| t.width))
            .collect();
        for c in &mut edit.added {
            if let tr_route::model::NewCopper::Track { width, .. }
            | tr_route::model::NewCopper::Arc { width, .. } = c
            {
                if let Some(w) = widths.iter().find(|w| **w - narrow == *width) {
                    *width = *w;
                }
            }
        }
    }
    super::snap_route_edit(&mut edit);
    let fixed = edit
        .removed
        .iter()
        .filter(|id| lb.ed.deletable(&[**id]).is_empty())
        .count();
    if fixed > 0 {
        out.messages.push(format!(
            "Drag {what}: the push would move {fixed} object(s) the board editor cannot replace yet (part of a component / pour) – not applied"
        ));
        return out;
    }
    if edit.added.is_empty() && edit.removed.is_empty() {
        return out;
    }
    let label = if ds.broken {
        "Break Track".to_string()
    } else {
        format!("Drag {what}")
    };
    let arcs = edit
        .added
        .iter()
        .filter(|c| matches!(c, tr_route::model::NewCopper::Arc { .. }))
        .count();
    if prefs.settings_for(ds.target, &ds.world).smooth_radius > 0 && arcs > 0 {
        out.messages.push(format!(
            "{label}: {arcs} arc(s) inserted at the corners (vertex action Smooth)"
        ));
    } else if prefs.hugging != HuggingStyle::Deg45 && arcs > 0 {
        out.messages.push(format!(
            "{label}: {arcs} arc(s) at the corners (Hugging Style {})",
            prefs.hugging.label()
        ));
    }
    lb.ed.edit_with(&label, |b| {
        tr_route::model::apply(&edit, b);
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_cycle_and_the_defaults_drag_with_push() {
        let p = DragPrefs::default();
        assert_eq!(p.mode, DragMode::Push);
        assert!(p.keep_coupled && p.push_vias && p.reround_arcs && !p.unselected_moves);
        assert_eq!(DragMode::Ignore.next(), DragMode::Push);
        assert_eq!(DragMode::Push.next(), DragMode::HugNPush);
        assert_eq!(DragMode::HugNPush.next(), DragMode::Stop);
        assert_eq!(DragMode::Stop.next(), DragMode::Ignore);
        let s = p.settings();
        assert_eq!(s.mode, tr_route::router::RouteMode::Shove);
        assert!(s.push_vias && s.reround_arcs);
        // stored preferences without the newer keys read as the defaults
        let old: DragPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(old, p);
        assert_eq!(
            nearest_on(
                tr_model::Point::new(0, 0),
                tr_model::Point::new(100, 0),
                tr_model::Point::new(40, 30)
            ),
            tr_model::Point::new(40, 0)
        );
    }
}
