//! Fanout: a short track and a through via for every SMD pad with a net of the chosen components.
//!
//! How a place is found (own design):
//!
//! 1. A list of stubs per pad, best first. Pads in rows (QFN, SOIC, chips) go straight away from the pad along its row
//!    side, longer and longer, then with a 45° bend. Balls of a grid (BGA) go diagonally to the middle between four
//!    balls. *Out* and *In* are measured from the middle of the part; *Alternate* takes turns from pad to pad.
//! 2. The router's own board view ([`World`]) drops the stubs that hit something. Pads are taken in their order; when
//!    some find no place, they go first in a second and third try, and the best try counts.
//! 3. The design rule check itself says yes or no to every stub that is left ([`Fit`]), and once more to the finished
//!    plan. A stub it has a finding for is replaced by the next one of the list or given up.
//!
//! Sizes come from the rules Width and Routing Via Style of each net. A track is never wider than its pad unless the
//! rule's minimum asks for it. Vias do not go into pads.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use tr_check::fit::Fit;
use tr_model::units::{file_len, set_file_unit, to_mm, UNITS_PER_UM};
use tr_model::{
    Board, BoardBuilder, ComponentId, Coord, Layer, NetId, ObjKind, ObjectId, Pad, PadId, PadShape,
    PadStack, Point,
};
use tr_route::item::{Item, Shape, WithMargin};
use tr_route::model::BoardRules;
use tr_route::world::World;

/// Which way the stubs leave their pads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Away from the middle of the part.
    Out,
    /// Towards the middle of the part.
    In,
    /// One out, the next one in.
    Alternate,
}

/// Which size of the rules is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sizes {
    Preferred,
    Minimum,
}

/// What the user sets in the Fanout window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub direction: Direction,
    pub sizes: Sizes,
    /// Longest stub, measured from the edge of the pad to the middle of the via.
    pub max_length: Coord,
    /// Length step of the file the board is saved to (`tr_model::units::file_unit`): every new point lies on it.
    pub file_unit: Coord,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            direction: Direction::Out,
            sizes: Sizes::Preferred,
            max_length: tr_model::mm(3.0),
            file_unit: tr_model::units::file_unit(),
        }
    }
}

/// One planned stub: a track along `path` from the middle of the pad's copper to the via.
#[derive(Debug, Clone, PartialEq)]
pub struct Stub {
    pub pad: PadId,
    pub net: NetId,
    pub layer: Layer,
    pub path: Vec<Point>,
    pub width: Coord,
    pub via: Point,
    pub diameter: Coord,
    pub hole: Coord,
}

/// A pad without a place, and what is in the way.
#[derive(Debug, Clone, PartialEq)]
pub struct NoPlace {
    pub pad: PadId,
    /// "U1-3 (GND)".
    pub name: String,
    pub reason: String,
}

/// The answer of [`plan`]: the stubs to place and the pads that get none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub stubs: Vec<Stub>,
    pub no_place: Vec<NoPlace>,
    /// Pads that already have a track or a via.
    pub routed: usize,
    /// SMD pads without a net.
    pub no_net: usize,
    /// The caller stopped the work: the plan is empty.
    pub stopped: bool,
}

/// How often the finished plan is changed after the whole-board checks before what is left is given up.
const REPAIRS: usize = 4;
/// Stubs of one pad the design rule check is asked about.
const ASK_MAX: usize = 24;
/// The router sees some shapes a little larger than they are; the check decides about what is this close.
const NEAR: Coord = 3 * UNITS_PER_UM;
/// Length step of the stubs tried.
const STEP: Coord = 50 * UNITS_PER_UM;
/// No stub list grows past this, whatever the lengths are.
const LIST_MAX: usize = 4_000;

/// Put the planned copper into a running edit; returns the new objects, stub by stub.
pub fn apply(b: &mut BoardBuilder, stubs: &[Stub]) -> Vec<ObjectId> {
    let mut out = Vec::new();
    for s in stubs {
        for w in s.path.windows(2) {
            out.push(
                b.add_track(s.layer, w[0], w[1], s.width, Some(s.net))
                    .into(),
            );
        }
        out.push(b.add_via(s.via, s.diameter, s.hole, Some(s.net)).into());
    }
    out
}

/// Name of a pad for lists: "U1-3 (GND)".
pub fn pad_name(board: &Board, p: &Pad) -> String {
    let part = p
        .component
        .and_then(|c| board.component(c))
        .map(|c| c.designator.as_str());
    let name = match part {
        Some(d) => format!("{d}-{}", p.name),
        None => p.name.clone(),
    };
    match board.net_name(p.net) {
        Some(n) => format!("{name} ({n})"),
        None => name,
    }
}

/// One pad to fan out, in the frame of its part (x, y along the part's sides, the middle of its pads at 0, 0).
struct Job {
    pad: PadId,
    net: NetId,
    layer: Layer,
    width: Coord,
    diameter: Coord,
    hole: Coord,
    /// Stubs to try, best first; `used` = the next one.
    tries: Vec<Vec<Point>>,
}

impl Job {
    fn stub(&self, path: &[Point]) -> Stub {
        Stub {
            pad: self.pad,
            net: self.net,
            layer: self.layer,
            path: path.to_vec(),
            width: self.width,
            via: path[path.len() - 1],
            diameter: self.diameter,
            hole: self.hole,
        }
    }
}

type V = (f64, f64);

fn add(a: V, b: V, k: f64) -> V {
    (a.0 + b.0 * k, a.1 + b.1 * k)
}

fn turn(v: V, deg: f64) -> V {
    // exact for right angles, so that a part at 90° gets the same stubs as at 0°
    let (s, c) = match deg.rem_euclid(360.0) {
        0.0 => (0.0, 1.0),
        90.0 => (1.0, 0.0),
        180.0 => (0.0, -1.0),
        270.0 => (-1.0, 0.0),
        a => a.to_radians().sin_cos(),
    };
    (v.0 * c - v.1 * s, v.0 * s + v.1 * c)
}

/// Middle and half size of a pad's copper: board position, half extents along the pad's own axes.
fn copper(p: &Pad, s: &PadShape) -> (Point, V) {
    let (hx, hy, off) = s.half_extent();
    let o = turn((off.x as f64, off.y as f64), p.rotation);
    (
        p.position + Point::new(o.0.round() as Coord, o.1.round() as Coord),
        (hx as f64, hy as f64),
    )
}

/// A pad of the part in the part's frame.
struct Local {
    id: PadId,
    /// Middle of the copper.
    c: V,
    /// Half extents along the pad's own axes and the angle of those axes in the part's frame.
    half: V,
    deg: f64,
}

impl Local {
    /// How far the copper's box reaches from its middle along the unit vector `u`.
    fn reach(&self, u: V) -> f64 {
        let v = turn(u, -self.deg);
        // the ray leaves the box where its first coordinate reaches the side
        let along = |h: f64, k: f64| {
            if k.abs() < 1e-9 {
                f64::MAX
            } else {
                h / k.abs()
            }
        };
        along(self.half.0, v.0).min(along(self.half.1, v.1))
    }
    /// The unit vector of the long side, if the pad has one.
    fn long_side(&self) -> Option<V> {
        let (a, b) = self.half;
        if a > 1.1 * b {
            Some(turn((1.0, 0.0), self.deg))
        } else if b > 1.1 * a {
            Some(turn((0.0, 1.0), self.deg))
        } else {
            None
        }
    }
}

/// The pads of one part: frame, extent and whether they stand in a grid.
struct Part {
    rotation: f64,
    pads: Vec<Local>,
    half: V,
    /// Pitch along x and y when most pads have neighbours on both axes (a BGA).
    grid: Option<V>,
}

impl Part {
    fn new(board: &Board, c: ComponentId) -> Option<Part> {
        let comp = board.component(c)?;
        let rotation = comp.rotation;
        let mut pads: Vec<Local> = board
            .pads()
            .iter()
            .filter(|p| p.component == Some(c))
            .filter_map(|p| {
                let PadStack::Smd { shape, .. } = &p.stack else {
                    return None;
                };
                let (at, half) = copper(p, shape);
                let d = at - comp.position;
                Some(Local {
                    id: p.id,
                    c: turn((d.x as f64, d.y as f64), -rotation),
                    half,
                    deg: p.rotation - rotation,
                })
            })
            .collect();
        if pads.is_empty() {
            return None;
        }
        let (mut lo, mut hi) = (pads[0].c, pads[0].c);
        for p in &pads {
            lo = (lo.0.min(p.c.0), lo.1.min(p.c.1));
            hi = (hi.0.max(p.c.0), hi.1.max(p.c.1));
        }
        let mid = ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0);
        for p in &mut pads {
            p.c = (p.c.0 - mid.0, p.c.1 - mid.1);
        }
        let mut part = Part {
            rotation,
            pads,
            half: ((hi.0 - lo.0) / 2.0, (hi.1 - lo.1) / 2.0),
            grid: None,
        };
        part.grid = part.find_grid();
        Some(part)
    }

    /// Smallest distance to the next pad in the same row and in the same column, over all pads; a grid when most pads
    /// have both neighbours at that pitch.
    fn find_grid(&self) -> Option<V> {
        let same = |a: f64, b: f64| (a - b).abs() < 10.0 * UNITS_PER_UM as f64;
        // the next pad along one axis, per pad (rows and columns sorted once: large parts stay fast)
        let next = |x: fn(V) -> f64, y: fn(V) -> f64| -> Vec<Option<f64>> {
            let mut order: Vec<usize> = (0..self.pads.len()).collect();
            order.sort_by(|a, b| {
                let (p, q) = (self.pads[*a].c, self.pads[*b].c);
                let row = |v: f64| (v / (20.0 * UNITS_PER_UM as f64)).round() as i64;
                (row(y(p)), x(p))
                    .partial_cmp(&(row(y(q)), x(q)))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut out = vec![None; self.pads.len()];
            for w in order.windows(2) {
                let (p, q) = (self.pads[w[0]].c, self.pads[w[1]].c);
                let d = x(q) - x(p);
                if same(y(p), y(q)) && d > 0.0 {
                    for i in [w[0], w[1]] {
                        out[i] = Some(out[i].map_or(d, |o: f64| o.min(d)));
                    }
                }
            }
            out
        };
        let h = next(|p| p.0, |p| p.1);
        let v = next(|p| p.1, |p| p.0);
        let least = |l: &[Option<f64>]| l.iter().flatten().copied().reduce(f64::min);
        let (px, py) = (least(&h)?, least(&v)?);
        if px > 2.0 * py || py > 2.0 * px {
            return None;
        }
        let both = h
            .iter()
            .zip(&v)
            .filter(|(a, b)| a.is_some_and(|d| d < 1.1 * px) && b.is_some_and(|d| d < 1.1 * py))
            .count();
        (2 * both > self.pads.len()).then_some((px, py))
    }

    /// The direction away from the middle of the part for a pad in a row; `None` = the pad is in the middle.
    fn outward(&self, p: &Local) -> Option<V> {
        let away = |u: V| p.c.0 * u.0 + p.c.1 * u.1;
        let sign = |u: V| if away(u) < 0.0 { (-u.0, -u.1) } else { u };
        // a lead points away from the body, also next to a corner
        if let Some(u) = p.long_side() {
            let ext = self.half.0 * u.0.abs() + self.half.1 * u.1.abs();
            if away(u).abs() > 0.25 * ext && ext > 0.0 {
                return Some(sign(u));
            }
        }
        let part = |v: f64, h: f64| if h > 0.0 { v.abs() / h } else { 0.0 };
        let (x, y) = (part(p.c.0, self.half.0), part(p.c.1, self.half.1));
        if x.max(y) < 0.05 {
            None
        } else if x >= y {
            Some(sign((1.0, 0.0)))
        } else {
            Some(sign((0.0, 1.0)))
        }
    }

    /// Which pads go inwards with [`Direction::Alternate`]: every second one of a side, or of a chess board of balls.
    fn alternate(&self) -> BTreeSet<PadId> {
        let mut out = BTreeSet::new();
        if let Some((px, py)) = self.grid {
            for p in &self.pads {
                let k = (p.c.0 / px + self.half.0 / px).round()
                    + (p.c.1 / py + self.half.1 / py).round();
                if k as i64 % 2 != 0 {
                    out.insert(p.id);
                }
            }
            return out;
        }
        let mut sides: BTreeMap<(i8, i8), Vec<(f64, PadId)>> = BTreeMap::new();
        for p in &self.pads {
            if let Some(u) = self.outward(p) {
                let along = p.c.0 * u.1.abs() + p.c.1 * u.0.abs();
                sides
                    .entry((u.0.round() as i8, u.1.round() as i8))
                    .or_default()
                    .push((along, p.id));
            }
        }
        for side in sides.values_mut() {
            side.sort_by(|a, b| a.0.total_cmp(&b.0));
            out.extend(side.iter().skip(1).step_by(2).map(|x| x.1));
        }
        out
    }

    /// The stubs of a pad in the part's frame, relative to the middle of its copper; best first.
    fn tries(&self, p: &Local, inward: bool, via_r: f64, gap: f64, max: f64) -> Vec<Vec<V>> {
        if let Some((px, py)) = self.grid {
            let sign = |v: f64| if (v < 0.0) != inward { -1.0 } else { 1.0 };
            let (sx, sy) = (sign(p.c.0), sign(p.c.1));
            let d = |sx: f64, sy: f64| vec![(sx * px / 2.0, sy * py / 2.0)];
            // the ball's own quarter, then the two beside it – never the opposite one
            return vec![d(sx, sy), d(-sx, sy), d(sx, -sy)];
        }
        let dirs: Vec<V> = match self.outward(p) {
            Some(u) if inward => vec![(-u.0, -u.1)],
            Some(u) => vec![u],
            None => vec![(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)],
        };
        let step = (STEP as f64).max(max / 60.0);
        let mut out: Vec<Vec<V>> = Vec::new();
        for u in &dirs {
            let edge = p.reach(*u);
            let mut l = via_r + gap;
            while l <= max && out.len() < LIST_MAX {
                out.push(vec![add((0.0, 0.0), *u, edge + l)]);
                l += step;
            }
        }
        let mut bent: Vec<(f64, Vec<V>)> = Vec::new();
        for u in &dirs {
            let edge = p.reach(*u);
            let side = (-u.1, u.0);
            let mut a = 0.0;
            while a <= max {
                let corner = add((0.0, 0.0), *u, edge + a);
                let mut b = 2.0 * step;
                // `b` along both legs of the 45° part
                while a + b * std::f64::consts::SQRT_2 <= max && bent.len() < LIST_MAX {
                    if a + b >= via_r + gap {
                        for s in [1.0, -1.0] {
                            let end = add(add(corner, *u, b), side, s * b);
                            bent.push((a + b * std::f64::consts::SQRT_2, vec![corner, end]));
                        }
                    }
                    b += 2.0 * step;
                }
                a += 2.0 * step;
            }
        }
        bent.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.extend(bent.into_iter().map(|b| b.1));
        out
    }
}

/// Does the pad already have a track, an arc or a via?
fn is_routed(world: &World, board: &Board, p: &Pad, layer: u8) -> bool {
    let bb = p.bbox();
    let me: Vec<Item> = world
        .query_bbox(&tr_route::geom::BBox::of_points(bb.min, bb.max))
        .into_iter()
        .filter(|i| world.origin(*i) == Some(p.id.into()))
        .filter_map(|i| world.get(i).cloned())
        .collect();
    world
        .query_bbox(&tr_route::geom::BBox::of_points(bb.min, bb.max))
        .into_iter()
        .filter_map(|i| Some((i, world.get(i)?)))
        .any(|(i, it)| {
            // tracks and vias keep their id as item id, arcs have an origin
            let o = world.origin(i).unwrap_or(ObjectId(i));
            matches!(
                board.kind_of(o),
                Some(ObjKind::Track | ObjKind::Arc | ObjKind::Via)
            ) && Some(it.net) == p.net
                && it.on_layer(layer)
                && me.iter().any(|m| m.gap_to(it) <= 0.0)
        })
}

/// What a stub hits first on the router's board, as a text; `None` = nothing.
fn hit(world: &World, board: &Board, s: &Stub) -> Option<String> {
    let rules = BoardRules::with_overrides(board, world).new_via_hole(s.hole);
    hit_with(world, board, &rules, s, true)
}

fn items(s: &Stub, copper: u8) -> Vec<Item> {
    let Layer::Copper(layer) = s.layer else {
        return Vec::new();
    };
    let item = |shape| Item {
        id: 0,
        net: s.net,
        shape,
        locked: true,
    };
    let mut v = vec![item(Shape::Via {
        p: s.via,
        diameter: s.diameter,
        layers: (0, copper.saturating_sub(1)),
    })];
    v.extend(s.path.windows(2).map(|w| {
        item(Shape::Track {
            a: w[0],
            b: w[1],
            width: s.width,
            layer,
        })
    }));
    v
}

fn hit_with(
    world: &World,
    board: &Board,
    rules: &BoardRules,
    s: &Stub,
    name: bool,
) -> Option<String> {
    let near = WithMargin(rules, -NEAR);
    let list = items(s, board.copper_count().max(1));
    for it in &list {
        if world.is_clear(it, &near) {
            continue;
        }
        if !name {
            return Some(String::new());
        }
        let first = world.colliding(it, &near).into_iter().next();
        let what = first.map(|i| describe(world, board, i));
        return Some(what.unwrap_or_else(|| "copper".into()));
    }
    // no via in a pad, also not in one of its own net
    let via = &list[0];
    for i in world.query_bbox(&via.bbox()) {
        let Some(it) = world.get(i) else { continue };
        let Some(o) = world.origin(i) else { continue };
        if it.net == s.net && board.kind_of(o) == Some(ObjKind::Pad) && it.gap_to(via) < 0.0 {
            return Some(describe(world, board, i));
        }
    }
    None
}

fn describe(world: &World, board: &Board, i: u64) -> String {
    let Some(it) = world.get(i) else {
        return "copper".into();
    };
    if tr_route::item::is_wall_net(it.net) {
        return "the board edge or a keep-out".into();
    }
    let net = board
        .net_name(tr_route::item::model_net(it.net))
        .map(|n| format!(" ({n})"))
        .unwrap_or_default();
    let o = world.origin(i).unwrap_or(ObjectId(i));
    match board.kind_of(o) {
        Some(ObjKind::Pad) => match board.pad(PadId(o.0)) {
            Some(p) => format!("pad {}", pad_name(board, p)),
            None => "a pad".into(),
        },
        Some(ObjKind::Via) => format!("a via{net}"),
        Some(ObjKind::Track | ObjKind::Arc) => format!("a track{net}"),
        Some(_) => format!("other copper{net}"),
        None => format!("the stub of another pad{net}"),
    }
}

/// The jobs of `parts`: one per SMD pad with a net and without routing.
fn jobs(
    board: &Board,
    world: &World,
    parts: &[ComponentId],
    o: &Options,
    plan: &mut Plan,
) -> Vec<Job> {
    let mut out = Vec::new();
    let known: BTreeSet<ComponentId> = parts.iter().copied().collect();
    for part in known.iter().filter_map(|c| Part::new(board, *c)) {
        let inwards = match o.direction {
            Direction::Out => BTreeSet::new(),
            Direction::In => part.pads.iter().map(|p| p.id).collect(),
            Direction::Alternate => part.alternate(),
        };
        for l in &part.pads {
            let Some(p) = board.pad(l.id) else { continue };
            let PadStack::Smd { layer, shape } = &p.stack else {
                continue;
            };
            let Layer::Copper(k) = *layer else { continue };
            let Some(net) = p.net else {
                plan.no_net += 1;
                continue;
            };
            if is_routed(world, board, p, k) {
                plan.routed += 1;
                continue;
            }
            let w = board.width_rule(Some(net), *layer);
            let (d, h) = board.via_style(Some(net));
            let (width, diameter, hole) = match o.sizes {
                Sizes::Preferred => (w.preferred, d.preferred, h.preferred),
                Sizes::Minimum => (w.min, d.min, h.min),
            };
            let (at, half) = copper(p, shape);
            let narrow = (2.0 * half.0.min(half.1)) as Coord;
            // a rule without limits gives no usable size
            let width = width.min(narrow).max(w.min).max(1);
            let (diameter, hole) = (diameter.max(1), hole.max(1).min(diameter.max(1)));
            let gap = board.clearance(Some(net), None, *layer).max(0);
            let tries = part
                .tries(
                    l,
                    inwards.contains(&l.id),
                    diameter as f64 / 2.0,
                    gap as f64,
                    o.max_length.max(0) as f64,
                )
                .into_iter()
                .map(|path| {
                    let mut pts = vec![at];
                    pts.extend(path.into_iter().map(|v| {
                        let v = turn(v, part.rotation);
                        Point::new(
                            file_len(at.x + v.0.round() as Coord),
                            file_len(at.y + v.1.round() as Coord),
                        )
                    }));
                    pts[0] = Point::new(file_len(at.x), file_len(at.y));
                    pts
                })
                .collect();
            out.push(Job {
                pad: l.id,
                net,
                layer: *layer,
                width,
                diameter,
                hole,
                tries,
            });
        }
    }
    out
}

/// Choose stubs with the router's view only, pads in the order `order`: index of the stub per job.
fn choose(
    board: &Board,
    world: &World,
    jobs: &[Job],
    order: &[usize],
    stop: &AtomicBool,
) -> Vec<Option<usize>> {
    let mut w = world.clone();
    let mut out = vec![None; jobs.len()];
    for &j in order {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let job = &jobs[j];
        let found = {
            let rules = BoardRules::with_overrides(board, &w).new_via_hole(job.hole);
            job.tries
                .iter()
                .position(|t| hit_with(&w, board, &rules, &job.stub(t), false).is_none())
        };
        if let Some(k) = found {
            for it in items(&job.stub(&job.tries[k]), board.copper_count().max(1)) {
                w.insert(it);
            }
            out[j] = Some(k);
        }
    }
    out
}

/// Plan the fanout of the components `parts`. Runs long on a large board: call it on a worker thread; `stop` ends it.
pub fn plan(board: &Board, parts: &[ComponentId], o: &Options, stop: &AtomicBool) -> Plan {
    set_file_unit(o.file_unit);
    let halt = || stop.load(Ordering::Relaxed);
    let stopped = || Plan {
        stopped: true,
        ..Plan::default()
    };
    let mut plan = Plan::default();
    let mut fit = Fit::new(board);
    let bare = fit.board().clone();
    let world = tr_route::model::import(&bare);
    let jobs = jobs(&bare, &world, parts, o, &mut plan);
    if jobs.is_empty() {
        return plan;
    }
    // up to three orders, the pads without a place first in the next one
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    let mut best: Option<(usize, Vec<usize>)> = None;
    for _ in 0..3 {
        if halt() {
            return stopped();
        }
        let got = choose(&bare, &world, &jobs, &order, stop);
        let failed: Vec<usize> = order
            .iter()
            .copied()
            .filter(|j| got[*j].is_none())
            .collect();
        if best.as_ref().is_none_or(|(n, _)| failed.len() < *n) {
            best = Some((failed.len(), order.clone()));
        }
        if failed.is_empty() {
            break;
        }
        let rest: Vec<usize> = order
            .iter()
            .copied()
            .filter(|j| got[*j].is_some())
            .collect();
        order = failed.into_iter().chain(rest).collect();
    }
    let order = best.map(|b| b.1).unwrap_or(order);

    // the design rule check has the word
    let mut w = world.clone();
    let mut state = Placed {
        next: vec![0; jobs.len()],
        kept: vec![None; jobs.len()],
        why: vec![String::new(); jobs.len()],
    };
    for &j in &order {
        if halt() {
            return stopped();
        }
        state.place(&bare, &mut w, &mut fit, &jobs, j);
    }
    for round in 0..=REPAIRS {
        if halt() {
            return stopped();
        }
        let bad = fit.batch_findings(&bare);
        let mut hurt: BTreeMap<usize, String> = BTreeMap::new();
        for v in &bad {
            let kept = |f: &dyn Fn(usize, &Kept) -> bool| -> Vec<usize> {
                let all = state.kept.iter().enumerate();
                all.filter(|(j, k)| k.as_ref().is_some_and(|k| f(*j, k)))
                    .map(|x| x.0)
                    .collect()
            };
            let mut owners = kept(&|_, k| v.objects.iter().any(|o| k.ids.contains(o)));
            if owners.is_empty() {
                // a finding about a whole net (a pair net that runs without its partner) may name older copper of it
                let named = |j: usize| bare.net_name(Some(jobs[j].net));
                owners = kept(&|j, _| named(j).is_some_and(|n| v.nets.iter().any(|x| x == n)));
            }
            for j in owners {
                hurt.entry(j).or_insert_with(|| v.message.clone());
            }
        }
        if hurt.is_empty() {
            break;
        }
        for (j, why) in &hurt {
            state.take_back(&mut w, &mut fit, *j);
            state.why[*j] = why.clone();
        }
        // in the last round what is left is given up
        if round < REPAIRS {
            for j in hurt.keys() {
                state.place(&bare, &mut w, &mut fit, &jobs, *j);
            }
        }
    }
    for (j, job) in jobs.iter().enumerate() {
        match &state.kept[j] {
            Some(k) => plan.stubs.push(job.stub(&job.tries[k.index])),
            None => {
                let first = job.tries.first().map(|t| job.stub(t));
                let reason = if !state.why[j].is_empty() {
                    state.why[j].clone()
                } else {
                    match first {
                        None => format!(
                            "no stub fits into the length of {:.2} mm",
                            to_mm(o.max_length)
                        ),
                        Some(s) => match hit(&w, &bare, &s) {
                            Some(what) => format!("no free place, {what} is in the way"),
                            None => "no free place".into(),
                        },
                    }
                };
                plan.no_place.push(NoPlace {
                    pad: job.pad,
                    name: bare
                        .pad(job.pad)
                        .map(|p| pad_name(&bare, p))
                        .unwrap_or_default(),
                    reason,
                });
            }
        }
    }
    plan
}

/// A stub that is on the scratch board.
#[derive(Debug, Clone)]
struct Kept {
    index: usize,
    ids: Vec<ObjectId>,
    items: Vec<u64>,
}

/// Where every job stands: the next stub of its list, the one kept, why there is none.
struct Placed {
    next: Vec<usize>,
    kept: Vec<Option<Kept>>,
    why: Vec<String>,
}

impl Placed {
    /// Keep the next stub of job `j` that the router's view and the design rule check both accept.
    fn place(&mut self, board: &Board, w: &mut World, fit: &mut Fit, jobs: &[Job], j: usize) {
        let job = &jobs[j];
        let mut asked = 0;
        while self.next[j] < job.tries.len() && asked < ASK_MAX {
            let from = self.next[j];
            let found = {
                let rules = BoardRules::with_overrides(board, w).new_via_hole(job.hole);
                job.tries[from..]
                    .iter()
                    .position(|t| hit_with(w, board, &rules, &job.stub(t), false).is_none())
            };
            let Some(k) = found.map(|k| k + from) else {
                self.next[j] = job.tries.len();
                return;
            };
            self.next[j] = k + 1;
            asked += 1;
            let stub = job.stub(&job.tries[k]);
            match fit.try_add(|b| apply(b, std::slice::from_ref(&stub))) {
                Ok(ids) => {
                    let items = items(&stub, board.copper_count().max(1))
                        .into_iter()
                        .map(|it| w.insert(it))
                        .collect();
                    self.kept[j] = Some(Kept {
                        index: k,
                        ids,
                        items,
                    });
                    self.why[j].clear();
                    return;
                }
                Err(found) => {
                    if let Some(v) = found.first() {
                        self.why[j] = v.message.clone();
                    }
                }
            }
        }
    }

    fn take_back(&mut self, w: &mut World, fit: &mut Fit, j: usize) {
        if let Some(k) = self.kept[j].take() {
            fit.take_back(&k.ids);
            for i in k.items {
                w.remove(i);
            }
        }
    }
}
