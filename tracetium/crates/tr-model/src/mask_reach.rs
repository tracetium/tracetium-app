//! How far the copper of a pad reaches past the outline of its hole (Q-284). Everything is counted in the pad's own
//! frame, before its rotation.
use crate::shape::{arc_sweep, Contour};
use crate::{Coord, Hole, HoleKind, PadShape, PadShapeKind, Point};

/// What an opening that counts from the hole edge grows from: its middle, and how far a place is from it.
struct HoleEdge {
    /// The middle of the hole.
    at: Point,
    /// Half the middle line of a slot, as a vector; zero for the other holes.
    half: (f64, f64),
    /// Half the width of the hole.
    r: f64,
    /// A square hole: the opening keeps its sharp corners, so each axis counts on its own.
    square: bool,
}

impl HoleEdge {
    fn new(hole: &Hole) -> HoleEdge {
        let r = (hole.diameter / 2) as f64;
        let half = match hole.kind {
            HoleKind::Slot { length, rotation } => {
                let l = ((length / 2) as f64 - r).max(0.0);
                let (s, c) = rotation.to_radians().sin_cos();
                (l * c, l * s)
            }
            _ => (0.0, 0.0),
        };
        HoleEdge {
            at: hole.offset,
            half,
            r,
            square: hole.kind == HoleKind::Square,
        }
    }

    /// The growth at which the opening reaches the place `p`.
    fn past(&self, p: (f64, f64)) -> f64 {
        let (x, y) = (p.0 - self.at.x as f64, p.1 - self.at.y as f64);
        if self.square {
            return x.abs().max(y.abs()) - self.r;
        }
        let (hx, hy) = self.half;
        let len2 = hx * hx + hy * hy;
        let t = if len2 > 0.0 {
            ((x * hx + y * hy) / len2).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        (x - t * hx).hypot(y - t * hy) - self.r
    }

    /// The directions in which a circle around `c` can reach farthest.
    fn directions(&self, c: Point) -> [(f64, f64); 4] {
        if self.square {
            return [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
        }
        let (hx, hy) = self.half;
        let d = c - self.at;
        let (x, y) = (d.x as f64, d.y as f64);
        // away from either end of the middle line, and square to it
        [(x - hx, y - hy), (x + hx, y + hy), (-hy, hx), (hy, -hx)]
    }

    /// The largest [`HoleEdge::past`] of a contour, on its arcs too.
    fn past_contour(&self, c: &Contour) -> f64 {
        let mut most = f64::NEG_INFINITY;
        let next = c.vertices.iter().cycle().skip(1);
        for (v, next) in c.vertices.iter().zip(next) {
            most = most.max(self.past((v.p.x as f64, v.p.y as f64)));
            let Some(arc) = v.arc else { continue };
            let start = v.p - arc.center;
            let (r, from) = (start.len(), (start.y as f64).atan2(start.x as f64));
            let sweep = arc_sweep(arc.center, v.p, next.p, arc.ccw).abs();
            for (x, y) in self.directions(arc.center) {
                let turn = match arc.ccw {
                    true => y.atan2(x) - from,
                    false => from - y.atan2(x),
                };
                let len = x.hypot(y);
                if len > 0.0 && turn.rem_euclid(std::f64::consts::TAU) <= sweep {
                    let (cx, cy) = (arc.center.x as f64, arc.center.y as f64);
                    most = most.max(self.past((cx + r * x / len, cy + r * y / len)));
                }
            }
        }
        most
    }
}

/// The corners of a pad shape as circles (middle, radius) whose hull is the shape; a sharp corner has radius 0.
fn corners(kind: PadShapeKind, hx: f64, hy: f64) -> (Vec<(f64, f64)>, f64) {
    let m = hx.min(hy);
    let part = |pct: u8| m * f64::from(pct.min(100)) / 100.0;
    let signs = [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
    // (corners cut, by how much, corner radius)
    let (cut, k, r) = match kind {
        PadShapeKind::Round => (0, 0.0, m),
        PadShapeKind::Rect => (0, 0.0, 0.0),
        PadShapeKind::RoundedRect { radius_pct } => (0, 0.0, part(radius_pct)),
        PadShapeKind::Octagon => (0xF, m * (2.0 - std::f64::consts::SQRT_2), 0.0),
        PadShapeKind::Chamfered {
            chamfer_pct,
            corners,
        } => (corners, part(chamfer_pct), 0.0),
    };
    let mut out = Vec::with_capacity(8);
    for (bit, (sx, sy)) in signs.into_iter().enumerate() {
        if cut & (1 << bit) != 0 {
            out.push((sx * (hx - k), sy * hy));
            out.push((sx * hx, sy * (hy - k)));
        } else {
            out.push((sx * (hx - r), sy * (hy - r)));
        }
    }
    (out, r)
}

/// The growth from the edge of `hole` at which the opening reaches the whole `copper`: the distance of the farthest
/// place of the copper from the outline of the hole.
pub(crate) fn copper_past_hole(hole: &Hole, copper: &PadShape) -> Coord {
    let from = HoleEdge::new(hole);
    let most = match copper {
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            // the distance grows evenly outwards, so of a round corner it is that of its middle and the radius more
            let (at, r) = corners(*kind, (size_x / 2) as f64, (size_y / 2) as f64);
            let at = at
                .into_iter()
                .map(|(x, y)| from.past((x + offset.x as f64, y + offset.y as f64)));
            at.fold(f64::NEG_INFINITY, f64::max) + r
        }
        // a pad whose own shape has no outline is a point
        PadShape::Custom { shape } if shape.outer.is_empty() => from.past((0.0, 0.0)),
        PadShape::Custom { shape } => from.past_contour(&shape.outer),
    };
    most.round() as Coord
}
