//! Gloss and retrace of routed copper that is already on the board (DESIGN.md §3.99).
//!
//! Both work on *sections*: maximal runs of the given (selected) free tracks of one net, layer
//! and width that follow each other end to end. The two ends of a section are fixed points –
//! copper that was not given is never moved – and so is every point where something else of
//! the net is attached (a via, a pad, a branch).
//!
//! * [`gloss`] replaces a section by a shorter clean path between its fixed ends (width kept).
//! * [`retrace`] keeps the path and gives the section the largest width up to a target that
//!   fits without a violation.
//!
//! Stateless and deterministic: sections are processed in ascending order of their lowest item
//! id on one copy-on-write overlay, so a later section sees the copper of the earlier ones.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::{path_length, simplify, BBox, Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, ItemId, LayerId, NetId, Shape, WithMargin};
use crate::line::{shape, CornerMode};
use crate::router::Transaction;
use crate::shove::{optimize_path_mode, Overlay};
use crate::walkaround::{walkaround, TrackStyle, WalkPolicy, WalkStatus};
use crate::world::{Obstacles, World};

/// Why a given item was left alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Skip {
    /// Locked, part of a component or of a pour.
    Immovable,
    /// A chord of an imported arc (arcs are not glossed / retraced).
    Arc,
    /// Not a track (a via, a pad).
    NotTrack,
    /// Gloss only: a track that is not at a multiple of 45°.
    NotOctilinear,
    /// The net belongs to a differential pair (the caller's predicate).
    Pair,
    /// Other copper of the net is attached to the inside of the track (a T-junction on it):
    /// moving it would cut that copper off.
    Branch,
}

/// How far gloss may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Effort {
    /// Corner cutting along the existing path only.
    Weak,
    /// Also the direct shapes between the fixed ends and a walk around what is in the way.
    #[default]
    Strong,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlossSettings {
    pub effort: Effort,
    /// A U-turn whose walls are closer than `miter_ratio × width` is not created (a section
    /// that already has such turns may keep as many as it had).
    pub miter_ratio: f64,
    pub max_walk_iterations: u32,
    /// Hugging Style Rounded (Q-102): every inner corner of a processed section gets a tangent arc (radius
    /// 2 × width, else ½, ¼ when that collides) – also on sections the gloss did not shorten.
    pub rounded: bool,
    /// Pad Entry Stability 0 (off) … 10 (Q-102): a section end at a pad centre whose end segment lies on the pad's
    /// axis keeps the first `k / 10` of that segment fixed. Only with 45 Degree hugging (`rounded` off).
    pub entry_stability: u8,
}

impl Default for GlossSettings {
    fn default() -> Self {
        GlossSettings {
            effort: Effort::Strong,
            miter_ratio: 2.0,
            max_walk_iterations: 64,
            rounded: false,
            entry_stability: 0,
        }
    }
}

/// A pad a section may end on (Pad Entry Stability): its centre and the direction of one of its axes (degrees; the
/// other axis is at +90°).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadEntry {
    pub centre: Pt,
    pub angle: f64,
}

/// A run of given tracks between two fixed points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Items in path order.
    pub ids: Vec<ItemId>,
    /// Corner points, first and last are the fixed ends.
    pub path: Vec<Pt>,
    pub width: Coord,
    pub net: NetId,
    pub layer: LayerId,
}

impl Section {
    fn segment(&self, a: Pt, b: Pt, width: Coord) -> Item {
        Item {
            id: 0,
            net: self.net,
            shape: Shape::Track {
                a,
                b,
                width,
                layer: self.layer,
            },
            locked: false,
        }
    }
}

/// How far the end of a track may lie off the exact 0° / 45° / 90° line and still count as
/// octilinear (10 nm): boards on the editor's file grid (2.54 nm) hold diagonals whose ends
/// were snapped, a few nanometres off.
pub(crate) const OCT_TOL: Coord = 10 * tr_model::units::UNITS_PER_NM;

pub(crate) fn octilinear(a: Pt, b: Pt) -> bool {
    let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    dx <= OCT_TOL || dy <= OCT_TOL || (dx - dy).abs() <= OCT_TOL
}

/// Remove jogs: an inner corner next to a piece shorter than 1 µm goes when the track that then
/// joins its neighbours is still octilinear (within [`OCT_TOL`]) and clean. Such pieces appear
/// when the two ends of a run are a few nanometres off a common line (file-grid snap).
fn drop_jogs(path: &mut Vec<Pt>, clean: &dyn Fn(Pt, Pt) -> bool) {
    let short = (tr_model::units::UNITS_PER_NM * 1000) as f64;
    loop {
        let hit = (1..path.len().saturating_sub(1)).find(|&i| {
            (path[i - 1].dist(path[i]) < short || path[i].dist(path[i + 1]) < short)
                && octilinear(path[i - 1], path[i + 1])
                && path[i - 1] != path[i + 1]
                && clean(path[i - 1], path[i + 1])
        });
        match hit {
            Some(i) => {
                path.remove(i);
            }
            None => break,
        }
    }
}

fn is_chord(world: &World, id: ItemId) -> bool {
    world.origin(id).is_some_and(|o| o.0 != id)
}

/// Other copper of the net touching point `p` of a track of half width `hw` on `layer`.
fn attached_at(
    world: &World,
    p: Pt,
    net: NetId,
    layer: LayerId,
    hw: Coord,
    except: &[ItemId],
) -> bool {
    let bb = crate::geom::BBox::of_points(p, p).inflate(hw + 1);
    world.query_bbox(&bb).into_iter().any(|id| {
        if except.contains(&id) {
            return false;
        }
        let o = world.get(id).unwrap();
        o.net == net && o.on_layer(layer) && o.core_dist_point(p) <= (o.half_width() + 1) as f64
    })
}

type Eligible = BTreeMap<ItemId, (Pt, Pt, Coord, LayerId, NetId)>;
type Link = (i64, i64, LayerId, NetId);

/// Do the given tracks `id` and `oid` follow each other over a corner piece (one or more given tracks) about as
/// long as their width or shorter? Their copper then overlaps beside the piece – a 45° miter is 0.83 × width long – although nothing is
/// attached to the inside of either. An end of one ON the centre line of the other is an attachment all the same.
fn joined_by_corner(
    id: ItemId,
    oid: ItemId,
    ok: &Eligible,
    links: &BTreeMap<Link, Vec<ItemId>>,
) -> bool {
    let (Some(t), Some(o)) = (ok.get(&id), ok.get(&oid)) else {
        return false;
    };
    let on_line = |p: Pt, t: &(Pt, Pt, Coord, LayerId, NetId)| {
        crate::geom::dist_point_seg(p, t.0, t.1) <= OCT_TOL as f64
    };
    if on_line(o.0, t) || on_line(o.1, t) || on_line(t.0, o) || on_line(t.1, o) {
        return false;
    }
    // their copper touches while the ends are at most one width apart; pieces that turn by 90° in all between two such
    // ends are at most √2 of that long
    let limit = std::f64::consts::SQRT_2 * (t.2.min(o.2) + OCT_TOL) as f64;
    // (point reached, length so far); every step adds a track's length, so the walk ends at `limit`
    let mut todo = vec![(t.0, 0.0, id), (t.1, 0.0, id)];
    let mut seen: BTreeSet<ItemId> = BTreeSet::from([id]);
    while let Some((p, l, from)) = todo.pop() {
        for &next in links.get(&(p.x, p.y, t.3, t.4)).into_iter().flatten() {
            if next == oid && from != id {
                return true;
            }
            let v = &ok[&next];
            let sum = l + v.0.dist(v.1);
            if sum < limit && seen.insert(next) {
                todo.push((if v.0 == p { v.1 } else { v.0 }, sum, next));
            }
        }
    }
    false
}

/// Split the given items into sections and skipped items. `octilinear_only`: tracks at other
/// angles are skipped (gloss). `is_pair(net)`: the net belongs to a differential pair.
pub fn sections(
    world: &World,
    given: &[ItemId],
    octilinear_only: bool,
    is_pair: &dyn Fn(NetId) -> bool,
) -> (Vec<Section>, Vec<(ItemId, Skip)>) {
    sections_ex(world, given, octilinear_only, is_pair, false)
}

/// [`sections`]; `chords`: the chords of imported arcs are eligible too (Retrace – an arc's chords are wider than the
/// arc by the chord tolerance, so they form sections of their own, one per arc).
pub fn sections_ex(
    world: &World,
    given: &[ItemId],
    octilinear_only: bool,
    is_pair: &dyn Fn(NetId) -> bool,
    chords: bool,
) -> (Vec<Section>, Vec<(ItemId, Skip)>) {
    let mut skipped: Vec<(ItemId, Skip)> = Vec::new();
    // eligible tracks: id → (a, b, width, layer, net)
    let mut ok: Eligible = BTreeMap::new();
    let mut given: BTreeSet<ItemId> = given.iter().copied().collect();
    // jogs join the run: a free track shorter than 1 µm between two given tracks of its net,
    // layer and width is taken along (editors that snap corners to a file grid leave such
    // pieces, a few nanometres long, between two tracks – nobody can click them)
    let ends: BTreeSet<(i64, i64, LayerId, NetId, Coord)> = given
        .iter()
        .filter_map(|id| world.get(*id))
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, width, layer } => Some([
                (a.x, a.y, layer, it.net, width),
                (b.x, b.y, layer, it.net, width),
            ]),
            _ => None,
        })
        .flatten()
        .collect();
    let short = (tr_model::units::UNITS_PER_NM * 1000) as f64;
    let mut jogs = Vec::new();
    for e in &ends {
        let p = Pt::new(e.0, e.1);
        for id in world.query_bbox(&BBox::of_points(p, p)) {
            if given.contains(&id) || is_chord(world, id) {
                continue;
            }
            let it = world.get(id).unwrap();
            if let Shape::Track { a, b, width, layer } = it.shape {
                if !it.locked
                    && a != b
                    && a.dist(b) < short
                    && ends.contains(&(a.x, a.y, layer, it.net, width))
                    && ends.contains(&(b.x, b.y, layer, it.net, width))
                {
                    jogs.push(id);
                }
            }
        }
    }
    given.extend(jogs);
    for &id in &given {
        let Some(it) = world.get(id) else { continue };
        let Shape::Track { a, b, width, layer } = it.shape else {
            skipped.push((id, Skip::NotTrack));
            continue;
        };
        let why = if is_chord(world, id) && !chords {
            Some(Skip::Arc)
        } else if it.locked {
            Some(Skip::Immovable)
        } else if is_pair(it.net) {
            Some(Skip::Pair)
        } else if octilinear_only && !octilinear(a, b) {
            Some(Skip::NotOctilinear)
        } else if a == b {
            Some(Skip::Immovable)
        } else {
            None
        };
        match why {
            Some(w) => skipped.push((id, w)),
            None => {
                ok.insert(id, (a, b, width, layer, it.net));
            }
        }
    }
    let mut links: BTreeMap<Link, Vec<ItemId>> = BTreeMap::new();
    for (&id, v) in &ok {
        for q in [v.0, v.1] {
            links.entry((q.x, q.y, v.3, v.4)).or_default().push(id);
        }
    }
    // a track with other copper of its net attached to its inside stays (and ends sections)
    let pinned: Vec<ItemId> = ok
        .iter()
        .filter(|(&id, &(a, b, _, layer, net))| {
            let it = world.get(id).unwrap();
            world.query_bbox(&it.bbox()).into_iter().any(|oid| {
                if oid == id {
                    return false;
                }
                let o = world.get(oid).unwrap();
                // the other chords of the same arc are the arc itself, not copper attached to it
                let same_arc =
                    chords && is_chord(world, oid) && world.origin(oid) == world.origin(id);
                o.net == net
                    && !same_arc
                    && o.on_layer(layer)
                    && it.gap_to(o) <= 0.0
                    && o.core_dist_point(a) > (o.half_width() + 1) as f64
                    && o.core_dist_point(b) > (o.half_width() + 1) as f64
                    && !joined_by_corner(id, oid, &ok, &links)
            })
        })
        .map(|(&id, _)| id)
        .collect();
    for id in pinned {
        ok.remove(&id);
        skipped.push((id, Skip::Branch));
    }
    // nodes: (point, layer, net, width) → eligible tracks ending there
    type Node = (i64, i64, LayerId, NetId, Coord);
    let node = |p: Pt, v: &(Pt, Pt, Coord, LayerId, NetId)| -> Node { (p.x, p.y, v.3, v.4, v.2) };
    let mut at: BTreeMap<Node, Vec<ItemId>> = BTreeMap::new();
    for (&id, v) in &ok {
        at.entry(node(v.0, v)).or_default().push(id);
        at.entry(node(v.1, v)).or_default().push(id);
    }
    // a node is passable when exactly two eligible tracks meet there and nothing else of the
    // net touches the point
    // (tracks of the run that end within 1 µm of the point – beyond a jog – are not "something
    // else": a third track ending exactly there makes three at the node, a track passing over
    // the point is pinned above; the same for the next track of the run beyond a corner piece
    // shorter than the width)
    let open: BTreeSet<Node> = at
        .iter()
        .filter(|(n, ids)| {
            let p = Pt::new(n.0, n.1);
            let near: Vec<ItemId> = ok
                .iter()
                .filter(|(&id, v)| {
                    v.3 == n.2
                        && v.4 == n.3
                        && (v.0.dist(p) < short
                            || v.1.dist(p) < short
                            || (crate::geom::dist_point_seg(p, v.0, v.1) <= v.2 as f64
                                && ids.iter().any(|&i| joined_by_corner(id, i, &ok, &links))))
                })
                .map(|(id, _)| *id)
                .collect();
            ids.len() == 2 && ids[0] != ids[1] && !attached_at(world, p, n.3, n.2, n.4 / 2, &near)
        })
        .map(|(n, _)| *n)
        .collect();
    let mut used: BTreeSet<ItemId> = BTreeSet::new();
    let mut out = Vec::new();
    let other = |n: &Node, id: ItemId| -> Option<ItemId> {
        if !open.contains(n) {
            return None;
        }
        at[n].iter().copied().find(|x| *x != id)
    };
    for (&id, v) in &ok {
        if used.contains(&id) {
            continue;
        }
        // walk back from `a` to the start of the run
        let (mut cur, mut end) = (id, v.0);
        let mut guard = 0;
        while let Some(prev) = other(&node(end, &ok[&cur]), cur) {
            if prev == id || guard > ok.len() {
                break;
            }
            guard += 1;
            let pv = ok[&prev];
            end = if pv.0 == end { pv.1 } else { pv.0 };
            cur = prev;
        }
        // `cur` is the first track, `end` its outer point: walk forward
        let mut ids = vec![cur];
        let mut path = vec![end];
        let cv = ok[&cur];
        let mut p = if cv.0 == end { cv.1 } else { cv.0 };
        path.push(p);
        used.insert(cur);
        while let Some(next) = other(&node(p, &ok[&cur]), cur) {
            if used.contains(&next) {
                break;
            }
            let nv = ok[&next];
            p = if nv.0 == p { nv.1 } else { nv.0 };
            path.push(p);
            ids.push(next);
            used.insert(next);
            cur = next;
        }
        out.push(Section {
            ids,
            path,
            width: v.2,
            layer: v.3,
            net: v.4,
        });
    }
    out.sort_by_key(|s| s.ids.iter().copied().min());
    skipped.sort();
    (out, skipped)
}

/// Obstacles minus the listed items: a section's own copper and, for copper without a net,
/// what it already touches.
struct Hidden<'a> {
    inner: &'a dyn Obstacles,
    ids: &'a [ItemId],
}

impl Obstacles for Hidden<'_> {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|o| !self.ids.contains(&o.id))
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|o| !self.ids.contains(&o.id) && keep(o))
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.inner
            .clear_kept(probe, cp, &|o| !self.ids.contains(&o.id) && keep(o))
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        self.inner.get(id)
    }
    fn separated_kept(&self, a: Pt, b: Pt, layer: LayerId, keep: &dyn Fn(&Item) -> bool) -> bool {
        self.inner
            .separated_kept(a, b, layer, &|o| !self.ids.contains(&o.id) && keep(o))
    }
    fn in_box(&self, b: &BBox) -> Vec<ItemId> {
        let mut v = self.inner.in_box(b);
        v.retain(|id| !self.ids.contains(id));
        v
    }
}

/// What a section's new copper may touch: the section itself and – for copper WITHOUT a net,
/// where touching is the only connection there is – everything its copper touches now (the
/// tracks that continue it beyond the fixed ends). Copper of a net never collides with its own
/// net, so nothing more is needed there.
fn hidden_for(world: &World, s: &Section) -> Vec<ItemId> {
    let mut ids = s.ids.clone();
    if s.net == crate::item::NO_NET {
        for id in &s.ids {
            let Some(it) = world.get(*id) else { continue };
            for oid in world.query_bbox(&it.bbox()) {
                if ids.contains(&oid) {
                    continue;
                }
                let o = world.get(oid).unwrap();
                if !crate::item::is_wall_net(o.net) && it.shares_layer(o) && it.gap_to(o) <= 0.0 {
                    ids.push(oid);
                }
            }
        }
    }
    ids
}

/// What happened to one section.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionResult {
    pub ids: Vec<ItemId>,
    pub net: NetId,
    pub layer: LayerId,
    pub changed: bool,
    /// Length before / after (board units).
    pub before: f64,
    pub after: f64,
    /// Inner corner points before / after.
    pub corners_before: usize,
    pub corners_after: usize,
    /// Width before / after (retrace; equal for gloss).
    pub width_before: Coord,
    pub width_after: Coord,
    pub note: Option<RetraceNote>,
    /// Gloss: corners rounded by Hugging Style Rounded.
    pub arcs: usize,
    /// Processed as one member of a differential pair whose partner was given too (pair mode).
    pub pair: bool,
}

/// Warnings of [`retrace`] for a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetraceNote {
    /// The caller has no width rule for the net / layer: width kept.
    NoRule,
    /// The section is already narrower than the rule minimum and no width from the minimum up
    /// fits: width kept.
    BelowMinimum,
    /// The target does not fit; the section got the largest width that does.
    Reduced,
    /// Not even the rule minimum / the present width fits without a violation: width kept.
    NoRoom,
}

#[derive(Clone, Debug, Default)]
pub struct GlossResult {
    /// Remove the old copper of the changed sections, add the new.
    pub tx: Transaction,
    pub sections: Vec<SectionResult>,
    pub skipped: Vec<(ItemId, Skip)>,
    /// Retrace: imported arcs that get a new width – (first chord, new width of the ARC). The chords stay out of
    /// `tx`; the caller changes the arc's width itself.
    pub arc_widths: Vec<(ItemId, Coord)>,
}

impl GlossResult {
    pub fn changed(&self) -> usize {
        self.sections.iter().filter(|s| s.changed).count()
    }
}

/// Number of U-turns in `path` whose walls are closer than `min_sep` (two anti-parallel legs
/// at most four legs apart; wall separation = distance of the leg lines − width).
fn tight_turns(path: &[Pt], width: Coord, min_sep: f64) -> usize {
    let n = path.len().saturating_sub(1);
    let mut count = 0;
    for i in 0..n {
        let (a, b) = (path[i], path[i + 1]);
        let (ux, uy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let ul = (ux * ux + uy * uy).sqrt();
        if ul == 0.0 {
            continue;
        }
        for j in (i + 2)..n.min(i + 5) {
            let (c, d) = (path[j], path[j + 1]);
            let (vx, vy) = ((d.x - c.x) as f64, (d.y - c.y) as f64);
            let vl = (vx * vx + vy * vy).sqrt();
            if vl == 0.0 {
                continue;
            }
            let cross = (ux * vy - uy * vx) / (ul * vl);
            let dot = (ux * vx + uy * vy) / (ul * vl);
            if cross.abs() < 1e-9 && dot < 0.0 {
                // distance of `c` from the line of leg i
                let dist = (((c.x - a.x) as f64) * uy - ((c.y - a.y) as f64) * ux).abs() / ul;
                if dist - (width as f64) < min_sep - 1.0 {
                    count += 1;
                }
            }
        }
    }
    count
}

/// Corners of a path as a person counts them: points closer than 1 µm are one point, and a
/// point where the direction turns by less than half a degree is none.
fn corners(path: &[Pt]) -> usize {
    let short = (tr_model::units::UNITS_PER_NM * 1000) as f64;
    let mut p: Vec<Pt> = Vec::with_capacity(path.len());
    for (i, q) in path.iter().enumerate() {
        match p.last() {
            Some(l) if l.dist(*q) < short => {
                // keep the true end point
                if i + 1 == path.len() && p.len() > 1 {
                    *p.last_mut().unwrap() = *q;
                }
            }
            _ => p.push(*q),
        }
    }
    let limit = 0.5f64.to_radians().sin();
    p.windows(3)
        .filter(|w| {
            let (ux, uy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
            let (vx, vy) = ((w[2].x - w[1].x) as f64, (w[2].y - w[1].y) as f64);
            let n = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
            n > 0.0 && (((ux * vy - uy * vx) / n).abs() > limit || ux * vx + uy * vy < 0.0)
        })
        .count()
}

/// Gloss the sections of `given`: each is replaced by the shortest clean candidate between its
/// fixed ends when that is shorter (by more than 1 µm) or as long with fewer corners.
pub fn gloss(
    world: &World,
    cp: &dyn ClearanceProvider,
    given: &[ItemId],
    settings: &GlossSettings,
    is_pair: &dyn Fn(NetId) -> bool,
) -> GlossResult {
    gloss_with(
        world,
        cp,
        given,
        settings,
        is_pair,
        &|_, _, _| None,
        &|_, _| None,
    )
}

/// The pad a section end `e` (layer `layer`, net `net`) enters centrally along `q - e`: the fixed point that Pad
/// Entry Stability `k` keeps, `e + (q − e)·k/10`.
fn stable_entry(
    e: Pt,
    q: Pt,
    k: u8,
    net: NetId,
    layer: LayerId,
    entry: &dyn Fn(Pt, NetId, LayerId) -> Option<PadEntry>,
) -> Option<Pt> {
    if k == 0 {
        return None;
    }
    let pad = entry(e, net, layer)?;
    let um = (tr_model::units::UNITS_PER_NM * 1000) as f64;
    if pad.centre.dist(e) > um || e == q {
        return None;
    }
    let dir = ((q.y - e.y) as f64).atan2((q.x - e.x) as f64).to_degrees();
    let off = (dir - pad.angle).rem_euclid(90.0);
    if off.min(90.0 - off) > 0.5 {
        return None;
    }
    let f = f64::from(k.min(10)) / 10.0;
    let p = Pt::new(
        e.x + ((q.x - e.x) as f64 * f).round() as Coord,
        e.y + ((q.y - e.y) as f64 * f).round() as Coord,
    );
    (p != e).then_some(p)
}

/// [`gloss`] with the Q-102 extras: `entry(p, net, layer)` = the pad a section may end on (Pad Entry Stability),
/// `pair_of(net, layer)` = the pair style when the net is a member of a differential pair: two given sections of the
/// pair's members whose ends face each other are glossed together as a pair ([`crate::glosspair`]); a member given
/// alone is glossed single-ended (`is_pair` still skips nets outright, for callers that want that).
#[allow(clippy::too_many_arguments)]
pub fn gloss_with(
    world: &World,
    cp: &dyn ClearanceProvider,
    given: &[ItemId],
    settings: &GlossSettings,
    is_pair: &dyn Fn(NetId) -> bool,
    entry: &dyn Fn(Pt, NetId, LayerId) -> Option<PadEntry>,
    pair_of: &dyn Fn(NetId, LayerId) -> Option<crate::diffpair::PairStyle>,
) -> GlossResult {
    let (secs, skipped) = sections(world, given, true, is_pair);
    let um = tr_model::units::UNITS_PER_NM as f64 * 1000.0;
    // new corners are snapped to the editor's file grid afterwards: keep the margin the
    // routers keep where copper stops at first contact
    let margin = WithMargin(cp, crate::item::SNAP_MARGIN);
    let cp: &dyn ClearanceProvider = &margin;
    let mut ov = Overlay::new(world);
    let mut res = GlossResult {
        skipped: skipped.clone(),
        ..Default::default()
    };
    let corner = CornerMode::Mitred45 {
        diagonal_first: false,
    };
    let partners = pair_partners(&secs, pair_of);
    let broken = broken_pairs(world, given, &skipped, pair_of);
    let mut done_pairs: BTreeSet<usize> = BTreeSet::new();
    for (si, s) in secs.iter().enumerate() {
        if done_pairs.contains(&si) {
            continue;
        }
        let before = path_length(&s.path);
        let c0 = corners(&s.path);
        let mut done = SectionResult {
            ids: s.ids.clone(),
            net: s.net,
            layer: s.layer,
            changed: false,
            before,
            after: before,
            corners_before: c0,
            corners_after: c0,
            width_before: s.width,
            width_after: s.width,
            note: None,
            arcs: 0,
            pair: false,
        };
        // pair mode: both members given
        if let Some(&(sj, st, ref npath)) = partners.get(&si) {
            done_pairs.insert(sj);
            let o = &secs[sj];
            let mut hide = hidden_for(world, s);
            hide.extend(hidden_for(world, o));
            let view = Hidden {
                inner: &ov,
                ids: &hide,
            };
            let mut other = SectionResult {
                ids: o.ids.clone(),
                net: o.net,
                before: path_length(&o.path),
                after: path_length(&o.path),
                corners_before: corners(&o.path),
                corners_after: corners(&o.path),
                pair: true,
                ..done.clone()
            };
            done.pair = true;
            let (pp, np) = if s.net == st.net_p {
                (&s.path, npath)
            } else {
                (npath, &s.path)
            };
            let got = crate::glosspair::gloss_pair(
                &view,
                cp,
                &st,
                pp,
                np,
                settings.effort == Effort::Strong,
                settings.max_walk_iterations,
            );
            if let Some((mp, mn)) = got {
                let (ms, mo) = if s.net == st.net_p {
                    (mp, mn)
                } else {
                    (mn, mp)
                };
                for (sec, path, r) in [(s, &ms, &mut done), (o, &mo, &mut other)] {
                    for id in &sec.ids {
                        ov.remove(*id);
                    }
                    for w in path.windows(2) {
                        let it = sec.segment(w[0], w[1], sec.width);
                        ov.add(it.clone());
                        res.tx.added.push(it);
                    }
                    res.tx.removed.extend(sec.ids.iter().copied());
                    r.changed = true;
                    r.after = path_length(path);
                    r.corners_after = corners(path);
                }
            }
            res.sections.push(done);
            res.sections.push(other);
            continue;
        }
        let (start0, end0) = (s.path[0], *s.path.last().unwrap());
        if start0 == end0 || (s.path.len() < 3 && !settings.rounded) {
            // a closed run or a single straight track: nothing to improve
            res.sections.push(done);
            continue;
        }
        // Pad Entry Stability: a centred pad entry keeps its first part
        let mut work = s.path.clone();
        let (mut head, mut tail) = (None, None);
        if !settings.rounded && work.len() >= 2 {
            let n = work.len();
            if let Some(f) = stable_entry(
                work[0],
                work[1],
                settings.entry_stability,
                s.net,
                s.layer,
                entry,
            ) {
                head = Some(work[0]);
                work[0] = f;
            }
            let n2 = work.len();
            if let Some(f) = stable_entry(
                work[n2 - 1],
                work[n2 - 2],
                settings.entry_stability,
                s.net,
                s.layer,
                entry,
            ) {
                tail = Some(work[n - 1]);
                work[n2 - 1] = f;
            }
        }
        let (start, end) = (work[0], *work.last().unwrap());
        if broken.contains(&(s.net, s.layer)) {
            res.sections.push(done);
            continue;
        }
        let hide = hidden_for(world, s);
        let (best, rounded) = {
            let view = Hidden {
                inner: &ov,
                ids: &hide,
            };
            let clean = |a: Pt, b: Pt| view.is_clear(&s.segment(a, b, s.width), cp);
            let tidy = |p: &[Pt]| -> Vec<Pt> {
                let mut cur = p.to_vec();
                for _ in 0..8 {
                    let next = optimize_path_mode(&cur, corner, &clean);
                    if path_length(&next) + 1.0 >= path_length(&cur) {
                        if corners(&next) < corners(&cur) {
                            cur = next;
                        }
                        break;
                    }
                    cur = next;
                }
                simplify(&mut cur);
                drop_jogs(&mut cur, &clean);
                cur
            };
            let min_sep = settings.miter_ratio * s.width as f64;
            let tight0 = tight_turns(&work, s.width, min_sep);
            // one round: the best candidate that beats `from` (shorter by more than 1 µm, or
            // as long with fewer corners)
            let round = |from: &[Pt]| -> Option<(f64, usize, Vec<Pt>)> {
                if from.len() < 3 {
                    return None;
                }
                let (l0, k0) = (path_length(from), corners(from));
                let mut cands: Vec<Vec<Pt>> = vec![tidy(from)];
                if settings.effort == Effort::Strong {
                    for diagonal_first in [false, true] {
                        let direct = shape(start, end, CornerMode::Mitred45 { diagonal_first });
                        if direct.windows(2).all(|w| clean(w[0], w[1])) {
                            let mut d = direct.clone();
                            drop_jogs(&mut d, &clean);
                            cands.push(d);
                        }
                        let style = TrackStyle {
                            width: s.width,
                            layer: s.layer,
                            net: s.net,
                        };
                        let w = walkaround(
                            &view,
                            cp,
                            &style,
                            direct,
                            WalkPolicy::Shortest,
                            settings.max_walk_iterations,
                        );
                        if w.status == WalkStatus::Done
                            && w.path.first() == Some(&start)
                            && w.path.last() == Some(&end)
                            && w.path.windows(2).all(|x| clean(x[0], x[1]))
                        {
                            cands.push(tidy(&w.path));
                        }
                    }
                }
                cands
                    .into_iter()
                    .filter(|c| {
                        c.len() >= 2
                            && c[0] == start
                            && *c.last().unwrap() == end
                            && c.windows(2).all(|w| octilinear(w[0], w[1]) && w[0] != w[1])
                            && tight_turns(c, s.width, min_sep) <= tight0
                    })
                    .map(|c| (path_length(&c), corners(&c), c))
                    .filter(|(l, k, _)| *l + um < l0 || (*l <= l0 + 1.0 && *k < k0))
                    .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))
            };
            // rounds until nothing beats the result (a tidied candidate can open a shorter one)
            let mut best: Option<(f64, usize, Vec<Pt>)> = None;
            for _ in 0..6 {
                let from = best.as_ref().map_or(&work[..], |b| &b.2[..]);
                match round(from) {
                    Some(b) => best = Some(b),
                    None => break,
                }
            }
            // the whole path again: the kept entry pieces in front / behind
            let full = |p: &[Pt]| -> Vec<Pt> {
                let mut v = Vec::with_capacity(p.len() + 2);
                v.extend(head);
                v.extend_from_slice(p);
                v.extend(tail);
                simplify(&mut v);
                v
            };
            let best = best.map(|(_, _, p)| full(&p));
            // Hugging Style Rounded: tangent arcs at the corners (fatter chords: the exported arc bulges up to the
            // chord tolerance outside them)
            let rounded = if settings.rounded {
                let base = best.clone().unwrap_or_else(|| s.path.clone());
                let tol = crate::model::arc_tolerance();
                let fat = s.width + 2 * tol;
                let ok = |q: &[Pt]| {
                    q.windows(2)
                        .all(|w| view.is_clear(&s.segment(w[0], w[1], fat), cp))
                };
                let (p, arcs) =
                    crate::line::round_corners(&base, s.width.saturating_mul(2), tol, &ok);
                (!arcs.is_empty()).then_some((base, p, arcs))
            } else {
                None
            };
            (best, rounded)
        };
        let new_path = match (&rounded, &best) {
            (Some((_, p, _)), _) => Some(p.clone()),
            (None, Some(p)) => Some(p.clone()),
            (None, None) => None,
        };
        if let Some(path) = new_path {
            for id in &s.ids {
                ov.remove(*id);
            }
            for w in path.windows(2) {
                if w[0] == w[1] {
                    continue;
                }
                let it = s.segment(w[0], w[1], s.width);
                ov.add(it.clone());
                res.tx.added.push(it);
            }
            res.tx.removed.extend(s.ids.iter().copied());
            done.changed = true;
            let measured = match &rounded {
                Some((base, _, arcs)) => {
                    done.arcs = arcs.len();
                    for a in arcs {
                        res.tx.arcs.push(crate::router::NewArc {
                            arc: *a,
                            layer: s.layer,
                            width: s.width,
                            net: s.net,
                        });
                    }
                    base.clone()
                }
                None => path.clone(),
            };
            done.after = path_length(&measured);
            done.corners_after = corners(&measured);
        }
        res.sections.push(done);
    }
    res.tx.removed.sort_unstable();
    res
}

/// The members (net, layer) of pairs given as a whole of which one track cannot move because other copper is attached
/// to it, e.g. a pad of its net beside it: that member falls into pieces and is no partner any more. Glossing the rest
/// one by one would take the pair apart, so it stays.
fn broken_pairs(
    world: &World,
    given: &[ItemId],
    skipped: &[(ItemId, Skip)],
    pair_of: &dyn Fn(NetId, LayerId) -> Option<crate::diffpair::PairStyle>,
) -> BTreeSet<(NetId, LayerId)> {
    let mut out = BTreeSet::new();
    for (id, _) in skipped.iter().filter(|(_, why)| *why == Skip::Branch) {
        let Some(t) = world.get(*id) else { continue };
        let Shape::Track { layer, .. } = t.shape else {
            continue;
        };
        let Some(st) = pair_of(t.net, layer) else {
            continue;
        };
        let partner = if t.net == st.net_p {
            st.net_n
        } else {
            st.net_p
        };
        // side by side: at most one track width more than the pair's gap between them
        let beside = given.iter().filter_map(|o| world.get(*o)).any(|o| {
            o.net == partner && o.on_layer(layer) && t.gap_to(o) <= (st.gap + st.width) as f64
        });
        if beside {
            out.extend([(st.net_p, layer), (st.net_n, layer)]);
        }
    }
    out
}

/// Given sections of the two members of one pair that face each other: section index → (partner index, the pair's
/// style, the partner's path oriented like the section). Each pair once (the lower index is the key).
fn pair_partners(
    secs: &[Section],
    pair_of: &dyn Fn(NetId, LayerId) -> Option<crate::diffpair::PairStyle>,
) -> BTreeMap<usize, (usize, crate::diffpair::PairStyle, Vec<Pt>)> {
    let mut out = BTreeMap::new();
    let mut used = BTreeSet::new();
    for (i, a) in secs.iter().enumerate() {
        if used.contains(&i) {
            continue;
        }
        let Some(st) = pair_of(a.net, a.layer) else {
            continue;
        };
        let partner = if a.net == st.net_p {
            st.net_n
        } else {
            st.net_p
        };
        let hit = secs.iter().enumerate().find_map(|(j, b)| {
            (j != i && !used.contains(&j) && b.net == partner && b.layer == a.layer)
                .then(|| crate::glosspair::match_ends(&a.path, &b.path, st.pitch()).map(|p| (j, p)))
                .flatten()
        });
        if let Some((j, p)) = hit {
            used.insert(i);
            used.insert(j);
            out.insert(i, (j, st, p));
        }
    }
    out
}

/// Width limits for [`retrace`]: the rule minimum and the width asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidthTarget {
    pub min: Coord,
    pub target: Coord,
}

/// Retrace the sections of `given`: the path stays, the width becomes the largest value up to
/// `width_for(net, layer, present width).target` (not below `.min`) at which every track of the
/// section is clean – on the 1 µm grid. Nothing is pushed.
pub fn retrace(
    world: &World,
    cp: &dyn ClearanceProvider,
    given: &[ItemId],
    width_for: &dyn Fn(NetId, LayerId, Coord) -> Option<WidthTarget>,
    is_pair: &dyn Fn(NetId) -> bool,
) -> GlossResult {
    retrace_with(world, cp, given, width_for, is_pair, false, &|_, _| None)
}

/// [`retrace`] with the Q-102 extras: `arcs` – the chords of given imported arcs are retraced too (the arc's new width
/// goes to [`GlossResult::arc_widths`], its chords stay out of `tx`); `pair_for(net, layer)` = the style (width and
/// gap already the ones asked for) of the differential pair the net belongs to: two given sections of its members that
/// face each other are retraced together – the centre line stays, the members are offset again for the new width /
/// gap ([`crate::glosspair::retrace_pair`]); a member given alone is retraced single-ended.
pub fn retrace_with(
    world: &World,
    cp: &dyn ClearanceProvider,
    given: &[ItemId],
    width_for: &dyn Fn(NetId, LayerId, Coord) -> Option<WidthTarget>,
    is_pair: &dyn Fn(NetId) -> bool,
    arcs: bool,
    pair_for: &dyn Fn(NetId, LayerId) -> Option<crate::diffpair::PairStyle>,
) -> GlossResult {
    let (secs, skipped) = sections_ex(world, given, false, is_pair, arcs);
    let chord_extra = 2 * crate::model::arc_tolerance();
    let partners = pair_partners(&secs, pair_for);
    let mut done_pairs: BTreeSet<usize> = BTreeSet::new();
    let um = tr_model::units::UNITS_PER_NM * 1000;
    let margin = WithMargin(cp, crate::item::SNAP_MARGIN);
    let mut ov = Overlay::new(world);
    let mut res = GlossResult {
        skipped,
        ..Default::default()
    };
    for (si, s) in secs.iter().enumerate() {
        if done_pairs.contains(&si) {
            continue;
        }
        let len = path_length(&s.path);
        let c0 = corners(&s.path);
        let mut done = SectionResult {
            ids: s.ids.clone(),
            net: s.net,
            layer: s.layer,
            changed: false,
            before: len,
            after: len,
            corners_before: c0,
            corners_after: c0,
            width_before: s.width,
            width_after: s.width,
            note: None,
            arcs: 0,
            pair: false,
        };
        // pair mode: both members given – centre line kept, members offset again
        if let Some(&(sj, st, ref npath)) = partners.get(&si) {
            done_pairs.insert(sj);
            let o = &secs[sj];
            let mut hide = hidden_for(world, s);
            hide.extend(hidden_for(world, o));
            let view = Hidden {
                inner: &ov,
                ids: &hide,
            };
            let mut other = SectionResult {
                ids: o.ids.clone(),
                net: o.net,
                before: path_length(&o.path),
                after: path_length(&o.path),
                corners_before: corners(&o.path),
                corners_after: corners(&o.path),
                width_before: o.width,
                width_after: o.width,
                pair: true,
                ..done.clone()
            };
            done.pair = true;
            let (pp, np) = if s.net == st.net_p {
                (&s.path, npath)
            } else {
                (npath, &s.path)
            };
            let unchanged = s.width == st.width
                && o.width == st.width
                && pp.len() == np.len()
                && pp
                    .iter()
                    .zip(np.iter())
                    .all(|(a, b)| (a.dist(*b) - st.pitch() as f64).abs() < 1000.0);
            if unchanged {
                res.sections.push(done);
                res.sections.push(other);
                continue;
            }
            match crate::glosspair::retrace_pair(&view, &margin, &st, pp, np) {
                Some((mp, mn)) => {
                    let (ms, mo) = if s.net == st.net_p {
                        (mp, mn)
                    } else {
                        (mn, mp)
                    };
                    for (sec, path, r) in [(s, &ms, &mut done), (o, &mo, &mut other)] {
                        for id in &sec.ids {
                            ov.remove(*id);
                        }
                        for w in path.windows(2) {
                            let it = sec.segment(w[0], w[1], st.width);
                            ov.add(it.clone());
                            res.tx.added.push(it);
                        }
                        res.tx.removed.extend(sec.ids.iter().copied());
                        r.changed = true;
                        r.width_after = st.width;
                        r.after = path_length(path);
                    }
                }
                None => {
                    done.note = Some(RetraceNote::NoRoom);
                    other.note = Some(RetraceNote::NoRoom);
                }
            }
            res.sections.push(done);
            res.sections.push(other);
            continue;
        }
        // an imported arc (its chords are one section, wider than the arc by the chord tolerance)
        let arc = arcs && s.ids.iter().all(|id| is_chord(world, *id));
        let extra = if arc { chord_extra } else { 0 };
        let Some(t) = width_for(s.net, s.layer, s.width - extra) else {
            done.note = Some(RetraceNote::NoRule);
            res.sections.push(done);
            continue;
        };
        let t = WidthTarget {
            min: t.min + extra,
            target: t.target + extra,
        };
        let target = t.target.max(t.min);
        if target == s.width {
            res.sections.push(done);
            continue;
        }
        let hide = hidden_for(world, s);
        let fits = |w: Coord| {
            let view = Hidden {
                inner: &ov,
                ids: &hide,
            };
            s.path
                .windows(2)
                .all(|p| view.is_clear(&s.segment(p[0], p[1], w), &margin))
        };
        let new = if target < s.width {
            // narrower copper only moves away from everything
            Some(target)
        } else if fits(target) {
            Some(target)
        } else {
            // largest fitting width in [lo, target) on the 1 µm grid; `lo` must fit itself
            let lo = s.width.max(t.min);
            let lo = (lo + um - 1) / um * um;
            if lo < target && fits(lo) {
                let (mut a, mut b) = (lo / um, target / um);
                while b - a > 1 {
                    let m = (a + b) / 2;
                    if fits(m * um) {
                        a = m;
                    } else {
                        b = m;
                    }
                }
                done.note = Some(RetraceNote::Reduced);
                Some(a * um).filter(|w| *w != s.width)
            } else {
                done.note = Some(if s.width < t.min {
                    RetraceNote::BelowMinimum
                } else {
                    RetraceNote::NoRoom
                });
                None
            }
        };
        if let Some(w) = new {
            for id in &s.ids {
                ov.remove(*id);
            }
            for p in s.path.windows(2) {
                let it = s.segment(p[0], p[1], w);
                ov.add(it.clone());
                if !arc {
                    res.tx.added.push(it);
                }
            }
            if arc {
                res.arc_widths.push((s.ids[0], w - extra));
            } else {
                res.tx.removed.extend(s.ids.iter().copied());
            }
            done.changed = true;
            done.width_after = w - extra;
            done.width_before = s.width - extra;
        }
        res.sections.push(done);
    }
    res.tx.removed.sort_unstable();
    res
}

/// Distance helper for tests and callers: length of a section's path.
pub fn length(s: &Section) -> f64 {
    s.path.windows(2).map(|w| w[0].dist(w[1])).sum()
}
