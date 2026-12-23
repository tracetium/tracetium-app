//! Walkaround: replace the part of a proposed path that crosses an obstacle's
//! octagonal clearance hull by the shorter way around that hull, repeat until
//! clean (see DESIGN.md §3.2).

use std::collections::HashSet;

use crate::geom::{lerp, path_length, seg_intersection_t, simplify, Coord, Octagon, Pt};
use crate::item::{ClearanceProvider, Item, ItemId, LayerId, NetId, Shape};
use crate::world::Obstacles;

/// Extra nanometres added to every hull so rounded intersection points stay legal.
pub const HULL_MARGIN: Coord = 4 * tr_model::units::UNITS_PER_NM;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackStyle {
    pub width: Coord,
    pub net: NetId,
    pub layer: LayerId,
}

impl TrackStyle {
    pub fn segment(&self, a: Pt, b: Pt) -> Item {
        Item {
            id: 0,
            net: self.net,
            shape: Shape::Track {
                a,
                b,
                width: self.width,
                layer: self.layer,
            },
            locked: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkStatus {
    /// Path reaches the target collision-free.
    Done,
    /// Target is unreachable; path stops before the first unresolvable obstacle.
    Partial,
    /// Start point itself is in collision.
    StartBlocked,
}

#[derive(Clone, Debug)]
pub struct WalkResult {
    pub path: Vec<Pt>,
    pub status: WalkStatus,
    pub iterations: u32,
}

/// Direction preference when going around an obstacle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkPolicy {
    Shortest,
    Ccw,
    Cw,
}

struct Hit {
    seg: usize,
    t: f64,
    edge: usize,
    u: f64,
}

impl Hit {
    fn key(&self) -> f64 {
        self.seg as f64 + self.t
    }
}

fn hull_hits(path: &[Pt], hull: &Octagon) -> Vec<Hit> {
    let mut hits = Vec::new();
    for (si, w) in path.windows(2).enumerate() {
        for e in 0..hull.pts.len() {
            let (c, d) = hull.edge(e);
            if let Some((t, u)) = seg_intersection_t(w[0], w[1], c, d) {
                hits.push(Hit {
                    seg: si,
                    t,
                    edge: e,
                    u,
                });
            }
        }
    }
    hits.sort_by(|a, b| a.key().total_cmp(&b.key()).then(a.edge.cmp(&b.edge)));
    hits
}

/// Walk along the hull boundary from `entry` (on edge ee, param ue) to `exit`
/// (edge ex, param ux), counter-clockwise or clockwise. Returns intermediate vertices.
fn hull_walk(h: &Octagon, ee: usize, ue: f64, ex: usize, ux: f64, ccw: bool) -> Vec<Pt> {
    let n = h.pts.len();
    let mut out = Vec::new();
    if ccw {
        let mut count = (ex + n - ee) % n;
        if count == 0 && ux < ue {
            count = n;
        }
        for k in 1..=count {
            out.push(h.pts[(ee + k) % n]);
        }
    } else {
        let mut count = (ee + n - ex) % n;
        if count == 0 && ux > ue {
            count = n;
        }
        for k in 0..count {
            out.push(h.pts[(ee + n - k) % n]);
        }
    }
    out
}

/// First obstacle hit along `path` (smallest entry parameter); returns its id and hull.
fn first_obstacle(
    world: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    style: &TrackStyle,
    path: &[Pt],
    ignore: &[ItemId],
    clean: &mut HashSet<(Pt, Pt)>,
) -> Option<(ItemId, Octagon, f64)> {
    let mut best: Option<(ItemId, Octagon, f64)> = None;
    for (si, w) in path.windows(2).enumerate() {
        // Obstacles on later segments cannot beat a hit on an earlier one.
        if let Some((_, _, k)) = &best {
            if (si as f64) > *k {
                break;
            }
        }
        // segments found clean by an earlier iteration stay clean (same obstacles, the
        // ignore list only grows): no query, exactly the same result
        if clean.contains(&(w[0], w[1])) {
            crate::prof::count("wa.skip", 1.0);
            continue;
        }
        crate::prof::count("wa.query", 1.0);
        let probe = style.segment(w[0], w[1]);
        let mut any = false;
        for id in world.colliding(&probe, cp) {
            if ignore.contains(&id) {
                continue;
            }
            any = true;
            let ob = world.get(id).expect("indexed item");
            let extra = cp.clearance(&probe, ob) + style.width / 2 + HULL_MARGIN;
            let hull = ob.hull(extra);
            let key = if hull.contains_strict(path[0]) {
                -1.0
            } else {
                hull_hits(path, &hull)
                    .first()
                    .map(|h| h.key())
                    .unwrap_or(si as f64)
            };
            if best
                .as_ref()
                .is_none_or(|(bid, _, bk)| key < *bk || (key == *bk && id < *bid))
            {
                best = Some((id, hull, key));
            }
        }
        if !any {
            clean.insert((w[0], w[1]));
        }
    }
    best
}

/// Route `start`→`end` along `proposal` (first point = start, last = end),
/// walking around everything in `world` that collides.
pub fn walkaround(
    world: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    style: &TrackStyle,
    proposal: Vec<Pt>,
    policy: WalkPolicy,
    max_iter: u32,
) -> WalkResult {
    let mut path = proposal;
    simplify(&mut path);
    let mut iterations = 0;
    let mut unresolved: Vec<ItemId> = Vec::new();
    let mut clean: HashSet<(Pt, Pt)> = HashSet::new();
    loop {
        if path.len() < 2 {
            return WalkResult {
                path,
                status: WalkStatus::Done,
                iterations,
            };
        }
        let Some((id, hull, _)) = first_obstacle(world, cp, style, &path, &unresolved, &mut clean)
        else {
            let status = if unresolved.is_empty() {
                WalkStatus::Done
            } else {
                WalkStatus::Partial
            };
            return WalkResult {
                path,
                status,
                iterations,
            };
        };
        if hull.contains_strict(path[0]) {
            return WalkResult {
                path: vec![path[0]],
                status: WalkStatus::StartBlocked,
                iterations,
            };
        }
        let hits = hull_hits(&path, &hull);
        let end_inside = hull.contains_strict(*path.last().unwrap());
        iterations += 1;
        if iterations > max_iter || hits.is_empty() || end_inside {
            // Stop just before the obstacle.
            let cut = match hits.first() {
                Some(h) => {
                    let mut p: Vec<Pt> = path[..=h.seg].to_vec();
                    p.push(lerp(path[h.seg], path[h.seg + 1], h.t));
                    p
                }
                None => vec![path[0]],
            };
            let mut p = cut;
            simplify(&mut p);
            let _ = id;
            return WalkResult {
                path: truncate_clean(world, cp, style, p),
                status: WalkStatus::Partial,
                iterations,
            };
        }
        let (en, ex) = (hits.first().unwrap(), hits.last().unwrap());
        if (ex.key() - en.key()).abs() < 1e-12 {
            // Grazing contact only: ignore (rounding artefact of the margin).
            unresolved.push(id);
            continue;
        }
        let entry = lerp(path[en.seg], path[en.seg + 1], en.t);
        let exitp = lerp(path[ex.seg], path[ex.seg + 1], ex.t);
        let build = |ccw: bool| {
            let mut p: Vec<Pt> = path[..=en.seg].to_vec();
            p.push(entry);
            p.extend(hull_walk(&hull, en.edge, en.u, ex.edge, ex.u, ccw));
            p.push(exitp);
            p.extend_from_slice(&path[ex.seg + 1..]);
            simplify(&mut p);
            p
        };
        path = match policy {
            WalkPolicy::Ccw => build(true),
            WalkPolicy::Cw => build(false),
            WalkPolicy::Shortest => {
                let a = build(true);
                let b = build(false);
                if path_length(&b) < path_length(&a) {
                    b
                } else {
                    a
                }
            }
        };
    }
}

/// Drop trailing segments until the whole path is collision-free.
fn truncate_clean(
    world: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    style: &TrackStyle,
    mut p: Vec<Pt>,
) -> Vec<Pt> {
    while p.len() >= 2 {
        let clean = p
            .windows(2)
            .all(|w| world.is_clear(&style.segment(w[0], w[1]), cp));
        if clean {
            break;
        }
        p.pop();
    }
    p
}

/// Verify a path against the world (test helper / debug assertion).
pub fn path_collisions(
    world: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    style: &TrackStyle,
    path: &[Pt],
) -> Vec<ItemId> {
    let mut v: Vec<ItemId> = path
        .windows(2)
        .flat_map(|w| world.colliding(&style.segment(w[0], w[1]), cp))
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}
