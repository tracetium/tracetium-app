//! Drag of existing copper (DESIGN.md §3.6): a track segment (moves perpendicular to itself,
//! neighbours re-attached), a corner (vertex follows the cursor, both legs re-shaped), or a
//! via (attached stubs re-shaped; via and stubs push together). The new geometry then pushes
//! with shove, or – without shove – the motion is limited to the largest collision-free
//! fraction (bisection).
//!
//! Stateless per update: every call starts from the original world, so a drag is
//! `drag_*(world, …, cursor)` per mouse move and the last result is the transaction.

use crate::geom::{Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, ItemId, LayerId, NetId, Shape, WithMargin};
use crate::line::{shape, CornerMode};
use crate::router::RouteMode;
use crate::shove::{
    chain_of, shove_heads, Chain, Head, Overlay, ShoveError, ShoveResult, ShoveSettings,
    ShoveStats, ViaSpec,
};
use crate::world::{Obstacles, World};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragError {
    /// The item is not a movable track (locked, or not a track).
    NotMovable(ItemId),
    /// The item is not a via.
    NotAVia(ItemId),
    /// No parallel segment of the partner net next to the dragged pair segment.
    NoPartner(ItemId),
}

/// Result of one drag update; `removed` + `added` is the transaction.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragResult {
    /// Base items replaced (the dragged chain(s) and shoved chains), ascending.
    pub removed: Vec<ItemId>,
    /// New geometry (ids 0).
    pub added: Vec<Item>,
    /// Items in conflict (HighlightCollisions mode only).
    pub collisions: Vec<ItemId>,
    /// Fraction of the requested motion applied (1.0 = all; < 1 when limited).
    pub applied: f64,
    /// Why shove could not take the full motion (then the motion was limited).
    pub shove_fallback: Option<ShoveError>,
    /// Arcs of re-rounded imported arcs in `added` (`DragSession` with
    /// [`DragSettings::reround_arcs`]; `added` holds their chords).
    pub arcs: Vec<crate::router::NewArc>,
    /// Shove diagnostics of this update (zero without a shove).
    pub shove: ShoveStats,
}

/// Drag settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragSettings {
    pub mode: RouteMode,
    pub corner: CornerMode,
    pub shove: ShoveSettings,
    /// Bisection steps when the motion has to be limited.
    pub limit_steps: u32,
    /// Shove mode: free vias in the way are pushed along the motion (incremental shove in
    /// `push_steps` steps, so nothing is jumped over) instead of stopping the drag.
    pub push_vias: bool,
    pub push_steps: u32,
    /// Most shove attempts (each a full shove) of the bisections that follow a failed shove
    /// at the sweep's reachable fraction, over all variant passes of one update (run 82:
    /// bounds the worst frame of far via-pair drags; the sweep's own limit still bisects to
    /// `limit_steps`).
    pub shove_bisect_steps: u32,
    /// Shove work ([`crate::shove::shove_work`]: examined pusher segments, ≈ 2.2 µs each on
    /// the test container) after which no further fallback shove attempt is started in one
    /// update (run 83: far via-pair drags spent ≈ 2 900 units – 6.5 ms – in 10 shoves).
    /// The shove at the sweep's reachable fraction is always tried.
    pub shove_work_cap: u64,
    /// Work of one [`DragSession`] update (shove work plus the drag's own checks – variant
    /// builds, member checks, sweep collision checks – in the same ≈ 2.2 µs units) after which
    /// the update stops before its next uncarried check or shove and shows the last preview;
    /// the next updates at the same cursor continue from the carried checks and settle on
    /// exactly the unbudgeted result (run 84: far via-pair drags spent ≈ 5 000 units, 13 ms, in
    /// one update). Stateless drag calls are never cut.
    pub frame_work_cap: u64,
    /// Moved imported arcs get arcs again in `DragSession` ([`crate::reround`]).
    pub reround_arcs: bool,
    /// Most shove work one shove of the drag (a fallback attempt or an incremental via-push
    /// step) may examine before it fails ([`ShoveSettings::max_work`], run 88). Such a shove is
    /// atomic: the frame cap cannot cut it, and on hostile pair drags single shoves examined
    /// 50 000 segments (≈ 100 – 150 ms frames). Applies to stateless calls and sessions alike.
    pub attempt_work_cap: u64,
    /// Vertex Action Smooth (Q-125): a corner drag puts tangent arcs of this radius (½, ¼ as
    /// fall-backs) on the corners of the re-shaped chain ([`crate::reround::smooth_corners`]);
    /// 0 = sharp corners.
    pub smooth_radius: Coord,
    /// Hugging Style of the corners of the dragged and pushed copper (`DragSession`; Q-129).
    pub hugging: Hugging,
}

/// Hugging Style while sliding (Shift+Space cycles; Q-129): the shape of the corners the drag makes in the dragged
/// copper and in the copper it pushes ([`crate::reround::hug_corners`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hugging {
    /// 45° corners (the router's own shapes).
    #[default]
    Deg45,
    /// Arcs where a corner wraps a round obstacle (via, round pad, track end), centred on it; 45° at straight edges.
    Mixed,
    /// A tangent arc at every corner (twice the track width; one width, ½ width where that does not fit).
    Rounded,
}

impl Default for DragSettings {
    fn default() -> Self {
        DragSettings {
            mode: RouteMode::Shove,
            corner: CornerMode::Mitred45 {
                diagonal_first: false,
            },
            shove: ShoveSettings::default(),
            limit_steps: 10,
            push_vias: true,
            push_steps: 8,
            shove_bisect_steps: SHOVE_BISECT,
            shove_work_cap: SHOVE_WORK_CAP,
            frame_work_cap: FRAME_WORK_CAP,
            reround_arcs: true,
            attempt_work_cap: ATTEMPT_WORK_CAP,
            smooth_radius: 0,
            hugging: Hugging::Deg45,
        }
    }
}

fn unit(a: Pt, b: Pt) -> (f64, f64) {
    let l = a.dist(b).max(1.0);
    ((b.x - a.x) as f64 / l, (b.y - a.y) as f64 / l)
}

fn add(p: Pt, x: f64, y: f64) -> Pt {
    Pt::new(p.x + x.round() as Coord, p.y + y.round() as Coord)
}

/// Point where the line through `p` with direction `d` meets the line through `q` with
/// direction `e`; `None` if (nearly) parallel. Returns (point, parameter along d).
fn meet(p: Pt, d: (f64, f64), q: Pt, e: (f64, f64)) -> Option<(Pt, f64)> {
    let den = d.0 * e.1 - d.1 * e.0;
    if den.abs() < 1e-9 {
        return None;
    }
    let (wx, wy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
    let t = (wx * e.1 - wy * e.0) / den;
    Some((add(p, d.0 * t, d.1 * t), t))
}

/// New chain path for dragging segment `i` (vertices i, i+1) by `t` along its left normal.
fn segment_path(path: &[Pt], i: usize, t: f64) -> Vec<Pt> {
    let (a, b) = (path[i], path[i + 1]);
    let u = unit(a, b);
    let n = (-u.1, u.0);
    let (na, nb) = (add(a, n.0 * t, n.1 * t), add(b, n.0 * t, n.1 * t));
    let s = t.signum();
    let k = t.abs();
    // start side
    let mut out: Vec<Pt> = Vec::new();
    let start = if i > 0 {
        let d = unit(path[i - 1], a);
        match meet(path[i - 1], d, na, u) {
            Some((x, along)) if along > 0.0 => Some((i - 1, x)),
            _ => None,
        }
    } else {
        None
    };
    let (keep_to, first) = match start {
        Some((j, x)) => (j, x),
        // 45° connector from the fixed vertex: forward |t| and over t
        None => (i, add(a, u.0 * k + n.0 * k * s, u.1 * k + n.1 * k * s)),
    };
    out.extend_from_slice(&path[..=keep_to]);
    // end side
    let end = if i + 2 < path.len() {
        let d = unit(b, path[i + 2]);
        // walk backwards from path[i+2] along -d
        match meet(path[i + 2], (-d.0, -d.1), nb, u) {
            Some((x, along)) if along > 0.0 => Some((i + 2, x)),
            _ => None,
        }
    } else {
        None
    };
    let (resume, last) = match end {
        Some((j, x)) => (j, x),
        None => (
            i + 1,
            add(b, -u.0 * k + n.0 * k * s, -u.1 * k + n.1 * k * s),
        ),
    };
    out.push(first);
    out.push(last);
    out.extend_from_slice(&path[resume..]);
    crate::geom::simplify(&mut out);
    out
}

/// Finish a drag: given `make(f)` → new chain geometry for the fraction `f` of the motion,
/// shove (Shove mode) or limit the motion.
/// Vias moving with the dragged chains: their ids, via `k`'s item at fraction `f` of the
/// motion (`at(k, f)`), and for every dragged chain the index of the via it ends in.
#[derive(Clone)]
struct ViaDrag<'a> {
    ids: Vec<ItemId>,
    at: &'a dyn Fn(usize, f64) -> Item,
    of_chain: Vec<usize>,
}

fn finish(
    world: &World,
    cp: &dyn ClearanceProvider,
    chains: &[Chain],
    make: &dyn Fn(f64) -> Vec<Vec<Pt>>,
    s: &DragSettings,
    via: Option<ViaDrag>,
    pair_centre: Option<f64>,
) -> DragResult {
    if s.mode == RouteMode::HugAndPush {
        return hug_and_push(world, cp, chains, make, s, via, pair_centre);
    }
    let tries = ShoveBudget::new(s);
    finish_above(world, cp, chains, make, s, via, pair_centre, 0.0, &tries)
}

/// HugNPush while sliding (DESIGN.md §3.104, Q-102): the dragged copper stops at the first obstacle (the Stop result)
/// while the requested motion goes at most one hug zone past that contact – it hugs the obstacle –; beyond the hug
/// zone the obstacle is pushed (exactly the Push result). Hug zone = the widest dragged track, or the largest dragged
/// via's diameter.
fn hug_and_push(
    world: &World,
    cp: &dyn ClearanceProvider,
    chains: &[Chain],
    make: &dyn Fn(f64) -> Vec<Vec<Pt>>,
    s: &DragSettings,
    via: Option<ViaDrag>,
    pair_centre: Option<f64>,
) -> DragResult {
    let stop_s = DragSettings {
        mode: RouteMode::Walkaround,
        ..*s
    };
    let stop = finish(world, cp, chains, make, &stop_s, via.clone(), pair_centre);
    if stop.applied >= 1.0 {
        return stop;
    }
    // how far the request goes past the stop: the largest motion of a point between the two
    let (at_stop, at_full) = (make(stop.applied), make(1.0));
    let mut short: f64 = at_stop
        .iter()
        .zip(at_full.iter())
        .flat_map(|(a, b)| a.iter().zip(b.iter()).map(|(p, q)| p.dist(*q)))
        .fold(0.0, f64::max);
    let mut hug = chains.iter().map(|c| c.width).max().unwrap_or(0) as f64;
    if let Some(v) = &via {
        for k in 0..v.ids.len() {
            let (a, b) = ((v.at)(k, stop.applied), (v.at)(k, 1.0));
            if let (
                Shape::Via {
                    p: pa, diameter, ..
                },
                Shape::Via { p: pb, .. },
            ) = (a.shape, b.shape)
            {
                short = short.max(pa.dist(pb));
                hug = hug.max(diameter as f64);
            }
        }
    }
    if short <= hug {
        return stop;
    }
    let push_s = DragSettings {
        mode: RouteMode::Shove,
        ..*s
    };
    finish(world, cp, chains, make, &push_s, via, pair_centre)
}

/// `finish` for a caller that only uses the result when its applied fraction exceeds `floor`
/// (a second variant pass behind one that reached `floor`): fractions ≤ `floor` are never
/// shoved – the limit bisection treats them as reachable and searches above, on the same
/// dyadic grid as `finish` – and a motion stopped at or below `floor` returns at once
/// (applied 0). Above `floor` the evaluations are exactly those of `finish`.
#[allow(clippy::too_many_arguments)]
fn finish_above(
    world: &World,
    cp: &dyn ClearanceProvider,
    chains: &[Chain],
    make: &dyn Fn(f64) -> Vec<Vec<Pt>>,
    s: &DragSettings,
    via: Option<ViaDrag>,
    pair_centre: Option<f64>,
    floor: f64,
    tries: &ShoveBudget,
) -> DragResult {
    let call = carry_call();
    // run 84: the variant paths of a fraction are carried to the refining updates
    let make_raw = make;
    let make = |f: f64| -> Vec<Vec<Pt>> {
        if let Some(p) = carry_make(call, f) {
            return p;
        }
        let p = make_raw(f);
        CARRY.with(|c| {
            if let Some(c) = c.borrow_mut().as_mut() {
                c.makes.push((call, f.to_bits(), p.clone()));
            }
        });
        p
    };
    let make = &make;
    let mut old: Vec<ItemId> = chains.iter().flat_map(|c| c.ids.iter().copied()).collect();
    // A dragged diff pair: new member legs must keep the pair's centre distance to the other
    // member (the world checks never see the members against each other). Unchanged legs are
    // exempt (stubs at the start pads may be closer).
    let orig_legs: std::collections::BTreeSet<(Pt, Pt)> = chains
        .iter()
        .flat_map(|c| c.path.windows(2).map(|w| (w[0].min(w[1]), w[0].max(w[1]))))
        .collect();
    let pair_conflict = |paths: &[Vec<Pt>]| -> bool {
        let Some(min_c) = pair_centre else {
            return false;
        };
        let [p, n] = paths else { return false };
        let new = |a: Pt, b: Pt| !orig_legs.contains(&(a.min(b), a.max(b)));
        p.windows(2).any(|x| {
            n.windows(2).any(|y| {
                (new(x[0], x[1]) || new(y[0], y[1]))
                    && crate::geom::dist_seg_seg(x[0], x[1], y[0], y[1]) < min_c
            })
        })
    };
    if let Some(v) = &via {
        old.extend(v.ids.iter().copied());
    }
    // Dragged copper of several nets (a diff pair, a via pair): the members never push each
    // other (friendly nets), so the result is verified as a whole – every new item against
    // the board left by the shove and against the other new items. Pairs of unchanged legs
    // are exempt.
    let multi_net = {
        let mut n: Vec<NetId> = chains.iter().map(|c| c.net).collect();
        if let Some(v) = &via {
            n.extend(
                v.ids
                    .iter()
                    .filter_map(|id| world.get(*id))
                    .map(|it| it.net),
            );
        }
        n.sort_unstable();
        n.dedup();
        n.len() > 1
    };

    // new geometry at fraction f: chains (+ the via; the via's f is carried in the last path)
    let build_f = |paths: &[Vec<Pt>], f: Option<f64>| -> Vec<Item> {
        let mut v: Vec<Item> = chains
            .iter()
            .zip(paths)
            .flat_map(|(c, p)| {
                p.windows(2)
                    .map(|w| c.segment(w[0], w[1]))
                    .collect::<Vec<_>>()
            })
            .collect();
        if let (Some(vd), Some(f)) = (&via, f) {
            v.extend((0..vd.ids.len()).map(|k| (vd.at)(k, f)));
        }
        v
    };
    // the board without the dragged copper, built once (run 83: was rebuilt by each of the
    // ≈ 70 collision checks of a far via-pair drag)
    let mut without = Overlay::new(world);
    for id in &old {
        without.remove(*id);
    }
    let collisions_of = |items: &[Item]| -> Vec<ItemId> {
        let _p = crate::prof::scope("drag.collisions");
        // ≈ 0.85 µs per item and query (run 84 profile): a third of a work unit
        add_check_work(items.len().div_ceil(3) as u64);
        let ov = &without;
        let mut v: Vec<ItemId> = items.iter().flat_map(|it| ov.colliding(it, cp)).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let try_shove_in = |world: &World, f: f64| -> Result<ShoveResult, ShoveError> {
        let paths = make(f);
        // a dragged segment / corner: the chain is a head anchored at both ends. A dragged
        // via: every stub is a head ending in the via (free end, the via disc widens its tip
        // and pushes on the via's other layers); without stubs the via is a lone-via head.
        let vias: Vec<Item> = via
            .as_ref()
            .map(|vd| (0..vd.ids.len()).map(|k| (vd.at)(k, f)).collect())
            .unwrap_or_default();
        let specs: Vec<(Pt, ViaSpec)> = vias
            .iter()
            .map(|it| match it.shape {
                Shape::Via {
                    p,
                    diameter,
                    layers,
                } => (
                    p,
                    ViaSpec {
                        at: p,
                        diameter,
                        layers,
                    },
                ),
                _ => unreachable!("ViaDrag yields vias"),
            })
            .collect();
        let of_chain: &[usize] = via.as_ref().map_or(&[], |vd| &vd.of_chain);
        // chains of other nets dragged together (a diff pair) never push each other; vias of
        // a dragged via pair count the same
        let mut nets: Vec<NetId> = chains.iter().map(|c| c.net).collect();
        nets.extend(vias.iter().map(|v| v.net));
        nets.sort_unstable();
        nets.dedup();
        let friendly_of =
            |net: NetId| -> Vec<NetId> { nets.iter().copied().filter(|n| *n != net).collect() };
        let friendly: Vec<Vec<NetId>> = chains.iter().map(|c| friendly_of(c.net)).collect();
        // a via no dragged chain ends in is a lone-via head
        let lone: Vec<(usize, Vec<Pt>, Vec<NetId>)> = (0..specs.len())
            .filter(|k| !of_chain.contains(k))
            .map(|k| (k, vec![specs[k].0], friendly_of(vias[k].net)))
            .collect();
        let mut heads: Vec<Head> = chains
            .iter()
            .zip(&paths)
            .zip(&friendly)
            .enumerate()
            .map(|(i, ((c, p), fr))| {
                let spec = of_chain.get(i).map(|&k| specs[k].1);
                Head {
                    path: p,
                    width: c.width,
                    net: c.net,
                    layer: c.layer,
                    via: spec,
                    exclude: &old,
                    anchored_end: spec.is_none(),
                    free_ends: false,
                    friendly: fr,
                    discs: &[],
                }
            })
            .collect();
        // A via pair with at most one stub per via and layer: one head per layer of the span,
        // stub(p) – via p – via n – stub(n) with both discs (via diameter), so a victim goes
        // around the pair as one obstacle – two separate heads would push it into the gap
        // between the vias from both sides (and a victim moved by one head must not land on
        // another head).
        let u_heads: Option<Vec<PairHead>> = match specs[..] {
            [(vp, a), (vn, b)] => {
                let (l0, l1) = (a.layers.0.max(b.layers.0), a.layers.1.min(b.layers.1));
                let on = |k: usize, l: LayerId| -> Vec<usize> {
                    (0..chains.len())
                        .filter(|&i| of_chain[i] == k && chains[i].layer == l)
                        .collect()
                };
                let fits = chains.iter().all(|c| (l0..=l1).contains(&c.layer))
                    && (l0..=l1).all(|l| on(0, l).len() <= 1 && on(1, l).len() <= 1);
                fits.then(|| {
                    (l0..=l1)
                        .map(|l| {
                            let (pp, nn) = (on(0, l).first().copied(), on(1, l).first().copied());
                            let mut path = pp.map_or_else(|| vec![vp], |i| paths[i].clone());
                            match nn {
                                Some(j) => path.extend(paths[j].iter().rev()),
                                None => path.push(vn),
                            }
                            let ends = match (pp, nn) {
                                (Some(_), Some(_)) => Cap2::Both,
                                (Some(_), None) => Cap2::Start,
                                (None, Some(_)) => {
                                    path.reverse();
                                    Cap2::Start
                                }
                                (None, None) => Cap2::Free,
                            };
                            let width = pp
                                .into_iter()
                                .chain(nn)
                                .map(|i| chains[i].width)
                                .max()
                                .unwrap_or(0);
                            (l, path, width, ends)
                        })
                        .collect()
                })
            }
            _ => None,
        };
        let u_discs: Vec<(Pt, Coord)> = specs.iter().map(|(p, v)| (*p, v.diameter)).collect();
        let u_friendly = friendly_of(vias.first().map_or(crate::item::NO_NET, |v| v.net));
        if let Some(us) = &u_heads {
            heads.clear();
            for (l, path, width, ends) in us {
                heads.push(Head {
                    path,
                    width: *width,
                    net: vias[0].net,
                    layer: *l,
                    via: None,
                    exclude: &old,
                    anchored_end: *ends == Cap2::Both,
                    free_ends: *ends == Cap2::Free,
                    friendly: &u_friendly,
                    discs: &u_discs,
                });
            }
        }
        let lone = if u_heads.is_some() { Vec::new() } else { lone };
        for (k, path, fr) in &lone {
            heads.push(Head {
                path,
                width: 0,
                net: vias[*k].net,
                layer: specs[*k].1.layers.0,
                via: Some(specs[*k].1),
                exclude: &old,
                anchored_end: false,
                free_ends: false,
                friendly: fr,
                discs: &[],
            });
        }
        shove_heads(
            world,
            cp,
            &heads,
            ShoveSettings {
                max_work: s.shove.max_work.min(s.attempt_work_cap),
                ..s.shove
            },
        )
    };
    let try_shove = |f: f64| try_shove_in(world, f);
    let result = |f: f64, paths: Vec<Vec<Pt>>, shoved: ShoveResult, fallback| {
        let mut removed = old.clone();
        let shove = shoved.stats();
        removed.extend(shoved.removed);
        removed.sort_unstable();
        removed.dedup();
        let mut added = build_f(&paths, Some(f));
        added.extend(shoved.added);
        DragResult {
            removed,
            added,
            collisions: Vec::new(),
            applied: f,
            shove_fallback: fallback,
            arcs: Vec::new(),
            shove,
        }
    };
    let verified = |r: &DragResult| -> bool {
        if !multi_net {
            return true;
        }
        let cp = &WithMargin(cp, VERIFY_MARGIN);
        add_check_work(r.added.len().div_ceil(3) as u64);
        let mut ov = Overlay::new(world);
        for id in &r.removed {
            ov.remove(*id);
        }
        let mut kept: std::collections::BTreeSet<ItemId> = Default::default();
        for it in &r.added {
            let unchanged = match it.shape {
                Shape::Track { a, b, .. } => orig_legs.contains(&(a.min(b), a.max(b))),
                _ => false,
            };
            if ov
                .colliding(it, cp)
                .iter()
                .any(|h| !(unchanged && kept.contains(h)))
            {
                return false;
            }
            let id = ov.add(it.clone());
            if unchanged {
                kept.insert(id);
            }
        }
        true
    };
    match s.mode {
        RouteMode::HighlightCollisions => {
            let full = make(1.0);
            let items = build_f(&full, Some(1.0));
            let mut r = result(1.0, full, ShoveResult::default(), None);
            r.collisions = collisions_of(&items);
            r
        }
        // the two router-only modes map onto the drag's own: hug-and-push pushes, stop-at-first
        // stops at the first contact (DESIGN.md §3.98)
        RouteMode::Shove
        | RouteMode::Walkaround
        | RouteMode::HugAndPush
        | RouteMode::StopAtFirst => {
            let shove = matches!(s.mode, RouteMode::Shove | RouteMode::HugAndPush);
            // 1. sweep the motion: first contact with copper that cannot give way (everything
            //    in walkaround mode; locked items and vias with shove) – no jumping over obstacles
            let fixed = |id: &ItemId| {
                world
                    .get(*id)
                    .is_some_and(|o| o.locked || matches!(o.shape, Shape::Via { .. }))
            };
            // run 88: new legs and moved vias keep `SNAP_MARGIN` from what stops the sweep –
            // the limit bisection below lands within a nanometre of first contact (unchanged
            // legs are tested exactly: they may lie at the exact clearance already)
            let margin = WithMargin(cp, crate::item::SNAP_MARGIN);
            let sweep_hits = |items: &[Item]| -> Vec<ItemId> {
                let _p = crate::prof::scope("drag.collisions");
                add_check_work(items.len().div_ceil(3) as u64);
                let ov = &without;
                let mut v: Vec<ItemId> = items
                    .iter()
                    .flat_map(|it| {
                        let unchanged = match it.shape {
                            Shape::Track { a, b, .. } => orig_legs.contains(&(a.min(b), a.max(b))),
                            _ => false,
                        };
                        if unchanged {
                            ov.colliding(it, cp)
                        } else {
                            ov.colliding(it, &margin)
                        }
                    })
                    .collect();
                v.sort_unstable();
                v.dedup();
                v
            };
            let blocker = |f: f64| -> Option<ItemId> {
                if let Some(r) = carry_block(call, f) {
                    return r;
                }
                let _p = crate::prof::scope("drag.sweep");
                let items = build_f(&make(f), Some(f));
                let r = sweep_hits(&items)
                    .into_iter()
                    .find(|id| !shove || fixed(id));
                CARRY.with(|c| {
                    if let Some(c) = c.borrow_mut().as_mut() {
                        c.blocks.push((call, f.to_bits(), r));
                    }
                });
                r
            };
            // run 84: an uncarried check past the frame work aborts the update
            let stop = |f: f64| carry_block(call, f).is_none() && tries.abort(0);
            let aborted = || {
                let paths: Vec<Vec<Pt>> = chains.iter().map(|c| c.path.clone()).collect();
                let mut r = result(0.0, paths, ShoveResult::default(), None);
                r.removed.clear();
                r.added.clear();
                r
            };
            let mut fallback = None;
            let n = sweep_steps(chains, &make(1.0), via.as_ref());
            let mut f_ok = 1.0;
            for k in 1..=n {
                let f = k as f64 / n as f64;
                if stop(f) {
                    return aborted();
                }
                if let Some(id) = blocker(f) {
                    fallback = Some(ShoveError::HitFixed(id));
                    let (mut lo, mut hi) = ((k - 1) as f64 / n as f64, f);
                    for _ in 0..s.limit_steps {
                        let mid = (lo + hi) / 2.0;
                        if stop(mid) {
                            return aborted();
                        }
                        if blocker(mid).is_none() {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    f_ok = lo;
                    break;
                }
            }
            if !shove {
                fallback = None;
            }
            // 1b. stopped by a free via: push it along instead (incremental shove)
            let via_stop = match fallback {
                Some(ShoveError::HitFixed(id)) => world
                    .get(id)
                    .is_some_and(|o| !o.locked && matches!(o.shape, Shape::Via { .. })),
                _ => false,
            };
            if shove && s.push_vias && via_stop {
                let _pp = crate::prof::scope("drag.push_incremental");
                // run 86: the steps are carried and charged to the frame like the attempts; an
                // uncarried step that would end past the frame cap aborts the update
                let push_step = |wk: &World, f: f64| -> Option<Result<ShoveResult, ShoveError>> {
                    if let Some(r) = carry_push_get(call, f) {
                        return Some(r);
                    }
                    if tries.abort(tries.attempt_max.get()) {
                        return None;
                    }
                    let w0 = crate::shove::shove_work();
                    let r = try_shove_in(wk, f);
                    let w = crate::shove::shove_work() - w0;
                    crate::prof::count("drag.push_work_n", w as f64);
                    tries.push_work.set(tries.push_work.get() + w);
                    tries.attempt_max.set(tries.attempt_max.get().max(w));
                    carry_push_put(call, f, &r);
                    Some(r)
                };
                let pushed = push_incremental(
                    world,
                    &|f| sweep_hits(&build_f(&make(f), Some(f))),
                    &push_step,
                    &|f, sh, fb| result(f, make(f), sh, fb),
                    s,
                );
                if pushed == Pushed::Aborted {
                    return aborted();
                }
                if let Pushed::Done(r) = pushed {
                    // the members / vias against each other where the motion stops
                    if !pair_conflict(&make(r.applied)) && verified(&r) {
                        return r;
                    }
                }
            }
            // 2. shove at the reachable fraction; bisect further down if shove still fails
            // (the members are checked against each other only where the motion stops – the
            // sweep's intermediate window shapes may fold over at small fractions)
            let at = |f: f64| -> Result<ShoveResult, ShoveError> {
                if pair_conflict(&make(f)) {
                    return Err(ShoveError::HitFixed(old[0]));
                }
                let sh = if shove {
                    let _p = crate::prof::scope("drag.shove");
                    let w0 = crate::shove::shove_work();
                    let r = try_shove(f);
                    let w = crate::shove::shove_work() - w0;
                    crate::prof::count("drag.shove_work_n", w as f64);
                    tries.work.set(tries.work.get() + w);
                    r?
                } else {
                    ShoveResult::default()
                };
                let _p = crate::prof::scope("drag.verify");
                if !verified(&result(f, make(f), sh.clone(), None)) {
                    return Err(ShoveError::NotClean(old[0], old[0]));
                }
                Ok(sh)
            };
            // run 83: attempts carried from the last (capped) update at this cursor
            let at = |f: f64| -> Result<ShoveResult, ShoveError> {
                if let Some(r) = carry_get(call, f) {
                    return r;
                }
                let w0 = tries.spent();
                let r = at(f);
                let w = tries.spent() - w0;
                tries.attempt_max.set(tries.attempt_max.get().max(w));
                carry_put(call, f, &r);
                r
            };
            let nothing = |fallback| {
                // nothing works: leave the copper where it was
                let paths: Vec<Vec<Pt>> = chains.iter().map(|c| c.path.clone()).collect();
                let mut r = result(0.0, paths, ShoveResult::default(), fallback);
                r.removed.clear();
                r.added.clear();
                r
            };
            if f_ok <= floor {
                return nothing(fallback);
            }
            if carry_get(call, f_ok).is_none() && tries.abort(tries.attempt_max.get()) {
                return aborted();
            }
            let mut best = match at(f_ok) {
                Ok(sh) => Some((f_ok, sh)),
                Err(e) => {
                    fallback = Some(e);
                    None
                }
            };
            if best.is_none() {
                let (mut lo, mut hi) = (0.0, f_ok);
                for _ in 0..s.limit_steps {
                    let mid = (lo + hi) / 2.0;
                    if mid <= floor {
                        lo = mid;
                        continue;
                    }
                    if !tries.take(carry_get(call, mid).is_some()) {
                        break;
                    }
                    match at(mid) {
                        Ok(sh) => {
                            lo = mid;
                            best = Some((mid, sh));
                        }
                        Err(_) => hi = mid,
                    }
                }
            }
            match best {
                Some((f, sh)) if f > floor => result(f, make(f), sh, fallback),
                _ => nothing(fallback),
            }
        }
    }
}

/// Default [`DragSettings::shove_bisect_steps`].
pub const SHOVE_BISECT: u32 = 16;

/// Default [`DragSettings::shove_work_cap`].
pub const SHOVE_WORK_CAP: u64 = 1500;

/// Default [`DragSettings::attempt_work_cap`] (≈ 13 ms at ≈ 2.2 µs per unit).
pub const ATTEMPT_WORK_CAP: u64 = 6000;

/// Default [`DragSettings::frame_work_cap`].
pub const FRAME_WORK_CAP: u64 = 2000;

thread_local! {
    /// Work of the drag's own checks on this thread (run 84): a count, not a clock.
    static CHECK_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn check_work() -> u64 {
    CHECK_WORK.with(|w| w.get())
}

/// Drag work on this thread so far (run 84): shove work plus the drag's own checks, the
/// count [`DragSettings::frame_work_cap`] bounds. Deterministic for the same input.
pub fn drag_work() -> u64 {
    check_work() + crate::shove::shove_work()
}

fn add_check_work(n: u64) {
    CHECK_WORK.with(|w| w.set(w.get() + n));
}

/// The fallback shove attempts left in one drag update (shared by its variant passes): a
/// count and a work cap. Pure counters – the result stays a function of the input.
pub(crate) struct ShoveBudget {
    tries: std::cell::Cell<u32>,
    work: std::cell::Cell<u64>,
    work_cap: u64,
    /// Check work at the start of the update and [`DragSettings::frame_work_cap`] (run 84).
    check0: u64,
    frame_cap: u64,
    /// Most work of one shove attempt (shove + verify) so far in the update (run 84): an
    /// attempt is not started when it would likely end past the frame cap.
    attempt_max: std::cell::Cell<u64>,
    /// Shove work of the incremental via push's steps (run 86): counted toward the frame cap
    /// only (not toward `work_cap`, which limits the fallback attempts).
    push_work: std::cell::Cell<u64>,
}

impl ShoveBudget {
    pub(crate) fn new(s: &DragSettings) -> Self {
        ShoveBudget {
            tries: std::cell::Cell::new(s.shove_bisect_steps),
            work: std::cell::Cell::new(0),
            work_cap: s.shove_work_cap,
            check0: check_work(),
            frame_cap: s.frame_work_cap,
            attempt_max: std::cell::Cell::new(0),
            push_work: std::cell::Cell::new(0),
        }
    }

    /// Run 84: the update is over its frame work and runs in a `DragSession` (whose next
    /// update can continue) – then it is aborted: marked capped and aborted, so the session
    /// shows its last preview and the next update at the cursor resumes from the carry.
    fn abort(&self, next: u64) -> bool {
        if self.spent() + next < self.frame_cap {
            return false;
        }
        CARRY.with(|c| match c.borrow_mut().as_mut() {
            Some(c) => {
                c.capped = true;
                c.aborted = true;
                true
            }
            None => false,
        })
    }

    /// Work of the update so far: shove work plus check work.
    fn spent(&self) -> u64 {
        self.work.get() + self.push_work.get() + check_work() - self.check0
    }

    /// Takes one fallback attempt if any is left (an attempt the carry already holds costs
    /// no work); a refusal by the work cap marks the update capped.
    fn take(&self, cached: bool) -> bool {
        if self.tries.get() == 0 {
            return false;
        }
        let frame_over = self.spent() + self.attempt_max.get() >= self.frame_cap
            && CARRY.with(|c| c.borrow().is_some());
        if !cached && (self.work.get() >= self.work_cap || frame_over) {
            CARRY.with(|c| {
                if let Some(c) = c.borrow_mut().as_mut() {
                    c.capped = true;
                }
            });
            return false;
        }
        self.tries.set(self.tries.get() - 1);
        true
    }
}

/// Shove attempts of a capped drag update, carried to the next update at the same cursor
/// (run 83, `DragSession`): keyed by the `finish_above` call of the update (its variant pass)
/// and the fraction. An attempt is a pure function of both, so a carried attempt is the one
/// the update would make; the refining updates repeat the uncapped attempt sequence and
/// settle on exactly the uncapped result, each spending at most about one work cap.
#[derive(Clone, Debug, Default)]
struct DragCarry {
    attempts: Vec<(u32, u64, Result<ShoveResult, ShoveError>)>,
    /// `finish_above` calls so far in this update.
    calls: u32,
    /// A fallback attempt was refused by the work cap in this update.
    capped: bool,
    /// Variant-pass paths and sweep checks by (call, fraction) (run 84): pure functions of
    /// both, carried like the attempts.
    makes: Vec<(u32, u64, Vec<Vec<Pt>>)>,
    blocks: Vec<(u32, u64, Option<ItemId>)>,
    /// Steps of the incremental via push by (call, fraction) (run 86): each step shoves on the
    /// board the carried earlier steps left, so it is a pure function of both too.
    pushes: Vec<(u32, u64, Result<ShoveResult, ShoveError>)>,
    /// The update stopped at [`DragSettings::frame_work_cap`] before its result (run 84).
    aborted: bool,
}

/// The running update was aborted at its frame work cap (run 84).
fn carry_aborted() -> bool {
    CARRY.with(|c| c.borrow().as_ref().is_some_and(|c| c.aborted))
}

fn carry_make(call: u32, f: f64) -> Option<Vec<Vec<Pt>>> {
    CARRY.with(|c| {
        c.borrow().as_ref().and_then(|c| {
            c.makes
                .iter()
                .find(|(k, b, _)| *k == call && *b == f.to_bits())
                .map(|(.., p)| p.clone())
        })
    })
}

fn carry_block(call: u32, f: f64) -> Option<Option<ItemId>> {
    CARRY.with(|c| {
        c.borrow().as_ref().and_then(|c| {
            c.blocks
                .iter()
                .find(|(k, b, _)| *k == call && *b == f.to_bits())
                .map(|(.., r)| *r)
        })
    })
}

thread_local! {
    /// The carry of the running `DragSession` update (`None` outside one: stateless calls
    /// take their capped result as final).
    static CARRY: std::cell::RefCell<Option<DragCarry>> = const { std::cell::RefCell::new(None) };
}

/// Index of a new `finish_above` call in the running update (0 without a carry).
fn carry_call() -> u32 {
    CARRY.with(|c| {
        c.borrow_mut().as_mut().map_or(0, |c| {
            c.calls += 1;
            c.calls - 1
        })
    })
}

fn carry_get(call: u32, f: f64) -> Option<Result<ShoveResult, ShoveError>> {
    CARRY.with(|c| {
        c.borrow().as_ref().and_then(|c| {
            c.attempts
                .iter()
                .find(|(k, b, _)| *k == call && *b == f.to_bits())
                .map(|(.., r)| r.clone())
        })
    })
}

fn carry_push_get(call: u32, f: f64) -> Option<Result<ShoveResult, ShoveError>> {
    CARRY.with(|c| {
        c.borrow().as_ref().and_then(|c| {
            c.pushes
                .iter()
                .find(|(k, b, _)| *k == call && *b == f.to_bits())
                .map(|(.., r)| r.clone())
        })
    })
}

fn carry_push_put(call: u32, f: f64, r: &Result<ShoveResult, ShoveError>) {
    CARRY.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            c.pushes.push((call, f.to_bits(), r.clone()));
        }
    });
}

fn carry_put(call: u32, f: f64, r: &Result<ShoveResult, ShoveError>) {
    CARRY.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            c.attempts.push((call, f.to_bits(), r.clone()));
        }
    });
}

/// Most sweep steps of a drag motion (the step count of runs 3–22 for every motion).
pub const SWEEP_MAX: usize = 16;

/// Sweep steps for a drag motion (run 23, DESIGN §3.30): as many as keep each step's
/// displacement within the narrowest moving copper (track width, via diameter), so consecutive
/// sweep positions overlap and nothing can be jumped over – at least 2, at most [`SWEEP_MAX`].
/// The displacement is the larger one-sided distance between the start and end geometry
/// (vertices of either path to the other path; via centres).
fn sweep_steps(chains: &[Chain], end: &[Vec<Pt>], via: Option<&ViaDrag>) -> usize {
    let to_path = |q: Pt, path: &[Pt]| -> f64 {
        match path {
            [] => 0.0,
            [p] => q.dist(*p),
            _ => path
                .windows(2)
                .map(|w| crate::geom::dist_point_seg(q, w[0], w[1]))
                .fold(f64::INFINITY, f64::min),
        }
    };
    let mut disp: f64 = 0.0;
    let mut unit = f64::INFINITY;
    for (c, p) in chains.iter().zip(end) {
        unit = unit.min(c.width as f64);
        for q in p {
            disp = disp.max(to_path(*q, &c.path));
        }
        for q in &c.path {
            disp = disp.max(to_path(*q, p));
        }
    }
    if let Some(v) = via {
        for k in 0..v.ids.len() {
            if let (Shape::Via { p: a, diameter, .. }, Shape::Via { p: b, .. }) =
                ((v.at)(k, 0.0).shape, (v.at)(k, 1.0).shape)
            {
                unit = unit.min(diameter as f64);
                disp = disp.max(a.dist(b));
            }
        }
    }
    if !unit.is_finite() || unit <= 0.0 {
        return SWEEP_MAX;
    }
    ((disp / unit).ceil() as usize).clamp(2, SWEEP_MAX)
}

type ShoveOut = ShoveResult;

/// One step of [`push_incremental`] on the board left by the earlier ones (`None`: aborted).
type PushStep<'a> = dyn Fn(&World, f64) -> Option<Result<ShoveOut, ShoveError>> + 'a;

/// Per stub: its cut-back path, if the via moved back along it.
type CutStubs = Vec<Option<Vec<Pt>>>;

/// Extra clearance of the whole-result check of multi-net drags (3 nm): the members of a
/// dragged pair meet each other at the exact pitch, and the editor's file-grid snap (≤ 1.3 nm
/// per coordinate) must not take them under the gap; shoved copper keeps the 4 nm hull margin.
const VERIFY_MARGIN: crate::geom::Coord = crate::item::SNAP_MARGIN;

/// One via-pair shove head: layer, path (stub – via – via – stub), width, attached ends.
type PairHead = (LayerId, Vec<Pt>, Coord, Cap2);

/// Attached (fixed) ends of a via-pair head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cap2 {
    Both,
    Start,
    Free,
}

/// Drag motion that pushes free vias: first the sweep to the first contact with locked copper,
/// then `push_steps` shoves at increasing fractions, each on the board left by the previous
/// one – a via in the way is carried along by the motion instead of being jumped over (a
/// single shove at the final position would see no collision behind the via). Stops at the
/// last step that shoved. `Nothing` if not even the first step shoves (caller limits instead);
/// `Aborted` when `step` returns `None` (run 86: the update stopped at its frame cap).
fn push_incremental(
    world: &World,
    collisions: &dyn Fn(f64) -> Vec<ItemId>,
    step: &PushStep,
    result: &dyn Fn(f64, ShoveOut, Option<ShoveError>) -> DragResult,
    s: &DragSettings,
) -> Pushed {
    let locked_hit = |f: f64| {
        collisions(f)
            .into_iter()
            .find(|id| world.get(*id).is_some_and(|o| o.locked))
    };
    let _pl = crate::prof::scope("drag.pi_locked");
    let n = 16;
    let (mut f_lim, mut fallback) = (1.0, None);
    for k in 1..=n {
        let f = k as f64 / n as f64;
        if let Some(id) = locked_hit(f) {
            fallback = Some(ShoveError::HitFixed(id));
            let (mut lo, mut hi) = ((k - 1) as f64 / n as f64, f);
            for _ in 0..s.limit_steps {
                let mid = (lo + hi) / 2.0;
                if locked_hit(mid).is_none() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            f_lim = lo;
            break;
        }
    }
    drop(_pl);
    let _pc = crate::prof::scope("drag.pi_clone");
    let mut wk = world.clone();
    drop(_pc);
    let mut new_ids: std::collections::BTreeSet<ItemId> = Default::default();
    let mut gone: std::collections::BTreeSet<ItemId> = Default::default();
    let mut last = 0.0;
    let mut stats = ShoveStats::default();
    let steps = s.push_steps.max(1);
    for j in 1..=steps {
        let f = f_lim * j as f64 / steps as f64;
        let Some(r) = step(&wk, f) else {
            return Pushed::Aborted;
        };
        match r {
            Ok(r) => {
                let _pa = crate::prof::scope("drag.pi_apply");
                stats = stats.merge(r.stats());
                for id in r.removed {
                    wk.remove(id);
                    if !new_ids.remove(&id) {
                        gone.insert(id);
                    }
                }
                for it in r.added {
                    new_ids.insert(wk.insert(Item { id: 0, ..it }));
                }
                last = f;
            }
            Err(e) => {
                fallback = Some(e);
                break;
            }
        }
    }
    if last <= 0.0 {
        return Pushed::Nothing;
    }
    let shoved = ShoveResult {
        removed: gone.into_iter().collect(),
        added: new_ids
            .iter()
            .map(|id| Item {
                id: 0,
                ..wk.get(*id).unwrap().clone()
            })
            .collect(),
        moved_chains: stats.moved_chains,
        steps: stats.steps,
        retidied: stats.retidied,
        walks: 0,
    };
    Pushed::Done(result(
        last,
        shoved,
        if last < 1.0 { fallback } else { None },
    ))
}

/// Outcome of [`push_incremental`].
#[derive(Debug, PartialEq)]
enum Pushed {
    Done(DragResult),
    Nothing,
    Aborted,
}

fn movable_chain(world: &World, id: ItemId) -> Result<Chain, DragError> {
    chain_of(&Overlay::new(world), id).ok_or(DragError::NotMovable(id))
}

fn segment_index(c: &Chain, world: &World, id: ItemId) -> usize {
    let (a, b) = world.get(id).unwrap().spine();
    c.path
        .windows(2)
        .position(|w| (w[0] == a && w[1] == b) || (w[0] == b && w[1] == a))
        .unwrap_or(0)
}

/// Drag track segment `id` so that it passes through `cursor` (it moves perpendicular to
/// itself; the neighbouring legs keep their direction, fixed ends get 45° connectors).
pub fn drag_segment(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    cursor: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let chain = movable_chain(world, id)?;
    let i = segment_index(&chain, world, id);
    let (a, b) = (chain.path[i], chain.path[i + 1]);
    let u = unit(a, b);
    let t = -u.1 * (cursor.x - a.x) as f64 + u.0 * (cursor.y - a.y) as f64;
    // a 45° connector at a fixed end needs room on the segment
    let room = a.dist(b) / 2.0 - 1.0;
    let fixed_end = i == 0 || i + 2 == chain.path.len();
    let t = if fixed_end { t.clamp(-room, room) } else { t };
    let path = chain.path.clone();
    let make = move |f: f64| vec![segment_path(&path, i, t * f)];
    Ok(finish(
        world,
        cp,
        std::slice::from_ref(&chain),
        &make,
        s,
        None,
        None,
    ))
}

/// Smallest centre-line distance between two member paths, minus the rounding allowance.
fn pair_centre_of(p: &[Pt], n: &[Pt]) -> Option<f64> {
    let d = p
        .windows(2)
        .flat_map(|x| {
            n.windows(2)
                .map(move |y| crate::geom::dist_seg_seg(x[0], x[1], y[0], y[1]))
        })
        .fold(f64::INFINITY, f64::min);
    d.is_finite().then_some(d - 2.0)
}

/// The partner segment of a pair segment drag: the nearest segment of `partner` parallel to
/// leg `i` of `chain`, on its layer, overlapping it along its direction, within `max_pitch`
/// centre to centre (ties: lower id).
fn partner_segment(
    world: &World,
    chain: &Chain,
    i: usize,
    partner: NetId,
    max_pitch: Coord,
) -> Option<ItemId> {
    let (a, b) = (chain.path[i], chain.path[i + 1]);
    let u = unit(a, b);
    // partner segment: parallel, overlapping along u, nearest
    let reach = crate::geom::BBox::of_points(a, b).inflate(max_pitch);
    let mut best: Option<(f64, ItemId)> = None;
    for oid in world.query_bbox(&reach) {
        let o = world.get(oid).unwrap();
        let Shape::Track {
            a: c, b: d, layer, ..
        } = o.shape
        else {
            continue;
        };
        if o.net != partner || layer != chain.layer || o.locked {
            continue;
        }
        let v = unit(c, d);
        if (u.0 * v.1 - u.1 * v.0).abs() > 1e-6 {
            continue;
        }
        let along = |p: Pt| u.0 * (p.x - a.x) as f64 + u.1 * (p.y - a.y) as f64;
        let (lo, hi) = (along(c).min(along(d)), along(c).max(along(d)));
        if hi <= 0.0 || lo >= a.dist(b) {
            continue;
        }
        let off = (-u.1 * (c.x - a.x) as f64 + u.0 * (c.y - a.y) as f64).abs();
        if off > max_pitch as f64 || off < 1.0 {
            continue;
        }
        if best.is_none_or(|(bo, bid)| off < bo || (off == bo && oid < bid)) {
            best = Some((off, oid));
        }
    }
    best.map(|b| b.1)
}

/// Slack of the clearance between the two member nets of a pair while that pair is dragged
/// (6 nm). The members of a coupled pair keep the pair gap, which may equal the clearance
/// rule: offsetting the centreline rounds each member to whole units (diagonal legs land up to
/// ≈ 15 pm closer) and the editor's file grid moves every stored point by up to 1.3 nm – such a
/// pair is "too close" by a few nanometres before the drag starts and no drag of it would ever
/// verify. The pair drags move both members by the same offset and never push one with the
/// other, so the slack changes no geometry; clearance to all other copper is untouched.
pub const PAIR_SLACK: Coord = 2 * crate::item::SNAP_MARGIN;

/// `inner` with [`PAIR_SLACK`] taken off the clearance between the two `nets`.
struct PairSlack<'a> {
    inner: &'a dyn ClearanceProvider,
    nets: [NetId; 2],
}

impl ClearanceProvider for PairSlack<'_> {
    fn clearance(&self, a: &Item, b: &Item) -> Coord {
        let c = self.inner.clearance(a, b);
        let pair = (a.net == self.nets[0] && b.net == self.nets[1])
            || (a.net == self.nets[1] && b.net == self.nets[0]);
        if pair && c > 0 {
            (c - PAIR_SLACK).max(1)
        } else {
            c
        }
    }
    fn max_clearance(&self) -> Coord {
        self.inner.max_clearance()
    }
}

/// The clearance provider of a pair drag of item `id` with the `partner` net.
fn pair_slack<'a>(
    world: &World,
    cp: &'a dyn ClearanceProvider,
    id: ItemId,
    partner: NetId,
) -> PairSlack<'a> {
    let own = world.get(id).map_or(partner, |it| it.net);
    PairSlack {
        inner: cp,
        nets: [own, partner],
    }
}

/// Drag a segment of the coupled part of a differential pair: segment `id` and the nearest
/// parallel segment of `partner` (same layer, overlapping, within `max_pitch` centre to
/// centre) move together perpendicular to themselves, so the pair keeps its pitch; both
/// members push as heads that never push each other.
pub fn drag_pair_segment(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    partner: NetId,
    max_pitch: Coord,
    cursor: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let slack = pair_slack(world, cp, id, partner);
    let cp: &dyn ClearanceProvider = &slack;
    let chain = movable_chain(world, id)?;
    let i = segment_index(&chain, world, id);
    let (a, b) = (chain.path[i], chain.path[i + 1]);
    let u = unit(a, b);
    let pid =
        partner_segment(world, &chain, i, partner, max_pitch).ok_or(DragError::NoPartner(id))?;
    let pchain = movable_chain(world, pid)?;
    let j = segment_index(&pchain, world, pid);
    let (c, d) = (pchain.path[j], pchain.path[j + 1]);
    let v = unit(c, d);
    // same left normal if the segments run the same way
    let sign = if u.0 * v.0 + u.1 * v.1 >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let t = -u.1 * (cursor.x - a.x) as f64 + u.0 * (cursor.y - a.y) as f64;
    let room = |p: &[Pt], k: usize| {
        if k == 0 || k + 2 == p.len() {
            p[k].dist(p[k + 1]) / 2.0 - 1.0
        } else {
            f64::MAX
        }
    };
    let lim = room(&chain.path, i).min(room(&pchain.path, j));
    let t = t.clamp(-lim, lim);
    let (pa, pb) = (chain.path.clone(), pchain.path.clone());
    let make = move |f: f64| {
        vec![
            segment_path(&pa, i, t * f),
            segment_path(&pb, j, sign * t * f),
        ]
    };
    // both members move by the same offset: their centre distance must stay as it was
    let centre0 = pair_centre_of(&chain.path, &pchain.path);
    Ok(finish(world, cp, &[chain, pchain], &make, s, None, centre0))
}

/// Drag a corner of the coupled part of a differential pair: the corner of chain `id` nearest
/// to `grab` and the matching corner of the `partner` net's chain (within `max_pitch`) define a
/// centreline vertex; it follows the cursor, both new legs are shaped with the corner mode, and
/// the members are re-offset from that local centreline (so the pitch is kept), spliced into
/// the unchanged rest of each member.
///
/// Next to a member end (corner index 1 or n-2 in both members) the end leg keeps its line:
/// the window starts with a lead along the original end leg (long enough for the offset mitre
/// and an end stagger), so both members still end exactly at their fixed ends. The ends must be
/// coupled (parallel end legs); a corner whose index differs between the members (one member
/// has an extra stub vertex) is refused with `NotMovable`.
#[allow(clippy::too_many_arguments)]
pub fn drag_pair_corner(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    partner: NetId,
    max_pitch: Coord,
    grab: Pt,
    cursor: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let slack = pair_slack(world, cp, id, partner);
    let cp: &dyn ClearanceProvider = &slack;
    let pchain = movable_chain(world, id)?;
    let np = pchain.path.len();
    let k = (1..np.saturating_sub(1))
        .min_by(|&x, &y| {
            pchain.path[x]
                .dist(grab)
                .total_cmp(&pchain.path[y].dist(grab))
        })
        .ok_or(DragError::NotMovable(id))?;
    let pk = pchain.path[k];
    // partner chain: the movable chain of `partner` with a vertex nearest to the corner
    let reach = crate::geom::BBox::of_points(pk, pk).inflate(2 * max_pitch);
    let mut best: Option<(f64, ItemId)> = None;
    for oid in world.query_bbox(&reach) {
        let o = world.get(oid).unwrap();
        let Shape::Track { a, b, layer, .. } = o.shape else {
            continue;
        };
        if o.net != partner || layer != pchain.layer || o.locked {
            continue;
        }
        let dmin = a.dist(pk).min(b.dist(pk));
        if best.is_none_or(|(bd, bid)| dmin < bd || (dmin == bd && oid < bid)) {
            best = Some((dmin, oid));
        }
    }
    let (_, pid) = best.ok_or(DragError::NoPartner(id))?;
    let nchain = movable_chain(world, pid)?;
    // orient the partner like the dragged member
    let reversed =
        nchain.path[0].dist(pchain.path[0]) > nchain.path.last().unwrap().dist(pchain.path[0]);
    let mut npath = nchain.path.clone();
    if reversed {
        npath.reverse();
    }
    let nn = npath.len();
    // corner next to an end: must be so in both members
    let (start_end, end_end) = (k == 1, k + 2 == np);
    let j = (1..nn.saturating_sub(1))
        .min_by(|&x, &y| npath[x].dist(pk).total_cmp(&npath[y].dist(pk)))
        .ok_or(DragError::NoPartner(id))?;
    if npath[j].dist(pk) > 2.0 * max_pitch as f64 {
        return Err(DragError::NoPartner(id));
    }
    // the matching partner corner: nearest one with the same end-ness
    let j = (1..nn - 1)
        .filter(|&x| (x == 1) == start_end && (x + 2 == nn) == end_end)
        .min_by(|&x, &y| npath[x].dist(pk).total_cmp(&npath[y].dist(pk)))
        .filter(|&x| x == j || npath[x].dist(pk) <= 2.0 * max_pitch as f64)
        .ok_or(DragError::NotMovable(id))?;
    let pp = pchain.path.clone();
    let mid = |a: Pt, b: Pt| Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
    let c = mid(pk, npath[j]);
    // half pitch: distance of the member's incoming leg from the partner's
    let (a, b) = (npath[j - 1], npath[j]);
    let perp = |p: Pt| {
        let (ux, uy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        ((ux * (p.y - a.y) as f64 - uy * (p.x - a.x) as f64) / ux.hypot(uy).max(1.0)).abs()
    };
    let d = perp(pp[k - 1]) / 2.0;
    if d < 1.0 {
        return Err(DragError::NoPartner(id));
    }
    // One side of the window: (outer point, shape point, kept member vertex index p / n).
    // `e0`/`e1`: member end vertex and its neighbour; `o0`/`o1` the partner's.
    let end_side = |e0: Pt, e1: Pt, o0: Pt, o1: Pt| -> Option<(Pt, Pt)> {
        let (u, v) = (unit(e0, e1), unit(o0, o1));
        if u.0 * v.0 + u.1 * v.1 < 0.999 {
            return None; // end legs not coupled
        }
        let c0 = mid(e0, o0);
        let stagger = ((o0.x - e0.x) as f64 * u.0 + (o0.y - e0.y) as f64 * u.1).abs();
        let lead = stagger / 2.0 + 3.0 * d;
        Some((c0, add(c0, u.0 * lead, u.1 * lead)))
    };
    let (w_start, s_shape, p_keep0, n_keep0) = if start_end {
        let (c0, lead) =
            end_side(pp[0], pp[1], npath[0], npath[1]).ok_or(DragError::NotMovable(id))?;
        (c0, lead, 0, 0)
    } else {
        let c_prev = mid(pp[k - 1], npath[j - 1]);
        (c_prev + (pp[k - 2] - pp[k - 1]), c_prev, k - 2, j - 2)
    };
    let (w_end, e_shape, p_keep1, n_keep1) = if end_end {
        let (c0, lead) = end_side(pp[np - 1], pp[np - 2], npath[nn - 1], npath[nn - 2])
            .ok_or(DragError::NotMovable(id))?;
        (c0, lead, np - 1, nn - 1)
    } else {
        let c_next = mid(pp[k + 1], npath[j + 1]);
        (c_next + (pp[k + 2] - pp[k + 1]), c_next, k + 2, j + 2)
    };
    // members apart by the pitch (2d), relaxed to the end points' distance where those are
    // closer (pad stubs), like `diffpair::members_clean`
    let ends = pp[0].dist(npath[0]).min(pp[np - 1].dist(npath[nn - 1]));
    let pair_min_centre = (2.0 * d).min(ends) - 2.0;
    let corner = s.corner;
    let splice = |path: &[Pt], keep0: usize, keep1: usize, off: &[Pt]| -> Vec<Pt> {
        let mut out = path[..=keep0].to_vec();
        out.extend_from_slice(&off[1..off.len() - 1]);
        out.extend_from_slice(&path[keep1..]);
        crate::geom::simplify(&mut out);
        out
    };
    let side = |off: &[Pt], target: Pt| off.iter().map(|q| q.dist(target)).fold(f64::MAX, f64::min);
    let make = move |f: f64| {
        let to = add(c, (cursor.x - c.x) as f64 * f, (cursor.y - c.y) as f64 * f);
        let mut window = vec![w_start];
        window.extend(shape(s_shape, to, corner));
        window.pop();
        window.extend(shape(to, e_shape, corner));
        window.push(w_end);
        crate::geom::simplify(&mut window);
        let (left, right) = (
            crate::diffpair::offset_path(&window, d),
            crate::diffpair::offset_path(&window, -d),
        );
        let (po, no) = if side(&left, pp[k - 1]) <= side(&right, pp[k - 1]) {
            (left, right)
        } else {
            (right, left)
        };
        let p_new = splice(&pp, p_keep0, p_keep1, &po);
        let mut n_new = splice(&npath, n_keep0, n_keep1, &no);
        if reversed {
            n_new.reverse();
        }
        vec![p_new, n_new]
    };
    Ok(finish(
        world,
        cp,
        &[pchain, nchain],
        &make,
        s,
        None,
        Some(pair_min_centre),
    ))
}

/// Drag the corner of chain `id` nearest to `grab` to `cursor` (both legs re-shaped with the
/// corner mode).
pub fn drag_corner(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    grab: Pt,
    cursor: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let chain = movable_chain(world, id)?;
    let n = chain.path.len();
    if n < 3 {
        return Err(DragError::NotMovable(id));
    }
    let k = (1..n - 1)
        .min_by(|&x, &y| {
            chain.path[x]
                .dist(grab)
                .total_cmp(&chain.path[y].dist(grab))
        })
        .unwrap();
    let path = chain.path.clone();
    let corner = s.corner;
    let make = move |f: f64| {
        let v = path[k];
        let to = add(v, (cursor.x - v.x) as f64 * f, (cursor.y - v.y) as f64 * f);
        let mut out = path[..k].to_vec();
        out.pop();
        out.extend(shape(path[k - 1], to, corner));
        out.pop();
        out.extend(shape(to, path[k + 1], corner));
        out.extend_from_slice(&path[k + 2..]);
        crate::geom::simplify(&mut out);
        vec![out]
    };
    Ok(finish(
        world,
        cp,
        std::slice::from_ref(&chain),
        &make,
        s,
        None,
        None,
    ))
}

/// Drag the end of chain `id` nearest to `grab` to `cursor` (Q-125, the end handle of a
/// selected track): the last leg is re-shaped with the corner mode, the rest of the chain and
/// its other end stay. The end leaves whatever it was attached to (a pad or a via is not
/// moved with it).
pub fn drag_end(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    grab: Pt,
    cursor: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let chain = movable_chain(world, id)?;
    let n = chain.path.len();
    if n < 2 {
        return Err(DragError::NotMovable(id));
    }
    let mut path = chain.path.clone();
    if path[0].dist(grab) < path[n - 1].dist(grab) {
        path.reverse();
    }
    let corner = s.corner;
    let make = move |f: f64| {
        let v = path[n - 1];
        let to = add(v, (cursor.x - v.x) as f64 * f, (cursor.y - v.y) as f64 * f);
        let mut out = path[..n - 1].to_vec();
        out.pop();
        out.extend(shape(path[n - 2], to, corner));
        crate::geom::simplify(&mut out);
        vec![out]
    };
    Ok(finish(
        world,
        cp,
        std::slice::from_ref(&chain),
        &make,
        s,
        None,
        None,
    ))
}

/// The end handle of chain `id` at `at` (Q-125): [`DragTarget::End`] when `at` is an end of
/// the chain, [`DragTarget::Corner`] when it is a corner inside it (the track's end joins the
/// next track of the chain there); `None` when the chain cannot move or `at` is neither.
pub fn end_target(world: &World, id: ItemId, at: Pt) -> Option<DragTarget> {
    let chain = movable_chain(world, id).ok()?;
    let n = chain.path.len();
    let near = |p: Pt| p.dist(at) <= 1.0;
    if near(chain.path[0]) || near(chain.path[n - 1]) {
        Some(DragTarget::End { id, grab: at })
    } else if chain.path[1..n - 1].iter().any(|p| near(*p)) {
        Some(DragTarget::Corner { id, grab: at })
    } else {
        None
    }
}

/// Drag via `id` to `cursor`; every movable chain ending at the via gets its last leg
/// re-shaped. The via itself is returned in `added` (moved) and `removed` (old).
/// Shove is used for single-chain stubs only; otherwise the motion is limited.
pub fn drag_via(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    cursor: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let p = via_at(world, id)?.0;
    drag_vias(world, cp, &[id], cursor - p, s)
}

/// A movable via: (centre, item).
fn via_at(world: &World, id: ItemId) -> Result<(Pt, Item), DragError> {
    let via = world.get(id).ok_or(DragError::NotAVia(id))?.clone();
    let Shape::Via { p, .. } = via.shape else {
        return Err(DragError::NotAVia(id));
    };
    if via.locked {
        return Err(DragError::NotMovable(id));
    }
    Ok((p, via))
}

/// Movable chains of the via's net ending at `p`, oriented to end there.
fn stubs_at(world: &World, ov: &Overlay, via: &Item, p: Pt, out: &mut Vec<Chain>) -> usize {
    let n0 = out.len();
    for t in world.query_bbox(&crate::geom::BBox::of_points(p, p)) {
        let it = world.get(t).unwrap();
        let Shape::Track { a, b, .. } = it.shape else {
            continue;
        };
        if it.net != via.net || (a != p && b != p) || out.iter().any(|c| c.ids.contains(&t)) {
            continue;
        }
        if let Some(mut c) = chain_of(ov, t) {
            if c.path[0] == p {
                c.path.reverse();
                c.ids.reverse();
            }
            if *c.path.last().unwrap() == p {
                out.push(c);
            }
        }
    }
    out.len() - n0
}

/// Drag the vias `ids` by `delta` together; every movable chain ending at one of them gets its
/// last leg re-shaped. Vias and stubs of different nets never push each other and keep
/// clearance between themselves.
fn drag_vias(
    world: &World,
    cp: &dyn ClearanceProvider,
    ids: &[ItemId],
    delta: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let ov = Overlay::new(world);
    let mut vias: Vec<(Pt, Item)> = Vec::new();
    let mut chains: Vec<Chain> = Vec::new();
    let mut of_chain: Vec<usize> = Vec::new();
    for (k, &id) in ids.iter().enumerate() {
        let (p, via) = via_at(world, id)?;
        let n = stubs_at(world, &ov, &via, p, &mut chains);
        of_chain.extend(std::iter::repeat_n(k, n));
        vias.push((p, via));
    }
    let moved = |p: Pt, f: f64| add(p, delta.x as f64 * f, delta.y as f64 * f);
    let paths: Vec<Vec<Pt>> = chains.iter().map(|c| c.path.clone()).collect();
    // Stub re-shape variants: (legs replaced from the via end, corner mode). A single via
    // re-shapes the last leg with the drag's corner mode. A via pair also tries the flipped
    // corner and replacing the last 2 / 3 legs: the members arrive coupled, so a via moving
    // towards the partner's last legs would hit them – the first variant whose members and
    // vias keep clearance to each other is taken (a pure function of the fraction:
    // deterministic, spring-back as before).
    let corner = s.corner;
    let flipped = match corner {
        CornerMode::Mitred45 { diagonal_first } => CornerMode::Mitred45 {
            diagonal_first: !diagonal_first,
        },
        CornerMode::Ortho90 { x_first } => CornerMode::Ortho90 { x_first: !x_first },
        CornerMode::AnyAngle => CornerMode::AnyAngle,
    };
    // Pair variants first (via pair, run 14): on every layer where each via has exactly one
    // stub, the two stubs' last coupled stretch is re-routed as one centreline (from a coupled
    // vertex `m` legs before the vias to the moved via pair) and re-offset by ±pitch/2, so the
    // pitch is kept; `fan` ends the centreline early so the members fan out to the vias at 45°.
    let mut variants: Vec<Variant> = Vec::new();
    let groups = if ids.len() == 2 {
        pair_groups(&chains, &of_chain, vias[0].0, vias[1].0)
    } else {
        Vec::new()
    };
    if !groups.is_empty() {
        // order (run 16): straight approach into the via pair (all m / modes / fans), the
        // run-14 pair variants, the pulled-back turns, pulled-back turns with an approach.
        // The approach variants lead (1000-seed oracle: 124 → 187 drags with full motion);
        // pulled-back variants are only tried when nothing earlier is member-clean (m = 2, 3
        // and the drag's own corner mode: m = 1 and the flipped mode gained nothing and cost
        // ≈ 1 ms p95)
        let mut push = |v: Variant| {
            if !variants.contains(&v) {
                variants.push(v);
            }
        };
        // run 21: every pair variant first with the cut-back of the stubs that the moved via
        // lies back along (`cut_back`; such a variant only builds when some stub is cut –
        // the via moved into its own outgoing stretch, where re-shaping from the via end
        // folds the stub over itself), then the per-member cut-back, then the variants as
        // before (DESIGN §3.22)
        for cut in [true, false] {
            for (pull, approach) in [(false, true), (false, false), (true, false), (true, true)] {
                if cut && pull {
                    continue; // pulled-back turns with a cut gained nothing on the oracle
                }
                let modes = if pull && !approach {
                    vec![corner]
                } else {
                    vec![corner, flipped]
                };
                for m in if pull { 2..=3 } else { 1..=3 } {
                    for &mode in &modes {
                        for fan in [true, false] {
                            push(Variant::Pair(m, mode, fan, pull, approach, cut));
                        }
                    }
                }
            }
        }
        push(Variant::Cut(corner));
        push(Variant::Cut(flipped));
    }
    let first_member = variants.len();
    variants.push(Variant::Member(1, corner));
    if ids.len() == 2 {
        for depth in 1..=3 {
            for m in [corner, flipped] {
                let v = Variant::Member(depth, m);
                if !variants.contains(&v) {
                    variants.push(v);
                }
            }
        }
    }
    let reshape = |path: &[Pt], depth: usize, mode: CornerMode, f: f64| -> Vec<Pt> {
        let n = path.len();
        let depth = depth.min(n - 1);
        let mut out = path[..n - depth].to_vec();
        let from = out.pop().unwrap();
        out.extend(shape(from, moved(path[n - 1], f), mode));
        crate::geom::simplify(&mut out);
        out
    };
    let orig_legs: std::collections::BTreeSet<(Pt, Pt)> = paths
        .iter()
        .flat_map(|p| p.windows(2).map(|w| (w[0].min(w[1]), w[0].max(w[1]))))
        .collect();
    let margin = WithMargin(cp, VERIFY_MARGIN);
    let reach = margin.max_clearance();
    // run 22: only the changed legs and the moved vias are checked (against each other and
    // against the unchanged legs); unchanged legs were clear of each other before the drag
    let members_clear = |cand: &[Vec<Pt>], f: f64| -> bool {
        let _p = crate::prof::scope("drag.members_clear");
        add_check_work(1);
        let mut changed: Vec<(Item, crate::geom::BBox)> = Vec::new();
        let mut kept: Vec<(Item, crate::geom::BBox)> = Vec::new();
        for (c, p) in chains.iter().zip(cand) {
            for w in p.windows(2) {
                let it = c.segment(w[0], w[1]);
                let bb = it.bbox().inflate(reach);
                if orig_legs.contains(&(w[0].min(w[1]), w[0].max(w[1]))) {
                    kept.push((it, bb));
                } else {
                    changed.push((it, bb));
                }
            }
        }
        for (p, via) in &vias {
            let mut v = via.clone();
            if let Shape::Via { p: ref mut q, .. } = v.shape {
                *q = moved(*p, f);
            }
            let bb = v.bbox().inflate(reach);
            changed.push((v, bb));
        }
        // bounding boxes grown by the largest clearance: pairs whose boxes do not meet
        // cannot collide (skips the rule lookup and the exact distance)
        let clear = |(x, bx): &(Item, crate::geom::BBox), (y, by): &(Item, crate::geom::BBox)| {
            x.net == y.net || !bx.intersects(by) || !crate::item::collides(x, y, &margin)
        };
        changed.iter().enumerate().all(|(i, a)| {
            changed[i + 1..].iter().all(|b| clear(a, b)) && kept.iter().all(|b| clear(a, b))
        })
    };
    let make_in = |vs: &[Variant], f: f64| -> Vec<Vec<Pt>> {
        // cut-back stubs of this fraction, per corner mode (computed once, shared by all cut
        // variants); `None` when no stub is cut or a pair group has only one member cut (the
        // members would no longer run as a pair – those cases are left to the other variants)
        let cuts: std::cell::RefCell<Vec<(CornerMode, Option<CutStubs>)>> = Default::default();
        let cut_for = |mode: CornerMode| -> Option<CutStubs> {
            if let Some((_, c)) = cuts.borrow().iter().find(|(m, _)| *m == mode) {
                return c.clone();
            }
            let _p = crate::prof::scope("drag.cut");
            let c: CutStubs = paths
                .iter()
                .map(|p| cut_back(p, moved(p[p.len() - 1], f), mode))
                .collect();
            let ok = c.iter().any(Option::is_some)
                && groups.iter().all(|g| c[g.i].is_some() == c[g.j].is_some());
            let c = ok.then_some(c);
            cuts.borrow_mut().push((mode, c.clone()));
            c
        };
        // pair re-shapes of this fraction by (group, m, mode, fan, pull, approach): the cut
        // and the plain variants share them (run 22)
        type ReshapeKey = (usize, usize, CornerMode, bool, bool, bool);
        type Reshaped = Option<(Vec<Pt>, Vec<Pt>)>;
        let reshaped: std::cell::RefCell<Vec<(ReshapeKey, Reshaped)>> = Default::default();
        let build = |v: &Variant| -> Option<Vec<Vec<Pt>>> {
            match *v {
                Variant::Member(depth, mode) => {
                    Some(paths.iter().map(|p| reshape(p, depth, mode, f)).collect())
                }
                Variant::Cut(mode) => {
                    let out = cut_for(mode)?;
                    Some(
                        out.into_iter()
                            .zip(&paths)
                            .map(|(o, p)| o.unwrap_or_else(|| reshape(p, 1, mode, f)))
                            .collect(),
                    )
                }
                Variant::Pair(m, mode, fan, pull, approach, cut) => {
                    let mut out: Vec<Option<Vec<Pt>>> = if cut {
                        cut_for(mode)?
                    } else {
                        vec![None; paths.len()]
                    };
                    let mut any = cut;
                    for (gi, g) in groups.iter().enumerate() {
                        if out[g.i].is_some() || out[g.j].is_some() {
                            continue; // a cut member: its partner keeps the plain re-shape
                        }
                        let key = (gi, m, mode, fan, pull, approach);
                        let hit = reshaped
                            .borrow()
                            .iter()
                            .find(|(k, _)| *k == key)
                            .map(|(_, r)| r.clone());
                        let r = hit.unwrap_or_else(|| {
                            let to = (moved(vias[0].0, f), moved(vias[1].0, f));
                            let _p = crate::prof::scope("drag.reshape");
                            add_check_work(1);
                            let r = g.reshape(&paths, m, mode, fan, pull, approach, to);
                            reshaped.borrow_mut().push((key, r.clone()));
                            r
                        });
                        if let Some((a, b)) = r {
                            out[g.i] = Some(a);
                            out[g.j] = Some(b);
                            any = true;
                        } else if cut {
                            // the uncut pair must be re-routed by this variant (else it is
                            // the plain `Cut` variant, tried after all pair variants)
                            return None;
                        }
                    }
                    any.then(|| {
                        out.into_iter()
                            .zip(&paths)
                            .map(|(o, p)| o.unwrap_or_else(|| reshape(p, 1, corner, f)))
                            .collect()
                    })
                }
            }
        };
        if variants.len() > 1 {
            // variants that build the same members are checked once
            let mut rejected: Vec<Vec<Vec<Pt>>> = Vec::new();
            for v in vs {
                if let Some(cand) = build(v) {
                    if rejected.contains(&cand) {
                        crate::prof::count("drag.members_dup", 1.0);
                        continue;
                    }
                    if !members_clear(&cand, f) {
                        rejected.push(cand);
                        continue;
                    }
                    if matches!(v, Variant::Cut(..) | Variant::Pair(.., true)) {
                        let _p = crate::prof::scope("drag.cut_won");
                    }
                    return cand;
                }
            }
        }
        vs.iter()
            .find_map(build)
            .unwrap_or_else(|| build(&variants[first_member]).unwrap())
    };
    // the vias move with the stubs: they are part of the sweep, the limit and the shove
    let at = |k: usize, f: f64| {
        let (p, via) = &vias[k];
        let Shape::Via {
            diameter, layers, ..
        } = via.shape
        else {
            unreachable!()
        };
        Item {
            id: 0,
            shape: Shape::Via {
                p: moved(*p, f),
                diameter,
                layers,
            },
            ..via.clone()
        }
    };
    // Two passes: the pair variants (pitch kept) first; when they do not give the full motion,
    // the per-member variants (the run-13 behaviour) – the larger applied fraction wins, ties
    // go to the pair pass. Each pass is a pure function of the input: deterministic.
    // one budget of fallback shove attempts for both passes
    let go = |s: &DragSettings| -> DragResult {
        let tries = ShoveBudget::new(s);
        let run = |vs: &[Variant], floor: f64| {
            // `finish` asks for the same fraction several times (sweep, shove, verify, result)
            let memo: std::cell::RefCell<Vec<(u64, Vec<Vec<Pt>>)>> = Default::default();
            let make = |f: f64| {
                if let Some((_, p)) = memo.borrow().iter().find(|(b, _)| *b == f.to_bits()) {
                    return p.clone();
                }
                let _p = crate::prof::scope("drag.make");
                add_check_work(7);
                let p = make_in(vs, f);
                memo.borrow_mut().push((f.to_bits(), p.clone()));
                p
            };
            finish_above(
                world,
                cp,
                &chains,
                &make,
                s,
                Some(ViaDrag {
                    ids: ids.to_vec(),
                    at: &at,
                    of_chain: of_chain.clone(),
                }),
                None,
                floor,
                &tries,
            )
        };
        if first_member > 0 {
            let rp = run(&variants[..first_member], 0.0);
            if rp.applied >= 1.0 || carry_aborted() {
                rp
            } else {
                let _p = crate::prof::scope("drag.pass2");
                let rm = run(&variants[first_member..], rp.applied);
                if rm.applied > rp.applied {
                    rm
                } else {
                    rp
                }
            }
        } else {
            run(&variants, 0.0)
        }
    };
    if s.mode != RouteMode::HugAndPush {
        return Ok(go(s));
    }
    // HugNPush of a dragged via / via pair (Q-129; the via moves linearly with the drag): the Stop result while the
    // requested motion goes at most one hug zone past the contact, beyond that the Push result – like `hug_and_push`
    let stop = go(&DragSettings {
        mode: RouteMode::Walkaround,
        ..*s
    });
    if stop.applied >= 1.0 || carry_aborted() {
        return Ok(stop);
    }
    let short = (delta.x as f64).hypot(delta.y as f64) * (1.0 - stop.applied);
    let hug = vias
        .iter()
        .filter_map(|(_, v)| match v.shape {
            Shape::Via { diameter, .. } => Some(diameter),
            _ => None,
        })
        .chain(chains.iter().map(|c| c.width))
        .max()
        .unwrap_or(0) as f64;
    if short <= hug {
        return Ok(stop);
    }
    Ok(go(&DragSettings {
        mode: RouteMode::Shove,
        ..*s
    }))
}

/// A stub re-shape variant of a via drag.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Variant {
    /// Every stub on its own: the last `depth` legs replaced by one corner shape.
    Member(usize, CornerMode),
    /// Paired stubs re-routed as one centreline from the coupled vertex `m` legs before the
    /// vias, offset ±pitch/2; first `bool`: fan out to the vias at the end; second: pull the
    /// centreline vertex back along the incoming legs when the vias lie (almost) behind it;
    /// third: enter the via pair straight, at right angles to the via axis (approach leg).
    /// Fourth `bool`: stubs that the moved via lies back along are cut back first
    /// ([`cut_back`]; the variant builds only when some stub is cut), the layers without a cut
    /// re-routed as above.
    Pair(usize, CornerMode, bool, bool, bool, bool),
    /// Stubs that the moved via lies back along cut back, the others re-shaped per member.
    Cut(CornerMode),
}

/// A stub (`path` ends at the via) cut back for the via moved to `q`: the point of the stub
/// closest to `q` (on an octilinear leg exactly on the leg's grid), the legs behind it kept and
/// the rest replaced by a corner shape to `q`. `None` unless that point lies on an earlier leg
/// than the last one (a cut on the last leg is the plain last-leg re-shape) and is closer to
/// `q` than the via end – i.e. the via moved back along its own stub (into
/// the pair's own outgoing stretch), where re-shaping from the end would fold the stub back
/// over itself.
pub fn cut_back(path: &[Pt], q: Pt, mode: CornerMode) -> Option<Vec<Pt>> {
    let mut p = path.to_vec();
    p.dedup();
    let n = p.len();
    if n < 2 {
        return None;
    }
    let end = p[n - 1];
    let d_end = end.dist(q);
    // closest point over all legs (ties: the leg nearer the via – cut less)
    let mut best: Option<(f64, usize, Pt)> = None;
    for k in 0..n - 1 {
        let (a, b) = (p[k], p[k + 1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = (dx as f64).powi(2) + (dy as f64).powi(2);
        let t = (((q.x - a.x) as f64 * dx as f64 + (q.y - a.y) as f64 * dy as f64) / l2)
            .clamp(0.0, 1.0);
        let c = if dx == 0 || dy == 0 || dx.abs() == dy.abs() {
            let steps = dx.abs().max(dy.abs());
            let st = (t * steps as f64).round() as Coord;
            Pt::new(a.x + st * dx.signum(), a.y + st * dy.signum())
        } else {
            Pt::new(
                (a.x as f64 + t * dx as f64).round() as Coord,
                (a.y as f64 + t * dy as f64).round() as Coord,
            )
        };
        let d = c.dist(q);
        if best.is_none_or(|(bd, _, _)| d <= bd) {
            best = Some((d, k, c));
        }
    }
    let (d, k, c) = best?;
    // must cut a real piece off and bring the stub nearer to the via
    // a cut on the last leg is what re-shaping the last leg already does
    if c == end || d + 1.0 >= d_end || k == n - 2 {
        return None;
    }
    let mut out = p[..=k].to_vec();
    if *out.last().unwrap() != c {
        out.push(c);
    }
    let from = out.pop().unwrap();
    out.extend(shape(from, q, mode));
    crate::geom::simplify(&mut out);
    (out.len() >= 2 || out.first() == Some(&q)).then_some(out)
}

/// Two stubs on one layer, chain `i` ending at via 0 and chain `j` ending at via 1.
struct PairGroup {
    i: usize,
    j: usize,
}

/// Layers on which each of the two vias has exactly one stub.
fn pair_groups(chains: &[Chain], of_chain: &[usize], v0: Pt, v1: Pt) -> Vec<PairGroup> {
    let mut out = Vec::new();
    let mut layers: Vec<LayerId> = chains.iter().map(|c| c.layer).collect();
    layers.sort_unstable();
    layers.dedup();
    for l in layers {
        let of = |k: usize| -> Vec<usize> {
            (0..chains.len())
                .filter(|&c| chains[c].layer == l && of_chain[c] == k)
                .collect()
        };
        let (a, b) = (of(0), of(1));
        if a.len() == 1 && b.len() == 1 {
            let (i, j) = (a[0], b[0]);
            if *chains[i].path.last().unwrap() == v0 && *chains[j].path.last().unwrap() == v1 {
                out.push(PairGroup { i, j });
            }
        }
    }
    out
}

impl PairGroup {
    /// Both stubs re-routed as a coupled pair from their `m`-th vertex before the vias to the
    /// vias at `to`; `None` when that vertex pair is not coupled (parallel incoming legs) or
    /// the splice would run backwards.
    #[allow(clippy::too_many_arguments)]
    fn reshape(
        &self,
        paths: &[Vec<Pt>],
        m: usize,
        mode: CornerMode,
        fan: bool,
        pull: bool,
        approach: bool,
        to: (Pt, Pt),
    ) -> Option<(Vec<Pt>, Vec<Pt>)> {
        // zero-length legs (repeated points, e.g. at a pad or via centre) carry no direction:
        // drop them so that `m` counts real legs and the coupled-vertex test sees directions
        let dedup = |q: &[Pt]| -> Vec<Pt> {
            let mut v = q.to_vec();
            v.dedup();
            v
        };
        let (p, n) = (&dedup(&paths[self.i]), &dedup(&paths[self.j]));
        let (np, nn) = (p.len(), n.len());
        if np < m + 2 || nn < m + 2 {
            return None;
        }
        let (a, b) = (np - 1 - m, nn - 1 - m);
        let (u, v) = (unit(p[a - 1], p[a]), unit(n[b - 1], n[b]));
        if u.0 * v.0 + u.1 * v.1 < 0.999 {
            return None;
        }
        // half pitch: distance of n's vertex from p's incoming line
        let side = u.0 * (n[b].y - p[a - 1].y) as f64 - u.1 * (n[b].x - p[a - 1].x) as f64;
        let d = side.abs() / 2.0;
        let sep = to.0.dist(to.1);
        if d < 1.0 || 2.0 * d > sep.max(1.0) * 1.5 + 1.0 {
            return None;
        }
        let mid = |x: Pt, y: Pt| Pt::new((x.x + y.x) / 2, (x.y + y.y) / 2);
        let mut c = mid(p[a], n[b]);
        let leg = p[a - 1].dist(p[a]).min(n[b - 1].dist(n[b]));
        let mut lead = leg / 2.0;
        let t = mid(to.0, to.1);
        // approach leg: one pitch plus the 45° fan-out from the pitch to the via spacing
        let approach_len = (sep / 2.0 - d).max(0.0) + 2.0 * d;
        if pull {
            // the vias moved against the arrival direction: the turn towards them needs at
            // least their sideways offset (45°) plus a pitch of room ahead of the centreline
            // vertex – pull the vertex back along the incoming legs (keeping a lead-in of one
            // pitch), shortening the coupled stretch
            let q = t - c;
            let ahead = u.0 * q.x as f64 + u.1 * q.y as f64;
            let perp = (u.0 * q.y as f64 - u.1 * q.x as f64).abs();
            let need = perp + 2.0 * d + if approach { approach_len } else { 0.0 };
            if ahead >= need {
                return None; // the plain variant covers it
            }
            let k = (need - ahead).min(leg - 2.0 * d);
            if k < 1.0 {
                return None;
            }
            c = add(c, -u.0 * k, -u.1 * k);
            lead = (leg - k) / 2.0;
        }
        let w0 = add(c, -u.0 * lead, -u.1 * lead);
        // approach: the centreline enters the via pair straight, at right angles to the via
        // axis (the direction that keeps P on P's side), after a lead of one pitch plus the
        // fan-out – the turn happens before the vias instead of in front of them
        let ua = if approach {
            let s = to.1 - to.0;
            let (nx, ny) = (-(s.y as f64) / sep.max(1.0), s.x as f64 / sep.max(1.0));
            let cross = |d: (f64, f64), q: Pt| d.0 * q.y as f64 - d.1 * q.x as f64;
            let sp = cross(u, p[a] - c);
            let ua = if (cross((nx, ny), to.0 - t) > 0.0) == (sp > 0.0) {
                (nx, ny)
            } else {
                (-nx, -ny)
            };
            let on = |x: f64, ok: &[f64]| ok.iter().any(|o| (x.abs() - o).abs() < 1e-6);
            let fits = match mode {
                CornerMode::Mitred45 { .. } => {
                    let h = std::f64::consts::FRAC_1_SQRT_2;
                    on(ua.0, &[0.0, h, 1.0]) && on(ua.1, &[0.0, h, 1.0])
                }
                CornerMode::Ortho90 { .. } => on(ua.0, &[0.0, 1.0]) && on(ua.1, &[0.0, 1.0]),
                CornerMode::AnyAngle => true,
            };
            // off the mode's grid only along the coupled legs' own direction (router pairs
            // entering at any angle keep that angle into the vias)
            let along = (ua.0 * u.0 + ua.1 * u.1).abs() > 1.0 - 1e-6;
            if !(fits || along) || sp.abs() < 1.0 {
                return None;
            }
            Some(ua)
        } else {
            None
        };
        let window = |t: Pt| -> Vec<Pt> {
            let mut w = vec![w0];
            match ua {
                Some(ua) => {
                    w.extend(shape(
                        c,
                        add(t, -ua.0 * approach_len, -ua.1 * approach_len),
                        mode,
                    ));
                    crate::geom::simplify(&mut w);
                    // a turn of 90°–135° into the approach leg: split it into a 90° turn
                    // (perpendicular to the incoming leg, so on the mode's grid) and the rest,
                    // with one pitch `h` of the approach leg behind the split
                    let n = w.len();
                    let e = (n >= 2).then(|| unit(w[n - 2], w[n - 1]));
                    let ef = e.map_or(1.0, |e| e.0 * ua.0 + e.1 * ua.1);
                    if ef < -1e-9 && ef > -0.7072 && n >= 2 {
                        let h = 2.0 * d;
                        w.truncate(1);
                        let tb = add(t, -ua.0 * (approach_len + h), -ua.1 * (approach_len + h));
                        w.extend(shape(c, tb, mode));
                        crate::geom::simplify(&mut w);
                        let n = w.len();
                        if n >= 2 {
                            let (x0, x) = (w[n - 2], w[n - 1]);
                            let e = unit(x0, x);
                            let ef = e.0 * ua.0 + e.1 * ua.1;
                            let h1 = -h * ef;
                            if ef < -1e-9 && h1 + 1.0 < x0.dist(x) {
                                w.pop();
                                w.push(add(x, -e.0 * h1, -e.1 * h1));
                                w.push(add(x, ua.0 * h, ua.1 * h));
                            }
                        }
                    }
                    w.push(t);
                }
                None => w.extend(shape(c, t, mode)),
            }
            crate::geom::simplify(&mut w);
            w
        };
        let mut win = window(t);
        if win.len() < 2 {
            return None;
        }
        // no turn sharper than 90° (the offsets of a folded centreline cross)
        if approach
            && win.windows(3).any(|x| {
                let (e, f) = (unit(x[0], x[1]), unit(x[1], x[2]));
                e.0 * f.0 + e.1 * f.1 < -1e-9
            })
        {
            return None;
        }
        if fan {
            // stop the centreline so that the 45° fan-out to the vias starts there
            let k = win.len();
            let wl = unit(win[k - 2], win[k - 1]);
            let s = to.1 - to.0;
            let across = (-wl.1 * s.x as f64 + wl.0 * s.y as f64).abs() / 2.0;
            let back = across - d;
            if back < 1.0 || back >= win[k - 2].dist(win[k - 1]) {
                return None;
            }
            win = window(add(t, -wl.0 * back, -wl.1 * back));
            if win.len() < 2 {
                return None;
            }
        }
        let (l, r) = (
            crate::diffpair::offset_path(&win, d),
            crate::diffpair::offset_path(&win, -d),
        );
        let (po, no) = if l[0].dist(p[a]) <= r[0].dist(p[a]) {
            (l, r)
        } else {
            (r, l)
        };
        let splice = |path: &[Pt], keep: usize, off: &[Pt], via: Pt| -> Option<Vec<Pt>> {
            if off.len() < 2 {
                return None;
            }
            let q = off[1] - path[keep];
            if u.0 * q.x as f64 + u.1 * q.y as f64 <= 0.0 {
                return None;
            }
            let mut out = path[..=keep].to_vec();
            out.extend_from_slice(&off[1..]);
            let last = *out.last().unwrap();
            out.pop();
            out.extend(shape(last, via, mode));
            crate::geom::simplify(&mut out);
            Some(out)
        };
        Some((splice(p, a - 1, &po, to.0)?, splice(n, b - 1, &no, to.1)?))
    }
}

/// Drag a differential pair's via pair: via `id` follows the cursor and the nearest free via
/// of net `partner` within `max_dist` (centre to centre) moves by the same vector, so the via
/// pair keeps its spacing; the stubs of both vias are re-shaped, both vias and all stubs push
/// together and never push each other.
pub fn drag_pair_via(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    partner: NetId,
    max_dist: Coord,
    cursor: Pt,
    s: &DragSettings,
) -> Result<DragResult, DragError> {
    let slack = pair_slack(world, cp, id, partner);
    let pid = partner_via(world, id, partner, max_dist)?;
    let p = via_at(world, id)?.0;
    drag_vias(world, &slack, &[id, pid], cursor - p, s)
}

/// The partner via of `id`: nearest unlocked via of net `partner`, centres within `max_dist`.
pub fn partner_via(
    world: &World,
    id: ItemId,
    partner: NetId,
    max_dist: Coord,
) -> Result<ItemId, DragError> {
    let (p, _) = via_at(world, id)?;
    let reach = crate::geom::BBox::of_points(p, p).inflate(max_dist);
    let mut best: Option<(f64, ItemId)> = None;
    for oid in world.query_bbox(&reach) {
        let o = world.get(oid).unwrap();
        let Shape::Via { p: q, .. } = o.shape else {
            continue;
        };
        let d = q.dist(p);
        if o.net != partner || o.locked || oid == id || d > max_dist as f64 {
            continue;
        }
        if best.is_none_or(|(bd, bid)| d < bd || (d == bd && oid < bid)) {
            best = Some((d, oid));
        }
    }
    best.map(|b| b.1).ok_or(DragError::NoPartner(id))
}

/// What a [`DragSession`] drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragTarget {
    Segment(ItemId),
    /// The corner of the chain through `id` nearest to `grab`.
    Corner {
        id: ItemId,
        grab: Pt,
    },
    Via(ItemId),
    /// The end of the chain through `id` nearest to `grab` (Q-125, end handle of a selected
    /// track): only the last leg is re-shaped, the rest of the chain stays.
    End {
        id: ItemId,
        grab: Pt,
    },
    PairSegment {
        id: ItemId,
        partner: NetId,
        max_pitch: Coord,
    },
    PairCorner {
        id: ItemId,
        partner: NetId,
        max_pitch: Coord,
        grab: Pt,
    },
    /// Via `id` and its partner via (net `partner`, centres within `max_dist`) move together.
    PairVia {
        id: ItemId,
        partner: NetId,
        max_dist: Coord,
    },
}

/// Diff-pair context of a net for [`pick_target`]: its partner net and the reach of the pair
/// drags (see [`DragTarget::PairSegment`] / [`DragTarget::PairVia`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickPair {
    pub partner: NetId,
    /// Largest member centre distance of a pair segment / corner drag.
    pub max_pitch: Coord,
    /// Largest via centre distance of a via pair drag.
    pub max_via_dist: Coord,
}

/// What the editor drags when the user grabs copper at `p` on copper layer `layer` (run 84):
/// a free via under `p` first (its pair via with it when `pair_of` names a partner net and a
/// partner via is in reach), else the track under `p` nearest to its centre line – the chain's
/// corner when `p` lies within one track width of a corner of its chain, else the segment;
/// as a pair drag when `pair_of` names a partner and the partner copper is in reach. Locked
/// copper, pads, keep-outs and net-less copper (the reserved nets from
/// [`crate::item::KEEPOUT_TRACKS`] up, incl. `NO_NET` / `FIXED_NET`) are never picked; ties go
/// to the lower id (deterministic).
/// `None`: nothing draggable under `p`. Every returned target starts a [`DragSession`].
pub fn pick_target(
    world: &World,
    p: Pt,
    layer: LayerId,
    pair_of: &dyn Fn(NetId) -> Option<PickPair>,
) -> Option<DragTarget> {
    let probe = crate::geom::BBox::of_points(p, p);
    let mut via: Option<(f64, ItemId)> = None;
    let mut track: Option<(f64, ItemId)> = None;
    for id in world.query_bbox(&probe) {
        let it = world.get(id).unwrap();
        if it.locked || it.net.0 >= crate::item::KEEPOUT_TRACKS.0 || !it.on_layer(layer) {
            continue;
        }
        let better = |best: &Option<(f64, ItemId)>, d: f64| {
            best.is_none_or(|(bd, bid)| d < bd || (d == bd && id < bid))
        };
        match it.shape {
            Shape::Via { p: q, diameter, .. } => {
                let d = q.dist(p);
                if d <= diameter as f64 / 2.0 && better(&via, d) {
                    via = Some((d, id));
                }
            }
            Shape::Track { a, b, width, .. } => {
                let d = crate::geom::dist_point_seg(p, a, b);
                if d <= width as f64 / 2.0 && better(&track, d) {
                    track = Some((d, id));
                }
            }
            Shape::Poly { .. } => {}
        }
    }
    if let Some((_, id)) = via {
        let net = world.get(id).unwrap().net;
        if let Some(pp) = pair_of(net) {
            if partner_via(world, id, pp.partner, pp.max_via_dist).is_ok() {
                return Some(DragTarget::PairVia {
                    id,
                    partner: pp.partner,
                    max_dist: pp.max_via_dist,
                });
            }
        }
        return Some(DragTarget::Via(id));
    }
    let (_, id) = track?;
    let chain = movable_chain(world, id).ok()?;
    let it = world.get(id).unwrap();
    let Shape::Track { width, .. } = it.shape else {
        return None;
    };
    let n = chain.path.len();
    let corner = (1..n.saturating_sub(1))
        .map(|k| chain.path[k])
        .filter(|c| c.dist(p) <= width as f64)
        .min_by(|x, y| x.dist(p).total_cmp(&y.dist(p)).then(x.cmp(y)));
    let pair = pair_of(it.net);
    match (corner, pair) {
        (Some(c), Some(pp)) => {
            // a partner track of the same layer near the corner
            let reach = crate::geom::BBox::of_points(c, c).inflate(2 * pp.max_pitch);
            let near = world.query_bbox(&reach).into_iter().any(|o| {
                let o = world.get(o).unwrap();
                o.net == pp.partner
                    && !o.locked
                    && matches!(o.shape, Shape::Track { a, b, layer: l, .. }
                        if l == chain.layer
                            && crate::geom::dist_point_seg(c, a, b) <= 2.0 * pp.max_pitch as f64)
            });
            Some(if near {
                DragTarget::PairCorner {
                    id,
                    partner: pp.partner,
                    max_pitch: pp.max_pitch,
                    grab: c,
                }
            } else {
                DragTarget::Corner { id, grab: c }
            })
        }
        (Some(c), None) => Some(DragTarget::Corner { id, grab: c }),
        (None, Some(pp)) => {
            let i = segment_index(&chain, world, id);
            Some(
                if partner_segment(world, &chain, i, pp.partner, pp.max_pitch).is_some() {
                    DragTarget::PairSegment {
                        id,
                        partner: pp.partner,
                        max_pitch: pp.max_pitch,
                    }
                } else {
                    DragTarget::Segment(id)
                },
            )
        }
        (None, None) => Some(DragTarget::Segment(id)),
    }
}

/// Drag with the editor's session shape (same as [`crate::router::Router`]):
/// `start(target)` → `update(cursor)`* → `commit()` (one transaction) | `cancel()`.
/// Every update starts from the board passed to [`DragSession::new`] (spring-back).
pub struct DragSession<'w> {
    world: &'w World,
    cp: &'w dyn ClearanceProvider,
    pub settings: DragSettings,
    target: Option<DragTarget>,
    last: Option<DragResult>,
    /// Cursor and settings of `last` (run 81): an update repeating both returns `last` as it
    /// is – every update starts from the same board, so the result would be the same.
    last_key: Option<(Pt, DragSettings)>,
    /// Shove attempts of `last` when it was capped (run 83): the next update at the same
    /// cursor and settings continues from them instead of repeating `last`.
    carry: Option<DragCarry>,
    /// A cache from the previous frame's session, adopted by `start` (run 84).
    carried: Option<DragCache>,
    rules_tag: u64,
}

/// A [`DragSession`]'s state for the next frame's session (run 84) – for an editor that builds
/// a session per frame (the session borrows the world): the last preview, its cursor and the
/// carried checks of an unsettled preview. `DragSession::new(..).with_cache(cache, rules_tag)`,
/// then `start(target)` adopts it when it was taken on the same world content (stamp), rules
/// tag and target; `take_cache()` after `update` / before dropping the session. With it the
/// per-frame sessions give exactly the previews of one long-lived session.
#[derive(Clone, Debug, Default)]
pub struct DragCache {
    ctx: Option<(u64, u64, DragTarget)>,
    last: Option<DragResult>,
    last_key: Option<(Pt, DragSettings)>,
    carry: Option<DragCarry>,
}

impl DragCache {
    /// Holds a preview (a diagnostic).
    pub fn is_empty(&self) -> bool {
        self.last.is_none()
    }
}

impl<'w> DragSession<'w> {
    pub fn new(world: &'w World, cp: &'w dyn ClearanceProvider, settings: DragSettings) -> Self {
        DragSession {
            world,
            cp,
            settings,
            target: None,
            last: None,
            last_key: None,
            carry: None,
            carried: None,
            rules_tag: 0,
        }
    }

    /// Adopt the previous frame's [`DragCache`] at the next `start` (see there). `rules_tag`
    /// must change whenever the clearance answers may change.
    pub fn with_cache(mut self, cache: DragCache, rules_tag: u64) -> Self {
        self.carried = Some(cache);
        self.rules_tag = rules_tag;
        self
    }

    /// The session's state for the next frame's session (the session keeps its own).
    pub fn take_cache(&self) -> DragCache {
        DragCache {
            ctx: self.target.map(|t| (self.world.stamp(), self.rules_tag, t)),
            last: self.last.clone(),
            last_key: self.last_key,
            carry: self.carry.clone(),
        }
    }

    /// The last result is final: no shove attempt of it was cut by
    /// [`DragSettings::shove_work_cap`]. Otherwise further updates at the same cursor refine it
    /// (each within about one work cap) and settle on the uncapped result – call `update`
    /// on idle frames until this holds, as with the tuning sessions.
    pub fn is_settled(&self) -> bool {
        self.carry.is_none()
    }

    /// Begin a drag; fails if the target is not draggable (locked, not a track / via).
    pub fn start(&mut self, target: DragTarget) -> Result<(), DragError> {
        self.cancel();
        match target {
            DragTarget::Via(id) => match self.world.get(id) {
                Some(Item {
                    shape: Shape::Via { .. },
                    locked: false,
                    ..
                }) => {}
                _ => return Err(DragError::NotAVia(id)),
            },
            DragTarget::PairVia {
                id,
                partner,
                max_dist,
            } => {
                partner_via(self.world, id, partner, max_dist)?;
            }
            DragTarget::Segment(id)
            | DragTarget::Corner { id, .. }
            | DragTarget::End { id, .. }
            | DragTarget::PairSegment { id, .. }
            | DragTarget::PairCorner { id, .. } => {
                movable_chain(self.world, id)?;
            }
        }
        self.target = Some(target);
        if let Some(c) = self.carried.take() {
            if c.ctx == Some((self.world.stamp(), self.rules_tag, target)) {
                (self.last, self.last_key, self.carry) = (c.last, c.last_key, c.carry);
            }
        }
        Ok(())
    }

    pub fn is_dragging(&self) -> bool {
        self.target.is_some()
    }

    /// Preview for the cursor: what replaces what (and collisions in highlight mode).
    pub fn update(&mut self, cursor: Pt) -> Result<&DragResult, DragError> {
        let target = self.target.ok_or(DragError::NotMovable(0))?;
        let same = self.last_key == Some((cursor, self.settings)) && self.last.is_some();
        if same && self.carry.is_none() {
            return self.last.as_ref().ok_or(DragError::NotMovable(0));
        }
        let carry = match self.carry.take() {
            Some(c) if same => DragCarry {
                calls: 0,
                capped: false,
                aborted: false,
                ..c
            },
            _ => DragCarry::default(),
        };
        let prev = CARRY.with(|c| c.borrow_mut().replace(carry));
        let (w, cp, s) = (self.world, self.cp, &self.settings);
        let r = match target {
            DragTarget::Segment(id) => drag_segment(w, cp, id, cursor, s),
            DragTarget::Corner { id, grab } => drag_corner(w, cp, id, grab, cursor, s),
            DragTarget::End { id, grab } => drag_end(w, cp, id, grab, cursor, s),
            DragTarget::Via(id) => drag_via(w, cp, id, cursor, s),
            DragTarget::PairSegment {
                id,
                partner,
                max_pitch,
            } => drag_pair_segment(w, cp, id, partner, max_pitch, cursor, s),
            DragTarget::PairCorner {
                id,
                partner,
                max_pitch,
                grab,
            } => drag_pair_corner(w, cp, id, partner, max_pitch, grab, cursor, s),
            DragTarget::PairVia {
                id,
                partner,
                max_dist,
            } => drag_pair_via(w, cp, id, partner, max_dist, cursor, s),
        };
        let carry = CARRY.with(|c| std::mem::replace(&mut *c.borrow_mut(), prev));
        let aborted = carry.as_ref().is_some_and(|c| c.aborted);
        self.carry = carry.filter(|c| c.capped && r.is_ok());
        let mut r = r?;
        if aborted {
            // run 84: stopped at the frame work before a result – the last preview stays
            // (nothing moved on the first update) until a refining update settles
            self.last_key = Some((cursor, self.settings));
            if self.last.is_none() {
                self.last = Some(r);
            }
            return Ok(self.last.as_ref().unwrap());
        }
        if s.reround_arcs && r.collisions.is_empty() && !r.removed.is_empty() {
            let tx = crate::router::Transaction {
                added: std::mem::take(&mut r.added),
                removed: std::mem::take(&mut r.removed),
                ..Default::default()
            };
            let rr = crate::reround::reround_arcs(&tx, w, cp);
            (r.added, r.removed, r.arcs) = (rr.added, rr.removed, rr.arcs);
        }
        let corner = match target {
            DragTarget::Corner { id, .. } => w.get(id).map(|it| vec![it.net]),
            DragTarget::PairCorner { id, partner, .. } => w.get(id).map(|it| vec![it.net, partner]),
            _ => None,
        };
        if let Some(nets) = corner
            .filter(|_| s.smooth_radius > 0 && r.collisions.is_empty() && !r.removed.is_empty())
        {
            let tx = crate::router::Transaction {
                added: std::mem::take(&mut r.added),
                removed: std::mem::take(&mut r.removed),
                arcs: std::mem::take(&mut r.arcs),
                ..Default::default()
            };
            let sm = crate::reround::smooth_corners(&tx, w, cp, &nets, s.smooth_radius);
            (r.added, r.removed, r.arcs) = (sm.added, sm.removed, sm.arcs);
        }
        if s.hugging != Hugging::Deg45 && r.collisions.is_empty() && !r.removed.is_empty() {
            let tx = crate::router::Transaction {
                added: std::mem::take(&mut r.added),
                removed: std::mem::take(&mut r.removed),
                arcs: std::mem::take(&mut r.arcs),
                ..Default::default()
            };
            let hg = crate::reround::hug_corners(&tx, w, cp, s.hugging == Hugging::Rounded);
            (r.added, r.removed, r.arcs) = (hg.added, hg.removed, hg.arcs);
        }
        self.last = Some(r);
        self.last_key = Some((cursor, self.settings));
        Ok(self.last.as_ref().unwrap())
    }

    /// The last preview as one edit transaction; `None` if nothing moved (or highlight mode
    /// with collisions – the editor must not commit a violation).
    pub fn commit(&mut self) -> Option<crate::router::Transaction> {
        // a capped preview is refined to its settled result first (run 83)
        while self.carry.is_some() {
            let (cursor, _) = self.last_key?;
            if self.update(cursor).is_err() {
                break;
            }
        }
        let r = self.last.take()?;
        self.target = None;
        if (r.added.is_empty() && r.removed.is_empty()) || !r.collisions.is_empty() {
            return None;
        }
        Some(crate::router::Transaction {
            added: r.added,
            removed: r.removed,
            modified: Vec::new(),
            arcs: r.arcs,
        })
    }

    pub fn cancel(&mut self) {
        self.target = None;
        self.last = None;
        self.last_key = None;
        self.carry = None;
    }
}
