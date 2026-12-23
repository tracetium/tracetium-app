//! The way from a pad along the copper of the component side to the via that reaches the plane.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use tr_geom::board::{GeomBoard, Kind};
use tr_geom::boolean;
use tr_geom::conn::touch_on;
use tr_geom::dist::{core_dist_below, core_of, Core};
use tr_geom::holes::Drill;
use tr_geom::model::pad_regions;
use tr_geom::shape::{Pt, Shape, UM};
use tr_model::{Board, NetId, Pad};

use crate::plane::M_PER_UNIT;

/// Copper within this distance of a barrel touches it: covers the chord error of both polygons.
const BARREL_GAP: f64 = (2 * UM) as f64;

/// Chord error of an arc track taken as a polyline.
const ARC_TOL: i64 = UM;

/// A place in model units; f64 because contact points lie between grid points.
type P = (f64, f64);

fn p(q: Pt) -> P {
    (q.x as f64, q.y as f64)
}

fn dist(a: P, b: P) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn pt(a: P) -> Pt {
    Pt::new(a.0.round() as i64, a.1.round() as i64)
}

/// The plated hole that ends a way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Via {
    /// Model id of the via or pad.
    pub object: u64,
    pub x_m: f64,
    pub y_m: f64,
    /// Drilled diameter; of a slot or square hole the round hole with the same wall length.
    pub diameter_m: f64,
    pub round: bool,
}

/// A trace piece with one width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Segment {
    pub length_m: f64,
    pub width_m: f64,
}

/// The way of one pad.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Route {
    pub via: Via,
    pub segments: Vec<Segment>,
    /// Part of the way leads through an area (pour, fill, region).
    pub through_area: bool,
}

impl Route {
    pub fn length_m(&self) -> f64 {
        self.segments.iter().map(|s| s.length_m).sum()
    }
}

/// Copper of one net with its plane.
pub(crate) struct NetView<'a> {
    pub board: &'a Board,
    pub geom: &'a GeomBoard,
    pub drills: &'a BTreeMap<u64, &'a Drill>,
    pub net: NetId,
    /// Copper layer of the plane.
    pub plane_layer: u8,
    /// The connected copper that contains the facing piece.
    pub plane: Core,
    /// Touching objects of the net, by object and layer.
    touching: BTreeMap<(u64, u8), Vec<u64>>,
}

/// How the current moves inside an object.
enum Body {
    /// Pad or via: everything meets in the centre.
    Spot { centre: P, width: f64 },
    /// Track or arc.
    Line { points: Vec<P>, width: f64 },
    /// Pour, fill or region: straight to where it leaves.
    Area,
}

/// A piece of the way; `width: None` = through an area.
#[derive(Debug, Clone, Copy)]
struct Step {
    from: P,
    to: P,
    width: Option<f64>,
}

struct Visit {
    at: P,
    from: Option<u64>,
    steps: Vec<Step>,
}

/// Smallest cost first, then the smallest id: the same board gives the same way.
#[derive(PartialEq)]
struct Next {
    cost: f64,
    id: u64,
}

impl Eq for Next {}

impl Ord for Next {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then(o.id.cmp(&self.id))
    }
}

impl PartialOrd for Next {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl<'a> NetView<'a> {
    pub fn new(
        board: &'a Board,
        geom: &'a GeomBoard,
        drills: &'a BTreeMap<u64, &'a Drill>,
        net: NetId,
        plane_layer: u8,
        plane: &Shape,
    ) -> Self {
        NetView {
            board,
            geom,
            drills,
            net,
            plane_layer,
            plane: core_of(plane, ARC_TOL),
            touching: BTreeMap::new(),
        }
    }

    /// The copper shapes of a pad on `layer`: the pad and the regions linked to it, by object.
    fn lands(&self, pad: &Pad, layer: u8) -> Vec<(u64, &'a Shape)> {
        std::iter::once(pad.id.0)
            .chain(pad_regions(self.board, pad.id).map(|r| r.id.0))
            .filter_map(|id| {
                let part = self.geom.get(id)?.part_on(layer)?;
                (!part.hole && !part.npth).then_some((id, &part.shape))
            })
            .collect()
    }

    /// The pad is part of the plane on the plane's own layer.
    pub fn on_plane(&self, pad: &Pad) -> bool {
        self.lands(pad, self.plane_layer).iter().any(|(_, s)| {
            let core = core_of(s, ARC_TOL);
            let limit = (core.r + self.plane.r + BARREL_GAP).next_up();
            core_dist_below(&core, &self.plane, limit).is_some()
        })
    }

    /// The hole of `object` when it joins `layer` to the plane.
    fn via(&self, object: u64, layer: u8) -> Option<Via> {
        let d = self.drills.get(&object)?;
        let (from, to) = (d.from.min(d.to), d.from.max(d.to));
        let spans = |l: u8| from <= l && l <= to;
        if !d.plated || !spans(layer) || !spans(self.plane_layer) {
            return None;
        }
        let limit = (d.core.r + self.plane.r + BARREL_GAP).next_up();
        core_dist_below(&d.core, &self.plane, limit)?;
        let (centre, diameter, round) = round_hole(&d.shape)?;
        Some(Via {
            object,
            x_m: centre.0 * M_PER_UNIT,
            y_m: centre.1 * M_PER_UNIT,
            diameter_m: diameter * M_PER_UNIT,
            round,
        })
    }

    /// The shortest way from `pad` over `layer` to a via that reaches the plane.
    pub fn route(&mut self, pad: &Pad, layer: u8) -> Option<Route> {
        let lands: Vec<(u64, Vec<P>)> = self
            .lands(pad, layer)
            .into_iter()
            .flat_map(|(id, s)| rings(s).into_iter().map(move |r| (id, r)))
            .collect();
        let mut done: BTreeMap<u64, Visit> = BTreeMap::new();
        let mut open: BTreeMap<u64, (f64, Visit)> = BTreeMap::new();
        let mut heap = BinaryHeap::new();
        for (id, ring) in &lands {
            let visit = Visit {
                at: middle(ring),
                from: None,
                steps: Vec::new(),
            };
            open.insert(*id, (0.0, visit));
            heap.push(Next { cost: 0.0, id: *id });
        }
        while let Some(Next { cost, id }) = heap.pop() {
            if done.contains_key(&id) {
                continue;
            }
            let Some((_, visit)) = open.remove(&id) else {
                continue;
            };
            let at = visit.at;
            done.insert(id, visit);
            if let Some(via) = self.via(id, layer) {
                return Some(finish(via, id, &done, &lands));
            }
            let Some(body) = self.body(id, layer) else {
                continue;
            };
            for other in self.neighbours(id, layer) {
                if done.contains_key(&other) {
                    continue;
                }
                let Some(next) = self.body(other, layer) else {
                    continue;
                };
                let (steps, to) = self.cross(&body, at, &next, other, id, layer);
                let total = cost + steps.iter().map(|s| dist(s.from, s.to)).sum::<f64>();
                if open.get(&other).is_none_or(|(known, _)| total < *known) {
                    let visit = Visit {
                        at: to,
                        from: Some(id),
                        steps,
                    };
                    open.insert(other, (total, visit));
                    heap.push(Next {
                        cost: total,
                        id: other,
                    });
                }
            }
        }
        None
    }

    fn neighbours(&mut self, id: u64, layer: u8) -> Vec<u64> {
        if let Some(known) = self.touching.get(&(id, layer)) {
            return known.clone();
        }
        let mut out = Vec::new();
        if let Some(part) = self.geom.get(id).and_then(|o| o.part_on(layer)) {
            for other in self.geom.index.query_box(layer, part.core.bbox()) {
                let same_net = self
                    .geom
                    .get(other)
                    .is_some_and(|o| o.net == Some(self.net));
                if other != id && same_net && touch_on(self.geom, layer, id, other) {
                    out.push(other);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        self.touching.insert((id, layer), out.clone());
        out
    }

    fn body(&self, id: u64, layer: u8) -> Option<Body> {
        let o = self.geom.get(id)?;
        let shape = &o.part_on(layer)?.shape;
        Some(match (o.kind, shape) {
            (Kind::Track, Shape::Capsule { a, b, hw }) => Body::Line {
                points: vec![p(*a), p(*b)],
                width: 2.0 * *hw as f64,
            },
            (
                Kind::Arc,
                Shape::Arc {
                    c,
                    radius,
                    start_deg,
                    sweep_deg,
                    hw,
                },
            ) => {
                let sweep = sweep_deg.to_radians();
                let n = tr_geom::shape::segments_for(*radius as f64, ARC_TOL as f64, sweep.abs());
                let at = |i: usize| {
                    let t = start_deg.to_radians() + sweep * i as f64 / n.max(1) as f64;
                    let (s, co) = t.sin_cos();
                    (
                        c.x as f64 + *radius as f64 * co,
                        c.y as f64 + *radius as f64 * s,
                    )
                };
                Body::Line {
                    points: (0..=n.max(1)).map(at).collect(),
                    width: 2.0 * *hw as f64,
                }
            }
            (Kind::Pad | Kind::Via | Kind::Track | Kind::Arc, _) => {
                let bb = shape.bbox();
                let hole = self.drills.get(&id).and_then(|d| round_hole(&d.shape));
                let middle = (
                    (bb.min.x as f64 + bb.max.x as f64) / 2.0,
                    (bb.min.y as f64 + bb.max.y as f64) / 2.0,
                );
                Body::Spot {
                    centre: hole.map_or(middle, |h| h.0),
                    width: (bb.max.x - bb.min.x).min(bb.max.y - bb.min.y) as f64,
                }
            }
            _ => Body::Area,
        })
    }

    /// The way from `at` inside `a` to where the current enters `b`, and that place.
    fn cross(&self, a: &Body, at: P, b: &Body, b_id: u64, a_id: u64, layer: u8) -> (Vec<Step>, P) {
        let straight = |to: P, width: Option<f64>| {
            (
                vec![Step {
                    from: at,
                    to,
                    width,
                }],
                to,
            )
        };
        match (a, b) {
            (Body::Line { points, width }, _) => {
                let (leave, enter) = match b {
                    Body::Spot { centre, .. } => (nearest(points, *centre), *centre),
                    Body::Line { points: other, .. } => meeting(points, other, at),
                    Body::Area => {
                        let q = self.touch_point(points, *width, b_id, at, layer);
                        (q, q)
                    }
                };
                let mut steps = along(points, at, leave, *width);
                steps.push(Step {
                    from: leave,
                    to: enter,
                    width: Some(*width),
                });
                (steps, enter)
            }
            (Body::Spot { width, .. }, Body::Spot { centre, .. }) => {
                straight(*centre, Some(*width))
            }
            (Body::Spot { width, .. }, Body::Line { points, .. }) => {
                straight(nearest(points, at), Some(*width))
            }
            (Body::Area, Body::Spot { centre, .. }) => straight(*centre, None),
            (
                Body::Area,
                Body::Line {
                    points,
                    width: line_width,
                },
            ) => straight(self.touch_point(points, *line_width, a_id, at, layer), None),
            // the way through the area is measured when it is left
            (Body::Spot { .. } | Body::Area, Body::Area) => (Vec::new(), at),
        }
    }

    /// Where a line meets an area: `at` or the corner of the line on the area that is nearest to `at`.
    fn touch_point(&self, line: &[P], width: f64, area: u64, at: P, layer: u8) -> P {
        let Some(core) = self
            .geom
            .get(area)
            .and_then(|o| o.part_on(layer))
            .map(|part| &part.core)
        else {
            return at;
        };
        let on_line = nearest(line, at);
        let touches = |q: P| {
            let r = (width / 2.0) as i64;
            let c = core_of(&Shape::Circle { c: pt(q), r }, ARC_TOL);
            core_dist_below(&c, core, (c.r + core.r).next_up()).is_some()
        };
        std::iter::once(&on_line)
            .chain(line)
            .filter(|q| touches(**q))
            .min_by(|a, b| dist(**a, at).total_cmp(&dist(**b, at)))
            .copied()
            .unwrap_or(on_line)
    }
}

/// Follows the visits back and cuts off what lies inside the lands of the pad.
fn finish(via: Via, id: u64, done: &BTreeMap<u64, Visit>, lands: &[(u64, Vec<P>)]) -> Route {
    let mut steps: Vec<Step> = Vec::new();
    let mut at = Some(id);
    while let Some(visit) = at.and_then(|id| done.get(&id)) {
        steps.extend(visit.steps.iter().rev());
        at = visit.from;
    }
    steps.reverse();
    let mut segments: Vec<Segment> = Vec::new();
    let mut through_area = false;
    for s in steps {
        let length_m = outside(s.from, s.to, lands) * M_PER_UNIT;
        if length_m <= 0.0 {
            continue;
        }
        through_area |= s.width.is_none();
        let width = s
            .width
            .unwrap_or_else(|| extent_across(s.from, s.to, lands));
        let width_m = width * M_PER_UNIT;
        match segments.last_mut() {
            Some(last) if last.width_m == width_m => last.length_m += length_m,
            _ => segments.push(Segment { length_m, width_m }),
        }
    }
    Route {
        via,
        segments,
        through_area,
    }
}

/// Centre, diameter of the round hole with the same wall length, and whether the hole is round.
fn round_hole(s: &Shape) -> Option<(P, f64, bool)> {
    let pi = std::f64::consts::PI;
    match s {
        Shape::Circle { c, r } => Some((p(*c), 2.0 * *r as f64, true)),
        Shape::Capsule { a, b, hw } => {
            let (a, b) = (p(*a), p(*b));
            let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let len = dist(a, b);
            Some((mid, 2.0 * *hw as f64 + 2.0 * len / pi, len == 0.0))
        }
        Shape::Rect { c, hx, hy, .. } => Some((p(*c), 4.0 * (hx + hy) as f64 / pi, false)),
        _ => None,
    }
}

/// Outer rings of a shape.
fn rings(s: &Shape) -> Vec<Vec<P>> {
    boolean::to_polys(s, ARC_TOL, false)
        .iter()
        .filter_map(|shape| shape.first())
        .map(|r| r.iter().map(|q| p(boolean::pt(*q))).collect())
        .collect()
}

/// Middle of the bounding box.
fn middle(ring: &[P]) -> P {
    let span = |f: fn(&P) -> f64| {
        let (lo, hi) = ring
            .iter()
            .map(f)
            .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        (lo + hi) / 2.0
    };
    (span(|q| q.0), span(|q| q.1))
}

fn on_segment(a: P, b: P, q: P) -> P {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return a;
    }
    let t = (((q.0 - a.0) * dx + (q.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    (a.0 + t * dx, a.1 + t * dy)
}

/// The point of a polyline nearest to `q`.
fn nearest(line: &[P], q: P) -> P {
    line.windows(2)
        .map(|s| on_segment(s[0], s[1], q))
        .min_by(|a, b| dist(*a, q).total_cmp(&dist(*b, q)))
        .or_else(|| line.first().copied())
        .unwrap_or(q)
}

/// Where two polylines meet: the point on each of them. Among equally near places the one nearest to `at` counts.
fn meeting(a: &[P], b: &[P], at: P) -> (P, P) {
    let mut pairs: Vec<(P, P)> = Vec::new();
    for s in a.windows(2) {
        for t in b.windows(2) {
            if let Some(x) = crossing(s[0], s[1], t[0], t[1]) {
                pairs.push((x, x));
            }
            pairs.extend(t.iter().map(|q| (on_segment(s[0], s[1], *q), *q)));
            pairs.extend(s.iter().map(|q| (*q, on_segment(t[0], t[1], *q))));
        }
    }
    let near = pairs
        .iter()
        .map(|(x, y)| dist(*x, *y))
        .fold(f64::MAX, f64::min);
    pairs
        .into_iter()
        // one model unit: rounding of the projections
        .filter(|(x, y)| dist(*x, *y) <= near + 1.0)
        .min_by(|u, v| dist(u.0, at).total_cmp(&dist(v.0, at)))
        .unwrap_or((at, at))
}

fn crossing(a: P, b: P, c: P, d: P) -> Option<P> {
    let (r, s) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
    let det = r.0 * s.1 - r.1 * s.0;
    if det == 0.0 {
        return None;
    }
    let (ex, ey) = (c.0 - a.0, c.1 - a.1);
    let t = (ex * s.1 - ey * s.0) / det;
    let u = (ex * r.1 - ey * r.0) / det;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((a.0 + t * r.0, a.1 + t * r.1))
}

/// The pieces of a polyline between two points on it.
fn along(line: &[P], from: P, to: P, width: f64) -> Vec<Step> {
    let index = |q: P| {
        line.windows(2)
            .enumerate()
            .map(|(i, s)| (i, dist(on_segment(s[0], s[1], q), q)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(i, _)| i)
    };
    let (i, j) = (index(from), index(to));
    let mut points = vec![from];
    if i <= j {
        points.extend(line.iter().take(j + 1).skip(i + 1));
    } else {
        points.extend(line.iter().take(i + 1).skip(j + 1).rev());
    }
    points.push(to);
    points
        .windows(2)
        .map(|s| Step {
            from: s[0],
            to: s[1],
            width: Some(width),
        })
        .collect()
}

/// Length of the segment outside every ring.
fn outside(a: P, b: P, rings: &[(u64, Vec<P>)]) -> f64 {
    let len = dist(a, b);
    let mut cuts = vec![0.0, 1.0];
    for (_, ring) in rings {
        for (i, c) in ring.iter().enumerate() {
            let d = ring[(i + 1) % ring.len()];
            let r = (b.0 - a.0, b.1 - a.1);
            let s = (d.0 - c.0, d.1 - c.1);
            let det = r.0 * s.1 - r.1 * s.0;
            if det != 0.0 {
                let t = ((c.0 - a.0) * s.1 - (c.1 - a.1) * s.0) / det;
                if (0.0..=1.0).contains(&t) {
                    cuts.push(t);
                }
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.windows(2)
        .filter(|w| {
            let t = (w[0] + w[1]) / 2.0;
            let m = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
            !rings.iter().any(|(_, r)| inside(m, r))
        })
        .map(|w| (w[1] - w[0]) * len)
        .sum()
}

fn inside(q: P, ring: &[P]) -> bool {
    let mut odd = false;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a.1 > q.1) != (b.1 > q.1) && q.0 < a.0 + (q.1 - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            odd = !odd;
        }
    }
    odd
}

/// Width of the lands across the direction `a` → `b`.
fn extent_across(a: P, b: P, rings: &[(u64, Vec<P>)]) -> f64 {
    let len = dist(a, b);
    let normal = (-(b.1 - a.1) / len, (b.0 - a.0) / len);
    let (lo, hi) = rings
        .iter()
        .flat_map(|(_, r)| r)
        .map(|q| q.0 * normal.0 + q.1 * normal.1)
        .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    hi - lo
}
