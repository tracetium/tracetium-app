//! Differential pairs: coupled routing as a fat centreline (walkaround with width
//! `2·(d·k45 + w/2)`, `d = (gap + w)/2`), offset into the two members, uncoupled stubs from the
//! start points, and skew tuning of the shorter member (DESIGN.md §3.4).
//!
//! `k45 = 1/cos(22.5°)` covers the miter growth of the offset lines at 45° corners, so both
//! members stay inside the fat track's clearance envelope for octilinear centrelines; every
//! result is still verified (`clean`).

use std::collections::{BTreeMap, BTreeSet};

use tr_model::{Board, DiffPair, RuleKind};

use crate::geom::{dist_seg_seg, path_length, simplify, BBox, Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, ItemId, LayerId, NetId, Shape};
use crate::line::{shape, ArcCorner, CornerMode};
use crate::router::ShoveFallback;
use crate::search::{walk_or_search_cached, SearchCache, SearchSettings};
use crate::shove::{
    shove_head, shove_heads, Head, Overlay, ShoveError, ShoveResult, ShoveSettings,
};
use crate::tune::{tune_path_skew, MeanderSettings, MeanderStyle, TuneStatus};
use crate::walkaround::{TrackStyle, WalkPolicy, WalkStatus};
use crate::world::{ItemSet, Obstacles, World};

/// 1 / cos(22.5°): miter factor of a 45° turn.
const K45: f64 = 1.082_392_200_292_393_9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairStyle {
    pub net_p: NetId,
    pub net_n: NetId,
    pub width: Coord,
    pub gap: Coord,
    pub layer: LayerId,
    /// Maximum uncoupled length per member (0 = no limit).
    pub max_uncoupled: Coord,
}

/// Extra offset of each member beyond half the pitch (see [`PairStyle::member_offset`]).
pub const MEMBER_MARGIN: f64 = (crate::walkaround::HULL_MARGIN / 2) as f64;

impl PairStyle {
    /// Width / gap (preferred) and max uncoupled length from the board's diff-pair rule, else the
    /// net's width rule and the board clearance as gap.
    pub fn from_rules(board: &Board, pair: &DiffPair, layer: LayerId) -> PairStyle {
        let (width, gap, max_uncoupled) = match board.diff_pair_rule(pair).map(|r| &r.kind) {
            Some(RuleKind::DiffPair {
                width,
                gap,
                max_uncoupled,
            }) => (width.preferred, gap.preferred, *max_uncoupled),
            _ => (
                board
                    .width_rule(Some(pair.positive), tr_model::Layer::Copper(layer))
                    .preferred,
                board.defaults().clearance,
                0,
            ),
        };
        PairStyle {
            net_p: pair.positive,
            net_n: pair.negative,
            width,
            gap,
            layer,
            max_uncoupled,
        }
    }

    /// Centre-to-centre distance of the two members.
    pub fn pitch(&self) -> Coord {
        self.width + self.gap
    }

    /// Offset of each member from the centreline: half the pitch plus half the walkaround's
    /// hull margin (2 nm), so the members – offset and rounded to the integer grid, and later
    /// snapped by the editor to the file grid (2.54 nm, ≤ 1.8 nm per point) – never come
    /// closer than the gap (an exact-gap pair was 0.55 units short at 45° legs before).
    pub fn member_offset(&self) -> f64 {
        self.pitch() as f64 / 2.0 + MEMBER_MARGIN
    }

    /// Width of the fat centreline track used for the search.
    pub fn fat_width(&self) -> Coord {
        let d = self.pitch() as f64 / 2.0;
        (2.0 * (d * K45) + self.width as f64).ceil() as Coord
    }

    fn segment(&self, net: NetId, a: Pt, b: Pt) -> Item {
        Item {
            id: 0,
            net,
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

/// Obstacles minus everything on the given nets (the pair's own copper, e.g. its start pads).
pub struct Without<'a> {
    pub inner: &'a dyn Obstacles,
    pub nets: [NetId; 2],
}

impl Obstacles for Without<'_> {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|o| !self.nets.contains(&o.net))
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|o| !self.nets.contains(&o.net) && keep(o))
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.inner
            .clear_kept(probe, cp, &|o| !self.nets.contains(&o.net) && keep(o))
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        self.inner.get(id)
    }
    fn separated_kept(&self, a: Pt, b: Pt, layer: LayerId, keep: &dyn Fn(&Item) -> bool) -> bool {
        self.inner
            .separated_kept(a, b, layer, &|o| !self.nets.contains(&o.net) && keep(o))
    }
    fn in_box(&self, b: &BBox) -> Vec<ItemId> {
        self.inner
            .in_box(b)
            .into_iter()
            .filter(|id| {
                self.inner
                    .get(*id)
                    .is_some_and(|o| !self.nets.contains(&o.net))
            })
            .collect()
    }
}

/// [`Without`] for meander placement (run 23): only the pair's movable tracks are hidden; its
/// pads, vias and locked copper stay, so the meanders keep off them (see `tune::Ctx`).
pub struct WithoutFree<'a> {
    pub inner: &'a dyn Obstacles,
    pub nets: [NetId; 2],
}

impl WithoutFree<'_> {
    fn hidden(&self, id: ItemId) -> bool {
        self.inner.get(id).is_none_or(|o| self.hidden_item(o))
    }
    fn hidden_item(&self, o: &Item) -> bool {
        self.nets.contains(&o.net) && !o.locked && !matches!(o.shape, Shape::Via { .. })
    }
}

impl Obstacles for WithoutFree<'_> {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|o| !self.hidden_item(o))
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|o| !self.hidden_item(o) && keep(o))
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.inner
            .clear_kept(probe, cp, &|o| !self.hidden_item(o) && keep(o))
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        self.inner.get(id)
    }
    fn separated_kept(&self, a: Pt, b: Pt, layer: LayerId, keep: &dyn Fn(&Item) -> bool) -> bool {
        self.inner
            .separated_kept(a, b, layer, &|o| !self.hidden_item(o) && keep(o))
    }
    fn in_box(&self, b: &BBox) -> Vec<ItemId> {
        self.inner
            .in_box(b)
            .into_iter()
            .filter(|id| !self.hidden(*id))
            .collect()
    }
}

/// Obstacles plus a few extra items (ids must not clash with the base).
pub struct With<'a> {
    pub inner: &'a dyn Obstacles,
    pub extra: &'a ItemSet,
}

impl Obstacles for With<'_> {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        let mut v = self.inner.colliding(probe, cp);
        v.extend(self.extra.colliding(probe, cp));
        v.sort_unstable();
        v.dedup();
        v
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        let mut v = self.inner.colliding_kept(probe, cp, keep);
        v.extend(self.extra.colliding_kept(probe, cp, keep));
        v.sort_unstable();
        v.dedup();
        v
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.extra.clear_kept(probe, cp, keep) && self.inner.clear_kept(probe, cp, keep)
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        self.extra.get(id).or_else(|| self.inner.get(id))
    }
    fn separated_kept(&self, a: Pt, b: Pt, layer: LayerId, keep: &dyn Fn(&Item) -> bool) -> bool {
        // extra items only add obstacles; an extra item with a wall's id would shadow it
        self.inner
            .separated_kept(a, b, layer, &|o| self.extra.get(o.id).is_none() && keep(o))
    }
    fn in_box(&self, b: &BBox) -> Vec<ItemId> {
        let mut v = self.inner.in_box(b);
        v.extend(self.extra.in_box(b));
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// Offset a polyline by `d` to its left (negative = right), mitred joins; offset segments
/// that turn around (inner side of short legs) are collapsed into the intersection of their
/// neighbours.
pub fn offset_path(path: &[Pt], d: f64) -> Vec<Pt> {
    let mut src = path.to_vec();
    simplify(&mut src);
    loop {
        let off = offset_raw(&src, d);
        // first reversed segment (direction opposite to its source)
        let rev = (0..src.len().saturating_sub(1)).find(|&i| {
            let (a, b) = (src[i + 1] - src[i], off[i + 1] - off[i]);
            (a.x as f64) * (b.x as f64) + (a.y as f64) * (b.y as f64) <= 0.0
        });
        match rev {
            // drop the reversed leg from the source: join its neighbours at their intersection
            Some(i) if i > 0 && i + 2 < src.len() => {
                let (a0, a1, b0, b1) = (src[i - 1], src[i], src[i + 1], src[i + 2]);
                match line_intersection(a0, a1, b0, b1) {
                    Some(x) => {
                        src.splice(i..i + 2, [x]);
                    }
                    None => {
                        src.remove(i + 1);
                    }
                }
            }
            _ => return off,
        }
    }
}

/// Intersection of the infinite lines a0–a1 and b0–b1 (None if parallel).
fn line_intersection(a0: Pt, a1: Pt, b0: Pt, b1: Pt) -> Option<Pt> {
    let (rx, ry) = ((a1.x - a0.x) as f64, (a1.y - a0.y) as f64);
    let (sx, sy) = ((b1.x - b0.x) as f64, (b1.y - b0.y) as f64);
    let den = rx * sy - ry * sx;
    if den.abs() < 1e-9 {
        return None;
    }
    let t = (((b0.x - a0.x) as f64) * sy - ((b0.y - a0.y) as f64) * sx) / den;
    Some(Pt::new(
        (a0.x as f64 + t * rx).round() as Coord,
        (a0.y as f64 + t * ry).round() as Coord,
    ))
}

fn offset_raw(path: &[Pt], d: f64) -> Vec<Pt> {
    let n = path.len();
    if n < 2 {
        return path.to_vec();
    }
    if let Some(out) = offset_oct(path, d) {
        return out;
    }
    let normal = |a: Pt, b: Pt| {
        let l = a.dist(b);
        (-((b.y - a.y) as f64) / l, (b.x - a.x) as f64 / l)
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (nx, ny) = if i == 0 {
            normal(path[0], path[1])
        } else if i == n - 1 {
            normal(path[n - 2], path[n - 1])
        } else {
            let (ax, ay) = normal(path[i - 1], path[i]);
            let (bx, by) = normal(path[i], path[i + 1]);
            let (mx, my) = (ax + bx, ay + by);
            let ml = (mx * mx + my * my).sqrt();
            if ml < 1e-9 {
                (ax, ay)
            } else {
                let (ux, uy) = (mx / ml, my / ml);
                let cos_half = ux * ax + uy * ay;
                (ux / cos_half, uy / cos_half)
            }
        };
        out.push(Pt::new(
            (path[i].x as f64 + nx * d).round() as Coord,
            (path[i].y as f64 + ny * d).round() as Coord,
        ));
    }
    out
}

/// [`offset_raw`] for an exactly octilinear path (run 25): every leg is shifted by a whole
/// step along its normal (`round(d)` on axis legs, `round(d/√2)` diagonal steps on diagonal
/// legs) and the corners are the exact integer intersections of the shifted legs – so the
/// members of an octilinear centreline are exactly octilinear too (rounding every corner on
/// its own left members up to one unit off 45°). `None` when a leg is not exactly octilinear
/// or an intersection is off the grid (the caller rounds then).
fn offset_oct(path: &[Pt], d: f64) -> Option<Vec<Pt>> {
    let n = path.len();
    let sg = |v: Coord| v.signum();
    // (unit step along the leg, shift of the leg)
    let mut legs = Vec::with_capacity(n - 1);
    for w in path.windows(2) {
        let v = w[1] - w[0];
        let diag = v.x != 0 && v.y != 0;
        if v == Pt::new(0, 0) || (diag && v.x.abs() != v.y.abs()) {
            return None;
        }
        let u = Pt::new(sg(v.x), sg(v.y));
        // left normal step: (−u.y, u.x)
        let k = if diag {
            (d / std::f64::consts::SQRT_2).round() as Coord
        } else {
            d.round() as Coord
        };
        legs.push((u, Pt::new(-u.y * k, u.x * k)));
    }
    let shift = |p: Pt, s: Pt| Pt::new(p.x + s.x, p.y + s.y);
    let mut out = Vec::with_capacity(n);
    out.push(shift(path[0], legs[0].1));
    for i in 1..n - 1 {
        let ((u, su), (v, sv)) = (legs[i - 1], legs[i]);
        let p = shift(path[i], su);
        let q = shift(path[i], sv);
        let den = (u.x * v.y - u.y * v.x) as i128;
        if den == 0 {
            // straight on (or a reversal): the shifted vertex of the incoming leg
            if p != q {
                return None;
            }
            out.push(p);
            continue;
        }
        // p + t·u = q + s·v  →  t = cross(q − p, v) / cross(u, v)
        let r = q - p;
        let num = r.x as i128 * v.y as i128 - r.y as i128 * v.x as i128;
        if num % den != 0 {
            return None;
        }
        let t = (num / den) as Coord;
        out.push(Pt::new(p.x + u.x * t, p.y + u.y * t));
    }
    out.push(shift(path[n - 1], legs[n - 2].1));
    Some(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PairRoute {
    /// Positive member: start point, uncoupled stub, coupled part.
    pub p: Vec<Pt>,
    pub n: Vec<Pt>,
    /// Centreline of the coupled part.
    pub centre: Vec<Pt>,
    /// The coupled part reaches the cursor.
    pub reached: bool,
    /// Uncoupled stub lengths (p, n).
    pub uncoupled: (f64, f64),
    pub coupled: f64,
    /// No clearance violation against the obstacles and between the members.
    pub clean: bool,
    /// Stubs within `max_uncoupled`.
    pub uncoupled_ok: bool,
    /// Arc corners of the members (their chords are in `p` / `n`, [`crate::pairarc`]).
    pub arcs_p: Vec<ArcCorner>,
    pub arcs_n: Vec<ArcCorner>,
}

impl PairRoute {
    /// Member lengths (exact: arcs count with their arc length).
    pub fn lengths(&self) -> (f64, f64) {
        if self.arcs_p.is_empty() && self.arcs_n.is_empty() {
            return (path_length(&self.p), path_length(&self.n));
        }
        (
            crate::pairarc::member_length(&self.p, &self.arcs_p),
            crate::pairarc::member_length(&self.n, &self.arcs_n),
        )
    }
    /// Arc corners of both members for a router transaction.
    pub fn new_arcs(&self, st: &PairStyle) -> Vec<crate::router::NewArc> {
        let mk = |net: NetId, a: &ArcCorner| crate::router::NewArc {
            arc: *a,
            layer: st.layer,
            width: st.width,
            net,
        };
        let mut v: Vec<_> = self.arcs_p.iter().map(|a| mk(st.net_p, a)).collect();
        v.extend(self.arcs_n.iter().map(|a| mk(st.net_n, a)));
        v
    }
    pub fn skew(&self) -> f64 {
        let (a, b) = self.lengths();
        (a - b).abs()
    }
    /// Corners of the coupled centreline (the midpoint of the start points first, the reached
    /// point last) – the centreline the members were offset from, without vertices it runs
    /// straight through.
    pub fn corners(&self) -> Vec<Pt> {
        let mut c = self.centre.clone();
        simplify(&mut c);
        c
    }
    /// This route cut square at centreline corner `corner` (an index into
    /// [`PairRoute::corners`], neither the first nor the last): every leg before the corner as
    /// it is, with its arcs; both members end side by side on the line across the leg that
    /// runs into the corner – at the start of the corner's arcs when it is rounded. Geometry
    /// only (`clean` is copied, not checked again). `None` when the members have no leg beside
    /// that centre leg (dropped by the offset: the inside of a short leg, a lead-in used up by
    /// the gateway arc).
    pub fn cut_at(&self, st: &PairStyle, corner: usize) -> Option<PairRoute> {
        let centre = self.corners();
        let d = st.member_offset();
        let (p, arcs_p) = cut_member(&self.p, &self.arcs_p, &centre, corner, d)?;
        let (n, arcs_n) = cut_member(&self.n, &self.arcs_n, &centre, corner, d)?;
        let (pe, ne) = (*p.last()?, *n.last()?);
        // side by side: one pitch apart (anything else is a cut that did not find the same
        // place on both members)
        if (pe.dist(ne) - 2.0 * d).abs() > 400.0 {
            return None;
        }
        let mut c: Vec<Pt> = centre[..corner].to_vec();
        c.push(Pt::new((pe.x + ne.x) / 2, (pe.y + ne.y) / 2));
        simplify(&mut c);
        let coupled = path_length(&c);
        Some(PairRoute {
            p,
            n,
            centre: c,
            reached: false,
            uncoupled: self.uncoupled,
            coupled,
            clean: self.clean,
            uncoupled_ok: self.uncoupled_ok,
            arcs_p,
            arcs_n,
        })
    }
    /// Track items of both members (ids 0), for a router transaction.
    pub fn items(&self, st: &PairStyle) -> Vec<Item> {
        let mut v: Vec<Item> = self
            .p
            .windows(2)
            .map(|w| st.segment(st.net_p, w[0], w[1]))
            .collect();
        v.extend(self.n.windows(2).map(|w| st.segment(st.net_n, w[0], w[1])));
        v
    }
}

/// Remove interior vertices next to legs shorter than `short` (walkaround jogs) when the fat
/// shortcut stays clear; vertex 1 (end of the lead-in) is kept.
fn smooth_centre(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    fat: &TrackStyle,
    c: &mut Vec<Pt>,
    short: f64,
) {
    let mut i = 2;
    while i + 1 < c.len() {
        let jog = c[i - 1].dist(c[i]).min(c[i].dist(c[i + 1])) < short;
        if jog && obs.is_clear(&fat.segment(c[i - 1], c[i + 1]), cp) {
            c.remove(i);
            i = 2.max(i - 1);
        } else {
            i += 1;
        }
    }
    merge_short_end_leg(obs, cp, fat, c, short);
}

/// A last centre leg shorter than `short` (the cursor a hair off the previous leg's line, e.g.
/// on a 0.1 mm grid next to pads placed in mil) is merged into the previous leg: the end moves
/// onto that leg's line (exactly octilinear when the leg is), when the fat leg stays clear and
/// still points forward. Run 23 (finding from main, R3 pair routing UI): offsetting such a leg
/// by ±pitch/2 folded both member ends back into a ≈ 4 mil jog towards each other – the route
/// was dirty and the gateway search replaced it by a detour.
fn merge_short_end_leg(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    fat: &TrackStyle,
    c: &mut Vec<Pt>,
    short: f64,
) {
    let n = c.len();
    if n < 3 {
        return;
    }
    let (a, b, e) = (c[n - 3], c[n - 2], c[n - 1]);
    if b.dist(e) >= short {
        return;
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let e2 = if dx == 0 || dy == 0 || dx.abs() == dy.abs() {
        let (sx, sy) = (dx.signum(), dy.signum());
        let k = (((e.x - b.x) * sx + (e.y - b.y) * sy) as f64 / (sx * sx + sy * sy) as f64).round()
            as Coord;
        Pt::new(b.x + k * sx, b.y + k * sy)
    } else {
        let l2 = (dx as f64).powi(2) + (dy as f64).powi(2);
        let t = ((e.x - a.x) as f64 * dx as f64 + (e.y - a.y) as f64 * dy as f64) / l2;
        Pt::new(
            a.x + (t * dx as f64).round() as Coord,
            a.y + (t * dy as f64).round() as Coord,
        )
    };
    let forward = (e2.x - a.x) as f64 * dx as f64 + (e2.y - a.y) as f64 * dy as f64 > 0.0;
    if forward && obs.is_clear(&fat.segment(a, e2), cp) {
        c.truncate(n - 2);
        c.push(e2);
    }
}

fn with_stub(start: Pt, coupled: &[Pt], corner: CornerMode) -> Vec<Pt> {
    let mut v = shape(start, coupled[0], corner);
    v.extend_from_slice(&coupled[1..]);
    simplify(&mut v);
    v
}

/// Lead-in of the coupled part: midpoint of the start points and the point one pitch ahead of
/// it, perpendicular to their axis on the cursor's side (so the stubs fan out instead of
/// crossing).
fn lead_in(st: &PairStyle, start_p: Pt, start_n: Pt, cursor: Pt) -> (Pt, Pt) {
    let mid = Pt::new((start_p.x + start_n.x) / 2, (start_p.y + start_n.y) / 2);
    let axis = start_p - start_n;
    let al = axis.len().max(1.0);
    let (mut fx, mut fy) = (-(axis.y as f64) / al, axis.x as f64 / al);
    if fx * ((cursor.x - mid.x) as f64) + fy * ((cursor.y - mid.y) as f64) < 0.0 {
        (fx, fy) = (-fx, -fy);
    }
    let ahead = st.pitch() as f64;
    let c0 = Pt::new(
        mid.x + (fx * ahead).round() as Coord,
        mid.y + (fy * ahead).round() as Coord,
    );
    (mid, c0)
}

fn fat_style(st: &PairStyle) -> TrackStyle {
    TrackStyle {
        width: st.fat_width(),
        net: st.net_p,
        layer: st.layer,
    }
}

/// Members from a centreline (offset ±pitch/2, stubs from the start points), verified against
/// `obs`.
#[allow(clippy::too_many_arguments)]
fn members_from_centre(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    centre: Vec<Pt>,
    reached: bool,
    corner: CornerMode,
) -> PairRoute {
    if centre.len() < 2 {
        return PairRoute {
            p: vec![start_p],
            n: vec![start_n],
            centre,
            reached,
            uncoupled: (0.0, 0.0),
            coupled: 0.0,
            clean: true,
            uncoupled_ok: true,
            arcs_p: Vec::new(),
            arcs_n: Vec::new(),
        };
    }
    let d = st.member_offset();
    let left = offset_path(&centre, d);
    let right = offset_path(&centre, -d);
    // positive member on the side nearer its start point (keeps the stubs from crossing)
    let (pc, nc) = if start_p.dist(left[0]) + start_n.dist(right[0])
        <= start_p.dist(right[0]) + start_n.dist(left[0])
    {
        (left, right)
    } else {
        (right, left)
    };
    let p = with_stub(start_p, &pc, corner);
    let n = with_stub(start_n, &nc, corner);
    let uncoupled = (start_p.dist(pc[0]), start_n.dist(nc[0]));
    let coupled = path_length(&centre);
    let clean = members_clean(obs, cp, st, &p, &n)
        && partner_clear(obs, cp, st, start_p, start_n, &pc, &nc);
    let lim = st.max_uncoupled as f64;
    let uncoupled_ok = st.max_uncoupled == 0 || (uncoupled.0 <= lim && uncoupled.1 <= lim);
    PairRoute {
        p,
        n,
        centre,
        reached,
        uncoupled,
        coupled,
        clean,
        uncoupled_ok,
        arcs_p: Vec::new(),
        arcs_n: Vec::new(),
    }
}

/// Walk iterations the gateway candidates of [`route_pair`] may spend together, in units of
/// `max_iter` (bounds the cost of a blocked pad escape deterministically).
pub const GATEWAY_BUDGET: u32 = 6;

/// Route a coupled pair from the member start points towards `cursor`.
#[allow(clippy::too_many_arguments)]
pub fn route_pair(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    cursor: Pt,
    corner: CornerMode,
    max_iter: u32,
) -> PairRoute {
    route_pair_cached(
        obs,
        cp,
        st,
        start_p,
        start_n,
        cursor,
        corner,
        max_iter,
        None,
        &SearchSettings::default(),
    )
}

/// [`route_pair`] with a session raster cache for its grid searches (same obstacles and
/// style for every call that shares the cache; results are identical with and without it).
#[allow(clippy::too_many_arguments)]
pub fn route_pair_cached(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    cursor: Pt,
    corner: CornerMode,
    max_iter: u32,
    cache: Option<&std::cell::RefCell<SearchCache>>,
    search_settings: &SearchSettings,
) -> PairRoute {
    let free = Without {
        inner: obs,
        nets: [st.net_p, st.net_n],
    };
    let (mid, c0) = lead_in(st, start_p, start_n, cursor);
    let fat = fat_style(st);
    // `lead`: centreline points after `mid`; the walk starts at the last one
    // `search`: grid-search fallback when the walk gets stuck (the gateway candidates are
    // compared with the plain walk; the winner is re-run with search)
    let attempt = |lead: &[Pt], search: bool, iters: u32| {
        let proposal = crate::line::head_shape(*lead.last().unwrap(), cursor, corner);
        let walk = if search {
            let _p = crate::prof::scope("pair.walk_search");
            let mut guard = cache.map(|c| c.borrow_mut());
            walk_or_search_cached(
                &free,
                cp,
                &fat,
                proposal,
                WalkPolicy::Shortest,
                iters,
                search_settings,
                guard.as_deref_mut(),
            )
        } else {
            let _p = crate::prof::scope("pair.walk");
            crate::walkaround::walkaround(&free, cp, &fat, proposal, WalkPolicy::Shortest, iters)
        };
        let used = walk.iterations;
        let reached = walk.status == WalkStatus::Done;
        // tidy the fat walk (corner cutting in the corner mode, clean-checked)
        let clean = |a: Pt, b: Pt| free.is_clear(&fat.segment(a, b), cp);
        let walked = {
            let _p = crate::prof::scope("pair.optimize");
            crate::shove::optimize_path_mode(&walk.path, corner, &clean)
        };
        // the lead-in makes the members leave the start points along its direction
        let mut centre = vec![mid];
        centre.extend_from_slice(&lead[..lead.len() - 1]);
        centre.extend(walked);
        simplify(&mut centre);
        {
            let _p = crate::prof::scope("pair.smooth");
            smooth_centre(&free, cp, &fat, &mut centre, st.pitch() as f64 / 2.0);
        }
        let _p = crate::prof::scope("pair.members");
        (
            members_from_centre(obs, cp, st, start_p, start_n, centre, reached, corner),
            used,
        )
    };
    let (first, _) = attempt(&[c0], true, max_iter);
    let ok = |r: &PairRoute| r.clean && r.reached && r.uncoupled_ok;
    // only a failure at the gateway itself is worth a search: dirty / over-long stubs, or a
    // centreline that got stuck within a few pitches of the start
    let stuck_at_start = path_length(&first.centre) < 4.0 * st.pitch() as f64;
    if ok(&first) || (first.clean && first.uncoupled_ok && !stuck_at_start) {
        return first;
    }
    // Gateway search (pad escape): the default lead-in (one pitch straight ahead) is blocked.
    // Candidates, in order: two / three pitches straight ahead (pads wider than the pitch), turn
    // ±45° right away (one / two pitches), a short half-pitch step
    // ahead then turn ±90° (the pair bends round an obstacle in front of the pads), straight
    // back. The best route wins (clean, stubs within limits, reaching, shortest); the search
    // stops at the first full route; routes that do not reach compare by how close they get.
    let score = |r: &PairRoute| {
        (
            !r.clean,
            !r.uncoupled_ok,
            !r.reached,
            // reaching: shortest; not reaching: closest to the cursor
            if r.reached {
                ((r.lengths().0 + r.lengths().1) * 0.5) as i64
            } else {
                r.centre.last().map_or(i64::MAX, |e| e.dist(cursor) as i64)
            },
        )
    };
    let (fx, fy) = {
        let (dx, dy) = ((c0.x - mid.x) as f64, (c0.y - mid.y) as f64);
        let l = dx.hypot(dy).max(1.0);
        (dx / l, dy / l)
    };
    let pitch = st.pitch() as f64;
    let at = |from: Pt, deg: f64, a: f64| {
        let (sn, cs) = deg.to_radians().sin_cos();
        let (ux, uy) = (fx * cs - fy * sn, fx * sn + fy * cs);
        Pt::new(
            from.x + (ux * a).round() as Coord,
            from.y + (uy * a).round() as Coord,
        )
    };
    let step = at(mid, 0.0, pitch / 2.0);
    // further straight ahead first: the coupled part starts clear of the partner's pad
    let mut leads: Vec<Vec<Pt>> = vec![
        vec![at(mid, 0.0, 2.0 * pitch)],
        vec![at(mid, 0.0, 3.0 * pitch)],
    ];
    for k in [1.0, 2.0] {
        for deg in [45.0, -45.0] {
            leads.push(vec![at(mid, deg, k * pitch)]);
        }
    }
    for deg in [90.0, -90.0] {
        leads.push(vec![step, at(step, deg, pitch)]);
    }
    leads.push(vec![at(mid, 180.0, pitch)]);
    let mut best = first;
    let mut best_lead: Option<&Vec<Pt>> = None;
    // deterministic work budget: the candidates share GATEWAY_BUDGET × max_iter walk
    // iterations (a walk that gets stuck early leaves the rest to the next candidate)
    let mut budget = GATEWAY_BUDGET.saturating_mul(max_iter);
    let _pg = crate::prof::scope("pair.gateways");
    for lead in &leads {
        if budget == 0 {
            break;
        }
        crate::prof::count("pair.gateway_n", 1.0);
        let (r, used) = attempt(lead, false, max_iter.min(budget));
        budget = budget.saturating_sub(used.max(1));
        if score(&r) < score(&best) {
            best = r;
            best_lead = Some(lead);
        }
        if ok(&best) {
            return best;
        }
    }
    match best_lead {
        // a better gateway that does not reach yet: let the search finish it
        Some(lead) if best.clean && !best.reached => {
            let (r, _) = attempt(lead, true, max_iter);
            if score(&r) < score(&best) {
                r
            } else {
                best
            }
        }
        _ => best,
    }
}

/// Board view after a shove: `world` minus `removed` plus `added`.
pub fn shoved_view<'w>(world: &'w World, r: &ShoveResult) -> Overlay<'w> {
    let mut ov = Overlay::new(world);
    for id in &r.removed {
        ov.remove(*id);
    }
    for it in &r.added {
        ov.add(it.clone());
    }
    ov
}

/// Coupled centreline the pair pushes with: lead-in + corner shape towards `cursor`.
pub fn pair_centre(
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    cursor: Pt,
    corner: CornerMode,
) -> Vec<Pt> {
    let (mid, c0) = lead_in(st, start_p, start_n, cursor);
    let mut centre = vec![mid];
    centre.extend(shape(c0, cursor, corner));
    simplify(&mut centre);
    centre
}

/// Push & shove for a pair: the coupled part follows the cursor exactly (lead-in + corner
/// shape) and pushes as one fat track (width [`PairStyle::fat_width`], the negative net is
/// friendly to it); the members are then verified against the shoved board.
#[allow(clippy::too_many_arguments)]
pub fn shove_pair(
    world: &World,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    cursor: Pt,
    corner: CornerMode,
    settings: ShoveSettings,
) -> Result<(PairRoute, ShoveResult), ShoveError> {
    let centre = pair_centre(st, start_p, start_n, cursor, corner);
    shove_pair_centre(
        world, cp, st, start_p, start_n, centre, true, corner, settings,
    )
}

/// [`shove_pair`] with an explicit centreline (`reached` is copied into the route).
#[allow(clippy::too_many_arguments)]
pub fn shove_pair_centre(
    world: &World,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    centre: Vec<Pt>,
    reached: bool,
    corner: CornerMode,
    settings: ShoveSettings,
) -> Result<(PairRoute, ShoveResult), ShoveError> {
    if centre.len() < 2 {
        let r = members_from_centre(world, cp, st, start_p, start_n, centre, reached, corner);
        return Ok((r, ShoveResult::default()));
    }
    let friendly = [st.net_n];
    let res = {
        let _p = crate::prof::scope("pair.shove_head");
        shove_head(
            world,
            cp,
            &Head {
                path: &centre,
                width: st.fat_width(),
                net: st.net_p,
                layer: st.layer,
                via: None,
                exclude: &[],
                anchored_end: false,
                free_ends: false,
                friendly: &friendly,
                discs: &[],
            },
            settings,
        )?
    };
    let view = shoved_view(world, &res);
    let _pm = crate::prof::scope("pair.shove_members");
    let r = members_from_centre(&view, cp, st, start_p, start_n, centre, reached, corner);
    if !r.clean {
        return Err(ShoveError::NotClean(0, 0));
    }
    Ok((r, res))
}

/// Shove-limit for a pair: the longest prefix of the coupled centreline towards `cursor`
/// that still shoves cleanly – first cut back to just before the fat head touches copper that
/// cannot give way (`err`'s fixed item or locked copper; collision bisection), then ≤ 5 shove
/// bisections. `None` if not even a short prefix shoves.
#[allow(clippy::too_many_arguments)]
pub fn shove_pair_limited(
    world: &World,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    cursor: Pt,
    corner: CornerMode,
    settings: ShoveSettings,
    err: &ShoveError,
) -> Option<(PairRoute, ShoveResult)> {
    let centre = pair_centre(st, start_p, start_n, cursor, corner);
    if centre.len() < 2 {
        return None;
    }
    let _pl = crate::prof::scope("pair.limited");
    let blocker = match err {
        ShoveError::HitFixed(id) => Some(*id),
        _ => None,
    };
    let fat = fat_style(st);
    let fixed_hit = |f: f64| {
        let pre = crate::router::prefix(&centre, f);
        pre.len() >= 2
            && crate::walkaround::path_collisions(world, cp, &fat, &pre)
                .into_iter()
                .any(|id| Some(id) == blocker || world.get(id).is_some_and(|o| o.locked))
    };
    let mut hi = 1.0;
    if fixed_hit(1.0) {
        let mut lo = 0.0;
        for _ in 0..12 {
            let mid = (lo + hi) / 2.0;
            if fixed_hit(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi = lo;
    }
    let try_at = |f: f64| {
        let pre = crate::router::prefix(&centre, f);
        if pre.len() < 2 {
            return None;
        }
        shove_pair_centre(
            world, cp, st, start_p, start_n, pre, false, corner, settings,
        )
        .ok()
    };
    if let Some(r) = try_at(hi) {
        return Some(r);
    }
    let (mut lo, mut best) = (0.0, None);
    for _ in 0..5 {
        let mid = (lo + hi) / 2.0;
        match try_at(mid) {
            Some(r) => {
                lo = mid;
                best = Some(r);
            }
            None => hi = mid,
        }
    }
    best
}

/// Both members clear of foreign copper, and the members at least `gap` apart (edge to edge)
/// except where the stubs leave their start points.
pub fn members_clean(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    p: &[Pt],
    n: &[Pt],
) -> bool {
    let free = Without {
        inner: obs,
        nets: [st.net_p, st.net_n],
    };
    let foreign_ok = p
        .windows(2)
        .map(|w| st.segment(st.net_p, w[0], w[1]))
        .chain(n.windows(2).map(|w| st.segment(st.net_n, w[0], w[1])))
        .all(|it| free.is_clear(&it, cp));
    // centre distance ≥ pitch, relaxed to the start points' distance where those are closer
    let starts = match (p.first(), n.first()) {
        (Some(a), Some(b)) => a.dist(*b),
        _ => f64::INFINITY,
    };
    let min_centre = (st.pitch() as f64).min(starts) - 2.0;
    let pair_ok = p.windows(2).all(|a| {
        n.windows(2)
            .all(|b| dist_seg_seg(a[0], a[1], b[0], b[1]) >= min_centre)
    });
    foreign_ok && pair_ok
}

/// The coupled parts (stubs excluded) clear of the partner net's other copper – its start via,
/// earlier legs: `members_clean` hides both nets (the stubs may have to pass close to the
/// partner's pad), but a coupled member running over the partner's via is a short. Partner
/// copper that already violates clearance to the member's own start object (fine-pitch pads
/// closer than the clearance rule) is excused – the board had that conflict before routing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn partner_clear(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    start_p: Pt,
    start_n: Pt,
    pc: &[Pt],
    nc: &[Pt],
) -> bool {
    let check = |path: &[Pt], start: Pt, net: NetId, other: NetId| {
        // own start objects: copper of `net` at the start point
        let own: Vec<&Item> = obs
            .in_box(&crate::geom::BBox::of_points(start, start))
            .into_iter()
            .filter_map(|id| obs.get(id))
            .filter(|o| o.net == net && o.core_dist_point(start) <= 1.0)
            .collect();
        let excused = |o: &Item| own.iter().any(|s| crate::item::collides(s, o, cp));
        path.windows(2).all(|w| {
            let it = st.segment(net, w[0], w[1]);
            obs.colliding(&it, cp)
                .into_iter()
                .all(|id| obs.get(id).is_none_or(|o| o.net != other || excused(o)))
        })
    };
    check(pc, start_p, st.net_p, st.net_n) && check(nc, start_n, st.net_n, st.net_p)
}

/// Lengthen the shorter member with small meanders until the skew is within `tolerance`.
/// The partner member is an obstacle (bumps go to the outside). Returns the tune status.
pub fn tune_skew(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &mut PairRoute,
    tolerance: f64,
) -> TuneStatus {
    tune_skew_biased(obs, cp, st, route, tolerance, 0.0)
}

/// [`tune_skew`] with the members' earlier lengths counted in: `bias` = length(P) − length(N)
/// of the already fixed stretches (layer changes), so the total skew is tuned in this leg.
pub fn tune_skew_biased(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &mut PairRoute,
    tolerance: f64,
    bias: f64,
) -> TuneStatus {
    tune_skew_with(obs, cp, st, route, tolerance, bias, true)
}

/// [`tune_skew_biased`] with the [`MeanderSettings::chamfer_fallback`] switch (run 65): off,
/// the skew bumps keep their chamfer (no ¾ / ½-chamfer single-track retries, the taller skew
/// bumps keep it too).
pub fn tune_skew_with(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &mut PairRoute,
    tolerance: f64,
    bias: f64,
    chamfer_fallback: bool,
) -> TuneStatus {
    let (lp0, ln) = route.lengths();
    let lp = lp0 + bias;
    if (lp - ln).abs() <= tolerance {
        return TuneStatus::Reached;
    }
    // target is the leg length of the shorter member that equalises the totals
    let (short_is_p, target) = if lp < ln {
        (true, ln - bias)
    } else {
        (false, lp)
    };
    let (own, partner, own_net, partner_net) = if short_is_p {
        (route.p.clone(), &route.n, st.net_p, st.net_n)
    } else {
        (route.n.clone(), &route.p, st.net_n, st.net_p)
    };
    let mut extra = ItemSet::default();
    for (k, w) in partner.windows(2).enumerate() {
        let mut it = st.segment(partner_net, w[0], w[1]);
        it.id = (1 << 61) + k as ItemId;
        extra.0.push(it);
    }
    let without_own = WithoutFree {
        inner: obs,
        nets: [own_net, own_net],
    };
    let both = With {
        inner: &without_own,
        extra: &extra,
    };
    // small bumps: amplitude 1–3 × pitch, spacing from the pair gap rule
    let spacing = st.width + st.gap.max(st.width);
    let s = MeanderSettings {
        arcs: false,
        style: MeanderStyle::Accordion,
        min_amplitude: spacing / 2,
        max_amplitude: 3 * spacing / 2,
        spacing,
        chamfer: spacing / 4,
        tolerance,
        left_first: true,
        chamfer_fallback,
    };
    // (run 62: taller skew bumps when the small ones leave skew)
    let run = |m: &MeanderSettings| {
        tune_path_skew(
            &both, cp, &own, st.width, own_net, st.layer, target, m, true,
        )
    };
    let r = taller_skew(run(&s), &s, target, run);
    if short_is_p {
        route.p = r.path;
        crate::pairarc::retain_arcs(&route.p, &mut route.arcs_p);
    } else {
        route.n = r.path;
        crate::pairarc::retain_arcs(&route.n, &mut route.arcs_n);
    }
    // run 88: the meanders cannot clean what was dirty before (a member over the partner's
    // via – `partner_clear` – is not part of `members_clean`): a dirty route stays dirty
    // (tr-geom oracle, pair-arc seed 6081: a dirty layer-1 stretch was committed clean)
    route.clean = route.clean && members_clean(obs, cp, st, &route.p, &route.n);
    r.status
}

/// Skew meanders that left skew (run 62): once more with bumps up to twice the usual height
/// (three pair spacings) and half the chamfer – a skew larger than the room for the small
/// bumps along the shorter member (a short leg between corners) can fit in fewer, taller ones,
/// and a smaller chamfer adds more length per bump height on a shorter footprint (`2c +
/// spacing`; the legs keep the spacing). Tried only when the small bumps placed some (a stretch
/// without room for any took none taller either on the session rows – the retry cost 27 % of
/// the arc-meander row's tune instructions for nothing); taken when it places bumps and leaves
/// clearly less of the wanted length missing (by ½ tolerance). (Measured on the session rows:
/// half the chamfer alone gives most of the gain; three times the height adds nothing;
/// trombone bumps or a lower minimum height are worse; a narrower spacing would beat both but
/// breaks the legs' gap-rule spacing.)
fn taller_skew(
    rs: crate::tune::TuneResult,
    sm: &MeanderSettings,
    want: f64,
    run: impl Fn(&MeanderSettings) -> crate::tune::TuneResult,
) -> crate::tune::TuneResult {
    let left = |r: &crate::tune::TuneResult| (want - r.length).abs();
    if left(&rs) <= sm.tolerance || rs.bumps == 0 {
        return rs;
    }
    let tall = MeanderSettings {
        max_amplitude: 2 * sm.max_amplitude,
        chamfer: if sm.chamfer_fallback {
            sm.chamfer / 2
        } else {
            sm.chamfer
        },
        ..*sm
    };
    let _q = crate::prof::scope("skew.tall");
    let rt = run(&tall);
    drop(_q);
    if rt.bumps > 0 && left(&rt) < left(&rs) - sm.tolerance / 2.0 {
        rt
    } else {
        rs
    }
}

/// Meander settings for the pair's centreline: adjacent meander legs face each other with the
/// same-net members, so their centre distance is `pitch + width + gap` (the facing members keep
/// the pair gap); chamfer a third of that.
pub fn pair_meander_settings(st: &PairStyle, style: MeanderStyle) -> MeanderSettings {
    let spacing = st.pitch() + st.width + st.gap;
    MeanderSettings {
        arcs: false,
        style,
        min_amplitude: spacing,
        max_amplitude: 4 * spacing,
        spacing,
        chamfer: spacing / 3,
        tolerance: (tr_model::units::UNITS_PER_UM * 5) as f64,
        left_first: true,
        chamfer_fallback: true,
    }
}

/// A re-offset member stretch `new` with its unbumped runs given back as the original member
/// stretch `orig` (run 32): the members are rebuilt from the meandered centreline, so where
/// no bump sits their vertices are the originals only to a few units – enough to lose the
/// chord identity of a spanned imported arc ([`crate::reround`] rebuilds an arc only from its
/// exact chords). A maximal run of `new` vertices within `tol` of `orig` (segment midpoints
/// too; never inside an arc corner of `arcs`) is replaced by the original vertices between
/// its ends; a run end within `tol` of an original vertex snaps to it. The first and last
/// vertex (the exact splice points) stay.
fn restore_unbumped(new: &[Pt], orig: &[Pt], arcs: &[ArcCorner], tol: f64) -> Vec<Pt> {
    let _p = crate::prof::scope("pair.restore");
    // effort (run 32): the nearest-segment scans, ≈ 1 per 1000 point-segment tests
    crate::tune::effort_add((new.len() * orig.len() / 1000) as u64);
    if new.len() < 3 || orig.len() < 2 {
        return new.to_vec();
    }
    let near = |q: Pt| {
        orig.windows(2)
            .map(|w| crate::geom::dist_point_seg(q, w[0], w[1]))
            .fold(f64::MAX, f64::min)
            <= tol
    };
    // vertices strictly inside an arc corner (its chord points) never count as on the line
    let mut in_arc = vec![false; new.len()];
    for a in arcs {
        if let Some(i) = new.iter().position(|p| *p == a.start) {
            if let Some(j) = new[i..].iter().position(|p| *p == a.end) {
                for f in &mut in_arc[i + 1..i + j] {
                    *f = true;
                }
            }
        }
    }
    let on: Vec<bool> = new
        .iter()
        .enumerate()
        .map(|(k, p)| !in_arc[k] && near(*p))
        .collect();
    // cumulative arc length of the original vertices
    let mut cum = vec![0.0];
    for w in orig.windows(2) {
        cum.push(cum.last().unwrap() + w[0].dist(w[1]));
    }
    let snap = |q: Pt| orig.iter().copied().find(|v| v.dist(q) <= tol).unwrap_or(q);
    let last = new.len() - 1;
    let mut out: Vec<Pt> = Vec::with_capacity(new.len());
    let mut i = 0;
    while i <= last {
        if !on[i] {
            out.push(new[i]);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < last && on[j + 1] && {
            let (p, q) = (new[j], new[j + 1]);
            near(Pt::new((p.x + q.x) / 2, (p.y + q.y) / 2))
        } {
            j += 1;
        }
        let (p, q) = (
            if i == 0 { new[i] } else { snap(new[i]) },
            if j == last { new[j] } else { snap(new[j]) },
        );
        let (si, sj) = (
            crate::geom::along_path(orig, p),
            crate::geom::along_path(orig, q),
        );
        out.push(p);
        if j > i {
            if sj > si {
                out.extend(
                    orig.iter()
                        .zip(&cum)
                        .filter(|(v, c)| **c > si && **c < sj && **v != p && **v != q)
                        .map(|(v, _)| *v),
                );
            } else {
                out.extend_from_slice(&new[i + 1..j]);
            }
            out.push(q);
        }
        i = j + 1;
    }
    out.dedup();
    out
}

/// Length-tune a pair as a whole: meanders go into the centreline (as the fat track), the
/// members are re-offset from it, so both grow together. `target` is the mean member length.
/// Mitred offsets of a meander add the same length to both members (each bump has as many
/// inner as outer corners per member), so the remaining skew is the stubs'; tune it after with
/// [`tune_skew`].
///
/// Works on a routed, not yet committed [`PairRoute`] (no board items are walked, so there are
/// no imported arcs to span – run 33); committed pair copper, incl. imported arc corners, is
/// tuned with [`PairTuneSession`].
pub fn tune_pair(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &mut PairRoute,
    target: f64,
    ms: &MeanderSettings,
    corner: CornerMode,
) -> TuneStatus {
    tune_pair_arcs(obs, cp, st, route, target, ms, corner, 0)
}

/// [`tune_pair`] with arc corners: one round serpentine for both members as measured in RefEDA
/// ([`crate::pairwave`]), the route's own corners with radius ≤ `arc_radius`. What it cannot
/// reach takes the rounded bumps ([`crate::pairarc::round_route`]; corners too tight for
/// concentric member arcs stay chamfered). The length error is measured on the rounded pair (exact arc lengths).
#[allow(clippy::too_many_arguments)]
pub fn tune_pair_arcs(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &mut PairRoute,
    target: f64,
    ms: &MeanderSettings,
    corner: CornerMode,
    arc_radius: Coord,
) -> TuneStatus {
    let mean = |r: &PairRoute| {
        let (a, b) = r.lengths();
        (a + b) / 2.0
    };
    let now = mean(route);
    if now > target + ms.tolerance {
        return TuneStatus::Long {
            excess: now - target,
        };
    }
    if (now - target).abs() <= ms.tolerance || route.centre.len() < 2 {
        return TuneStatus::Reached;
    }
    let free = WithoutFree {
        inner: obs,
        nets: [st.net_p, st.net_n],
    };
    let (sp, sn) = (route.p[0], route.n[0]);
    let base_centre = route.centre.clone();
    let base_centre_len = path_length(&base_centre);
    let mut want = base_centre_len + (target - now);
    let mut best: Option<PairRoute> = None;
    if arc_radius > 0 {
        best =
            crate::pairwave::wave_route(obs, &free, cp, st, route, target, ms, corner, arc_radius);
    }
    // two passes: the members' offsets / stubs shift the mean slightly against the centreline
    for _ in 0..3 {
        if best
            .as_ref()
            .is_some_and(|b| (mean(b) - target).abs() <= ms.tolerance)
        {
            break;
        }
        let r = tune_path_skew(
            &free,
            cp,
            &base_centre,
            st.fat_width(),
            st.net_p,
            st.layer,
            want,
            &MeanderSettings {
                tolerance: ms.tolerance / 2.0,
                ..*ms
            },
            true,
        );
        let mut cand = members_from_centre(obs, cp, st, sp, sn, r.path, route.reached, corner);
        if arc_radius > 0 && cand.clean {
            if let Some(rr) =
                crate::pairarc::round_route(obs, cp, st, &cand, arc_radius, corner, false)
            {
                cand = rr;
            }
        }
        if !cand.clean {
            break;
        }
        let err = mean(&cand) - target;
        let better = best
            .as_ref()
            .is_none_or(|b| err.abs() < (mean(b) - target).abs());
        if better {
            best = Some(cand);
        }
        if err.abs() <= ms.tolerance {
            break;
        }
        want -= err;
    }
    let Some(b) = best else {
        return TuneStatus::Short {
            missing: target - now,
        };
    };
    let err = mean(&b) - target;
    *route = b;
    if err.abs() <= ms.tolerance {
        TuneStatus::Reached
    } else if err < 0.0 {
        TuneStatus::Short { missing: -err }
    } else {
        TuneStatus::Long { excess: err }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairMode {
    Walkaround,
    /// Push & shove with the fat centreline; when blocked: walkaround or head limiting
    /// ([`PairRouter::shove_fallback`]).
    Shove,
}

/// Via pair placed on a layer change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairVia {
    pub diameter: Coord,
    pub layers: (LayerId, LayerId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairError {
    NotRouting,
    /// Nothing clean to fix / commit.
    NoRoute,
    ViaBlocked,
    /// [`PairRouter::commit_to`]: the centreline has no corner with that index.
    NoSuchCorner,
    /// [`PairRouter::commit_to`]: the pair up to the corner cannot be placed on its own (the
    /// members cannot be cut square there, or the shove of the shorter pair fails); the session
    /// goes on unchanged.
    PrefixBlocked,
}

/// What the editor draws for a pair session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairPreview {
    /// Fixed stretches (earlier layers, via pairs) + the current members (ids 0).
    pub items: Vec<Item>,
    /// New geometry of copper moved by shove (ids 0) over the whole session (earlier legs
    /// too), replacing `removed`.
    pub changed: Vec<Item>,
    /// Items of the board passed to `PairRouter::new` replaced by `changed` (sorted).
    pub removed: Vec<ItemId>,
    pub shove_fallback: Option<ShoveError>,
    pub reached: bool,
    pub clean: bool,
    /// Total member lengths (all legs) and skew.
    pub lengths: (f64, f64),
    /// Re-rounded shoved arcs in `changed` ([`PairRouter::reround_arcs`]; `changed` holds
    /// their chords).
    pub arcs: Vec<crate::router::NewArc>,
    /// Shove diagnostics of the current legs (zero without a shove).
    pub shove: crate::shove::ShoveStats,
    /// Corners of the current coupled centreline ([`PairRoute::corners`]) – where
    /// [`PairRouter::commit_to`] may cut the pair. The last leg, with the arcs that lead into
    /// it, is what an editor draws as the look-ahead segment.
    pub corners: Vec<Pt>,
}

/// Interactive session for a pair, same shape as [`crate::router::Router`]:
/// `start` → `update`* → (`switch_layer`)* → `commit` | `cancel`.
pub struct PairRouter<'w> {
    base: &'w World,
    /// Working copy holding fixed legs and their shoves (after the first layer change).
    work: Option<World>,
    cp: &'w dyn ClearanceProvider,
    pub style: PairStyle,
    pub corner: CornerMode,
    pub max_iter: u32,
    pub mode: PairMode,
    pub shove: ShoveSettings,
    /// What [`PairMode::Shove`] does when the full head cannot be shoved.
    pub shove_fallback: ShoveFallback,
    /// Skew tolerance; `commit` tunes the shorter member when the skew exceeds it (0 = off).
    pub skew_tolerance: f64,
    /// Target mean member length over all legs; `commit` meanders the last leg's centreline
    /// towards it (0 = off).
    pub target_length: f64,
    pub meander: MeanderStyle,
    /// [`MeanderSettings::chamfer_fallback`] of `commit`'s length and skew tunes (default on;
    /// off, the meanders keep their configured chamfer – run 65).
    pub chamfer_fallback: bool,
    /// Shoved imported arcs get arcs again (preview and commit, [`crate::reround`]).
    pub reround_arcs: bool,
    /// Arc corners of radius ≤ this on the coupled part, concentric member arcs
    /// ([`crate::pairarc`]; 0 = chamfered / mitred corners only).
    pub arc_radius: Coord,
    /// Arc corners of the fixed legs.
    fixed_arcs: Vec<crate::router::NewArc>,
    /// The via the rules were built for ([`PairRouter::apply`]): `switch_layer` refuses a
    /// larger one, whose drill the provider may not have assumed (DESIGN §3.50).
    session_via: Option<PairVia>,
    start: Option<(Pt, Pt)>,
    last: Option<PairRoute>,
    shoved: ShoveResult,
    fallback: Option<ShoveError>,
    /// Fixed items (earlier legs + vias), in router items.
    fixed: Vec<Item>,
    /// Lengths of the fixed legs (p, n).
    fixed_len: (f64, f64),
    done_removed: BTreeSet<ItemId>,
    done_added: BTreeMap<ItemId, Item>,
    /// Work ids in `done_added` that are routed copper (members, vias), not shoved copies.
    done_routed: BTreeSet<ItemId>,
    /// Search raster of the current leg (same obstacles until the next layer change).
    search_cache: std::cell::RefCell<SearchCache>,
    /// Caller's tag for the clearance provider (see [`PairRouter::with_search_cache`]).
    rules_tag: u64,
    /// Cursor of the last update (run 83: an unsettled route is settled before it is fixed).
    last_cursor: Option<Pt>,
    /// Grid-search settings of the centreline searches (run 83: was always the default;
    /// [`SearchSettings::frame_expansions`] bounds an update's search work).
    pub search: SearchSettings,
}

impl<'w> PairRouter<'w> {
    /// Take the exported-arc settings of `s` (`arc_radius`, `reround_arcs`) – the ones
    /// [`crate::model::BoardRules::for_pair_session`] resolved the new tracks' kinds for.
    pub fn apply(&mut self, s: &crate::model::PairSessionSettings) {
        self.arc_radius = s.arc_radius;
        self.reround_arcs = s.reround_arcs;
        self.session_via = Some(s.via());
    }

    pub fn new(world: &'w World, cp: &'w dyn ClearanceProvider, style: PairStyle) -> Self {
        PairRouter {
            base: world,
            work: None,
            cp,
            style,
            corner: CornerMode::Mitred45 {
                diagonal_first: false,
            },
            max_iter: 64,
            mode: PairMode::Walkaround,
            shove: ShoveSettings::default(),
            shove_fallback: ShoveFallback::Walkaround,
            skew_tolerance: 0.0,
            target_length: 0.0,
            meander: MeanderStyle::Accordion,
            chamfer_fallback: true,
            reround_arcs: true,
            arc_radius: 0,
            fixed_arcs: Vec::new(),
            session_via: None,
            start: None,
            last: None,
            shoved: ShoveResult::default(),
            fallback: None,
            fixed: Vec::new(),
            fixed_len: (0.0, 0.0),
            done_removed: BTreeSet::new(),
            done_added: BTreeMap::new(),
            done_routed: BTreeSet::new(),
            search_cache: std::cell::RefCell::new(SearchCache::default()),
            rules_tag: 0,
            last_cursor: None,
            search: SearchSettings::default(),
        }
    }

    /// Reuse the search raster of an earlier pair router across editor frames (same contract
    /// as [`crate::router::Router::with_search_cache`]: kept only for a world with the same
    /// content stamp, the same `rules_tag` and the same pair nets; results are identical with
    /// and without it).
    pub fn with_search_cache(mut self, cache: SearchCache, rules_tag: u64) -> Self {
        self.rules_tag = rules_tag;
        *self.search_cache.get_mut() = cache;
        self.reset_search_cache();
        self
    }

    /// Hand the search raster back to the caller for the next frame's pair router.
    pub fn take_search_cache(&mut self) -> SearchCache {
        std::mem::take(self.search_cache.get_mut())
    }

    /// Drop the raster unless it belongs to the current obstacle world, rules and pair (the
    /// raster hides both member nets; the cache key itself holds only the positive one).
    fn reset_search_cache(&self) {
        let tag = self.rules_tag
            ^ self.style.net_n.0.rotate_left(29)
            ^ self.style.net_p.0.rotate_left(47)
            ^ 0x9E37_79B9_7F4A_7C15;
        let ctx = (self.world().stamp(), tag);
        let mut c = self.search_cache.borrow_mut();
        if c.ctx != Some(ctx) {
            c.clear();
            c.ctx = Some(ctx);
        }
    }

    fn world(&self) -> &World {
        self.work.as_ref().unwrap_or(self.base)
    }

    /// Search raster cache statistics (tile hits, tiles rasterised) of this router.
    pub fn search_cache_stats(&self) -> (usize, usize) {
        self.search_cache.borrow().stats()
    }

    pub fn start(&mut self, start_p: Pt, start_n: Pt) {
        self.cancel();
        // a search paused by an earlier router of the editor's per-frame flow may resume
        self.search_cache.get_mut().stash_pending();
        self.start = Some((start_p, start_n));
    }

    /// The last update is final: none of its grid searches paused at
    /// [`SearchSettings::frame_expansions`] (shared by the update's searches). Otherwise
    /// further updates at the same cursor continue and settle on the uninterrupted result –
    /// call `update` on idle frames until this holds (as [`crate::router::Router`]).
    pub fn is_settled(&self) -> bool {
        !self.search_cache.borrow().is_pending()
    }

    /// Updates at the last cursor until settled.
    fn settle(&mut self) {
        while !self.is_settled() {
            let Some(c) = self.last_cursor else { break };
            if self.update(c).is_none() {
                break;
            }
        }
    }

    pub fn is_routing(&self) -> bool {
        self.start.is_some()
    }

    /// Preview for the cursor (`None` if not routing). [`PairRouter::preview`] has the full
    /// editor view (fixed legs, shoved copper).
    pub fn update(&mut self, cursor: Pt) -> Option<&PairRoute> {
        self.start?;
        // run 83: grid searches may pause at the frame budget and resume next update
        self.search_cache.get_mut().begin_update(cursor);
        let ok = self.update_inner(cursor).is_some();
        self.search_cache.get_mut().end_update();
        self.last_cursor = Some(cursor);
        if ok {
            self.last.as_ref()
        } else {
            None
        }
    }

    fn update_inner(&mut self, cursor: Pt) -> Option<&PairRoute> {
        let (sp, sn) = self.start?;
        self.shoved = ShoveResult::default();
        self.fallback = None;
        let walk = |w: &World| {
            route_pair_cached(
                w,
                self.cp,
                &self.style,
                sp,
                sn,
                cursor,
                self.corner,
                self.max_iter,
                Some(&self.search_cache),
                &self.search,
            )
        };
        let r = match self.mode {
            PairMode::Walkaround => {
                let _p = crate::prof::scope("pair.route");
                walk(self.world())
            }
            PairMode::Shove => match shove_pair(
                self.world(),
                self.cp,
                &self.style,
                sp,
                sn,
                cursor,
                self.corner,
                self.shove,
            ) {
                Ok((r, s)) => {
                    self.shoved = s;
                    r
                }
                Err(e) => {
                    let limited = match self.shove_fallback {
                        ShoveFallback::Limit => shove_pair_limited(
                            self.world(),
                            self.cp,
                            &self.style,
                            sp,
                            sn,
                            cursor,
                            self.corner,
                            self.shove,
                            &e,
                        ),
                        ShoveFallback::Walkaround => None,
                    };
                    self.fallback = Some(e);
                    match limited {
                        Some((r, s)) => {
                            self.shoved = s;
                            r
                        }
                        None => {
                            let _p = crate::prof::scope("pair.route_fb");
                            walk(self.world())
                        }
                    }
                }
            },
        };
        let r = if self.arc_radius > 0 && r.clean {
            let _p = crate::prof::scope("pair.arcs");
            let view = shoved_view(self.world(), &self.shoved);
            crate::pairarc::round_route(
                &view,
                self.cp,
                &self.style,
                &r,
                self.arc_radius,
                self.corner,
                true,
            )
            .unwrap_or(r)
        } else {
            r
        };
        self.last = Some(r);
        self.last.as_ref()
    }

    fn member_items(&self, r: &PairRoute) -> Vec<Item> {
        r.items(&self.style)
    }

    pub fn preview(&self) -> PairPreview {
        let mut items = self.fixed.clone();
        let (mut reached, mut clean, mut lens) = (true, true, self.fixed_len);
        let mut arcs = self.fixed_arcs.clone();
        if let Some(r) = &self.last {
            items.extend(self.member_items(r));
            arcs.extend(r.new_arcs(&self.style));
            reached = r.reached;
            clean = r.clean;
            let (a, b) = r.lengths();
            lens = (lens.0 + a, lens.1 + b);
        }
        // relative to the board passed to `new` (like `commit`): copies shoved by fixed legs
        // that the current legs did not move again, plus the current shove
        let mut changed: Vec<Item> = self
            .done_added
            .iter()
            .filter(|(id, _)| !self.done_routed.contains(id) && !self.shoved.removed.contains(id))
            .map(|(_, it)| Item {
                id: 0,
                ..it.clone()
            })
            .collect();
        changed.extend(self.shoved.added.iter().cloned());
        let mut removed: Vec<ItemId> = self.done_removed.iter().copied().collect();
        removed.extend(
            self.shoved
                .removed
                .iter()
                .filter(|id| !self.done_added.contains_key(id))
                .copied(),
        );
        removed.sort_unstable();
        removed.dedup();
        if self.reround_arcs && !removed.is_empty() {
            // same re-rounding as `commit` (members in `modified` so they stay apart)
            let tx = crate::router::Transaction {
                added: changed,
                removed,
                modified: items,
                arcs,
            };
            let r = crate::reround::reround_arcs(&tx, self.base, self.cp);
            (changed, removed, items, arcs) = (r.added, r.removed, r.modified, r.arcs);
        }
        PairPreview {
            items,
            changed,
            removed,
            shove_fallback: self.fallback.clone(),
            reached,
            clean,
            lengths: lens,
            arcs,
            shove: self.shoved.stats(),
            corners: self
                .last
                .as_ref()
                .map(PairRoute::corners)
                .unwrap_or_default(),
        }
    }

    /// Fix the current members, place a via pair at their ends (spread to via diameter +
    /// clearance, entered at 45°) and continue on `layer` from the vias. After
    /// [`PairRouter::apply`] a via larger than the session's ([`PairSessionSettings::via`]) is
    /// refused with [`PairError::ViaBlocked`].
    ///
    /// [`PairSessionSettings::via`]: crate::model::PairSessionSettings::via
    pub fn switch_layer(&mut self, layer: LayerId, via: PairVia) -> Result<PairPreview, PairError> {
        self.settle();
        if self.start.is_none() {
            return Err(PairError::NotRouting);
        }
        if self
            .session_via
            .is_some_and(|sv| via.diameter > sv.diameter)
        {
            // larger than the via the rules were built for (its drill may break a "Hole" gap)
            return Err(PairError::ViaBlocked);
        }
        let r = self.last.clone().ok_or(PairError::NoRoute)?;
        if !r.clean || r.centre.len() < 2 {
            return Err(PairError::NoRoute);
        }
        // the next leg sees other obstacles (fixed leg, vias, shoved copper)
        self.search_cache.borrow_mut().clear();
        let st = self.style;
        let (vp, vn) = via_pair_positions(self.cp, &st, &r, via);
        let mut p = r.p.clone();
        let ext = shape(*p.last().unwrap(), vp, self.corner);
        crate::pairarc::extend_path(&mut p, &ext);
        let mut n = r.n.clone();
        let ext = shape(*n.last().unwrap(), vn, self.corner);
        crate::pairarc::extend_path(&mut n, &ext);
        let mk_via = |net: NetId, at: Pt| Item {
            id: 0,
            net,
            shape: Shape::Via {
                p: at,
                diameter: via.diameter,
                layers: via.layers,
            },
            locked: false,
        };
        let vias = [mk_via(st.net_p, vp), mk_via(st.net_n, vn)];
        // verification on the (shoved) board: members + vias against foreign copper, the vias
        // against the other member and each other
        let verify = |shoved: &ShoveResult| -> bool {
            let view = shoved_view(self.world(), shoved);
            if !members_clean(&view, self.cp, &st, &p, &n) {
                return false;
            }
            let free = Without {
                inner: &view,
                nets: [st.net_p, st.net_n],
            };
            let mut own = ItemSet::default();
            for (k, it) in p
                .windows(2)
                .map(|w| st.segment(st.net_p, w[0], w[1]))
                .chain(n.windows(2).map(|w| st.segment(st.net_n, w[0], w[1])))
                .chain(vias.iter().cloned())
                .enumerate()
            {
                own.0.push(Item {
                    id: (1 << 61) + k as ItemId,
                    ..it
                });
            }
            // run 88: and against the partner's copper of the earlier legs (fixed in the
            // working copy, hidden from `free` with both nets) – a via pair placed back next
            // to an earlier leg of the other member (robust pair router, seed 7630)
            let earlier_ok = |v: &Item| {
                self.fixed.iter().all(|f| {
                    f.net == v.net
                        || (f.net != st.net_p && f.net != st.net_n)
                        || !crate::item::collides(v, f, self.cp)
                })
            };
            vias.iter()
                .all(|v| free.is_clear(v, self.cp) && own.is_clear(v, self.cp) && earlier_ok(v))
        };
        if !verify(&self.shoved) {
            // Shove mode: push again from the board, with the coupled part as the fat head
            // extended to the via pair's midpoint and, on every layer of the via span, a bar
            // vp–vn of via diameter (covers both discs: a victim is walked around the pair as one
            // obstacle, never into the gap between the members or the vias)
            let shoved = (self.mode == PairMode::Shove)
                .then(|| {
                    let friendly = [st.net_n];
                    let vm = Pt::new((vp.x + vn.x) / 2, (vp.y + vn.y) / 2);
                    let mut centre = r.centre.clone();
                    centre.push(vm);
                    simplify(&mut centre);
                    let bar = [vp, vn];
                    let mut heads = vec![Head {
                        path: &centre,
                        width: st.fat_width(),
                        net: st.net_p,
                        layer: st.layer,
                        via: None,
                        exclude: &[],
                        anchored_end: false,
                        free_ends: false,
                        friendly: &friendly,
                        discs: &[],
                    }];
                    for l in via.layers.0..=via.layers.1 {
                        heads.push(Head {
                            path: &bar,
                            width: via.diameter,
                            net: st.net_p,
                            layer: l,
                            via: None,
                            exclude: &[],
                            anchored_end: false,
                            // nothing attached to the bar off the arriving layer: victims
                            // (e.g. one running along the via axis) may pass either end
                            free_ends: l != st.layer,
                            friendly: &friendly,
                            discs: &[],
                        });
                    }
                    shove_heads(self.world(), self.cp, &heads, self.shove).ok()
                })
                .flatten()
                .filter(|r| verify(r));
            match shoved {
                Some(r) => self.shoved = r,
                None => return Err(PairError::ViaBlocked),
            }
        }
        // fix into the working copy
        let mut work = self.work.take().unwrap_or_else(|| self.base.clone());
        let shoved = std::mem::take(&mut self.shoved);
        for id in shoved.removed {
            work.remove(id);
            if self.done_added.remove(&id).is_none() {
                self.done_removed.insert(id);
            }
        }
        let mut new_items: Vec<Item> = p
            .windows(2)
            .map(|w| st.segment(st.net_p, w[0], w[1]))
            .chain(n.windows(2).map(|w| st.segment(st.net_n, w[0], w[1])))
            .collect();
        new_items.extend(vias.iter().cloned());
        let n_routed = new_items.len();
        for (k, it) in new_items.iter().cloned().chain(shoved.added).enumerate() {
            // the pair's own legs and vias are fixed for later legs (never shoved away from
            // under the next leg's start)
            let id = work.insert(Item {
                id: 0,
                locked: it.locked || k < n_routed,
                ..it.clone()
            });
            self.done_added.insert(id, it);
            if k < n_routed {
                self.done_routed.insert(id);
            }
        }
        self.work = Some(work);
        self.reset_search_cache();
        self.fixed.extend(new_items);
        self.fixed_len.0 += crate::pairarc::member_length(&p, &r.arcs_p);
        self.fixed_len.1 += crate::pairarc::member_length(&n, &r.arcs_n);
        self.fixed_arcs.extend(r.new_arcs(&st));
        self.style.layer = layer;
        self.start = Some((vp, vn));
        self.last = None;
        self.fallback = None;
        Ok(self.preview())
    }

    /// Everything as one transaction relative to the board passed to [`PairRouter::new`]
    /// (both members of all legs, via pairs, shoved copper), skew-tuned over all legs if
    /// requested. `None` if there is no clean preview to commit.
    pub fn commit(&mut self) -> Option<crate::router::Transaction> {
        self.settle();
        let mut r = self.last.take()?;
        // run 52: the length-only tune (full target), kept for when the skew tune finds no room
        let mut full: Option<PairRoute> = None;
        // run 57: the untuned route and the leg target / skew of the half-skew-low tune, for a
        // retry with wider pair bumps when the skew meanders find no room
        let mut widen: Option<(PairRoute, f64, f64)> = None;
        if self.target_length > 0.0 {
            let view = shoved_view(self.world(), &self.shoved);
            let fixed_mean = (self.fixed_len.0 + self.fixed_len.1) / 2.0;
            let ms = MeanderSettings {
                chamfer_fallback: self.chamfer_fallback,
                ..pair_meander_settings(&self.style, self.meander)
            };
            let leg_target = self.target_length - fixed_mean;
            let r0 = r.clone();
            tune_pair_arcs(
                &view,
                self.cp,
                &self.style,
                &mut r,
                leg_target,
                &ms,
                self.corner,
                self.arc_radius,
            );
            if self.skew_tolerance > 0.0 {
                // skew tuning lifts the shorter member to the longer one (mean + skew/2):
                // aim the pair that much lower so the final length lands on the target
                let (a, b) = r.lengths();
                let skew = (a - b + self.fixed_len.0 - self.fixed_len.1).abs();
                if skew > self.skew_tolerance {
                    widen = Some((r0.clone(), leg_target - skew / 2.0, skew));
                    full = Some(std::mem::replace(&mut r, r0));
                    tune_pair_arcs(
                        &view,
                        self.cp,
                        &self.style,
                        &mut r,
                        leg_target - skew / 2.0,
                        &ms,
                        self.corner,
                        self.arc_radius,
                    );
                }
            }
        }
        if self.skew_tolerance > 0.0 {
            let view = shoved_view(self.world(), &self.shoved);
            let bias = self.fixed_len.0 - self.fixed_len.1;
            let skew0 = r.skew();
            tune_skew_with(
                &view,
                self.cp,
                &self.style,
                &mut r,
                self.skew_tolerance,
                bias,
                self.chamfer_fallback,
            );
            // the skew meanders found no room at all: the pair aimed half the skew low for
            // nothing – take the length-only tune (reaches the target, the skew stays as it was)
            if (r.skew() - skew0).abs() < 1.0 {
                // run 57: the shorter member boxed in (the pair bumps' U is a gap wide inside):
                // pair bumps with room for a skew bump inside every U – kept when the pair is
                // clean, reaches the target and the skew meanders really took the skew
                if let Some((r0, goal, skew)) = widen.take() {
                    let view = shoved_view(self.world(), &self.shoved);
                    let ms = MeanderSettings {
                        chamfer_fallback: self.chamfer_fallback,
                        ..pair_meander_settings(&self.style, self.meander)
                    };
                    let sk_spacing = self.style.width + self.style.gap.max(self.style.width);
                    let msw = MeanderSettings {
                        spacing: ms.spacing + 2 * sk_spacing,
                        ..ms
                    };
                    let mut rw = r0;
                    tune_pair_arcs(
                        &view,
                        self.cp,
                        &self.style,
                        &mut rw,
                        goal,
                        &msw,
                        self.corner,
                        self.arc_radius,
                    );
                    let sw0 = rw.skew();
                    tune_skew_with(
                        &view,
                        self.cp,
                        &self.style,
                        &mut rw,
                        self.skew_tolerance,
                        bias,
                        self.chamfer_fallback,
                    );
                    let (a, b) = rw.lengths();
                    let mean = (a + b + self.fixed_len.0 + self.fixed_len.1) / 2.0;
                    let total_skew = (a - b + bias).abs();
                    if rw.clean
                        && (rw.skew() - sw0).abs() >= 1.0
                        && total_skew < skew - self.skew_tolerance
                        && (mean - self.target_length).abs() <= ms.tolerance.max(total_skew / 2.0)
                    {
                        r = rw;
                        full = None;
                    }
                }
            }
            if (r.skew() - skew0).abs() < 1.0 {
                if let Some(f) = full.take().filter(|f| f.clean) {
                    r = f;
                }
            }
        }
        if !r.clean {
            self.last = Some(r);
            return None;
        }
        Some(self.finish(r))
    }

    /// The members of the last preview cut square at centreline corner `corner` (an index into
    /// [`PairPreview::corners`]) and the shove that goes with them: every leg before the corner
    /// as previewed, with its arcs; both members end side by side on the line across the leg
    /// that runs into the corner (at the start of the corner's arcs when it is rounded). The
    /// last corner is the whole route.
    fn prefix(&self, corner: usize) -> Result<(PairRoute, ShoveResult), PairError> {
        let r = self.last.as_ref().ok_or(PairError::NoRoute)?;
        if !r.clean {
            return Err(PairError::NoRoute);
        }
        let centre = r.corners();
        if corner >= centre.len() {
            return Err(PairError::NoSuchCorner);
        }
        if corner + 1 == centre.len() {
            return Ok((r.clone(), self.shoved.clone()));
        }
        if corner == 0 {
            // nothing coupled lies before the first corner
            return Err(PairError::NoRoute);
        }
        let st = self.style;
        let cut = r.cut_at(&st, corner).ok_or(PairError::PrefixBlocked)?;
        let c = &cut.centre;
        let moved = !(self.shoved.removed.is_empty() && self.shoved.added.is_empty());
        let shoved = if moved && c.len() >= 2 {
            let friendly = [st.net_n];
            shove_head(
                self.world(),
                self.cp,
                &Head {
                    path: c,
                    width: st.fat_width(),
                    net: st.net_p,
                    layer: st.layer,
                    via: None,
                    exclude: &[],
                    anchored_end: false,
                    free_ends: false,
                    friendly: &friendly,
                    discs: &[],
                },
                self.shove,
            )
            .map_err(|_| PairError::PrefixBlocked)?
        } else {
            ShoveResult::default()
        };
        let view = shoved_view(self.world(), &shoved);
        if !members_clean(&view, self.cp, &st, &cut.p, &cut.n) {
            return Err(PairError::PrefixBlocked);
        }
        Ok((cut, shoved))
    }

    /// Where the members end when the pair is cut at `corner` ([`PairRouter::commit_to`]):
    /// (positive, negative) – a new session can start from these two points.
    pub fn ends_at(&mut self, corner: usize) -> Result<(Pt, Pt), PairError> {
        self.settle();
        if self.start.is_none() {
            return Err(PairError::NotRouting);
        }
        let (r, _) = self.prefix(corner)?;
        Ok((*r.p.last().unwrap(), *r.n.last().unwrap()))
    }

    /// Finish routing with the pair cut at centreline corner `corner` (an index into
    /// [`PairPreview::corners`] of the last update): exactly the previewed copper up to that
    /// corner is committed – the legs fixed by layer changes, then both members up to the line
    /// across the leg that runs into the corner; the leg behind it (the look-ahead segment) is
    /// not placed. The members are the previewed ones cut, never a new route to that point.
    /// Never tunes length or skew ([`PairRouter::commit`] does).
    ///
    /// Shoved copper: when the previewed pair moved other copper, the shove is computed again
    /// for the shorter centreline. [`PairError::PrefixBlocked`] when that fails or the cut
    /// members are not clean – the session goes on as it was.
    pub fn commit_to(&mut self, corner: usize) -> Result<crate::router::Transaction, PairError> {
        self.settle();
        if self.start.is_none() {
            return Err(PairError::NotRouting);
        }
        let (r, shoved) = self.prefix(corner)?;
        self.shoved = shoved;
        Ok(self.finish(r))
    }

    /// The transaction of route `r` as the last leg (fixed legs, via pairs, shoved copper);
    /// ends the session.
    fn finish(&mut self, r: PairRoute) -> crate::router::Transaction {
        let shoved = std::mem::take(&mut self.shoved);
        let mut removed = std::mem::take(&mut self.done_removed);
        let mut done_added = std::mem::take(&mut self.done_added);
        for id in shoved.removed {
            if done_added.remove(&id).is_none() {
                removed.insert(id);
            }
        }
        let mut added: Vec<Item> = done_added
            .into_values()
            .map(|it| Item { id: 0, ..it })
            .collect();
        added.extend(self.member_items(&r));
        added.extend(shoved.added);
        let mut arcs = std::mem::take(&mut self.fixed_arcs);
        arcs.extend(r.new_arcs(&self.style));
        self.cancel();
        let tx = crate::router::Transaction {
            added,
            removed: removed.into_iter().collect(),
            arcs,
            ..Default::default()
        };
        if self.reround_arcs {
            crate::reround::reround_arcs(&tx, self.base, self.cp)
        } else {
            tx
        }
    }

    pub fn cancel(&mut self) {
        self.start = None;
        self.last = None;
        self.work = None;
        self.shoved = ShoveResult::default();
        self.fallback = None;
        self.fixed.clear();
        self.fixed_arcs.clear();
        self.fixed_len = (0.0, 0.0);
        self.done_removed.clear();
        self.done_added.clear();
        self.done_routed.clear();
        self.last_cursor = None;
        // keeps the raster of the board passed to `new` (sessions after each other)
        self.reset_search_cache();
    }
}

/// One member (`path` with its `arcs`) of a pair built from `centre` (simplified, the member
/// offset `d` to one side), cut square at centre corner `k` (0 < k < last): the legs before the
/// corner stay as they are and the member ends on the line through the corner across the leg
/// that runs into it – before the mitre point on the outside of the turn, past it on the
/// inside – or, at a rounded corner, at the start of the member's arc. `None` when the member
/// has no leg beside that centre leg (dropped by the offset: the inside of a short leg, a
/// lead-in used up by the gateway arc).
fn cut_member(
    path: &[Pt],
    arcs: &[ArcCorner],
    centre: &[Pt],
    k: usize,
    d: f64,
) -> Option<(Vec<Pt>, Vec<ArcCorner>)> {
    let n = centre.len();
    if k == 0 || k + 1 >= n || path.len() < 2 {
        return None;
    }
    // 1 nm: rounded tangent points and diagonal offsets sit a few units off the exact offset
    const SIDE_TOL: f64 = 100.0;
    let (c0, c1) = (centre[k - 1], centre[k]);
    let cl = c0.dist(c1);
    if cl < 1.0 {
        return None;
    }
    let u = ((c1.x - c0.x) as f64 / cl, (c1.y - c0.y) as f64 / cl);
    let along = |q: Pt| (q.x - c0.x) as f64 * u.0 + (q.y - c0.y) as f64 * u.1;
    let beside = |q: Pt| ((q.y - c0.y) as f64 * u.0 - (q.x - c0.x) as f64 * u.1).abs();
    // a rounded corner: the member's arc of this corner starts on the leg's line (the leg
    // itself may have no straight part left between two arcs)
    let arc_cut = arcs
        .iter()
        .filter(|x| {
            (beside(x.start) - d).abs() <= SIDE_TOL
                && along(x.start) > -SIDE_TOL
                && along(x.start) < cl + SIDE_TOL
                && along(x.end) > along(x.start)
        })
        .filter_map(|x| path.iter().rposition(|q| *q == x.start))
        .max();
    let mut out: Vec<Pt>;
    if let Some(i) = arc_cut {
        out = path[..=i].to_vec();
    } else {
        // the member's leg of this centre leg: runs along it, `d` beside it, over the same
        // stretch (a route does not pass the same stretch twice in the same direction; the
        // stub's own segments in front of the coupled part may – the last match is the
        // coupled one)
        let idx = (1..path.len()).rev().find(|&i| {
            let (a, b) = (path[i - 1], path[i]);
            let ml = a.dist(b);
            if ml < 1.0 {
                return false;
            }
            let m = ((b.x - a.x) as f64 / ml, (b.y - a.y) as f64 / ml);
            (u.0 * m.1 - u.1 * m.0).abs() <= 1e-3
                && u.0 * m.0 + u.1 * m.1 > 0.0
                && (beside(a) - d).abs() <= SIDE_TOL
                && (beside(b) - d).abs() <= SIDE_TOL
                && along(b) > 0.0
                && along(a) < cl
        })?;
        let (a, b) = (path[idx - 1], path[idx]);
        out = path[..idx].to_vec();
        // foot of the corner on the member's leg line (exactly on it for octilinear legs)
        let t = cl - along(b);
        let v = b - a;
        let f = if v.x == 0 || v.y == 0 || v.x.abs() == v.y.abs() {
            let (sx, sy) = (v.x.signum(), v.y.signum());
            let step = ((sx * sx + sy * sy) as f64).sqrt();
            let q = (t / step).round() as Coord;
            Pt::new(b.x + sx * q, b.y + sy * q)
        } else {
            let ml = a.dist(b);
            Pt::new(
                b.x + ((b.x - a.x) as f64 / ml * t).round() as Coord,
                b.y + ((b.y - a.y) as f64 / ml * t).round() as Coord,
            )
        };
        if along(f) - along(a) < 1.0 {
            return None;
        }
        out.push(f);
    }
    out.dedup();
    let mut kept = arcs.to_vec();
    crate::pairarc::retain_arcs(&out, &mut kept);
    Some((out, kept))
}

/// Via pair positions beyond the end of the coupled part: spaced `max(pitch, diameter +
/// clearance)` across the direction of the last centre segment, advanced so each member
/// reaches its via at 45°. The positive via is on the positive member's side.
pub fn via_pair_positions(
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    r: &PairRoute,
    via: PairVia,
) -> (Pt, Pt) {
    let k = r.centre.len();
    let (a, e) = (r.centre[k - 2], r.centre[k - 1]);
    let l = a.dist(e).max(1.0);
    let (ux, uy) = ((e.x - a.x) as f64 / l, (e.y - a.y) as f64 / l);
    let (nx, ny) = (-uy, ux);
    let mkv = |net| Item {
        id: 0,
        net,
        shape: Shape::Via {
            p: e,
            diameter: via.diameter,
            layers: via.layers,
        },
        locked: false,
    };
    let cl = cp.clearance(&mkv(st.net_p), &mkv(st.net_n));
    // centre distance of the members (`member_offset`), or the via spacing; both with the
    // members' margin (file-grid snap, see `MEMBER_MARGIN`)
    let pitch = 2.0 * st.member_offset();
    let s = pitch.max((via.diameter + cl) as f64 + 2.0 * MEMBER_MARGIN);
    let fwd = (s - pitch) / 2.0;
    let pe = *r.p.last().unwrap();
    let side = if ((pe.x - e.x) as f64) * nx + ((pe.y - e.y) as f64) * ny >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let at = |sgn: f64| {
        Pt::new(
            (e.x as f64 + ux * fwd + sgn * nx * s / 2.0).round() as Coord,
            (e.y as f64 + uy * fwd + sgn * ny * s / 2.0).round() as Coord,
        )
    };
    (at(side), at(-side))
}

/// Result of one [`PairTuneSession::update`]: both members as tuned (whole chains), their
/// lengths, the tuner status for the pair's mean length, and the edit.
#[derive(Clone, Debug, PartialEq)]
pub struct PairTune {
    pub p: Vec<Pt>,
    pub n: Vec<Pt>,
    pub lengths: (f64, f64),
    pub status: TuneStatus,
    pub bumps: usize,
    /// Both member chains (to remove).
    pub removed: Vec<ItemId>,
    /// New segments of both members (ids 0).
    pub added: Vec<Item>,
    /// Arc corners of the new members (`MeanderSettings::arcs`; their chords are in `added`).
    pub arcs: Vec<crate::router::NewArc>,
    /// Chains of other nets moved out of the meanders' way ([`PairTuneSession::shove`]);
    /// their base items are in `removed`, their new geometry in `added`.
    pub shoved_chains: usize,
    /// Shove diagnostics of the shove used (zero without a shove), for the status bar.
    pub shove: crate::shove::ShoveStats,
    /// Shoves tried in this update (see [`crate::tune::ChainTune::shove_attempts`]).
    pub shove_attempts: usize,
}

/// Why a pair tuning session could not start / update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairTuneError {
    NotMovable(ItemId),
    /// No movable track of the partner net within two pitches of the grab point.
    NoPartner(ItemId),
    NotTuning,
}

/// Interactive length tuning of an existing differential pair (editor tool): `start` on a
/// member at the grab point (the partner is found next to it), `update(cursor)` puts pair
/// meanders into the coupled stretch between the grab point and the cursor (the whole coupled
/// part while that stretch is shorter than four meander spacings): the centreline of that
/// stretch is tuned as the fat track, both members are re-offset from it and spliced back, so
/// both grow by the same length (skew unchanged). `target` is the mean member length.
/// The rest of both chains is an obstacle to the meanders. Every update starts from the
/// original pair; `commit` gives one transaction.
/// Key of memoised skew meanders (`PairTuneSession::skews`): stretch, shorter member is `a`,
/// shove stage, free vias, stage (stretch / whole member), member, partner, goal (bits),
/// settings (`Debug`).
/// Run 78: no stretch key – what the meanders depend on is in the key itself: the
/// whole-member stage's obstacles are the board without both chains plus the partner; the
/// window stage's add the copper the window's placement added (`AddedKey`: net, shape and
/// lock of each item in order – `Overlay::add` renumbers them, so their ids do not matter).
/// Later placements of a stretch (walkaround attempts, shove stages) that end with the same
/// members and the same added copper replay the result.
type SkewKey = (
    AddedKey,
    bool,
    bool,
    bool,
    bool,
    Vec<Pt>,
    Vec<Pt>,
    u64,
    String,
);

/// Copper a placement added, as the skew stage's obstacles see it (`SkewKey`).
type AddedKey = Vec<(NetId, Shape, bool)>;

/// Most results `PairTuneSession::skews` keeps before it starts over.
const SKEWS_MAX: usize = 1024;

pub struct PairTuneSession<'w> {
    world: &'w World,
    cp: &'w dyn ClearanceProvider,
    pub style: PairStyle,
    pub settings: MeanderSettings,
    pub target: f64,
    /// After the length tuning, equalise the members to this skew with small meanders on the
    /// shorter member inside the tuned stretch (0 = off, the default: skew unchanged).
    pub skew_tolerance: f64,
    /// Length the pair may give up below the target for a clearly smaller intra-pair skew
    /// (run 72, owner policy switch – DESIGN §3.75): 0 (default) keeps "length first" (a
    /// reached length always stays reached, run 54); e.g. 0.1 mm lets the wider-spacing skew
    /// retry (run 57) end that much short when length missing + skew drops clearly.
    pub skew_trade: f64,
    /// (member chain, partner chain oriented like the member)
    chains: Option<(crate::shove::Chain, crate::shove::Chain)>,
    /// Original chords of the imported arcs both member chains span (run 32, as
    /// [`crate::tune::TuneSession`]: [`crate::shove::tune_chain_of`]) with the length each
    /// arc piece adds over its chord.
    chords: BTreeMap<crate::reround::ChordKey, f64>,
    /// Conflicts the original members already had (run 32: once per session, was once per
    /// placement): other copper they touched, whether P and N touched each other, and the
    /// original member segments (chord key, width) – unchanged copies need no new check.
    pre: PairPre,
    grab: f64,
    last: Option<PairTune>,
    /// Meanders may push the other nets' tracks and free vias (as
    /// [`crate::tune::TuneSession::shove`], incl. its retries): tried when the walkaround
    /// placement falls short; `None` (default): walkaround only.
    pub shove: Option<crate::shove::ShoveSettings>,
    /// Stroke coherence, as [`crate::tune::TuneSession::anchor_bumps`] (default on).
    pub anchor_bumps: bool,
    /// Effort cap of one update (run 32), as [`crate::tune::TuneSession::effort_budget`]: no
    /// fresh placement once the update's placements count this much effort; the update returns
    /// the best result so far and is *pending* until further updates at the same cursor (or
    /// [`Self::settle`], or [`Self::commit`]) finish it – settled, exactly the unbudgeted
    /// result. `None`: no cap.
    pub effort_budget: Option<u64>,
    memo: crate::tune::WindowMemo<PairTune, PairTuneConfig>,
    /// Shove-stage attempts of the stretches (run 33, DESIGN §3.46): each placement + shove of
    /// a stretch is memoised on its own so the effort cap can stop *between* attempts of one
    /// stretch – the stretch is placed over several updates, settled exactly as unbudgeted.
    attempts: crate::tune::AttemptMemo<Option<PairTune>>,
    /// Run 73: skew meanders of the stretches' skew stage by (stretch, shove stage, free vias,
    /// stage, member, partner, goal, settings). Pure in these and the session configuration
    /// (cleared with [`Self::attempts`]): a stretch the effort cap stopped replays them on the
    /// next update instead of meandering again (the skew stage was ≈ 80 % of the pair tune
    /// time on the longest-settling sessions; about half its member tunes were such repeats).
    skews: std::cell::RefCell<std::collections::HashMap<SkewKey, crate::tune::TuneResult>>,
    /// Cursor of the last update and whether that update stopped at the effort cap.
    cursor: Option<Pt>,
    pending: bool,
    /// Run 56: the skew-only fallback ([`Self::skew_only`]) by target (bits), computed once.
    skew_memo: Option<(u64, Option<PairTune>)>,
    /// A cache handed over by [`Self::with_cache`], adopted by [`Self::start`] when it fits.
    carried: Option<PairTuneCache>,
    rules_tag: u64,
}

/// The placements of a [`PairTuneSession`], detached for the next frame's fresh session (run
/// 81, as [`crate::tune::TuneCache`]): valid for the same world content, rules tag, member
/// chains and settings; [`PairTuneSession::start`] drops it otherwise. Results are identical
/// with and without it.
#[derive(Default)]
pub struct PairTuneCache {
    #[allow(clippy::type_complexity)]
    ctx: Option<(u64, u64, [(Vec<ItemId>, Vec<Pt>); 2], PairTuneConfig)>,
    memo: crate::tune::WindowMemo<PairTune, PairTuneConfig>,
    attempts: crate::tune::AttemptMemo<Option<PairTune>>,
    skews: std::collections::HashMap<SkewKey, crate::tune::TuneResult>,
    skew_memo: Option<(u64, Option<PairTune>)>,
}

impl PairTuneCache {
    /// Placements held (windows, attempts, skew meanders) – a diagnostic.
    pub fn len(&self) -> (usize, usize, usize) {
        (self.memo.len(), self.attempts.len(), self.skews.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == (0, 0, 0) && self.skew_memo.is_none()
    }
}

/// See [`PairTuneSession::pre`].
#[derive(Debug, Default)]
struct PairPre {
    others: BTreeSet<ItemId>,
    /// Every item of both member nets (run 88): fixed for the tuning shoves – a victim pushed
    /// on into the pair's own copper (the tuned chains or other copper of the two nets) would
    /// move member copper into the result.
    members: Vec<ItemId>,
    pn: bool,
    segs: BTreeSet<(crate::reround::ChordKey, Coord)>,
}

/// What a [`PairTuneSession`] placement depends on besides the pair and the stretch.
type PairTuneConfig = (
    PairStyle,
    MeanderSettings,
    u64,
    (u64, u64),
    Option<crate::shove::ShoveSettings>,
);

impl<'w> PairTuneSession<'w> {
    pub fn new(
        world: &'w World,
        cp: &'w dyn ClearanceProvider,
        style: PairStyle,
        settings: MeanderSettings,
        target: f64,
    ) -> Self {
        PairTuneSession {
            world,
            cp,
            style,
            settings,
            target,
            skew_tolerance: 0.0,
            skew_trade: 0.0,
            chains: None,
            chords: BTreeMap::new(),
            pre: PairPre::default(),
            grab: 0.0,
            last: None,
            shove: None,
            anchor_bumps: true,
            effort_budget: Some(crate::tune::TUNE_EFFORT_BUDGET),
            memo: Default::default(),
            attempts: Default::default(),
            skews: Default::default(),
            cursor: None,
            pending: false,
            skew_memo: None,
            carried: None,
            rules_tag: 0,
        }
    }

    /// Continue from the placements of an earlier session ([`Self::take_cache`]); see
    /// [`crate::tune::TuneSession::with_cache`]. Set the session's settings before `start`.
    pub fn with_cache(mut self, cache: PairTuneCache, rules_tag: u64) -> Self {
        self.carried = Some(cache);
        self.rules_tag = rules_tag;
        self
    }

    /// The session's placements for the next frame's session (the session keeps none).
    pub fn take_cache(&mut self) -> PairTuneCache {
        let ctx = self.chains.as_ref().map(|(a, b)| {
            (
                self.world.stamp(),
                self.rules_tag,
                [
                    (a.ids.clone(), a.path.clone()),
                    (b.ids.clone(), b.path.clone()),
                ],
                self.config(),
            )
        });
        PairTuneCache {
            ctx,
            memo: std::mem::take(&mut self.memo),
            attempts: std::mem::take(&mut self.attempts),
            skews: std::mem::take(self.skews.get_mut()),
            skew_memo: self.skew_memo.take(),
        }
    }

    /// Did the last update evaluate every placement it needed (as
    /// [`crate::tune::TuneSession::is_settled`])?
    pub fn is_settled(&self) -> bool {
        !self.pending
    }

    /// Finishes the last update without the effort cap (as
    /// [`crate::tune::TuneSession::settle`]).
    pub fn settle(&mut self) -> Result<&PairTune, PairTuneError> {
        let c = self.cursor.ok_or(PairTuneError::NotTuning)?;
        if !self.pending {
            return self.last.as_ref().ok_or(PairTuneError::NotTuning);
        }
        let b = self.effort_budget.take();
        let r = self.update(c).map(|_| ());
        self.effort_budget = b;
        r?;
        self.last.as_ref().ok_or(PairTuneError::NotTuning)
    }

    fn config(&self) -> PairTuneConfig {
        (
            self.style,
            self.settings,
            self.target.to_bits(),
            (self.skew_tolerance.to_bits(), self.skew_trade.to_bits()),
            self.shove,
        )
    }

    /// [`Self::tune_window_memo`] under the update's effort cap: `None` (not placed) when the
    /// placement is not cached and the update has spent the budget since `start`.
    fn tune_window_capped(
        &mut self,
        s0: f64,
        s1: f64,
        rev: bool,
        placement: crate::tune::Placement,
        allow_shove: bool,
        start: u64,
    ) -> Option<PairTune> {
        if let Some(b) = self.effort_budget {
            let key = crate::tune::window_key(s0, s1, rev, placement, allow_shove);
            if !self.memo.has(&self.config(), &key) && crate::tune::effort_since(start) >= b {
                return None;
            }
        }
        self.attempts
            .set_cap(self.effort_budget.map(|b| (start, b)));
        self.tune_window_memo(s0, s1, rev, placement, allow_shove)
    }

    /// Placements reused from earlier updates / placed afresh (as
    /// [`crate::tune::TuneSession::memo_stats`]).
    pub fn memo_stats(&self) -> (usize, usize) {
        (self.memo.hits, self.memo.misses)
    }

    /// [`Self::tune_window`] through the session's placement cache (DESIGN §3.28).
    fn tune_window_memo(
        &mut self,
        s0: f64,
        s1: f64,
        rev: bool,
        placement: crate::tune::Placement,
        allow_shove: bool,
    ) -> Option<PairTune> {
        let mut memo = std::mem::take(&mut self.memo);
        if !memo.same_cfg(&self.config()) {
            self.attempts.clear();
            self.skews.borrow_mut().clear();
        }
        memo.check(self.config());
        let t = memo.try_get_or(
            crate::tune::window_key(s0, s1, rev, placement, allow_shove),
            || self.tune_window(s0, s1, rev, placement, allow_shove),
        );
        self.memo = memo;
        t
    }

    pub fn start(&mut self, id: ItemId, grab: Pt) -> Result<(), PairTuneError> {
        // run 32: member chains continue over imported arcs (track – arc – track corners)
        let (a, mut chords) =
            crate::shove::tune_chain_of(self.world, id).ok_or(PairTuneError::NotMovable(id))?;
        let partner = if a.net == self.style.net_p {
            self.style.net_n
        } else if a.net == self.style.net_n {
            self.style.net_p
        } else {
            return Err(PairTuneError::NotMovable(id));
        };
        let reach = 2 * self.style.pitch();
        let g = BBox::of_points(grab, grab).inflate(reach);
        let mut best: Option<(f64, ItemId)> = None;
        for oid in self.world.query_bbox(&g) {
            let o = self.world.get(oid).unwrap();
            let Shape::Track {
                a: p, b: q, layer, ..
            } = o.shape
            else {
                continue;
            };
            if o.net != partner || layer != a.layer || o.locked {
                continue;
            }
            let d = crate::geom::dist_point_seg(grab, p, q);
            if d <= reach as f64 && best.is_none_or(|(bd, bid)| d < bd || (d == bd && oid < bid)) {
                best = Some((d, oid));
            }
        }
        let (_, pid) = best.ok_or(PairTuneError::NoPartner(id))?;
        let (mut b, chords_b) =
            crate::shove::tune_chain_of(self.world, pid).ok_or(PairTuneError::NoPartner(id))?;
        chords.extend(chords_b);
        if b.path[0].dist(a.path[0]) > b.path.last().unwrap().dist(a.path[0]) {
            b.path.reverse();
            b.ids.reverse();
        }
        self.grab = crate::geom::along_path(&a.path, grab);
        let mut pre = PairPre::default();
        let chain_ids: BTreeSet<ItemId> = a.ids.iter().chain(&b.ids).copied().collect();
        for id in &chain_ids {
            if let Some(it) = self.world.get(*id) {
                if let Shape::Track {
                    a: p, b: q, width, ..
                } = it.shape
                {
                    pre.segs.insert((crate::reround::chord_key(p, q), width));
                }
                for o in self.world.colliding(it, self.cp) {
                    if chain_ids.contains(&o) {
                        pre.pn |= self.world.get(o).is_some_and(|x| x.net != it.net);
                    } else {
                        pre.others.insert(o);
                    }
                }
            }
        }
        pre.members = self
            .world
            .iter()
            .filter(|it| it.net == a.net || it.net == b.net)
            .map(|it| it.id)
            .collect();
        self.pre = pre;
        self.memo.clear();
        self.attempts.clear();
        self.skews.borrow_mut().clear();
        self.skew_memo = None;
        if let Some(c) = self.carried.take() {
            let fits = c.ctx.as_ref().is_some_and(|(stamp, tag, members, cfg)| {
                *stamp == self.world.stamp()
                    && *tag == self.rules_tag
                    && members[0].0 == a.ids
                    && members[0].1 == a.path
                    && members[1].0 == b.ids
                    && members[1].1 == b.path
                    && *cfg == self.config()
            });
            if fits {
                (self.memo, self.attempts) = (c.memo, c.attempts);
                *self.skews.get_mut() = c.skews;
                self.skew_memo = c.skew_memo;
            }
        }
        self.chains = Some((a, b));
        self.chords = chords;
        self.last = None;
        self.cursor = None;
        self.pending = false;
        Ok(())
    }

    pub fn is_tuning(&self) -> bool {
        self.chains.is_some()
    }

    /// Member lengths (grabbed member, partner) before tuning, original arc chords counted as
    /// their arcs.
    pub fn base_lengths(&self) -> Option<(f64, f64)> {
        self.chains.as_ref().map(|(a, b)| {
            (
                path_length(&a.path) + crate::tune::chord_excess(&a.path, &self.chords),
                path_length(&b.path) + crate::tune::chord_excess(&b.path, &self.chords),
            )
        })
    }

    pub fn update(&mut self, cursor: Pt) -> Result<&PairTune, PairTuneError> {
        let (a, _) = self.chains.as_ref().ok_or(PairTuneError::NotTuning)?;
        let ms = self.settings;
        let ta = path_length(&a.path);
        let tb = path_length(&self.chains.as_ref().unwrap().1.path);
        let spacing = ms.spacing as f64;
        let c = crate::geom::along_path(&a.path, cursor);
        let (s0, s1) = (self.grab.min(c), self.grab.max(c));
        // stroke coherence as `TuneSession::anchor_bumps`: bumps packed from the grab point
        // (the centreline reversed when the cursor lies before it); before the stretch can
        // hold the bumps, packed from the grab point to the pair's end on the cursor's side,
        // then the whole pair spread (`crate::tune::window_candidates`)
        let rev = c < self.grab;
        let (ea, eb) = {
            let (a, b) = self.chains.as_ref().unwrap();
            (
                crate::tune::chord_excess(&a.path, &self.chords),
                crate::tune::chord_excess(&b.path, &self.chords),
            )
        };
        let open = if self.anchor_bumps {
            (4.0 * spacing).max(crate::tune::region_needed(
                &ms,
                self.target - (ta + ea + tb + eb) / 2.0,
            ))
        } else {
            4.0 * spacing
        };
        let windows =
            crate::tune::window_candidates(s0, s1, self.grab, ta, rev, open, self.anchor_bumps);
        let scan = if self.anchor_bumps {
            crate::tune::scan_windows(s0, s1, self.grab, ta, rev, open, spacing)
        } else {
            Vec::new()
        };
        // walkaround on every stretch first, then with the shove stage (as `TuneSession`)
        let mut best: Option<(f64, PairTune)> = None;
        let skew = |t: &PairTune| (t.lengths.0 - t.lengths.1).abs();
        let skew_tol = self.skew_tolerance;
        let has_shove = self.shove.is_some();
        let skew_left = |t: &PairTune| has_shove && skew_tol > 0.0 && skew(t) > skew_tol;
        let start = crate::tune::effort_mark();
        // run 59: the stretch of `best` (for the skew-room retry below)
        let mut best_win = None;
        self.cursor = Some(cursor);
        self.pending = false;
        // the scanned stretches count only when they reach the target (as `TuneSession`)
        for &(w0, w1, rev, placement) in &scan {
            let Some(t) = self.tune_window_capped(w0, w1, rev, placement, false, start) else {
                self.pending = true;
                break;
            };
            if t.status == TuneStatus::Reached {
                // run 55: skew kept and shove on – the shoving stretches may equalise it
                // (run 59: skew kept without shove too – the skew-room retry below)
                if !skew_left(&t) && !(skew_tol > 0.0 && t.bumps > 0 && skew(&t) > skew_tol) {
                    self.last = Some(t);
                    return Ok(self.last.as_ref().unwrap());
                }
                // (the first such stretch: the later scans are the walkaround's alternatives,
                // not taken without a shove either)
                best = Some((0.0, t));
                best_win = Some((w0, w1, rev, placement, false));
                break;
            }
        }
        let runs: Vec<_> = windows
            .iter()
            .map(|w| (*w, false))
            .chain(
                windows
                    .iter()
                    .map(|w| (*w, true))
                    .filter(|_| self.shove.is_some()),
            )
            .collect();
        for ((w0, w1, rev, placement), allow_shove) in runs {
            if self.pending {
                break;
            }
            let Some(t) = self.tune_window_capped(w0, w1, rev, placement, allow_shove, start)
            else {
                self.pending = true;
                break;
            };
            let miss = match t.status {
                TuneStatus::Short { missing } => missing,
                _ => 0.0,
            };
            // a stretch that places nothing (uncoupled, too short) never beats a later one
            let miss = if t.bumps == 0 && miss > ms.tolerance {
                f64::INFINITY
            } else {
                miss
            };
            // run 55: between reached results, one with clearly less skew wins
            // (only a shoving one: without moving anything the walkaround's result stands)
            let less_skew = |o: &PairTune| {
                t.shoved_chains > 0 && skew(&t) < skew(o) - self.skew_tolerance / 2.0
            };
            if best.as_ref().is_none_or(|(m, o)| {
                miss < *m - ms.tolerance
                    || (miss <= ms.tolerance && *m <= ms.tolerance && less_skew(o))
            }) {
                best = Some((miss, t));
                best_win = Some((w0, w1, rev, placement, allow_shove));
            }
            // reached: done, unless the skew is left and the shoving stretches are still to
            // come (they shove for the skew too, `tune_window`)
            if best
                .as_ref()
                .is_some_and(|(m, o)| *m <= ms.tolerance && !skew_left(o))
            {
                break;
            }
            if best.as_ref().is_some_and(|(m, _)| *m <= ms.tolerance) && allow_shove {
                break;
            }
        }
        // run 59: pair bumps placed and the skew left – the same stretch inset by half a spacing
        // at both ends leaves the skew meanders room at the stretch ends (short pairs: the
        // bumps filled the whole stretch); taken when it leaves clearly less skew, the
        // length + skew mismatch drops and a reached length stays reached
        if !self.pending && skew_tol > 0.0 {
            if let (Some((m, o)), Some((w0, w1, rev, placement, allow_shove))) = (&best, best_win) {
                if o.bumps > 0 && skew(o) > skew_tol && w1 - w0 > 2.0 * spacing {
                    let inset = spacing / 2.0;
                    match self.tune_window_capped(
                        w0 + inset,
                        w1 - inset,
                        rev,
                        placement,
                        allow_shove,
                        start,
                    ) {
                        None => self.pending = true,
                        Some(t) => {
                            let miss = match t.status {
                                TuneStatus::Short { missing } => missing,
                                _ => 0.0,
                            };
                            if t.bumps > 0
                                && skew(&t) < skew(o) - skew_tol / 2.0
                                && miss + skew(&t) < *m + skew(o)
                                && (*m > ms.tolerance || miss <= ms.tolerance)
                            {
                                best = Some((miss, t));
                            }
                        }
                    }
                }
            }
        }
        // run 56: no stretch placed a pair bump (a short pair, or no room) and the members are
        // skewed: equalise the skew alone with meanders over the whole shorter member (the
        // length stays short, closer by half the skew)
        // Run 59: also when pair bumps were placed but the pair stays short and skewed – then the
        // skew-only result is taken only when it equalises the skew and gives up no more length
        // than the skew it removes (a pair far from its target gains more from equal members
        // than from part of the length; one nearly there keeps its bumps)
        let short_skewed = best
            .as_ref()
            .filter(|(m, t)| t.bumps > 0 && *m > ms.tolerance && skew(t) > skew_tol)
            .map(|(m, t)| *m + skew(t));
        if !self.pending
            && skew_tol > 0.0
            && (short_skewed.is_some() || best.as_ref().is_none_or(|(_, t)| t.bumps == 0))
        {
            let key = self.target.to_bits();
            if self.skew_memo.as_ref().is_none_or(|(k, _)| *k != key) {
                let mut r = self.skew_only(None);
                // with shove: pushing the neighbours wins when it really moves one and leaves
                // clearly less skew
                // (run 57: vias fixed first, then free vias pushed as well – as the pair bumps)
                if let Some(ss) = self.shove {
                    let left = |t: &Option<PairTune>| t.as_ref().map_or(f64::INFINITY, skew);
                    for vias in [false, true] {
                        if left(&r) <= skew_tol {
                            break;
                        }
                        let rs = self.skew_only(Some((ss, vias)));
                        if rs.as_ref().is_some_and(|t| t.shoved_chains > 0)
                            && left(&rs) < left(&r) - skew_tol / 2.0
                        {
                            r = rs;
                        }
                    }
                }
                self.skew_memo = Some((key, r));
            }
            if let Some((_, Some(t))) = &self.skew_memo {
                let miss_of = |t: &PairTune| match t.status {
                    TuneStatus::Short { missing } => missing,
                    _ => 0.0,
                };
                if short_skewed.is_none_or(|cap| skew(t) <= skew_tol && miss_of(t) <= cap) {
                    best = Some((0.0, t.clone()));
                }
            }
        }
        // pending without a result of its own: the previous result stays on screen, or – on
        // the first update – the untuned pair (nothing changed yet)
        if best.is_some() || !self.pending {
            self.last = best.map(|(_, t)| t);
        } else if self.last.is_none() {
            let (a, b) = self.chains.as_ref().expect("tuning");
            let miss = self.target - (ta + ea + tb + eb) / 2.0;
            self.last = Some(PairTune {
                p: a.path.clone(),
                n: b.path.clone(),
                lengths: (ta + ea, tb + eb),
                status: if miss.abs() <= ms.tolerance {
                    TuneStatus::Reached
                } else if miss > 0.0 {
                    TuneStatus::Short { missing: miss }
                } else {
                    TuneStatus::Long { excess: -miss }
                },
                bumps: 0,
                removed: Vec::new(),
                added: Vec::new(),
                arcs: Vec::new(),
                shoved_chains: 0,
                shove: Default::default(),
                shove_attempts: 0,
            });
        }
        Ok(self.last.as_ref().unwrap())
    }

    /// Run 56: skew meanders over the whole shorter member when no pair bump fits (walkaround
    /// only, the partner's member as copper to keep the gap to). The member is aimed at the
    /// pair's target as the run 54 whole-member skew: `2·target − partner`, clamped to
    /// `[own, own + skew]`, lengths as exported (spanned imported arcs as arcs; their chord runs
    /// left in place are given back as arcs on commit). `None`: no skew to take, no room, or the
    /// result not clean.
    /// `shove`: the shove settings and whether free vias are pushed too (placed against
    /// `FixedOnly { vias }`).
    fn skew_only(&self, shove: Option<(crate::shove::ShoveSettings, bool)>) -> Option<PairTune> {
        let (a, b) = self.chains.as_ref()?;
        if self.skew_tolerance <= 0.0 {
            return None;
        }
        // lengths as exported: original arc chords left in a member count as their arcs; their
        // segments keep the widened chord width (`crate::tune::chain_seg`)
        let chords = &self.chords;
        let ex = |p: &[Pt]| crate::tune::chord_excess(p, chords);
        let seg = |ch: &crate::shove::Chain, p: Pt, q: Pt| crate::tune::chain_seg(ch, chords, p, q);
        let st = self.style;
        let ms = self.settings;
        let (la, lb) = (
            path_length(&a.path) + ex(&a.path),
            path_length(&b.path) + ex(&b.path),
        );
        if (la - lb).abs() <= self.skew_tolerance {
            return None;
        }
        let a_short = la < lb;
        let (own, other) = if a_short { (a, b) } else { (b, a) };
        let mut ov = Overlay::new(self.world);
        for id in a.ids.iter().chain(&b.ids) {
            ov.remove(*id);
        }
        for w in other.path.windows(2) {
            ov.add(seg(other, w[0], w[1]));
        }
        let spacing = st.width + st.gap.max(st.width);
        let sm = MeanderSettings {
            arcs: false,
            style: MeanderStyle::Accordion,
            min_amplitude: spacing / 2,
            max_amplitude: 3 * spacing / 2,
            spacing,
            chamfer: spacing / 4,
            tolerance: self.skew_tolerance.min(ms.tolerance),
            left_first: true,
            chamfer_fallback: ms.chamfer_fallback,
        };
        let own_path_len = path_length(&own.path);
        let own_len = own_path_len + ex(&own.path);
        let skew = (la - lb).abs();
        let other_len = path_length(&other.path) + ex(&other.path);
        let want = (2.0 * self.target - other_len).clamp(own_len, own_len + skew);
        if want - own_len <= self.skew_tolerance {
            return None;
        }
        let _p = crate::prof::scope("pair.skew_only");
        crate::tune::effort_add(own.path.len() as u64);
        // with shove: placed against fixed copper only (free vias stay obstacles), then the
        // changed part of the member pushes the other nets' tracks (the partner friendly)
        let fixed = crate::tune::FixedOnly {
            inner: &ov,
            vias: shove.is_some_and(|(_, v)| v),
        };
        let obs: &dyn Obstacles = if shove.is_some() { &fixed } else { &ov };
        // (the tuner measures the chord path: the same increment over it)
        let want_path = own_path_len + (want - own_len);
        let run = |m: &MeanderSettings| {
            tune_path_skew(
                obs, self.cp, &own.path, own.width, own.net, own.layer, want_path, m, true,
            )
        };
        // (run 62: taller skew bumps when the small ones leave skew)
        let rs = taller_skew(run(&sm), &sm, want_path, run);
        if rs.bumps == 0 {
            return None;
        }
        let sr = match shove {
            Some((ss, _)) => {
                let fr = [other.net];
                let head = crate::shove::Head {
                    path: crate::shove::changed_span(&rs.path, &own.path, 2.0),
                    width: own.width,
                    net: own.net,
                    layer: own.layer,
                    via: None,
                    exclude: &[],
                    anchored_end: true,
                    free_ends: false,
                    friendly: &fr,
                    discs: &[],
                };
                crate::tune::effort_add_as(
                    crate::tune::EffortKind::Shove,
                    crate::tune::SHOVE_SEGMENT_EFFORT * head.path.len() as u64,
                );
                // run 88: both member chains stay put (see the pair-bump shove)
                let members = &self.pre.members;
                let sr = crate::tune::charged_shove(|| {
                    crate::shove::shove_heads_fixing(self.world, self.cp, &[head], ss, members)
                })
                .ok()?;
                for id in &sr.removed {
                    ov.remove(*id);
                }
                for it in &sr.added {
                    ov.add(it.clone());
                }
                Some(sr)
            }
            None => None,
        };
        // clean against everything (conflicts the original members had are excused, as in
        // `tune_window`: other copper they touched, member-to-member near the ends); shoved
        // copper is checked from its own side too
        let ends = [
            a.path[0],
            *a.path.last().unwrap(),
            b.path[0],
            *b.path.last().unwrap(),
        ];
        let pitch = st.pitch() as f64;
        let segs: Vec<Item> = rs.path.windows(2).map(|w| seg(own, w[0], w[1])).collect();
        let checked: Vec<Item> = segs
            .iter()
            .chain(sr.iter().flat_map(|r| r.added.iter()))
            .cloned()
            .collect();
        for it in &segs {
            ov.add(it.clone());
        }
        let clean = checked.iter().all(|it| {
            // (run 65: every collision excused = no unexcused one, without the id list)
            ov.clear_kept(it, self.cp, &|x| {
                !(self.pre.others.contains(&x.id)
                    || x.net == it.net
                    || (self.pre.pn
                        && x.net != it.net
                        && (x.net == other.net || x.net == own.net)
                        && ends.iter().any(|e| {
                            x.core_dist_point(*e) <= 2.0 * pitch
                                && it.core_dist_point(*e) <= 2.0 * pitch
                        })))
            })
        });
        if !clean {
            return None;
        }
        let (na, nb) = if a_short {
            (rs.path.clone(), b.path.clone())
        } else {
            (a.path.clone(), rs.path.clone())
        };
        let lengths = (path_length(&na) + ex(&na), path_length(&nb) + ex(&nb));
        let mean = (lengths.0 + lengths.1) / 2.0;
        let status = if (mean - self.target).abs() <= ms.tolerance {
            TuneStatus::Reached
        } else if mean < self.target {
            TuneStatus::Short {
                missing: self.target - mean,
            }
        } else {
            TuneStatus::Long {
                excess: mean - self.target,
            }
        };
        let added: Vec<Item> = na
            .windows(2)
            .map(|w| seg(a, w[0], w[1]))
            .chain(nb.windows(2).map(|w| seg(b, w[0], w[1])))
            .collect();
        let mut added = added;
        let mut removed: Vec<ItemId> = a.ids.iter().chain(&b.ids).copied().collect();
        let shoved_chains = sr.as_ref().map_or(0, |r| r.moved_chains);
        let stats = sr.as_ref().map(|r| r.stats()).unwrap_or_default();
        if let Some(sr) = sr {
            removed.extend_from_slice(&sr.removed);
            added.extend(sr.added);
        }
        removed.sort_unstable();
        removed.dedup();
        Some(PairTune {
            p: na,
            n: nb,
            lengths,
            status,
            bumps: rs.bumps,
            removed,
            added,
            arcs: Vec::new(),
            shoved_chains,
            shove: stats,
            shove_attempts: shove.is_some() as usize,
        })
    }

    /// One placement on the member stretch `s0..s1` (see `crate::tune::TuneSession`).
    /// The skew meanders of `key` from [`Self::skews`], or made by `f` and kept.
    fn skew_memo_or(
        &self,
        key: SkewKey,
        f: impl FnOnce() -> crate::tune::TuneResult,
    ) -> crate::tune::TuneResult {
        if let Some(r) = self.skews.borrow().get(&key) {
            crate::tune::effort_add_as(crate::tune::EffortKind::SkewReplay, key.5.len() as u64);
            return r.clone();
        }
        let r = f();
        let mut m = self.skews.borrow_mut();
        if m.len() >= SKEWS_MAX {
            m.clear();
        }
        m.insert(key, r.clone());
        r
    }

    fn tune_window(
        &self,
        mut s0: f64,
        mut s1: f64,
        rev: bool,
        placement: crate::tune::Placement,
        allow_shove: bool,
    ) -> Option<PairTune> {
        use crate::geom::{along_path, sub_path};
        let wkey = crate::tune::window_key(s0, s1, rev, placement, allow_shove);
        let wkey_walk = crate::tune::window_key(s0, s1, rev, placement, false);
        let _p0 = crate::prof::scope("pair.window");
        let (a, b) = self.chains.as_ref().expect("tuning");
        let st = self.style;
        let ms = self.settings;
        let (pa, pb) = (&a.path, &b.path);
        let (ta, tb) = (path_length(pa), path_length(pb));
        // lengths as exported: original arc chords left in a member count as their arcs
        let chords = &self.chords;
        let ex = |p: &[Pt]| crate::tune::chord_excess(p, chords);
        let seg = |ch: &crate::shove::Chain, p: Pt, q: Pt| crate::tune::chain_seg(ch, chords, p, q);
        let (ea, eb) = (ex(pa), ex(pb));
        let pitch = st.pitch() as f64;
        let spacing = ms.spacing as f64;
        let point_at = |path: &[Pt], s: f64| *sub_path(path, s, s).first().unwrap_or(&path[0]);
        // coupled at `s` on the member: the partner runs at pitch (±10 %) there
        let coupled = |s: f64| {
            let q = point_at(pa, s);
            let d = pb
                .windows(2)
                .map(|w| crate::geom::dist_point_seg(q, w[0], w[1]))
                .fold(f64::MAX, f64::min);
            (d - pitch).abs() <= 0.1 * pitch
        };
        // run 59: a few-µm stub at a member end (pad entry) is not part of the coupled run –
        // start past it (else the true-coupled-run check below shrank both ends by half a
        // spacing: a 2 mm pair with a 2 µm stub took no bump)
        {
            let eps = crate::tune::DEGENERATE_LEG * spacing;
            let legs: Vec<f64> = pa.windows(2).map(|w| w[0].dist(w[1])).collect();
            let lead: f64 = {
                let mut acc = 0.0;
                for l in &legs {
                    if acc + l > eps {
                        break;
                    }
                    acc += l;
                }
                acc
            };
            let trail: f64 = {
                let mut acc = 0.0;
                for l in legs.iter().rev() {
                    if acc + l > eps {
                        break;
                    }
                    acc += l;
                }
                acc
            };
            s0 = s0.max(lead.min(s1));
            s1 = s1.min((ta - trail).max(s0));
        }
        // shrink into the coupled part (half-spacing steps), keeping a spacing to its ends
        while s0 < s1 && !coupled(s0) {
            s0 += spacing / 2.0;
        }
        while s1 > s0 && !coupled(s1) {
            s1 -= spacing / 2.0;
        }
        let unchanged = |status: TuneStatus| PairTune {
            p: pa.clone(),
            n: pb.clone(),
            lengths: (ta + ea, tb + eb),
            status,
            bumps: 0,
            removed: Vec::new(),
            added: Vec::new(),
            arcs: Vec::new(),
            shoved_chains: 0,
            shove: Default::default(),
            shove_attempts: 0,
        };
        let now = (ta + ea + tb + eb) / 2.0;
        if now > self.target + ms.tolerance {
            return Some(unchanged(TuneStatus::Long {
                excess: now - self.target,
            }));
        }
        if s1 - s0 < PAIR_MIN_WINDOW * spacing || (now - self.target).abs() <= ms.tolerance {
            let status = if (now - self.target).abs() <= ms.tolerance {
                TuneStatus::Reached
            } else {
                TuneStatus::Short {
                    missing: self.target - now,
                }
            };
            return Some(unchanged(status));
        }
        let d = pitch / 2.0 + MEMBER_MARGIN; // as `PairStyle::member_offset`
                                             // the stretch must be a true coupled run: the partner's stretch is the member's
                                             // stretch re-offset by one pitch (else – e.g. a stub folded next to the other start –
                                             // shrink it from both ends)
        let near_poly = |q: Pt, poly: &[Pt]| {
            poly.windows(2)
                .map(|w| crate::geom::dist_point_seg(q, w[0], w[1]))
                .fold(f64::MAX, f64::min)
        };
        let mut found = None;
        while s1 - s0 >= PAIR_MIN_WINDOW * spacing {
            let a_mid = sub_path(pa, s0, s1);
            let (a0, a1) = (a_mid[0], *a_mid.last().unwrap());
            let (t0, t1) = (along_path(pb, a0), along_path(pb, a1));
            let (t0, t1) = (t0.min(t1), t0.max(t1));
            let (f0, f1) = (point_at(pb, t0), point_at(pb, t1));
            let mid = Pt::new((a0.x + f0.x) / 2, (a0.y + f0.y) / 2);
            let (left, right) = (offset_path(&a_mid, d), offset_path(&a_mid, -d));
            let sgn = if left[0].dist(mid) <= right[0].dist(mid) {
                1.0
            } else {
                -1.0
            };
            let centre = if sgn > 0.0 { left } else { right };
            let b_mid = sub_path(pb, t0, t1);
            let b_check = offset_path(&centre, sgn * d);
            let tol = 0.05 * pitch + 2.0;
            let matches = b_mid.iter().all(|&q| near_poly(q, &b_check) <= tol)
                && b_check.iter().all(|&q| near_poly(q, &b_mid) <= tol);
            if matches {
                found = Some((a_mid, a0, a1, t0, t1, f0, f1, sgn, centre));
                break;
            }
            s0 += spacing / 2.0;
            s1 -= spacing / 2.0;
        }
        let Some((a_mid, a0, a1, t0, t1, f0, f1, sgn, centre)) = found else {
            return Some(unchanged(TuneStatus::Short {
                missing: self.target - now,
            }));
        };
        let b_mid = sub_path(pb, t0, t1);
        // centre corners of a spanned imported arc (on the unmeandered centreline, a member
        // offset from a chord vertex of the member stretch): no meander arcs there
        let chord_vs: Vec<Pt> = if chords.is_empty() {
            Vec::new()
        } else {
            let mut v: Vec<Pt> = a_mid
                .windows(2)
                .filter(|w| chords.contains_key(&crate::reround::chord_key(w[0], w[1])))
                .flat_map(|w| [w[0], w[1]])
                .collect();
            v.sort_unstable_by_key(|p| (p.x, p.y));
            v.dedup();
            v
        };
        let chord_corner = |v: Pt| {
            let tol = 2.0 * crate::model::arc_tolerance() as f64;
            !chord_vs.is_empty()
                && chord_vs.iter().any(|q| v.dist(*q) <= d + tol)
                && centre
                    .windows(2)
                    .any(|w| crate::geom::dist_point_seg(v, w[0], w[1]) <= tol)
        };
        // obstacles: the board without both chains, plus the rest of the chains as foreign
        // copper a spacing away from the tuned stretch
        let mut ov = Overlay::new(self.world);
        for id in a.ids.iter().chain(&b.ids) {
            ov.remove(*id);
        }
        // rest copies by owner (a / b): a member's stretch is checked against its own rest
        // (no folding back); the partner's rest is checked by the whole-board guard below
        let mut rest_ids: [BTreeSet<ItemId>; 2] = [BTreeSet::new(), BTreeSet::new()];
        for (k, (ch, path, lo, hi, tot)) in [(a, pa, s0, s1, ta), (b, pb, t0, t1, tb)]
            .into_iter()
            .enumerate()
        {
            for (x, y) in [(0.0, lo - spacing), (hi + spacing, tot)] {
                if y - x > 1.0 {
                    let rest = sub_path(path, x, y);
                    for w in rest.windows(2) {
                        rest_ids[k].insert(ov.add(Item {
                            id: 0,
                            net: crate::item::NO_NET,
                            ..seg(ch, w[0], w[1])
                        }));
                    }
                }
            }
        }
        // with skew tuning the shorter member later gains the skew: leave room for half of it
        let skew_room =
            if self.skew_tolerance > 0.0 && (ta + ea - tb - eb).abs() > self.skew_tolerance {
                (ta + ea - tb - eb).abs() / 2.0
            } else {
                0.0
            };
        // arc corners: the centre is meandered with chamfers, then every corner that leaves
        // the inner member a radius of at least its width gets concentric member arcs
        // (`crate::pairarc`); the length error is measured on the rounded pair (up to three
        // passes)
        let arcs_on = ms.arcs;
        let splice = |path: &[Pt], lo: f64, hi: f64, tot: f64, mid: &[Pt]| {
            let mut v = sub_path(path, 0.0, lo);
            if arcs_on {
                // junctions only: arc tangent points must stay
                crate::pairarc::extend_path(&mut v, mid);
                let tail = sub_path(path, hi, tot);
                crate::pairarc::extend_path(&mut v, &tail);
            } else {
                v.extend_from_slice(mid);
                v.extend(sub_path(path, hi, tot));
                simplify(&mut v);
            }
            v
        };
        // bumps the last centreline placement found
        let placed = std::cell::Cell::new(0);
        // `vias`: with shove, free vias are left to the shove too (`FixedOnly::vias`)
        let compute = |shove: Option<crate::shove::ShoveSettings>,
                       vias: bool,
                       msx: &MeanderSettings,
                       target: f64|
         -> Option<PairTune> {
            let fixed_view = crate::tune::FixedOnly { inner: &ov, vias };
            // pushing free vias: spread bumps (as `TuneSession`)
            let placement = if shove.is_some() && vias {
                crate::tune::Placement::Spread
            } else {
                placement
            };
            let obs: &dyn Obstacles = if shove.is_some() { &fixed_view } else { &ov };
            let goal = target - skew_room;
            // run 70: arc meanders whose end corners took their whole end leg may leave the
            // shorter member no straight room for its skew meanders (a short L-shaped pair:
            // 0.7 mm skew, 0.55 mm left) – once more with those corners on half their end leg;
            // the result with the smaller length + skew mismatch is taken
            type PassOut = (
                crate::tune::TuneResult,
                Vec<Pt>,
                Vec<Pt>,
                Vec<ArcCorner>,
                Vec<ArcCorner>,
                Option<(Vec<Pt>, Vec<Pt>, bool)>,
                Option<(Vec<Pt>, bool)>,
            );
            let mut full_ends = true;
            // run 71: a third stage when the skew is still left – the tightest member arcs
            // (centreline radius d + one width: inner member radius one width) on half end
            // legs; the rounded corners give the shorter member back the straight room the
            // 4-spacing arcs took (arc board seed 100: 0.32 → 0.12 mm skew, 0.84 → 0.72 mm
            // short); taken by the same rule as the half legs, against the better of the two
            let mut tight = false;
            let mut first: Option<(f64, f64, PassOut)> = None;
            let (r, am, bm, mut arcs_a, mut arcs_b, skew_pre, skew_whole) = loop {
                let mut want = path_length(&centre) + (goal - now);
                let min_inner = a.width.max(b.width) as f64;
                type Cand = (
                    crate::tune::TuneResult,
                    Vec<Pt>,
                    Vec<Pt>,
                    Vec<ArcCorner>,
                    Vec<ArcCorner>,
                );
                let mut best: Option<(f64, Cand)> = None;
                let _plp = crate::prof::scope("pair.passes");
                // round bends: one serpentine for both members as measured in RefEDA; the rounded
                // chamfered bumps below are for what it cannot reach, for shove and spanned arcs
                let mut wave_target = goal - now;
                let waves = arcs_on && full_ends && shove.is_none() && chords.is_empty();
                for _ in 0..if waves { 2 } else { 0 } {
                    let along: Vec<Pt> = if rev {
                        centre.iter().rev().copied().collect()
                    } else {
                        centre.clone()
                    };
                    let msw = MeanderSettings {
                        left_first: msx.left_first != rev,
                        ..*msx
                    };
                    let Some(w) = crate::pairwave::pair_wave(
                        obs,
                        self.cp,
                        &st,
                        &along,
                        wave_target,
                        &msw,
                        4 * ms.spacing,
                    ) else {
                        break;
                    };
                    let w = if rev { w.reversed() } else { w };
                    let (left, right) = w.members;
                    let ((mut am, aa), (mut bm, ba)) = if sgn < 0.0 {
                        (left, right)
                    } else {
                        (right, left)
                    };
                    *am.first_mut().unwrap() = a0;
                    *am.last_mut().unwrap() = a1;
                    *bm.first_mut().unwrap() = f0;
                    *bm.last_mut().unwrap() = f1;
                    let (na, nb) = (splice(pa, s0, s1, ta, &am), splice(pb, t0, t1, tb, &bm));
                    let mean = (crate::pairarc::member_length(&na, &aa)
                        + ex(&na)
                        + crate::pairarc::member_length(&nb, &ba)
                        + ex(&nb))
                        / 2.0;
                    let err = mean - goal;
                    placed.set(w.turns);
                    if best.as_ref().is_none_or(|(e, _)| err.abs() < e.abs()) {
                        let r = crate::tune::TuneResult {
                            length: path_length(&w.centre),
                            path: w.centre,
                            status: TuneStatus::Reached,
                            bumps: w.turns,
                            arcs: Vec::new(),
                        };
                        best = Some((err, (r, am, bm, aa, ba)));
                    }
                    if err.abs() <= ms.tolerance / 2.0 {
                        break;
                    }
                    wave_target -= err;
                }
                let reached = best
                    .as_ref()
                    .is_some_and(|(e, _)| e.abs() <= ms.tolerance / 2.0);
                for _pass in 0..if reached {
                    0
                } else if arcs_on {
                    3
                } else {
                    1
                } {
                    crate::prof::count("pair.pass_n", 1.0);
                    let msc = MeanderSettings {
                        tolerance: ms.tolerance / 2.0,
                        arcs: false,
                        // reversed centreline: its left is the chain's right
                        left_first: msx.left_first != rev,
                        ..*msx
                    };
                    let _pt = crate::prof::scope("pair.place");
                    let r = if rev {
                        let back: Vec<Pt> = centre.iter().rev().copied().collect();
                        crate::tune::reversed(crate::tune::tune_path_placed(
                            obs,
                            self.cp,
                            &back,
                            st.fat_width(),
                            a.net,
                            a.layer,
                            want,
                            &msc,
                            placement,
                        ))
                    } else {
                        crate::tune::tune_path_placed(
                            obs,
                            self.cp,
                            &centre,
                            st.fat_width(),
                            a.net,
                            a.layer,
                            want,
                            &msc,
                            placement,
                        )
                    };
                    placed.set(r.bumps);
                    // run 58: a pass that asked for more and placed the very same centreline is
                    // room-limited – a further pass asking for more again places it once more
                    if arcs_on
                        && matches!(r.status, TuneStatus::Short { .. })
                        && best.as_ref().is_some_and(|(_, c)| c.0.path == r.path)
                    {
                        crate::prof::count("pair.pass_same", 1.0);
                        break;
                    }
                    let rounded = (arcs_on && r.bumps > 0)
                        .then(|| {
                            let _p = crate::prof::scope("pair.offset_members");
                            crate::pairarc::offset_members_ends(
                                &r.path,
                                d,
                                if tight { d + min_inner } else { 4.0 * spacing },
                                min_inner,
                                &chord_corner,
                                full_ends,
                            )
                        })
                        .flatten();
                    let unrounded = rounded.is_none();
                    let (mut am, mut bm, aa, ba) = match rounded {
                        Some((l, rt)) => {
                            let (x, y) = if sgn < 0.0 { (l, rt) } else { (rt, l) };
                            (x.0, y.0, x.1, y.1)
                        }
                        None => (
                            offset_path(&r.path, -sgn * d),
                            offset_path(&r.path, sgn * d),
                            Vec::new(),
                            Vec::new(),
                        ),
                    };
                    // exact splice points
                    *am.first_mut().unwrap() = a0;
                    *am.last_mut().unwrap() = a1;
                    *bm.first_mut().unwrap() = f0;
                    *bm.last_mut().unwrap() = f1;
                    // spanned imported arcs: unbumped runs back to the exact original members
                    if !chords.is_empty() {
                        // the partner is rebuilt from the member's chord vertices: off its own
                        // chords by up to a sagitta times the radius ratio – the tolerance the
                        // stretch's coupling check above accepted
                        let tol =
                            (0.05 * pitch + 2.0).max(2.0 * crate::model::arc_tolerance() as f64);
                        am = restore_unbumped(&am, &a_mid, &aa, tol);
                        bm = restore_unbumped(&bm, &b_mid, &ba, tol);
                    }
                    // run 70: a first pass whose bumps take no member arc (too tight for one) is
                    // the chamfered tune itself – taken as it is (the further passes, aimed for
                    // rounded corners, moved such a bump off its flush corner: arc board seed
                    // 116 kept its whole 0.7 mm skew)
                    if !arcs_on || (unrounded && _pass == 0 && best.is_none()) {
                        best = Some((0.0, (r, am, bm, aa, ba)));
                        break;
                    }
                    let (na0, nb0) = (splice(pa, s0, s1, ta, &am), splice(pb, t0, t1, tb, &bm));
                    let (lra, lrb) = (
                        crate::pairarc::member_length(&na0, &aa) + ex(&na0),
                        crate::pairarc::member_length(&nb0, &ba) + ex(&nb0),
                    );
                    let mean = (lra + lrb) / 2.0;
                    // run 57: the rounded members' own skew (concentric arcs of an odd bump count
                    // add up to 2d·θ per corner) is the room the skew meanders need, not the skew
                    // the pair started with
                    // (not for run 52's target-first retry, which aims above the target to reach
                    // the target itself)
                    let goal = if self.skew_tolerance > 0.0
                        && target <= self.target
                        && (lra - lrb).abs() > self.skew_tolerance
                    {
                        target - (lra - lrb).abs() / 2.0
                    } else {
                        goal
                    };
                    let err = mean - goal;
                    crate::prof::count(["pair.err0", "pair.err1", "pair.err2"][_pass], err.abs());
                    if best.as_ref().is_none_or(|(e, _)| err.abs() < e.abs()) {
                        best = Some((err, (r, am, bm, aa, ba)));
                    }
                    if err.abs() <= ms.tolerance / 2.0 {
                        break;
                    }
                    want -= err;
                }
                drop(_plp);
                let _pskew = crate::prof::scope("pair.after_passes");
                let (_, (r, mut am, mut bm, mut arcs_a, mut arcs_b)) = best.unwrap();
                let na0 = splice(pa, s0, s1, ta, &am);
                let nb0 = splice(pb, t0, t1, tb, &bm);
                // skew: small meanders on the shorter member's stretch, the partner's new stretch as
                // copper to keep the gap to
                // (the member's stretch before them, and whether it is `a`: a second shove head)
                let mut skew_pre: Option<(Vec<Pt>, Vec<Pt>, bool)> = None;
                // run 54: skew meanders over the whole shorter member (window stretch had no room)
                let mut skew_whole: Option<(Vec<Pt>, bool)> = None;
                let _psk = crate::prof::scope("pair.skew_stage");
                if self.skew_tolerance > 0.0 {
                    let (la, lb) = (
                        crate::pairarc::member_length(&na0, &arcs_a) + ex(&na0),
                        crate::pairarc::member_length(&nb0, &arcs_b) + ex(&nb0),
                    );
                    if (la - lb).abs() > self.skew_tolerance {
                        let a_short = la < lb;
                        let (own, other, own_ch, other_ch) = if a_short {
                            (&am, &bm, a, b)
                        } else {
                            (&bm, &am, b, a)
                        };
                        let mut ov2 = Overlay::new(self.world);
                        for id in a.ids.iter().chain(&b.ids) {
                            ov2.remove(*id);
                        }
                        for it in ov.added() {
                            ov2.add(it.clone());
                        }
                        for w in other.windows(2) {
                            ov2.add(other_ch.segment(w[0], w[1]));
                        }
                        let spacing = st.width + st.gap.max(st.width);
                        let sm = MeanderSettings {
                            arcs: false,
                            style: MeanderStyle::Accordion,
                            min_amplitude: spacing / 2,
                            max_amplitude: 3 * spacing / 2,
                            spacing,
                            chamfer: spacing / 4,
                            tolerance: self.skew_tolerance,
                            left_first: true,
                            chamfer_fallback: ms.chamfer_fallback,
                        };
                        let want = path_length(own) + (la - lb).abs();
                        let fixed2 = crate::tune::FixedOnly {
                            inner: &ov2,
                            // (run 57: free vias pushed with the pair bumps' `vias`)
                            vias,
                        };
                        let obs2: &dyn Obstacles = if shove.is_some() { &fixed2 } else { &ov2 };
                        let run2 = |m: &MeanderSettings| {
                            tune_path_skew(
                                obs2,
                                self.cp,
                                own,
                                st.width,
                                own_ch.net,
                                own_ch.layer,
                                want,
                                m,
                                true,
                            )
                        };
                        let rs = self.skew_memo_or(
                            (
                                ov.added()
                                    .iter()
                                    .map(|it| (it.net, it.shape.clone(), it.locked))
                                    .collect(),
                                a_short,
                                shove.is_some(),
                                vias,
                                false,
                                own.clone(),
                                other.clone(),
                                want.to_bits(),
                                format!("{sm:?}"),
                            ),
                            || {
                                let _q = crate::prof::scope("skew.window_miss");
                                taller_skew(run2(&sm), &sm, want, run2)
                            },
                        );
                        if rs.bumps > 0 {
                            skew_pre = Some((own.clone(), rs.path.clone(), a_short));
                            if a_short {
                                am = rs.path;
                                crate::pairarc::retain_arcs(&am, &mut arcs_a);
                            } else {
                                bm = rs.path;
                                crate::pairarc::retain_arcs(&bm, &mut arcs_b);
                            }
                        } else {
                            // no room on the stretch: the whole shorter member (its rest outside
                            // the window too, e.g. a first leg the window starts behind), the
                            // partner's whole new member as copper to keep the gap to
                            let (own_full, other_full) =
                                if a_short { (&na0, &nb0) } else { (&nb0, &na0) };
                            let mut ov4 = Overlay::new(self.world);
                            for id in a.ids.iter().chain(&b.ids) {
                                ov4.remove(*id);
                            }
                            // (run 56: spanned imported arcs – their chords at the widened width,
                            // lengths as exported)
                            for w in other_full.windows(2) {
                                ov4.add(seg(other_ch, w[0], w[1]));
                            }
                            let fixed4 = crate::tune::FixedOnly {
                                inner: &ov4,
                                // (run 57: free vias pushed with the pair bumps' `vias`)
                                vias,
                            };
                            let obs4: &dyn Obstacles = if shove.is_some() { &fixed4 } else { &ov4 };
                            // aim the member at the pair's target length (twice the target less
                            // the partner), between its own length and the partner's: the skew is
                            // equalised when the centre aimed half of it low, and nothing is added
                            // when the centre already reached the target (run 52's retry)
                            // (run 57: arc meanders – lengths with the members' pair-bump arcs)
                            let (own_arcs, other_arcs) = if a_short {
                                (&arcs_a, &arcs_b)
                            } else {
                                (&arcs_b, &arcs_a)
                            };
                            let own_path_len = path_length(own_full);
                            let own_len =
                                crate::pairarc::member_length(own_full, own_arcs) + ex(own_full);
                            let other_len = crate::pairarc::member_length(other_full, other_arcs)
                                + ex(other_full);
                            let want = (2.0 * self.target - other_len)
                                .clamp(own_len, own_len + (la - lb).abs());
                            let want = own_path_len + (want - own_len);
                            let smw = MeanderSettings {
                                tolerance: self.skew_tolerance.min(ms.tolerance),
                                ..sm
                            };
                            let run4 = |m: &MeanderSettings| {
                                tune_path_skew(
                                    obs4,
                                    self.cp,
                                    own_full,
                                    st.width,
                                    own_ch.net,
                                    own_ch.layer,
                                    want,
                                    m,
                                    false,
                                )
                            };
                            let rs = self.skew_memo_or(
                                (
                                    Vec::new(),
                                    a_short,
                                    shove.is_some(),
                                    vias,
                                    true,
                                    own_full.clone(),
                                    other_full.clone(),
                                    want.to_bits(),
                                    format!("{smw:?}"),
                                ),
                                || {
                                    let _q = crate::prof::scope("skew.whole_miss");
                                    taller_skew(run4(&smw), &smw, want, run4)
                                },
                            );
                            if rs.bumps > 0 {
                                skew_pre = Some((own_full.clone(), rs.path.clone(), a_short));
                                skew_whole = Some((rs.path, a_short));
                            }
                        }
                    }
                }
                drop(_psk);
                let out: PassOut = (r, am, bm, arcs_a, arcs_b, skew_pre, skew_whole);
                if !arcs_on || out.0.bumps == 0 || self.skew_tolerance <= 0.0 {
                    break out;
                }
                let (score, sk) = {
                    let mut na = splice(pa, s0, s1, ta, &out.1);
                    let mut nb = splice(pb, t0, t1, tb, &out.2);
                    match &out.6 {
                        Some((p, true)) => na = p.clone(),
                        Some((p, false)) => nb = p.clone(),
                        None => {}
                    }
                    let (mut xa, mut xb) = (out.3.clone(), out.4.clone());
                    crate::pairarc::retain_arcs(&na, &mut xa);
                    crate::pairarc::retain_arcs(&nb, &mut xb);
                    let la = crate::pairarc::member_length(&na, &xa) + ex(&na);
                    let lb = crate::pairarc::member_length(&nb, &xb) + ex(&nb);
                    let sk = (la - lb).abs();
                    (((la + lb) / 2.0 - target).abs(), sk)
                };
                match first.take() {
                    None if full_ends && shove.is_none() && sk > self.skew_tolerance => {
                        full_ends = false;
                        first = Some((score, sk, out));
                    }
                    None => break out,
                    Some((s_first, sk_first, o_first)) => {
                        crate::prof::count("pair.half_ends", 1.0);
                        let won = sk < sk_first - self.skew_tolerance / 2.0
                            && score <= s_first + ms.tolerance;
                        let (s_b, sk_b, o_b) = if won {
                            crate::prof::count("pair.half_ends_won", 1.0);
                            (score, sk, out)
                        } else {
                            (s_first, sk_first, o_first)
                        };
                        if !tight && sk_b > self.skew_tolerance {
                            crate::prof::count("pair.tight_arcs", 1.0);
                            tight = true;
                            first = Some((s_b, sk_b, o_b));
                            continue;
                        }
                        break o_b;
                    }
                }
            };
            let (am_new, bm_new) = (am.clone(), bm.clone());
            let mut na = splice(pa, s0, s1, ta, &am);
            let mut nb = splice(pb, t0, t1, tb, &bm);
            match skew_whole {
                Some((p, true)) => na = p,
                Some((p, false)) => nb = p,
                None => {}
            }
            // verify both members against everything else (incl. the rest of the chains)
            // conflicts the board already had with the original members (fine-pitch start pads
            // closer than the clearance rule) are not the tuner's: excuse those objects, and
            // member-to-member conflicts near the member ends if the members already had one
            let (pre_others, pre_pn) = (&self.pre.others, self.pre.pn);
            let clean = |path: &[Pt], ch: &crate::shove::Chain| {
                let partner_rest = if ch.net == a.net {
                    &rest_ids[1]
                } else {
                    &rest_ids[0]
                };
                crate::tune::effort_add(path.len() as u64);
                path.windows(2).all(|w| {
                    obs.clear_kept(&seg(ch, w[0], w[1]), self.cp, &|o| {
                        !(pre_others.contains(&o.id) || partner_rest.contains(&o.id))
                    })
                })
            };
            // final guard: the board with both new members is clean (members against each
            // other and everything else)
            // member ends (start pads / vias): the only place old member-to-member conflicts live
            let ends = [pa[0], *pa.last().unwrap(), pb[0], *pb.last().unwrap()];
            let whole_clean = |sr: Option<&ShoveResult>| {
                let mut ov3 = Overlay::new(self.world);
                for id in a.ids.iter().chain(&b.ids) {
                    ov3.remove(*id);
                }
                if let Some(sr) = sr {
                    for id in &sr.removed {
                        ov3.remove(*id);
                    }
                    for it in &sr.added {
                        ov3.add(it.clone());
                    }
                }
                let items: Vec<Item> = na
                    .windows(2)
                    .map(|w| seg(a, w[0], w[1]))
                    .chain(nb.windows(2).map(|w| seg(b, w[0], w[1])))
                    .collect();
                for it in &items {
                    ov3.add(it.clone());
                }
                // unchanged copies of original member segments need no check when P and N did
                // not touch before (run 32): against each other and the other copper they are
                // what the board had (their old conflicts are excused), and a conflict with new
                // or shoved copper is found from that copper's side (the excuses are symmetric)
                let unchanged = |it: &Item| {
                    !pre_pn
                        && matches!(it.shape, Shape::Track { a: p, b: q, width, .. }
                            if self.pre.segs.contains(&(crate::reround::chord_key(p, q), width)))
                };
                // effort (run 32): one per copy placed in the overlay and per checked item
                crate::tune::effort_add(ov3.added().len() as u64);
                ov3.added().iter().filter(|it| !unchanged(it)).all(|it| {
                    crate::tune::effort_add(1);
                    ov3.clear_kept(it, self.cp, &|x| {
                        !(pre_others.contains(&x.id)
                            || (pre_pn
                                && x.net != it.net
                                && ends.iter().any(|e| {
                                    x.core_dist_point(*e) <= 2.0 * pitch
                                        && it.core_dist_point(*e) <= 2.0 * pitch
                                })))
                    })
                })
            };
            let _pcl = crate::prof::scope("pair.member_clean");
            if r.bumps == 0 || !clean(&am_new, a) || !clean(&bm_new, b) {
                return None;
            }
            drop(_pcl);
            // shoving meanders: the tuned centreline pushes as one fat track (as the pair
            // router's shove, the partner net friendly; two member heads push a victim moved
            // by one head onto the other), anchored at both ends; the unchanged rest of both
            // members stays on the board as copper the victims must keep clear of; the members
            // are then checked on the shoved board
            let sr = match shove {
                Some(ss) => {
                    let fat = st.fat_width()
                        + if arcs_on {
                            2 * crate::model::arc_tolerance()
                        } else {
                            0
                        };
                    let fr = [b.net];
                    // run 54: only the changed part of the centreline pushes (from the base
                    // of the first bump to the base of the last); the untouched rest is the
                    // members' own copper, which victims already keep clear of – a head over
                    // it caught victims hugging it on both sides and at the anchored caps
                    let hp = crate::shove::changed_span(&r.path, &centre, 0.01 * pitch + 2.0);
                    let head = crate::shove::Head {
                        path: hp,
                        width: fat,
                        net: a.net,
                        layer: a.layer,
                        via: None,
                        exclude: &[],
                        anchored_end: true,
                        free_ends: false,
                        friendly: &fr,
                        discs: &[],
                    };
                    // run 54: skew meanders (placed against fixed copper only, as the pair
                    // bumps) push as well – a head of their own member, the other net friendly
                    let fr2 = [a.net];
                    let mut heads = vec![head];
                    if let Some((pre, now, a_short)) = &skew_pre {
                        let (ch, fr) = if *a_short {
                            (a, &fr[..])
                        } else {
                            (b, &fr2[..])
                        };
                        heads.push(crate::shove::Head {
                            path: crate::shove::changed_span(now, pre, 2.0),
                            width: ch.width,
                            net: ch.net,
                            layer: ch.layer,
                            via: None,
                            exclude: &[],
                            anchored_end: true,
                            free_ends: false,
                            friendly: fr,
                            discs: &[],
                        });
                    }
                    crate::tune::effort_add_as(
                        crate::tune::EffortKind::Shove,
                        crate::tune::SHOVE_SEGMENT_EFFORT
                            * heads.iter().map(|h| h.path.len() as u64).sum::<u64>(),
                    );
                    // run 88: both member chains stay where they are – a victim pushed on into
                    // them would move member copper (phantom copies in the result)
                    let members = &self.pre.members;
                    let _psh = crate::prof::scope("pair.shove");
                    Some(
                        crate::tune::charged_shove(|| {
                            crate::shove::shove_heads_fixing(
                                self.world, self.cp, &heads, ss, members,
                            )
                        })
                        .ok()?,
                    )
                }
                None => None,
            };
            let _pwc = crate::prof::scope("pair.whole_clean");
            if !whole_clean(sr.as_ref()) {
                return None;
            }
            drop(_pwc);
            crate::pairarc::retain_arcs(&na, &mut arcs_a);
            crate::pairarc::retain_arcs(&nb, &mut arcs_b);
            let (la, lb) = (
                crate::pairarc::member_length(&na, &arcs_a) + ex(&na),
                crate::pairarc::member_length(&nb, &arcs_b) + ex(&nb),
            );
            let mean = (la + lb) / 2.0;
            let status = if (mean - self.target).abs() <= ms.tolerance {
                TuneStatus::Reached
            } else if mean < self.target {
                TuneStatus::Short {
                    missing: self.target - mean,
                }
            } else {
                TuneStatus::Long {
                    excess: mean - self.target,
                }
            };
            let mut added: Vec<Item> = na
                .windows(2)
                .map(|w| seg(a, w[0], w[1]))
                .chain(nb.windows(2).map(|w| seg(b, w[0], w[1])))
                .collect();
            let mut removed: Vec<ItemId> = a.ids.iter().chain(&b.ids).copied().collect();
            let shoved_chains = sr.as_ref().map_or(0, |r| r.moved_chains);
            let stats = sr.as_ref().map(|r| r.stats()).unwrap_or_default();
            if let Some(sr) = sr {
                removed.extend_from_slice(&sr.removed);
                added.extend(sr.added);
            }
            removed.sort_unstable();
            removed.dedup();
            Some(PairTune {
                p: na,
                n: nb,
                lengths: (la, lb),
                status,
                bumps: r.bumps,
                removed,
                added,
                shoved_chains,
                shove: stats,
                shove_attempts: 0,
                arcs: {
                    let mk = |ch: &crate::shove::Chain, arc: &ArcCorner| crate::router::NewArc {
                        arc: *arc,
                        layer: ch.layer,
                        width: ch.width,
                        net: ch.net,
                    };
                    let mut v: Vec<_> = arcs_a.iter().map(|x| mk(a, x)).collect();
                    v.extend(arcs_b.iter().map(|x| mk(b, x)));
                    v
                },
            })
        };
        // every placement (+ shove) memoised by stretch and attempt (run 33): a stretch the
        // effort cap stopped resumes at its next attempt on the next update
        let compute = |shove: Option<crate::shove::ShoveSettings>,
                       vias: bool,
                       msx: &MeanderSettings,
                       target: f64| {
            // run 79: a walkaround attempt does not depend on whether the window may shove –
            // the shoving window replays the walkaround attempts of its walkaround twin
            let wk = if shove.is_some() { wkey } else { wkey_walk };
            let key = crate::tune::attempt_key(wk, shove.is_some(), vias, msx, target);
            let (t, bumps) = self.attempts.get_or(key, || {
                let _q = crate::prof::scope(if shove.is_some() {
                    "att.miss_shove"
                } else {
                    "att.miss_walk"
                });
                let t = compute(shove, vias, msx, target);
                (t, placed.get())
            })?;
            placed.set(bumps);
            Some(t)
        };
        let mut walk = compute(None, false, &ms, self.target)?;
        let short = |t: &Option<PairTune>| match t {
            None => self.target - now,
            Some(t) => match t.status {
                TuneStatus::Short { missing } => missing,
                _ => 0.0,
            },
        };
        // run 52: the centreline aims half the skew low for the skew meanders; when those find
        // no room (skew left over), the pair stops short by that half – aim at the target
        // itself instead (the skew stays as it was, the length is reached). Run 54: also when
        // the skew was equalised but the pair bumps fell short (the length comes first)
        if skew_room > 0.0 && short(&walk) > ms.tolerance {
            let w2 = compute(None, false, &ms, self.target + skew_room)?;
            if w2.as_ref().is_some_and(|t| t.status == TuneStatus::Reached) {
                walk = w2;
            }
        }
        // run 57: skew still left (the shorter member boxed in: inside the pair bumps' U it is
        // a gap wide) – pair bumps spaced two skew-bump spacings wider leave room for a skew
        // bump inside every U; taken when it leaves clearly less skew and is no shorter
        let skew_or_inf0 = |t: &Option<PairTune>| {
            t.as_ref()
                .map_or(f64::INFINITY, |t| (t.lengths.0 - t.lengths.1).abs())
        };
        let skew_left_of = |t: &Option<PairTune>| {
            t.as_ref()
                .map(|t| (t.lengths.0 - t.lengths.1).abs())
                .filter(|s| *s > self.skew_tolerance)
        };
        if skew_room > 0.0 {
            if let Some(sk) = skew_left_of(&walk) {
                let sk_spacing = st.width + st.gap.max(st.width);
                let msw = MeanderSettings {
                    spacing: ms.spacing + 2 * sk_spacing,
                    ..ms
                };
                let w3 = compute(None, false, &msw, self.target)?;
                // run 72: with `skew_trade` the retry may also give up up to that much length
                // when length missing + skew drops clearly (owner policy switch)
                let traded = self.skew_trade > 0.0
                    && short(&w3) <= short(&walk) + self.skew_trade
                    && short(&w3) + skew_or_inf0(&w3)
                        < short(&walk) + sk - self.skew_tolerance / 2.0;
                if w3.as_ref().is_some_and(|t| {
                    t.bumps > 0
                        && (t.lengths.0 - t.lengths.1).abs() < sk - self.skew_tolerance / 2.0
                }) && (short(&w3) <= short(&walk) + ms.tolerance || traded)
                {
                    walk = w3;
                }
            }
        }
        // run 61: the skew still left – the pair bumps on the other side: a U turns the
        // member on its outside longer, so with the shorter member outside the bump itself
        // takes the skew (the walkaround tried only the preferred side, as the shove stages
        // before run 59); taken when length missing + skew drops clearly and a reached length
        // stays reached
        if skew_room > 0.0 {
            if let Some(sk) = skew_left_of(&walk) {
                let flipped = MeanderSettings {
                    left_first: !ms.left_first,
                    ..ms
                };
                let t = compute(None, false, &flipped, self.target)?;
                let score = short(&t)
                    + t.as_ref()
                        .map_or(f64::INFINITY, |t| (t.lengths.0 - t.lengths.1).abs());
                if t.as_ref().is_some_and(|x| x.bumps > 0)
                    && (short(&walk) > ms.tolerance || short(&t) <= ms.tolerance)
                    && score < short(&walk) + sk - self.skew_tolerance / 2.0
                {
                    walk = t;
                }
            }
        }
        // run 62: the length still short – the pair bumps with ¾ of the chamfer (more length
        // per bump height, a shorter footprint: the room between corners and neighbours fits
        // more; the inner member's chamfer stays positive – it shrinks by ≈ 0.83 × half a
        // pitch at a 45° offset, the centreline chamfer is still half a pitch). Taken when it
        // places bumps, is clearly longer and does not give up skew. (Half the chamfer: about
        // as good on the dense row, worse on the arc rows, and the inner chamfer vanishes.)
        // (arc meanders: the radius ¾ too; an inner member arc too tight stays mitred)
        if ms.chamfer_fallback
            && short(&walk) > ms.tolerance
            && walk.as_ref().is_some_and(|t| t.bumps > 0)
        {
            let msc = MeanderSettings {
                chamfer: ms.chamfer * 3 / 4,
                ..ms
            };
            let t = compute(None, false, &msc, self.target)?;
            // the members' vertices are rounded: the same skew comes out different by a few units
            let rounding = (10 * tr_model::units::UNITS_PER_NM) as f64;
            let cap = skew_or_inf0(&walk).max(self.skew_tolerance) + rounding;
            if t.as_ref().is_some_and(|x| x.bumps > 0)
                && short(&t) < short(&walk) - ms.tolerance
                && skew_or_inf0(&t) <= cap
            {
                walk = t;
            }
        }
        let mut out = walk;
        let attempts = std::cell::Cell::new(0usize);
        // vias fixed first (the meanders avoid them), then free vias pushed as well; run 59:
        // then the same with the bumps on the other side first (against fixed copper only both
        // sides are free, so the preferred side always won – a shove that cannot clear that
        // side, e.g. a neighbour ending inside the pair's hook, never tried the other)
        let flipped = MeanderSettings {
            left_first: !ms.left_first,
            ..ms
        };
        let skew_or_inf = |t: &Option<PairTune>| {
            t.as_ref()
                .map_or(f64::INFINITY, |t| (t.lengths.0 - t.lengths.1).abs())
        };
        for (ms, vias, other_side) in [
            (ms, false, false),
            (ms, true, false),
            (flipped, false, true),
            (flipped, true, true),
        ] {
            if !allow_shove || self.shove.is_none() || short(&out) <= ms.tolerance {
                break;
            }
            let base = short(&out);
            // the other side must not give up a skew the pair already has within tolerance
            // (or make it worse): a length gain there would cost the pair's skew
            let skew_cap = skew_or_inf(&out).max(self.skew_tolerance);
            let attempt = |sm: &MeanderSettings, goal: f64| {
                attempts.set(attempts.get() + 1);
                // stopped by the effort cap: no result (the stretch is discarded below)
                let t = compute(self.shove, vias, sm, goal)?;
                (t.is_some()
                    && short(&t) < base - ms.tolerance
                    && (!other_side || skew_or_inf(&t) <= skew_cap))
                    .then_some(t)
            };
            // full target first; when that shove fails, lower / fewer bumps (none placed at
            // the full target: lower or fewer bumps do not fit either)
            if let Some(t) = attempt(&ms, self.target).or_else(|| {
                if placed.get() == 0 {
                    return None;
                }
                crate::tune::retry_shove(&ms, self.target, self.target - base, attempt, short)
            }) {
                out = t;
            }
        }
        // run 63: still short with shove – the ¾-chamfer pair bumps of run 62 with shove
        // (vias fixed, then pushed); unlike run 62's dropped attempt, kept only when clearly
        // longer and the skew stays within max(the current skew, the skew tolerance) – a
        // shorter footprint must not trade the pair's skew for length
        if allow_shove
            && ms.chamfer_fallback
            && self.shove.is_some()
            && short(&out) > ms.tolerance
            && out.as_ref().is_some_and(|t| t.bumps > 0)
        {
            let msc = MeanderSettings {
                chamfer: ms.chamfer * 3 / 4,
                ..ms
            };
            for vias in [false, true] {
                let base = short(&out);
                if base <= ms.tolerance {
                    break;
                }
                let cap = skew_or_inf(&out).max(self.skew_tolerance);
                attempts.set(attempts.get() + 1);
                let t = compute(self.shove, vias, &msc, self.target)?;
                if t.as_ref().is_some_and(|x| x.bumps > 0)
                    && short(&t) < base - ms.tolerance
                    && skew_or_inf(&t) <= cap
                {
                    out = t;
                }
            }
        }
        // run 55: the length reached without shove but the skew kept (the skew meanders found
        // no room against the neighbours, the target-first retry won): shove for the skew too –
        // the same placement with the meanders placed against fixed copper only, kept when it
        // reaches, really moves a neighbour and leaves less skew
        let skew_of = |t: &Option<PairTune>| t.as_ref().map(|t| (t.lengths.0 - t.lengths.1).abs());
        if allow_shove
            && self.shove.is_some()
            && skew_room > 0.0
            && short(&out) <= ms.tolerance
            && skew_of(&out).is_some_and(|s| s > self.skew_tolerance)
        {
            let before = skew_of(&out).unwrap();
            for vias in [false, true] {
                attempts.set(attempts.get() + 1);
                let t = compute(self.shove, vias, &ms, self.target)?;
                if let Some(x) = t.as_ref().filter(|x| {
                    x.status == TuneStatus::Reached
                        && x.shoved_chains > 0
                        && (x.lengths.0 - x.lengths.1).abs() < before - self.skew_tolerance / 2.0
                }) {
                    out = Some(x.clone());
                    break;
                }
            }
        }
        // run 58: the skew still left with shove too – the widened pair bumps of run 57 with
        // shove (boxed by free copper, not walls: fewer, taller bumps push the neighbours);
        // kept when they leave clearly less skew and are no shorter
        if allow_shove && self.shove.is_some() && skew_room > 0.0 {
            if let Some(sk) = skew_left_of(&out) {
                let sk_spacing = st.width + st.gap.max(st.width);
                let msw = MeanderSettings {
                    spacing: ms.spacing + 2 * sk_spacing,
                    ..ms
                };
                for vias in [false, true] {
                    attempts.set(attempts.get() + 1);
                    let t = compute(self.shove, vias, &msw, self.target)?;
                    if t.as_ref().is_some_and(|t| {
                        t.bumps > 0
                            && (t.lengths.0 - t.lengths.1).abs() < sk - self.skew_tolerance / 2.0
                    }) && short(&t) <= short(&out) + ms.tolerance
                    {
                        out = t;
                        break;
                    }
                }
            }
        }
        if self.attempts.stopped() {
            return None;
        }
        let mut out = out.unwrap_or_else(|| {
            unchanged(TuneStatus::Short {
                missing: self.target - now,
            })
        });
        out.shove_attempts = attempts.get();
        Some(out)
    }

    /// One transaction (both chains replaced); `None` if nothing changed.
    pub fn commit(&mut self) -> Option<crate::router::Transaction> {
        if self.pending {
            self.settle().ok()?;
        }
        let t = self.last.take()?;
        self.chains = None;
        self.cursor = None;
        self.pending = false;
        let chords = std::mem::take(&mut self.chords);
        if t.bumps == 0 {
            return None;
        }
        let tx = crate::router::Transaction {
            added: t.added,
            removed: t.removed,
            arcs: t.arcs,
            ..Default::default()
        };
        // spanned imported arcs: their chord runs left in place are given back as arcs
        Some(if chords.is_empty() {
            tx
        } else {
            crate::reround::reround_arcs(&tx, self.world, self.cp)
        })
    }

    pub fn cancel(&mut self) {
        self.chains = None;
        self.chords.clear();
        self.last = None;
        self.memo.clear();
        self.attempts.clear();
        self.skews.borrow_mut().clear();
        self.skew_memo = None;
        self.cursor = None;
        self.pending = false;
    }
}

/// Shortest coupled stretch (in meander spacings) a pair tune tries (run 60: was 2).
const PAIR_MIN_WINDOW: f64 = 1.5;
