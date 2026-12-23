//! Follow mode of the single-net router (DESIGN.md §3.101): the head runs along the contour of
//! a picked object – another route, a pad, a via, the board edge or a cut-out – at the rule
//! clearance, as far as the cursor has gone along it.
//!
//! [`pick`] builds the contour once (a closed polyline at clearance + half widths from the
//! object); [`head`] is stateless per frame apart from the signed progress the editor carries,
//! which keeps the head on the way round it took first when the cursor passes the half-way
//! point.

use crate::geom::{dist_point_seg, simplify, Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, ItemId, Shape, WithMargin, SNAP_MARGIN};
use crate::line::{head_shape, CornerMode};
use crate::shove::{chain_of, outline, Overlay};
use crate::walkaround::{path_collisions, TrackStyle};
use crate::world::World;

/// A picked contour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follow {
    pub target: ItemId,
    /// Closed polyline (the last point joins the first), at least 3 points.
    pub contour: Vec<Pt>,
    /// The contour goes round the object (a route, a pad, a via) – not along one side of a ring
    /// of walls. A cursor inside such a contour is still over the object: it has not said yet
    /// which way round to go.
    pub around: bool,
}

/// One preview of the followed head.
#[derive(Clone, Debug, PartialEq)]
pub struct FollowHead {
    /// Anchor … entry … along the contour; a single point when nothing fits.
    pub path: Vec<Pt>,
    /// The head reaches the contour point next to the cursor.
    pub reached: bool,
    /// Signed way along the contour from the entry point – carry it to the next frame. `None`
    /// while the cursor is still over the picked object (the head then only goes to the contour).
    pub progress: Option<f64>,
    /// What cut the head short.
    pub blocked_by: Option<ItemId>,
}

fn extra_for(cp: &dyn ClearanceProvider, style: &TrackStyle, target: &Item) -> Coord {
    let probe = style.segment(Pt::new(0, 0), Pt::new(0, 0));
    // 2 nm over the margin the clean test keeps: the contour itself must pass that test
    cp.clearance(&probe, target) + style.width / 2 + SNAP_MARGIN + 2 * tr_model::units::UNITS_PER_NM
}

/// Offset of a closed polygon by `d` to the side `inside` asks for (mitred corners; a mitre
/// longer than 4 × d is cut back to the two offset points – a spike helps nobody).
fn offset_ring(pts: &[Pt], d: f64, inside: bool) -> Vec<Pt> {
    let n = pts.len();
    // signed area → orientation; the inward normal of a CCW ring is the left normal
    let area2: i128 = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
        })
        .sum();
    let ccw = area2 > 0;
    let sign = if ccw == inside { 1.0 } else { -1.0 };
    let normal = |a: Pt, b: Pt| {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let l = (dx * dx + dy * dy).sqrt().max(1.0);
        (-dy / l * sign, dx / l * sign)
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (p, c, nx) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        if p == c || c == nx {
            continue;
        }
        let (n0, n1) = (normal(p, c), normal(c, nx));
        // the offset lines of the two edges meet at c + d·(n0 + n1) / (1 + n0·n1)
        let k = 1.0 + n0.0 * n1.0 + n0.1 * n1.1;
        let at = |v: (f64, f64)| {
            Pt::new(
                (c.x as f64 + v.0).round() as Coord,
                (c.y as f64 + v.1).round() as Coord,
            )
        };
        if k > 0.125 {
            out.push(at(((n0.0 + n1.0) * d / k, (n0.1 + n1.1) * d / k)));
        } else {
            out.push(at((n0.0 * d, n0.1 * d)));
            out.push(at((n1.0 * d, n1.1 * d)));
        }
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// The contour to follow for `target`, for a track of `style` whose route is at `anchor`.
/// `None`: the object cannot be followed (it is copper of the routed net, or has no shape).
pub fn pick(
    world: &World,
    cp: &dyn ClearanceProvider,
    style: &TrackStyle,
    target: ItemId,
    anchor: Pt,
) -> Option<Follow> {
    let it = world.get(target)?;
    if it.net == style.net && it.net != crate::item::NO_NET {
        return None;
    }
    let extra = extra_for(cp, style, it);
    let mut around = true;
    let contour = if crate::item::is_wall_net(it.net) {
        // a wall of the board outline or of a cut-out: the whole ring, offset to the anchor's side
        let (a, b) = it.spine();
        let ring = world.rings().iter().find(|r| {
            let p = r.points();
            (0..p.len()).any(|i| p[i] == a && p[(i + 1) % p.len()] == b)
        });
        around = ring.is_none();
        match ring {
            Some(r) => offset_ring(
                r.points(),
                (extra + it.half_width()) as f64,
                r.inside(anchor),
            ),
            None => it.hull(extra).pts,
        }
    } else {
        let chain = match it.shape {
            Shape::Track { .. } if !it.locked => chain_of(&Overlay::new(world), target),
            _ => None,
        };
        match chain {
            Some(c) if c.path.len() >= 2 => {
                let mut pts = outline(&c.path, c.width / 2 + extra).0;
                pts.dedup();
                if pts.len() > 1 && pts.first() == pts.last() {
                    pts.pop();
                }
                pts
            }
            _ => it.hull(extra).pts,
        }
    };
    (contour.len() >= 3).then_some(Follow {
        target,
        contour,
        around,
    })
}

/// Way along the closed contour (from `contour[0]`) of the contour point nearest to `q`.
fn param_of(contour: &[Pt], q: Pt) -> f64 {
    let n = contour.len();
    let (mut acc, mut best) = (0.0, (f64::MAX, 0.0));
    for i in 0..n {
        let (a, b) = (contour[i], contour[(i + 1) % n]);
        let l = a.dist(b);
        let d = dist_point_seg(q, a, b);
        if d < best.0 {
            let t = if l > 0.0 {
                (((q.x - a.x) as f64 * (b.x - a.x) as f64
                    + (q.y - a.y) as f64 * (b.y - a.y) as f64)
                    / (l * l))
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            best = (d, acc + t * l);
        }
        acc += l;
    }
    best.1
}

/// The contour point at way `s` (any real number; the contour is closed).
fn point_at(contour: &[Pt], s: f64) -> (Pt, usize) {
    let n = contour.len();
    let total: f64 = (0..n).map(|i| contour[i].dist(contour[(i + 1) % n])).sum();
    let mut left = s.rem_euclid(total.max(1.0));
    for i in 0..n {
        let (a, b) = (contour[i], contour[(i + 1) % n]);
        let l = a.dist(b);
        if left <= l {
            let t = if l > 0.0 { left / l } else { 0.0 };
            return (crate::geom::lerp(a, b, t), i);
        }
        left -= l;
    }
    (contour[0], 0)
}

/// The contour's points from way `from` over a signed distance `by` (start and end included).
fn walk(contour: &[Pt], from: f64, by: f64) -> Vec<Pt> {
    let n = contour.len();
    let (start, i0) = point_at(contour, from);
    let (end, _) = point_at(contour, from + by);
    let mut out = vec![start];
    let mut left = by.abs();
    // distance from `start` to the next vertex in the walking direction, then vertex by vertex
    let mut i = i0;
    let mut at = start;
    for _ in 0..=2 * n {
        let next = if by >= 0.0 {
            contour[(i + 1) % n]
        } else {
            contour[i]
        };
        let l = at.dist(next);
        if l >= left {
            break;
        }
        left -= l;
        out.push(next);
        at = next;
        i = if by >= 0.0 {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
    }
    out.push(end);
    out.dedup();
    out
}

/// The followed head for this frame: from `anchor` to the contour point nearest to it, then
/// along the contour to the point nearest to `cursor`; cut at the first collision.
/// `last_progress`: the progress of the previous frame of this follow (`None` on the first).
#[allow(clippy::too_many_arguments)]
pub fn head(
    world: &World,
    cp: &dyn ClearanceProvider,
    style: &TrackStyle,
    corner: CornerMode,
    anchor: Pt,
    follow: &Follow,
    cursor: Pt,
    last_progress: Option<f64>,
) -> FollowHead {
    let c = &follow.contour;
    let total: f64 = (0..c.len())
        .map(|i| c[i].dist(c[(i + 1) % c.len()]))
        .sum::<f64>()
        .max(1.0);
    let s0 = param_of(c, anchor);
    let over = follow.around && crate::shove::polygon_contains(c, cursor);
    let fwd = (param_of(c, cursor) - s0).rem_euclid(total);
    let back = fwd - total;
    // the way round: the shorter one at first, afterwards the one next to where the head was
    let progress = match last_progress.filter(|_| !over) {
        // (a cursor over the object itself: only the way to the contour is shown)
        None if over => 0.0,
        None => {
            if fwd <= -back {
                fwd
            } else {
                back
            }
        }
        Some(p) => {
            if (fwd - p).abs() <= (back - p).abs() {
                fwd
            } else {
                back
            }
        }
    };
    let (entry, _) = point_at(c, s0);
    let mut path = if anchor == entry {
        vec![anchor]
    } else {
        head_shape(anchor, entry, corner)
    };
    path.extend(walk(c, s0, progress).into_iter().skip(1));
    path.dedup();
    simplify(&mut path);
    // cut at the first collision (the margin of the routers' first-contact stops)
    let margin = WithMargin(cp, SNAP_MARGIN);
    let hit = |f: f64| -> Vec<ItemId> {
        let pre = crate::router::prefix(&path, f);
        path_collisions(world, &margin, style, &pre)
    };
    let full = hit(1.0);
    if path.len() < 2 || full.is_empty() {
        return FollowHead {
            reached: path.len() >= 2,
            path,
            progress: (!over).then_some(progress),
            blocked_by: None,
        };
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    let mut blocker = full.first().copied();
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        let h = hit(mid);
        if h.is_empty() {
            lo = mid;
        } else {
            blocker = h.first().copied();
            hi = mid;
        }
    }
    let cut = crate::router::prefix(&path, lo);
    FollowHead {
        path: cut,
        reached: false,
        progress: (!over).then_some(progress),
        blocked_by: blocker,
    }
}
