//! Online design rule check (spec Q-041 §4.3): the violations of a board kept current edit by edit.
//!
//! Nothing here runs by itself (D-049): the caller creates an [`OnlineState`] when the user has switched the online
//! check on, and calls [`OnlineState::update`] after every committed edit with the board and the edit journal of
//! that edit (`BoardEditor::changes_since`). The state lists exactly what the batch check ([`crate::run_batch`])
//! lists for the same board and the same rule types – the two share the code that turns findings into
//! [`Violation`]s and the tolerance filter – so a row never flips between "online" and "batch".
//!
//! How it stays cheap: two geometry boards are kept in step with the model, one with every stored pour fill as
//! copper regions (copper clearance, board outline clearance – the view the batch check uses for them) and one
//! with the polygons as they are (keep-outs, shorts, holes, annular rings, widths), each with the incremental
//! checker of tr-geom. An edit of tracks, arcs, vias, fills, free copper regions or a component move re-checks
//! only the edited objects; the texts and rule names of the changed violations are made from the facts of just the
//! objects involved. Everything else – a rule, net, class, polygon, pad set, outline, keep-out or stack-up change,
//! undo / redo of a structural edit (no journal) – rebuilds the state, which costs about one batch run.
//!
//! The Q-052 checks that are cheap for one edited object are online too (spec Q-052 §4.12): Net Antennae, SMD To
//! Corner and SMD Entry are checked again for the nets the edit touched (they never look from one net into
//! another), Silk To Solder Mask, Silk To Silk and Component Clearance for the pairs with an edited object in
//! them, on the surface geometry the state keeps ([`crate::surface::Surface`]).
//!
//! Un-Routed Net is a batch-only check (as in the reference tool) and is never part of the online list; so are
//! Minimum Solder Mask Sliver, SMD To Plane, Acute Angle, SMD Neck-Down and the uncoupled length of differential
//! pairs.

use crate::batch::{clearance_violates, kind_table_need, order_key, pour_tolerance, scan_row, Ctx};
use crate::facts::BoardFacts;
use crate::more::Routed;
use crate::ruleset::RuleSet;
use crate::surface::{Surface, Want};
use crate::violation::{Violation, ViolationKind};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_geom::board::GeomBoard;
use tr_geom::check::{CheckOpts, Finding, FindingKey, FindingKind, OnlineCheck};
use tr_geom::model::{Applied, ModelClearance};
use tr_geom::plane::PlaneCache;
use tr_model::{
    Board, Change, ComponentId, Coord, CopperRef, Layer, NetId, ObjDesc, ObjKind, ObjectId, Point,
    PolygonId, Region, RegionId, RegionKind, RuleType,
};

/// Checked types the online check does not have: a net in pieces, and the Q-052 checks that look at too much of
/// the board for one edit (spec Q-052 §4.12) – mask slivers, the track from a pad to its plane via, the uncoupled
/// length of a differential pair – and Acute Angle / SMD Neck-Down (no per-edit check of them yet).
const BATCH_ONLY: [RuleType; 6] = [
    RuleType::AcuteAngle,
    RuleType::SmdNeckDown,
    RuleType::DiffPairsRouting,
    RuleType::MinimumSolderMaskSliver,
    RuleType::UnRoutedNet,
    RuleType::SmdToPlane,
];

/// Rule types the online check can keep current: every type the batch check has a check for, except the batch-only
/// ones.
pub fn online_types() -> impl Iterator<Item = RuleType> {
    crate::checked_types().filter(|t| !BATCH_ONLY.contains(t))
}

/// The rule types the board asks to be checked online (its Design Rule Checker options, Online column) among
/// those the online check has. A board without an options record gets every online type.
pub fn online_types_of(board: &Board) -> BTreeSet<RuleType> {
    let o = board.drc_options();
    online_types()
        .filter(|t| !o.in_file() || o.ticked(tr_model::DrcList::Online, t) != Some(false))
        .collect()
}

/// The pour pieces of the poured geometry view get ids this far above the board's next free id (the geometry board
/// is indexed by id, so they must stay close); a board that has used up the gap rebuilds the state.
const PIECE_GAP: u64 = 4096;

/// Identity of a violation inside the state.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    /// A finding of the geometry: (view, kind, layer, objects).
    Geom(u8, FindingKind, Option<u8>, Vec<u64>),
    /// A simple scan of one object: (object, n-th violation of that object).
    Scan(u64, u8),
    /// A row of a per-net check (antennae, SMD to corner, SMD entry): (net, check, n-th row of that net).
    Net(NetId, ViolationKind, u32),
    /// A row of a pair check of the board surface (silkscreen, component clearance): (check, objects).
    Pair(ViolationKind, u64, u64),
}

impl Key {
    fn touches(&self, ids: &BTreeSet<u64>) -> bool {
        match self {
            Key::Geom(_, _, _, objs) => objs.iter().any(|o| ids.contains(o)),
            Key::Scan(o, _) => ids.contains(o),
            Key::Net(..) => false,
            Key::Pair(_, a, b) => ids.contains(a) || ids.contains(b),
        }
    }
}

/// One geometry board with its plane copper and its incremental checker.
struct View {
    g: GeomBoard,
    planes: PlaneCache,
    check: OnlineCheck,
}

impl View {
    /// Bring the view in line with `board` after the journal entries `ids` and return what changed in its report.
    fn update(
        &mut self,
        board: &Board,
        rule: &ModelClearance,
        ids: &[ObjectId],
    ) -> tr_geom::check::FindingDelta {
        for id in ids {
            tr_geom::model::sync(&mut self.g, board, *id);
        }
        let mut synced: Vec<u64> = ids.iter().map(|i| i.0).collect();
        if !self.planes.is_empty() {
            self.planes.update(&mut self.g, board, ids);
            let ch = self.planes.changes();
            // plane pieces that changed are re-checked like edited objects (whole piece: correct, not the fastest)
            synced.extend(ch.replaced.iter().copied());
            synced.extend(ch.regions.iter().map(|r| r.0));
        }
        synced.sort_unstable();
        synced.dedup();
        let applied = Applied {
            synced,
            ..Applied::default()
        };
        self.check.update(&self.g, board, rule, None, &applied)
    }
}

/// The Q-052 checks the state keeps online (spec Q-052 §4.12).
#[derive(Default)]
struct More {
    antennae: bool,
    corner: bool,
    entry: bool,
    /// Silkscreen, mask openings and component bodies (`None`: none of the surface checks is asked for).
    surface: Option<Surface>,
    /// Net of every pad, via, track, arc, fill and region at the last update (an edit names the object, not the
    /// net it had before).
    net_of: HashMap<u64, NetId>,
    /// Component of every pad, track, arc and body at the last update.
    comp_of: HashMap<u64, ComponentId>,
}

fn net_of_object(b: &Board, id: ObjectId) -> Option<NetId> {
    match b.kind_of(id)? {
        ObjKind::Pad => b.pad(tr_model::PadId(id.0))?.net,
        ObjKind::Via => b.via(tr_model::ViaId(id.0))?.net,
        ObjKind::Track => b.track(tr_model::TrackId(id.0))?.net,
        ObjKind::Arc => b.arc(tr_model::ArcId(id.0))?.net,
        ObjKind::Fill => b.fill(tr_model::FillId(id.0))?.net,
        ObjKind::Region => b.region(RegionId(id.0))?.net,
        _ => None,
    }
}

fn comp_of_object(b: &Board, id: ObjectId) -> Option<ComponentId> {
    match b.kind_of(id)? {
        ObjKind::Pad => b.pad(tr_model::PadId(id.0))?.component,
        ObjKind::Track => b.track(tr_model::TrackId(id.0))?.component,
        ObjKind::Arc => b.arc(tr_model::ArcId(id.0))?.component,
        ObjKind::Body => b.bodies().get(tr_model::BodyId(id.0))?.component,
        _ => None,
    }
}

impl More {
    /// What is asked for among `types`, the maps, the surface geometry – and every row of the whole board.
    fn build(
        board: &Board,
        ctx: &Ctx,
        types: &BTreeSet<RuleType>,
    ) -> (More, Vec<(Key, Violation)>) {
        let has =
            |t: RuleType| types.contains(&t) && ctx.rules.of_type(&t).iter().any(|r| r.enabled);
        let mut m = More {
            antennae: has(RuleType::NetAntennae),
            corner: has(RuleType::SmdToCorner),
            entry: has(RuleType::SmdEntry),
            ..More::default()
        };
        let mut rows = Vec::new();
        if m.antennae || m.corner || m.entry {
            macro_rules! nets {
                ($($store:ident),*) => {$(
                    for o in board.$store().iter() {
                        if let Some(net) = o.net {
                            m.net_of.insert(o.id.0, net);
                        }
                    }
                )*};
            }
            nets!(pads, vias, tracks, arcs, fills, regions);
            let r = Routed::build(board);
            m.net_rows(ctx, &r, &mut rows);
        }
        let want = Want::of(
            ctx,
            &types
                .iter()
                .filter(|t| **t != RuleType::MinimumSolderMaskSliver)
                .cloned()
                .collect(),
        );
        if want.any() {
            macro_rules! comps {
                ($($store:ident),*) => {$(
                    for o in board.$store().iter() {
                        if let Some(c) = o.component {
                            m.comp_of.insert(o.id.0, c);
                        }
                    }
                )*};
            }
            comps!(pads, tracks, arcs, bodies);
            let s = Surface::build(board, want);
            rows.extend(
                s.check(ctx, None, &mut 0)
                    .into_iter()
                    .map(|((kind, a, b), v)| (Key::Pair(kind, a, b), v)),
            );
            m.surface = Some(s);
        }
        (m, rows)
    }

    /// The rows of the per-net checks on the index `r` (the whole board, or the nets an edit touched), keyed per
    /// net.
    fn net_rows(&self, ctx: &Ctx, r: &Routed, out: &mut Vec<(Key, Violation)>) {
        let mut all = Vec::new();
        if self.antennae {
            all.extend(crate::more::net_antennae(ctx, r));
        }
        if self.corner {
            all.extend(crate::more::smd_to_corner(ctx, r));
        }
        if self.entry {
            all.extend(crate::more::smd_entry(ctx, r));
        }
        let mut n: HashMap<NetId, u32> = HashMap::new();
        for v in all {
            // the first object of a row is a track / arc (antenna) or the pad: its net is the row's net
            let Some(net) = v.objects.first().and_then(|o| net_of_object(ctx.board, *o)) else {
                continue;
            };
            let k = n.entry(net).or_default();
            out.push((Key::Net(net, v.detail, *k), v));
            *k += 1;
        }
    }
}

/// What does not come with the edit journal: compared after every edit, a difference rebuilds the state.
#[derive(Clone, PartialEq)]
struct Tag {
    rules: tr_model::Store<tr_model::Rule>,
    stackup: tr_model::Stackup,
    defaults: tr_model::Defaults,
    /// (id, name) of every net – the Hide Connections switch and the line colour of a net (Q-093) are no check input
    nets: Vec<(tr_model::NetId, String)>,
    classes: tr_model::Store<tr_model::NetClass>,
    diff_pairs: tr_model::Store<tr_model::DiffPair>,
    component_classes: Vec<tr_model::ComponentClass>,
    diff_pair_classes: Vec<tr_model::DiffPairClass>,
    shape: tr_model::BoardShape,
    keepouts: usize,
}

fn net_names(b: &Board) -> Vec<(tr_model::NetId, String)> {
    b.nets().iter().map(|n| (n.id, n.name.clone())).collect()
}

impl Tag {
    fn of(b: &Board) -> Tag {
        Tag {
            rules: b.rules().clone(),
            stackup: b.stackup().clone(),
            defaults: *b.defaults(),
            nets: net_names(b),
            classes: b.net_classes().clone(),
            diff_pairs: b.diff_pairs().clone(),
            component_classes: b.component_classes().to_vec(),
            diff_pair_classes: b.diff_pair_classes().to_vec(),
            shape: b.shape().clone(),
            keepouts: b.keepouts().len(),
        }
    }
    fn matches(&self, b: &Board) -> bool {
        self.rules == *b.rules()
            && self.stackup == *b.stackup()
            && self.defaults == *b.defaults()
            && self.nets == net_names(b)
            && self.classes == *b.net_classes()
            && self.diff_pairs == *b.diff_pairs()
            && self.component_classes == b.component_classes()
            && self.diff_pair_classes == b.diff_pair_classes()
            && self.shape == *b.shape()
            && self.keepouts == b.keepouts().len()
    }
}

/// What one [`OnlineState::update`] changed in the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OnlineDelta {
    /// Violations that are gone (as they were listed).
    pub removed: Vec<Violation>,
    /// Violations that are new or changed (a changed one is also in `removed` with its old text).
    pub added: Vec<Violation>,
    /// The state was rebuilt from the whole board (why: [`OnlineState::last_rebuild`]).
    pub rebuilt: bool,
}

impl OnlineDelta {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.added.is_empty()
    }
}

/// The online check of one board (session state; holds no reference to the board).
pub struct OnlineState {
    types: BTreeSet<RuleType>,
    /// What is not the same in the [`Board::bounded`] copy the state is of (one sentence each).
    left_out: Vec<String>,
    tag: Tag,
    rule: ModelClearance,
    /// Poured view: pour fills as region pieces (clearance, board outline clearance).
    poured: View,
    /// Plain view: the model's copper as it is (keep-outs, shorts, holes, rings, widths).
    plain: View,
    /// Pour piece of the poured view → its polygon.
    pieces: HashMap<u64, PolygonId>,
    /// First pour piece id: model ids must stay below it.
    piece_base: u64,
    arc_tol: Coord,
    /// Keep-out primitives at the last build.
    keepout_prims: BTreeSet<u64>,
    /// Net and component of every pad (a change moves rule scopes of other objects: rebuild).
    pads: HashMap<u64, (Option<NetId>, Option<ComponentId>)>,
    /// Designator and footprint of every component.
    components: HashMap<u64, (String, String)>,
    vias_span_all: bool,
    /// End points of every track and arc (Un-Connected Pin: which pads an edited track end touched before).
    ends: HashMap<u64, [Point; 2]>,
    /// The Q-052 checks kept online.
    more: More,
    found: BTreeMap<Key, Violation>,
    /// Geometry findings that exist but are no violation (within tolerance, allowed short).
    quiet: BTreeSet<Key>,
    last_micros: f64,
    last_rebuild: Option<&'static str>,
}

fn ends_of(b: &Board, id: ObjectId) -> Option<[Point; 2]> {
    match b.kind_of(id)? {
        ObjKind::Track => b.track(tr_model::TrackId(id.0)).map(|t| [t.start, t.end]),
        ObjKind::Arc => b
            .arc(tr_model::ArcId(id.0))
            .map(|a| [a.point_at(a.start_angle), a.point_at(a.end_angle)]),
        _ => None,
    }
}

/// The geometry view with every stored pour fill as copper region pieces instead of its polygon – the same copper
/// `batch::poured_board` gives the batch check, without a second board.
fn poured_view(board: &Board) -> (GeomBoard, PlaneCache, HashMap<u64, PolygonId>, u64) {
    let (mut g, planes) =
        tr_geom::model::from_model_planes(board, tr_geom::plane::PlaneOpts::default());
    let n = board.copper_count();
    let mask = tr_geom::plane::plane_mask(board);
    let mut pieces = HashMap::new();
    let base = board.next_id() + PIECE_GAP;
    let mut next = base;
    for p in board.polygons().iter().filter(|p| p.fill.is_some()) {
        g.remove(p.id.0);
        for sh in p.fill.iter().flatten() {
            let id = next;
            next += 1;
            let r = Region {
                id: RegionId(id),
                layer: p.layer,
                shape: sh.clone(),
                kind: RegionKind::Copper,
                net: p.net,
                component: None,
                flags: tr_model::PrimFlags::default(),
                pad: None,
                cavity_height: 0,
            };
            pieces.insert(id, p.id);
            if let Some(o) = tr_geom::model::obj_of_planes(CopperRef::Region(&r), n, mask) {
                g.upsert(o);
            }
        }
    }
    (g, planes, pieces, base)
}

fn geom_key(view: u8, k: &FindingKey) -> Key {
    Key::Geom(view, k.0, k.1, k.2.clone())
}

impl OnlineState {
    /// Check `board` from scratch for the rule types `types` (those without an online check are ignored).
    pub fn new(board: &Board, types: &BTreeSet<RuleType>) -> OnlineState {
        let t0 = std::time::Instant::now();
        let mut s = Self::build(board, types);
        s.last_micros = t0.elapsed().as_secs_f64() * 1e6;
        s
    }

    /// A fresh state for `board` that says it replaced an older one because of `why` – what [`OnlineState::update`]
    /// does when it rebuilds, for a caller that rebuilds elsewhere (on a worker thread, Q-074) after
    /// [`OnlineState::rebuild_needed`] said so.
    pub fn rebuilt(board: &Board, types: &BTreeSet<RuleType>, why: &'static str) -> OnlineState {
        let mut s = Self::new(board, types);
        s.last_rebuild = Some(why);
        s
    }

    /// Whether [`OnlineState::update`] with these arguments would rebuild the whole list, and why (`None` = it
    /// would update only the changed objects). Cheap: the same test `update` makes first.
    pub fn rebuild_needed(
        &self,
        board: &Board,
        changes: Option<&[Change]>,
        types: &BTreeSet<RuleType>,
    ) -> Option<&'static str> {
        match changes {
            None => Some("the edit has no journal (undo / redo of a structural edit)"),
            Some(c) => {
                let ids = tr_geom::model::changed_ids_linked(board, c);
                self.rebuild_reason(board, types, &ids)
            }
        }
    }

    fn build(board: &Board, types: &BTreeSet<RuleType>) -> OnlineState {
        let (board, said) = board.bounded();
        let board = &*board;
        let types: BTreeSet<RuleType> = online_types().filter(|t| types.contains(t)).collect();
        let has = |t: RuleType| types.contains(&t);
        let mut rule = ModelClearance::new(board);
        let (g1, planes1, pieces, piece_base) = poured_view(board);
        rule.pour_pieces_from(piece_base);
        let opts1 = CheckOpts {
            clearance: has(RuleType::Clearance),
            board_edge: has(RuleType::BoardOutlineClearance),
            ..CheckOpts::none()
        };
        let check1 = OnlineCheck::full(&g1, board, &rule, None, &opts1);
        let (g2, planes2) =
            tr_geom::model::from_model_planes(board, tr_geom::plane::PlaneOpts::default());
        let opts2 = CheckOpts {
            keepouts: has(RuleType::Clearance),
            hole_to_hole: has(RuleType::HoleToHoleClearance),
            annular_ring: has(RuleType::MinimumAnnularRing),
            shorts: has(RuleType::ShortCircuit),
            widths: has(RuleType::Width),
            ..CheckOpts::none()
        };
        let check2 = OnlineCheck::full(&g2, board, &rule, None, &opts2);
        let mut s = OnlineState {
            types,
            left_out: said,
            tag: Tag::of(board),
            rule,
            poured: View {
                g: g1,
                planes: planes1,
                check: check1,
            },
            plain: View {
                g: g2,
                planes: planes2,
                check: check2,
            },
            pieces,
            piece_base,
            arc_tol: pour_tolerance(board),
            keepout_prims: tr_geom::model::keepout_ids(board),
            pads: board
                .pads()
                .iter()
                .map(|p| (p.id.0, (p.net, p.component)))
                .collect(),
            vias_span_all: board.vias_span_all(),
            components: board
                .components()
                .iter()
                .map(|c| (c.id.0, (c.designator.clone(), c.footprint.clone())))
                .collect(),
            ends: HashMap::new(),
            more: More::default(),
            found: BTreeMap::new(),
            quiet: BTreeSet::new(),
            last_micros: 0.0,
            last_rebuild: None,
        };
        for t in board.tracks().iter() {
            s.ends.insert(t.id.0, [t.start, t.end]);
        }
        for a in board.arcs().iter() {
            s.ends
                .insert(a.id.0, [a.point_at(a.start_angle), a.point_at(a.end_angle)]);
        }
        // every finding and every scan, with the whole board's facts (as the batch check does)
        let facts = BoardFacts::build(board);
        let rules = RuleSet::compile(&facts);
        let ctx = Ctx {
            board,
            facts: &facts,
            rules: &rules,
            owner: &s.pieces,
            arc_tol: s.arc_tol,
        };
        let mut found = BTreeMap::new();
        let mut quiet = BTreeSet::new();
        for (view, list) in [
            (1u8, s.poured.check.findings()),
            (2u8, s.plain.check.findings()),
        ] {
            for f in &list {
                let key = geom_key(view, &f.key());
                match s.violation_of(&ctx, view, f) {
                    Some(v) => drop(found.insert(key, v)),
                    None => drop(quiet.insert(key)),
                }
            }
        }
        let mut percent = BTreeSet::new();
        let mut out = Vec::new();
        for i in 0..facts.len() {
            out.clear();
            scan_row(&ctx, &s.types, i, &mut out, &mut percent);
            let id = facts.row(i).id.0;
            for (n, v) in out.drain(..).enumerate() {
                found.insert(Key::Scan(id, n as u8), v);
            }
        }
        let (more, rows) = More::build(board, &ctx, &s.types);
        found.extend(rows);
        s.more = more;
        s.found = found;
        s.quiet = quiet;
        s
    }

    /// The rule types this state checks.
    pub fn types(&self) -> &BTreeSet<RuleType> {
        &self.types
    }

    /// Description of a geometry object for the clearance resolver: a pour piece is a copper region on its
    /// polygon's net (what it is in the batch check's poured board).
    fn desc(&self, board: &Board, id: u64) -> ObjDesc {
        match self.pieces.get(&id) {
            Some(p) => ObjDesc::new(ObjKind::Region, board.polygon(*p).and_then(|p| p.net)),
            None => ObjDesc::of(board, ObjectId(id)),
        }
    }

    /// The violation a finding of view `view` is, if it is one.
    fn violation_of(&self, ctx: &Ctx, view: u8, f: &Finding) -> Option<Violation> {
        if view == 2 {
            return ctx.finding(f);
        }
        let x = tr_geom::drc::Violation {
            layer: f.layer.unwrap_or(0),
            a: f.objs[0],
            b: *f.objs.get(1).unwrap_or(&f.objs[0]),
            actual: f.actual,
            required: f.required,
            at: f.at,
        };
        match f.kind {
            FindingKind::Clearance => {
                let b = ctx.board;
                let is_region = |id: u64| {
                    self.pieces.contains_key(&id)
                        || b.kind_of(ObjectId(id)) == Some(ObjKind::Region)
                };
                let need = b.clearance_for(
                    &self.desc(b, x.a),
                    &self.desc(b, x.b),
                    Layer::Copper(x.layer),
                );
                let need = kind_table_need(&self.rule, &x, need);
                clearance_violates(b, &x, is_region(x.a) || is_region(x.b), need, self.arc_tol)
                    .then(|| {
                        ctx.pair(
                            RuleType::Clearance,
                            ViolationKind::Clearance,
                            "Clearance",
                            &x,
                        )
                    })
            }
            FindingKind::BoardEdge => Some(ctx.pair(
                RuleType::BoardOutlineClearance,
                ViolationKind::BoardEdge,
                "Board Outline Clearance",
                &x,
            )),
            _ => None,
        }
    }

    /// Why the journal entries `ids` (or something that is not journaled) need a rebuild, if they do.
    fn rebuild_reason(
        &self,
        board: &Board,
        types: &BTreeSet<RuleType>,
        ids: &[(ObjectId, ObjKind)],
    ) -> Option<&'static str> {
        let want: BTreeSet<RuleType> = online_types().filter(|t| types.contains(t)).collect();
        if !self.left_out.is_empty() || ids.iter().any(|(id, _)| !board.object_fits(*id)) {
            return Some("an object of the board is outside the coordinate range");
        }
        if want != self.types {
            return Some("the rule types to check changed");
        }
        if board.next_id() > self.piece_base {
            return Some("many objects were added");
        }
        if !self.tag.matches(board) {
            return Some("rules, nets, classes, layers, board shape or keep-outs changed");
        }
        let vias = ids.iter().any(|(_, k)| *k == ObjKind::Via);
        if vias && self.vias_span_all != board.vias_span_all() {
            return Some("the first blind via was added or the last one removed");
        }
        for (id, kind) in ids {
            let now_keepout = tr_geom::model::is_keepout_prim(board, *id);
            if now_keepout || self.keepout_prims.contains(&id.0) {
                return Some("a keep-out object changed");
            }
            match kind {
                ObjKind::Track | ObjKind::Arc | ObjKind::Via | ObjKind::Fill => {}
                ObjKind::Text | ObjKind::Body => {}
                ObjKind::Pad => {
                    let now = board
                        .pad(tr_model::PadId(id.0))
                        .map(|p| (p.net, p.component));
                    if now.as_ref() != self.pads.get(&id.0) {
                        return Some("a pad was added, removed or changed its net");
                    }
                }
                ObjKind::Component => {
                    let now = board
                        .component(ComponentId(id.0))
                        .map(|c| (c.designator.as_str(), c.footprint.as_str()));
                    let seen = self.components.get(&id.0);
                    if now != seen.map(|(d, f)| (d.as_str(), f.as_str())) {
                        return Some(
                            "a component was added, removed, renamed or got another footprint",
                        );
                    }
                }
                ObjKind::Region => {
                    // only a free copper region that stays one is an ordinary copper edit
                    let plain = board.region(RegionId(id.0)).is_some_and(|r| {
                        r.kind.rules_as_copper() && r.pad.is_none() && !r.flags.polygon_fill
                    });
                    if !plain {
                        return Some("a region that is no free copper region changed");
                    }
                }
                ObjKind::Polygon => return Some("a polygon pour changed"),
                ObjKind::Rule => return Some("a design rule changed"),
                // the tag above compares net names, classes and pairs: a net edit that passed it only changed the
                // net's connection-line switches (Q-093)
                ObjKind::Net => {}
                ObjKind::NetClass | ObjKind::DiffPair => {
                    return Some("a net class or differential pair changed")
                }
                ObjKind::Keepout => return Some("a keep-out changed"),
                ObjKind::Cutout | ObjKind::Outline => return Some("the board shape changed"),
            }
        }
        None
    }

    /// Bring the list in line with `board` after an edit. `changes` = the edit journal since the board this state
    /// last saw (`None` = not known → rebuild); `types` = the rule types to check now. Returns what changed in
    /// the list.
    pub fn update(
        &mut self,
        board: &Board,
        changes: Option<&[Change]>,
        types: &BTreeSet<RuleType>,
    ) -> OnlineDelta {
        let t0 = std::time::Instant::now();
        let ids = changes.map(|c| tr_geom::model::changed_ids_linked(board, c));
        let reason = match &ids {
            None => Some("the edit has no journal (undo / redo of a structural edit)"),
            Some(ids) => self.rebuild_reason(board, types, ids),
        };
        let d = match (reason, ids) {
            (None, Some(ids)) => {
                self.last_rebuild = None;
                self.update_fast(board, &ids)
            }
            (why, _) => {
                let old = std::mem::take(&mut self.found);
                *self = Self::build(board, types);
                self.last_rebuild = why;
                let mut d = OnlineDelta {
                    rebuilt: true,
                    ..OnlineDelta::default()
                };
                diff(
                    old.into_values().collect(),
                    self.found.values().cloned().collect(),
                    &mut d,
                );
                d
            }
        };
        self.last_micros = t0.elapsed().as_secs_f64() * 1e6;
        d
    }

    fn update_fast(&mut self, board: &Board, ids: &[(ObjectId, ObjKind)]) -> OnlineDelta {
        let mut d = OnlineDelta::default();
        if ids.is_empty() {
            return d;
        }
        let plain_ids: Vec<ObjectId> = ids.iter().map(|(i, _)| *i).collect();
        let changed: BTreeSet<u64> = plain_ids.iter().map(|i| i.0).collect();
        let d1 = self.poured.update(board, &self.rule, &plain_ids);
        let d2 = self.plain.update(board, &self.rule, &plain_ids);

        // Un-Connected Pin: pads without a net that an edited track / arc end touched before or touches now
        let mut rescan: BTreeSet<u64> = changed.clone();
        if self.types.contains(&RuleType::UnConnectedPin) {
            let mut pts: Vec<Point> = Vec::new();
            for (id, kind) in ids {
                if !matches!(kind, ObjKind::Track | ObjKind::Arc) {
                    continue;
                }
                let now = ends_of(board, *id);
                let old = match now {
                    Some(e) => self.ends.insert(id.0, e),
                    None => self.ends.remove(&id.0),
                };
                pts.extend(old.into_iter().flatten());
                pts.extend(now.into_iter().flatten());
            }
            if !pts.is_empty() {
                for p in board
                    .pads()
                    .iter()
                    .filter(|p| p.net.is_none() && p.component.is_some())
                {
                    let bb = p.bbox();
                    if pts.iter().any(|q| bb.contains(*q)) {
                        rescan.insert(p.id.0);
                    }
                }
            }
        }

        // keys to (re)make: what the geometry reports, plus every listed or quiet finding of an edited object
        // (its text, rule or tolerance verdict can change although the finding itself did not)
        let mut todo: BTreeSet<Key> = BTreeSet::new();
        for (view, delta) in [(1u8, &d1), (2u8, &d2)] {
            todo.extend(delta.removed.iter().map(|k| geom_key(view, k)));
            todo.extend(delta.upserted.iter().map(|f| geom_key(view, &f.key())));
        }
        todo.extend(
            self.found
                .keys()
                .chain(self.quiet.iter())
                .filter(|k| matches!(k, Key::Geom(..)) && k.touches(&changed))
                .cloned(),
        );
        // the findings behind those keys, as they are now
        let mut live: Vec<(Key, u8, Finding)> = Vec::new();
        for k in &todo {
            let Key::Geom(view, kind, layer, objs) = k else {
                continue;
            };
            let check = if *view == 1 {
                &self.poured.check
            } else {
                &self.plain.check
            };
            if let Some(f) = check.get(&(*kind, *layer, objs.clone())) {
                live.push((k.clone(), *view, f.clone()));
            }
        }
        // facts of just the objects involved
        let mut rows: Vec<ObjectId> = rescan.iter().map(|i| ObjectId(*i)).collect();
        for (_, _, f) in &live {
            for o in &f.objs {
                rows.push(match self.pieces.get(o) {
                    Some(p) => (*p).into(),
                    None => ObjectId(*o),
                });
            }
        }
        let facts = BoardFacts::build_for(board, &rows);
        let rules = RuleSet::compile(&facts);
        let ctx = Ctx {
            board,
            facts: &facts,
            rules: &rules,
            owner: &self.pieces,
            arc_tol: self.arc_tol,
        };
        let mut old: Vec<Violation> = Vec::new();
        let mut new: Vec<Violation> = Vec::new();
        for k in &todo {
            old.extend(self.found.remove(k));
            self.quiet.remove(k);
        }
        for (k, view, f) in live {
            match self.violation_of(&ctx, view, &f) {
                Some(v) => {
                    new.push(v.clone());
                    self.found.insert(k, v);
                }
                None => drop(self.quiet.insert(k)),
            }
        }
        // the simple scans of the edited objects
        let mut percent = BTreeSet::new();
        let mut out = Vec::new();
        for id in &rescan {
            let gone: Vec<Key> = self
                .found
                .range(Key::Scan(*id, 0)..=Key::Scan(*id, u8::MAX))
                .map(|(k, _)| k.clone())
                .collect();
            for k in gone {
                old.extend(self.found.remove(&k));
            }
            let Some(i) = facts.index_of(ObjectId(*id)) else {
                continue;
            };
            out.clear();
            scan_row(&ctx, &self.types, i, &mut out, &mut percent);
            for (n, v) in out.drain(..).enumerate() {
                new.push(v.clone());
                self.found.insert(Key::Scan(*id, n as u8), v);
            }
        }
        self.update_more(board, ids, &mut old, &mut new);
        diff(old, new, &mut d);
        d
    }

    /// The Q-052 checks after an edit of the objects `ids`: the per-net checks again for the nets the objects are
    /// (or were) on, the surface checks for the pairs with an edited object or component in them.
    fn update_more(
        &mut self,
        board: &Board,
        ids: &[(ObjectId, ObjKind)],
        old: &mut Vec<Violation>,
        new: &mut Vec<Violation>,
    ) {
        let per_net = self.more.antennae || self.more.corner || self.more.entry;
        if !per_net && self.more.surface.is_none() {
            return;
        }
        let mut nets: BTreeSet<NetId> = BTreeSet::new();
        let mut comps: BTreeSet<u64> = BTreeSet::new();
        let mut edited_comps: BTreeSet<ComponentId> = BTreeSet::new();
        let mut focus: BTreeSet<u64> = ids.iter().map(|(i, _)| i.0).collect();
        for (id, kind) in ids {
            if per_net
                && matches!(
                    kind,
                    ObjKind::Pad
                        | ObjKind::Via
                        | ObjKind::Track
                        | ObjKind::Arc
                        | ObjKind::Fill
                        | ObjKind::Region
                )
            {
                let now = net_of_object(board, *id);
                let was = match now {
                    Some(n) => self.more.net_of.insert(id.0, n),
                    None => self.more.net_of.remove(&id.0),
                };
                nets.extend(now);
                nets.extend(was);
            }
            if self.more.surface.is_none() {
                continue;
            }
            match kind {
                ObjKind::Component => {
                    comps.insert(id.0);
                    edited_comps.insert(ComponentId(id.0));
                }
                ObjKind::Pad | ObjKind::Track | ObjKind::Arc | ObjKind::Body => {
                    let now = comp_of_object(board, *id);
                    let was = match now {
                        Some(c) => self.more.comp_of.insert(id.0, c),
                        None => self.more.comp_of.remove(&id.0),
                    };
                    comps.extend(now.map(|c| c.0));
                    comps.extend(was.map(|c| c.0));
                }
                _ => {}
            }
        }
        if per_net && !nets.is_empty() {
            let r = Routed::build_for(board, Some(&nets));
            let facts = BoardFacts::build_for(board, &r.objects());
            let rules = RuleSet::compile(&facts);
            let ctx = Ctx {
                board,
                facts: &facts,
                rules: &rules,
                owner: &self.pieces,
                arc_tol: self.arc_tol,
            };
            let gone: Vec<Key> = self
                .found
                .keys()
                .filter(|k| matches!(k, Key::Net(n, ..) if nets.contains(n)))
                .cloned()
                .collect();
            for k in gone {
                old.extend(self.found.remove(&k));
            }
            let mut rows = Vec::new();
            self.more.net_rows(&ctx, &r, &mut rows);
            for (k, v) in rows {
                new.push(v.clone());
                self.found.insert(k, v);
            }
        }
        if let Some(surface) = &mut self.more.surface {
            // the strings of a component's texts can name the component (designator, comment)
            if !edited_comps.is_empty() {
                focus.extend(
                    board
                        .texts()
                        .iter()
                        .filter(|t| t.component.is_some_and(|c| edited_comps.contains(&c)))
                        .map(|t| t.id.0),
                );
            }
            surface.sync(board, &focus, &comps);
            focus.extend(comps.iter().copied());
            let mut rows: Vec<ObjectId> = focus.iter().map(|i| ObjectId(*i)).collect();
            rows.extend(surface.neighbours(board, &focus).into_iter().map(ObjectId));
            let facts = BoardFacts::build_for(board, &rows);
            let rules = RuleSet::compile(&facts);
            let ctx = Ctx {
                board,
                facts: &facts,
                rules: &rules,
                owner: &self.pieces,
                arc_tol: self.arc_tol,
            };
            let gone: Vec<Key> = self
                .found
                .keys()
                .filter(|k| matches!(k, Key::Pair(..)) && k.touches(&focus))
                .cloned()
                .collect();
            for k in gone {
                old.extend(self.found.remove(&k));
            }
            for ((kind, a, b), v) in surface.check(&ctx, Some(&focus), &mut 0) {
                new.push(v.clone());
                self.found.insert(Key::Pair(kind, a, b), v);
            }
        }
    }

    /// The current violations, in the order the batch check lists them (shorts first, then by rule type, layer and
    /// location).
    pub fn violations(&self) -> Vec<Violation> {
        let mut v: Vec<Violation> = self.found.values().cloned().collect();
        v.sort_by(|a, b| order_key(a).cmp(&order_key(b)));
        v
    }

    /// Number of current violations.
    pub fn len(&self) -> usize {
        self.found.len()
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// Wall time of the last [`OnlineState::new`] / [`OnlineState::update`] in microseconds.
    pub fn last_micros(&self) -> f64 {
        self.last_micros
    }

    /// What of the board is not checked, or not with its own values, because it is outside the coordinate range (one
    /// sentence each).
    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    /// Why the last update rebuilt the state from the whole board (`None`: it did not).
    pub fn last_rebuild(&self) -> Option<&'static str> {
        self.last_rebuild
    }
}

/// `old` → `new` as removed / added (equal violations on both sides cancel out).
fn diff(old: Vec<Violation>, mut new: Vec<Violation>, d: &mut OnlineDelta) {
    for v in old {
        match new.iter().position(|n| *n == v) {
            Some(i) => drop(new.swap_remove(i)),
            None => d.removed.push(v),
        }
    }
    new.sort_by(|a, b| order_key(a).cmp(&order_key(b)));
    d.removed.sort_by(|a, b| order_key(a).cmp(&order_key(b)));
    d.added.extend(new);
}

#[cfg(test)]
mod send_tests {
    /// The state is built on a worker thread by the application (Q-074).
    #[test]
    fn online_state_is_send() {
        fn send<T: Send + 'static>() {}
        send::<super::OnlineState>();
    }
}
