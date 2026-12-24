//! Acute Angle and SMD Neck-Down (QUEUE Q-431). The definitions are those measured in RefEDA 26.10.1 on two own boards
//! (430 cases); `tests/it/notch_reference.rs` holds the measured values.
//!
//! What Acute Angle looks at is the **notch**: a point where the copper edges of two objects of one net cross and open
//! a wedge without copper. Its angle is the angle between the two edges there. Two straight tracks give the angle of
//! their axes whatever their widths; the ends need not share a point, and where the edges would only meet beyond the
//! end of a track there is no notch.
use super::*;

type V2 = (f64, f64);

fn dot(a: V2, b: V2) -> f64 {
    a.0 * b.0 + a.1 * b.1
}
fn cross(a: V2, b: V2) -> f64 {
    a.0 * b.1 - a.1 * b.0
}
fn sub(a: V2, b: V2) -> V2 {
    (a.0 - b.0, a.1 - b.1)
}
/// `p + d · t`.
fn go(p: V2, d: V2, t: f64) -> V2 {
    (p.0 + d.0 * t, p.1 + d.1 * t)
}
fn norm(a: V2) -> f64 {
    dot(a, a).sqrt()
}
fn v2(p: Pt) -> V2 {
    (p.x as f64, p.y as f64)
}

/// A crossing this far (0.01 nm) beyond the end of an edge still lies on it: rounding of the coordinates.
const ON_EDGE: f64 = 1.0;
/// Only the rounding of the arithmetic: the comparison with the limit itself has no tolerance (59.999° breaks a 60°
/// rule, 50.01 % a 50 % one; both measured).
const ROUNDING: f64 = 1e-9;

/// One edge of a piece of copper with the normal that points out of the copper.
enum Edge {
    /// From `p` along `v` (not normalised: exact differences of the coordinates keep 45° and 90° exact).
    Line { p: V2, v: V2, n: V2 },
    /// Radius `r` on the centre line `arc`; `out` = +1 for the outer edge, -1 for the inner one.
    Arc { arc: ArcG, r: f64, out: f64 },
}

/// Where two edges cross: the tangent and the outward normal of one of them, and the length left in each direction of
/// the tangent (`ahead`, `behind`).
struct At {
    t: V2,
    n: V2,
    ahead: f64,
    behind: f64,
}

impl Edge {
    fn line(p: V2, v: V2, n: V2) -> Edge {
        Edge::Line { p, v, n }
    }

    /// The edge at its point `x`; `None` when `x` is beyond its ends.
    fn at(&self, x: V2) -> Option<At> {
        match self {
            Edge::Line { p, v, n } => {
                let len = norm(*v);
                let s = dot(sub(x, *p), *v) / len;
                (s >= -ON_EDGE && s <= len + ON_EDGE).then_some(At {
                    t: *v,
                    n: *n,
                    ahead: len - s,
                    behind: s,
                })
            }
            Edge::Arc { arc, r, out } => {
                let q = sub(x, v2(arc.c));
                let th = q.1.atan2(q.0);
                let turned = (th - arc.a0).rem_euclid(std::f64::consts::TAU);
                // a full circle has no ends: it goes on in both directions, also where its angles start
                let (ahead, behind) = if arc.sw >= std::f64::consts::TAU {
                    (f64::INFINITY, f64::INFINITY)
                } else {
                    ((arc.sw - turned) * r, turned * r)
                };
                arc.has_angle(th).then_some(At {
                    t: (-q.1, q.0),
                    n: (q.0 / r * out, q.1 / r * out),
                    ahead,
                    behind,
                })
            }
        }
    }

    /// The points where the two edges, taken as full lines and circles, cross.
    fn crossings(&self, o: &Edge) -> Vec<V2> {
        let on_circle = |p: V2, v: V2, c: V2, r: f64| -> Vec<V2> {
            let u = (v.0 / norm(v), v.1 / norm(v));
            let foot = go(p, u, dot(sub(c, p), u));
            let half2 = r * r - dot(sub(foot, c), sub(foot, c));
            if half2 <= 0.0 {
                return Vec::new();
            }
            [-half2.sqrt(), half2.sqrt()].map(|t| go(foot, u, t)).into()
        };
        match (self, o) {
            (Edge::Line { p, v, .. }, Edge::Line { p: q, v: w, .. }) => {
                let k = cross(*v, *w);
                // parallel edges never cross
                if k.abs() <= 1e-12 * norm(*v) * norm(*w) {
                    return Vec::new();
                }
                vec![go(*p, *v, cross(sub(*q, *p), *w) / k)]
            }
            (Edge::Line { p, v, .. }, Edge::Arc { arc, r, .. })
            | (Edge::Arc { arc, r, .. }, Edge::Line { p, v, .. }) => {
                on_circle(*p, *v, v2(arc.c), *r)
            }
            (Edge::Arc { arc, r, .. }, Edge::Arc { arc: b, r: s, .. }) => {
                let (c, d) = (v2(arc.c), sub(v2(b.c), v2(arc.c)));
                let l = norm(d);
                if l <= ON_EDGE {
                    return Vec::new();
                }
                // the common chord of the two circles
                let m = go(c, d, (l * l + r * r - s * s) / (2.0 * l * l));
                on_circle(m, (-d.1, d.0), c, *r)
            }
        }
    }
}

/// The angle (degrees) and the tip of every notch between two sets of edges.
fn notches(a: &[Edge], b: &[Edge]) -> Vec<(f64, V2)> {
    let mut out = Vec::new();
    for (ea, eb) in a.iter().flat_map(|x| b.iter().map(move |y| (x, y))) {
        for x in ea.crossings(eb) {
            let (Some(p), Some(q)) = (ea.at(x), eb.at(x)) else {
                continue;
            };
            // along each edge, the direction that leaves the copper of the other object
            let leave = |e: &At, other: &At| {
                let s = dot(e.t, other.n);
                let (sign, rest) = if s > 0.0 {
                    (1.0, e.ahead)
                } else {
                    (-1.0, e.behind)
                };
                // an edge that ends here bounds no notch
                (s != 0.0 && rest > TOL as f64).then_some((e.t.0 * sign, e.t.1 * sign))
            };
            let (Some(da), Some(db)) = (leave(&p, &q), leave(&q, &p)) else {
                continue;
            };
            let angle = cross(da, db).abs().atan2(dot(da, db)).to_degrees();
            out.push((angle, x));
        }
    }
    out
}

/// The two long edges of a track, or the outer and the inner edge of an arc; the round ends are left out.
fn edges_of(q: &Prim) -> Vec<Edge> {
    let hw = q.hw as f64;
    match &q.arc {
        None => {
            let v = sub(v2(q.b), v2(q.a));
            let l = norm(v);
            if l == 0.0 {
                return Vec::new();
            }
            [1.0, -1.0]
                .map(|s| {
                    let n = (-v.1 / l * s, v.0 / l * s);
                    Edge::line(go(v2(q.a), n, hw), v, n)
                })
                .into()
        }
        Some(g) => [(g.r + hw, 1.0), (g.r - hw, -1.0)]
            .into_iter()
            .filter(|(r, _)| *r > 0.0)
            .map(|(r, out)| Edge::Arc {
                arc: g.clone(),
                r,
                out,
            })
            .collect(),
    }
}

/// The full circle of a round pad or a via.
fn circle(c: Pt, d: Coord) -> Vec<Edge> {
    let r = d / 2;
    if r <= 0 {
        return Vec::new();
    }
    vec![Edge::Arc {
        arc: ArcG::new(c, r, 0.0, 360.0, r),
        r: r as f64,
        out: 1.0,
    }]
}

/// The edges of a pad: the four sides of a rectangle or rounded rectangle (its box),
/// or the circle. Ovals, octagons, chamfered and custom shapes are not looked at.
fn pad_edges(pad: &Pad, shape: &PadShape) -> Option<Vec<Edge>> {
    let PadShape::Simple {
        kind,
        size_x,
        size_y,
        offset,
    } = shape
    else {
        return None;
    };
    let turn = |x: f64, y: f64| {
        let (s, c) = pad.rotation.to_radians().sin_cos();
        (x * c - y * s, x * s + y * c)
    };
    let off = turn(offset.x as f64, offset.y as f64);
    let c = go(v2(pad.position), off, 1.0);
    match kind {
        PadShapeKind::Rect | PadShapeKind::RoundedRect { .. } => {
            let (hx, hy) = (*size_x as f64 / 2.0, *size_y as f64 / 2.0);
            if hx <= 0.0 || hy <= 0.0 {
                return None;
            }
            let sides = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)].map(|(nx, ny)| {
                // from one corner of the side to the other
                let (sx, sy) = (nx * hx + ny * hx, ny * hy - nx * hy);
                let (ex, ey) = (nx * hx - ny * hx, ny * hy + nx * hy);
                let p = go(c, turn(sx, sy), 1.0);
                Edge::line(p, turn(ex - sx, ey - sy), turn(nx, ny))
            });
            Some(sides.into())
        }
        PadShapeKind::Round if size_x == size_y => {
            let c = Pt::new(c.0.round() as Coord, c.1.round() as Coord);
            Some(circle(c, *size_x))
        }
        _ => None,
    }
}

/// Two pieces that share an end and go on almost straight there: rounded coordinates make the edges of a track and of
/// the arc it runs into cross at a fraction of a degree, which is no notch. `Some` = the shared end.
fn smooth_joint(a: &Prim, b: &Prim) -> Option<Pt> {
    for (p, from_a) in [(a.a, true), (a.b, false)] {
        for (q, from_b) in [(b.a, true), (b.b, false)] {
            if dist(p, q) <= a.hw.min(b.hw).max(TOL) as f64
                && dot(dir_at(a, p, from_a), dir_at(b, q, from_b)) < -0.5
            {
                return Some(p);
            }
        }
    }
    None
}

/// Other copper of the net covers the notch at `x` (`skip` = the two objects that form it): a pad, a via or another
/// track. Under Check Tracks Only pads, vias and arcs do not exist for the check, also not as a cover (measured).
fn covered(r: &Routed, net: NetId, layer: u8, x: Pt, skip: [u64; 2], tracks_only: bool) -> bool {
    let by_track = r.near(net, layer, Rect::new(x, x)).into_iter().any(|k| {
        let q = &r.prims[k as usize];
        !skip.contains(&q.id)
            && !(tracks_only && q.arc.is_some())
            && q.d(x) < (q.hw - TOL).max(0) as f64
    });
    if by_track || tracks_only {
        return by_track;
    }
    let ids = r.pads.get(&net).into_iter().flatten();
    let by_pad = ids
        .filter(|id| !skip.contains(&id.0))
        .filter_map(|id| r.board.pad(*id))
        .filter(|pad| pad.bbox().contains(x))
        .any(|pad| {
            r.pad_shape(pad, layer)
                .is_some_and(|s| intersects(&s, &Shape::Circle { c: x, r: 0 }))
        });
    let ids = r.vias.get(&net).into_iter().flatten();
    by_pad
        || ids
            .filter(|id| !skip.contains(&id.0))
            .filter_map(|id| r.board.via(*id))
            .any(|v| {
                v.diameter_on(layer)
                    .is_some_and(|d| dist(x, v.position) <= (d.max(v.hole) / 2) as f64)
            })
}

/// **Acute Angle**: a notch ([`notches`]) between two tracks of a net on one layer that is sharper than the rule's
/// minimum. With Check Tracks Only off also between a track and an arc, two arcs, and a track and the edge of a pad
/// (rectangle, rounded rectangle, circle; SMD or through-hole) or a via. A track from the centre
/// of a circle leaves it at more than 90° on both sides. Two tracks give a message per notch, so a crossing gives two; a track and a pad
/// or via give one, the sharpest.
///
/// `tolerance`: degrees below the limit that still pass (0 for the rule, see `BatchOptions::angle_tolerance`).
///
/// Not the same as the reference: it handles circles and arcs in steps and shows a few degrees more on tracks of up
/// to 5 mil; no formula was found for either, so the exact edges are used here.
pub(crate) fn acute_angle(c: &Ctx, r: &Routed, tolerance: f64) -> Vec<Violation> {
    let mut out = Vec::new();
    let slack = tolerance.max(ROUNDING);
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
    // two objects under different rules: the stricter one; a rule for tracks only says nothing about a pair with
    // anything `else_too`
    type Limit<'a> = Option<(&'a tr_model::Rule, f64, bool)>;
    fn stricter<'a>(a: Limit<'a>, b: Limit<'a>, else_too: bool) -> Limit<'a> {
        [a, b]
            .into_iter()
            .flatten()
            .filter(|l| !(else_too && l.2))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }
    let mut report = |rule: &tr_model::Rule,
                      min: f64,
                      (angle, x): (f64, Pt),
                      net: NetId,
                      layer: u8,
                      ids: [u64; 2],
                      what: String| {
        let (ang_s, min_s) = f64_pair(angle, min, 1, 9);
        let message = format!(
            "Acute Angle: {} {what} at {ang_s}° < {min_s}°{}",
            c.text(ids[0]),
            c.layer_text(Some(Layer::Copper(layer)))
        );
        out.push(make(
            c,
            RuleType::AcuteAngle,
            ViolationKind::AcuteAngle,
            rule,
            layer,
            &ids,
            None,
            None,
            x,
            net,
            message,
        ));
    };
    let whole = |x: V2| Pt::new(x.0.round() as Coord, x.1.round() as Coord);
    let limits: Vec<_> = r.prims.iter().map(|q| limit_of(q.id)).collect();
    for (i, q) in r.prims.iter().enumerate() {
        if q.fill {
            continue;
        }
        let bb = match &q.arc {
            Some(g) => Rect::new(g.bbox().min, g.bbox().max),
            None => Rect::new(q.a, q.b),
        };
        let edges = edges_of(q);
        for j in r.near(q.net, q.layer, bb.inflate(q.hw + TOL)) {
            let j = j as usize;
            // every pair once, from the primitive with the smaller id
            if j <= i || r.prims[j].fill {
                continue;
            }
            let o = &r.prims[j];
            let arcs = q.arc.is_some() || o.arc.is_some();
            let Some((rule, min, tracks_only)) = stricter(limits[i], limits[j], arcs) else {
                continue;
            };
            let joint = if arcs { smooth_joint(q, o) } else { None };
            for (angle, x) in notches(&edges, &edges_of(o)) {
                let x = whole(x);
                if angle >= min - slack
                    || joint.is_some_and(|p| dist(p, x) <= 2.0 * q.hw.max(o.hw) as f64)
                    || covered(r, q.net, q.layer, x, [q.id, o.id], tracks_only)
                {
                    continue;
                }
                let what = format!("and {} meet", c.text(o.id));
                report(rule, min, (angle, x), q.net, q.layer, [q.id, o.id], what);
            }
        }
    }
    // the edges of pads and vias
    let mut against = |id: u64, net: NetId, layer: u8, bb: Rect, edges: &[Edge]| {
        // a rule can also be scoped to the pad, the via or its component
        let own = limit_of(id);
        for i in r.near(net, layer, bb) {
            let q = &r.prims[i as usize];
            let Some((rule, min, _)) = stricter(limits[i as usize], own, true) else {
                continue;
            };
            if q.fill || q.arc.is_some() {
                continue;
            }
            let sharpest = notches(&edges_of(q), edges)
                .into_iter()
                .map(|(angle, x)| (angle, whole(x)))
                .filter(|(angle, x)| {
                    *angle < min - slack && !covered(r, net, layer, *x, [q.id, id], false)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some(at) = sharpest {
                let what = format!("leaves the edge of {}", c.text(id));
                report(rule, min, at, net, layer, [q.id, id], what);
            }
        }
    };
    for pad in r.board.pads().iter() {
        let Some(net) = pad.net.filter(|n| r.holds(*n)) else {
            continue;
        };
        for layer in 0..r.n {
            let shape = pad.shape_on(layer, r.n);
            if let Some(edges) = shape.and_then(|s| pad_edges(pad, s)) {
                against(pad.id.0, net, layer, pad.bbox(), &edges);
            }
        }
    }
    for via in r.board.vias().iter() {
        let Some(net) = via.net.filter(|n| r.holds(*n)) else {
            continue;
        };
        for layer in via.from.min(via.to)..=via.from.max(via.to) {
            let Some(d) = via.diameter_on(layer) else {
                continue;
            };
            let d = d.max(via.hole);
            let bb = Rect::new(via.position, via.position).inflate(d / 2 + TOL);
            let edges = circle(via.position, d);
            against(via.id.0, net, layer, bb, &edges);
        }
    }
    out
}

/// **SMD Neck-Down**: the width of a track that touches an SMD pad of its net, in percent of the SHORTER side of the
/// pad, whatever the direction of the track and the rotation or shape of the pad. Violation when the share is larger
/// than the rule's percentage; one per pad, which names the narrowest track that breaks the rule. Through-hole pads
/// and arcs are not checked (all of this measured). Not looked at: custom-shape pads, and tracks that lie in the pad
/// with both ends.
pub(crate) fn smd_neck_down(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    for (pad, net, layer, shape, exits) in smd_exits(r) {
        let Some(PadShape::Simple { size_x, size_y, .. }) = pad.shape_on(layer, r.n) else {
            continue;
        };
        let across = *size_x.min(size_y);
        let Some(rule) = model_rule(c, &RuleType::SmdNeckDown, pad.id.0) else {
            continue;
        };
        let RuleKind::SmdNeckDown { percent } = rule.kind else {
            continue;
        };
        if across <= 0 {
            continue;
        }
        let share = |q: &Prim| 2.0 * q.hw as f64 * 100.0 / across as f64;
        let ends = r.ends_in_pad(pad, net, layer);
        let worst = r
            .near(net, layer, pad.bbox())
            .into_iter()
            .map(|i| i as usize)
            .filter(|i| {
                let q = &r.prims[*i];
                !q.fill
                    && q.arc.is_none()
                    && share(q) > percent + ROUNDING
                    && !(ends.contains(&(*i, true)) && ends.contains(&(*i, false)))
                    && intersects(
                        &shape,
                        &Shape::Capsule {
                            a: q.a,
                            b: q.b,
                            hw: q.hw,
                        },
                    )
            })
            .min_by_key(|i| (r.prims[*i].hw, r.prims[*i].id));
        let Some(i) = worst else {
            continue;
        };
        let q = &r.prims[i];
        let width = 2 * q.hw;
        let (share_s, pct_s) = f64_pair(share(q), percent, 1, 9);
        let message = format!(
            "SMD Neck-Down: {} is {} wide on {} which is {} across – {share_s} % > {pct_s} %{}",
            c.text(q.id),
            mm_text(width),
            c.text(pad.id.0),
            mm_text(across),
            c.layer_text(Some(Layer::Copper(layer)))
        );
        let at = match exits.iter().find(|e| e.prim == i) {
            Some(e) => e.at,
            None => foot(pad.position, q.a, q.b),
        };
        out.push(make(
            c,
            RuleType::SmdNeckDown,
            ViolationKind::SmdNeckDown,
            rule,
            layer,
            &[pad.id.0, q.id],
            Some(width),
            Some((across as f64 * percent / 100.0).round() as Coord),
            at,
            net,
            message,
        ));
    }
    out
}
