//! More batch checks (spec Q-052): the connectivity family – Net Antennae, SMD To Corner, SMD Entry and SMD To Plane.
//!
//! Every check here is a pure scan of the board snapshot behind [`Ctx`]: routed copper (tracks and arcs with a net)
//! is indexed per net and layer in [`Routed`], and each check walks that index. What each check measures is written
//! at its function – the definitions come from the reference documentation text only (no oracle run), so parity of
//! the thresholds is UNVERIFIED and said so in the spec.
//!
//! Tolerance: 1 µm, as in the other checks.

use crate::batch::Ctx;
use crate::violation::{f64_pair, mm_pair, mm_text, Violation, ViolationKind};
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};
use tr_geom::dist::{intersects, point_in_rings, pt_arc_d2, pt_seg_dist2, seg_seg_dist2, ArcG};
use tr_geom::shape::{Pt, Shape};
use tr_model::{
    Board, Coord, Layer, NetId, ObjectId, Pad, PadId, PadShape, PadShapeKind, PadStack, Range3,
    Rect, RegionKind, RuleKind, RuleType, Via,
};

const TOL: Coord = tr_model::units::UNITS_PER_UM;
/// Grid cell of the routed-copper index.
const CELL: Coord = 2 * tr_model::units::UNITS_PER_MM;
/// A primitive that covers more cells than this is kept in the per-net list of long primitives instead.
const BIG: i64 = 64;
/// Two directions closer than this are the same direction (sine of 0.5°).
const SAME_DIR_SIN: f64 = 0.008_726_5;

fn dist(a: Pt, b: Pt) -> f64 {
    (((a.x - b.x) as f64).powi(2) + ((a.y - b.y) as f64).powi(2)).sqrt()
}

/// One routed primitive: a track (`arc == None`) or an arc, from `a` to `b`.
struct Prim {
    id: u64,
    a: Pt,
    b: Pt,
    hw: Coord,
    len: f64,
    arc: Option<ArcG>,
    net: NetId,
    layer: u8,
    /// Part of a pour's hatch (`polygon_fill`): copper to connect to, never the start of a stub.
    fill: bool,
}

impl Prim {
    /// Distance from `p` to the centre line.
    fn d(&self, p: Pt) -> f64 {
        match &self.arc {
            Some(g) => pt_arc_d2((p.x as f64, p.y as f64), g).sqrt(),
            None => pt_seg_dist2(p, self.a, self.b).sqrt(),
        }
    }
    fn far(&self, from_a: bool) -> Pt {
        if from_a {
            self.b
        } else {
            self.a
        }
    }
}

/// Where a point meets a primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    A,
    B,
    Body,
}

/// Area copper of one net on one layer (fills, copper regions, poured polygon copper): box + even-odd rings.
type Areas = Vec<(Rect, Vec<Vec<Pt>>)>;

/// The routed copper of a board, indexed per net and layer, with the pads, vias and area copper of every net.
pub(crate) struct Routed<'b> {
    board: &'b Board,
    /// The nets the index holds (`None` = all).
    only: Option<BTreeSet<NetId>>,
    n: u8,
    prims: Vec<Prim>,
    grid: HashMap<(NetId, u8, i64, i64), Vec<u32>>,
    big: HashMap<(NetId, u8), Vec<u32>>,
    pads: HashMap<NetId, Vec<PadId>>,
    vias: HashMap<NetId, Vec<tr_model::ViaId>>,
    areas: HashMap<(NetId, u8), Areas>,
    /// Plane layers per net (stack-up plane net).
    planes: HashMap<NetId, Vec<u8>>,
}

impl<'b> Routed<'b> {
    pub(crate) fn build(board: &'b Board) -> Routed<'b> {
        Self::build_for(board, None)
    }

    /// The index of the nets `only` alone (`None` = every net): the checks of this module never look from one
    /// net into another, so a check on this index lists exactly what it lists for these nets on the full index.
    pub(crate) fn build_for(board: &'b Board, only: Option<&BTreeSet<NetId>>) -> Routed<'b> {
        let tol = tr_geom::model::CONTOUR_TOL;
        let wanted = |net: NetId| only.is_none_or(|o| o.contains(&net));
        let mut prims: Vec<Prim> = Vec::new();
        for t in board.tracks().iter() {
            let (Some(net), Layer::Copper(layer)) = (t.net, t.layer) else {
                continue;
            };
            if t.flags.keepout || !wanted(net) {
                continue;
            }
            prims.push(Prim {
                id: t.id.0,
                a: t.start,
                b: t.end,
                hw: t.width / 2,
                len: dist(t.start, t.end),
                arc: None,
                net,
                layer,
                fill: t.flags.polygon_fill,
            });
        }
        for a in board.arcs().iter() {
            let (Some(net), Layer::Copper(layer)) = (a.net, a.layer) else {
                continue;
            };
            if a.flags.keepout || !wanted(net) {
                continue;
            }
            let mut sweep = tr_model::units::norm_deg(a.end_angle - a.start_angle);
            if sweep == 0.0 {
                sweep = 360.0;
            }
            prims.push(Prim {
                id: a.id.0,
                a: a.start_point(),
                b: a.end_point(),
                hw: a.width / 2,
                len: a.radius as f64 * sweep.to_radians(),
                arc: Some(ArcG::new(a.center, a.radius, a.start_angle, sweep, tol)),
                net,
                layer,
                fill: a.flags.polygon_fill,
            });
        }
        prims.sort_by_key(|p| p.id);
        let mut grid: HashMap<(NetId, u8, i64, i64), Vec<u32>> = HashMap::new();
        let mut big: HashMap<(NetId, u8), Vec<u32>> = HashMap::new();
        for (i, p) in prims.iter().enumerate() {
            let bb = match &p.arc {
                Some(g) => {
                    let b = g.bbox();
                    Rect::new(b.min, b.max)
                }
                None => Rect::new(p.a, p.b),
            }
            .inflate(p.hw + TOL);
            let (x0, x1) = (bb.min.x.div_euclid(CELL), bb.max.x.div_euclid(CELL));
            let (y0, y1) = (bb.min.y.div_euclid(CELL), bb.max.y.div_euclid(CELL));
            if (x1 - x0 + 1) * (y1 - y0 + 1) > BIG {
                big.entry((p.net, p.layer)).or_default().push(i as u32);
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    grid.entry((p.net, p.layer, x, y))
                        .or_default()
                        .push(i as u32);
                }
            }
        }
        let mut pads: HashMap<NetId, Vec<PadId>> = HashMap::new();
        for p in board.pads().iter() {
            if let Some(net) = p.net.filter(|n| wanted(*n)) {
                pads.entry(net).or_default().push(p.id);
            }
        }
        let mut vias: HashMap<NetId, Vec<tr_model::ViaId>> = HashMap::new();
        for v in board.vias().iter() {
            if let Some(net) = v.net.filter(|n| wanted(*n)) {
                vias.entry(net).or_default().push(v.id);
            }
        }
        let mut areas: HashMap<(NetId, u8), Areas> = HashMap::new();
        let mut area = |net: Option<NetId>, layer: Layer, bbox: Rect, rings: Vec<Vec<Pt>>| {
            if let (Some(net), Layer::Copper(l)) = (net.filter(|n| wanted(*n)), layer) {
                areas.entry((net, l)).or_default().push((bbox, rings));
            }
        };
        let rings_of = |s: &tr_model::Shape| {
            let p = tr_geom::model::poly_of(s, tol);
            let mut rings = vec![p.outer];
            rings.extend(p.holes);
            rings
        };
        for f in board
            .fills()
            .iter()
            .filter(|f| !f.flags.keepout && f.net.is_some_and(wanted))
        {
            let c = f.contour();
            area(
                f.net,
                f.layer,
                c.bbox(),
                vec![tr_geom::model::ring_of(&c, tol)],
            );
        }
        for r in board.regions().iter() {
            if r.kind == RegionKind::Copper && !r.flags.keepout && r.net.is_some_and(wanted) {
                area(r.net, r.layer, r.shape.bbox(), rings_of(&r.shape));
            }
        }
        for p in board
            .polygons()
            .iter()
            .filter(|p| p.net.is_some_and(wanted))
        {
            for s in p.fill.iter().flatten() {
                area(p.net, p.layer, s.bbox(), rings_of(s));
            }
        }
        let n = board.copper_count();
        let mut planes: HashMap<NetId, Vec<u8>> = HashMap::new();
        for l in 0..n {
            if let Some(net) = tr_geom::plane::plane_net_of(board, l) {
                planes.entry(net).or_default().push(l);
            }
        }
        Routed {
            board,
            only: only.cloned(),
            n,
            prims,
            grid,
            big,
            pads,
            vias,
            areas,
            planes,
        }
    }

    /// Every board object the index holds: the routed primitives, the pads and the vias of its nets.
    pub(crate) fn objects(&self) -> Vec<ObjectId> {
        let mut out: Vec<ObjectId> = self.prims.iter().map(|p| ObjectId(p.id)).collect();
        out.extend(self.pads.values().flatten().map(|p| ObjectId(p.0)));
        out.extend(self.vias.values().flatten().map(|v| ObjectId(v.0)));
        out
    }

    fn holds(&self, net: NetId) -> bool {
        self.only.as_ref().is_none_or(|o| o.contains(&net))
    }

    /// Candidate primitives of `net` on `layer` near the box `bb`.
    fn near(&self, net: NetId, layer: u8, bb: Rect) -> BTreeSet<u32> {
        let mut out: BTreeSet<u32> = self
            .big
            .get(&(net, layer))
            .into_iter()
            .flatten()
            .copied()
            .collect();
        for x in bb.min.x.div_euclid(CELL)..=bb.max.x.div_euclid(CELL) {
            for y in bb.min.y.div_euclid(CELL)..=bb.max.y.div_euclid(CELL) {
                out.extend(self.grid.get(&(net, layer, x, y)).into_iter().flatten());
            }
        }
        out
    }

    /// The primitives of `net` on `layer` whose copper is within `reach` of `p` (their own half width added), without
    /// `skip`, and where `p` meets each: at an end or on the body.
    fn at(
        &self,
        net: NetId,
        layer: u8,
        p: Pt,
        reach: Coord,
        skip: Option<usize>,
    ) -> Vec<(usize, Hit)> {
        let bb = Rect::new(p, p).inflate(reach + TOL);
        let mut out = Vec::new();
        for i in self.near(net, layer, bb) {
            let i = i as usize;
            if Some(i) == skip {
                continue;
            }
            let q = &self.prims[i];
            let r = (q.hw + reach + TOL) as f64;
            if q.d(p) > r {
                continue;
            }
            let hit = if dist(p, q.a) <= r {
                Hit::A
            } else if dist(p, q.b) <= r {
                Hit::B
            } else {
                Hit::Body
            };
            out.push((i, hit));
        }
        out
    }

    fn pad_shape(&self, pad: &Pad, layer: u8) -> Option<Shape> {
        pad.shape_on(layer, self.n)
            .map(|s| tr_geom::model::pad_shape(s, pad.position, pad.rotation))
    }

    /// A pad of `net` with copper on `layer` that a disc of radius `reach` at `p` touches (`skip` left out).
    fn pad_at(
        &self,
        net: NetId,
        layer: u8,
        p: Pt,
        reach: Coord,
        skip: Option<PadId>,
    ) -> Option<&'b Pad> {
        let probe = Shape::Circle {
            c: p,
            r: reach + TOL,
        };
        self.pads
            .get(&net)?
            .iter()
            .filter(|id| Some(**id) != skip)
            .filter_map(|id| self.board.pad(*id))
            .filter(|pad| pad.bbox().inflate(reach + TOL).contains(p))
            .find(|pad| {
                // a pad without a plated hole and without copper on the layer connects nothing there
                self.pad_shape(pad, layer)
                    .is_some_and(|s| intersects(&s, &probe))
            })
    }

    /// A via of `net` that spans `layer` and whose land a disc of radius `reach` at `p` touches.
    fn via_at(&self, net: NetId, layer: u8, p: Pt, reach: Coord) -> Option<&'b Via> {
        self.vias
            .get(&net)?
            .iter()
            .filter_map(|id| self.board.via(*id))
            .find(|v| {
                v.diameter_on(layer).is_some_and(|d| {
                    dist(p, v.position) <= (d.max(v.hole) / 2 + reach + TOL) as f64
                })
            })
    }

    /// Area copper of `net` on `layer` (fill, region, poured polygon) covers `p`.
    fn area_at(&self, net: NetId, layer: u8, p: Pt) -> bool {
        self.areas.get(&(net, layer)).is_some_and(|a| {
            a.iter()
                .any(|(bb, rings)| bb.contains(p) && point_in_rings(p, rings))
        })
    }

    /// The via connects to something besides the primitive `from`: other routed copper, a pad (a via inside a pad of
    /// its net is connected – KB-0200 a), area copper or a plane layer of its net, on any layer it spans.
    fn via_connects(&self, v: &Via, net: NetId, from: usize) -> bool {
        let r = v.diameter / 2;
        let (lo, hi) = (v.from.min(v.to), v.from.max(v.to));
        (lo..=hi).any(|l| {
            let r = v.diameter_on(l).map_or(r, |d| d / 2);
            !self.at(net, l, v.position, r, Some(from)).is_empty()
                || self.pad_at(net, l, v.position, r, None).is_some()
                || self.area_at(net, l, v.position)
                || self.planes.get(&net).is_some_and(|p| p.contains(&l))
        })
    }

    /// The primitives (index, `true` = its end A) that end inside the pad's copper on `layer`.
    fn ends_in_pad(&self, pad: &Pad, net: NetId, layer: u8) -> Vec<(usize, bool)> {
        let Some(shape) = self.pad_shape(pad, layer) else {
            return Vec::new();
        };
        let inside = |p: Pt| intersects(&shape, &Shape::Circle { c: p, r: TOL });
        let mut out = Vec::new();
        for i in self.near(net, layer, pad.bbox()) {
            let q = &self.prims[i as usize];
            if q.fill {
                continue;
            }
            for (p, is_a) in [(q.a, true), (q.b, false)] {
                if inside(p) {
                    out.push((i as usize, is_a));
                }
            }
        }
        out
    }
}

/// What ends a walk along a chain of primitives.
enum ChainEnd {
    /// Connected copper: a pad, a connected via, area copper, a junction.
    Anchored,
    /// Nothing there, or a via that connects nothing else.
    Open(Option<u64>),
}

impl Routed<'_> {
    /// What the end `p` of primitive `i` meets (besides `i`): `Err(next)` = exactly one other primitive that ends
    /// there too – the chain goes on through it.
    fn end_state(&self, i: usize, p: Pt) -> Result<ChainEnd, (usize, Hit)> {
        let q = &self.prims[i];
        let others = self.at(q.net, q.layer, p, q.hw, Some(i));
        if self.pad_at(q.net, q.layer, p, q.hw, None).is_some() || self.area_at(q.net, q.layer, p) {
            return Ok(ChainEnd::Anchored);
        }
        if let Some(v) = self.via_at(q.net, q.layer, p, q.hw) {
            // a via: an end only when nothing else hangs on it
            let lone = others.is_empty() && !self.via_connects(v, q.net, i);
            return Ok(if lone {
                ChainEnd::Open(Some(v.id.0))
            } else {
                ChainEnd::Anchored
            });
        }
        match others.as_slice() {
            [] => Ok(ChainEnd::Open(None)),
            [(j, hit)] if *hit != Hit::Body && !self.prims[*j].fill => Err((*j, *hit)),
            _ => Ok(ChainEnd::Anchored),
        }
    }
}

fn model_rule<'a>(c: &'a Ctx, ty: &RuleType, id: u64) -> Option<&'a tr_model::Rule> {
    let row = c.facts.index_of(ObjectId(id))?;
    let found = c.rules.rule_for(ty, row).rule?;
    c.board.rules().get(found.id)
}

/// Build the violation and name `rule` as the rule that set the limit.
#[allow(clippy::too_many_arguments)]
fn make(
    c: &Ctx,
    ty: RuleType,
    detail: ViolationKind,
    rule: &tr_model::Rule,
    layer: u8,
    ids: &[u64],
    actual: Option<Coord>,
    required: Option<Coord>,
    at: Pt,
    net: NetId,
    message: String,
) -> Violation {
    let nets = c
        .board
        .net_name(Some(net))
        .map(str::to_string)
        .into_iter()
        .collect();
    let mut v = c.violation(
        Some(ty),
        detail,
        Some(Layer::Copper(layer)),
        ids,
        actual,
        required,
        at,
        nets,
        message,
    );
    v.rule = Some(rule.id);
    v.rule_name = rule.name.clone();
    v
}

/// **Net Antennae**: a chain of tracks / arcs of a net that starts at an OPEN end – an end that no pad, no connected
/// via, no other track or arc and no area copper of the net touches – and runs back to the first connection (a pad,
/// a via that connects further, a junction, area copper). Violation when the chain is longer than the rule's
/// tolerance. A chain that ends on a via which connects nothing else is open there too (the via is listed with it);
/// a via inside a pad of its net is connected. A piece of copper that is open at both ends is listed once.
pub(crate) fn net_antennae(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut seen: HashSet<Vec<u64>> = HashSet::new();
    for (i, q) in r.prims.iter().enumerate() {
        if q.fill {
            continue;
        }
        let Some(rule) = model_rule(c, &RuleType::NetAntennae, q.id) else {
            continue;
        };
        let RuleKind::NetAntennae { tolerance } = rule.kind else {
            continue;
        };
        for from_a in [true, false] {
            let open_at = if from_a { q.a } else { q.b };
            let Ok(ChainEnd::Open(via)) = r.end_state(i, open_at) else {
                continue;
            };
            // walk from the open end to the first connection
            let mut ids = vec![q.id];
            let mut len = q.len;
            let (mut cur, mut far) = (i, q.far(from_a));
            let mut far_via = None;
            loop {
                match r.end_state(cur, far) {
                    Err((j, hit)) if !ids.contains(&r.prims[j].id) => {
                        let nx = &r.prims[j];
                        ids.push(nx.id);
                        len += nx.len;
                        far = nx.far(hit == Hit::A);
                        cur = j;
                    }
                    Ok(ChainEnd::Open(v)) => {
                        far_via = v;
                        break;
                    }
                    _ => break,
                }
            }
            if len <= (tolerance + TOL) as f64 {
                continue;
            }
            let mut key = ids.clone();
            key.sort_unstable();
            if !seen.insert(key) {
                continue;
            }
            let vias: Vec<u64> = via.into_iter().chain(far_via).collect();
            let first = c.text(q.id);
            let what = if vias.is_empty() {
                "ends open"
            } else {
                "ends on a via that connects nothing else"
            };
            let more = match ids.len() {
                1 => String::new(),
                k => format!(" ({k} segments)"),
            };
            let len = len.round() as Coord;
            let (len_s, tol_s) = mm_pair(len, tolerance);
            let message = format!(
                "Net Antennae: {first} {what}, stub {len_s}{more} > {tol_s}{}",
                c.layer_text(Some(Layer::Copper(q.layer)))
            );
            let mut v = make(
                c,
                RuleType::NetAntennae,
                ViolationKind::NetAntenna,
                rule,
                q.layer,
                &[q.id],
                Some(len),
                Some(tolerance),
                open_at,
                q.net,
                message,
            );
            // every segment of the stub and the lone via are the culprits
            for id in ids[1..].iter().chain(&vias) {
                if let Some(o) = c.object(*id) {
                    v.objects.push(o);
                    v.object_text.push(c.text(*id));
                }
            }
            out.push(v);
        }
    }
    out
}

/// The point where the centre line from `inside` (in the pad) to `outside` leaves the pad's copper.
fn exit_point(shape: &Shape, inside: Pt, outside: Pt) -> Pt {
    let at = |t: f64| {
        Pt::new(
            inside.x + ((outside.x - inside.x) as f64 * t).round() as Coord,
            inside.y + ((outside.y - inside.y) as f64 * t).round() as Coord,
        )
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..32 {
        let mid = (lo + hi) / 2.0;
        if intersects(shape, &Shape::Circle { c: at(mid), r: 0 }) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(lo)
}

/// A track that leaves an SMD pad: primitive index, its end in the pad, its other end, the exit point.
struct Exit {
    prim: usize,
    inside: Pt,
    outside: Pt,
    at: Pt,
}

/// The SMD pads with a net and, for each, the tracks (not arcs) that leave its copper.
fn smd_exits<'b>(r: &Routed<'b>) -> Vec<(&'b Pad, NetId, u8, Shape, Vec<Exit>)> {
    let mut out = Vec::new();
    for pad in r.board.pads().iter() {
        let (
            Some(net),
            PadStack::Smd {
                layer: Layer::Copper(l),
                ..
            },
        ) = (pad.net, &pad.stack)
        else {
            continue;
        };
        if !r.holds(net) {
            continue;
        }
        let Some(shape) = r.pad_shape(pad, *l) else {
            continue;
        };
        let ends = r.ends_in_pad(pad, net, *l);
        let mut exits = Vec::new();
        for (i, is_a) in &ends {
            let q = &r.prims[*i];
            // a track with both ends in the pad does not leave it
            if q.arc.is_some() || ends.contains(&(*i, !*is_a)) {
                continue;
            }
            let (inside, outside) = (q.far(!*is_a), q.far(*is_a));
            exits.push(Exit {
                prim: *i,
                inside,
                outside,
                at: exit_point(&shape, inside, outside),
            });
        }
        out.push((pad, net, *l, shape, exits));
    }
    out
}

fn unit(a: Pt, b: Pt) -> (f64, f64) {
    let d = dist(a, b).max(1.0);
    ((b.x - a.x) as f64 / d, (b.y - a.y) as f64 / d)
}

/// **SMD To Corner**: for every track that leaves an SMD pad, the length of track from the pad's EDGE (where the
/// centre line leaves the pad copper) to the first corner (the next track goes on in another direction, or an arc
/// starts). Violation when shorter than the rule's distance. A track that runs straight to a pad, a via, a junction
/// or its open end has no corner and passes.
pub(crate) fn smd_to_corner(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    for (pad, net, layer, _, exits) in smd_exits(r) {
        let Some(rule) = model_rule(c, &RuleType::SmdToCorner, pad.id.0) else {
            continue;
        };
        let RuleKind::SmdToCorner { distance } = rule.kind else {
            continue;
        };
        for e in exits {
            let dir = unit(e.inside, e.outside);
            let mut run = dist(e.at, e.outside);
            let (mut cur, mut far) = (e.prim, e.outside);
            let mut seen = vec![e.prim];
            let corner = loop {
                let q = &r.prims[cur];
                if r.pad_at(net, layer, far, q.hw, Some(pad.id)).is_some()
                    || r.via_at(net, layer, far, q.hw).is_some()
                {
                    break None;
                }
                let others = r.at(net, layer, far, q.hw, Some(cur));
                let [(j, hit)] = others.as_slice() else {
                    break None;
                };
                let nx = &r.prims[*j];
                if *hit == Hit::Body || seen.contains(j) {
                    break None;
                }
                if nx.arc.is_some() {
                    break Some(*j);
                }
                let nd = unit(far, nx.far(*hit == Hit::A));
                if (dir.0 * nd.1 - dir.1 * nd.0).abs() > SAME_DIR_SIN
                    || dir.0 * nd.0 + dir.1 * nd.1 < 0.0
                {
                    break Some(*j);
                }
                run += nx.len;
                far = nx.far(*hit == Hit::A);
                cur = *j;
                seen.push(*j);
            };
            let Some(next) = corner else {
                continue;
            };
            let run = run.round() as Coord;
            if run + TOL >= distance {
                continue;
            }
            let track = r.prims[e.prim].id;
            let (run_s, dist_s) = mm_pair(run, distance);
            let message = format!(
                "SMD To Corner: {run_s} < {dist_s} from the edge of {} to the first corner of {}{}",
                c.text(pad.id.0),
                c.text(track),
                c.layer_text(Some(Layer::Copper(layer)))
            );
            let mut v = make(
                c,
                RuleType::SmdToCorner,
                ViolationKind::SmdToCorner,
                rule,
                layer,
                &[pad.id.0, track],
                Some(run),
                Some(distance),
                far,
                net,
                message,
            );
            if let Some(o) = c.object(r.prims[next].id) {
                v.objects.push(o);
            }
            out.push(v);
        }
    }
    out
}

/// What an SMD Entry rule allows (the rule's three ticks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryAllow {
    pub any_angle: bool,
    pub corner: bool,
    pub side: bool,
}

/// Why a centre line that leaves a simple pad shape at `(x, y)` in direction `d` (pad frame: copper centre at the
/// origin, not turned; `hx`, `hy` = half sizes) breaks the SMD Entry rule `allow`, or `None` when it complies.
/// `hw` = half the track width (a corner exit is within it of a pad corner). The definitions are those of
/// [`smd_entry`]; the interactive router asks the same question for its exit stubs (QUEUE Q-122).
pub fn entry_fault(
    kind: &PadShapeKind,
    hx: Coord,
    hy: Coord,
    (x, y): (Coord, Coord),
    d: (f64, f64),
    hw: Coord,
    allow: EntryAllow,
) -> Option<&'static str> {
    let EntryAllow {
        any_angle,
        corner,
        side,
    } = allow;
    // length of the cut of a corner of the pad (0 = a sharp corner) for the quadrant of (x, y)
    let cut = |x: Coord, y: Coord| -> Coord {
        let short = hx.min(hy) * 2;
        match kind {
            PadShapeKind::Octagon => {
                (short as f64 * (1.0 - std::f64::consts::FRAC_1_SQRT_2)).round() as Coord
            }
            PadShapeKind::Chamfered {
                chamfer_pct,
                corners,
            } => {
                // bit 0 = top-left, 1 = top-right, 2 = bottom-left, 3 = bottom-right
                let bit = match (x >= 0, y >= 0) {
                    (false, true) => 0,
                    (true, true) => 1,
                    (false, false) => 2,
                    (true, false) => 3,
                };
                if corners & (1 << bit) != 0 {
                    short / 2 * *chamfer_pct as Coord / 100
                } else {
                    0
                }
            }
            _ => 0,
        }
    };
    let (gx, gy) = (hx - x.abs(), hy - y.abs());
    if let PadShapeKind::Round = kind {
        // the straight part of an obround's long edges: |along| ≤ half length − radius
        let (along, rad) = if hx >= hy { (x, hy) } else { (y, hx) };
        let straight = hx.max(hy) - rad;
        if hx != hy && along.abs() <= straight {
            // through a straight long edge: perpendicular = across the long axis
            let square = if hx >= hy { d.0.abs() } else { d.1.abs() } <= 2.0 * SAME_DIR_SIN;
            let is_side = hx.max(hy) > 2 * hx.min(hy);
            if is_side && !side {
                Some("through a long side of the pad")
            } else if !square && !any_angle {
                Some("at an angle to the pad edge")
            } else {
                None
            }
        } else {
            // through a round end: 90° to the edge = along the radius of the end's half circle
            let cx = if hx >= hy {
                along.signum() * straight
            } else {
                0
            };
            let cy = if hx >= hy {
                0
            } else {
                along.signum() * straight
            };
            let n = unit(Pt::new(cx, cy), Pt::new(x, y));
            let radial = (d.0 * n.1 - d.1 * n.0).abs() <= 2.0 * SAME_DIR_SIN;
            (!radial && !any_angle).then_some("at an angle to the pad edge")
        }
    } else if (gx <= hw && gy <= hw) || {
        let k = cut(x, y);
        k > 0 && gx + gy <= k + TOL
    } {
        (!corner).then_some("at a corner of the pad")
    } else {
        // the edge the centre line crosses: the nearer one
        let x_edge = gx <= gy;
        let square = if x_edge { d.1.abs() } else { d.0.abs() } <= 2.0 * SAME_DIR_SIN;
        let (edge_half, other_half) = if x_edge { (hy, hx) } else { (hx, hy) };
        let is_side = edge_half > 2 * other_half;
        if is_side && !side {
            Some("through a long side of the pad")
        } else if !square && !any_angle {
            Some("at an angle to the pad edge")
        } else {
            None
        }
    }
}

/// **SMD Entry**: where and how a track leaves an SMD pad. The exit point (centre line through the pad edge) is
/// classified in the pad's own frame: CORNER = within the track's half width of a pad corner, or through a cut
/// corner edge of an octagonal / chamfered pad; SIDE = through a straight long edge of a pad that is more than twice
/// as long as wide; otherwise END. An end exit passes when the track is at 90° to the edge, or at any angle with the
/// rule's Any Angle; a side exit needs the rule's Side (and 90° unless Any Angle); a corner exit needs the rule's
/// Corner. Round pads (QUEUE Q-107): a circle has only an end – 90° to its edge = the track points at the pad
/// centre; an obround has its straight long edges (sides when more than twice as long as wide) and two round ends
/// (90° = pointing at the centre of the end's half circle). Custom pad shapes are not checked.
pub(crate) fn smd_entry(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    for (pad, net, layer, _, exits) in smd_exits(r) {
        let Some(PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        }) = pad.shape_on(layer, r.n)
        else {
            continue;
        };
        let Some(rule) = model_rule(c, &RuleType::SmdEntry, pad.id.0) else {
            continue;
        };
        let RuleKind::SmdEntry {
            any_angle,
            corner,
            side,
        } = rule.kind
        else {
            continue;
        };
        let (hx, hy) = (size_x / 2, size_y / 2);
        let allow = EntryAllow {
            any_angle,
            corner,
            side,
        };
        for e in exits {
            let q = &r.prims[e.prim];
            // exit point and direction in the pad's frame (centre of the copper at the origin, not turned)
            let local = |p: Pt| {
                let u = p.rotated(pad.position, -pad.rotation);
                (
                    u.x - pad.position.x - offset.x,
                    u.y - pad.position.y - offset.y,
                )
            };
            let (x, y) = local(e.at);
            let (ix, iy) = local(e.inside);
            let (ox, oy) = local(e.outside);
            let d = unit(Pt::new(ix, iy), Pt::new(ox, oy));
            let how = entry_fault(kind, hx, hy, (x, y), d, q.hw, allow);
            let Some(how) = how else {
                continue;
            };
            let message = format!(
                "SMD Entry: {} leaves {} {how}, which the rule does not allow{}",
                c.text(q.id),
                c.text(pad.id.0),
                c.layer_text(Some(Layer::Copper(layer)))
            );
            out.push(make(
                c,
                RuleType::SmdEntry,
                ViolationKind::SmdEntry,
                rule,
                layer,
                &[pad.id.0, q.id],
                None,
                None,
                e.at,
                net,
                message,
            ));
        }
    }
    out
}

/// **SMD To Plane**: for every SMD pad whose net has a plane layer in the stack-up, the routed length on the pad's
/// layer from the pad to the first via or through-hole pad of the net that reaches a plane layer of the net. The
/// length is the shortest path along tracks and arcs, counted from the track end in the pad; the path may pass
/// through other pads of the net. A via on the pad itself is length 0. Violation when longer than the rule's
/// distance, or when no such via can be reached at all.
pub(crate) fn smd_to_plane(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    if r.planes.is_empty() {
        return out;
    }
    for pad in r.board.pads().iter() {
        let (
            Some(net),
            PadStack::Smd {
                layer: Layer::Copper(layer),
                ..
            },
        ) = (pad.net, &pad.stack)
        else {
            continue;
        };
        let layer = *layer;
        let Some(planes) = r.planes.get(&net) else {
            continue;
        };
        let Some(rule) = model_rule(c, &RuleType::SmdToPlane, pad.id.0) else {
            continue;
        };
        let RuleKind::SmdToPlane { distance } = rule.kind else {
            continue;
        };
        // a via / through pad at `p` that reaches a plane of the net
        let target = |p: Pt, reach: Coord| -> Option<u64> {
            if let Some(v) = r.via_at(net, layer, p, reach) {
                if planes.iter().any(|l| v.spans(*l)) {
                    return Some(v.id.0);
                }
            }
            r.pad_at(net, layer, p, reach, Some(pad.id))
                .filter(|t| !t.is_smd() && t.hole.as_ref().is_none_or(|h| h.plated))
                .map(|t| t.id.0)
        };
        // shortest path: (cost, primitive, arrived at its end A?)
        let mut heap: BinaryHeap<(std::cmp::Reverse<i64>, usize, bool)> = BinaryHeap::new();
        let mut done: HashSet<(usize, bool)> = HashSet::new();
        let mut pads_done: HashSet<PadId> = HashSet::from([pad.id]);
        let on_pad = r
            .vias
            .get(&net)
            .into_iter()
            .flatten()
            .filter_map(|id| r.board.via(*id))
            .find(|v| {
                planes.iter().any(|l| v.spans(*l))
                    && r.pad_at(net, layer, v.position, 0, None).map(|p| p.id) == Some(pad.id)
            });
        let mut best: Option<(i64, u64)> = on_pad.map(|v| (0, v.id.0));
        if best.is_none() {
            for (i, is_a) in r.ends_in_pad(pad, net, layer) {
                heap.push((std::cmp::Reverse(r.prims[i].len.round() as i64), i, !is_a));
            }
        }
        while let Some((std::cmp::Reverse(cost), i, at_a)) = heap.pop() {
            if !done.insert((i, at_a)) {
                continue;
            }
            let q = &r.prims[i];
            let p = if at_a { q.a } else { q.b };
            if let Some(t) = target(p, q.hw) {
                best = Some((cost, t));
                break;
            }
            for (j, hit) in r.at(net, layer, p, q.hw, Some(i)) {
                let nx = &r.prims[j];
                match hit {
                    Hit::A => {
                        heap.push((std::cmp::Reverse(cost + nx.len.round() as i64), j, false))
                    }
                    Hit::B => heap.push((std::cmp::Reverse(cost + nx.len.round() as i64), j, true)),
                    Hit::Body => {
                        heap.push((
                            std::cmp::Reverse(cost + dist(p, nx.a).round() as i64),
                            j,
                            true,
                        ));
                        heap.push((
                            std::cmp::Reverse(cost + dist(p, nx.b).round() as i64),
                            j,
                            false,
                        ));
                    }
                }
            }
            // through another pad of the net: every track that ends in it goes on from there
            if let Some(other) = r.pad_at(net, layer, p, q.hw, Some(pad.id)) {
                if pads_done.insert(other.id) {
                    for (j, is_a) in r.ends_in_pad(other, net, layer) {
                        heap.push((
                            std::cmp::Reverse(cost + r.prims[j].len.round() as i64),
                            j,
                            !is_a,
                        ));
                    }
                }
            }
        }
        let on = c.layer_text(Some(Layer::Copper(layer)));
        let v = match best {
            Some((len, _)) if len <= distance + TOL => continue,
            Some((len, via)) => {
                let (len_s, dist_s) = mm_pair(len, distance);
                make(
                    c,
                    RuleType::SmdToPlane,
                    ViolationKind::SmdToPlane,
                    rule,
                    layer,
                    &[pad.id.0, via],
                    Some(len),
                    Some(distance),
                    pad.position,
                    net,
                    format!(
                        "SMD To Plane: {len_s} > {dist_s} of track from {} to {}, which reaches the plane{on}",
                        c.text(pad.id.0),
                        c.text(via)
                    ),
                )
            }
            None => make(
                c,
                RuleType::SmdToPlane,
                ViolationKind::SmdToPlane,
                rule,
                layer,
                &[pad.id.0],
                None,
                Some(distance),
                pad.position,
                net,
                format!(
                    "SMD To Plane: {} has no track to a via that reaches the plane of its net{on}",
                    c.text(pad.id.0)
                ),
            ),
        };
        out.push(v);
    }
    out
}

/// Sampling step along the tracks of a differential pair.
const PAIR_STEP: f64 = (50 * tr_model::units::UNITS_PER_UM) as f64;

/// The centre line of a primitive as a polyline (an arc: its flattened polyline).
fn line_of(q: &Prim) -> Vec<Pt> {
    match &q.arc {
        Some(g) => g.poly.clone(),
        None => vec![q.a, q.b],
    }
}

/// Shortest distance between the centre lines of two primitives.
fn centre_gap(a: &Prim, b: &Prim) -> f64 {
    let (la, lb) = (line_of(a), line_of(b));
    let mut best = f64::INFINITY;
    for s in la.windows(2) {
        for t in lb.windows(2) {
            best = best.min(seg_seg_dist2(s[0], s[1], t[0], t[1]));
        }
    }
    best.sqrt()
}

/// The pair width and gap of a Differential Pairs Routing rule on copper layer `layer`: the layer's own values of
/// the record (`<LAYER>_MINWIDTH` … `<LAYER>_MAXGAP`) when the record has them, else the typed values (top layer
/// width, `MINLIMIT` / `MAXLIMIT` gap).
fn pair_values(c: &Ctx, rule: &tr_model::Rule, layer: u8) -> Option<(Range3, Range3)> {
    let RuleKind::DiffPair { width, gap, .. } = &rule.kind else {
        return None;
    };
    let (mut w, mut g) = (*width, *gap);
    let raw = |k: &str| {
        rule.raw
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| tr_model::rule_record::parse_length(v))
    };
    if let Some((name, _)) = c.board.rule_layer_keys().iter().find(|(_, l)| *l == layer) {
        let k = |s: &str| format!("{name}_{s}");
        if let (Some(lo), Some(hi)) = (raw(&k("MINWIDTH")), raw(&k("MAXWIDTH"))) {
            w = Range3 {
                min: lo,
                preferred: raw(&k("PREFWIDTH")).unwrap_or(lo),
                max: hi,
            };
        }
        if let (Some(lo), Some(hi)) = (raw(&k("MINGAP")), raw(&k("MAXGAP"))) {
            if hi > 0 {
                g = Range3 {
                    min: lo,
                    preferred: raw(&k("PREFGAP")).unwrap_or(lo),
                    max: hi,
                };
            }
        }
    }
    Some((w, g))
}

/// **Differential Pairs Routing**: per net of a pair –
/// - **Max Uncoupled Length**: the LONGEST CONTIGUOUS run of its tracks and arcs (sampled every 50 µm along the
///   centre line) that has no copper of the partner net on the same layer within the rule's largest gap (centre
///   lines no further apart than the gap plus both half widths); the escapes at the pads included. Uncoupled
///   stretches of primitives that meet end to end on the same layer are one run (a branch adds to the run it leaves).
///   Violation when the longest run is longer than the rule's Max Uncoupled Length. A pair with only one net routed
///   gets one row saying so.
/// - **Width**: every track / arc of the pair narrower than the rule's minimum or wider than its maximum width of
///   that layer (rules with a maximum width of 0 are not checked).
/// - **Gap**: every track / arc of the positive net closer to the copper of the negative net on the same layer than
///   the rule's minimum gap (edge to edge); one row per pair of primitives, smallest gap. A gap over the maximum is
///   the uncoupled length above.
pub(crate) fn uncoupled_length(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    let mut by_net: HashMap<NetId, Vec<usize>> = HashMap::new();
    for (i, q) in r.prims.iter().enumerate() {
        if !q.fill {
            by_net.entry(q.net).or_default().push(i);
        }
    }
    for pair in c.board.diff_pairs().iter() {
        let routed = |n: NetId| by_net.get(&n).map_or(0, Vec::len);
        if routed(pair.positive) + routed(pair.negative) == 0 {
            continue;
        }
        for (net, partner) in [
            (pair.positive, pair.negative),
            (pair.negative, pair.positive),
        ] {
            let Some(list) = by_net.get(&net) else {
                continue;
            };
            let first = &r.prims[list[0]];
            let Some(rule) = model_rule(c, &RuleType::DiffPairsRouting, first.id) else {
                continue;
            };
            let RuleKind::DiffPair { max_uncoupled, .. } = &rule.kind else {
                continue;
            };
            let limit = *max_uncoupled;
            let name = c.board.net_name(Some(net)).unwrap_or_default();
            // width of every primitive of the net
            for &i in list {
                let q = &r.prims[i];
                let Some((w, _)) = pair_values(c, rule, q.layer) else {
                    continue;
                };
                let width = 2 * q.hw;
                if w.max <= 0 || (width + TOL >= w.min && width <= w.max + TOL) {
                    continue;
                }
                let (word, limit_w) = if width < w.min {
                    ("narrower than", w.min)
                } else {
                    ("wider than", w.max)
                };
                let (w_s, lim_s) = mm_pair(width, limit_w);
                out.push(make(
                    c,
                    RuleType::DiffPairsRouting,
                    ViolationKind::PairWidth,
                    rule,
                    q.layer,
                    &[q.id],
                    Some(width),
                    Some(limit_w),
                    if q.arc.is_some() { q.a } else { mid(q.a, q.b) },
                    net,
                    format!(
                        "Differential Pairs Routing: {} of net {name} (pair {}) is {w_s} wide, {word} {lim_s} (pair width)",
                        c.text(q.id),
                        pair.name,
                    ),
                ));
            }
            if routed(partner) == 0 {
                out.push(make(
                    c,
                    RuleType::DiffPairsRouting,
                    ViolationKind::UncoupledLength,
                    rule,
                    first.layer,
                    &[first.id],
                    None,
                    Some(limit),
                    first.a,
                    net,
                    format!(
                        "Differential Pairs Routing: net {name} of pair {} is routed, its partner net is not",
                        pair.name
                    ),
                ));
                continue;
            }
            // gap: from the positive net only (one row per pair of primitives)
            if net == pair.positive {
                for &i in list {
                    let q = &r.prims[i];
                    let Some((_, g)) = pair_values(c, rule, q.layer) else {
                        continue;
                    };
                    if g.min <= 0 {
                        continue;
                    }
                    let bb = poly_rect(&line_of(q)).inflate(g.min + q.hw + TOL);
                    for j in r.near(partner, q.layer, bb) {
                        let o = &r.prims[j as usize];
                        if o.fill {
                            continue;
                        }
                        let gap = (centre_gap(q, o) - (q.hw + o.hw) as f64).round() as Coord;
                        if gap + TOL >= g.min {
                            continue;
                        }
                        let gap = gap.max(0);
                        let (gap_s, min_s) = mm_pair(gap, g.min);
                        out.push(make(
                            c,
                            RuleType::DiffPairsRouting,
                            ViolationKind::PairGap,
                            rule,
                            q.layer,
                            &[q.id, o.id],
                            Some(gap),
                            Some(g.min),
                            closest_mid(q, o),
                            net,
                            format!(
                                "Differential Pairs Routing: {} and {} of pair {} are {gap_s} apart < {min_s} (pair gap)",
                                c.text(q.id),
                                c.text(o.id),
                                pair.name,
                            ),
                        ));
                    }
                }
            }
            // uncoupled stretches per primitive, joined end to end into runs
            let mut parent: Vec<usize> = Vec::new();
            let mut len: Vec<f64> = Vec::new();
            let mut start: Vec<(Pt, usize)> = Vec::new();
            let mut ends: HashMap<(u8, Coord, Coord), Vec<usize>> = HashMap::new();
            for &i in list {
                let q = &r.prims[i];
                let gap_max = pair_values(c, rule, q.layer)
                    .map_or(0, |(_, g)| g.max.max(g.preferred).max(g.min));
                let mut cur: Option<usize> = None;
                let mut at_a = true;
                let pts = line_of(q);
                let segs = pts.len().saturating_sub(1);
                for (si, w) in pts.windows(2).enumerate() {
                    let l = dist(w[0], w[1]);
                    let n = (l / PAIR_STEP).ceil().max(1.0) as usize;
                    for k in 0..n {
                        let t = (k as f64 + 0.5) / n as f64;
                        let p = Pt::new(
                            w[0].x + ((w[1].x - w[0].x) as f64 * t).round() as Coord,
                            w[0].y + ((w[1].y - w[0].y) as f64 * t).round() as Coord,
                        );
                        let free = r.at(partner, q.layer, p, gap_max + q.hw, None).is_empty();
                        if free {
                            let node = *cur.get_or_insert_with(|| {
                                parent.push(parent.len());
                                len.push(0.0);
                                start.push((p, i));
                                if at_a {
                                    let key = snap(q.layer, q.a);
                                    ends.entry(key).or_default().push(parent.len() - 1);
                                }
                                parent.len() - 1
                            });
                            len[node] += l / n as f64;
                        } else {
                            cur = None;
                        }
                        at_a = false;
                        let last = si + 1 == segs && k + 1 == n;
                        if last {
                            if let Some(node) = cur {
                                ends.entry(snap(q.layer, q.b)).or_default().push(node);
                            }
                        }
                    }
                }
            }
            fn root(p: &mut [usize], mut x: usize) -> usize {
                while p[x] != x {
                    p[x] = p[p[x]];
                    x = p[x];
                }
                x
            }
            for nodes in ends.values() {
                for w in nodes.windows(2) {
                    let (a, b) = (root(&mut parent, w[0]), root(&mut parent, w[1]));
                    if a != b {
                        parent[a.max(b)] = a.min(b);
                    }
                }
            }
            let mut runs: HashMap<usize, f64> = HashMap::new();
            for (x, l) in len.iter().enumerate() {
                let rt = root(&mut parent, x);
                *runs.entry(rt).or_default() += l;
            }
            let Some((&rt, &longest)) = runs
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
            else {
                continue;
            };
            let longest = longest.round() as Coord;
            if longest <= limit + TOL {
                continue;
            }
            let (at, i) = start[rt];
            let q = &r.prims[i];
            let (long_s, lim_s) = mm_pair(longest, limit);
            out.push(make(
                c,
                RuleType::DiffPairsRouting,
                ViolationKind::UncoupledLength,
                rule,
                q.layer,
                &[q.id],
                Some(longest),
                Some(limit),
                at,
                net,
                format!(
                    "Differential Pairs Routing: net {name} of pair {} runs {long_s} without its partner > {lim_s} (max uncoupled length)",
                    pair.name,
                ),
            ));
        }
    }
    out
}

/// Grid key of an end point (1 µm cells) on a layer.
fn snap(layer: u8, p: Pt) -> (u8, Coord, Coord) {
    (layer, p.x.div_euclid(TOL), p.y.div_euclid(TOL))
}

fn mid(a: Pt, b: Pt) -> Pt {
    Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

fn poly_rect(p: &[Pt]) -> Rect {
    let mut r = Rect::new(p[0], p[0]);
    for q in p {
        r = r.union(Rect::new(*q, *q));
    }
    r
}

/// Middle of the closest points of the centre lines of two primitives (the marker of a gap row).
fn closest_mid(a: &Prim, b: &Prim) -> Pt {
    let (la, lb) = (line_of(a), line_of(b));
    let mut best = (f64::INFINITY, a.a);
    for s in la.windows(2) {
        for t in lb.windows(2) {
            for (x, u, v) in [
                (s[0], t[0], t[1]),
                (s[1], t[0], t[1]),
                (t[0], s[0], s[1]),
                (t[1], s[0], s[1]),
            ] {
                let y = foot(x, u, v);
                let d = dist(x, y);
                if d < best.0 {
                    best = (d, mid(x, y));
                }
            }
        }
    }
    best.1
}

/// Foot of the perpendicular from `p` on the segment `a`–`b`.
fn foot(p: Pt, a: Pt, b: Pt) -> Pt {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        ((((p.x - a.x) as f64) * dx + ((p.y - a.y) as f64) * dy) / l2).clamp(0.0, 1.0)
    };
    Pt::new(
        a.x + (dx * t).round() as Coord,
        a.y + (dy * t).round() as Coord,
    )
}

/// Direction of primitive `q` at the point `p` of its centre line: away from the end `p` sits on (`into` = `true`
/// for end A, `false` for end B), or along the body for a point on the body. An arc gives its tangent.
fn dir_at(q: &Prim, p: Pt, from_a: bool) -> (f64, f64) {
    match &q.arc {
        None => {
            if from_a {
                unit(q.a, q.b)
            } else {
                unit(q.b, q.a)
            }
        }
        Some(g) => {
            let (rx, ry) = ((p.x - g.c.x) as f64, (p.y - g.c.y) as f64);
            let n = (rx * rx + ry * ry).sqrt().max(1.0);
            // the sweep runs counter-clockwise from end A
            if from_a {
                (-ry / n, rx / n)
            } else {
                (ry / n, -rx / n)
            }
        }
    }
}

/// Angles below this are two pieces of copper on top of each other (the same direction), not a corner.
const OVERLAP_DEG: f64 = 0.5;
/// Angle tolerance of the comparison with the rule's limit.
const ANGLE_TOL_DEG: f64 = 0.01;

/// **Acute Angle** (engine only: no rule of this type can be stored yet – spec Q-052 §2): where two tracks / arcs
/// of a net meet on a layer, the angle between their centre lines, each taken away from the meeting point (an arc
/// by its tangent there). Two pieces that go on straight make 180°, a right-angle corner 90°. A track end on the
/// body of another track (a T) makes two angles – the smaller one counts. Violation when the angle is smaller than
/// the rule's minimum. Pieces that lie on top of each other (under 0.5°) are one piece of copper and not a corner.
/// With the rule's Tracks Only off, the angle between a track and the edge of the rectangular SMD pad it leaves
/// is checked too (other pad shapes, through-hole pads, fills and poured copper are NOT looked at).
pub(crate) fn acute_angle(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    let limit_of = |id: u64| -> Option<(&tr_model::Rule, f64, bool)> {
        let rule = model_rule(c, &RuleType::AcuteAngle, id)?;
        match rule.kind {
            RuleKind::AcuteAngle {
                min_angle_deg,
                tracks_only,
            } => Some((rule, min_angle_deg, tracks_only)),
            _ => None,
        }
    };
    for (i, q) in r.prims.iter().enumerate() {
        if q.fill {
            continue;
        }
        let Some((rule, min, _)) = limit_of(q.id) else {
            continue;
        };
        for from_a in [true, false] {
            let p = if from_a { q.a } else { q.b };
            let di = dir_at(q, p, from_a);
            for (j, hit) in r.at(q.net, q.layer, p, q.hw, Some(i)) {
                let nx = &r.prims[j];
                // a corner of two ends is taken once, from the primitive with the smaller id
                if nx.fill || (hit != Hit::Body && nx.id < q.id) {
                    continue;
                }
                let dj = dir_at(nx, p, hit != Hit::B);
                let dot = (di.0 * dj.0 + di.1 * dj.1).clamp(-1.0, 1.0);
                let angle = match hit {
                    Hit::Body => dot.abs().acos().to_degrees(),
                    _ => dot.acos().to_degrees(),
                };
                if angle < OVERLAP_DEG || angle + ANGLE_TOL_DEG >= min {
                    continue;
                }
                let (ang_s, min_s) = f64_pair(angle, min, 1, 6);
                let message = format!(
                    "Acute Angle: {} and {} meet at {ang_s}° < {min_s}°{}",
                    c.text(q.id),
                    c.text(nx.id),
                    c.layer_text(Some(Layer::Copper(q.layer)))
                );
                out.push(make(
                    c,
                    RuleType::AcuteAngle,
                    ViolationKind::AcuteAngle,
                    rule,
                    q.layer,
                    &[q.id, nx.id],
                    None,
                    None,
                    p,
                    q.net,
                    message,
                ));
            }
        }
    }
    // tracks to the edges of rectangular SMD pads
    for (pad, net, layer, _, exits) in smd_exits(r) {
        let Some(PadShape::Simple {
            kind: PadShapeKind::Rect | PadShapeKind::RoundedRect { .. },
            size_x,
            size_y,
            offset,
        }) = pad.shape_on(layer, r.n)
        else {
            continue;
        };
        let (hx, hy) = (size_x / 2, size_y / 2);
        for e in exits {
            let q = &r.prims[e.prim];
            let Some((rule, min, false)) = limit_of(q.id) else {
                continue;
            };
            let local = |p: Pt| {
                let u = p.rotated(pad.position, -pad.rotation);
                (
                    u.x - pad.position.x - offset.x,
                    u.y - pad.position.y - offset.y,
                )
            };
            let (x, y) = local(e.at);
            let (ix, iy) = local(e.inside);
            let (ox, oy) = local(e.outside);
            let d = unit(Pt::new(ix, iy), Pt::new(ox, oy));
            let (gx, gy) = (hx - x.abs(), hy - y.abs());
            if gx <= q.hw && gy <= q.hw {
                // through a corner of the pad: no single edge to measure against
                continue;
            }
            // the edge crossed is the nearer one; it runs along y when it is an x edge
            let along = if gx <= gy { d.1.abs() } else { d.0.abs() };
            let angle = along.clamp(0.0, 1.0).acos().to_degrees();
            if angle + ANGLE_TOL_DEG >= min {
                continue;
            }
            let (ang_s, min_s) = f64_pair(angle, min, 1, 6);
            let message = format!(
                "Acute Angle: {} leaves the edge of {} at {ang_s}° < {min_s}°{}",
                c.text(q.id),
                c.text(pad.id.0),
                c.layer_text(Some(Layer::Copper(layer)))
            );
            out.push(make(
                c,
                RuleType::AcuteAngle,
                ViolationKind::AcuteAngle,
                rule,
                layer,
                &[q.id, pad.id.0],
                None,
                None,
                e.at,
                net,
                message,
            ));
        }
    }
    out
}

/// Width of the pad copper across the direction `d` (given in the pad's own frame).
fn pad_width_across(kind: &PadShapeKind, size_x: Coord, size_y: Coord, d: (f64, f64)) -> f64 {
    let (sx, sy) = (size_x as f64, size_y as f64);
    // the normal of the direction is (-d.1, d.0)
    let (nx, ny) = (d.1.abs(), d.0.abs());
    match kind {
        // a circle, or a stadium: the short side everywhere plus the straight part seen across
        PadShapeKind::Round => {
            let short = sx.min(sy);
            short + (sx - short) * nx + (sy - short) * ny
        }
        // the box (rounded, cut and chamfered corners are not taken off)
        _ => sx * nx + sy * ny,
    }
}

/// **SMD Neck-Down** (engine only: no rule of this type can be stored yet – spec Q-052 §2): for every track that
/// leaves an SMD pad, the track's width in percent of the pad's width – the pad copper measured across the track's
/// direction (a rectangle by its box, a round or stadium pad exactly). Violation when the share is larger than the
/// rule's percentage. Arcs that leave a pad and custom-shape pads are not measured.
pub(crate) fn smd_neck_down(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    for (pad, net, layer, _, exits) in smd_exits(r) {
        let Some(PadShape::Simple {
            kind,
            size_x,
            size_y,
            ..
        }) = pad.shape_on(layer, r.n)
        else {
            continue;
        };
        let Some(rule) = model_rule(c, &RuleType::SmdNeckDown, pad.id.0) else {
            continue;
        };
        let RuleKind::SmdNeckDown { percent } = rule.kind else {
            continue;
        };
        for e in exits {
            let q = &r.prims[e.prim];
            let turn = |p: Pt| p.rotated(pad.position, -pad.rotation);
            let d = unit(turn(e.inside), turn(e.outside));
            let across = pad_width_across(kind, *size_x, *size_y, d);
            if across < 1.0 {
                continue;
            }
            let width = 2 * q.hw;
            let share = width as f64 * 100.0 / across;
            if share <= percent + 1e-6 {
                continue;
            }
            let across = across.round() as Coord;
            let (share_s, pct_s) = f64_pair(share, percent, 1, 6);
            let message = format!(
                "SMD Neck-Down: {} is {} wide on {} which is {} across – {share_s} % > {pct_s} %{}",
                c.text(q.id),
                mm_text(width),
                c.text(pad.id.0),
                mm_text(across),
                c.layer_text(Some(Layer::Copper(layer)))
            );
            out.push(make(
                c,
                RuleType::SmdNeckDown,
                ViolationKind::SmdNeckDown,
                rule,
                layer,
                &[pad.id.0, q.id],
                Some(width),
                Some((across as f64 * percent / 100.0).round() as Coord),
                e.at,
                net,
                message,
            ));
        }
    }
    out
}

/// Rule types whose check exists as an engine only: their file keys are UNVERIFIED, so no board file can hold a
/// rule of the type and the Design Rule Checker cannot tick them (spec Q-052 §2, DECISIONS N-046). A caller that
/// builds such a rule in code and names the type in [`crate::BatchOptions::types`] gets it checked.
pub const ENGINE_ONLY: [RuleType; 2] = [RuleType::AcuteAngle, RuleType::SmdNeckDown];

/// The checks of this module for the ticked `types`.
pub(crate) fn connectivity_family(c: &Ctx, types: &BTreeSet<RuleType>) -> Vec<Violation> {
    let want = [
        RuleType::NetAntennae,
        RuleType::SmdToCorner,
        RuleType::SmdEntry,
        RuleType::SmdToPlane,
        RuleType::DiffPairsRouting,
        RuleType::AcuteAngle,
        RuleType::SmdNeckDown,
    ];
    // nothing ticked, or no enabled rule of these types on the board: the index is not built
    let has = |t: &RuleType| types.contains(t) && c.rules.of_type(t).iter().any(|r| r.enabled);
    if !want.iter().any(has) {
        return Vec::new();
    }
    let r = Routed::build(c.board);
    let mut out = Vec::new();
    if has(&RuleType::NetAntennae) {
        out.extend(net_antennae(c, &r));
    }
    if has(&RuleType::SmdToCorner) {
        out.extend(smd_to_corner(c, &r));
    }
    if has(&RuleType::SmdEntry) {
        out.extend(smd_entry(c, &r));
    }
    if has(&RuleType::SmdToPlane) {
        out.extend(smd_to_plane(c, &r));
    }
    if has(&RuleType::DiffPairsRouting) {
        out.extend(uncoupled_length(c, &r));
    }
    if has(&RuleType::AcuteAngle) {
        out.extend(acute_angle(c, &r));
    }
    if has(&RuleType::SmdNeckDown) {
        out.extend(smd_neck_down(c, &r));
    }
    out
}
