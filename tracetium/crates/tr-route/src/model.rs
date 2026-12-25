//! Bridge between tr-model and the router: board import, rule-driven clearance and route
//! settings, and export of a router [`Transaction`] as an tr-model edit.
//!
//! Fixed copper is imported exactly where possible, locked: simple pads as capsules or convex
//! polygons, custom pads, copper regions and keep-out areas as exact convex pieces
//! ([`crate::convex`]; arc edges flattened, the pieces inflated by the chord tolerance). Arcs
//! are flattened into chords widened by the chord error (movable unless locked; a moved arc
//! is exported as its chord polyline at the arc's width, or as arcs again after
//! [`crate::reround::reround_arcs`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use tr_model::{
    shape::arc_points, units::um, Board, BoardBuilder, Layer, ObjDesc, ObjKind, ObjectId, PadShape,
    PadShapeKind, RuleKind, TrackId, ViaId,
};

use crate::geom::{Coord, Pt, PtExt};
use crate::item::{
    is_wall_net, model_net, net_of, ClearanceProvider, Item, ItemId, LayerId, NetId, Shape,
    FIXED_NET, KEEPOUT_PRIM_TRACKS, KEEPOUT_PRIM_VIAS, KEEPOUT_TRACKS, KEEPOUT_VIAS, NO_NET,
};
use crate::router::{RouteMode, RouteSettings, Transaction};
use crate::world::World;
use tr_model::edge_clearance::{edge_gaps, has_edge_matrix, largest_edge_gap};

/// Chord tolerance for arc flattening (the chord capsules are widened by twice this).
pub fn arc_tolerance() -> Coord {
    um(1.0)
}

fn mul_sqrt2_half_ceil(s: Coord) -> Coord {
    // ceil(s / 2 * sqrt 2) – half diagonal of a square of side s
    ((s as f64) * std::f64::consts::FRAC_1_SQRT_2).ceil() as Coord
}

/// Conservative capsule (spine a–b, width) around a centred, unrotated `sx × sy` shape.
/// `round` = the shape is a circle / stadium (exact), else a rectangle-like shape (enclosing).
fn capsule_local(sx: Coord, sy: Coord, round: bool) -> (Pt, Pt, Coord) {
    let (long, short, along_x) = if sx >= sy {
        (sx, sy, true)
    } else {
        (sy, sx, false)
    };
    let half = (long - short) / 2;
    let width = if round {
        short
    } else {
        2 * mul_sqrt2_half_ceil(short)
    };
    let (a, b) = if along_x {
        (Pt::new(-half, 0), Pt::new(half, 0))
    } else {
        (Pt::new(0, -half), Pt::new(0, half))
    };
    (a, b, width)
}

/// Exact core of a pad shape in pad coordinates (before rotation): a capsule (round / oval) or a
/// convex polygon + radius (rectangles, rounded rectangles, octagons, chamfered rectangles);
/// custom shapes: see [`pad_cores`] (exact convex pieces).
enum PadCore {
    Capsule(Pt, Pt, Coord),
    Poly(Vec<Pt>, Coord),
}

fn rect_pts(c: Pt, hx: Coord, hy: Coord) -> Vec<Pt> {
    vec![
        Pt::new(c.x - hx, c.y - hy),
        Pt::new(c.x + hx, c.y - hy),
        Pt::new(c.x + hx, c.y + hy),
        Pt::new(c.x - hx, c.y + hy),
    ]
}

/// Rectangle `±hx × ±hy` around `c` with corners cut by `k` (bit 0 = top-left, 1 = top-right,
/// 2 = bottom-left, 3 = bottom-right; Y up), counter-clockwise.
fn chamfered_pts(c: Pt, hx: Coord, hy: Coord, k: Coord, corners: u8) -> Vec<Pt> {
    let has = |bit: u8| k > 0 && corners & (1 << bit) != 0;
    let mut v = Vec::with_capacity(8);
    let mut corner = |p: Pt, cut: bool, from: (i64, i64), to: (i64, i64)| {
        if cut {
            v.push(Pt::new(p.x + from.0 * k, p.y + from.1 * k));
            v.push(Pt::new(p.x + to.0 * k, p.y + to.1 * k));
        } else {
            v.push(p);
        }
    };
    corner(Pt::new(c.x - hx, c.y - hy), has(2), (0, 1), (1, 0));
    corner(Pt::new(c.x + hx, c.y - hy), has(3), (-1, 0), (0, 1));
    corner(Pt::new(c.x + hx, c.y + hy), has(1), (0, -1), (-1, 0));
    corner(Pt::new(c.x - hx, c.y + hy), has(0), (1, 0), (0, -1));
    v
}

fn pad_core(shape: &PadShape) -> PadCore {
    match shape {
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            // halves rounded up: the core never shrinks
            let (hx, hy) = ((size_x + 1) / 2, (size_y + 1) / 2);
            let m = hx.min(hy);
            let c = *offset;
            match kind {
                PadShapeKind::Round => {
                    let (a, b, w) = capsule_local(*size_x, *size_y, true);
                    PadCore::Capsule(a + c, b + c, w)
                }
                PadShapeKind::Rect => PadCore::Poly(rect_pts(c, hx, hy), 0),
                PadShapeKind::RoundedRect { radius_pct } => {
                    let r = m * (*radius_pct).min(100) as Coord / 100;
                    PadCore::Poly(rect_pts(c, hx - r, hy - r), r)
                }
                PadShapeKind::Octagon => {
                    // rounded down (larger)
                    let k = (2.0 * m as f64 * tr_model::OCTAGON_CUT).floor() as Coord;
                    PadCore::Poly(chamfered_pts(c, hx, hy, k, 0xF), 0)
                }
                PadShapeKind::Chamfered {
                    chamfer_pct,
                    corners,
                } => {
                    let k = m * (*chamfer_pct).min(100) as Coord / 100;
                    PadCore::Poly(chamfered_pts(c, hx, hy, k, *corners), 0)
                }
            }
        }
        PadShape::Custom { .. } => unreachable!("custom pads go through pad_cores"),
    }
}

/// Exact convex pieces of an tr-model shape (outer contour minus holes), flattened with the
/// chord tolerance; `r` = the tolerance when the shape has arc edges (the copper bulges up to
/// that far outside the chords), else 0.
fn shape_pieces(shape: &tr_model::shape::Shape) -> (Vec<Vec<Pt>>, Coord) {
    let tol = arc_tolerance();
    let arcs = std::iter::once(&shape.outer)
        .chain(shape.holes.iter())
        .any(|c| c.vertices.iter().any(|v| v.arc.is_some()));
    let holes: Vec<Vec<Pt>> = shape.holes.iter().map(|h| h.flatten(tol)).collect();
    let (pieces, cut) = crate::convex::decompose_large(&shape.outer.flatten(tol), &holes);
    // cut points are rounded to the grid: one unit of inflation keeps the pieces conservative
    let r = if arcs { tol } else { 0 }.max(if cut { 1 } else { 0 });
    (pieces, r)
}

/// Router cores of a pad shape: one core for the simple shapes, the exact convex pieces of a
/// custom shape (its bounding rectangle if the decomposition yields nothing).
fn pad_cores(shape: &PadShape) -> Vec<PadCore> {
    match shape {
        PadShape::Custom { shape } => {
            let (pieces, r) = shape_pieces(shape);
            if pieces.is_empty() {
                let bb = shape.bbox();
                let c = bb.center();
                return vec![PadCore::Poly(
                    rect_pts(c, bb.width() / 2 + 1, bb.height() / 2 + 1),
                    0,
                )];
            }
            pieces.into_iter().map(|p| PadCore::Poly(p, r)).collect()
        }
        s => vec![pad_core(s)],
    }
}

/// Router shape of a pad core placed at `pos`, rotated by `rot` degrees (rotated polygons get
/// one unit of extra radius for the rounding of their vertices).
fn placed_core(core: &PadCore, pos: Pt, rot: f64, layer: LayerId) -> Shape {
    let place = |q: Pt| q.rotated(Pt::new(0, 0), rot) + pos;
    let snapped = rot.rem_euclid(90.0) == 0.0;
    match core {
        PadCore::Capsule(a, b, width) => Shape::Track {
            a: place(*a),
            b: place(*b),
            width: *width,
            layer,
        },
        PadCore::Poly(pts, r) => Shape::Poly {
            pts: pts.iter().map(|&q| place(q)).collect(),
            r: r + if snapped { 0 } else { 1 },
            layer,
        },
    }
}

/// First item id handed out for imported objects without an id of their own (pads, arc chords,
/// fills, …). tr-model ids are allocated sequentially from 1, so tracks and vias added later
/// keep their model id as item id without colliding (see [`update`]).
pub const FRESH_IDS: ItemId = 1 << 40;

/// Import all copper of `board` into a router [`World`].
///
/// Tracks and vias keep their tr-model id as item id; every other object gets fresh item ids
/// (from [`FRESH_IDS`] or `board.next_id()`, whichever is larger) and is recorded in the
/// world's origin map.
pub fn import(board: &Board) -> World {
    let n = board.copper_count();
    let mut w = World::new(tr_model::mm(1.0));
    w.reserve_ids(board.next_id().max(FRESH_IDS));
    w.set_copper_layers(n);
    w.set_pad_drills(has_hole_pairs(board));
    for t in board.tracks().iter() {
        import_track(&mut w, board, t);
    }
    for v in board.vias().iter() {
        import_via(&mut w, board, v);
    }
    let tol = arc_tolerance();
    for a in board.arcs().iter() {
        import_arc(&mut w, board, a);
    }
    for p in board.pads().iter() {
        import_pad(&mut w, board, p);
    }
    for f in board.fills().iter() {
        import_fill(&mut w, board, f);
    }
    // board outline and cut-outs: thin locked walls on every copper layer (copper must stay
    // inside; the walls carry the default clearance – a dedicated outline clearance rule is
    // MODEL_REQUESTS #13's object-level resolver)
    let shape = board.shape();
    for c in std::iter::once(&shape.outline).chain(board.board_cutouts().map(|(_, c)| c)) {
        if c.is_empty() {
            continue;
        }
        let pts = c.flatten(tol);
        let mut ring = crate::world::Ring::new(pts.clone());
        for l in 0..n {
            let mut ids = Vec::with_capacity(pts.len());
            for i in 0..pts.len() {
                let it = Item {
                    id: 0,
                    net: FIXED_NET,
                    shape: Shape::Track {
                        a: pts[i],
                        b: pts[(i + 1) % pts.len()],
                        width: 2 * tol,
                        layer: l,
                    },
                    locked: true,
                };
                ids.push(w.insert(it));
            }
            if let Some(r) = ring.as_mut() {
                r.set_walls(l as LayerId, ids);
            }
        }
        if let Some(r) = ring {
            w.add_ring(r);
        }
    }
    for k in board.keepouts().iter() {
        import_keepout(&mut w, board, k);
    }
    for r in board.regions().iter() {
        import_region(&mut w, board, r);
    }
    w
}

/// Copper layers a keep-out primitive restricts (run 68; how tr-io-refeda delivers the file's
/// keep-outs – it creates no `Keepout` objects, see tr-model the model notes R3 finding 1): a
/// track / arc / fill / region on the Keep-Out layer restricts every copper layer, a copper
/// primitive with the keep-out flag its own layer. `None` = not a keep-out. Keep-out primitives
/// are imported as locked net-less obstacles for the copper they forbid ([`keepout_net`]; the
/// clearance rules apply to them like tr-geom's `keepout_gap_for`: no net, the primitive's own
/// object kind) and are never moved or exported.
pub fn keepout_layers(
    layer: Layer,
    flags: &tr_model::PrimFlags,
    n: u8,
) -> Option<std::ops::Range<LayerId>> {
    match layer {
        Layer::KeepOut => Some(0..n),
        Layer::Copper(l) if flags.keepout => Some(l..l + 1),
        _ => None,
    }
}

/// Router net of a keep-out primitive with `flags`: which of the router's copper it forbids. `None` =
/// neither tracks nor vias, no obstacle at all. Measured in the reference tool: interactive routing goes around a keep-out only when it
/// restricts tracks (arcs count as tracks), a via is reported only against one that restricts vias.
fn keepout_net(flags: &tr_model::PrimFlags) -> Option<NetId> {
    use tr_model::PrimFlags as F;
    let mask = flags.keepout_restrictions();
    match (mask & F::KEEPOUT_TRACK != 0, mask & F::KEEPOUT_VIA != 0) {
        (true, true) => Some(NO_NET),
        (true, false) => Some(KEEPOUT_PRIM_TRACKS),
        (false, true) => Some(KEEPOUT_PRIM_VIAS),
        (false, false) => None,
    }
}

/// Is board object `o` a keep-out primitive ([`keepout_layers`])?
pub fn is_keepout_obj(board: &Board, o: tr_model::ObjectId) -> bool {
    let n = board.copper_count();
    let ko = |l: Layer, f: &tr_model::PrimFlags| keepout_layers(l, f, n).is_some();
    match board.kind_of(o) {
        Some(tr_model::ObjKind::Track) => board
            .track(TrackId(o.0))
            .is_some_and(|t| ko(t.layer, &t.flags)),
        Some(tr_model::ObjKind::Arc) => board
            .arc(tr_model::ArcId(o.0))
            .is_some_and(|t| ko(t.layer, &t.flags)),
        Some(tr_model::ObjKind::Fill) => board
            .fill(tr_model::FillId(o.0))
            .is_some_and(|t| ko(t.layer, &t.flags)),
        Some(tr_model::ObjKind::Region) => board
            .region(tr_model::RegionId(o.0))
            .is_some_and(|t| t.kind == tr_model::RegionKind::Copper && ko(t.layer, &t.flags)),
        _ => false,
    }
}

/// A member of a parametric SmartUnion (type 9, rectangle) is rebuilt by RefEDA from the
/// union's parameters on load (tr-model 0.18.0) – a shoved or dragged member would be lost, so
/// the router keeps such members fixed (locked obstacles).
pub fn union_rebuilt(board: &Board, union_index: u32) -> bool {
    union_index != 0
        && board
            .smart_unions()
            .iter()
            .any(|u| u.index == union_index && u.kind == tr_model::SmartUnion::RECTANGLE)
}

#[allow(unused_variables)]
fn import_track(w: &mut World, board: &Board, t: &tr_model::Track) {
    let n = board.copper_count();
    let tol = arc_tolerance();
    if let Some(ls) = keepout_layers(t.layer, &t.flags, n) {
        let Some(net) = keepout_net(&t.flags) else {
            return;
        };
        for l in ls {
            let it = Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a: t.start,
                    b: t.end,
                    width: t.width,
                    layer: l,
                },
                locked: true,
            };
            w.insert_with_origin(it, t.id.into());
        }
        return;
    }
    let Layer::Copper(l) = t.layer else { return };
    let it = Item {
        id: t.id.0,
        net: net_of(t.net),
        shape: Shape::Track {
            a: t.start,
            b: t.end,
            width: t.width,
            layer: l,
        },
        locked: t.flags.locked
            || t.flags.polygon_fill
            || t.component.is_some()
            || union_rebuilt(board, t.union_index),
    };
    w.insert_with_origin(it, t.id.into());
}

#[allow(unused_variables)]
fn import_via(w: &mut World, board: &Board, v: &tr_model::Via) {
    let n = board.copper_count();
    let tol = arc_tolerance();
    let d = v.per_layer.values().copied().fold(v.diameter, Coord::max);
    let it = Item {
        id: v.id.0,
        net: net_of(v.net),
        shape: Shape::Via {
            p: v.position,
            diameter: d,
            layers: (v.from.min(v.to), v.from.max(v.to)),
        },
        // a via of a footprint stays with its component, like the component's pads (Q-096 phase 5)
        locked: v.flags.locked || v.component.is_some(),
    };
    w.insert_with_origin(it, v.id.into());
    w.set_via_hole(v.id.0, v.hole);
}

#[allow(unused_variables)]
fn import_arc(w: &mut World, board: &Board, a: &tr_model::Arc) {
    let n = board.copper_count();
    let tol = arc_tolerance();
    let ko = keepout_layers(a.layer, &a.flags, n);
    let layers: Vec<LayerId> = match (&ko, a.layer) {
        (Some(ls), _) => ls.clone().collect(),
        (None, Layer::Copper(l)) => vec![l],
        _ => return,
    };
    let (s, e) = (a.start_point(), a.end_point());
    let mut pts = vec![s];
    pts.extend(arc_points(a.center, s, e, true, tol));
    pts.push(e);
    if ko.is_some() {
        // keep-out arc (run 68): locked net-less chords on every layer it restricts
        let Some(net) = keepout_net(&a.flags) else {
            return;
        };
        for l in layers {
            for c in pts.windows(2) {
                let it = Item {
                    id: 0,
                    net,
                    shape: Shape::Track {
                        a: c[0],
                        b: c[1],
                        width: a.width + 2 * tol,
                        layer: l,
                    },
                    locked: true,
                };
                w.insert_with_origin(it, a.id.into());
            }
        }
        return;
    }
    let l = layers[0];
    // chords widened by the chord error; movable like tracks (a shoved arc becomes its
    // chord polyline, exported at the arc's own width – see `to_model_edit`)
    for c in pts.windows(2) {
        let it = Item {
            id: 0,
            net: net_of(a.net),
            shape: Shape::Track {
                a: c[0],
                b: c[1],
                width: a.width + 2 * tol,
                layer: l,
            },
            locked: a.flags.locked
                || a.flags.polygon_fill
                || a.component.is_some()
                || union_rebuilt(board, a.union_index),
        };
        w.insert_with_origin(it, a.id.into());
    }
}

/// Shapes of a pad drill: a round hole is one through item (a via shape), a square hole or a
/// slot one item per copper layer. The hole offset is pad-local (rotated with the pad), a
/// slot's rotation is taken relative to the pad (UNVERIFIED against RefEDA).
fn drill_shapes(p: &tr_model::Pad, h: &tr_model::Hole, n: u8) -> Vec<Shape> {
    let c = p.position + Pt::new(h.offset.x, h.offset.y).rotated(Pt::new(0, 0), p.rotation);
    let d = h.diameter;
    match h.kind {
        tr_model::HoleKind::Round => vec![Shape::Via {
            p: c,
            diameter: d,
            layers: (0, n.saturating_sub(1)),
        }],
        tr_model::HoleKind::Square => {
            let core = PadCore::Poly(rect_pts(Pt::new(0, 0), d / 2, d / 2), 0);
            (0..n)
                .map(|l| placed_core(&core, c, p.rotation, l))
                .collect()
        }
        tr_model::HoleKind::Slot { length, rotation } => {
            let half = (length.max(d) - d) / 2;
            let core = PadCore::Capsule(Pt::new(-half, 0), Pt::new(half, 0), d);
            (0..n)
                .map(|l| placed_core(&core, c, p.rotation + rotation, l))
                .collect()
        }
    }
}

/// Does an enabled per object-kind clearance table (`RuleKind::ClearanceObjects`) name the
/// "Hole" kind? Then [`import`] adds the drills of plated pads as items of their own.
pub fn has_hole_pairs(board: &Board) -> bool {
    board.rules().iter().any(|r| {
        r.enabled
            && matches!(&r.kind, RuleKind::ClearanceObjects { pairs }
                if pairs.iter().any(|(a, b, _)| a == "Hole" || b == "Hole"))
    })
}

#[allow(unused_variables)]
fn import_pad(w: &mut World, board: &Board, p: &tr_model::Pad) {
    let n = board.copper_count();
    let tol = arc_tolerance();
    let mut any_copper = false;
    for l in 0..n {
        let Some(shape) = p.shape_on(l, n) else {
            continue;
        };
        any_copper = true;
        for core in pad_cores(shape) {
            let it = Item {
                id: 0,
                net: net_of(p.net),
                shape: placed_core(&core, p.position, p.rotation, l),
                locked: true,
            };
            w.insert_with_origin(it, p.id.into());
        }
    }
    let Some(h) = p.hole else { return };
    // a bare (non-plated) hole is an obstacle on every layer; the drill of a plated pad is an
    // item of its own only when a per-kind clearance table gives holes their own gap (it lies
    // inside the lands otherwise)
    if any_copper && !w.pad_drills() {
        return;
    }
    let net = if any_copper { net_of(p.net) } else { NO_NET };
    for shape in drill_shapes(p, &h, n) {
        let it = Item {
            id: 0,
            net,
            shape,
            locked: true,
        };
        let id = w.insert_with_origin(it, p.id.into());
        w.mark_drill(id);
    }
}

#[allow(unused_variables)]
fn import_fill(w: &mut World, board: &Board, f: &tr_model::Fill) {
    let n = board.copper_count();
    let tol = arc_tolerance();
    let ko = keepout_layers(f.layer, &f.flags, n);
    let (layers, net): (Vec<LayerId>, NetId) = match (ko, f.layer) {
        (Some(ls), _) => match keepout_net(&f.flags) {
            Some(net) => (ls.collect(), net),
            None => return,
        },
        (None, Layer::Copper(l)) => (vec![l], net_of(f.net)),
        _ => return,
    };
    let r = tr_model::Rect::new(f.corner1, f.corner2);
    let core = PadCore::Poly(
        rect_pts(Pt::new(0, 0), r.width() / 2 + 1, r.height() / 2 + 1),
        0,
    );
    for l in layers {
        let it = Item {
            id: 0,
            net,
            shape: placed_core(&core, r.center(), f.rotation, l),
            locked: true,
        };
        w.insert_with_origin(it, f.id.into());
    }
}

#[allow(unused_variables)]
fn import_keepout(w: &mut World, board: &Board, k: &tr_model::Keepout) {
    let n = board.copper_count();
    let tol = arc_tolerance();
    if !(k.restrict.tracks || k.restrict.vias) {
        return;
    }
    // run 68: a keep-out restricting one kind only ignores the other
    let net = match (k.restrict.tracks, k.restrict.vias) {
        (true, false) => KEEPOUT_TRACKS,
        (false, true) => KEEPOUT_VIAS,
        _ => FIXED_NET,
    };
    // centre-line pieces (width) of the keep-out; areas as exact convex pieces
    let mut pieces: Vec<(Pt, Pt, Coord)> = Vec::new();
    let mut area_pieces: Vec<Vec<Pt>> = Vec::new();
    let mut area_r: Coord = 0;
    match &k.geom {
        tr_model::KeepoutGeom::Track { start, end, width } => pieces.push((*start, *end, *width)),
        tr_model::KeepoutGeom::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            width,
        } => {
            let at = |deg: f64| {
                let (sn, cs) = deg.to_radians().sin_cos();
                Pt::new(
                    center.x + (*radius as f64 * cs).round() as Coord,
                    center.y + (*radius as f64 * sn).round() as Coord,
                )
            };
            let (s0, e0) = (at(*start_angle), at(*end_angle));
            let mut pts = vec![s0];
            pts.extend(arc_points(*center, s0, e0, true, tol));
            pts.push(e0);
            pieces.extend(pts.windows(2).map(|w| (w[0], w[1], width + 2 * tol)));
        }
        tr_model::KeepoutGeom::Area(shape) => {
            // exact filled area (convex pieces); boundary walls only if it decomposes
            // to nothing
            let (polys, r) = shape_pieces(shape);
            if polys.is_empty() {
                for c in std::iter::once(&shape.outer).chain(shape.holes.iter()) {
                    let pts = c.flatten(tol);
                    for i in 0..pts.len() {
                        pieces.push((pts[i], pts[(i + 1) % pts.len()], 2 * tol));
                    }
                }
            }
            area_pieces = polys;
            area_r = r;
        }
    }
    for l in 0..n {
        let on = k.layers.contains(Layer::Copper(l), n) || k.layers.contains(Layer::KeepOut, n);
        if !on {
            continue;
        }
        for (a, b, width) in &pieces {
            let it = Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a: *a,
                    b: *b,
                    width: *width,
                    layer: l,
                },
                locked: true,
            };
            w.insert_with_origin(it, k.id.into());
        }
        for pts in &area_pieces {
            let it = Item {
                id: 0,
                net,
                shape: Shape::Poly {
                    pts: pts.clone(),
                    r: area_r,
                    layer: l,
                },
                locked: true,
            };
            w.insert_with_origin(it, k.id.into());
        }
    }
}

#[allow(unused_variables)]
fn import_region(w: &mut World, board: &Board, r: &tr_model::Region) {
    let n = board.copper_count();
    let tol = arc_tolerance();
    if r.kind != tr_model::RegionKind::Copper {
        return;
    }
    let ko = keepout_layers(r.layer, &r.flags, n);
    let (layers, net): (Vec<LayerId>, NetId) = match (ko, r.layer) {
        (Some(ls), _) => match keepout_net(&r.flags) {
            Some(net) => (ls.collect(), net),
            None => return,
        },
        (None, Layer::Copper(l)) => (vec![l], net_of(r.net)),
        _ => return,
    };
    for l in layers {
        import_region_on(w, r, l, net);
    }
}

fn import_region_on(w: &mut World, r: &tr_model::Region, l: LayerId, net: NetId) {
    let (polys, pr) = shape_pieces(&r.shape);
    if polys.is_empty() {
        // degenerate outline: conservative capsule around the bounding box
        let bb = r.shape.bbox();
        let (a, b, width) = capsule_local(bb.width(), bb.height(), false);
        let c = bb.center();
        let it = Item {
            id: 0,
            net,
            shape: Shape::Track {
                a: a + c,
                b: b + c,
                width,
                layer: l,
            },
            locked: true,
        };
        w.insert_with_origin(it, r.id.into());
    }
    for pts in polys {
        let it = Item {
            id: 0,
            net,
            shape: Shape::Poly {
                pts,
                r: pr,
                layer: l,
            },
            locked: true,
        };
        w.insert_with_origin(it, r.id.into());
    }
}

/// Bring a world imported from the board before an edit up to date with the edited `board`,
/// from the edit's tr-model journal (`BoardBuilder::take_changes`), instead of a full
/// [`import`]. Returns `false` – the world is then unspecified and the caller must re-import –
/// when the journal touches something only a full import handles: components (their
/// primitives' lock state), polygons, the board outline / cut-outs, a changed copper layer
/// count, or ids at or above [`FRESH_IDS`]. Objects without copper (nets, rules, texts, bodies)
/// are ignored. The result holds the same items as `import(board)` (item ids of objects
/// without an id of their own may differ).
pub fn update(world: &mut World, board: &Board, changes: &[tr_model::Change]) -> bool {
    use tr_model::{Change, ObjKind};
    if world.copper_layers() != board.copper_count() {
        return false;
    }
    let mut touched: std::collections::BTreeMap<tr_model::ObjectId, ObjKind> =
        std::collections::BTreeMap::new();
    for c in changes {
        let (Change::Added(id, k) | Change::Modified(id, k) | Change::Removed(id, k)) = *c;
        match k {
            ObjKind::Rule if has_hole_pairs(board) != world.pad_drills() => return false,
            ObjKind::Net
            | ObjKind::NetClass
            | ObjKind::DiffPair
            | ObjKind::Rule
            | ObjKind::Text
            | ObjKind::Body => {}
            ObjKind::Track
            | ObjKind::Arc
            | ObjKind::Via
            | ObjKind::Pad
            | ObjKind::Fill
            | ObjKind::Region
            | ObjKind::Keepout => {
                if id.0 >= FRESH_IDS {
                    return false;
                }
                touched.insert(id, k);
            }
            ObjKind::Component | ObjKind::Polygon | ObjKind::Cutout | ObjKind::Outline => {
                return false
            }
        }
    }
    let objs: BTreeSet<tr_model::ObjectId> = touched.keys().copied().collect();
    world.remove_imported(&objs);
    for (id, k) in touched {
        let raw = id.0;
        match k {
            ObjKind::Track => {
                if let Some(t) = board.track(tr_model::TrackId(raw)) {
                    import_track(world, board, t);
                }
            }
            ObjKind::Via => {
                if let Some(v) = board.via(tr_model::ViaId(raw)) {
                    import_via(world, board, v);
                }
            }
            ObjKind::Arc => {
                if let Some(a) = board.arc(tr_model::ArcId(raw)) {
                    import_arc(world, board, a);
                }
            }
            ObjKind::Pad => {
                if let Some(p) = board.pad(tr_model::PadId(raw)) {
                    import_pad(world, board, p);
                }
            }
            ObjKind::Fill => {
                if let Some(f) = board.fill(tr_model::FillId(raw)) {
                    import_fill(world, board, f);
                }
            }
            ObjKind::Region => {
                if let Some(r) = board.region(tr_model::RegionId(raw)) {
                    import_region(world, board, r);
                }
            }
            ObjKind::Keepout => {
                if let Some(k) = board.keepouts().get(tr_model::KeepoutId(raw)) {
                    import_keepout(world, board, k);
                }
            }
            _ => {}
        }
    }
    true
}

/// Effective permittivity for a track of `width` on copper layer `layer`, from the stack-up:
/// outer layers as microstrip (closed-form quasi-static approximation over the adjacent
/// dielectric), inner layers as stripline (εeff = εr of the surrounding dielectric, mean of both
/// sides). Fallback εr = 4.5 when the stack-up has no dielectric data.
pub fn eps_eff(board: &Board, layer: LayerId, width: Coord) -> f64 {
    use tr_model::StackEntry;
    let st = board.stackup();
    let n = board.copper_count();
    // Dielectric above / below the layer up to the next copper: (εr, thickness). Several plies between two copper
    // layers act in series: Σd / Σ(d/ε), with one ply exactly its own εr. Readers store εr 1 when the file has none.
    type Diel = Option<(f64, Coord)>;
    let ply = |gap: Diel, dk: f64, d: Coord| {
        let dk = if dk > 1.0 { dk } else { 4.5 };
        match gap {
            Some((e, h)) if h > 0 && d > 0 => {
                let sum = h as f64 + d as f64;
                Some((sum / (h as f64 / e + d as f64 / dk), h.saturating_add(d)))
            }
            Some((_, h)) if h > 0 => gap,
            _ => Some((dk, d)),
        }
    };
    let mut seen = 0u8;
    let (mut above, mut gap): (Diel, Diel) = (None, None);
    let mut after = false;
    for e in &st.entries {
        match e {
            StackEntry::Dielectric { dk, thickness, .. } => gap = ply(gap, *dk, *thickness),
            StackEntry::Copper { .. } => {
                if after {
                    break;
                }
                if seen == layer {
                    above = gap;
                    after = true;
                }
                gap = None;
                seen += 1;
            }
        }
    }
    let below = if after { gap } else { None };
    let outer = layer == 0 || layer + 1 == n;
    let er = |x: Diel| x.map(|v| v.0);
    if !outer {
        return match (er(above), er(below)) {
            (Some(a), Some(b)) => (a + b) / 2.0,
            (Some(a), None) | (None, Some(a)) => a,
            _ => 4.5,
        };
    }
    let Some((e, h)) = (if layer == 0 { below } else { above }) else {
        return (4.5 + 1.0) / 2.0 + (4.5 - 1.0) / 2.0 / (1.0f64 + 12.0).sqrt();
    };
    let u = width as f64 / h.max(1) as f64;
    (e + 1.0) / 2.0 + (e - 1.0) / 2.0 / (1.0 + 12.0 / u).sqrt()
}

/// Length window of a net from its `Length { min, max }` rule (tr-model 0.4.0
/// `Board::length_rule`), in tr-model units, as the tuner's target: the middle of the window
/// (`min` if `max ≤ min`). `None` without a rule – the editor then supplies the target.
pub fn length_target(board: &Board, net: NetId) -> Option<f64> {
    let (min, max) = board.length_rule(net)?;
    Some(if max > min {
        (min as f64 + max as f64) / 2.0
    } else {
        min as f64
    })
}

/// Routed copper length of `net` on the board: tracks plus exact arc lengths (vias and pad
/// stubs not counted), in tr-model units.
pub fn routed_length(board: &Board, net: NetId) -> f64 {
    let t: f64 = board
        .tracks()
        .iter()
        .filter(|t| t.net == Some(net))
        .map(|t| t.start.dist(t.end))
        .sum();
    let a: f64 = board
        .arcs()
        .iter()
        .filter(|a| a.net == Some(net))
        .map(|a| {
            let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
            let sweep = if sweep == 0.0 { 360.0 } else { sweep };
            a.radius as f64 * sweep.to_radians()
        })
        .sum();
    t + a
}

/// Depth of the middle of every copper layer below the board's top surface, by stack index
/// (copper + dielectric thicknesses of the stack-up, top → bottom).
pub(crate) fn copper_depths(board: &Board) -> BTreeMap<u8, f64> {
    let mut z = 0.0;
    let mut out = BTreeMap::new();
    for e in &board.stackup().entries {
        match e {
            tr_model::StackEntry::Copper {
                index, thickness, ..
            } => {
                out.insert(*index, z + *thickness as f64 / 2.0);
                z += *thickness as f64;
            }
            tr_model::StackEntry::Dielectric { thickness, .. } => z += *thickness as f64,
        }
    }
    out
}

/// Length the vias of `net` add to its signal (Q-042 spec §6 "signal length", Q-095): for every
/// via, the stack distance between the outermost two copper layers on which a track or arc of
/// the net ends at the via (within its land) – the dielectrics and copper between them plus half
/// of each end layer's copper. A via used on one layer only (a stub, or not yet connected) adds
/// nothing; pads are not looked at (a pad on the via is not counted as a used layer).
pub fn via_length(board: &Board, net: NetId) -> f64 {
    let depth = copper_depths(board);
    let mut ends: Vec<(Pt, u8)> = Vec::new();
    for t in board.tracks().iter().filter(|t| t.net == Some(net)) {
        if let Layer::Copper(l) = t.layer {
            ends.push((t.start, l));
            ends.push((t.end, l));
        }
    }
    for a in board.arcs().iter().filter(|a| a.net == Some(net)) {
        if let Layer::Copper(l) = a.layer {
            ends.push((a.start_point(), l));
            ends.push((a.end_point(), l));
        }
    }
    let mut total = 0.0;
    for v in board.vias().iter().filter(|v| v.net == Some(net)) {
        let r = v.diameter as f64 / 2.0;
        let used: Vec<u8> = ends
            .iter()
            .filter(|(p, l)| v.spans(*l) && p.dist(v.position) <= r)
            .map(|x| x.1)
            .collect();
        let (Some(lo), Some(hi)) = (used.iter().min(), used.iter().max()) else {
            continue;
        };
        if let (Some(a), Some(b)) = (depth.get(lo), depth.get(hi)) {
            total += (b - a).abs();
        }
    }
    total
}

/// Signal length of `net`: [`routed_length`] plus [`via_length`] (what the tuner, its gauge and
/// the matched-length window measure).
pub fn signal_length(board: &Board, net: NetId) -> f64 {
    routed_length(board, net) + via_length(board, net)
}

/// A matched-length group: the nets governed by one `MatchedLengths { tolerance }` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedGroup {
    pub rule: String,
    pub nets: Vec<NetId>,
    pub tolerance: Coord,
}

fn net_ctx(board: &Board, net: NetId) -> (Option<&str>, Vec<&str>, Option<&str>) {
    (
        board.net_name(Some(net)),
        board.classes_of(net).map(|c| c.name.as_str()).collect(),
        board.diff_pair_of(net).map(|d| d.name.as_str()),
    )
}

/// The highest-priority `MatchedLengths` rule for `net` (tr-model resolver semantics:
/// enabled rules by priority, first scope match; raw queries the model cannot evaluate are
/// skipped) and every net for which that same rule is the resolved one, sorted by id.
pub fn matched_group(board: &Board, net: NetId) -> Option<MatchedGroup> {
    use tr_model::rules::{resolve, ObjCtx};
    let rule_for = |n: NetId| {
        let (name, classes, dp) = net_ctx(board, n);
        let o = ObjCtx {
            net: name,
            classes: &classes,
            layer: None,
            component: None,
            diff_pair: dp,
        };
        resolve(
            board.rules().iter(),
            |k| matches!(k, RuleKind::MatchedLengths { .. }),
            &o,
            None,
        )
        .0
        .map(|r| r.id)
    };
    let rid = rule_for(net)?;
    let rule = board.rules().iter().find(|r| r.id == rid)?;
    let RuleKind::MatchedLengths { tolerance } = rule.kind else {
        return None;
    };
    let mut nets: Vec<NetId> = board
        .nets()
        .iter()
        .map(|n| n.id)
        .filter(|&n| rule_for(n) == Some(rid))
        .collect();
    nets.sort();
    Some(MatchedGroup {
        rule: rule.name.clone(),
        nets,
        tolerance,
    })
}

/// Length window for tuning `net`: the `Length` rule window intersected with the matched-length
/// window `[L_max − tolerance, L_max]` (`L_max` = longest [`signal_length`] in the net's
/// [`matched_group`]). Disjoint windows: the `Length` rule wins (hard limits). `None` without
/// either rule.
pub fn tuning_window(board: &Board, net: NetId) -> Option<(f64, f64)> {
    let len = board
        .length_rule(net)
        .map(|(lo, hi)| (lo as f64, if hi > lo { hi as f64 } else { lo as f64 }));
    let matched = matched_group(board, net).map(|g| {
        let lmax = g
            .nets
            .iter()
            .map(|&n| signal_length(board, n))
            .fold(0.0, f64::max);
        ((lmax - g.tolerance as f64).max(0.0), lmax)
    });
    match (len, matched) {
        (Some(l), Some(m)) => {
            let (lo, hi) = (l.0.max(m.0), l.1.min(m.1));
            Some(if lo <= hi { (lo, hi) } else { l })
        }
        (l, m) => l.or(m),
    }
}

/// Tuner target for `net` from the rules: the middle of [`tuning_window`], or `None` when
/// there is no rule or the net's signal length already lies inside the window.
pub fn tuning_target(board: &Board, net: NetId) -> Option<f64> {
    let (lo, hi) = tuning_window(board, net)?;
    let l = signal_length(board, net);
    (l < lo || l > hi).then_some((lo + hi) / 2.0)
}

/// Clearance from the board's design rules (`Board::clearance`), cached per (net, net, layer).
///
/// Not `Sync` (interior cache); one instance per routing session / worker.
pub struct BoardRules<'b> {
    board: &'b Board,
    max: Coord,
    /// Clearance to board-edge / keep-out walls (`FIXED_NET`): the highest-priority
    /// board-outline clearance rule, else the default clearance.
    edge: Coord,
    /// The Board Outline Clearance rule when it has values per object kind.
    edge_rule: Option<&'b tr_model::Rule>,
    cache: RefCell<HashMap<(u64, u64, u8), Coord>>,
    /// The world whose imported items carry per-object context (pad clearance overrides,
    /// object descriptions) – resolved lazily per item, see [`BoardRules::with_overrides`].
    world: Option<&'b World>,
    /// Some imported pad has a clearance override (they raise the requirement to
    /// `max(rule, override(s))`, as tr-geom's DRC does).
    has_overrides: bool,
    /// The board has clearance rules that depend on the object (kind queries such as
    /// `IsPad`, component scopes): resolve per object description, not per net pair.
    object_rules: bool,
    /// Per item: object description (imported items; `None` = new router copper, kind from
    /// the shape) and clearance override (0 = none). Filled on first use.
    items: RefCell<HashMap<ItemId, (Option<ObjDesc>, Coord)>>,
    obj_cache: RefCell<HashMap<(DescKey, DescKey, u8), Coord>>,
    /// Which object kind new / moved router tracks resolve as (see [`NewTrackKinds`]).
    new_tracks: NewTrackKinds,
    /// Per-item mode: (net, layer, width) of the chord items of imported arcs (filled on
    /// first use from `world`).
    chord_sigs: std::cell::OnceCell<BTreeSet<(NetId, LayerId, Coord)>>,
    /// Enabled clearance rules by priority with their per object-kind tables
    /// (`RuleKind::ClearanceObjects`); empty when no table exists (then the model's resolver
    /// is used as before).
    tables: Vec<ClrRule<'b>>,
    /// Drill assumed for a via without a known hole (new router vias): the larger of the
    /// session's via hole and every board via's hole (the smallest ring, conservative).
    unknown_via_hole: Coord,
    tab_cache: RefCell<HashMap<TabKey, Coord>>,
}

/// One enabled clearance rule and the per object-kind gaps of its table.
struct ClrRule<'b> {
    rule: &'b tr_model::Rule,
    gap: Coord,
    /// `(kind a, kind b, gap)` with RefEDA kind names (unordered pairs).
    pairs: Vec<(&'b str, &'b str, Coord)>,
}

/// Cache key of the per-kind resolver: both descriptions, both table kinds, layer.
type TabKey = (DescKey, &'static str, DescKey, &'static str, u8);

/// One feature of an item for the per-kind resolver: description, RefEDA table kind, and how
/// far the feature lies inside the item's outline (a via's drill: its ring).
type Feature = (ObjDesc, &'static str, Coord);

/// Enabled clearance rules sorted by (priority, id), each with the pairs of the enabled
/// `ClearanceObjects` rules of the same name, priority and scopes. Empty when the board has
/// no such table.
fn clearance_tables(board: &Board) -> Vec<ClrRule<'_>> {
    let objs: Vec<&tr_model::Rule> = board
        .rules()
        .iter()
        .filter(|r| r.enabled && matches!(r.kind, RuleKind::ClearanceObjects { .. }))
        .collect();
    if objs.is_empty() {
        return Vec::new();
    }
    let mut v: Vec<ClrRule> = board
        .rules()
        .iter()
        .filter(|r| r.enabled)
        .filter_map(|r| match r.kind {
            RuleKind::Clearance { gap } => {
                let mut pairs = Vec::new();
                for o in &objs {
                    if o.name == r.name
                        && o.priority == r.priority
                        && o.scope1 == r.scope1
                        && o.scope2 == r.scope2
                    {
                        if let RuleKind::ClearanceObjects { pairs: p } = &o.kind {
                            pairs.extend(p.iter().map(|(a, b, g)| (a.as_str(), b.as_str(), *g)));
                        }
                    }
                }
                Some(ClrRule {
                    rule: r,
                    gap,
                    pairs,
                })
            }
            _ => None,
        })
        .collect();
    v.sort_by_key(|c| (c.rule.priority, c.rule.id));
    v
}

/// How [`BoardRules`] resolves the object kind of new or moved router tracks (copper without a
/// board object yet) when the board has object-dependent clearance rules (`IsArc`, `IsTrack`
/// queries): the transaction may export such a track as a straight track or as (part of) an
/// arc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NewTrackKinds {
    /// Every new track keeps the stricter of the `Track` and `Arc` rules (conservative,
    /// right for any session; the default).
    #[default]
    TrackOrArc,
    /// Every new track is a `Track` (sessions that export no arcs:
    /// [`RouteSettings::exports_arcs`] is `false`).
    Track,
    /// Per item, exactly what the export can make of it: tracks of `arc_nets` (the nets whose
    /// corners the session rounds – the routed net, both members of a pair) and, when
    /// `chord_copies`, moved copies of imported arc chords (same net, layer and chord width as
    /// an imported chord: [`crate::reround::reround_arcs`] may rebuild them into arcs) keep
    /// the stricter of `Track` and `Arc`; every other new track (straight victims of a shove,
    /// dragged straight segments) is a `Track`.
    PerItem {
        arc_nets: Vec<NetId>,
        chord_copies: bool,
    },
}

/// Hashable key of an `tr_model::ObjDesc` (the resolver cache; the model type is not `Hash`).
type DescKey = (
    Option<tr_model::NetId>,
    tr_model::ObjKind,
    bool,
    Option<tr_model::ComponentId>,
    Option<Coord>,
);

fn desc_key(d: &ObjDesc) -> DescKey {
    (d.net, d.kind, d.smd, d.component, d.clearance_override)
}

/// Does any enabled clearance rule depend on more than the nets and the layer?
fn has_object_rules(board: &Board) -> bool {
    use tr_model::rules::Scope;
    board.rules().iter().any(|r| {
        r.enabled
            && matches!(r.kind, RuleKind::Clearance { .. })
            && [&r.scope1, &r.scope2]
                .iter()
                .any(|s| matches!(s, Scope::Query(_) | Scope::Component(_)))
    })
}

impl<'b> BoardRules<'b> {
    pub fn new(board: &'b Board) -> Self {
        let max = board
            .rules()
            .iter()
            .filter_map(|r| match r.kind {
                RuleKind::Clearance { gap } => Some(gap),
                _ => None,
            })
            .fold(board.defaults().clearance, Coord::max);
        let edge_rule = board
            .rules()
            .iter()
            .filter(|r| r.enabled && matches!(r.kind, RuleKind::BoardOutlineClearance { .. }))
            .min_by_key(|r| r.priority);
        let edge = match edge_rule.map(|r| &r.kind) {
            Some(RuleKind::BoardOutlineClearance { gap }) => *gap,
            _ => board.defaults().clearance,
        };
        BoardRules {
            board,
            max: max.max(edge).max(edge_rule.map_or(0, largest_edge_gap)),
            edge,
            edge_rule: edge_rule.filter(|r| has_edge_matrix(r)),
            cache: RefCell::new(HashMap::new()),
            world: None,
            has_overrides: false,
            object_rules: false,
            items: RefCell::new(HashMap::new()),
            obj_cache: RefCell::new(HashMap::new()),
            new_tracks: NewTrackKinds::TrackOrArc,
            chord_sigs: std::cell::OnceCell::new(),
            tables: Vec::new(),
            unknown_via_hole: 0,
            tab_cache: RefCell::new(HashMap::new()),
        }
        .with_tables()
    }

    /// Load the per object-kind clearance tables (if any): their gaps raise `max`, and the
    /// resolver switches to the per-kind path.
    fn with_tables(mut self) -> Self {
        self.tables = clearance_tables(self.board);
        if self.tables.is_empty() {
            return self;
        }
        for t in &self.tables {
            for p in &t.pairs {
                self.max = self.max.max(p.2);
            }
        }
        self.unknown_via_hole = self.board.vias().iter().map(|v| v.hole).fold(0, Coord::max);
        self
    }

    /// Drill of the vias the session creates (raises the conservative drill assumed for new
    /// vias, see [`BoardRules::for_session`]). Only matters for per-kind "Hole" gaps.
    pub fn new_via_hole(mut self, hole: Coord) -> Self {
        self.unknown_via_hole = self.unknown_via_hole.max(hole);
        self
    }

    /// The board has per object-kind clearance tables (RefEDA `OBJECTCLEARANCES`).
    pub fn has_kind_tables(&self) -> bool {
        !self.tables.is_empty()
    }

    /// Whether new / moved router tracks may end up as arcs in the export. `false` when the
    /// session neither rounds corners nor re-rounds shoved / dragged arcs (see
    /// [`RouteSettings::exports_arcs`]): new tracks then resolve as `Track` only, exactly like
    /// the straight tracks the transaction exports. Default `true` (conservative: the stricter
    /// of the `Track` and `Arc` rules).
    pub fn new_tracks_may_be_arcs(mut self, yes: bool) -> Self {
        self.new_tracks = if yes {
            NewTrackKinds::TrackOrArc
        } else {
            NewTrackKinds::Track
        };
        self
    }

    /// Set how new / moved router tracks resolve their object kind (see [`NewTrackKinds`]).
    pub fn new_tracks(mut self, kinds: NewTrackKinds) -> Self {
        self.new_tracks = kinds;
        self
    }

    /// Rules for one interactive routing session on `world` (the editor's per-frame
    /// constructor): [`BoardRules::with_overrides`] with exact per-item kinds for new tracks –
    /// `Track` only when the session exports no arcs, otherwise
    /// [`NewTrackKinds::PerItem`] with the routed `nets` as arc nets when the session rounds
    /// corners and imported chord copies when it re-rounds shoved arcs.
    pub fn for_session(
        board: &'b Board,
        world: &'b World,
        settings: &RouteSettings,
        nets: &[NetId],
    ) -> Self {
        let kinds = if !settings.exports_arcs() {
            NewTrackKinds::Track
        } else {
            NewTrackKinds::PerItem {
                arc_nets: if settings.arc_radius > 0 {
                    nets.to_vec()
                } else {
                    Vec::new()
                },
                chord_copies: settings.reround_arcs,
            }
        };
        BoardRules::with_overrides(board, world)
            .new_tracks(kinds)
            .new_via_hole(settings.via_hole)
    }

    /// Rules for one diff-pair session ([`crate::diffpair::PairRouter`] /
    /// [`crate::diffpair::PairTuneSession`]) on `world` – the pair analogue of
    /// [`BoardRules::for_session`]: exact per-item kinds for new tracks (`Track` only when the
    /// session exports no arcs; both member nets as arc nets when it rounds corners) and the
    /// drill of the via pairs it may place (`settings.via_hole`), so per-kind "Hole" gaps of new
    /// vias resolve with the drill the editor exports them with
    /// ([`PairSessionSettings::to_model_edit`]).
    pub fn for_pair_session(
        board: &'b Board,
        world: &'b World,
        settings: &PairSessionSettings,
        style: &crate::diffpair::PairStyle,
    ) -> Self {
        let kinds = if !settings.exports_arcs() {
            NewTrackKinds::Track
        } else {
            NewTrackKinds::PerItem {
                arc_nets: if settings.arc_radius > 0 {
                    vec![style.net_p, style.net_n]
                } else {
                    Vec::new()
                },
                chord_copies: settings.reround_arcs,
            }
        };
        BoardRules::with_overrides(board, world)
            .new_tracks(kinds)
            .new_via_hole(settings.via_hole)
    }

    /// May the new / moved track `it` (no board object) be exported as (part of) an arc?
    fn may_be_arc(&self, it: &Item) -> bool {
        match &self.new_tracks {
            NewTrackKinds::TrackOrArc => true,
            NewTrackKinds::Track => false,
            NewTrackKinds::PerItem {
                arc_nets,
                chord_copies,
            } => {
                if arc_nets.contains(&it.net) {
                    return true;
                }
                let Shape::Track { width, layer, .. } = it.shape else {
                    return false;
                };
                *chord_copies && self.chord_sigs().contains(&(it.net, layer, width))
            }
        }
    }

    fn chord_sigs(&self) -> &BTreeSet<(NetId, LayerId, Coord)> {
        self.chord_sigs.get_or_init(|| {
            let Some(w) = self.world else {
                return BTreeSet::new();
            };
            w.iter()
                // movable arc chords only (keep-out primitives are locked, run 68)
                .filter(|it| !it.locked && w.origin(it.id).is_some_and(|o| o.0 != it.id))
                .filter_map(|it| match it.shape {
                    Shape::Track { width, layer, .. } => Some((it.net, layer, width)),
                    _ => None,
                })
                .collect()
        })
    }

    /// Rules plus the per-object context of the items imported into `world`: per-pad
    /// clearance overrides (MODEL_REQUESTS #13 workaround: the override of either item raises
    /// the clearance) and, when the board has object-dependent clearance rules (`IsPad`,
    /// `IsVia`, … queries, component scopes), the object kind / component of every item, so
    /// the router resolves them like `Board::clearance_between` (#15 workaround; new router
    /// copper counts as `Via`, or as the stricter of `Track` and `Arc`: its chords may be
    /// exported as arcs).
    ///
    /// Construction is O(pads): the per-item context is looked up on first use (the editor
    /// builds one per frame, MODEL_REQUESTS / R3 integration), so `world` is borrowed.
    pub fn with_overrides(board: &'b Board, world: &'b World) -> Self {
        let mut r = BoardRules::new(board);
        r.object_rules = has_object_rules(board);
        r.world = Some(world);
        let n = board.copper_count();
        for p in board.pads() {
            let Some(c) = p.clearance else { continue };
            // the pads `import` puts into the world (copper on some layer, or a bare hole)
            if p.hole.is_some() || (0..n).any(|l| p.shape_on(l, n).is_some()) {
                r.has_overrides = true;
                r.max = r.max.max(c);
            }
        }
        r
    }

    /// Number of items with a clearance override.
    pub fn override_count(&self) -> usize {
        self.world.map_or(0, |w| {
            w.iter().filter(|it| self.item_ctx(it.id).1 > 0).count()
        })
    }

    /// The features of an item for the per-kind resolver (see [`Feature`]): imported items by
    /// their board object (a pad drill is a "Hole", a pad "SMDPad" / "THPad", polygon-fill
    /// primitives "Poly"); every via also has its drill, `ring` inside its outline; new tracks
    /// that may be exported as arcs resolve as both "Track" and "Arc".
    fn features(&self, it: &Item) -> [Option<Feature>; 2] {
        let via_drill = |d: ObjDesc, hole: Coord| -> [Option<Feature>; 2] {
            let Shape::Via { diameter, .. } = it.shape else {
                return [Some((d, "Via", 0)), None];
            };
            let ring = ((diameter - hole) / 2).max(0);
            [Some((d, "Via", 0)), Some((d, "Hole", ring))]
        };
        let origin = self.world.and_then(|w| w.origin(it.id));
        if let Some(o) = origin {
            let d = self
                .item_ctx(it.id)
                .0
                .unwrap_or_else(|| ObjDesc::of(self.board, o));
            let w = self.world.expect("origin implies world");
            let poly = |f: tr_model::PrimFlags| f.polygon_fill;
            let kind = match d.kind {
                ObjKind::Pad if w.is_drill(it.id) => "Hole",
                ObjKind::Pad if d.smd => "SMDPad",
                ObjKind::Pad => "THPad",
                ObjKind::Via => {
                    let hole = w.via_hole(it.id).unwrap_or(self.unknown_via_hole);
                    return via_drill(d, hole);
                }
                ObjKind::Track => match self.board.track(TrackId(o.0)) {
                    Some(t) if poly(t.flags) => "Poly",
                    _ => "Track",
                },
                ObjKind::Arc => match self.board.arc(tr_model::ArcId(o.0)) {
                    Some(a) if poly(a.flags) => "Poly",
                    _ => "Arc",
                },
                ObjKind::Fill => "Fill",
                ObjKind::Region => match self.board.region(tr_model::RegionId(o.0)) {
                    Some(r) if poly(r.flags) => "Poly",
                    _ => "Region",
                },
                ObjKind::Polygon => "Poly",
                ObjKind::Text => "Text",
                _ => "",
            };
            return [Some((d, kind, 0)), None];
        }
        let d = |kind| ObjDesc::new(kind, model_net(it.net));
        match it.shape {
            Shape::Via { .. } => {
                let hole = self
                    .world
                    .and_then(|w| w.via_hole(it.id))
                    .unwrap_or(self.unknown_via_hole);
                via_drill(d(ObjKind::Via), hole)
            }
            _ if self.may_be_arc(it) => [
                Some((d(ObjKind::Track), "Track", 0)),
                Some((d(ObjKind::Arc), "Arc", 0)),
            ],
            _ => [Some((d(ObjKind::Track), "Track", 0)), None],
        }
    }

    /// What `it` keeps from the board edge: the larger of its kind's distances from the outline and from a cut-out –
    /// the walls of the router do not tell which of the two they are.
    fn edge_gap(&self, rule: &tr_model::Rule, it: &Item) -> Coord {
        let kinds = self.features(it).into_iter().flatten();
        let gaps = kinds.map(|(_, kind, _)| match kind {
            // the hole of a pad or via has no value of its own
            "Hole" => 0,
            kind => edge_gaps(rule, Some(kind)).max(),
        });
        gaps.max().unwrap_or(0)
    }

    /// Gap between two features (cached): the first enabled clearance rule by priority whose
    /// scopes match the pair (the tr-model resolver: kind / component queries evaluated, rules
    /// it cannot evaluate skipped), its table's gap for the two kinds when it has one, raised
    /// to either side's clearance override.
    fn kind_gap(
        &self,
        a: &ObjDesc,
        ka: &'static str,
        b: &ObjDesc,
        kb: &'static str,
        l: u8,
    ) -> Coord {
        let key = (desc_key(a), ka, desc_key(b), kb, l);
        if let Some(v) = self.tab_cache.borrow().get(&key) {
            return *v;
        }
        let v = match self.winning_rule(a, b, l) {
            None => self.board.defaults().clearance,
            Some(r) => r
                .pairs
                .iter()
                .find(|p| (p.0 == ka && p.1 == kb) || (p.0 == kb && p.1 == ka))
                .map_or(r.gap, |p| p.2),
        };
        let v = v
            .max(a.clearance_override.unwrap_or(0))
            .max(b.clearance_override.unwrap_or(0));
        self.tab_cache.borrow_mut().insert(key, v);
        v
    }

    /// The clearance rule `Board::clearance_for` resolves for the pair (same matching).
    fn winning_rule(&self, a: &ObjDesc, b: &ObjDesc, l: u8) -> Option<&ClrRule<'b>> {
        use tr_model::rules::{scope_matches_kind, ObjCtx};
        let comp = |c: Option<tr_model::ComponentId>| {
            c.and_then(|c| self.board.component(c))
                .map(|c| c.designator.as_str())
        };
        let names = |n: Option<tr_model::NetId>| match n {
            Some(n) => net_ctx(self.board, n),
            None => (self.board.net_name(None), Vec::new(), None),
        };
        let (an, ac, ad) = names(a.net);
        let (bn, bc, bd) = names(b.net);
        let layer = Some(Layer::Copper(l));
        let ca = ObjCtx {
            net: an,
            classes: &ac,
            layer,
            component: comp(a.component),
            diff_pair: ad,
        };
        let cb = ObjCtx {
            net: bn,
            classes: &bc,
            layer,
            component: comp(b.component),
            diff_pair: bd,
        };
        let (qa, qb) = (a.query_kind(), b.query_kind());
        for t in &self.tables {
            let r = t.rule;
            let ab = scope_matches_kind(&r.scope1, &ca, Some(qa))
                .zip(scope_matches_kind(&r.scope2, &cb, Some(qb)))
                .map(|(x, y)| x && y);
            let ba = scope_matches_kind(&r.scope1, &cb, Some(qb))
                .zip(scope_matches_kind(&r.scope2, &ca, Some(qa)))
                .map(|(x, y)| x && y);
            match (ab, ba) {
                (Some(true), _) | (_, Some(true)) => return Some(t),
                (Some(false), Some(false)) => {}
                _ => {}
            }
        }
        None
    }

    /// Object description and clearance override of an item (cached).
    fn item_ctx(&self, id: ItemId) -> (Option<ObjDesc>, Coord) {
        if let Some(c) = self.items.borrow().get(&id) {
            return *c;
        }
        let ctx = match self.world.and_then(|w| w.origin(id)) {
            None => (None, 0),
            Some(o) => {
                let desc = (self.object_rules || !self.tables.is_empty()).then(|| {
                    let mut d = ObjDesc::of(self.board, o);
                    // run 68: a keep-out primitive has no net (tr-geom `keepout_gap_for`)
                    if is_keepout_obj(self.board, o) {
                        d.net = None;
                    }
                    d
                });
                let ovr = if self.board.kind_of(o) == Some(tr_model::ObjKind::Pad) {
                    self.board
                        .pad(tr_model::PadId(o.0))
                        .and_then(|p| p.clearance)
                        .unwrap_or(0)
                } else {
                    0
                };
                (desc, ovr)
            }
        };
        self.items.borrow_mut().insert(id, ctx);
        ctx
    }
}

fn common_layer(a: &Item, b: &Item) -> LayerId {
    match (&a.shape, &b.shape) {
        (Shape::Track { layer, .. } | Shape::Poly { layer, .. }, _)
        | (_, Shape::Track { layer, .. } | Shape::Poly { layer, .. }) => *layer,
        (
            Shape::Via {
                layers: (a0, _), ..
            },
            Shape::Via {
                layers: (b0, _), ..
            },
        ) => (*a0).max(*b0),
    }
}

impl ClearanceProvider for BoardRules<'_> {
    fn clearance(&self, a: &Item, b: &Item) -> Coord {
        if a.net == b.net && a.net != NO_NET {
            return 0;
        }
        if is_wall_net(a.net) || is_wall_net(b.net) {
            return match self.edge_rule {
                Some(rule) if a.net == FIXED_NET => self.edge_gap(rule, b),
                Some(rule) if b.net == FIXED_NET => self.edge_gap(rule, a),
                _ => self.edge,
            };
        }
        let l = common_layer(a, b);
        if !self.tables.is_empty() {
            let mut c: Coord = 0;
            for (da, ka, ia) in self.features(a).into_iter().flatten() {
                for (db, kb, ib) in self.features(b).into_iter().flatten() {
                    c = c.max(self.kind_gap(&da, ka, &db, kb, l) - ia - ib);
                }
            }
            let o = |it: &Item| self.item_ctx(it.id).1;
            return c.max(o(a)).max(o(b));
        }
        if self.object_rules {
            // new or moved copper has no description: a via is a `Via`; a track that may end
            // up as (part of) an arc in the export (rounded corners, re-rounded shoved arcs)
            // keeps the stricter of the `Track` and `Arc` rules (see `NewTrackKinds`)
            let descs = |it: &Item| -> [Option<ObjDesc>; 2] {
                if let (Some(d), _) = self.item_ctx(it.id) {
                    return [Some(d), None];
                }
                let d = |kind| ObjDesc::new(kind, model_net(it.net));
                match it.shape {
                    Shape::Via { .. } => [Some(d(ObjKind::Via)), None],
                    _ if self.may_be_arc(it) => [Some(d(ObjKind::Track)), Some(d(ObjKind::Arc))],
                    _ => [Some(d(ObjKind::Track)), None],
                }
            };
            let mut c = 0;
            for da in descs(a).into_iter().flatten() {
                for db in descs(b).into_iter().flatten() {
                    let key = (desc_key(&da), desc_key(&db), l);
                    let cached = self.obj_cache.borrow().get(&key).copied();
                    let v = cached.unwrap_or_else(|| {
                        let v = self.board.clearance_for(&da, &db, Layer::Copper(l));
                        self.obj_cache.borrow_mut().insert(key, v);
                        v
                    });
                    c = c.max(v);
                }
            }
            let o = |it: &Item| self.item_ctx(it.id).1;
            return c.max(o(a)).max(o(b));
        }
        let key = (a.net.0, b.net.0, l);
        let cached = self.cache.borrow().get(&key).copied();
        let c = cached.unwrap_or_else(|| {
            let c = self
                .board
                .clearance(model_net(a.net), model_net(b.net), Layer::Copper(l));
            self.cache.borrow_mut().insert(key, c);
            c
        });
        if !self.has_overrides {
            return c;
        }
        let o = |it: &Item| self.item_ctx(it.id).1;
        c.max(o(a)).max(o(b))
    }
    fn max_clearance(&self) -> Coord {
        self.max
    }
}

impl RouteSettings {
    /// The session can export arcs: arc corners (`arc_radius > 0`) or re-rounded shoved arcs.
    /// When `false`, a [`BoardRules`] for it may use `new_tracks_may_be_arcs(false)`.
    pub fn exports_arcs(&self) -> bool {
        self.arc_radius > 0 || self.reround_arcs
    }

    /// Width (preferred), via diameter / hole (preferred) and a through-via span from the rules
    /// for `net` on copper layer `layer`.
    pub fn from_rules(
        board: &Board,
        net: Option<NetId>,
        layer: LayerId,
        mode: RouteMode,
    ) -> RouteSettings {
        let width = board.width_rule(net, Layer::Copper(layer)).preferred;
        let (d, h) = board.via_style(net);
        RouteSettings {
            mode,
            width,
            via_diameter: d.preferred,
            via_hole: h.preferred,
            via_layers: (0, board.copper_count().saturating_sub(1)),
            ..RouteSettings::default()
        }
    }
}

/// What a diff-pair session exports, in one place (run 36): the editor builds this first,
/// then the rules with [`BoardRules::for_pair_session`], configures the router with
/// [`crate::diffpair::PairRouter::apply`], places via pairs with [`Self::via`] and maps the
/// commit with [`Self::to_model_edit`] – rules, placed vias and exported drills cannot drift
/// apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairSessionSettings {
    /// Arc corners on the coupled part (0 = none), [`crate::diffpair::PairRouter::arc_radius`].
    pub arc_radius: Coord,
    /// Shoved imported arcs get arcs again, [`crate::diffpair::PairRouter::reround_arcs`].
    pub reround_arcs: bool,
    /// Via pair copper: diameter and layer span.
    pub via_diameter: Coord,
    pub via_layers: (LayerId, LayerId),
    /// Drill of the via pairs (exported with this hole).
    pub via_hole: Coord,
}

impl Default for PairSessionSettings {
    fn default() -> Self {
        PairSessionSettings {
            arc_radius: 0,
            reround_arcs: true,
            via_diameter: tr_model::mm(0.6),
            via_layers: (0, 1),
            via_hole: tr_model::mm(0.3),
        }
    }
}

impl PairSessionSettings {
    /// The session can export arcs (arc corners or re-rounded shoved arcs).
    pub fn exports_arcs(&self) -> bool {
        self.arc_radius > 0 || self.reround_arcs
    }

    /// Via diameter / hole (preferred) of the positive member's via style and a through-via
    /// span. Pair sessions use one via style for both members (the positive net's).
    pub fn from_rules(board: &Board, net_p: Option<NetId>) -> PairSessionSettings {
        let (d, h) = board.via_style(net_p);
        PairSessionSettings {
            via_diameter: d.preferred,
            via_hole: h.preferred,
            via_layers: (0, board.copper_count().saturating_sub(1) as LayerId),
            ..PairSessionSettings::default()
        }
    }

    /// The via pair the session places on a layer change.
    pub fn via(&self) -> crate::diffpair::PairVia {
        crate::diffpair::PairVia {
            diameter: self.via_diameter,
            layers: self.via_layers,
        }
    }

    /// [`to_model_edit`] with the session's via drill.
    pub fn to_model_edit(&self, tx: &Transaction, world: &World) -> ModelEdit {
        to_model_edit(tx, world, self.via_hole)
    }
}

/// New copper produced by the router, in tr-model terms.
#[derive(Clone, Debug, PartialEq)]
pub enum NewCopper {
    Track {
        layer: u8,
        start: Pt,
        end: Pt,
        width: Coord,
        net: Option<NetId>,
    },
    Via {
        position: Pt,
        diameter: Coord,
        hole: Coord,
        from: u8,
        to: u8,
        net: Option<NetId>,
        /// The board via this one replaces (a shoved / dragged via; run 67). [`apply`] gives the
        /// new via that via's pad stack (per-layer diameters, when the router kept its size and
        /// span), solder-mask expansion, tenting and flags – a move must not reset what the
        /// user set on the via.
        replaces: Option<ViaId>,
    },
    /// tr-model arc: CCW from `start_angle` to `end_angle` (degrees).
    Arc {
        layer: u8,
        center: Pt,
        radius: Coord,
        start_angle: f64,
        end_angle: f64,
        width: Coord,
        net: Option<NetId>,
    },
}

/// A router transaction mapped onto tr-model objects: remove these board objects, add this
/// copper. Stand-in for the tr-edit transaction type (MODEL_REQUESTS #6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelEdit {
    pub removed: Vec<ObjectId>,
    pub added: Vec<NewCopper>,
}

/// Map a router transaction to tr-model objects. `world` is the world the router ran on
/// (resolves removed item ids to their board objects); `via_hole` is the hole of new vias.
/// A via that replaces a removed board via of the same net (shoved / dragged via) keeps that
/// via's hole (nearest removed via of the net, each used once).
pub fn to_model_edit(tx: &Transaction, world: &World, via_hole: Coord) -> ModelEdit {
    let mut removed: Vec<ObjectId> = tx
        .removed
        .iter()
        .filter_map(|id| world.origin(*id))
        .collect();
    removed.sort_unstable();
    removed.dedup();
    // (item, position, net, hole, board via, layer span)
    #[allow(clippy::type_complexity)]
    let mut old_vias: Vec<(ItemId, Pt, NetId, Coord, Option<ViaId>, (LayerId, LayerId))> = tx
        .removed
        .iter()
        .filter_map(|id| {
            let it = world.get(*id)?;
            let via_id = match world.origin(*id) {
                Some(o) if o.0 == *id => Some(ViaId(o.0)),
                _ => None,
            };
            match it.shape {
                Shape::Via { p, layers, .. } => {
                    Some((*id, p, it.net, world.via_hole(*id)?, via_id, layers))
                }
                _ => None,
            }
        })
        .collect();
    // moved chords of imported arcs (item id ≠ origin id): their copies go back to the arc's
    // own width (the chords were widened by 2 × chord tolerance on import)
    let chord_sig: Vec<(NetId, LayerId, Coord)> = tx
        .removed
        .iter()
        .filter_map(|id| {
            let it = world.get(*id)?;
            let o = world.origin(*id)?;
            match it.shape {
                Shape::Track { width, layer, .. } if o.0 != *id => Some((it.net, layer, width)),
                _ => None,
            }
        })
        .collect();
    let narrow = 2 * arc_tolerance();
    let model_width = |net: NetId, layer: LayerId, width: Coord| {
        if chord_sig.contains(&(net, layer, width)) {
            width - narrow
        } else {
            width
        }
    };
    // chords of arc corners are replaced by the arcs themselves
    let chords = arc_chords(tx);
    let mut added: Vec<NewCopper> = tx
        .arcs
        .iter()
        .map(|na| {
            let (s0, e0) = na.arc.model_angles();
            NewCopper::Arc {
                layer: na.layer,
                center: na.arc.center,
                radius: na.arc.radius,
                start_angle: s0,
                end_angle: e0,
                // re-rounded shoved arcs carry the widened chord width
                width: model_width(na.net, na.layer, na.width),
                net: model_net(na.net),
            }
        })
        .collect();
    let rest: Vec<NewCopper> = tx
        .added
        .iter()
        .chain(tx.modified.iter())
        .enumerate()
        .filter(|(k, _)| !chords[*k])
        .map(|(_, it)| it)
        // fixed polygons (pads, fills) are imported, never created by the router
        .filter_map(|it| match it.shape {
            Shape::Poly { .. } => None,
            Shape::Track { a, b, width, layer } => Some(NewCopper::Track {
                layer,
                start: a,
                end: b,
                width: model_width(it.net, layer, width),
                net: model_net(it.net),
            }),
            Shape::Via {
                p,
                diameter,
                layers,
            } => {
                let k = old_vias
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o.2 == it.net)
                    // run 67: a via of the same span first (blind / buried vias of one net)
                    .min_by_key(|(_, o)| (o.5 != layers, tr_model::units::dist2(o.1, p), o.0))
                    .map(|(k, _)| k);
                let (hole, replaces) = match k {
                    Some(k) => {
                        let o = old_vias.remove(k);
                        (o.3, o.4)
                    }
                    None => (via_hole, None),
                };
                Some(NewCopper::Via {
                    position: p,
                    diameter,
                    hole,
                    from: layers.0,
                    to: layers.1,
                    net: model_net(it.net),
                    replaces,
                })
            }
        })
        .collect();
    added.extend(rest);
    ModelEdit { removed, added }
}

/// Which items of `tx.added` ++ `tx.modified` are chords of one of `tx.arcs` (the export
/// replaces them by the arc). A candidate is a track of the arc's net / layer / width with
/// both ends on the circle (within the chord tolerance) and inside the arc's span; the
/// chords are the candidates on a chain from the arc's start to its end (fewest pieces).
/// Run 89: a candidate off that chain is copper of its own – a 1.08 nm radial stub at an arc
/// start, a 1-unit step between two arcs whose centres differ by the rounding – and the old
/// test (every candidate is a chord) dropped it (pair-tune oracle seed 8133). Without a
/// chain (an arc whose chords are not all in the transaction) all candidates count, as
/// before.
fn arc_chords(tx: &Transaction) -> Vec<bool> {
    let items: Vec<&Item> = tx.added.iter().chain(tx.modified.iter()).collect();
    let mut chord = vec![false; items.len()];
    let tol = arc_tolerance() as f64 + 4.0;
    for na in &tx.arcs {
        let on_circle = |p: Pt| {
            let d = ((p.x - na.arc.center.x) as f64).hypot((p.y - na.arc.center.y) as f64);
            (d - na.arc.radius as f64).abs() <= tol && within_arc(&na.arc, p)
        };
        let cands: Vec<(usize, Pt, Pt)> = items
            .iter()
            .enumerate()
            .filter_map(|(k, it)| match it.shape {
                Shape::Track { a, b, width, layer }
                    if layer == na.layer
                        && width == na.width
                        && it.net == na.net
                        && on_circle(a)
                        && on_circle(b) =>
                {
                    Some((k, a, b))
                }
                _ => None,
            })
            .collect();
        // breadth-first from the start: (point, candidate that reached it)
        let mut reached: Vec<(Pt, Option<usize>)> = vec![(na.arc.start, None)];
        let mut head = 0;
        let mut found = na.arc.start == na.arc.end;
        while head < reached.len() && !found {
            let (p, _) = reached[head];
            for (ci, &(_, a, b)) in cands.iter().enumerate() {
                let q = if a == p {
                    b
                } else if b == p {
                    a
                } else {
                    continue;
                };
                if reached.iter().any(|r| r.0 == q) {
                    continue;
                }
                reached.push((q, Some(ci)));
                if q == na.arc.end {
                    found = true;
                    break;
                }
            }
            head += 1;
        }
        if found {
            let mut p = na.arc.end;
            while let Some(&(_, Some(ci))) = reached.iter().find(|r| r.0 == p) {
                let (k, a, b) = cands[ci];
                chord[k] = true;
                p = if a == p { b } else { a };
            }
        } else {
            for &(k, _, _) in &cands {
                chord[k] = true;
            }
        }
    }
    chord
}

/// `p` lies within the angular span of the arc (inclusive, small slack).
fn within_arc(a: &crate::line::ArcCorner, p: Pt) -> bool {
    let (s0, e0) = a.model_angles();
    let ang = tr_model::units::norm_deg(
        ((p.y - a.center.y) as f64)
            .atan2((p.x - a.center.x) as f64)
            .to_degrees(),
    );
    let span = tr_model::units::norm_deg(e0 - s0);
    let off = tr_model::units::norm_deg(ang - s0 + 1e-3);
    off <= span + 2e-3
}

/// Apply an edit to a board builder (tests and the editor stand-in until tr-edit exists).
/// Returns the ids of the new objects in `edit.added` order.
pub fn apply(edit: &ModelEdit, b: &mut BoardBuilder) -> Vec<ObjectId> {
    // run 67: the replaced vias as they were (their attributes go to the new vias)
    let old: Vec<(ViaId, tr_model::Via)> = edit
        .added
        .iter()
        .filter_map(|c| match c {
            NewCopper::Via {
                replaces: Some(v), ..
            } => Some((*v, b.board().via(*v)?.clone())),
            _ => None,
        })
        .collect();
    for id in &edit.removed {
        b.remove(*id);
    }
    edit.added
        .iter()
        .map(|c| match *c {
            NewCopper::Track {
                layer,
                start,
                end,
                width,
                net,
            } => {
                let id: TrackId = b.add_track(Layer::Copper(layer), start, end, width, net);
                id.into()
            }
            NewCopper::Via {
                position,
                diameter,
                hole,
                from,
                to,
                net,
                replaces,
            } => {
                let id: ViaId = b.add_via_span(position, diameter, hole, from, to, net);
                let was = replaces
                    .and_then(|r| old.iter().find(|o| o.0 == r))
                    .map(|o| &o.1);
                if let (Some(o), Some(v)) = (was, b.via_mut(id)) {
                    let max = o.per_layer.values().copied().fold(o.diameter, Coord::max);
                    let span = |a: u8, b: u8| (a.min(b), a.max(b));
                    if max == diameter && span(o.from, o.to) == span(from, to) {
                        v.diameter = o.diameter;
                        v.per_layer = o.per_layer.clone();
                    }
                    v.solder_mask = o.solder_mask;
                    v.tented_top = o.tented_top;
                    v.tented_bottom = o.tented_bottom;
                    v.flags = o.flags;
                }
                id.into()
            }
            NewCopper::Arc {
                layer,
                center,
                radius,
                start_angle,
                end_angle,
                width,
                net,
            } => {
                let id: tr_model::ArcId = b.add_arc(
                    Layer::Copper(layer),
                    center,
                    radius,
                    start_angle,
                    end_angle,
                    width,
                    net,
                );
                id.into()
            }
        })
        .collect()
}

/// Q-178: new copper never lies on top of an existing track of its own net. A new straight track of
/// `edit.added[..lead]` (the route's own copper) that runs along a board track of the same net and copper
/// layer – both its ends inside the board track's copper band (centre line distance at most half the board
/// track's width; a route clicked on the snap grid next to the track's centre line counts) – loses the stretch
/// the board track already covers: the remaining pieces (0, 1 or 2, cut at the board track's ends – exactly at
/// them when they lie on the new track's line) take its place, in order. When the new track is WIDER than the
/// board track and `can_remove` allows it, the board track is cut instead (removed; its pieces outside the new
/// track are appended to `edit.added`) so the wider copper stays whole. Board tracks already in `edit.removed`
/// (loop removal, shove) are not considered.
///
/// Returns, for every item now in `edit.added[..n]` (the new lead), the index of the lead item it came
/// from (items after the old lead keep their order behind it), and every stretch left out with the board
/// track that covers it – the route needs that stretch back when a later edit removes that board track.
pub fn trim_stacked(
    edit: &mut ModelEdit,
    board: &Board,
    lead: usize,
    can_remove: &dyn Fn(ObjectId) -> bool,
) -> Trimmed {
    let lead = lead.min(edit.added.len());
    let exact = um(1.0) as f64;
    let min_len = um(1.0) as f64;
    let removed: BTreeSet<ObjectId> = edit.removed.iter().copied().collect();
    // board tracks with a net on a copper layer: (id, layer, a, b, width, net)
    let old: Vec<(ObjectId, u8, Pt, Pt, Coord, tr_model::NetId)> = board
        .tracks()
        .iter()
        .filter_map(|t| {
            let Layer::Copper(l) = t.layer else {
                return None;
            };
            let id = ObjectId::from(t.id);
            let n = t.net?;
            (!removed.contains(&id) && t.start != t.end)
                .then_some((id, l, t.start, t.end, t.width, n))
        })
        .collect();
    // where `p` lies along the line a→b (in units of the length of a→b) and how far off it
    let along = |a: Pt, b: Pt, p: Pt| -> (f64, f64) {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let l2 = dx * dx + dy * dy;
        let (px, py) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
        (
            (px * dx + py * dy) / l2,
            (px * dy - py * dx).abs() / l2.sqrt(),
        )
    };
    let len = |p: Pt, q: Pt| ((q.x - p.x) as f64).hypot((q.y - p.y) as f64);
    let lerp = |a: Pt, b: Pt, t: f64| {
        Pt::new(
            a.x + ((b.x - a.x) as f64 * t).round() as Coord,
            a.y + ((b.y - a.y) as f64 * t).round() as Coord,
        )
    };
    let mut out: Vec<NewCopper> = Vec::new();
    let mut from: Vec<usize> = Vec::new();
    let mut tail: Vec<NewCopper> = Vec::new();
    let mut cut_old: Vec<ObjectId> = Vec::new();
    let mut covered: Vec<(ObjectId, NewCopper)> = Vec::new();
    for (i, c) in edit.added[..lead].iter().enumerate() {
        let NewCopper::Track {
            layer,
            start,
            end,
            width,
            net: Some(net),
        } = *c
        else {
            out.push(c.clone());
            from.push(i);
            continue;
        };
        // the pieces of this new track still to place
        let mut pieces: Vec<(Pt, Pt)> = vec![(start, end)];
        for &(oid, ol, oa, ob, ow, on) in &old {
            if ol != layer || on != net || cut_old.contains(&oid) {
                continue;
            }
            let band = ow as f64 / 2.0;
            let mut next: Vec<(Pt, Pt)> = Vec::new();
            let mut cut_this = false;
            for &(a, b) in &pieces {
                if len(a, b) <= min_len {
                    next.push((a, b));
                    continue;
                }
                let (_, da) = along(oa, ob, a);
                let (_, db) = along(oa, ob, b);
                if da > band || db > band {
                    next.push((a, b));
                    continue;
                }
                // the board track's ends along this piece (0 = a, 1 = b)
                let (sa, ea) = along(a, b, oa);
                let (sb, eb) = along(a, b, ob);
                let (lo, hi) = (sa.min(sb), sa.max(sb));
                if (hi.min(1.0) - lo.max(0.0)) * len(a, b) <= min_len {
                    next.push((a, b));
                    continue;
                }
                if width > ow && can_remove(oid) {
                    // the wider new copper stays; the board track is cut to what lies outside it
                    cut_this = true;
                    next.push((a, b));
                    continue;
                }
                // a cut at a board track end: that end itself when it lies on this piece's line
                let cut = |t: f64| -> Pt {
                    let (o, e) = if (t - sa).abs() <= (t - sb).abs() {
                        (oa, ea)
                    } else {
                        (ob, eb)
                    };
                    if e <= exact {
                        o
                    } else {
                        lerp(a, b, t)
                    }
                };
                let (p0, p1) = (
                    if lo > 0.0 { cut(lo) } else { a },
                    if hi < 1.0 { cut(hi) } else { b },
                );
                if lo > 0.0 && len(a, p0) > min_len {
                    next.push((a, p0));
                }
                if hi < 1.0 && len(p1, b) > min_len {
                    next.push((p1, b));
                }
                covered.push((
                    oid,
                    NewCopper::Track {
                        layer,
                        start: p0,
                        end: p1,
                        width,
                        net: Some(net),
                    },
                ));
            }
            if cut_this {
                cut_old.push(oid);
                // pieces of the board track outside the new track's span
                let (ta, _) = along(oa, ob, start);
                let (tb, _) = along(oa, ob, end);
                let (lo, hi) = (ta.min(tb), ta.max(tb));
                let (plo, phi) = (lerp(oa, ob, lo), lerp(oa, ob, hi));
                let (plo, phi) = {
                    // the new track's own ends when they lie on the board track's line
                    let on_line = |p: Pt| along(oa, ob, p).1 <= exact;
                    let (s0, s1) = if ta <= tb { (start, end) } else { (end, start) };
                    (
                        if on_line(s0) { s0 } else { plo },
                        if on_line(s1) { s1 } else { phi },
                    )
                };
                if lo > 0.0 && len(oa, plo) > min_len {
                    tail.push(NewCopper::Track {
                        layer: ol,
                        start: oa,
                        end: plo,
                        width: ow,
                        net: Some(on),
                    });
                }
                if hi < 1.0 && len(phi, ob) > min_len {
                    tail.push(NewCopper::Track {
                        layer: ol,
                        start: phi,
                        end: ob,
                        width: ow,
                        net: Some(on),
                    });
                }
            }
            pieces = next;
            if pieces.is_empty() {
                break;
            }
        }
        for (a, b) in pieces {
            out.push(NewCopper::Track {
                layer,
                start: a,
                end: b,
                width,
                net: Some(net),
            });
            from.push(i);
        }
    }
    let rest: Vec<NewCopper> = edit.added.drain(lead..).collect();
    out.extend(rest);
    out.extend(tail);
    edit.added = out;
    edit.removed.extend(cut_old);
    Trimmed { from, covered }
}

/// What [`trim_stacked`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trimmed {
    /// For every item of the new lead of `edit.added`: the index of the lead item it came from.
    pub from: Vec<usize>,
    /// Stretches left out, each with the board track that covers it.
    pub covered: Vec<(ObjectId, NewCopper)>,
}

/// Item id of a board track / via in a world built by [`import`].
pub fn item_of(id: impl Into<ObjectId>) -> ItemId {
    id.into().0
}

/// The diff-pair context [`crate::drag::pick_target`] needs, from the board's diff pairs and
/// rules (run 84): a net of a pair gets its partner net, pair drags reach two pitches
/// ([`crate::diffpair::PairStyle::from_rules`] on `layer`) between the members and two
/// (via diameter + pitch) between the vias of a via pair.
pub fn pick_pair_of(
    board: &Board,
    layer: LayerId,
) -> impl Fn(NetId) -> Option<crate::drag::PickPair> + '_ {
    move |net: NetId| {
        let pair = board.diff_pair_of(net)?;
        let partner = if pair.positive == net {
            pair.negative
        } else {
            pair.positive
        };
        let pitch = crate::diffpair::PairStyle::from_rules(board, pair, layer).pitch();
        let (d, _) = board.via_style(Some(pair.positive));
        Some(crate::drag::PickPair {
            partner,
            max_pitch: 2 * pitch,
            max_via_dist: 2 * (d.preferred + pitch),
        })
    }
}
