//! Exit stubs of the interactive router at SMD pads (QUEUE Q-122; reference documentation, SMT rule types: "SMD To
//! Corner and SMD Entry also steer the interactive router's pad exits").
//!
//! The reference keeps a straight stub from the pad centre out through an allowed pad edge, at least the SMD To
//! Corner distance long beyond the edge; it applies to the start (exit) and the end (entry) of a route, prefers a
//! compliant exit when one exists and ignores the rules when every exit is blocked. This module answers the
//! geometric half: which rules apply to a pad ([`exit_rules`]) and the stubs that comply, best first
//! ([`exit_stubs`]). Whether a stub is free of other copper is the router's question (tr-ui asks its world).
//!
//! A stub complies with the batch checks by construction: its exit is classified with the same
//! [`crate::more::entry_fault`] the SMD Entry check uses, and its length beyond the edge is the SMD To Corner
//! distance (at least half the track width, so the corner of the next piece is outside the pad copper).

use crate::more::{entry_fault, EntryAllow};
use crate::{BoardFacts, RuleSet};
use tr_geom::dist::intersects;
use tr_geom::shape::Shape;
use tr_model::bounds::{clamp, fits};
use tr_model::{
    Board, Coord, Layer, ObjectId, Pad, PadShape, PadShapeKind, PadStack, Point, RuleKind, RuleType,
};

/// The SMD rules that steer the router at one pad.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitRules {
    /// SMD To Corner distance (0 = no SMD To Corner rule applies).
    pub distance: Coord,
    /// SMD Entry ticks (all allowed when no SMD Entry rule applies).
    pub allow: EntryAllow,
    /// Names of the rules that apply (SMD To Corner, SMD Entry).
    pub corner_rule: Option<String>,
    pub entry_rule: Option<String>,
}

/// The SMD To Corner / SMD Entry rules of pad `pad` (an SMD pad – one copper layer – with a simple shape), or
/// `None` when the pad is no such pad or neither rule applies to it.
pub fn exit_rules(board: &Board, pad: &Pad) -> Option<ExitRules> {
    if !fits(pad) {
        return None;
    }
    let PadStack::Smd {
        layer: Layer::Copper(_),
        shape: PadShape::Simple { .. },
    } = &pad.stack
    else {
        return None;
    };
    let facts = BoardFacts::build_for(board, &[ObjectId(pad.id.0)]);
    let row = facts.index_of(ObjectId(pad.id.0))?;
    let set = RuleSet::compile(&facts);
    let find = |ty: RuleType| {
        set.rule_for(&ty, row)
            .rule
            .and_then(|r| set.model_rule(board, r.id))
    };
    let corner = find(RuleType::SmdToCorner);
    let entry = find(RuleType::SmdEntry);
    let distance = match corner.map(|r| &r.kind) {
        Some(RuleKind::SmdToCorner { distance }) => (*distance).max(0),
        _ => 0,
    };
    let distance = clamp(distance);
    let allow = match entry.map(|r| &r.kind) {
        Some(RuleKind::SmdEntry {
            any_angle,
            corner,
            side,
        }) => EntryAllow {
            any_angle: *any_angle,
            corner: *corner,
            side: *side,
        },
        _ => EntryAllow {
            any_angle: true,
            corner: true,
            side: true,
        },
    };
    let corner_rule = corner
        .filter(|r| matches!(r.kind, RuleKind::SmdToCorner { .. }))
        .map(|r| r.name.clone());
    let entry_rule = entry
        .filter(|r| matches!(r.kind, RuleKind::SmdEntry { .. }))
        .map(|r| r.name.clone());
    (corner_rule.is_some() || entry_rule.is_some()).then_some(ExitRules {
        distance,
        allow,
        corner_rule,
        entry_rule,
    })
}

/// A straight stub out of a pad: from the copper centre through the pad edge (`edge`) to `end`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stub {
    pub centre: Point,
    pub edge: Point,
    pub end: Point,
}

/// The point where the line from `inside` (in the shape) towards `outside` leaves the shape.
fn exit_point(shape: &Shape, inside: Point, outside: Point) -> Point {
    let at = |t: f64| {
        Point::new(
            inside.x + ((outside.x - inside.x) as f64 * t).round() as Coord,
            inside.y + ((outside.y - inside.y) as f64 * t).round() as Coord,
        )
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if intersects(shape, &Shape::Circle { c: at(mid), r: 0 }) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(lo)
}

fn norm(v: (f64, f64)) -> Option<(f64, f64)> {
    let l = (v.0 * v.0 + v.1 * v.1).sqrt();
    (l > 1e-9).then(|| (v.0 / l, v.1 / l))
}

/// The compliant stubs of SMD pad `pad` for a route of `width` that leaves towards `toward` (the cursor at a start,
/// the route's head at an end), best first: smallest turn away from the direction to `toward`. Candidates: the four
/// edge normals of the pad (a long side only when the rule allows sides or the edge is no side), the four corners
/// (rule Corner; not for round pads) and – with Any Angle, or for a circle – the straight line to `toward`. A
/// candidate stays when [`entry_fault`] finds nothing wrong with its exit. Empty when the pad has no simple shape on
/// its layer or nothing complies.
pub fn exit_stubs(
    board: &Board,
    pad: &Pad,
    rules: &ExitRules,
    toward: Point,
    width: Coord,
) -> Vec<Stub> {
    // a pad of a damaged file outside the coordinate range has no exits
    if !fits(pad) || !fits(&toward) || !fits(&width) {
        return Vec::new();
    }
    let PadStack::Smd {
        layer: Layer::Copper(l),
        ..
    } = &pad.stack
    else {
        return Vec::new();
    };
    let Some(ps) = pad.shape_on(*l, board.copper_count()) else {
        return Vec::new();
    };
    let PadShape::Simple {
        kind,
        size_x,
        size_y,
        offset,
    } = ps
    else {
        return Vec::new();
    };
    let shape = tr_geom::model::pad_shape(ps, pad.position, pad.rotation);
    let (hx, hy) = (size_x / 2, size_y / 2);
    let hw = width / 2;
    let rot = pad.rotation;
    // pad frame ↔ board: copper centre at the origin, not turned
    let centre =
        Point::new(pad.position.x + offset.x, pad.position.y + offset.y).rotated(pad.position, rot);
    let to_board = |v: (f64, f64)| -> (f64, f64) {
        let (s, c) = rot.to_radians().sin_cos();
        (v.0 * c - v.1 * s, v.0 * s + v.1 * c)
    };
    let local = |p: Point| {
        let u = p.rotated(pad.position, -rot);
        (
            u.x - pad.position.x - offset.x,
            u.y - pad.position.y - offset.y,
        )
    };
    let (tx, ty) = local(toward);
    let want = norm((tx as f64, ty as f64)).unwrap_or((1.0, 0.0));
    let circle = matches!(kind, PadShapeKind::Round) && hx == hy;
    let mut cands: Vec<(f64, f64)> = Vec::new();
    if circle || rules.allow.any_angle {
        cands.push(want);
    }
    if !circle {
        cands.extend([(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]);
        if rules.allow.corner && !matches!(kind, PadShapeKind::Round) {
            for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                if let Some(d) = norm((sx * hx as f64, sy * hy as f64)) {
                    cands.push(d);
                }
            }
        }
    }
    let reach = (2 * (hx + hy) + width) as f64 + 1e6;
    let beyond = rules.distance.max(hw).max(1);
    let mut out: Vec<(f64, Stub)> = Vec::new();
    for d in cands {
        let w = to_board(d);
        let far = Point::new(
            centre.x + (w.0 * reach).round() as Coord,
            centre.y + (w.1 * reach).round() as Coord,
        );
        let edge = exit_point(&shape, centre, far);
        if entry_fault(kind, hx, hy, local(edge), d, hw, rules.allow).is_some() {
            continue;
        }
        let end = Point::new(
            edge.x + (w.0 * beyond as f64).round() as Coord,
            edge.y + (w.1 * beyond as f64).round() as Coord,
        );
        let score = d.0 * want.0 + d.1 * want.1;
        if out.iter().any(|(_, s)| s.end == end) {
            continue;
        }
        out.push((score, Stub { centre, edge, end }));
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|(_, s)| s).collect()
}
