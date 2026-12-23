//! Push & shove (prototype, DESIGN.md §3.3).
//!
//! The head (new copper) is rigid. Every movable track *chain* that collides with a pusher is
//! re-shaped to run along the pusher's clearance **outline** (the octilinear inflated boundary
//! of the pusher polyline), on the side that does not pass around an anchored end of the
//! pusher. A re-shaped chain becomes a pusher itself (breadth-first, deterministic order).
//! Everything happens in an [`Overlay`] over the untouched base [`World`]; each call starts from
//! the base again, which gives spring-back for free.
//!
//! Not yet: via shove (vias and locked items stop the shove), arcs, shoving across layers.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::geom::{
    lerp, orient, path_length, seg_intersection_t, simplify, BBox, Coord, Pt, PtExt,
};
use crate::item::{collides, ClearanceProvider, Item, ItemId, LayerId, NetId, Shape};
use crate::walkaround::HULL_MARGIN;
use crate::world::{Obstacles, World};

/// Ids at or above this value are overlay-temporary (never present in the base world).
pub const TMP_ID_BASE: ItemId = 1 << 62;

/// Copy-on-write view of the board: base items minus `removed`, plus `added`.
pub struct Overlay<'w> {
    base: &'w World,
    removed: BTreeSet<ItemId>,
    /// Added items sorted by id (ids are handed out increasing), with cached bounding boxes.
    added: Vec<Item>,
    added_bb: Vec<BBox>,
    next_tmp: ItemId,
    /// The last [`Self::query_bbox`] (box, result, base items – `None` for an added one) –
    /// run 58: tuning queries one region of the same overlay for every placement pass; reset
    /// by every change.
    #[allow(clippy::type_complexity)]
    memo: std::cell::RefCell<Option<(BBox, Vec<ItemId>, Vec<Option<&'w Item>>)>>,
}

impl<'w> Overlay<'w> {
    pub fn new(base: &'w World) -> Self {
        Overlay {
            base,
            removed: BTreeSet::new(),
            added: Vec::new(),
            added_bb: Vec::new(),
            next_tmp: TMP_ID_BASE,
            memo: Default::default(),
        }
    }

    pub fn add(&mut self, mut it: Item) -> ItemId {
        *self.memo.get_mut() = None;
        it.id = self.next_tmp;
        self.next_tmp += 1;
        let id = it.id;
        self.added_bb.push(it.bbox());
        self.added.push(it);
        id
    }

    fn added_index(&self, id: ItemId) -> Option<usize> {
        self.added.binary_search_by_key(&id, |it| it.id).ok()
    }

    pub fn remove(&mut self, id: ItemId) {
        *self.memo.get_mut() = None;
        if id >= TMP_ID_BASE {
            if let Some(i) = self.added_index(id) {
                self.added.remove(i);
                self.added_bb.remove(i);
            }
        } else {
            self.removed.insert(id);
        }
    }

    /// Does anything collide with `probe`? Early exit; overlay items (the moved copper, the
    /// likeliest blockers) first.
    pub fn any_collision(&self, probe: &Item, cp: &dyn ClearanceProvider) -> bool {
        let pb = probe.bbox().inflate(cp.max_clearance());
        if self
            .added_bb
            .iter()
            .zip(&self.added)
            .any(|(bb, o)| o.id != probe.id && bb.intersects(&pb) && collides(probe, o, cp))
        {
            return true;
        }
        self.base.query_bbox(&pb).into_iter().any(|id| {
            id != probe.id
                && !self.removed.contains(&id)
                && self.base.get(id).is_some_and(|o| collides(probe, o, cp))
        })
    }

    /// The id the next added item gets: every item added later has an id at or above it (run
    /// 91: the victim cache of [`shove`] tests only items added since its last look).
    pub(crate) fn watermark(&self) -> ItemId {
        self.next_tmp
    }

    /// Added items with id `>= since` colliding with `probe` (ascending) – the overlay part of
    /// [`Obstacles::colliding`] restricted to items added after a [`Self::watermark`].
    pub(crate) fn colliding_added_since(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        since: ItemId,
    ) -> Vec<ItemId> {
        let pb = probe.bbox().inflate(cp.max_clearance());
        let from = self.added.partition_point(|it| it.id < since);
        let mut v = Vec::new();
        for (bb, o) in self.added_bb[from..].iter().zip(&self.added[from..]) {
            if bb.intersects(&pb) && o.id != probe.id && collides(probe, o, cp) {
                v.push(o.id);
            }
        }
        v
    }

    pub fn contains(&self, id: ItemId) -> bool {
        if id >= TMP_ID_BASE {
            self.added_index(id).is_some()
        } else {
            !self.removed.contains(&id) && self.base.get(id).is_some()
        }
    }

    /// Items added on top of the base (ascending id).
    pub fn added(&self) -> &[Item] {
        &self.added
    }

    /// Live items whose bbox intersects `b`, ascending.
    pub fn query_bbox(&self, b: &BBox) -> Vec<ItemId> {
        self.memoised(b);
        self.memo.borrow().as_ref().unwrap().1.clone()
    }

    /// Fills the memo for `b` (ids and base items).
    fn memoised(&self, b: &BBox) {
        if self.memo.borrow().as_ref().is_some_and(|m| m.0 == *b) {
            return;
        }
        let v = self.query_bbox_fresh(b);
        let base: &'w World = self.base;
        let items = v
            .iter()
            .map(|&id| (id < TMP_ID_BASE).then(|| base.get(id)).flatten())
            .collect();
        *self.memo.borrow_mut() = Some((*b, v, items));
    }

    fn query_bbox_fresh(&self, b: &BBox) -> Vec<ItemId> {
        let mut v: Vec<ItemId> = self.base.query_bbox(b);
        if !self.removed.is_empty() {
            v.retain(|id| !self.removed.contains(id));
        }
        v.extend(
            self.added_bb
                .iter()
                .zip(&self.added)
                .filter(|(bb, _)| bb.intersects(b))
                .map(|(_, it)| it.id),
        );
        v.sort_unstable();
        v
    }
}

impl Obstacles for Overlay<'_> {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        self.colliding_kept(probe, cp, &|_| true)
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        // (run 58: removed base items are skipped before the exact test – the same ids as the
        // base's `colliding` without them; run 60: `keep` too, and the added scan tests the
        // cached bbox first in a plain loop)
        // (run 91: one pass over the base grid's items – no id list, sort and map lookup per
        // candidate; the result is sorted below as before)
        let pb = probe.bbox().inflate(cp.max_clearance());
        let mut v: Vec<ItemId> = Vec::new();
        self.base.any_in_bbox(&pb, &mut |o| {
            if o.id != probe.id
                && !self.removed.contains(&o.id)
                && keep(o)
                && collides(probe, o, cp)
            {
                v.push(o.id);
            }
            false
        });
        for (bb, o) in self.added_bb.iter().zip(&self.added) {
            if bb.intersects(&pb) && o.id != probe.id && keep(o) && collides(probe, o, cp) {
                v.push(o.id);
            }
        }
        v.sort_unstable();
        v
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        let pb = probe.bbox().inflate(cp.max_clearance());
        let hit = |o: &Item| o.id != probe.id && keep(o) && collides(probe, o, cp);
        !(self
            .added_bb
            .iter()
            .zip(&self.added)
            .any(|(bb, o)| bb.intersects(&pb) && hit(o))
            || self
                .base
                .any_in_bbox(&pb, &mut |o| !self.removed.contains(&o.id) && hit(o)))
    }
    fn in_box(&self, b: &BBox) -> Vec<ItemId> {
        self.query_bbox(b)
    }
    fn separated_kept(&self, a: Pt, b: Pt, layer: LayerId, keep: &dyn Fn(&Item) -> bool) -> bool {
        // walls the overlay removed don't count (added items carry temporary ids: they never
        // shadow a base wall)
        self.base
            .separated_where(a, b, layer, &|o| !self.removed.contains(&o.id) && keep(o))
    }
    fn items_in_box(&self, b: &BBox) -> Vec<&Item> {
        self.memoised(b);
        let m = self.memo.borrow();
        let (_, ids, items) = m.as_ref().unwrap();
        // (run 62: sized up front – `filter_map` + `collect` regrew it from empty)
        let mut out = Vec::with_capacity(ids.len());
        out.extend(ids.iter().zip(items).filter_map(|(&id, it)| match it {
            Some(it) => Some(*it),
            None => self.added_index(id).map(|i| &self.added[i]),
        }));
        out
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        if id >= TMP_ID_BASE {
            self.added_index(id).map(|i| &self.added[i])
        } else if self.removed.contains(&id) {
            None
        } else {
            self.base.get(id)
        }
    }
}

/// Maximal run of same-net, same-layer track segments between fixed points
/// (vias, branches, dead ends).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    pub ids: Vec<ItemId>,
    pub path: Vec<Pt>,
    pub width: Coord,
    pub net: NetId,
    pub layer: LayerId,
}

impl Chain {
    /// A segment of this chain's net / width / layer.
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

/// Live items of the overlay touching point `p` on `layer` with `net` (tracks by endpoint, vias by centre).
fn at_point(ov: &Overlay, p: Pt, layer: LayerId, net: NetId) -> Vec<ItemId> {
    ov.query_bbox(&BBox::of_points(p, p))
        .into_iter()
        .filter(|id| {
            let it = ov.get(*id).unwrap();
            it.net == net
                && it.on_layer(layer)
                && match it.shape {
                    Shape::Track { a, b, .. } => a == p || b == p,
                    Shape::Via { p: q, .. } => q == p,
                    Shape::Poly { .. } => false,
                }
        })
        .collect()
}

/// Build the chain containing track `id`. `None` if `id` is not a movable track.
pub fn chain_of(ov: &Overlay, id: ItemId) -> Option<Chain> {
    let it = ov.get(id)?;
    let Shape::Track { width, .. } = it.shape else {
        return None;
    };
    chain_walk(ov, id, width, &|_, nw| nw == width)
}

/// [`chain_of`] for length tuning: the walk also continues over the chord items of imported
/// arcs ([`crate::model`]: chords at the arc's width + 2 × chord tolerance, item id ≠ origin
/// id) whose arc has the chain's track width, so a tune chain spans track – arc – track
/// corners. The chain's width is the track width (started on a chord: its width − 2 tol).
/// Returns the chain and its original arc chords ([`crate::reround::chord_key`]) with the
/// length their arc adds over the chord (arc length − chord length; the tuner measures the
/// copper as the arc, see [`crate::tune::TuneSession`]).
pub fn tune_chain_of(
    world: &World,
    id: ItemId,
) -> Option<(Chain, BTreeMap<crate::reround::ChordKey, f64>)> {
    let ov = Overlay::new(world);
    let it = ov.get(id)?;
    let Shape::Track { width, .. } = it.shape else {
        return None;
    };
    let grow = 2 * crate::model::arc_tolerance();
    let is_chord = |i: ItemId| world.origin(i).is_some_and(|o| o.0 != i);
    let w = if is_chord(id) && width > grow {
        width - grow
    } else {
        width
    };
    let accept = |nid: ItemId, nw: Coord| nw == w || (nw == w + grow && is_chord(nid));
    if !accept(id, width) {
        return None;
    }
    let mut chain = chain_walk(&ov, id, w, &accept)?;
    // chord runs per imported arc (consecutive chain segments of one origin)
    let origin_at = |k: usize| {
        let i = chain.ids[k];
        match ov.get(i).map(|x| &x.shape) {
            Some(Shape::Track { width: iw, .. }) if *iw == w + grow && is_chord(i) => {
                world.origin(i)
            }
            _ => None,
        }
    };
    let mut chords = BTreeMap::new();
    let mut k = 0;
    while k < chain.ids.len() {
        let Some(o) = origin_at(k) else {
            k += 1;
            continue;
        };
        let mut j = k;
        while j + 1 < chain.ids.len() && origin_at(j + 1) == Some(o) {
            j += 1;
        }
        // the arc's circle through the run's end and middle vertices; a chord counts as the
        // arc length over it (2 r asin(c / 2r)), its excess over the chord is recorded
        let pts = &chain.path[k..=j + 1];
        let r = crate::reround::circumradius(pts[0], pts[pts.len() / 2], pts[pts.len() - 1]);
        for q in k..=j {
            let (a, b) = (chain.path[q], chain.path[q + 1]);
            let c = a.dist(b);
            let excess = match r {
                Some(r) if r > 0.0 => 2.0 * r * (c / (2.0 * r)).min(1.0).asin() - c,
                _ => 0.0,
            };
            chords.insert(crate::reround::chord_key(a, b), excess.max(0.0));
        }
        k = j + 1;
    }
    chain.width = w;
    Some((chain, chords))
}

/// The chain walk behind [`chain_of`] / [`tune_chain_of`]: from track `id` over unlocked
/// same-net, same-layer tracks meeting end to end at degree-2 points that `accept`
/// (item id, width); the chain gets `width`.
fn chain_walk(
    ov: &Overlay,
    id: ItemId,
    width: Coord,
    accept: &dyn Fn(ItemId, Coord) -> bool,
) -> Option<Chain> {
    let it = ov.get(id)?;
    let Shape::Track { a, b, layer, .. } = it.shape else {
        return None;
    };
    if it.locked {
        return None;
    }
    let net = it.net;
    let mut ids = VecDeque::from([id]);
    let mut path = VecDeque::from([a, b]);
    let mut seen = BTreeSet::from([id]);
    for forward in [true, false] {
        loop {
            let (end, last) = if forward {
                (*path.back().unwrap(), *ids.back().unwrap())
            } else {
                (path[0], ids[0])
            };
            let here = at_point(ov, end, layer, net);
            let others: Vec<ItemId> = here.into_iter().filter(|x| *x != last).collect();
            if others.len() != 1 {
                break;
            }
            let nid = others[0];
            let n = ov.get(nid).unwrap();
            let Shape::Track {
                a: na,
                b: nb,
                width: nw,
                ..
            } = n.shape
            else {
                break;
            };
            if n.locked || !accept(nid, nw) || seen.contains(&nid) {
                break;
            }
            seen.insert(nid);
            let far = if na == end { nb } else { na };
            if forward {
                ids.push_back(nid);
                path.push_back(far);
            } else {
                ids.push_front(nid);
                path.push_front(far);
            }
        }
    }
    Some(Chain {
        ids: ids.into(),
        path: path.into(),
        width,
        net,
        layer,
    })
}

/// Outline vertex tag: which end cap (if any) a vertex belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    None,
    Start,
    End,
}

/// Closed CCW outline containing `polyline ⊕ disc(d)`: right-hand offset forward, octagonal end
/// cap, left-hand offset backward, octagonal start cap. Convex corners are mitred (≤ 90° turn)
/// or squared (sharper); concave corners use the offset-line intersection.
pub fn outline(polyline: &[Pt], d: Coord) -> (Vec<Pt>, Vec<Cap>) {
    let mut p: Vec<Pt> = polyline.to_vec();
    simplify(&mut p);
    let n = p.len().max(2) - 1;
    outline_var(&p, &vec![d; n])
}

/// The offset outline of [`outline_var`] before [`remove_loops`] (f64 vertices, cap tags).
fn outline_raw(p: &[Pt], ds: &[Coord]) -> (Vec<(f64, f64)>, Vec<Cap>) {
    let mut p: Vec<Pt> = p.to_vec();
    if p.len() == 1 {
        p.push(p[0]);
    }
    assert_eq!(ds.len(), p.len() - 1);
    let ds: Vec<f64> = ds.iter().map(|d| *d as f64).collect();
    let k = std::f64::consts::SQRT_2 - 1.0;
    let dirs: Vec<(f64, f64)> = p
        .windows(2)
        .map(|w| {
            let (dx, dy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
            let l = (dx * dx + dy * dy).sqrt();
            if l == 0.0 {
                (1.0, 0.0)
            } else {
                (dx / l, dy / l)
            }
        })
        .collect();
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let mut caps: Vec<Cap> = Vec::new();
    // One side, forward along `p` on the right-hand side, then the cap at the far end.
    let side = |pts: &mut Vec<(f64, f64)>,
                caps: &mut Vec<Cap>,
                p: &[Pt],
                dirs: &[(f64, f64)],
                ds: &[f64]| {
        let nr = |u: (f64, f64)| (u.1, -u.0); // right normal
        for i in 0..dirs.len() {
            let (u, d) = (dirs[i], ds[i]);
            let nn = nr(u);
            let (ax, ay) = (p[i].x as f64, p[i].y as f64);
            if i > 0 {
                let (up, dp) = (dirs[i - 1], ds[i - 1]);
                let np = nr(up);
                let cross = up.0 * u.1 - up.1 * u.0; // >0 left turn ⇒ right side is convex
                let dot = up.0 * u.0 + up.1 * u.1;
                if cross > 1e-12 && dot < 0.0 {
                    pts.push((ax + dp * (np.0 + up.0), ay + dp * (np.1 + up.1)));
                    caps.push(Cap::None);
                    pts.push((ax + d * (nn.0 - u.0), ay + d * (nn.1 - u.1)));
                } else if cross.abs() > 1e-12 {
                    // intersection of offset lines np·x = dp and nn·x = d (relative to the vertex)
                    let det = np.0 * nn.1 - np.1 * nn.0;
                    let x = (dp * nn.1 - d * np.1) / det;
                    let y = (np.0 * d - nn.0 * dp) / det;
                    if x * x + y * y <= 9.0 * dp.max(d) * dp.max(d) {
                        pts.push((ax + x, ay + y));
                    } else {
                        // near-parallel: bevel instead of a far-away mitre point
                        pts.push((ax + dp * np.0, ay + dp * np.1));
                        caps.push(Cap::None);
                        pts.push((ax + d * nn.0, ay + d * nn.1));
                    }
                } else {
                    pts.push((ax + dp * np.0, ay + dp * np.1));
                    caps.push(Cap::None);
                    pts.push((ax + d * nn.0, ay + d * nn.1));
                }
            } else {
                pts.push((ax + d * nn.0, ay + d * nn.1));
            }
            caps.push(Cap::None);
        }
        let u = *dirs.last().unwrap();
        let d = *ds.last().unwrap();
        let c = d * k;
        let nn = nr(u);
        let (bx, by) = (p.last().unwrap().x as f64, p.last().unwrap().y as f64);
        pts.push((bx + d * nn.0, by + d * nn.1));
        caps.push(Cap::None);
        // cap: right → left through the regular octagon around the end point
        for (a, b) in [(d, c), (c, d), (-c, d), (-d, c)] {
            pts.push((bx + a * nn.0 + b * u.0, by + a * nn.1 + b * u.1));
            caps.push(Cap::End);
        }
    };
    side(&mut pts, &mut caps, &p, &dirs, &ds);
    let mut rp = p.clone();
    rp.reverse();
    let rdirs: Vec<(f64, f64)> = dirs.iter().rev().map(|u| (-u.0, -u.1)).collect();
    let rds: Vec<f64> = ds.iter().rev().copied().collect();
    let mut caps2 = Vec::new();
    side(&mut pts, &mut caps2, &rp, &rdirs, &rds);
    caps.extend(
        caps2
            .into_iter()
            .map(|c| if c == Cap::End { Cap::Start } else { c }),
    );
    debug_assert_eq!(pts.len(), caps.len());
    (pts, caps)
}

/// [`outline`] with a per-segment offset distance `ds[i]` (segment i = `p[i]..p[i+1]`); the
/// start / end caps use the first / last distance. `p` must be simplified; a single point is
/// allowed (`ds.len() == 1`).
pub fn outline_var(p: &[Pt], ds: &[Coord]) -> (Vec<Pt>, Vec<Cap>) {
    let (pts, caps) = outline_raw(p, ds);
    let (pts, caps) = remove_loops(pts, caps);
    let mut out: Vec<Pt> = Vec::with_capacity(pts.len());
    let mut oc: Vec<Cap> = Vec::with_capacity(pts.len());
    for (q, cap) in pts.into_iter().zip(caps) {
        let q = Pt::new(q.0.round() as Coord, q.1.round() as Coord);
        if out.last() == Some(&q) {
            continue;
        }
        out.push(q);
        oc.push(cap);
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
        oc.pop();
    }
    (out, oc)
}

/// Cut the small inverted loops ("bow ties") that the offset construction leaves on the
/// concave side of segments shorter than their corners' offset retreat (`d·tan(θ/2)` per
/// corner): where two non-adjacent edges cross, the shorter vertex run between them is replaced
/// by the crossing point. The cut run's strongest cap tag is kept (Start > End > None), so
/// forbidden caps stay visible to the walk.
fn remove_loops(mut pts: Vec<(f64, f64)>, mut caps: Vec<Cap>) -> (Vec<(f64, f64)>, Vec<Cap>) {
    let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)| {
        let r = (b.0 - a.0, b.1 - a.1);
        let q = (d.0 - c.0, d.1 - c.1);
        let den = r.0 * q.1 - r.1 * q.0;
        if den.abs() < 1e-9 {
            return None;
        }
        let t = ((c.0 - a.0) * q.1 - (c.1 - a.1) * q.0) / den;
        let u = ((c.0 - a.0) * r.1 - (c.1 - a.1) * r.0) / den;
        let e = 1e-9;
        (t > e && t < 1.0 - e && u > e && u < 1.0 - e).then_some((a.0 + t * r.0, a.1 + t * r.1))
    };
    let rank = |c: Cap| match c {
        Cap::Start => 2,
        Cap::End => 1,
        Cap::None => 0,
    };
    // run 89: the crossing scan resumes where a cut can have made a new crossing instead of at
    // vertex 0 – the same first crossing (pairs that end before the changed vertices were
    // checked clean and are unchanged), without the quadratic restarts on meander outlines
    // (≈ 1.2 ms per outline of a 190-segment tuned pair, several outlines per shove)
    let mut resume = 0usize;
    'outer: loop {
        let n = pts.len();
        if n < 4 {
            break;
        }
        if n < 20 {
            resume = 0; // the span limit n / 2 shrinks with n: rescan small outlines whole
        }
        // spikes: a vertex where the outline doubles back on itself (collinear, opposite)
        for i in 0..n {
            let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
            let cr = u.0 * v.1 - u.1 * v.0;
            let dt = u.0 * v.0 + u.1 * v.1;
            let scale = (u.0.hypot(u.1) * v.0.hypot(v.1)).max(1e-9);
            if dt < 0.0 && cr.abs() / scale < 1e-6 {
                let cap = caps[i];
                pts.remove(i);
                caps.remove(i);
                // keep the tag on the neighbour that now forms the corner
                let k = i % pts.len();
                if rank(cap) > rank(caps[k]) {
                    caps[k] = cap;
                }
                // vertices before i - 1 unchanged (i = 0 shifts them all)
                resume = if i == 0 {
                    0
                } else {
                    resume.min(i.saturating_sub(10))
                };
                continue 'outer;
            }
        }
        // short runs only: the inverted loops span a few vertices
        let max_span = (n / 2).min(8);
        for i in resume.min(n)..n {
            for span in 2..=max_span {
                let j = i + span; // edge j..j+1 against edge i..i+1, run = i+1 ..= j
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                let (c, d) = (pts[j % n], pts[(j + 1) % n]);
                if let Some(x) = cross(a, b, c, d) {
                    let run: Vec<usize> = (i + 1..=j).map(|k| k % n).collect();
                    let cap = run
                        .iter()
                        .map(|&k| caps[k])
                        .max_by_key(|c| rank(*c))
                        .unwrap_or(Cap::None);
                    let keep: Vec<usize> = (0..n).filter(|k| !run.contains(k)).collect();
                    let mut np = Vec::with_capacity(keep.len() + 1);
                    let mut nc = Vec::with_capacity(keep.len() + 1);
                    for &k in &keep {
                        np.push(pts[k]);
                        nc.push(caps[k]);
                        if k == i {
                            np.push(x); // the crossing replaces the run after vertex i
                            nc.push(cap);
                        }
                    }
                    pts = np;
                    caps = nc;
                    // vertices 0..=i unchanged unless the run wrapped past the last vertex
                    resume = if j >= n {
                        0
                    } else {
                        i.saturating_sub(max_span + 2)
                    };
                    continue 'outer;
                }
            }
        }
        break;
    }
    (pts, caps)
}

/// Parameter t ∈ [0, 1] on `a`–`b` of the closest approach to segment `c`–`d` (the crossing
/// if they cross).
fn closest_param(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    if let Some((t, _)) = seg_intersection_t(a, b, c, d) {
        return t;
    }
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let l2 = dx * dx + dy * dy;
    if l2 == 0.0 {
        return 0.0;
    }
    let proj = |q: Pt| (((q.x - a.x) as f64 * dx + (q.y - a.y) as f64 * dy) / l2).clamp(0.0, 1.0);
    let at = |t: f64| (a.x as f64 + t * dx, a.y as f64 + t * dy);
    let d2 = |t: f64, q: Pt| {
        let (x, y) = at(t);
        (x - q.x as f64).powi(2) + (y - q.y as f64).powi(2)
    };
    let mut best = (f64::INFINITY, 0.0);
    for (t, q) in [(proj(c), c), (proj(d), d)] {
        let e = d2(t, q);
        if e < best.0 {
            best = (e, t);
        }
    }
    for t in [0.0, 1.0] {
        let (x, y) = at(t);
        let e = crate::geom::dist_point_seg(Pt::new(x as Coord, y as Coord), c, d).powi(2);
        if e < best.0 {
            best = (e, t);
        }
    }
    best.1
}

/// Crossing-number point-in-polygon; boundary counts as outside.
pub fn polygon_contains(poly: &[Pt], q: Pt) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if orient(a, b, q) == 0
            && q.x >= a.x.min(b.x)
            && q.x <= a.x.max(b.x)
            && q.y >= a.y.min(b.y)
            && q.y <= a.y.max(b.y)
        {
            return false;
        }
        if (a.y > q.y) != (b.y > q.y) {
            let o = orient(a, b, q);
            if (b.y > a.y) == (o > 0) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Re-route `path` around closed polygon `poly` (with cap tags), between its first entry and
/// last exit, in the direction that does not pass a cap in `forbidden`. Shorter of the allowed
/// directions. `None` if an endpoint is inside or both directions are forbidden.
type Hit = (usize, f64, usize, f64);

fn walk_outline(path: &[Pt], poly: &[Pt], caps: &[Cap], forbidden: &[Cap]) -> Option<Vec<Pt>> {
    walk_outline_with(path, poly, caps, forbidden, None)
}

/// [`walk_outline`]; when the single walk from the first entry to the last exit passes a
/// forbidden cap, every inside interval is walked on its own – only those whose victim
/// segments `collides` with the pusher (all when `None`); the others stay as they are (a
/// victim grazing the outline's margin at exactly the clearance).
fn walk_outline_with(
    path: &[Pt],
    poly: &[Pt],
    caps: &[Cap],
    forbidden: &[Cap],
    collides: Option<&dyn Fn(Pt, Pt) -> bool>,
) -> Option<Vec<Pt>> {
    if polygon_contains(poly, path[0]) || polygon_contains(poly, *path.last().unwrap()) {
        return None;
    }
    let n = poly.len();
    let mut hits: Vec<Hit> = Vec::new();
    for (si, w) in path.windows(2).enumerate() {
        for e in 0..n {
            if let Some((t, u)) = seg_intersection_t(w[0], w[1], poly[e], poly[(e + 1) % n]) {
                hits.push((si, t, e, u));
            }
        }
    }
    if hits.len() < 2 {
        return Some(path.to_vec());
    }
    hits.sort_by(|a, b| {
        (a.0 as f64 + a.1)
            .total_cmp(&(b.0 as f64 + b.1))
            .then(a.2.cmp(&b.2))
    });
    let (en, ex) = (hits[0], *hits.last().unwrap());
    if let Some(mid) = walk_interval(path, poly, caps, forbidden, en, ex, 0.0) {
        let mut p: Vec<Pt> = path[..=en.0].to_vec();
        p.extend(mid);
        p.extend_from_slice(&path[ex.0 + 1..]);
        simplify(&mut p);
        return Some(p);
    }
    // run 54: the victim passes through the outline more than once (e.g. both arms of a
    // track wrapped around an anchored pusher): every inside interval is walked on its own
    let at = |h: &Hit| lerp(path[h.0], path[h.0 + 1], h.1);
    let param = |h: &Hit| h.0 as f64 + h.1;
    let mut uniq: Vec<Hit> = Vec::new();
    for h in hits {
        if uniq.last().is_none_or(|l| at(l).dist(at(&h)) > 2.0) {
            uniq.push(h);
        }
    }
    let point_at_param = |s: f64| {
        let i = (s.floor() as usize).min(path.len() - 2);
        lerp(path[i], path[i + 1], s - i as f64)
    };
    let mut intervals: Vec<(Hit, Hit)> = Vec::new();
    let mut open: Option<Hit> = None;
    for k in 0..uniq.len().saturating_sub(1) {
        let inside = polygon_contains(
            poly,
            point_at_param((param(&uniq[k]) + param(&uniq[k + 1])) / 2.0),
        );
        match (inside, open) {
            (true, None) => open = Some(uniq[k]),
            (false, Some(o)) => {
                intervals.push((o, uniq[k]));
                open = None;
            }
            _ => {}
        }
    }
    if let Some(o) = open {
        intervals.push((o, *uniq.last().unwrap()));
    }
    if let Some(f) = collides {
        intervals.retain(|(en, ex)| path[en.0..=ex.0 + 1].windows(2).any(|w| f(w[0], w[1])));
    }
    if intervals.is_empty() || (intervals.len() == 1 && collides.is_none()) {
        return None;
    }
    let mut p: Vec<Pt> = Vec::new();
    let mut from = 0;
    for &(en, ex) in &intervals {
        if en.0 + 1 < from {
            return None; // two intervals on one segment: not walked separately
        }
        // a victim at exactly the clearance enters the outline's margin through a cap edge,
        // next to the cap vertex: passing such a vertex is no walk around the anchored end
        let mid = walk_interval(path, poly, caps, forbidden, en, ex, 0.0).or_else(|| {
            walk_interval(
                path,
                poly,
                caps,
                forbidden,
                en,
                ex,
                (4 * HULL_MARGIN + 2) as f64,
            )
        })?;
        p.extend_from_slice(&path[from..=en.0]);
        p.extend(mid);
        from = ex.0 + 1;
    }
    p.extend_from_slice(&path[from..]);
    simplify(&mut p);
    Some(p)
}

/// The walked middle of one entry–exit interval (entry point, outline vertices, exit point,
/// dips bridged), the shorter allowed direction; `None` when both pass a forbidden cap (one
/// within `slack` of the victim's entry or exit segment does not count).
fn walk_interval(
    path: &[Pt],
    poly: &[Pt],
    caps: &[Cap],
    forbidden: &[Cap],
    en: Hit,
    ex: Hit,
    slack: f64,
) -> Option<Vec<Pt>> {
    let near = |q: Pt| {
        slack > 0.0
            && [en.0, ex.0]
                .iter()
                .any(|&k| crate::geom::dist_point_seg(q, path[k], path[k + 1]) <= slack)
    };
    let n = poly.len();
    let entry = lerp(path[en.0], path[en.0 + 1], en.1);
    let exitp = lerp(path[ex.0], path[ex.0 + 1], ex.1);
    let mut best: Option<(f64, Vec<Pt>)> = None;
    for ccw in [true, false] {
        let idx: Vec<usize> = if ccw {
            let mut k = (ex.2 + n - en.2) % n;
            if k == 0 && ex.3 < en.3 {
                k = n;
            }
            (1..=k).map(|j| (en.2 + j) % n).collect()
        } else {
            let mut k = (en.2 + n - ex.2) % n;
            if k == 0 && ex.3 > en.3 {
                k = n;
            }
            (0..k).map(|j| (en.2 + n - j) % n).collect()
        };
        if idx
            .iter()
            .any(|&i| forbidden.contains(&caps[i]) && !near(poly[i]))
        {
            continue;
        }
        let mut walked: Vec<Pt> = vec![entry];
        walked.extend(idx.iter().map(|&i| poly[i]));
        walked.push(exitp);
        let mid = bridge_dips(
            &walked,
            (path[en.0], path[en.0 + 1]),
            (path[ex.0], path[ex.0 + 1]),
            poly,
        );
        let mut full = vec![path[en.0]];
        full.extend_from_slice(&mid);
        full.push(path[ex.0 + 1]);
        let len = path_length(&full);
        if best.as_ref().is_none_or(|(b, _)| len < *b) {
            best = Some((len, mid));
        }
    }
    best.map(|(_, m)| m)
}

/// Bridge the dips of a walked stretch (run 17): a victim walked around a pusher with several
/// bumps (a meander, a comb of stubs) between its first entry and last exit follows the outline
/// down into every gap between the bumps; each moved chain then pushes the next one into the
/// same gaps, and the cascade of narrow folds produces sharp spikes in the outlines of the
/// moved chains (found with shoving meanders: three bus tracks over two bumps). When the
/// victim's entry and exit segments lie on one line, two walked vertices at the same height
/// over that line (±2 units) are joined straight – parallel to the victim's own direction, so
/// an octilinear victim stays octilinear – if the bridge runs forward and stays outside the
/// outline (no proper crossing with an outline edge, midpoint outside). Greedy from the entry,
/// farthest vertex first; deterministic.
fn bridge_dips(walked: &[Pt], seg_in: (Pt, Pt), seg_out: (Pt, Pt), poly: &[Pt]) -> Vec<Pt> {
    let k = walked.len();
    let (a, b) = seg_in;
    let l = a.dist(b);
    if k < 4 || l == 0.0 {
        return walked.to_vec();
    }
    let u = ((b.x - a.x) as f64 / l, (b.y - a.y) as f64 / l);
    let h = |q: Pt| u.0 * (q.y - a.y) as f64 - u.1 * (q.x - a.x) as f64;
    let along = |q: Pt| u.0 * (q.x - a.x) as f64 + u.1 * (q.y - a.y) as f64;
    // entry and exit on the same straight line of the victim
    if h(seg_out.0).abs() > 2.0 || h(seg_out.1).abs() > 2.0 {
        return walked.to_vec();
    }
    let n = poly.len();
    // outside the outline: split the bridge at every point it meets the outline (crossings
    // and touches – a bridge may pass exactly through outline vertices) and test the midpoint
    // of every piece
    let clear = |p: Pt, q: Pt| {
        let mut ts = vec![0.0, 1.0];
        for e in 0..n {
            let (c, d) = (poly[e], poly[(e + 1) % n]);
            if let Some((t, _)) = crate::geom::seg_intersection_t(p, q, c, d) {
                ts.push(t);
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.windows(2).all(|w| {
            w[1] - w[0] < 1e-12
                || !polygon_contains(poly, crate::geom::lerp(p, q, (w[0] + w[1]) / 2.0))
        })
    };
    let mut out = vec![walked[0]];
    let mut i = 0;
    while i + 1 < k {
        let wi = *out.last().unwrap();
        let mut jump = None;
        for j in (i + 2..k).rev() {
            let wj = walked[j];
            if (h(wj) - h(wi)).abs() > 2.0 || along(wj) <= along(wi) {
                continue;
            }
            // land exactly on the line through `wi` parallel to the victim
            let t = along(wj) - along(wi);
            let q = Pt::new(
                (wi.x as f64 + u.0 * t).round() as Coord,
                (wi.y as f64 + u.1 * t).round() as Coord,
            );
            if clear(wi, q) {
                jump = Some((j, q));
                break;
            }
        }
        match jump {
            Some((j, q)) => {
                out.push(q);
                i = j;
            }
            None => {
                i += 1;
                out.push(walked[i]);
            }
        }
    }
    out
}

fn octilinear(a: Pt, b: Pt) -> bool {
    let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    dx == 0 || dy == 0 || dx == dy
}

/// Corner cutting for a shoved chain (fixed ends) in 45° style – see [`optimize_path_mode`].
pub fn optimize_path(path: &[Pt], clean: &dyn Fn(Pt, Pt) -> bool) -> Vec<Pt> {
    optimize_path_mode(
        path,
        crate::line::CornerMode::Mitred45 {
            diagonal_first: false,
        },
        clean,
    )
}

/// Corner cutting with fixed ends: from each vertex, replace the longest run of up to 6
/// following legs by the shortest clean candidate when it is shorter. Candidates follow the
/// corner mode: the straight segment if the mode allows its direction (any angle; octilinear
/// for 45°; axis-parallel for 90°), else the mode's two-leg shapes in both orders.
/// `clean(a, b)` tests one new segment against everything else. Deterministic; O(6·n) tests.
pub fn optimize_path_mode(
    path: &[Pt],
    mode: crate::line::CornerMode,
    clean: &dyn Fn(Pt, Pt) -> bool,
) -> Vec<Pt> {
    use crate::line::{shape, CornerMode};
    let straight_ok = |a: Pt, b: Pt| match mode {
        CornerMode::AnyAngle => true,
        CornerMode::Mitred45 { .. } => octilinear(a, b),
        CornerMode::Ortho90 { .. } => a.x == b.x || a.y == b.y,
    };
    let variants: Vec<CornerMode> = match mode {
        CornerMode::AnyAngle => Vec::new(),
        CornerMode::Mitred45 { .. } => vec![
            CornerMode::Mitred45 {
                diagonal_first: false,
            },
            CornerMode::Mitred45 {
                diagonal_first: true,
            },
        ],
        CornerMode::Ortho90 { .. } => vec![
            CornerMode::Ortho90 { x_first: true },
            CornerMode::Ortho90 { x_first: false },
        ],
    };
    let mut p = path.to_vec();
    simplify(&mut p);
    let mut i = 0;
    while i + 2 < p.len() {
        let mut done = false;
        for j in ((i + 2)..=(i + 6).min(p.len() - 1)).rev() {
            let (a, b) = (p[i], p[j]);
            let old = path_length(&p[i..=j]);
            let mut cands: Vec<Vec<Pt>> = Vec::new();
            if straight_ok(a, b) {
                cands.push(vec![a, b]);
            } else {
                for &m in &variants {
                    cands.push(shape(a, b, m));
                }
            }
            let best = cands
                .into_iter()
                .filter(|c| path_length(c) + 1.0 < old)
                .filter(|c| c.windows(2).all(|w| clean(w[0], w[1])))
                .min_by(|x, y| path_length(x).total_cmp(&path_length(y)));
            if let Some(c) = best {
                p.splice(i..=j, c);
                simplify(&mut p);
                done = true;
                break;
            }
        }
        if !done {
            i += 1;
        }
    }
    p
}

thread_local! {
    static SHOVE_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static OUTLINE_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Pusher outline construction on this thread so far, in [`shove_work`] units (run 90: one
/// unit per [`OUTLINE_VERTS_PER_WORK`] vertices built). Only [`ShoveSettings::max_work`] sees
/// it; the frame and effort accounting of drags and tunes stays on [`shove_work`].
fn outline_work() -> u64 {
    OUTLINE_WORK.with(|w| w.get())
}

/// Pusher segments examined by shoves on this thread so far (one collision query each per
/// pusher step) – a count, not a clock: the tuning shove stage charges its attempts by it
/// (run 82, [`crate::tune::EffortKind::ShoveWork`]). Deterministic for the same input.
pub fn shove_work() -> u64 {
    SHOVE_WORK.with(|w| w.get())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShoveSettings {
    /// Max number of distinct chains moved.
    pub max_chains: usize,
    /// Max pusher steps (guards ping-pong).
    pub max_steps: usize,
    /// Tidy every moved chain after the shove: corner cutting with 45° shapes / straight
    /// octilinear segments where the result is clean and shorter (see [`optimize_path`]).
    pub optimize: bool,
    /// With `optimize`: re-place junctions moved by an end shove at the point with the
    /// shortest total branch length (see `retidy_junction`).
    pub retidy_junctions: bool,
    /// Max pusher segments examined ([`shove_work`]) by one shove; past it the shove fails
    /// with [`ShoveError::TooMany`] (run 88: one atomic shove of a hostile pair drag examined
    /// 50 000 segments, ≈ 100 ms). Unlimited by default; the drag sets
    /// [`crate::drag::DragSettings::attempt_work_cap`].
    pub max_work: u64,
}

impl Default for ShoveSettings {
    fn default() -> Self {
        ShoveSettings {
            max_chains: 64,
            max_steps: 4096,
            optimize: true,
            retidy_junctions: true,
            max_work: u64::MAX,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShoveError {
    /// A locked item or via is in the way (via shove not implemented yet).
    HitFixed(ItemId),
    /// A chain cannot be moved around the pusher (endpoint inside, or topologically blocked).
    Unresolvable(ItemId),
    TooMany,
    /// Final verification found a remaining violation.
    NotClean(ItemId, ItemId),
}

/// Shove diagnostics of one preview (for the editor's status bar).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShoveStats {
    /// Chains (tracks / vias) moved by the shove.
    pub moved_chains: usize,
    /// Junctions re-placed by the re-tidy after an end shove.
    pub retidied: usize,
    /// Pusher examinations performed (effort indicator).
    pub steps: usize,
}

impl ShoveStats {
    /// Combine the stats of two shoves of one preview (e.g. both members of a pair, or the
    /// steps of an incremental push): chains and junctions as the larger count (a chain moved
    /// by both is one chain on the board), effort summed.
    pub fn merge(self, o: ShoveStats) -> ShoveStats {
        ShoveStats {
            moved_chains: self.moved_chains.max(o.moved_chains),
            retidied: self.retidied.max(o.retidied),
            steps: self.steps + o.steps,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShoveResult {
    /// Base items replaced by the shove (ascending).
    pub removed: Vec<ItemId>,
    /// New geometry of the moved chains (ids 0).
    pub added: Vec<Item>,
    pub moved_chains: usize,
    /// Pusher examinations / chain walks performed (diagnostics).
    pub steps: usize,
    pub walks: usize,
    /// Junctions moved by an end shove that the tidy re-placed (diagnostics).
    pub retidied: usize,
}

impl ShoveResult {
    pub fn stats(&self) -> ShoveStats {
        ShoveStats {
            moved_chains: self.moved_chains,
            retidied: self.retidied,
            steps: self.steps,
        }
    }
}

#[derive(Clone)]
struct Pusher {
    ids: Vec<ItemId>,
    path: Vec<Pt>,
    width: Coord,
    net: NetId,
    layer: LayerId,
    /// Ends of the pusher that are attached to fixed copper and must not be passed around.
    forbidden: Vec<Cap>,
    /// Via at the end of the path (head only): widens the tip on `layer`, and is the whole
    /// pusher on the via's other layers.
    via: Option<ViaSpec>,
    /// Via discs on `layer` (head only, see [`Head::discs`]): segments near them get the via
    /// offset.
    discs: Vec<(Pt, Coord)>,
}

/// Outline of pusher `pu` as seen by a victim on `layer`; `d` = offset for the pusher's track
/// width, `extra` = clearance + victim half width + margin (offset = extra + via radius).
/// Outlines built in one shove, by (pusher ids, layer, offsets) – run 89: the victims of one
/// pusher and an end shove's branches asked for the same outline of a long tuned head
/// several times (≈ 0.3 ms each at 200 segments). Overlay ids are never reused within a shove,
/// so the ids name the pusher's geometry.
type OutlineKey = (Vec<ItemId>, LayerId, Coord, Coord);
type PolyCaps = (Vec<Pt>, Vec<Cap>);
#[derive(Default)]
struct OutlineCache(std::cell::RefCell<Vec<(OutlineKey, PolyCaps)>>);

impl OutlineCache {
    fn get(&self, pu: &Pusher, layer: LayerId, d: Coord, extra: Coord) -> (Vec<Pt>, Vec<Cap>) {
        let key = (pu.ids.clone(), layer, d, extra);
        if let Some((_, v)) = self.0.borrow().iter().find(|(k, _)| *k == key) {
            crate::prof::count("shove.outline_hit", 1.0);
            return v.clone();
        }
        let v = pusher_outline(pu, layer, d, extra);
        // run 90: an outline costs ≈ 0.4 µs per vertex, a work unit ≈ 2.2 µs – charged so that
        // `max_work` bounds wall time on long (tuned, via-pair) pushers too
        let units = v.0.len() as u64 / OUTLINE_VERTS_PER_WORK;
        OUTLINE_WORK.with(|w| w.set(w.get() + units));
        let mut c = self.0.borrow_mut();
        if c.len() >= 16 {
            c.remove(0);
        }
        c.push((key, v.clone()));
        v
    }
}

/// Outline vertices built per [`shove_work`] unit (run 90).
const OUTLINE_VERTS_PER_WORK: u64 = 5;

fn pusher_outline(pu: &Pusher, layer: LayerId, d: Coord, extra: Coord) -> (Vec<Pt>, Vec<Cap>) {
    if pu.via.is_none() && !pu.discs.is_empty() && pu.path.len() >= 2 {
        // every segment passing within a disc's offset of its centre gets that offset
        let ds: Vec<Coord> = pu
            .path
            .windows(2)
            .map(|w| {
                pu.discs.iter().fold(d.max(0), |acc, &(c, dia)| {
                    let dv = extra + dia / 2;
                    if crate::geom::dist_point_seg(c, w[0], w[1]) <= dv as f64 {
                        acc.max(dv)
                    } else {
                        acc
                    }
                })
            })
            .collect();
        return outline_var(&pu.path, &ds);
    }
    let Some(v) = pu.via else {
        return outline(&pu.path, d);
    };
    let dv = extra + v.diameter / 2;
    if layer != pu.layer || pu.path.len() < 2 {
        let (o, mut c) = outline_var(&[v.at], &[dv]);
        c.fill(Cap::None); // lone via: no attached ends
        return (o, c);
    }
    // segments within one via radius of the tip get the via offset, so the via disc is covered
    let n = pu.path.len() - 1;
    let mut ds = vec![d.max(0); n];
    let mut acc = 0.0;
    for i in (0..n).rev() {
        ds[i] = dv.max(d);
        acc += pu.path[i].dist(pu.path[i + 1]);
        if acc >= dv as f64 {
            break;
        }
    }
    outline_var(&pu.path, &ds)
}

/// Replace `chain` (current overlay ids) by `new_path`; keeps the `moved` bookkeeping (one entry
/// per original chain) and records removed base ids. Returns the new overlay ids.
fn replace_chain(
    ov: &mut Overlay,
    owner: &mut BTreeMap<ItemId, usize>,
    moved: &mut Vec<Chain>,
    removed_base: &mut BTreeSet<ItemId>,
    chain: &Chain,
    new_path: Vec<Pt>,
) -> Vec<ItemId> {
    let ci = match chain.ids.iter().find_map(|id| owner.get(id)).copied() {
        Some(ci) => ci,
        None => {
            moved.push(chain.clone());
            moved.len() - 1
        }
    };
    for id in &chain.ids {
        ov.remove(*id);
        owner.remove(id);
        if *id < TMP_ID_BASE {
            removed_base.insert(*id);
        }
    }
    let ids: Vec<ItemId> = new_path
        .windows(2)
        .map(|w| ov.add(chain.segment(w[0], w[1])))
        .collect();
    for id in &ids {
        owner.insert(*id, ci);
    }
    moved[ci] = Chain {
        ids: ids.clone(),
        path: new_path,
        ..chain.clone()
    };
    ids
}

/// Nearest point just outside the closed CCW outline `poly` from `q` (inside), not on an edge
/// touching a forbidden cap. `None` if there is no allowed edge.
fn push_out(poly: &[Pt], caps: &[Cap], forbidden: &[Cap], q: Pt) -> Option<Pt> {
    let n = poly.len();
    let mut best: Option<(f64, Pt)> = None;
    for i in 0..n {
        let j = (i + 1) % n;
        if forbidden.contains(&caps[i]) || forbidden.contains(&caps[j]) {
            continue;
        }
        let (a, b) = (poly[i], poly[j]);
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let l2 = dx * dx + dy * dy;
        if l2 == 0.0 {
            continue;
        }
        let t = ((((q.x - a.x) as f64) * dx + ((q.y - a.y) as f64) * dy) / l2).clamp(0.0, 1.0);
        let (px, py) = (a.x as f64 + t * dx, a.y as f64 + t * dy);
        // outward normal of a CCW edge: (dy, −dx)
        let l = l2.sqrt();
        let e = (2 * HULL_MARGIN) as f64;
        let c = Pt::new(
            (px + dy / l * e).round() as Coord,
            (py - dx / l * e).round() as Coord,
        );
        let d = ((px - q.x as f64).powi(2) + (py - q.y as f64).powi(2)).sqrt();
        if polygon_contains(poly, c) {
            continue;
        }
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, c));
        }
    }
    best.map(|b| b.1)
}

/// A via placed at the end of the head (layer change), shoved together with the head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViaSpec {
    pub at: Pt,
    pub diameter: Coord,
    pub layers: (LayerId, LayerId),
}

/// Shove everything movable out of the way of `head` (one polyline of one width on one layer).
pub fn shove(
    world: &World,
    cp: &dyn ClearanceProvider,
    head: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    settings: ShoveSettings,
) -> Result<ShoveResult, ShoveError> {
    shove_head(
        world,
        cp,
        &Head {
            path: head,
            width,
            net,
            layer,
            via: None,
            exclude: &[],
            anchored_end: false,
            free_ends: false,
            friendly: &[],
            discs: &[],
        },
        settings,
    )
}

/// The rigid new copper that pushes.
#[derive(Clone, Copy, Debug)]
pub struct Head<'a> {
    pub path: &'a [Pt],
    pub width: Coord,
    pub net: NetId,
    pub layer: LayerId,
    pub via: Option<ViaSpec>,
    /// Base items hidden before shoving (e.g. the old geometry of a dragged chain).
    pub exclude: &'a [ItemId],
    /// The head's end is attached too (drag: both ends fixed), so victims never pass around it.
    pub anchored_end: bool,
    /// Neither end is attached (e.g. the bar between a via pair on a layer the pair leaves on):
    /// victims may pass around both ends. Overrides the default anchored start.
    pub free_ends: bool,
    /// Further nets the head may touch (diff pair: the fat head carries the positive net and
    /// overlaps the negative member's own copper). Only the head itself ignores them.
    pub friendly: &'a [NetId],
    /// Via discs (centre, diameter) on the head's own layer, part of the head (a dragged via
    /// pair: one head per layer runs stub – via – via – stub, so a victim goes around the
    /// whole pair). Without `via`.
    pub discs: &'a [(Pt, Coord)],
}

/// The part of `path` that leaves `base`: from the last vertex on `base` before the first
/// vertex farther than `tol` from it to the first vertex on `base` after the last such vertex
/// (both ends kept on `base`). The whole path when every vertex is on `base` or `path` has
/// fewer than three vertices.
pub fn changed_span<'p>(path: &'p [Pt], base: &[Pt], tol: f64) -> &'p [Pt] {
    if path.len() < 3 || base.len() < 2 {
        return path;
    }
    let off = |q: Pt| {
        base.windows(2)
            .map(|w| crate::geom::dist_point_seg(q, w[0], w[1]))
            .fold(f64::MAX, f64::min)
            > tol
    };
    let Some(first) = path.iter().position(|&q| off(q)) else {
        return path;
    };
    let last = path.iter().rposition(|&q| off(q)).unwrap();
    &path[first.saturating_sub(1)..(last + 2).min(path.len())]
}

/// Like [`shove`], optionally with a via at the end of the head (pushes on all its layers).
pub fn shove_head(
    world: &World,
    cp: &dyn ClearanceProvider,
    head: &Head,
    settings: ShoveSettings,
) -> Result<ShoveResult, ShoveError> {
    shove_heads(world, cp, std::slice::from_ref(head), settings)
}

/// Several rigid heads pushing at once (e.g. a dragged via and all its stubs). A head with a
/// single-point path and a via is a lone via. `exclude` and `friendly` of all heads apply.
pub fn shove_heads(
    world: &World,
    cp: &dyn ClearanceProvider,
    heads: &[Head],
    settings: ShoveSettings,
) -> Result<ShoveResult, ShoveError> {
    shove_heads_fixing(world, cp, heads, settings, &[])
}

/// [`shove_heads`] with the base items `fixed` treated as locked: no victim pushes them (run
/// 88: a pair tune's shove pushed victims on into the pair's own member chains, which moved
/// copies of the members into the result – phantom member copper, wrong member lengths).
pub fn shove_heads_fixing(
    world: &World,
    cp: &dyn ClearanceProvider,
    heads: &[Head],
    settings: ShoveSettings,
    fixed: &[ItemId],
) -> Result<ShoveResult, ShoveError> {
    let _ptot = crate::prof::scope("shove.total");
    let _pf = crate::prof::scope("shove.fix");
    let mut ov = Overlay::new(world);
    for h in heads {
        for id in h.exclude {
            ov.remove(*id);
        }
    }
    crate::prof::count("shove.fixed_n", fixed.len() as f64);
    for &id in fixed {
        if let Some(it) = ov.get(id).filter(|it| !it.locked).cloned() {
            ov.remove(id);
            ov.add(Item {
                id: 0,
                locked: true,
                ..it
            });
        }
    }
    drop(_pf);
    let friendly_v: Vec<NetId> = heads
        .iter()
        .flat_map(|h| h.friendly.iter().copied())
        .collect();
    let friendly: &[NetId] = &friendly_v;
    let mk = |a: Pt, b: Pt, w: Coord, net: NetId, layer: LayerId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: w,
            layer,
        },
        locked: false,
    };
    let mut head_set: BTreeSet<ItemId> = BTreeSet::new();
    let mut stack: Vec<Pusher> = Vec::new();
    let outlines = OutlineCache::default();
    for h in heads {
        let Head {
            path: head,
            width,
            net,
            layer,
            via,
            anchored_end,
            free_ends,
            discs,
            ..
        } = *h;
        let mut head_path = head.to_vec();
        simplify(&mut head_path);
        let mut ids: Vec<ItemId> = if head_path.len() < 2 {
            vec![ov.add(mk(head_path[0], head_path[0], width, net, layer))]
        } else {
            head_path
                .windows(2)
                .map(|w| ov.add(mk(w[0], w[1], width, net, layer)))
                .collect()
        };
        if let Some(v) = via {
            ids.push(ov.add(Item {
                id: 0,
                net,
                shape: Shape::Via {
                    p: v.at,
                    diameter: v.diameter,
                    layers: v.layers,
                },
                locked: false,
            }));
        }
        // a disc on the head's layer: a zero-length track of via diameter
        for &(c, dia) in discs {
            ids.push(ov.add(mk(c, c, dia, net, layer)));
        }
        head_set.extend(ids.iter().copied());
        stack.push(Pusher {
            ids,
            path: head_path,
            width,
            net,
            layer,
            forbidden: if free_ends {
                Vec::new()
            } else if anchored_end {
                vec![Cap::Start, Cap::End]
            } else {
                vec![Cap::Start]
            },
            via,
            discs: discs.to_vec(),
        });
    }
    // the first head is examined first
    stack.reverse();
    // run 54: a chain moved by one head into another head lets that head push again (two
    // heads of a tuned pair: the fat centreline and a member's skew meanders), a few times
    let head_pushers: Vec<Pusher> = stack.clone();
    let mut head_repushes = 0;
    // chain index by overlay id of its current segments
    let mut owner: BTreeMap<ItemId, usize> = BTreeMap::new();
    let mut moved: Vec<Chain> = Vec::new();
    let mut removed_base: BTreeSet<ItemId> = BTreeSet::new();
    // moved vias: original id → current overlay id, and back
    let mut via_moves: BTreeMap<ItemId, ItemId> = BTreeMap::new();
    let mut via_cur: BTreeMap<ItemId, ItemId> = BTreeMap::new();
    let mut steps = 0;
    // (run 90: plus the outline construction, charged by `OutlineCache` – for `max_work` only)
    let work_start = shove_work() + outline_work();
    let mut walks = 0;
    // junctions moved by an end shove (point, layer, net), re-tidied as a whole at the end
    let mut junctions: Vec<(Pt, LayerId, NetId)> = Vec::new();
    let mut retidied = 0;
    // run 91: a pusher's victims per segment as of a watermark, keyed by its ids. The
    // overlay only grows by new (higher) ids and shrinks by removals, and a live pusher's
    // segments never change, so on the next look the live old hits plus the colliding items
    // added since are exactly what `colliding` returns – it is re-examined after every victim.
    #[allow(clippy::type_complexity)]
    let mut hit_cache: BTreeMap<Vec<ItemId>, (ItemId, Vec<Vec<ItemId>>)> = BTreeMap::new();
    // Depth-first: a pusher moves its nearest victim, then the moved chain pushes on at once;
    // the pusher stays on the stack and is re-examined (its other victims may be gone by then).
    while let Some(pu) = stack.last() {
        let _ps = crate::prof::scope("shove.stale");
        let stale = !pu.ids.iter().all(|id| ov.contains(*id));
        drop(_ps);
        if stale {
            stack.pop(); // stale: this chain was moved again later
            continue;
        }
        steps += 1;
        SHOVE_WORK.with(|w| w.set(w.get() + pu.ids.len() as u64));
        if steps > settings.max_steps
            || shove_work() + outline_work() - work_start > settings.max_work
        {
            return Err(ShoveError::TooMany);
        }
        // Victim order. A head (anchored at its start) takes its victims in the order it meets
        // them along its path, so chains entered first settle innermost and are not re-pushed
        // by later ones. A moved chain takes the deepest overlap first, ties nearest to its
        // start first, then by id.
        let head_pusher = pu.ids.iter().any(|id| head_set.contains(id));
        let cum: Vec<f64> = if head_pusher {
            let mut c = vec![0.0];
            for w in pu.path.windows(2) {
                c.push(c.last().unwrap() + w[0].dist(w[1]));
            }
            c
        } else {
            Vec::new()
        };
        let mut best: Option<(f64, f64, ItemId)> = None;
        let _pv = crate::prof::scope("shove.victims");
        let mark = ov.watermark();
        let cached = hit_cache.remove(&pu.ids[..]);
        let mut hits_now: Vec<Vec<ItemId>> = Vec::with_capacity(pu.ids.len());
        for (k, id) in pu.ids.iter().enumerate() {
            let it = ov.get(*id).unwrap();
            let is_head = head_set.contains(id);
            let hits = match &cached {
                Some((since, old)) => {
                    let mut h: Vec<ItemId> =
                        old[k].iter().copied().filter(|v| ov.contains(*v)).collect();
                    if *since < mark {
                        h.extend(ov.colliding_added_since(it, cp, *since));
                        h.sort_unstable();
                    }
                    h
                }
                None => ov.colliding(it, cp),
            };
            hits_now.push(hits);
            for &v in hits_now.last().unwrap() {
                if pu.ids.contains(&v) {
                    continue;
                }
                if !friendly.is_empty()
                    && ((is_head && friendly.contains(&ov.get(v).unwrap().net))
                        || (head_set.contains(&v) && friendly.contains(&pu.net)))
                {
                    continue;
                }
                let vi = ov.get(v).unwrap();
                let g = it.gap_to(vi);
                let key = if head_pusher {
                    let along = if k + 1 < pu.path.len() {
                        let (a, b) = (pu.path[k], pu.path[k + 1]);
                        let (sa, sb) = vi.spine();
                        cum[k] + a.dist(b) * closest_param(a, b, sa, sb)
                    } else {
                        *cum.last().unwrap() // the via at the tip
                    };
                    (along, g)
                } else {
                    // ties (a bump crossing several chains equally): nearest to the chain's
                    // start first (the order the chains lie in from its anchored side)
                    let (sa, sb) = vi.spine();
                    (g, crate::geom::dist_point_seg(pu.path[0], sa, sb))
                };
                if best.is_none_or(|(b0, b1, bid)| {
                    key.0 < b0 || (key.0 == b0 && (key.1 < b1 || (key.1 == b1 && v < bid)))
                }) {
                    best = Some((key.0, key.1, v));
                }
            }
        }
        drop(_pv);
        hit_cache.insert(pu.ids.clone(), (mark, hits_now));
        let Some((_, _, v)) = best else {
            stack.pop();
            continue;
        };
        if head_set.contains(&v) {
            if !head_pusher && heads.len() > 1 && head_repushes < 2 * heads.len() {
                if let Some(h) = head_pushers.iter().find(|h| h.ids.contains(&v)) {
                    head_repushes += 1;
                    stack.push(h.clone());
                    continue;
                }
            }
            return Err(ShoveError::NotClean(pu.ids[0], v));
        }
        if let Some(vit) = ov
            .get(v)
            .filter(|it| matches!(it.shape, Shape::Via { .. }))
            .cloned()
        {
            // ---- via shove: move the via out of the pusher outline, drag its stubs ----
            let Shape::Via {
                p: at,
                diameter,
                layers,
            } = vit.shape
            else {
                unreachable!()
            };
            if vit.locked {
                return Err(ShoveError::HitFixed(v));
            }
            let mut attached: Vec<Chain> = Vec::new();
            for l in layers.0..=layers.1 {
                for id in at_point(&ov, at, l, vit.net) {
                    if id == v || attached.iter().any(|c| c.ids.contains(&id)) {
                        continue;
                    }
                    let Some(mut c) = chain_of(&ov, id) else {
                        return Err(ShoveError::HitFixed(v)); // pad / locked copper at the via
                    };
                    if c.path[0] == at {
                        c.path.reverse();
                        c.ids.reverse();
                    }
                    if *c.path.last().unwrap() != at || c.path[0] == at {
                        return Err(ShoveError::HitFixed(v));
                    }
                    attached.push(c);
                }
            }
            let pitem = mk(pu.path[0], pu.path[0], pu.width, pu.net, pu.layer);
            let cl = cp.clearance(&vit, &pitem);
            let r = diameter / 2;
            let ol = if (layers.0..=layers.1).contains(&pu.layer) {
                pu.layer
            } else {
                layers.0
            };
            walks += 1;
            let (poly, caps) = outlines.get(
                pu,
                ol,
                cl + pu.width / 2 + r + HULL_MARGIN,
                cl + r + HULL_MARGIN,
            );
            let Some(to) = push_out(&poly, &caps, &pu.forbidden, at) else {
                return Err(ShoveError::Unresolvable(v));
            };
            // stubs: last leg of every attached chain re-shaped to the new via position
            let reshaped: Vec<(Chain, Vec<Pt>)> = attached
                .into_iter()
                .map(|c| {
                    let n = c.path.len();
                    let mut p = c.path[..n - 1].to_vec();
                    let from = p.pop().unwrap();
                    p.extend(crate::line::shape(
                        from,
                        to,
                        crate::line::CornerMode::Mitred45 {
                            diagonal_first: false,
                        },
                    ));
                    simplify(&mut p);
                    (c, p)
                })
                .collect();
            // a stub dragged across the pusher cannot be fixed by pushing further
            for (c, p) in &reshaped {
                for w in p.windows(2) {
                    let probe = c.segment(w[0], w[1]);
                    if ov
                        .colliding(&probe, cp)
                        .iter()
                        .any(|x| pu.ids.contains(x) || head_set.contains(x))
                    {
                        return Err(ShoveError::Unresolvable(v));
                    }
                }
            }
            ov.remove(v);
            if v < TMP_ID_BASE {
                removed_base.insert(v);
            }
            let orig = via_cur.remove(&v).unwrap_or(v);
            let new_via = ov.add(Item {
                id: 0,
                shape: Shape::Via {
                    p: to,
                    diameter,
                    layers,
                },
                ..vit.clone()
            });
            via_moves.insert(orig, new_via);
            via_cur.insert(new_via, orig);
            let spec = ViaSpec {
                at: to,
                diameter,
                layers,
            };
            if reshaped.is_empty() {
                stack.push(Pusher {
                    ids: vec![new_via],
                    path: vec![to],
                    width: 0,
                    net: vit.net,
                    layer: layers.0,
                    forbidden: Vec::new(),
                    via: Some(spec),
                    discs: Vec::new(),
                });
            }
            for (c, p) in reshaped {
                let mut ids = replace_chain(
                    &mut ov,
                    &mut owner,
                    &mut moved,
                    &mut removed_base,
                    &c,
                    p.clone(),
                );
                ids.push(new_via);
                stack.push(Pusher {
                    ids,
                    path: p,
                    width: c.width,
                    net: c.net,
                    layer: c.layer,
                    forbidden: vec![Cap::Start],
                    via: Some(spec),
                    discs: Vec::new(),
                });
            }
            if moved.len() + via_moves.len() > settings.max_chains {
                return Err(ShoveError::TooMany);
            }
            continue;
        }
        let _pc = crate::prof::scope("shove.chain_of");
        let Some(chain) = chain_of(&ov, v) else {
            return Err(ShoveError::HitFixed(v));
        };
        drop(_pc);
        let probe = chain.segment(chain.path[0], chain.path[0]);
        let pitem = mk(pu.path[0], pu.path[0], pu.width, pu.net, pu.layer);
        let d = cp.clearance(&probe, &pitem) + pu.width / 2 + chain.width / 2 + HULL_MARGIN;
        walks += 1;
        let _po = crate::prof::scope("shove.outline");
        let (poly, caps) = outlines.get(
            pu,
            chain.layer,
            d,
            cp.clearance(&probe, &pitem) + chain.width / 2 + HULL_MARGIN,
        );
        crate::prof::count("shove.outline_n", poly.len() as f64);
        drop(_po);
        // ---- end shove (run 14): one end of the victim lies inside the outline and is a
        // free end or a junction of movable tracks only (no via / pad there): move that end
        // out of the outline and walk every chain meeting there around the pusher ----
        let last = *chain.path.last().unwrap();
        let inside: Vec<Pt> = [chain.path[0], last]
            .into_iter()
            .filter(|e| polygon_contains(&poly, *e))
            .collect();
        if inside.len() == 1 && chain.path[0] != last {
            let _pe = crate::prof::scope("shove.end_move");
            let em = end_move(&ov, cp, pu, &chain, inside[0], &head_set, &outlines);
            drop(_pe);
            if let Some(branches) = em {
                if branches.len() >= 2 {
                    let to = *branches[0].1.last().unwrap();
                    junctions.push((to, chain.layer, chain.net));
                }
                for (c, p) in branches {
                    let ids = replace_chain(
                        &mut ov,
                        &mut owner,
                        &mut moved,
                        &mut removed_base,
                        &c,
                        p.clone(),
                    );
                    stack.push(Pusher {
                        ids,
                        path: p,
                        width: c.width,
                        net: c.net,
                        layer: c.layer,
                        forbidden: vec![Cap::Start, Cap::End],
                        via: None,
                        discs: Vec::new(),
                    });
                }
                if moved.len() + via_moves.len() > settings.max_chains {
                    return Err(ShoveError::TooMany);
                }
                continue;
            }
        }
        let touches = |a: Pt, b: Pt| {
            ov.colliding(&chain.segment(a, b), cp)
                .iter()
                .any(|x| pu.ids.contains(x))
        };
        let _pw = crate::prof::scope("shove.walk");
        let walked = walk_outline_with(&chain.path, &poly, &caps, &pu.forbidden, Some(&touches));
        drop(_pw);
        let Some(new_path) = walked else {
            return Err(ShoveError::Unresolvable(v));
        };
        if new_path == chain.path {
            // Collision not resolvable by walking (e.g. touching without crossing the outline).
            return Err(ShoveError::Unresolvable(v));
        }
        let _pr = crate::prof::scope("shove.replace");
        let ids = replace_chain(
            &mut ov,
            &mut owner,
            &mut moved,
            &mut removed_base,
            &chain,
            new_path.clone(),
        );
        drop(_pr);
        if moved.len() + via_moves.len() > settings.max_chains {
            return Err(ShoveError::TooMany);
        }
        stack.push(Pusher {
            ids,
            path: new_path,
            width: chain.width,
            net: chain.net,
            layer: chain.layer,
            forbidden: vec![Cap::Start, Cap::End],
            via: None,
            discs: Vec::new(),
        });
    }
    // tidy the moved chains against the final state (each change is checked, so the result
    // stays clean)
    let _pt = crate::prof::scope("shove.tidy");
    if settings.optimize {
        for ci in 0..moved.len() {
            let c = moved[ci].clone();
            let clean = |a: Pt, b: Pt| !ov.any_collision(&c.segment(a, b), cp);
            let p = optimize_path(&c.path, &clean);
            if p != c.path {
                replace_chain(&mut ov, &mut owner, &mut moved, &mut removed_base, &c, p);
            }
        }
        // junction re-tidy (run 19): a junction moved by an end shove sits wherever the
        // push-out put it; move it to the point that minimises the total branch length
        junctions.dedup();
        if !settings.retidy_junctions {
            junctions.clear();
        }
        for &(j, layer, net) in &junctions {
            let Some(new) = retidy_junction(&ov, &owner, &moved, cp, j, layer, net) else {
                continue;
            };
            retidied += 1;
            for (ci, p) in new {
                let c = moved[ci].clone();
                let clean = |a: Pt, b: Pt| !ov.any_collision(&c.segment(a, b), cp);
                let p = optimize_path(&p, &clean);
                replace_chain(&mut ov, &mut owner, &mut moved, &mut removed_base, &c, p);
            }
        }
    }
    // Invariant (by construction): every live moved chain had no victims when it left the
    // stack, and anything moved later was itself checked. Verified in debug builds.
    if cfg!(debug_assertions) {
        for it in ov.added() {
            let is_head = head_set.contains(&it.id);
            if let Some(o) = ov.colliding(it, cp).into_iter().find(|o| {
                !(is_head && friendly.contains(&ov.get(*o).unwrap().net))
                    && !(head_set.contains(o) && friendly.contains(&it.net))
            }) {
                return Err(ShoveError::NotClean(it.id, o));
            }
        }
    }
    let mut out: Vec<Item> = Vec::new();
    for c in &moved {
        for w in c.path.windows(2) {
            out.push(c.segment(w[0], w[1]));
        }
    }
    for cur in via_moves.values() {
        out.push(Item {
            id: 0,
            ..ov.get(*cur).expect("live moved via").clone()
        });
    }
    Ok(ShoveResult {
        removed: removed_base.into_iter().collect(),
        added: out,
        moved_chains: moved.len() + via_moves.len(),
        steps,
        walks,
        retidied,
    })
}

/// New paths of re-tidied branches: (index into `moved`, path ending at the new junction).
type BranchPaths = Vec<(usize, Vec<Pt>)>;

/// Junction re-tidy: `j` is a point where only moved chains of `net` meet on `layer` (each
/// with one end there, nothing else of the net touching it). Candidate junction points: the
/// octilinear rays from `j` (8 directions, steps of the widest branch width, 12 steps) and the
/// last three vertices of every branch, all within 12 widths of `j` (bounded disturbance: the
/// tidy must not redraw the user's topology). Each branch may be cut back by up to three legs and
/// re-joined to the candidate with a 45° two-leg shape (both orders); the cheapest clean
/// option per branch counts. Returns the new paths (chain index, path ending at the new
/// point) of the best candidate if it is shorter in total by more than 1 µm, else `None`.
/// Candidates are visited by their lower bound (sum of the cheapest options ignoring
/// collisions), so the search stops early. Deterministic.
fn retidy_junction(
    ov: &Overlay,
    owner: &BTreeMap<ItemId, usize>,
    moved: &[Chain],
    cp: &dyn ClearanceProvider,
    j: Pt,
    layer: LayerId,
    net: NetId,
) -> Option<BranchPaths> {
    use crate::line::{shape, CornerMode};
    // the branches: every same-net item touching j must be the end segment of a moved chain
    let mut cis: Vec<usize> = Vec::new();
    let mut n_at = 0;
    for id in ov.query_bbox(&BBox::of_points(j, j)) {
        let it = ov.get(id)?;
        if it.net != net || !it.on_layer(layer) || it.core_dist_point(j) > 0.0 {
            continue;
        }
        let Shape::Track { a, b, .. } = it.shape else {
            return None;
        };
        if a != j && b != j {
            return None;
        }
        n_at += 1;
        let ci = *owner.get(&id)?;
        if !cis.contains(&ci) {
            cis.push(ci);
        }
    }
    if cis.len() < 2 || cis.len() != n_at {
        return None;
    }
    cis.sort_unstable();
    let mut branches: Vec<(usize, Vec<Pt>)> = Vec::new();
    for &ci in &cis {
        let mut p = moved[ci].path.clone();
        if p[0] == j {
            p.reverse();
        }
        if *p.last().unwrap() != j || p[0] == j || p.len() < 2 {
            return None;
        }
        branches.push((ci, p));
    }
    let cur: f64 = branches.iter().map(|(_, p)| path_length(p)).sum();
    let um = tr_model::units::UNITS_PER_MM as f64 / 1000.0;
    let wmax = cis.iter().map(|&ci| moved[ci].width).max()?.max(1);
    // octile (45° two-leg) length
    let oct = |a: Pt, b: Pt| {
        let (dx, dy) = ((a.x - b.x).abs() as f64, (a.y - b.y).abs() as f64);
        dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy)
    };
    let mut cands: Vec<Pt> = Vec::new();
    for (dx, dy) in [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ] {
        for k in 1..=12i64 {
            cands.push(Pt::new(j.x + dx * k * wmax, j.y + dy * k * wmax));
        }
    }
    for (_, p) in &branches {
        let n = p.len();
        for k in 2..=4.min(n) {
            cands.push(p[n - k]);
        }
    }
    let mut seen = BTreeSet::new();
    // bounded disturbance: the junction stays within 12 widths of where the push-out put it
    let radius = 12.0 * wmax as f64 + 1.0;
    cands.retain(|q| *q != j && oct(*q, j) <= radius && seen.insert((q.x, q.y)));
    // per branch: prefix lengths of the cut-back options
    let cut_opts = |p: &[Pt]| -> Vec<(usize, f64)> {
        let n = p.len();
        (1..=3.min(n - 1))
            .map(|k| (n - 1 - k, path_length(&p[..=n - 1 - k])))
            .collect()
    };
    let opts: Vec<Vec<(usize, f64)>> = branches.iter().map(|(_, p)| cut_opts(p)).collect();
    let bound = |q: Pt| -> f64 {
        branches
            .iter()
            .zip(&opts)
            .map(|((_, p), o)| {
                o.iter()
                    .map(|&(i, l)| l + oct(p[i], q))
                    .fold(f64::INFINITY, f64::min)
            })
            .sum()
    };
    let mut order: Vec<(f64, usize)> = cands
        .iter()
        .enumerate()
        .map(|(i, q)| (bound(*q), i))
        .filter(|(b, _)| *b + um < cur)
        .collect();
    order.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
    let mut best: Option<(f64, BranchPaths)> = None;
    for (lb, qi) in order {
        if best.as_ref().is_some_and(|(b, _)| lb >= *b) {
            break;
        }
        let q = cands[qi];
        // q must not touch other copper of the net (would change the connectivity)
        let touches_other = ov
            .query_bbox(&BBox::of_points(q, q))
            .into_iter()
            .filter_map(|id| ov.get(id).map(|it| (id, it)))
            .any(|(id, it)| {
                it.net == net
                    && it.on_layer(layer)
                    && it.core_dist_point(q) <= 0.0
                    && !owner.get(&id).is_some_and(|ci| cis.contains(ci))
            });
        if touches_other {
            continue;
        }
        let mut total = 0.0;
        let mut paths = Vec::new();
        for ((ci, p), o) in branches.iter().zip(&opts) {
            let c = &moved[*ci];
            let mut cand: Vec<(f64, Vec<Pt>)> = Vec::new();
            for &(i, _) in o {
                for diag in [false, true] {
                    let mut np = p[..=i].to_vec();
                    let tail = shape(
                        p[i],
                        q,
                        CornerMode::Mitred45 {
                            diagonal_first: diag,
                        },
                    );
                    np.extend(tail.into_iter().skip(1));
                    simplify(&mut np);
                    cand.push((path_length(&np), np));
                }
            }
            cand.sort_by(|x, y| x.0.total_cmp(&y.0));
            let ok = cand.into_iter().find(|(_, np)| {
                np.len() >= 2
                    && np[0] == p[0]
                    && np.windows(2).all(|w| {
                        // unchanged prefix legs are clean already
                        p.windows(2).any(|v| v[0] == w[0] && v[1] == w[1])
                            || !ov.any_collision(&c.segment(w[0], w[1]), cp)
                    })
            });
            let Some((l, np)) = ok else {
                total = f64::INFINITY;
                break;
            };
            total += l;
            paths.push((*ci, np));
        }
        if total + um < cur && best.as_ref().is_none_or(|(b, _)| total < *b) {
            best = Some((total, paths));
        }
    }
    best.map(|b| b.1)
}

/// End shove: `j` (an end of `victim`, inside the pusher's outline) is a free end or a junction
/// where only movable tracks of the victim's net meet on its layer (no via, pad or other copper
/// of the net there). The point moves out of the outline (widest branch), every branch's last
/// leg is re-shaped to it and the branch walked around the pusher; `None` if that is not
/// possible or a branch would still touch the pusher / a head (the caller then reports the
/// victim as unresolvable, as before).
fn end_move(
    ov: &Overlay,
    cp: &dyn ClearanceProvider,
    pu: &Pusher,
    victim: &Chain,
    j: Pt,
    head_set: &BTreeSet<ItemId>,
    outlines: &OutlineCache,
) -> Option<Vec<(Chain, Vec<Pt>)>> {
    let (layer, net) = (victim.layer, victim.net);
    let mut branches: Vec<Chain> = Vec::new();
    for id in ov.query_bbox(&BBox::of_points(j, j)) {
        let it = ov.get(id)?;
        if it.net != net || !it.on_layer(layer) {
            continue;
        }
        let Shape::Track { a, b, .. } = it.shape else {
            if it.core_dist_point(j) <= 0.0 {
                return None; // via / pad of the net at the end
            }
            continue;
        };
        if a != j && b != j {
            if it.core_dist_point(j) <= 0.0 {
                return None;
            }
            continue;
        }
        if it.locked || head_set.contains(&id) || pu.ids.contains(&id) {
            return None;
        }
        if branches.iter().any(|c| c.ids.contains(&id)) {
            continue;
        }
        let mut c = chain_of(ov, id)?;
        if c.path[0] == j {
            c.path.reverse();
            c.ids.reverse();
        }
        if *c.path.last().unwrap() != j || c.path[0] == j || c.path.len() < 2 {
            return None;
        }
        if c.ids
            .iter()
            .any(|x| head_set.contains(x) || pu.ids.contains(x))
        {
            return None;
        }
        branches.push(c);
    }
    if !branches
        .iter()
        .any(|c| c.ids == victim.ids || c.ids.iter().rev().eq(victim.ids.iter()))
    {
        return None;
    }
    branches.sort_by(|x, y| x.ids.cmp(&y.ids));
    let wmax = branches.iter().map(|c| c.width).max()?;
    let probe = victim.segment(j, j);
    let pitem = Item {
        id: 0,
        net: pu.net,
        shape: Shape::Track {
            a: pu.path[0],
            b: pu.path[0],
            width: pu.width,
            layer: pu.layer,
        },
        locked: false,
    };
    let cl = cp.clearance(&probe, &pitem);
    let outline_for = |w: Coord| {
        outlines.get(
            pu,
            layer,
            cl + pu.width / 2 + w / 2 + HULL_MARGIN,
            cl + w / 2 + HULL_MARGIN,
        )
    };
    let (poly, caps) = outline_for(wmax);
    let to = push_out(&poly, &caps, &pu.forbidden, j)?;
    let mut out = Vec::new();
    for c in branches {
        let n = c.path.len();
        let mut p = c.path[..n - 1].to_vec();
        let from = p.pop().unwrap();
        p.extend(crate::line::shape(
            from,
            to,
            crate::line::CornerMode::Mitred45 {
                diagonal_first: false,
            },
        ));
        simplify(&mut p);
        let (bp, bc) = outline_for(c.width);
        if polygon_contains(&bp, p[0]) || polygon_contains(&bp, to) {
            return None;
        }
        let p = walk_outline(&p, &bp, &bc, &pu.forbidden)?;
        for w in p.windows(2) {
            let seg = c.segment(w[0], w[1]);
            if ov
                .colliding(&seg, cp)
                .iter()
                .any(|x| pu.ids.contains(x) || head_set.contains(x))
            {
                return None;
            }
        }
        out.push((c, p));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run 89: the resuming loop cut equals the restart-from-zero cut it replaced (kept here
    /// as the reference) on meander-like and random polylines, at many offsets.
    #[test]
    fn remove_loops_resume_equals_restart() {
        let mut rng = crate::gen::Rng::new(89);
        let mut cuts = 0;
        for case in 0..400 {
            let mut p = vec![Pt::new(0, 0)];
            let n = 3 + (rng.next_u64() % 120) as usize;
            for k in 0..n {
                let last = *p.last().unwrap();
                let step = 2_000 + (rng.next_u64() % 40_000) as i64;
                let q = if case % 2 == 0 {
                    // meander: up, right, down, right, …
                    match k % 4 {
                        0 => Pt::new(last.x, last.y + 10 * step),
                        1 | 3 => Pt::new(last.x + step, last.y),
                        _ => Pt::new(last.x, last.y - 10 * step),
                    }
                } else {
                    let dx = (rng.next_u64() % 80_001) as i64 - 40_000;
                    let dy = (rng.next_u64() % 80_001) as i64 - 40_000;
                    Pt::new(last.x + dx, last.y + dy)
                };
                if q != last {
                    p.push(q);
                }
            }
            simplify(&mut p);
            if p.len() < 2 {
                continue;
            }
            let d = 1_000.0 + (rng.next_u64() % 30_000) as f64;
            // the raw offset outline (as outline_var builds it, before the cut), every
            // other case with a self-crossing tail appended
            let raw = |pts: &mut Vec<(f64, f64)>, caps: &mut Vec<Cap>| {
                let (o, c) = outline_raw(&p, &vec![d as Coord; p.len() - 1]);
                pts.extend(o);
                caps.extend(c);
                if case % 3 == 0 {
                    for q in p.iter().rev().take(6) {
                        pts.push((q.x as f64 + d / 3.0, q.y as f64 - d / 2.0));
                        caps.push(Cap::None);
                    }
                }
            };
            let (mut a, mut ca) = (Vec::new(), Vec::new());
            raw(&mut a, &mut ca);
            let n0 = a.len();
            let got = remove_loops(a.clone(), ca.clone());
            let want = remove_loops_reference(a, ca);
            assert_eq!(got, want, "case {case}");
            cuts += (got.0.len() != n0) as usize;
        }
        assert!(cuts > 50, "{cuts} cases cut");
    }

    fn remove_loops_reference(
        mut pts: Vec<(f64, f64)>,
        mut caps: Vec<Cap>,
    ) -> (Vec<(f64, f64)>, Vec<Cap>) {
        let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)| {
            let r = (b.0 - a.0, b.1 - a.1);
            let q = (d.0 - c.0, d.1 - c.1);
            let den = r.0 * q.1 - r.1 * q.0;
            if den.abs() < 1e-9 {
                return None;
            }
            let t = ((c.0 - a.0) * q.1 - (c.1 - a.1) * q.0) / den;
            let u = ((c.0 - a.0) * r.1 - (c.1 - a.1) * r.0) / den;
            let e = 1e-9;
            (t > e && t < 1.0 - e && u > e && u < 1.0 - e).then_some((a.0 + t * r.0, a.1 + t * r.1))
        };
        let rank = |c: Cap| match c {
            Cap::Start => 2,
            Cap::End => 1,
            Cap::None => 0,
        };
        'outer: loop {
            let n = pts.len();
            if n < 4 {
                break;
            }
            // spikes: a vertex where the outline doubles back on itself (collinear, opposite)
            for i in 0..n {
                let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
                let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
                let cr = u.0 * v.1 - u.1 * v.0;
                let dt = u.0 * v.0 + u.1 * v.1;
                let scale = (u.0.hypot(u.1) * v.0.hypot(v.1)).max(1e-9);
                if dt < 0.0 && cr.abs() / scale < 1e-6 {
                    let cap = caps[i];
                    pts.remove(i);
                    caps.remove(i);
                    // keep the tag on the neighbour that now forms the corner
                    let k = i % pts.len();
                    if rank(cap) > rank(caps[k]) {
                        caps[k] = cap;
                    }
                    continue 'outer;
                }
            }
            // short runs only: the inverted loops span a few vertices
            let max_span = (n / 2).min(8);
            for i in 0..n {
                for span in 2..=max_span {
                    let j = i + span; // edge j..j+1 against edge i..i+1, run = i+1 ..= j
                    let (a, b) = (pts[i], pts[(i + 1) % n]);
                    let (c, d) = (pts[j % n], pts[(j + 1) % n]);
                    if let Some(x) = cross(a, b, c, d) {
                        let run: Vec<usize> = (i + 1..=j).map(|k| k % n).collect();
                        let cap = run
                            .iter()
                            .map(|&k| caps[k])
                            .max_by_key(|c| rank(*c))
                            .unwrap_or(Cap::None);
                        let keep: Vec<usize> = (0..n).filter(|k| !run.contains(k)).collect();
                        let mut np = Vec::with_capacity(keep.len() + 1);
                        let mut nc = Vec::with_capacity(keep.len() + 1);
                        for &k in &keep {
                            np.push(pts[k]);
                            nc.push(caps[k]);
                            if k == i {
                                np.push(x); // the crossing replaces the run after vertex i
                                nc.push(cap);
                            }
                        }
                        pts = np;
                        caps = nc;
                        continue 'outer;
                    }
                }
            }
            break;
        }
        (pts, caps)
    }

    fn signed_area2(p: &[Pt]) -> i128 {
        (0..p.len())
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
            })
            .sum()
    }

    #[test]
    fn outline_is_ccw_and_contains_inflated_polyline() {
        let pl = [
            Pt::new(0, 0),
            Pt::new(10_000, 0),
            Pt::new(15_000, 5_000),
            Pt::new(15_000, 12_000),
        ];
        let d = 1000;
        let (o, caps) = outline(&pl, d);
        assert!(signed_area2(&o) > 0);
        assert_eq!(o.len(), caps.len());
        // samples at distance < d from the polyline are inside, the polyline itself too
        for w in pl.windows(2) {
            for k in 0..=20 {
                let q = lerp(w[0], w[1], k as f64 / 20.0);
                assert!(polygon_contains(&o, q));
                for (dx, dy) in [
                    (990, 0),
                    (-990, 0),
                    (0, 990),
                    (0, -990),
                    (700, 700),
                    (-700, -700),
                ] {
                    assert!(
                        polygon_contains(&o, Pt::new(q.x + dx, q.y + dy)),
                        "{q:?} {dx} {dy}"
                    );
                }
            }
        }
        assert!(!polygon_contains(&o, Pt::new(5_000, 1_500)));
        assert!(caps.contains(&Cap::Start) && caps.contains(&Cap::End));
    }

    #[test]
    fn optimize_path_cuts_free_detours_only() {
        // a U-detour: free space → straight; a blocker under the straight line → kept
        let p = [
            Pt::new(0, 0),
            Pt::new(10_000, 0),
            Pt::new(10_000, 5_000),
            Pt::new(20_000, 5_000),
            Pt::new(20_000, 0),
            Pt::new(30_000, 0),
        ];
        assert_eq!(
            optimize_path(&p, &|_, _| true),
            vec![Pt::new(0, 0), Pt::new(30_000, 0)]
        );
        let blocked = |a: Pt, b: Pt| {
            // forbidden box x 12k..18k, y −1k..3k (segments crossing it are not clean)
            let bx = [
                Pt::new(12_000, -1_000),
                Pt::new(18_000, -1_000),
                Pt::new(18_000, 3_000),
                Pt::new(12_000, 3_000),
            ];
            let inside = |q: Pt| q.x > 12_000 && q.x < 18_000 && q.y > -1_000 && q.y < 3_000;
            !(inside(a)
                || inside(b)
                || (0..4).any(|i| crate::geom::segments_intersect(a, b, bx[i], bx[(i + 1) % 4])))
        };
        let q = optimize_path(&p, &blocked);
        assert!(path_length(&q) <= path_length(&p));
        assert!(q.windows(2).all(|w| blocked(w[0], w[1])), "{q:?}");
        assert!(
            q.iter().any(|v| v.y >= 3_000),
            "still goes over the box: {q:?}"
        );
        // 45° only: every new leg octilinear
        assert!(q.windows(2).all(|w| octilinear(w[0], w[1])), "{q:?}");
    }

    #[test]
    fn walk_outline_avoids_forbidden_cap() {
        // vertical pusher from y=10000 down to y=0, anchored at the top (Start)
        let pl = [Pt::new(0, 10_000), Pt::new(0, 0)];
        let (o, caps) = outline(&pl, 500);
        let path = [Pt::new(-5_000, 5_000), Pt::new(5_000, 5_000)];
        let p = walk_outline(&path, &o, &caps, &[Cap::Start]).unwrap();
        // must go below the tip, never above y = 5000 + tolerance
        assert!(p.iter().all(|q| q.y <= 5_000));
        assert!(p.iter().any(|q| q.y < 0));
        assert!(walk_outline(&path, &o, &caps, &[Cap::Start, Cap::End]).is_none());
    }

    #[test]
    fn changed_span_cuts_the_untouched_ends() {
        let p = |x: i64, y: i64| Pt::new(x, y);
        let base = [p(0, 0), p(100, 0)];
        let path = [p(0, 0), p(20, 0), p(30, 10), p(40, 10), p(50, 0), p(100, 0)];
        assert_eq!(changed_span(&path, &base, 1.0), &path[1..5]);
        let flat = [p(0, 0), p(50, 0), p(100, 0)];
        assert_eq!(changed_span(&flat, &base, 1.0), &flat[..]);
        // a bump at the very start keeps the first vertex
        let early = [p(0, 0), p(0, 10), p(10, 10), p(10, 0), p(100, 0)];
        assert_eq!(changed_span(&early, &base, 1.0), &early[..4]);
    }
}
