//! Where the opened boundary leaves the copper beside a cut neck: the ends of the chains
//! [`cusp_caps`](crate::pour) judges.

use crate::boolean::{self, GRID, IP};
use crate::edgegrid::EdgeGrid;
use crate::pour::CUSP_ON_CHAIN;
use crate::shape::{Coord, Pt};
use rstar::AABB;

/// Largest turn (30°, either way) of a copper vertex that an opened edge
/// running through it may leave the copper at (`cusp_caps`, run 79).
const CUSP_PASS_TURN: f64 = std::f64::consts::PI / 6.0;

/// run 79 (pour sweep seed 2057 case 18; DESIGN §7b addendum 39): an
/// opened edge from a vertex on the copper to one off it that passes
/// through a copper vertex (within `CUSP_ON_CHAIN` of the segment, not
/// the on end's own) leaves the copper there – that copper vertex is
/// inserted, on the copper, as the chain's end. The opened ring ran
/// straight on along a copper edge 2.011 µm past its end vertex `C` in
/// some clippings (1.1 nm off the line, the next vertex 391 nm off the
/// copper – just outside `CUSP_SNAP_VERT`) and had its vertex exactly
/// at `C` in others; the chain then started one edge earlier and the
/// opened sides read the tip wide enough (11 500 µm² XOR). The copper
/// vertex farthest from the on end (where the ring departs) is taken.
///
/// Q-433 (dense board 1068, 12.5 mm tiles): or an edge with BOTH ends off the copper that runs along it in between.
/// `drop_collinear` took the copper vertex where the run starts for a vertex on the straight line: it stood 6 µm from
/// the edge's end and within 10 units of a 1.4 mm long edge untiled, not of the 0.9 mm a tile had left of it. The copper
/// vertices where the run starts and ends are inserted.
///
/// `on`: which vertices of `ring` lie on the copper; `edge_tree`: the copper's edges; `hf`: half the neck width.
pub(crate) fn insert_ends<'a>(
    ring: &mut Vec<IP>,
    on: &mut Vec<bool>,
    edge_tree: impl Fn() -> &'a EdgeGrid<()>,
    hf: f64,
) {
    let g = GRID as f64;
    let fp = |p: IP| {
        let q = boolean::pt(p);
        [q.x as f64, q.y as f64]
    };
    let n0 = ring.len();
    let own = CUSP_ON_CHAIN * g;
    let mut ins: Vec<(usize, IP)> = Vec::new();
    let runs_to = |u: [f64; 2], c: [f64; 2]| {
        let (ux, uy) = (u[0] - c[0], u[1] - c[1]);
        let l = ux.hypot(uy);
        let f = (0.25 * hf).min(l / 2.0) / l;
        let x = [c[0] + ux * f, c[1] + uy * f];
        edge_tree().within(x, own * own).next().is_some()
    };
    let leaves_at = |u: [f64; 2], v: [f64; 2], after_run: bool| -> Option<[f64; 2]> {
        let (dx, dy) = (v[0] - u[0], v[1] - u[1]);
        let l2 = dx * dx + dy * dy;
        if l2 <= own * own {
            return None;
        }
        let lo = [u[0].min(v[0]) - own, u[1].min(v[1]) - own];
        let hi = [u[0].max(v[0]) + own, u[1].max(v[1]) + own];
        let mut best: Option<(f64, [f64; 2])> = None;
        for c in edge_tree()
            .intersecting(AABB::from_corners(lo, hi))
            .flat_map(|e| [e.geom().from, e.geom().to])
        {
            let t = ((c[0] - u[0]) * dx + (c[1] - u[1]) * dy) / l2;
            if t <= 0.0 || t >= 1.0 {
                continue;
            }
            let off = ((c[0] - u[0]) * dy - (c[1] - u[1]) * dx).abs() / l2.sqrt();
            if off > own
                || (c[0] - u[0]).hypot(c[1] - u[1]) <= own
                || (c[0] - v[0]).hypot(c[1] - v[1]) <= own
            {
                continue;
            }
            // only a shallow copper corner (|turn| < `CUSP_PASS_TURN`;
            // 2057: −11.25°, a polygonized clearance arc's vertex);
            // at a sharp one (a hatch hole's 90° corner, seed 60 case
            // 22 – broke without this limit, as did seeds 95 / 135 /
            // 199 / …) the straight run is the opening's own and the
            // side walk handles it
            // (the grid returns an edge once per cell it is stored in)
            let ends = |inc: bool| -> Vec<[f64; 2]> {
                let mut v: Vec<[f64; 2]> = edge_tree()
                    .within(c, 1.0)
                    .filter(|e| {
                        if inc {
                            e.geom().to == c
                        } else {
                            e.geom().from == c
                        }
                    })
                    .map(|e| if inc { e.geom().from } else { e.geom().to })
                    .collect();
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                v.dedup();
                v
            };
            let (inc, out) = (ends(true), ends(false));
            if inc.len() != 1 || out.len() != 1 {
                continue;
            }
            let (e1, e2) = (
                (c[0] - inc[0][0], c[1] - inc[0][1]),
                (out[0][0] - c[0], out[0][1] - c[1]),
            );
            let turn = (e1.0 * e2.1 - e1.1 * e2.0).atan2(e1.0 * e2.0 + e1.1 * e2.1);
            if turn.abs() >= CUSP_PASS_TURN {
                continue;
            }
            if after_run && !runs_to(u, c) {
                continue;
            }
            if best.is_none_or(|(t0, c0)| t > t0 || (t == t0 && (c[0], c[1]) < (c0[0], c0[1]))) {
                best = Some((t, c));
            }
        }
        best.map(|(_, c)| c)
    };
    for i in 0..n0 {
        let j = (i + 1) % n0;
        let (p, q) = (fp(ring[i]), fp(ring[j]));
        let mut at = match (on[i], on[j]) {
            (true, true) => continue,
            (true, false) => vec![leaves_at(p, q, false)],
            (false, true) => vec![leaves_at(q, p, false)],
            // (a regrowth arc's chords are shorter)
            (false, false) if (q[0] - p[0]).hypot(q[1] - p[1]) > 2.0 * hf => {
                vec![leaves_at(q, p, true), leaves_at(p, q, true)]
            }
            (false, false) => continue,
        };
        at.sort_by(|a, b| {
            let d = |c: &Option<[f64; 2]>| c.map(|c| (c[0] - p[0]).hypot(c[1] - p[1]));
            d(a).partial_cmp(&d(b)).unwrap()
        });
        at.dedup();
        for c in at.into_iter().flatten() {
            let c = Pt::new(c[0].round() as Coord, c[1].round() as Coord);
            ins.push((j, boolean::ip(c)));
        }
    }
    // insert back to front so earlier indices stay valid
    for (j, c) in ins.into_iter().rev() {
        let at = if j == 0 { n0 } else { j };
        ring.insert(at, c);
        on.insert(at, true);
    }
}

/// Q-433 (dense board 1071): a regrowth vertex that only touches the copper's boundary between two regrowth arcs, away
/// from every copper vertex, is no end of a chain – the opened edges on both sides leave the copper there. It was read
/// as one in the tiles that rounded it 16 grid units from the copper, not in the others, and a side starting there has
/// no direction. `near_vert`: whether a copper vertex is next to a point.
pub(crate) fn drop_touches<'a>(
    ring: &[IP],
    on: &mut [bool],
    edge_tree: impl Fn() -> &'a EdgeGrid<()>,
    near_vert: impl Fn(IP) -> bool,
    hf: f64,
) {
    let n = ring.len();
    let r2 = (CUSP_ON_CHAIN * GRID as f64).powi(2);
    // the opened edge from vertex `i` to its neighbour `j`, h / 4 on
    let along = |i: usize, j: usize| {
        let (p, q) = (boolean::pt(ring[i]), boolean::pt(ring[j]));
        let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
        let l = dx.hypot(dy);
        let f = (0.25 * hf).min(l / 2.0) / l.max(1.0);
        let x = [p.x as f64 + dx * f, p.y as f64 + dy * f];
        edge_tree().within(x, r2).next().is_some()
    };
    let was = on.to_vec();
    for i in 0..n {
        let (h, j) = ((i + n - 1) % n, (i + 1) % n);
        // next to a chain only: a vertex inside a run of copper is none
        if was[i] && !(was[h] && was[j]) && !near_vert(ring[i]) && !along(i, h) && !along(i, j) {
            on[i] = false;
        }
    }
}
