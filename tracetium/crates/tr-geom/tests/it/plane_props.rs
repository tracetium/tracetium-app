//! Property tests of negative plane layers ([`tr_geom::plane`]) on random
//! small boards: non-rectangular outlines with cut-outs and random pull-back,
//! two plane layers of different nets, vias (through and blind) and
//! through-hole pads with round / square / slotted holes and every land shape
//! on random nets, tracks / arcs / fills / regions drawn on the plane layers
//! (voids, crossing each other and the outline), anti-pads that overlap or
//! touch, and random plane rules (direct / relief / no connect, clearance,
//! expansion, spoke count / width / angle).
//!
//! Checked for every board:
//! * **point oracle**: random points away from every boundary are copper
//!   exactly when they are inside the plane region and inside no cut
//!   ([`plane::cut_of`] per object) – this tests tiling, seams, the overlay
//!   and pinch splitting independently of the cut geometry;
//! * **geometry**: other-net / unnetted / no-connect drills keep the plane
//!   clearance from the copper (exact distance to the true hole shape);
//!   void primitives keep their half width from their centre line; relief
//!   air gaps carry no copper between the spokes; copper ⊆ region;
//! * **pieces**: piece count = pieces of the union split at pinches, one
//!   seamless merged shape per piece; tiled = untiled; deterministic;
//! * **incremental**: random edits (moves, rotations, re-nets, hole / land
//!   changes, voids added / removed) through `PlaneCache::update` = a fresh
//!   build (copper xor area, piece objects).

use tr_geom::boolean::{self, area, Shapes, IP};
use tr_geom::dist::{distance, point_in_rings};
use tr_geom::model::{changed_ids, from_model, from_model_planes, sync};
use tr_geom::plane::{cut_of, plane_clearance, plane_region, PlaneCache, PlaneOpts};
use tr_geom::shape::{Pt, Shape, MM, NM, UM};
use tr_geom::synth::Rng;
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;
/// Plane layers of the random boards and their nets.
const PLANES: [(u8, &str); 2] = [(1, "GND"), (2, "PWR")];
/// Allowed shortfall (nm) of a gap below its nominal value (cuts are
/// circumscribed; the overlay snaps to 1 nm).
const SLACK: f64 = 2.0 * NM as f64;
/// Points closer than this to a region / cut boundary are not classified.
const BAND: f64 = 20.0 * NM as f64;

fn make_planes(b: &mut BoardBuilder, pull: Coord) {
    let mut st = b.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net,
            ..
        } = e
        {
            if let Some((_, n)) = PLANES.iter().find(|p| p.0 == *index) {
                *kind = CopperKind::Plane;
                *plane_net = Some(n.to_string());
            }
        }
    }
    for (l, _) in PLANES {
        st.plane_pullback.insert(l, pull);
    }
    b.stackup(st);
}

fn rand_conn(r: &mut Rng) -> ConnectStyle {
    match r.range(0, 3) {
        0 => ConnectStyle::Direct,
        1 => ConnectStyle::NoConnect,
        _ => ConnectStyle::Relief {
            conductor_width: r.range(4, 15) * MIL,
            entries: [2, 3, 4][r.range(0, 2) as usize],
            air_gap: r.range(5, 15) * MIL,
        },
    }
}

fn rand_pad_shape(r: &mut Rng, d: Coord) -> PadShape {
    let kind = match r.range(0, 4) {
        0 => PadShapeKind::Round,
        1 => PadShapeKind::Rect,
        2 => PadShapeKind::Octagon,
        3 => PadShapeKind::RoundedRect {
            radius_pct: r.range(10, 50) as u8,
        },
        _ => PadShapeKind::Round,
    };
    PadShape::Simple {
        kind,
        size_x: d + r.range(0, 8) * MM / 10,
        size_y: d + r.range(0, 4) * MM / 10,
        offset: Point::ORIGIN,
    }
}

fn rand_point(r: &mut Rng, lo: Coord, hi: Coord) -> Point {
    Point::new(r.range(lo, hi), r.range(lo, hi))
}

/// A random 4-layer board, 30 × 30 mm field, L1 = GND plane, L2 = PWR plane;
/// `degen`: additionally degenerate plane inputs (DESIGN.md §6l, run 24) –
/// outlines with repeated / collinear vertices on mm (= tile) lines, flat,
/// coincident and outline-touching cut-outs, zero / huge pull-back, voids of
/// zero length / width / sweep, zero-size fills, flat regions, vias with
/// diameter = hole, coincident drills of different nets, zero-size lands,
/// slots of length = diameter, reliefs with zero spokes / gap / width.
fn random_board_with(r: &mut Rng, degen: bool) -> BoardBuilder {
    let mut b = Board::builder(4, 16 * MM / 10);
    // outline: rectangle, L shape or notched rectangle
    let s = 30 * MM;
    let pts: Vec<Point> = match r.range(0, 2) {
        0 => vec![
            Point::new(0, 0),
            Point::new(s, 0),
            Point::new(s, s),
            Point::new(0, s),
        ],
        1 => {
            let (cx, cy) = (r.range(10, 20) * MM, r.range(10, 20) * MM);
            vec![
                Point::new(0, 0),
                Point::new(s, 0),
                Point::new(s, cy),
                Point::new(cx, cy),
                Point::new(cx, s),
                Point::new(0, s),
            ]
        }
        _ => {
            let (x0, x1) = (r.range(5, 12) * MM, r.range(18, 25) * MM);
            let d = r.range(2, 8) * MM;
            vec![
                Point::new(0, 0),
                Point::new(x0, 0),
                Point::new(x0, d),
                Point::new(x1, d),
                Point::new(x1, 0),
                Point::new(s, 0),
                Point::new(s, s),
                Point::new(0, s),
            ]
        }
    };
    let pts = if degen { degen_outline(r, pts) } else { pts };
    b.outline(Contour::from_points(pts));
    if degen {
        degen_cutouts(r, &mut b);
    }
    for _ in 0..r.range(0, 2) {
        let c = rand_point(r, 4 * MM, 26 * MM);
        if r.chance(0.5) {
            b.add_cutout(Contour::circle(c, r.range(5, 25) * MM / 10));
        } else {
            let w = r.range(1, 5) * MM;
            b.add_cutout(Contour::rect(Rect::new(
                c,
                Point::new(c.x + w, c.y + r.range(1, 3) * MM),
            )));
        }
    }
    let gnd = b.net("GND");
    let pwr = b.net("PWR");
    let sig = b.net("SIG");
    let pull = if degen && r.chance(0.3) {
        [0, 1, 16 * MM][r.range(0, 2) as usize]
    } else {
        [0, 10 * MIL, 20 * MIL, 40 * MIL][r.range(0, 3) as usize]
    };
    make_planes(&mut b, pull);
    let nets = [Some(gnd), Some(pwr), Some(sig), None];
    // rules
    if r.chance(0.6) {
        let (pad, via) = (rand_conn(r), rand_conn(r));
        let angle = if r.chance(0.5) {
            Some([0.0, 45.0, 90.0, 30.0][r.range(0, 3) as usize])
        } else {
            None
        };
        b.add_rule(
            "PCF",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PlaneConnectFull {
                pad,
                via,
                pad_expansion: r.range(0, 25) * MIL,
                via_expansion: r.range(0, 25) * MIL,
                relief_angle: angle,
            },
        );
    } else if r.chance(0.5) {
        b.add_rule(
            "PC",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PlaneConnect {
                style: rand_conn(r),
            },
        );
    }
    if degen && r.chance(0.4) {
        // degenerate relief parameters win over the rules above (priority 0)
        let style = match r.range(0, 2) {
            0 => ConnectStyle::Relief {
                conductor_width: 0,
                entries: 4,
                air_gap: 10 * MIL,
            },
            1 => ConnectStyle::Relief {
                conductor_width: 10 * MIL,
                entries: 4,
                air_gap: 0,
            },
            _ => ConnectStyle::Relief {
                conductor_width: 10 * MIL,
                entries: 0,
                air_gap: 10 * MIL,
            },
        };
        b.add_rule(
            "PC-DEGEN",
            0,
            Scope::All,
            Scope::All,
            RuleKind::PlaneConnect { style },
        );
    }
    if r.chance(0.5) {
        b.add_rule(
            "PCL",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PlaneClearance {
                gap: r.range(5, 30) * MIL,
            },
        );
    }
    if r.chance(0.3) {
        b.add_rule(
            "PCL-SIG",
            0,
            Scope::Net("SIG".into()),
            Scope::All,
            RuleKind::PlaneClearance {
                gap: r.range(5, 30) * MIL,
            },
        );
    }
    // edge rule around the pull-back (run 14: the plane keeps the larger one)
    if r.chance(0.4) {
        let scope = if r.chance(0.5) {
            Scope::Query("IsElectrical or IsPoly".into())
        } else {
            Scope::All
        };
        b.add_rule(
            "EDGE",
            1,
            scope,
            Scope::All,
            RuleKind::BoardOutlineClearance {
                gap: r.range(0, 50) * MIL,
            },
        );
    }
    // drills; clusters make overlapping / touching anti-pads
    let n = r.range(8, 30);
    let mut last = rand_point(r, 0, s);
    for _ in 0..n {
        let p = if r.chance(0.3) {
            Point::new(
                last.x + r.range(-15, 15) * MM / 10,
                last.y + r.range(-15, 15) * MM / 10,
            )
        } else {
            rand_point(r, -MM, s + MM)
        };
        last = p;
        let net = nets[r.range(0, 3) as usize];
        if r.chance(0.55) {
            let hole = r.range(2, 8) * MM / 10;
            let dia = hole + r.range(0, 6) * MM / 10;
            if r.chance(0.25) {
                let to = r.range(1, 2) as u8;
                b.add_via_span(p, dia, hole, 0, to, net);
            } else {
                b.add_via(p, dia, hole, net);
            }
        } else {
            let d = r.range(4, 15) * MM / 10;
            let mut h = Hole::round(d, r.chance(0.85));
            h.kind = match r.range(0, 3) {
                0 => HoleKind::Square,
                1 => HoleKind::Slot {
                    length: d + r.range(2, 20) * MM / 10,
                    rotation: r.range(0, 179) as f64,
                },
                _ => HoleKind::Round,
            };
            let ld = d + r.range(2, 8) * MM / 10;
            let land = rand_pad_shape(r, ld);
            let id = b.add_th_pad(None, "1", p, land, h, net);
            b.pad_mut(id).unwrap().rotation = r.range(0, 359) as f64;
        }
    }
    // voids on the plane layers
    for _ in 0..r.range(0, 6) {
        let l = Layer::Copper(PLANES[r.range(0, 1) as usize].0);
        match r.range(0, 3) {
            0 => {
                let (a, c) = (
                    rand_point(r, -2 * MM, s + 2 * MM),
                    rand_point(r, -2 * MM, s + 2 * MM),
                );
                b.add_track(l, a, c, r.range(5, 40) * MIL, None);
            }
            1 => {
                let st = r.range(0, 359) as f64;
                let (c, rad, sw, w) = (
                    rand_point(r, 0, s),
                    r.range(2, 12) * MM,
                    r.range(20, 300) as f64,
                    r.range(5, 30) * MIL,
                );
                b.add_arc(l, c, rad, st, st + sw, w, None);
            }
            2 => {
                let c = rand_point(r, 0, s);
                b.add_fill(
                    l,
                    c,
                    Point::new(c.x + r.range(1, 6) * MM, c.y + r.range(1, 6) * MM),
                    r.range(0, 89) as f64,
                    None,
                );
            }
            _ => {
                let c = rand_point(r, 0, s);
                let k = r.range(3, 7) as usize;
                let pts: Vec<Point> = (0..k)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / k as f64;
                        let rr = r.range(1, 4) * MM;
                        Point::new(
                            c.x + (rr as f64 * t.cos()) as Coord,
                            c.y + (rr as f64 * t.sin()) as Coord,
                        )
                    })
                    .collect();
                let kind = [
                    RegionKind::Copper,
                    RegionKind::PolygonCutout,
                    RegionKind::BoardCutout,
                ][r.range(0, 2) as usize];
                b.add_region(
                    l,
                    tr_model::Shape::new(Contour::from_points(pts)),
                    kind,
                    None,
                );
            }
        }
    }
    if degen {
        degen_objects(r, &mut b, &nets);
    }
    b.take_changes();
    b
}

/// On a mm line (the tile lattice is anchored at the origin) or 1 nm off it.
fn mm_point(r: &mut Rng, lo: Coord, hi: Coord) -> Point {
    let c = |r: &mut Rng| r.range(lo / MM, hi / MM) * MM + [0, 0, 1, -1][r.range(0, 3) as usize];
    Point::new(c(r), c(r))
}

/// Repeated vertices, collinear extra vertices, a zero-width spike.
fn degen_outline(r: &mut Rng, mut pts: Vec<Point>) -> Vec<Point> {
    let n = pts.len();
    let i = r.range(0, n as i64 - 1) as usize;
    let (a, c) = (pts[i], pts[(i + 1) % n]);
    match r.range(0, 2) {
        0 => pts.insert(i + 1, a),
        1 => {
            // collinear midpoint (on an mm line when a, c are)
            pts.insert(i + 1, Point::new((a.x + c.x) / 2, (a.y + c.y) / 2));
        }
        _ => {
            // zero-width spike into the board and back along the same line
            let m = Point::new((a.x + c.x) / 2, (a.y + c.y) / 2);
            let (dx, dy) = ((c.x - a.x).signum(), (c.y - a.y).signum());
            let inward = Point::new(m.x - dy * 3 * MM, m.y + dx * 3 * MM);
            pts.splice(i + 1..i + 1, [m, inward, m]);
        }
    }
    pts
}

/// Flat, coincident, outline-touching and overlapping cut-outs.
fn degen_cutouts(r: &mut Rng, b: &mut BoardBuilder) {
    for _ in 0..r.range(1, 3) {
        let c = mm_point(r, 3 * MM, 27 * MM);
        match r.range(0, 4) {
            0 => {
                b.add_cutout(Contour::rect(Rect::new(c, Point::new(c.x + 4 * MM, c.y))));
            }
            1 => {
                b.add_cutout(Contour::from_points(vec![
                    c,
                    Point::new(c.x + MM, c.y + MM),
                    Point::new(c.x + 2 * MM, c.y + 2 * MM),
                ]));
            }
            2 => {
                let k = Contour::rect(Rect::new(c, Point::new(c.x + 2 * MM, c.y + 2 * MM)));
                b.add_cutout(k.clone());
                b.add_cutout(k);
            }
            3 => {
                // touches / crosses the bottom edge
                let y0 = [0, -MM][r.range(0, 1) as usize];
                b.add_cutout(Contour::rect(Rect::new(
                    Point::new(c.x, y0),
                    Point::new(c.x + 2 * MM, 2 * MM),
                )));
            }
            _ => {
                b.add_cutout(Contour::circle(c, [0, 1, 10 * UM][r.range(0, 2) as usize]));
            }
        }
    }
}

/// Degenerate drills and plane-layer voids.
fn degen_objects(r: &mut Rng, b: &mut BoardBuilder, nets: &[Option<NetId>]) {
    for _ in 0..r.range(6, 16) {
        let p = mm_point(r, 0, 30 * MM);
        let net = nets[r.range(0, 3) as usize];
        let l = Layer::Copper(PLANES[r.range(0, 1) as usize].0);
        match r.range(0, 9) {
            0 => {
                let h = r.range(2, 6) * MM / 10;
                b.add_via(p, h, h, net);
            }
            1 => {
                // coincident drills of different nets
                b.add_via(p, 6 * MM / 10, 3 * MM / 10, net);
                b.add_via(
                    p,
                    r.range(4, 8) * MM / 10,
                    3 * MM / 10,
                    nets[r.range(0, 3) as usize],
                );
            }
            2 => {
                let d = r.range(4, 10) * MM / 10;
                let land = PadShape::Simple {
                    kind: PadShapeKind::Round,
                    size_x: [0, d][r.range(0, 1) as usize],
                    size_y: 0,
                    offset: Point::ORIGIN,
                };
                let mut h = Hole::round(d, true);
                if r.chance(0.5) {
                    h.kind = HoleKind::Slot {
                        length: d,
                        rotation: [0.0, 45.0][r.range(0, 1) as usize],
                    };
                }
                b.add_th_pad(None, "1", p, land, h, net);
            }
            3 => {
                b.add_track(l, p, p, r.range(5, 30) * MIL, None);
            }
            4 => {
                b.add_track(l, p, mm_point(r, 0, 30 * MM), 0, None);
            }
            5 => {
                let st = [0.0, 90.0, 33.0][r.range(0, 2) as usize];
                let sw = [0.0, 1e-3, 360.0, 359.999][r.range(0, 3) as usize];
                let rad = [0, 1, 10 * UM, 2 * MM][r.range(0, 3) as usize];
                b.add_arc(
                    l,
                    p,
                    rad,
                    st,
                    st + sw,
                    [0, 10 * MIL][r.range(0, 1) as usize],
                    None,
                );
            }
            6 => {
                let q = if r.chance(0.5) {
                    p
                } else {
                    Point::new(p.x + r.range(1, 3) * MM, p.y)
                };
                b.add_fill(l, p, q, [0.0, 45.0][r.range(0, 1) as usize], None);
            }
            7 => {
                let s = r.range(1, 3) * MM;
                let pts = vec![p, Point::new(p.x + s, p.y), Point::new(p.x + 2 * s, p.y)];
                let kind = [
                    RegionKind::Copper,
                    RegionKind::PolygonCutout,
                    RegionKind::BoardCutout,
                ][r.range(0, 2) as usize];
                b.add_region(
                    l,
                    tr_model::Shape::new(Contour::from_points(pts)),
                    kind,
                    None,
                );
            }
            _ => {
                // a via exactly on the outline corner / edge
                let e = [
                    Point::new(0, 0),
                    Point::new(30 * MM, p.y),
                    Point::new(p.x, 0),
                ][r.range(0, 2) as usize];
                b.add_via(e, 6 * MM / 10, 3 * MM / 10, net);
            }
        }
    }
}

/// A cut as the overlay sees it (non-zero fill): an almost full arc's raw
/// polygon overlaps itself at its round end caps, where an even-odd point
/// test says "outside" (run 24, degenerate boards: sweep 359.999°).
fn nonzero(s: &Shapes) -> Shapes {
    boolean::union_all(std::iter::once(s))
}

fn rings_pt(s: &[Vec<IP>]) -> Vec<Vec<Pt>> {
    s.iter()
        .map(|c| c.iter().map(|p| boolean::pt(*p)).collect())
        .collect()
}

/// Inside some shape of `s` (each shape even-odd over its rings).
fn inside(s: &[Vec<Vec<Pt>>], p: Pt) -> bool {
    s.iter().any(|sh| point_in_rings(p, sh))
}

/// Distance from `p` to the nearest edge of `s`.
fn edge_dist(s: &[Vec<Vec<Pt>>], p: Pt) -> f64 {
    let mut best = f64::INFINITY;
    for ring in s.iter().flatten() {
        for i in 0..ring.len() {
            best = best
                .min(tr_geom::dist::pt_seg_dist2(p, ring[i], ring[(i + 1) % ring.len()]).sqrt());
        }
    }
    best
}

fn to_pts(s: &Shapes) -> Vec<Vec<Vec<Pt>>> {
    s.iter().map(|sh| rings_pt(sh)).collect()
}

/// Copper edges as zero-width capsules (exact distance queries).
fn edges(s: &Shapes) -> Vec<(tr_geom::shape::BBox, Shape)> {
    s.iter()
        .flatten()
        .flat_map(|c| {
            (0..c.len()).map(move |i| {
                let (a, b) = (boolean::pt(c[i]), boolean::pt(c[(i + 1) % c.len()]));
                let s = Shape::Capsule { a, b, hw: 0 };
                (s.bbox(), s)
            })
        })
        .collect()
}

/// Smallest distance from `s` to the copper edges within `reach` of it.
fn gap_to(edges: &[(tr_geom::shape::BBox, Shape)], s: &Shape, reach: Coord) -> f64 {
    let bb = s.bbox().inflate(reach);
    edges
        .iter()
        .filter(|(eb, _)| eb.intersects(&bb))
        .map(|(_, e)| distance(s, e))
        .fold(f64::INFINITY, f64::min)
}

fn all_ids(b: &Board) -> Vec<ObjectId> {
    let mut v: Vec<ObjectId> = Vec::new();
    v.extend(b.pads().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.vias().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.tracks().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.arcs().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.fills().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.regions().iter().map(|p| ObjectId::from(p.id)));
    v
}

/// Drill of a pad / via as (true hole shape, plated, net, is via).
fn drill(b: &Board, id: ObjectId, layer: u8) -> Option<(Shape, bool, Option<NetId>, bool)> {
    match b.kind_of(id)? {
        ObjKind::Pad => {
            let p = b.pad(PadId(id.0))?;
            let h = p.hole.as_ref()?;
            let c = (p.position + h.offset).rotated(p.position, p.rotation);
            Some((
                tr_geom::holes::hole_shape(&h.kind, c, h.diameter, p.rotation),
                h.plated,
                p.net,
                false,
            ))
        }
        ObjKind::Via => {
            let v = b.via(ViaId(id.0))?;
            v.spans(layer).then_some((
                Shape::Circle {
                    c: v.position,
                    r: v.hole / 2,
                },
                true,
                v.net,
                true,
            ))
        }
        _ => None,
    }
}

struct Stats {
    points: usize,
    copper_points: usize,
    drills: usize,
    reliefs: usize,
    voids: usize,
    gap_samples: usize,
    spoke_samples: usize,
    min_margin: f64,
}

fn check_board(b: &Board, tile: Coord, case: usize, st: &mut Stats, r: &mut Rng) {
    let opts = PlaneOpts {
        tile,
        ..PlaneOpts::default()
    };
    let pc = PlaneCache::build(b, opts.clone());
    let pc2 = PlaneCache::build(b, opts.clone());
    let whole = PlaneCache::build(
        b,
        PlaneOpts {
            tile: 1000 * MM,
            ..PlaneOpts::default()
        },
    );
    for (layer, name) in PLANES {
        let net = b.net_by_name(name).map(|n| n.id);
        let l = pc.layer(layer).expect("plane layer");
        let copper = l.copper();
        assert_eq!(
            copper,
            pc2.layer(layer).unwrap().copper(),
            "case {case} L{layer}: not deterministic"
        );
        // pieces
        let merged = l.merged();
        let split = boolean::split_pinched(merged.clone());
        assert_eq!(
            l.pieces(),
            split.len(),
            "case {case} L{layer} tile {tile}: pieces vs union split at pinches"
        );
        let w = whole.layer(layer).unwrap();
        let x = area(&boolean::xor(&merged, &w.merged()));
        // tile clipping rounds the vertices where edges cross a seam (≤ 1 nm)
        let bb = b.bbox();
        let seams = ((bb.max.x - bb.min.x) / tile + (bb.max.y - bb.min.y) / tile + 2) as f64
            * (bb.max.x - bb.min.x).max(bb.max.y - bb.min.y) as f64;
        assert!(
            x < seams * NM as f64,
            "case {case} L{layer} tile {tile}: tiled vs untiled xor {x}"
        );
        assert_eq!(
            l.pieces(),
            w.pieces(),
            "case {case} L{layer} tile {tile}: tiled vs untiled pieces"
        );
        // containment
        let region = plane_region(b, layer, opts.tol);
        // the board-edge check never reports plane copper
        if layer == PLANES[0].0 {
            let g = from_model(b);
            let bad: Vec<_> = tr_geom::model::check_board_edge(&g, b)
                .into_iter()
                .filter(|v| tr_geom::plane::is_plane_id(v.a))
                .collect();
            if !bad.is_empty() && std::env::var("PLANE_DEBUG").is_ok() {
                eprintln!(
                    "outline {:?}\ncutouts {:?}\npull {:?}",
                    b.outline(),
                    b.shape().cutouts,
                    b.stackup().plane_pullback
                );
                let l = pc.layer(layer).unwrap();
                eprintln!("copper {:?}", rings_pt(&l.merged()[0]));
            }
            assert!(
                bad.is_empty(),
                "case {case}: plane copper at the board edge: {:?}",
                &bad[..bad.len().min(3)]
            );
        }
        // Q-053 (board cut-out regions are part of the region on every layer now, so the region has more long
        // slanted edges): where such an edge crosses a tile seam its seam vertex is rounded to the 1 nm grid and the
        // tile's copy of the edge leaves the region by a sliver ≤ 0.5 nm wide (measured 0.35 nm along a 4 mm edge;
        // untiled: exactly 0). The old flat bound of 1e-6 mm² counted on few such edges. Now: nothing of the copper
        // outside the region survives a 2 nm erosion (no real protrusion of any size), its area stays within the
        // seam-rounding budget the tiled-vs-untiled comparison above uses, and the untiled pour has none at all.
        let outside = boolean::difference(&merged, &region);
        let out = area(&outside);
        let real = area(&boolean::offset(
            &outside,
            -2 * NM,
            boolean::Join::Miter(0.5),
        ));
        assert!(real == 0.0, "case {case} L{layer}: copper outside the region, {real} left after a 2 nm erosion (of {out})");
        assert!(
            out < seams * NM as f64,
            "case {case} L{layer}: copper outside the region {out}"
        );
        let out_whole = area(&boolean::difference(&w.merged(), &region));
        assert!(
            out_whole < 1e-6 * (MM * MM) as f64,
            "case {case} L{layer}: untiled copper outside the region {out_whole}"
        );
        // point oracle
        let reg = to_pts(&region);
        let cuts: Vec<Vec<Vec<Vec<Pt>>>> = all_ids(b)
            .into_iter()
            .filter_map(|id| cut_of(b, id, layer, net, &opts))
            .map(|c| to_pts(&nonzero(&c)))
            .collect();
        let cop = to_pts(&copper);
        let bb = b.bbox();
        for _ in 0..400 {
            let p = Pt::new(
                r.range(bb.min.x - MM, bb.max.x + MM),
                r.range(bb.min.y - MM, bb.max.y + MM),
            );
            if edge_dist(&reg, p) < BAND || cuts.iter().any(|c| edge_dist(c, p) < BAND) {
                continue;
            }
            let want = inside(&reg, p) && !cuts.iter().any(|c| inside(c, p));
            let got = inside(&cop, p);
            if got != want && std::env::var("PLANE_DEBUG").is_ok() {
                let ids: Vec<_> = all_ids(b)
                    .into_iter()
                    .filter(|id| {
                        cut_of(b, *id, layer, net, &opts).is_some_and(|c| inside(&to_pts(&c), p))
                    })
                    .collect();
                eprintln!(
                    "got {got} want {want} in region {} cuts containing: {ids:?}",
                    inside(&reg, p)
                );
                eprintln!(
                    "outline {:?}\ncutouts {:?}\npull {:?}",
                    b.outline(),
                    b.shape().cutouts,
                    b.stackup().plane_pullback
                );
                for t in b.tracks() {
                    eprintln!("  {t:?}");
                }
                for t in b.arcs() {
                    eprintln!("  {t:?}");
                }
                for t in b.fills() {
                    eprintln!("  {t:?}");
                }
                for t in b.regions() {
                    eprintln!("  {t:?}");
                }
                for t in b.vias().iter().filter(|v| {
                    (v.position.x - p.x).abs() < 3 * MM && (v.position.y - p.y).abs() < 3 * MM
                }) {
                    eprintln!("  {t:?}");
                }
                for t in b.pads().iter().filter(|v| {
                    (v.position.x - p.x).abs() < 3 * MM && (v.position.y - p.y).abs() < 3 * MM
                }) {
                    eprintln!("  {t:?}");
                }
                for id in &ids {
                    eprintln!(
                        "  {:?} {:?}",
                        b.kind_of(*id),
                        cut_of(b, *id, layer, net, &opts).map(|c| to_pts(&c))
                    );
                }
            }
            assert_eq!(got, want, "case {case} L{layer} tile {tile}: point {p:?}");
            st.points += 1;
            st.copper_points += got as usize;
        }
        // geometry against the true shapes
        let eds = edges(&copper);
        for id in all_ids(b) {
            if let Some((hole, plated, onet, is_via)) = drill(b, id, layer) {
                let conn = match b.kind_of(id).unwrap() {
                    ObjKind::Pad => b.plane_connection_pad(b.pad(PadId(id.0)).unwrap()),
                    _ => b.plane_connection_via(b.via(ViaId(id.0)).unwrap()),
                };
                let _ = is_via;
                let connected = plated && onet.is_some() && onet == net;
                let hb = hole.bbox();
                let centre = Pt::new((hb.min.x + hb.max.x) / 2, (hb.min.y + hb.max.y) / 2);
                match (connected, conn.style) {
                    (true, ConnectStyle::Direct) => {}
                    (
                        true,
                        ConnectStyle::Relief {
                            conductor_width,
                            entries,
                            air_gap,
                        },
                    ) => {
                        // nothing in the air gap between the spokes: sample the
                        // ring's mid line half-way between two spokes
                        st.reliefs += 1;
                        if entries == 0 {
                            continue;
                        }
                        let angle = conn.relief_angle.unwrap_or(opts.relief_angle);
                        let ring_in =
                            boolean::inflated(&hole, conn.expansion + air_gap / 4, opts.tol, false);
                        let ring_out = boolean::inflated(
                            &hole,
                            conn.expansion + air_gap * 3 / 4,
                            opts.tol,
                            false,
                        );
                        let band = to_pts(&boolean::difference(&ring_out, &ring_in));
                        let own = to_pts(&cut_of(b, id, layer, net, &opts).expect("relief cut"));
                        let half = (360.0 / entries as f64 / 2.0).to_radians();
                        for k in 0..2 * entries as u32 {
                            // even k: on a spoke axis; odd k: half-way between two spokes
                            let a = (angle + k as f64 * 180.0 / entries as f64).to_radians();
                            // probe outward along the ray until inside the band
                            let mut t = 0.0;
                            while t < 20.0 * MM as f64 {
                                let p = Pt::new(
                                    centre.x + (t * a.cos()) as Coord,
                                    centre.y + (t * a.sin()) as Coord,
                                );
                                if inside(&band, p) {
                                    if edge_dist(&band, p) <= BAND {
                                        break;
                                    }
                                    if k % 2 == 0 && conductor_width == 0 {
                                        // a zero-width spoke is no spoke (degenerate boards)
                                    } else if k % 2 == 0 {
                                        // the spoke: no air gap on its axis
                                        assert!(!inside(&own, p), "case {case} L{layer}: relief {} cuts its spoke {} at {p:?} ({conn:?}, hole {hole:?})", id.0, k / 2);
                                        st.spoke_samples += 1;
                                    } else if t * half.sin() > conductor_width as f64 {
                                        // far enough from the spokes: air gap, never copper
                                        assert!(inside(&own, p), "case {case} L{layer}: relief {} has no air gap at {p:?}", id.0);
                                        assert!(!inside(&cop, p), "case {case} L{layer}: copper in the air gap of {} at {p:?}", id.0);
                                        st.gap_samples += 1;
                                    }
                                    break;
                                }
                                t += 5.0 * UM as f64;
                            }
                        }
                    }
                    _ => {
                        // anti-pad: true hole shape keeps the plane clearance
                        let want = plane_clearance(b, onet, layer) as f64;
                        let d = gap_to(&eds, &hole, want as Coord + MM);
                        let c_in = inside(&cop, centre);
                        assert!(
                            !c_in,
                            "case {case} L{layer}: anti-pad centre of {} is copper",
                            id.0
                        );
                        assert!(
                            d >= want - SLACK,
                            "case {case} L{layer}: drill {} gap {d:.1} < {want}",
                            id.0
                        );
                        st.min_margin = st.min_margin.min(d - want);
                        st.drills += 1;
                    }
                }
            }
            // voids: centre line keeps the half width
            let void = match b.kind_of(id).unwrap() {
                ObjKind::Track => b
                    .track(TrackId(id.0))
                    .filter(|t| t.layer == Layer::Copper(layer))
                    .map(|t| {
                        (
                            Shape::Capsule {
                                a: t.start,
                                b: t.end,
                                hw: 0,
                            },
                            t.width / 2,
                        )
                    }),
                ObjKind::Arc => b
                    .arc(ArcId(id.0))
                    .filter(|t| t.layer == Layer::Copper(layer))
                    .map(|a| {
                        let mut sw = tr_model::units::norm_deg(a.end_angle - a.start_angle);
                        if sw == 0.0 {
                            sw = 360.0;
                        }
                        (
                            Shape::Arc {
                                c: a.center,
                                radius: a.radius,
                                start_deg: a.start_angle,
                                sweep_deg: sw,
                                hw: 0,
                            },
                            a.width / 2,
                        )
                    }),
                _ => None,
            };
            if let Some((cl, hw)) = void {
                let d = gap_to(&eds, &cl, hw + MM);
                assert!(
                    d >= hw as f64 - SLACK,
                    "case {case} L{layer}: void {} keeps {d:.1} < {hw}",
                    id.0
                );
                st.min_margin = st.min_margin.min(d - hw as f64);
                st.voids += 1;
            }
        }
    }
}

#[test]
fn plane_properties_on_random_boards() {
    props_run(false, 40, 31);
}

/// The same properties on boards with degenerate plane inputs.
#[test]
fn plane_properties_on_degenerate_boards() {
    props_run(true, 40, 0xDE63);
}

fn props_run(degen: bool, cases: usize, seed: u64) {
    let cases: usize = std::env::var("PLANE_PROPS_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(cases);
    let seed: u64 = std::env::var("PLANE_PROPS_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(seed);
    let mut r = Rng::new(seed);
    let mut st = Stats {
        points: 0,
        copper_points: 0,
        drills: 0,
        reliefs: 0,
        voids: 0,
        gap_samples: 0,
        spoke_samples: 0,
        min_margin: f64::INFINITY,
    };
    for case in 0..cases {
        let b = random_board_with(&mut r, degen);
        let tile = if degen && r.chance(0.5) {
            r.range(1, 5) * MM
        } else {
            r.range(15, 120) * MM / 10
        };
        check_board(b.board(), tile, case, &mut st, &mut r);
    }
    println!(
        "plane props (degenerate {degen}): {cases} boards, {} classified points ({} copper), {} anti-pads, {} reliefs ({} air-gap / {} spoke samples), {} voids, min margin {:.2} nm",
        st.points, st.copper_points, st.drills, st.reliefs, st.gap_samples, st.spoke_samples, st.voids, st.min_margin / NM as f64
    );
    assert!(
        st.gap_samples > 0 && st.spoke_samples > 0,
        "relief probes ran"
    );
    assert!(
        st.copper_points > st.points / 4 && st.copper_points < st.points,
        "oracle sampled both sides"
    );
}

/// Piece objects of a plane layer as sorted bboxes.
fn piece_boxes(g: &tr_geom::board::GeomBoard, layer: u8) -> Vec<(Coord, Coord, Coord, Coord)> {
    let mut v: Vec<_> = g
        .plane_objs()
        .filter_map(|o| o.part_on(layer).map(|_| o.bbox()))
        .map(|b| (b.min.x, b.min.y, b.max.x, b.max.y))
        .collect();
    v.sort();
    v
}

#[test]
fn plane_incremental_equals_fresh_on_random_edits() {
    incremental_run(false, 6, 77);
}

/// The same on boards with degenerate plane inputs.
#[test]
fn plane_incremental_equals_fresh_on_degenerate_boards() {
    incremental_run(true, 6, 0xDE64);
}

fn incremental_run(degen: bool, boards: usize, seed: u64) {
    let boards: usize = std::env::var("PLANE_PROPS_BOARDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(boards);
    let seed: u64 = std::env::var("PLANE_PROPS_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(seed);
    let mut r = Rng::new(seed);
    let mut edits = 0;
    for bi in 0..boards {
        let mut b = random_board_with(&mut r, degen);
        let opts = PlaneOpts {
            tile: if degen && r.chance(0.5) {
                r.range(1, 5) * MM
            } else {
                r.range(15, 80) * MM / 10
            },
            ..PlaneOpts::default()
        };
        let (mut g, mut pc) = from_model_planes(b.board(), opts.clone());
        let gnd = b.board().net_by_name("GND").map(|n| n.id);
        let pwr = b.board().net_by_name("PWR").map(|n| n.id);
        let nets = [gnd, pwr, b.board().net_by_name("SIG").map(|n| n.id), None];
        let mut added: Vec<ObjectId> = Vec::new();
        for step in 0..40 {
            let pads: Vec<PadId> = b.board().pads().iter().map(|p| p.id).collect();
            let vias: Vec<ViaId> = b.board().vias().iter().map(|v| v.id).collect();
            let pick = |r: &mut Rng, n: usize| r.range(0, n as i64 - 1) as usize;
            match r.range(0, 7) {
                0 if !vias.is_empty() => {
                    let v = b.via_mut(vias[pick(&mut r, vias.len())]).unwrap();
                    v.position = Point::new(
                        v.position.x + r.range(-3, 3) * MM,
                        v.position.y + r.range(-3, 3) * MM,
                    );
                }
                1 if !vias.is_empty() => {
                    let v = b.via_mut(vias[pick(&mut r, vias.len())]).unwrap();
                    v.net = nets[r.range(0, 3) as usize];
                    v.hole = r.range(2, 8) * MM / 10;
                }
                2 if !pads.is_empty() => {
                    let p = b.pad_mut(pads[pick(&mut r, pads.len())]).unwrap();
                    p.position = Point::new(
                        p.position.x + r.range(-3, 3) * MM,
                        p.position.y + r.range(-3, 3) * MM,
                    );
                    p.rotation = r.range(0, 359) as f64;
                }
                3 if !pads.is_empty() => {
                    let p = b.pad_mut(pads[pick(&mut r, pads.len())]).unwrap();
                    p.net = nets[r.range(0, 3) as usize];
                    if let Some(h) = p.hole.as_mut() {
                        h.plated = r.chance(0.7);
                        h.diameter = r.range(4, 15) * MM / 10;
                    }
                }
                4 => {
                    let l = Layer::Copper(PLANES[r.range(0, 1) as usize].0);
                    let (a, c) = (
                        rand_point(&mut r, 0, 30 * MM),
                        rand_point(&mut r, 0, 30 * MM),
                    );
                    added.push(b.add_track(l, a, c, r.range(5, 40) * MIL, None).into());
                }
                5 if !added.is_empty() => {
                    let id = added.remove(pick(&mut r, added.len()));
                    b.remove(id);
                }
                6 if degen && r.chance(0.5) => {
                    // degenerate drills / voids added by edits, onto mm lines
                    let before: Vec<ObjectId> = all_ids(b.board());
                    degen_objects(&mut r, &mut b, &nets);
                    added.extend(
                        all_ids(b.board())
                            .into_iter()
                            .filter(|i| !before.contains(i)),
                    );
                }
                6 => {
                    let p = rand_point(&mut r, 0, 30 * MM);
                    let h = r.range(2, 6) * MM / 10;
                    added.push(
                        b.add_via(p, h + 2 * MM / 10, h, nets[r.range(0, 3) as usize])
                            .into(),
                    );
                }
                _ => {
                    let c = rand_point(&mut r, 0, 30 * MM);
                    let l = Layer::Copper(PLANES[r.range(0, 1) as usize].0);
                    added.push(
                        b.add_fill(
                            l,
                            c,
                            Point::new(c.x + r.range(1, 4) * MM, c.y + r.range(1, 4) * MM),
                            r.range(0, 89) as f64,
                            None,
                        )
                        .into(),
                    );
                }
            }
            let ids: Vec<ObjectId> = changed_ids(&b.take_changes())
                .into_iter()
                .map(|x| x.0)
                .collect();
            for id in &ids {
                sync(&mut g, b.board(), *id);
            }
            pc.update(&mut g, b.board(), &ids);
            edits += 1;
            let fresh = PlaneCache::build(b.board(), opts.clone());
            let fg = from_model(b.board());
            for (layer, _) in PLANES {
                let (a, f) = (pc.layer(layer).unwrap(), fresh.layer(layer).unwrap());
                let x = area(&boolean::xor(&a.merged(), &f.merged()));
                assert!(
                    x < 1e-6 * (MM * MM) as f64,
                    "board {bi} step {step} L{layer}: incremental xor {x}"
                );
                assert_eq!(
                    a.pieces(),
                    f.pieces(),
                    "board {bi} step {step} L{layer}: pieces"
                );
                let _ = &fg;
            }
            // from_model uses the default tile – compare piece objects with a
            // fresh build at the same tile instead
            let (fg2, _) = from_model_planes(b.board(), opts.clone());
            for (layer, _) in PLANES {
                assert_eq!(
                    piece_boxes(&g, layer),
                    piece_boxes(&fg2, layer),
                    "board {bi} step {step} L{layer}: piece objects"
                );
            }
        }
    }
    println!("plane incremental (degenerate {degen}): {boards} boards, {edits} edits, incremental = fresh");
}

/// The plane relief report's shortcuts (box-clipped overlay operands,
/// empty-channel reject) give the overlay-only reference's verdicts on
/// random plane boards (random tiles; every relief style and pad shape the
/// generator makes). Clipping moves clipped edges by ≤ 0.5 nm inside the
/// box, far below the verdict margins, so the reports are equal.
#[test]
fn plane_relief_shortcuts_equal_overlay_reference() {
    let mut r = Rng::new(0x9E11);
    let (mut reliefs, mut connected) = (0usize, 0usize);
    for case in 0..120 {
        let b = random_board_with(&mut r, case % 3 == 2);
        let tile = r.range(15, 120) * MM / 10;
        let pc = PlaneCache::build(
            b.board(),
            PlaneOpts {
                tile,
                ..PlaneOpts::default()
            },
        );
        for l in &pc.layers {
            let fast = l.relief_report(tile, None);
            assert_eq!(
                fast,
                l.relief_report_overlay_only(tile, None),
                "case {case} layer {}",
                l.layer
            );
            reliefs += fast.len();
            connected += fast.iter().map(|x| x.connected as usize).sum::<usize>();
        }
    }
    println!("plane relief shortcuts: {reliefs} reliefs, {connected} connected entries");
    assert!(reliefs > 500 && connected > 1000, "{reliefs} / {connected}");
}
