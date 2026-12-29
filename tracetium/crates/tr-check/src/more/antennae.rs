//! **Net Antennae** (measured in RefEDA 26.10.1): the free end of a track or an arc, and a via that connects nothing.

use super::*;

/// Samples along an arc.
const STEPS: usize = 64;

/// A track or an arc from the end that may be connected (0) to its free end (1).
struct Way<'a> {
    prim: &'a Prim,
    from: Pt,
    to: Pt,
    /// Centre, radius, angle at 0 and signed sweep in radians of an arc.
    arc: Option<(Pt, f64, f64, f64)>,
}

impl<'a> Way<'a> {
    fn new(r: &'a Routed, i: usize, free_a: bool) -> Way<'a> {
        let prim = &r.prims[i];
        let (from, to) = if free_a {
            (prim.b, prim.a)
        } else {
            (prim.a, prim.b)
        };
        let arc = prim
            .arc
            .is_some()
            .then(|| r.board.arc(tr_model::ArcId(prim.id)));
        let arc = arc.flatten().map(|a| {
            let radius = a.radius as f64;
            let sweep = prim.len / radius.max(1.0);
            let start = a.start_angle.to_radians();
            match free_a {
                true => (a.center, radius, start + sweep, -sweep),
                false => (a.center, radius, start, sweep),
            }
        });
        Way {
            prim,
            from,
            to,
            arc,
        }
    }

    fn at(&self, t: f64) -> Pt {
        match self.arc {
            Some((c, r, start, sweep)) => {
                let (s, k) = (start + sweep * t).sin_cos();
                Pt::new(
                    c.x + (r * k).round() as Coord,
                    c.y + (r * s).round() as Coord,
                )
            }
            None => {
                let (dx, dy) = (self.to.x - self.from.x, self.to.y - self.from.y);
                Pt::new(
                    self.from.x + (dx as f64 * t).round() as Coord,
                    self.from.y + (dy as f64 * t).round() as Coord,
                )
            }
        }
    }

    /// Where the way is closest to `p`.
    fn closest(&self, p: Pt) -> f64 {
        match self.arc {
            Some((c, _, start, sweep)) => {
                let angle = ((p.y - c.y) as f64).atan2((p.x - c.x) as f64);
                let turn = ((angle - start) * sweep.signum()).rem_euclid(std::f64::consts::TAU);
                let t = turn / sweep.abs().max(f64::MIN_POSITIVE);
                // beyond the free end: the end that is closer
                if t <= 1.0 {
                    t
                } else if dist(p, self.from) <= dist(p, self.to) {
                    0.0
                } else {
                    1.0
                }
            }
            None => {
                let (dx, dy) = (
                    (self.to.x - self.from.x) as f64,
                    (self.to.y - self.from.y) as f64,
                );
                let d2 = dx * dx + dy * dy;
                if d2 == 0.0 {
                    return 0.0;
                }
                let along = (p.x - self.from.x) as f64 * dx + (p.y - self.from.y) as f64 * dy;
                (along / d2).clamp(0.0, 1.0)
            }
        }
    }

    /// The last point the way shares with a piece of copper, looked for from the points `seeds`: `gap` = the distance
    /// of a point to the copper (0 inside). `None` = the copper does not touch it. Where only its width touches the
    /// copper, nowhere the centre line, the last point within the width counts.
    fn leaves(&self, seeds: &[f64], gap: impl Fn(Pt) -> f64) -> Option<f64> {
        let reach = (self.prim.hw + TOL) as f64;
        let last = |limit: f64| {
            let on = seeds.iter().copied().filter(|t| gap(self.at(*t)) <= limit);
            on.max_by(f64::total_cmp).map(|t| (t, limit))
        };
        let (mut inside, limit) = last(0.0).or_else(|| last(reach))?;
        let mut outside = 1.0;
        for _ in 0..40 {
            let mid = (inside + outside) / 2.0;
            if gap(self.at(mid)) > limit {
                outside = mid;
            } else {
                inside = mid;
            }
        }
        Some(inside)
    }

    /// The length that counts from `t` to the free end: straight, and to half a width before the end. Of an arc it is
    /// the largest straight distance from the point where it leaves the copper.
    fn free_from(&self, t: f64) -> f64 {
        let (len, hw) = (self.prim.len, self.prim.hw as f64);
        if self.arc.is_none() {
            return len * (1.0 - t) - hw;
        }
        let end = 1.0 - hw / len.max(1.0);
        let leaves = self.at(t);
        (0..=STEPS)
            .map(|k| t + (end - t) * k as f64 / STEPS as f64)
            .filter(|x| *x > t)
            .map(|x| dist(leaves, self.at(x)))
            .fold(0.0, f64::max)
    }
}

/// The free end of a track or an arc.
struct Stub {
    prim: usize,
    end: Pt,
    /// The length that counts.
    len: f64,
    /// The primitive touches this via and no other copper away from it.
    on_via: Option<u64>,
}

impl Routed<'_> {
    /// Nothing of the net touches the end `p` of primitive `i`. A via there is connected copper for the track; whether
    /// it connects anything else is the via's own row.
    fn is_free(&self, i: usize, p: Pt) -> bool {
        let q = &self.prims[i];
        self.pad_at(q.net, q.layer, p, q.hw, None).is_none()
            && !self.area_at(q.net, q.layer, p)
            && self.via_at(q.net, q.layer, p, q.hw).is_none()
            && self.at(q.net, q.layer, p, q.hw, Some(i)).is_empty()
    }

    /// The stub of primitive `i` with the free end A or B.
    fn stub(&self, i: usize, free_a: bool) -> Stub {
        let q = &self.prims[i];
        let way = Way::new(self, i, free_a);
        let bb = match &q.arc {
            Some(g) => Rect::new(g.bbox().min, g.bbox().max),
            None => Rect::new(q.a, q.b),
        }
        .inflate(q.hw + TOL);
        let along = |n: usize| (0..=n).map(move |k| k as f64 / n as f64);
        // where the way leaves each piece of copper it touches
        let mut leaves: Vec<f64> = Vec::new();
        // the tracks and arcs it touches, the vias it touches (id, position, land) and whether a pad or area
        // copper does
        let mut prims: Vec<&Prim> = Vec::new();
        let mut vias: Vec<(u64, Pt, f64)> = Vec::new();
        let mut held = false;
        for j in self.near(q.net, q.layer, bb) {
            let o = &self.prims[j as usize];
            if j as usize == i {
                continue;
            }
            let mut seeds = vec![0.0, way.closest(o.a), way.closest(o.b)];
            if q.arc.is_some() || o.arc.is_some() {
                seeds.extend(along(STEPS));
            } else if let Some(t) = crossing(way.from, way.to, o.a, o.b) {
                seeds.push(t);
            }
            if let Some(t) = way.leaves(&seeds, |p| (o.d(p) - o.hw as f64).max(0.0)) {
                leaves.push(t);
                prims.push(o);
            }
        }
        let nets_pads = self.pads.get(&q.net).into_iter().flatten();
        for pad in nets_pads.filter_map(|id| self.board.pad(*id)) {
            if !pad.bbox().inflate(TOL).intersects(&bb) {
                continue;
            }
            let Some(shape) = self.pad_shape(pad, q.layer) else {
                continue;
            };
            let gap = |p: Pt| {
                let touches = |r| intersects(&shape, &Shape::Circle { c: p, r });
                match (touches(0), touches(q.hw + TOL)) {
                    (true, _) => 0.0,
                    (_, true) => q.hw as f64,
                    _ => f64::INFINITY,
                }
            };
            // the pad's centre, its corners, where the line crosses its box and samples: a way across a corner of a
            // pad has neither its start nor the point nearest the centre in the copper
            let pb = pad.bbox();
            let corners = [
                pb.min,
                Pt::new(pb.max.x, pb.min.y),
                pb.max,
                Pt::new(pb.min.x, pb.max.y),
            ];
            let mut seeds = vec![0.0, way.closest(pad.position)];
            seeds.extend(corners.iter().map(|k| way.closest(*k)));
            if q.arc.is_none() {
                let cuts: Vec<f64> = (0..4)
                    .filter_map(|k| crossing(way.from, way.to, corners[k], corners[(k + 1) % 4]))
                    .collect();
                if let (Some(lo), Some(hi)) = (
                    cuts.iter().copied().min_by(f64::total_cmp),
                    cuts.iter().copied().max_by(f64::total_cmp),
                ) {
                    seeds.extend([lo, (lo + hi) / 2.0, hi]);
                }
            }
            seeds.extend(along(STEPS));
            if let Some(t) = way.leaves(&seeds, gap) {
                leaves.push(t);
                held = true;
            }
        }
        for v in self.vias.get(&q.net).into_iter().flatten() {
            let Some(v) = self.board.via(*v) else {
                continue;
            };
            let Some(d) = v.diameter_on(q.layer) else {
                continue;
            };
            let land = (d.max(v.hole) / 2) as f64;
            let gap = |p: Pt| (dist(p, v.position) - land).max(0.0);
            if let Some(t) = way.leaves(&[way.closest(v.position)], gap) {
                leaves.push(t);
                vias.push((v.id.0, v.position, land));
            }
        }
        if self.areas.contains_key(&(q.net, q.layer)) {
            let gap = |p: Pt| match self.area_at(q.net, q.layer, p) {
                true => 0.0,
                false => f64::INFINITY,
            };
            let seeds: Vec<f64> = along(STEPS).collect();
            if let Some(t) = way.leaves(&seeds, gap) {
                leaves.push(t);
                held = true;
            }
        }
        let last = leaves.iter().copied().max_by(f64::total_cmp);
        // one via and no pad or area copper; other tracks count only when they too meet at that via (another free
        // end there, or the track that ends on it)
        let on_via = match (vias.as_slice(), held) {
            ([(id, at, land)], false) => prims
                .iter()
                .all(|o| o.d(*at) - o.hw as f64 <= *land)
                .then_some(*id),
            _ => None,
        };
        Stub {
            prim: i,
            end: way.to,
            // copper that touches nothing at all: its whole centre line (not measured)
            len: last.map_or(q.len, |t| way.free_from(t)),
            on_via,
        }
    }

    /// A via with a pad, area copper (also one that only reaches its edge with spokes) or a plane of its net on any layer
    /// it spans.
    fn via_is_held(&self, v: &Via, net: NetId) -> bool {
        let (lo, hi) = (v.from.min(v.to), v.from.max(v.to));
        (lo..=hi).any(|l| {
            let r = v.diameter_on(l).unwrap_or(v.diameter) / 2;
            self.pad_at(net, l, v.position, r, None).is_some()
                || self.area_at(net, l, v.position)
                || (0..8).any(|k| self.area_at(net, l, on_circle(v.position, r + TOL, k)))
                || self.planes.get(&net).is_some_and(|p| p.contains(&l))
        })
    }

    /// The tracks and arcs on a via, and whether one of them ends there (`false` = it only runs across).
    fn on_via(&self, v: &Via, net: NetId) -> BTreeSet<(usize, bool)> {
        let (lo, hi) = (v.from.min(v.to), v.from.max(v.to));
        let on = |l: u8| {
            let r = v.diameter_on(l).unwrap_or(v.diameter) / 2;
            self.at(net, l, v.position, r, None)
        };
        (lo..=hi)
            .flat_map(on)
            .map(|(i, hit)| (i, hit != Hit::Body))
            .collect()
    }
}

/// The point of a circle at `k` eighths of a turn.
fn on_circle(c: Pt, r: Coord, k: u8) -> Pt {
    let (s, x) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
    Pt::new(
        c.x + (r as f64 * x).round() as Coord,
        c.y + (r as f64 * s).round() as Coord,
    )
}

/// Where the segment a–b crosses c–d, as a part of a–b.
fn crossing(a: Pt, b: Pt, c: Pt, d: Pt) -> Option<f64> {
    let (rx, ry) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (sx, sy) = ((d.x - c.x) as f64, (d.y - c.y) as f64);
    let (qx, qy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let cross = rx * sy - ry * sx;
    if cross == 0.0 {
        return None;
    }
    let (t, u) = ((qx * sy - qy * sx) / cross, (qx * ry - qy * rx) / cross);
    let on = 0.0..=1.0;
    (on.contains(&t) && on.contains(&u)).then_some(t)
}

/// A row for every free end of a track or an arc – nothing of its net touches it – whose free length is more than the
/// rule's tolerance. The free length is that of the last piece alone, from the edge of the copper it leaves (pad, via,
/// other track) to half a width before its end; of an arc the largest straight distance counts. A piece without any
/// other copper is one row with its centre line (UNVERIFIED).
///
/// A row for a via that ends a track and connects nothing else, whatever the tolerance; the track is no row then. A
/// free end within the tolerance does not hold the via, one above it is the row instead of the via. A via without any
/// track and one that a track only runs across are no row (UNVERIFIED).
pub(crate) fn net_antennae(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    let tolerance_of = |id: u64| {
        let rule = model_rule(c, &RuleType::NetAntennae, id)?;
        match rule.kind {
            RuleKind::NetAntennae { tolerance } => Some((rule, tolerance)),
            _ => None,
        }
    };
    // the free ends on a via: is one of them a row?
    let mut stubs: HashMap<u64, Vec<(usize, bool)>> = HashMap::new();
    for (i, q) in r.prims.iter().enumerate().filter(|(_, q)| !q.fill) {
        let free: Vec<bool> = [true, false]
            .into_iter()
            .filter(|a| r.is_free(i, if *a { q.a } else { q.b }))
            .collect();
        if free.is_empty() {
            continue;
        }
        let limit = tolerance_of(q.id);
        let mut single = false;
        for a in free {
            let stub = r.stub(i, a);
            let long = limit.is_some_and(|(_, t)| stub.len > (t + TOL) as f64);
            if let Some(v) = stub.on_via {
                stubs.entry(v).or_default().push((i, long));
            }
            // nothing touches it: both ends are the same row
            let alone = stub.len == q.len;
            if !long || (alone && single) {
                continue;
            }
            single = alone;
            let (rule, tolerance) = limit.expect("a limit");
            out.push(free_end(c, r, rule, tolerance, &stub));
        }
    }
    let mut vias: Vec<&Via> = r
        .vias
        .values()
        .flatten()
        .filter_map(|v| r.board.via(*v))
        .collect();
    vias.sort_by_key(|v| v.id);
    for v in vias {
        let (Some(net), Some((rule, _))) = (v.net, tolerance_of(v.id.0)) else {
            continue;
        };
        let on = r.on_via(v, net);
        let free = stubs.get(&v.id.0).map_or(&[][..], |s| s.as_slice());
        let held = on.iter().filter(|(i, _)| free.iter().all(|(f, _)| f != i));
        // one track that ends here; a track that runs across the via holds it
        let ends = held.clone().count() <= 1 && held.clone().all(|(_, end)| *end);
        let fill = on.iter().any(|(i, _)| r.prims[*i].fill);
        if on.is_empty() || fill || !ends || free.iter().any(|f| f.1) || r.via_is_held(v, net) {
            continue;
        }
        let message = format!(
            "Net Antennae: {} ends a track and connects nothing else",
            c.text(v.id.0)
        );
        let layer = v.from.min(v.to);
        let (ty, kind) = (RuleType::NetAntennae, ViolationKind::NetAntenna);
        let ids = [v.id.0];
        out.push(make(
            c,
            ty,
            kind,
            rule,
            layer,
            &ids,
            None,
            None,
            v.position,
            Some(net),
            message,
        ));
    }
    out
}

fn free_end(
    c: &Ctx,
    r: &Routed,
    rule: &tr_model::Rule,
    tolerance: Coord,
    stub: &Stub,
) -> Violation {
    let q = &r.prims[stub.prim];
    let len = stub.len.round() as Coord;
    let (len_s, tol_s) = mm_pair(len, tolerance);
    let message = format!(
        "Net Antennae: {} ends open, stub {len_s} > {tol_s}{}",
        c.text(q.id),
        c.layer_text(Some(Layer::Copper(q.layer)))
    );
    make(
        c,
        RuleType::NetAntennae,
        ViolationKind::NetAntenna,
        rule,
        q.layer,
        &[q.id],
        Some(len),
        Some(tolerance),
        stub.end,
        Some(q.net),
        message,
    )
}
