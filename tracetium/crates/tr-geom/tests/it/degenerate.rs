//! Robustness of the pour and the clearance primitives on degenerate inputs
//! (DESIGN.md §6l): zero-length tracks, zero-width tracks, zero-radius
//! circles / zero-size rectangles, coincident vias (same and different nets),
//! arcs at or below the chord tolerance (tiny radius, tiny sweep, full
//! circle), polygons with repeated / collinear vertices, objects and zone
//! vertices exactly on tile lines (the lattice is anchored at the origin),
//! objects exactly touching the zone edge.
//!
//! Checked for every case: no panic; deterministic; copper keeps the rule
//! from every other-net object (exact shape distance); tiled = untiled
//! (piece count, area); incremental re-pour after degenerate edits = fresh;
//! the all-pairs clearance check reports exactly the pairs a brute-force
//! distance oracle finds.

use tr_geom::board::{GeomBoard, Kind, Obj};
use tr_geom::boolean::{self, Shapes, GRID, IP};
use tr_geom::dist::distance;
use tr_geom::drc::{check_layer, UniformClearance};
use tr_geom::index::LayerMask;
use tr_geom::pour::{pour, Hatch, PadConnect, PourOpts, Zone};
use tr_geom::shape::*;
use tr_geom::synth::Rng;
use tr_geom::tiled::TiledPour;
use tr_model::NetId;

const ZNET: NetId = NetId(1);

/// Seed offset and case-count factor for longer sweeps:
/// `DEGEN_SEED=7 DEGEN_X=20 cargo test --release --test degenerate`.
fn sweep() -> (u64, usize) {
    let e = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    (e("DEGEN_SEED", 0), e("DEGEN_X", 1) as usize)
}

fn g(v: Coord) -> i32 {
    (v / GRID) as i32
}

fn grect(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Vec<IP> {
    vec![
        IP::new(g(x0), g(y0)),
        IP::new(g(x1), g(y0)),
        IP::new(g(x1), g(y1)),
        IP::new(g(x0), g(y1)),
    ]
}

/// A coordinate that is often exactly on a 1 mm / 2 mm / tile line.
fn coord(r: &mut Rng, field: Coord, tile: Coord) -> Coord {
    match r.range(0, 3) {
        0 => r.range(-field / tile, field / tile) * tile,
        1 => r.range(-field / MM, field / MM) * MM,
        _ => r.range(-field, field),
    }
}

fn pt(r: &mut Rng, field: Coord, tile: Coord) -> Pt {
    Pt::new(coord(r, field, tile), coord(r, field, tile))
}

/// A degenerate (or nearly degenerate) shape.
fn degen_shape(r: &mut Rng, field: Coord, tile: Coord) -> Shape {
    let c = pt(r, field, tile);
    match r.range(0, 10) {
        // zero-length track
        0 => Shape::Capsule {
            a: c,
            b: c,
            hw: r.range(50 * UM, 300 * UM),
        },
        // zero-width track (a line)
        1 => Shape::Capsule {
            a: c,
            b: pt(r, field, tile),
            hw: 0,
        },
        // 1 nm long track
        2 => Shape::Capsule {
            a: c,
            b: Pt::new(c.x + 1, c.y),
            hw: r.range(50 * UM, 200 * UM),
        },
        // zero-radius circle / tiny circle
        3 => Shape::Circle {
            c,
            r: [0, 1, GRID][r.range(0, 2) as usize],
        },
        // arcs below / at the chord tolerance, zero sweep, full circle
        4 => Shape::Arc {
            c,
            radius: [1, GRID, 5 * UM, 50 * UM, 2 * MM][r.range(0, 4) as usize],
            start_deg: [0.0, 90.0, r.range(0, 359) as f64][r.range(0, 2) as usize],
            sweep_deg: [0.0, 1e-3, 0.5, 359.999, 360.0, -360.0, -45.0][r.range(0, 6) as usize],
            hw: r.range(0, 200 * UM),
        },
        // zero-size / flat rectangles and octagons
        5 => {
            let hx = [0, 1, r.range(100 * UM, MM)][r.range(0, 2) as usize];
            let hy = [0, 1, r.range(100 * UM, MM)][r.range(0, 2) as usize];
            let corner = match r.range(0, 2) {
                0 => Corner::Sharp,
                1 => Corner::Round(hx.min(hy)),
                _ => Corner::Chamfer(hx.min(hy)),
            };
            Shape::Rect {
                c,
                hx,
                hy,
                rot_deg: [0.0, 45.0, 90.0, 30.0][r.range(0, 3) as usize],
                corner,
            }
        }
        6 => Shape::Octagon {
            c,
            hx: [0, 1, 300 * UM][r.range(0, 2) as usize],
            hy: [0, 1, 300 * UM][r.range(0, 2) as usize],
            rot_deg: 0.0,
        },
        // polygon with repeated and collinear vertices
        7 => {
            let s = r.range(200 * UM, 2 * MM);
            let outer = vec![
                c,
                c,
                Pt::new(c.x + s, c.y),
                Pt::new(c.x + 2 * s, c.y),
                Pt::new(c.x + 2 * s, c.y + s),
                Pt::new(c.x + 2 * s, c.y + s),
                Pt::new(c.x, c.y + s),
            ];
            Shape::Polygon(Poly {
                outer,
                holes: vec![],
            })
        }
        // flat polygon (all collinear) / two-point polygon
        8 => {
            let s = r.range(200 * UM, 2 * MM);
            let outer = if r.chance(0.5) {
                vec![c, Pt::new(c.x + s, c.y), Pt::new(c.x + 2 * s, c.y)]
            } else {
                vec![c, Pt::new(c.x + s, c.y + s)]
            };
            Shape::Polygon(Poly {
                outer,
                holes: vec![],
            })
        }
        // ordinary via (coincident ones are made by the caller)
        _ => Shape::Circle {
            c,
            r: r.range(150 * UM, 400 * UM),
        },
    }
}

fn kind_of(s: &Shape, r: &mut Rng) -> Kind {
    match s {
        Shape::Circle { .. } => {
            if r.chance(0.5) {
                Kind::Via
            } else {
                Kind::Pad
            }
        }
        Shape::Capsule { .. } => Kind::Track,
        Shape::Arc { .. } => Kind::Arc,
        Shape::Rect { .. } | Shape::Octagon { .. } => Kind::Pad,
        Shape::Polygon(_) => Kind::Region,
    }
}

fn rand_net(r: &mut Rng) -> Option<NetId> {
    match r.range(0, 7) {
        0..=2 => Some(ZNET),
        3 | 4 => Some(NetId(2)),
        5 => Some(NetId(3)),
        _ => None,
    }
}

fn degen_obj(r: &mut Rng, id: u64, tile: Coord) -> Obj {
    let shape = degen_shape(r, 9 * MM, tile);
    let kind = kind_of(&shape, r);
    let mut o = Obj::single(id, kind, LayerMask::single(0), rand_net(r), shape);
    o.smd = kind == Kind::Pad && r.chance(0.5);
    o
}

fn rand_connect(r: &mut Rng) -> PadConnect {
    match r.range(0, 2) {
        0 => PadConnect::Direct,
        1 => PadConnect::None,
        _ => PadConnect::Thermal {
            gap: r.range(150, 400) * UM,
            spoke_hw: r.range(100, 200) * UM,
            spokes: [2, 4][r.range(0, 1) as usize],
            angle_deg: [0.0, 45.0][r.range(0, 1) as usize],
        },
    }
}

/// Board with degenerate objects, plus coincident via stacks.
fn degen_board(r: &mut Rng, tile: Coord) -> GeomBoard {
    let n = r.range(10, 30) as u64;
    let mut objs: Vec<Obj> = (0..n).map(|id| degen_obj(r, id, tile)).collect();
    // coincident vias: same centre, same or different net, same or different size
    for k in 0..r.range(1, 3) as u64 {
        let c = pt(r, 8 * MM, tile);
        for j in 0..r.range(2, 3) as u64 {
            let rad = if r.chance(0.5) {
                300 * UM
            } else {
                r.range(150 * UM, 400 * UM)
            };
            objs.push(Obj::single(
                1000 + 10 * k + j,
                Kind::Via,
                LayerMask::single(0),
                rand_net(r),
                Shape::Circle { c, r: rad },
            ));
        }
    }
    GeomBoard::new(1, BBox::around(Pt::new(0, 0), 12 * MM, 12 * MM), objs)
}

/// Zone whose vertices sit on tile lines, sometimes with a degenerate notch
/// (collinear vertices) and a hole touching the outline.
fn degen_zone(r: &mut Rng, tile: Coord) -> Zone {
    let k = (8 * MM) / tile * tile;
    let mut outer = grect(-k, -k, k, k);
    if r.chance(0.5) {
        // collinear extra vertices on the bottom edge, on tile lines
        outer.insert(1, IP::new(g(0), g(-k)));
        outer.insert(1, IP::new(g(-tile), g(-k)));
    }
    let mut s = vec![outer];
    if r.chance(0.5) {
        // hole whose edge lies on a tile line and touches nothing / the outline
        let x = r.range(-2, 1) * tile;
        let mut h = grect(x, x, x + tile, x + tile);
        h.reverse();
        s.push(h);
    }
    Zone::from_shapes(boolean::union_all(std::iter::once(&vec![s])))
}

fn copper_edges(s: &Shapes) -> Vec<Shape> {
    s.iter()
        .flatten()
        .flat_map(|c| {
            (0..c.len()).map(move |i| Shape::Capsule {
                a: boolean::pt(c[i]),
                b: boolean::pt(c[(i + 1) % c.len()]),
                hw: 0,
            })
        })
        .collect()
}

#[test]
fn degenerate_shapes_have_sane_distances_and_bboxes() {
    let (sd, x) = sweep();
    let mut r = Rng::new(0xDE6E + sd);
    let mut checked = 0;
    for _ in 0..3000 * x {
        let a = degen_shape(&mut r, 3 * MM, 2 * MM);
        let b = degen_shape(&mut r, 3 * MM, 2 * MM);
        let d = distance(&a, &b);
        assert!(d.is_finite() && d >= 0.0, "{a:?} {b:?}: {d}");
        // symmetric
        let e = distance(&b, &a);
        assert!(
            (d - e).abs() <= 2.0 * GRID as f64,
            "asymmetric {d} vs {e}: {a:?} {b:?}"
        );
        // a shape is at distance 0 from itself
        assert!(distance(&a, &a) <= GRID as f64, "self distance of {a:?}");
        // bbox contains every point the distance says is on the shape: the
        // distance between the bboxes is ≤ the shape distance
        let (ba, bb) = (a.bbox(), b.bbox());
        assert!(
            ba.min.x <= ba.max.x && ba.min.y <= ba.max.y,
            "bbox {ba:?} of {a:?}"
        );
        let dx = (ba.min.x - bb.max.x).max(bb.min.x - ba.max.x).max(0) as f64;
        let dy = (ba.min.y - bb.max.y).max(bb.min.y - ba.max.y).max(0) as f64;
        assert!(
            (dx * dx + dy * dy).sqrt() <= d + 2.0 * GRID as f64,
            "bbox distance > shape distance: {a:?} {b:?}"
        );
        checked += 1;
    }
    assert_eq!(checked, 3000 * x);
}

#[test]
fn degenerate_boards_check_like_the_brute_force_oracle() {
    let (sd, x) = sweep();
    let mut r = Rng::new(0xC0C0 + sd);
    let mut reported = 0;
    for case in 0..150 * x {
        let b = degen_board(&mut r, 2 * MM);
        let clear = r.range(100, 300) * UM;
        let rule = UniformClearance(clear);
        let mut got: Vec<(u64, u64)> = check_layer(&b, 0, &rule)
            .iter()
            .map(|v| (v.a.min(v.b), v.a.max(v.b)))
            .collect();
        got.sort_unstable();
        got.dedup();
        let objs: Vec<&Obj> = b.iter().collect();
        let mut want = Vec::new();
        for i in 0..objs.len() {
            for j in i + 1..objs.len() {
                let (p, q) = (objs[i], objs[j]);
                if p.net.is_some() && p.net == q.net {
                    continue;
                }
                let d = distance(p.shape(), q.shape());
                // pairs within 2 nm of the rule are allowed either way
                if d + 2.0 < clear as f64 {
                    want.push((p.id.min(q.id), p.id.max(q.id)));
                } else if d < clear as f64 + 2.0 {
                    if let Ok(k) = got.binary_search(&(p.id.min(q.id), p.id.max(q.id))) {
                        got.remove(k);
                    }
                }
            }
        }
        want.sort_unstable();
        let got_strict: Vec<_> = got
            .iter()
            .filter(|p| want.binary_search(p).is_ok())
            .cloned()
            .collect();
        assert_eq!(
            got, got_strict,
            "case {case}: reported pairs not found by the oracle"
        );
        assert_eq!(
            got, want,
            "case {case}: oracle pairs missing from the report"
        );
        reported += want.len();
    }
    assert!(reported > 200, "{reported}");
}

#[test]
fn degenerate_pours_are_clean_deterministic_and_tile_independent() {
    let (sd, x) = sweep();
    let mut r = Rng::new(0xD06E + sd);
    let (mut pieces, mut checked) = (0usize, 0usize);
    let mut margin = f64::INFINITY;
    for case in 0..120 * x {
        let tile = [MM, 2 * MM, 4 * MM][r.range(0, 2) as usize];
        let b = degen_board(&mut r, tile);
        let clear = r.range(100, 300) * UM;
        let rule = UniformClearance(clear);
        let zone = degen_zone(&mut r, tile);
        let opts = PourOpts {
            connect: rand_connect(&mut r),
            smd_connect: rand_connect(&mut r),
            via_connect: rand_connect(&mut r),
            pour_over_same_net: r.chance(0.7),
            min_width: if r.chance(0.3) {
                r.range(50, 190) * UM
            } else {
                0
            },
            remove_islands: r.chance(0.8),
            hatch: if r.chance(0.2) {
                Some(Hatch {
                    line: 300 * UM,
                    pitch: tile.min(2 * MM),
                    diagonal: r.chance(0.5),
                    lines: Default::default(),
                })
            } else {
                None
            },
            tol: r.range(1, 10) * UM,
            ..PourOpts::default()
        };
        let res = pour(&b, 0, Some(ZNET), &zone, &rule, &opts);
        assert_eq!(
            res.copper,
            pour(&b, 0, Some(ZNET), &zone, &rule, &opts).copper,
            "case {case}: not deterministic"
        );
        for ring in res.copper.iter().flatten() {
            assert!(
                ring.len() >= 3,
                "case {case}: ring with {} vertices",
                ring.len()
            );
        }
        let edges = copper_edges(&res.copper);
        let ebb: Vec<BBox> = edges.iter().map(|e| e.bbox()).collect();
        for o in b.iter().filter(|o| o.net != Some(ZNET)) {
            let sh = o.shape();
            let obb = sh.bbox().inflate(clear);
            for (e, bb) in edges.iter().zip(&ebb) {
                if !obb.intersects(bb) {
                    continue;
                }
                checked += 1;
                let d = distance(sh, e);
                margin = margin.min(d - clear as f64);
                assert!(
                    d >= clear as f64,
                    "case {case}: copper edge {d:.1} nm from object {} {:?}, rule {clear}",
                    o.id,
                    sh
                );
            }
        }
        pieces += res.copper.len();
        let t = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile);
        let (af, at) = (boolean::area(&res.copper), t.area());
        let per: f64 = edges
            .iter()
            .map(|e| match e {
                Shape::Capsule { a, b, .. } => {
                    (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt()
                }
                _ => 0.0,
            })
            .sum();
        let atol = 1e-6 * af
            + 1e6 * (NM * NM) as f64
            + if opts.min_width > 0 {
                per * opts.tol as f64
            } else {
                0.0
            };
        assert!(
            (af - at).abs() <= atol,
            "case {case}: untiled {af} vs tiled {at} (tile {tile})"
        );
        assert_eq!(
            t.components,
            res.copper.len(),
            "case {case}: piece count tiled vs untiled (tile {tile})"
        );
    }
    println!("degenerate pours: {pieces} pieces, {checked} edge/object distances, smallest margin {:.2} nm", margin / NM as f64);
    assert!(pieces > 100 && checked > 5_000, "{pieces} {checked}");
}

#[test]
fn degenerate_edits_repour_like_fresh() {
    let (sd, x) = sweep();
    let mut r = Rng::new(0xED17 + sd);
    let mut edits = 0;
    for case in 0..40 * x {
        let tile = [MM, 2 * MM][r.range(0, 1) as usize];
        let mut b = degen_board(&mut r, tile);
        let clear = r.range(100, 300) * UM;
        let rule = UniformClearance(clear);
        let zone = degen_zone(&mut r, tile);
        let opts = PourOpts {
            connect: rand_connect(&mut r),
            via_connect: rand_connect(&mut r),
            remove_islands: r.chance(0.8),
            tol: 5 * UM,
            ..PourOpts::default()
        };
        let mut tp = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile);
        let mut next = 5000;
        for step in 0..6 {
            let ids: Vec<u64> = b.iter().map(|o| o.id).collect();
            let id = ids[r.range(0, ids.len() as i64 - 1) as usize];
            let mut changed = Vec::new();
            match r.range(0, 3) {
                // collapse an object onto a point / a tile corner
                0 => {
                    let net = b.get(id).unwrap().net;
                    let c = Pt::new(r.range(-3, 3) * tile, r.range(-3, 3) * tile);
                    let o = Obj::single(
                        id,
                        Kind::Track,
                        LayerMask::single(0),
                        net,
                        Shape::Capsule {
                            a: c,
                            b: c,
                            hw: 150 * UM,
                        },
                    );
                    let (old, new) = b.upsert(o);
                    changed.extend(old);
                    changed.push(new);
                }
                // stack a via exactly on an existing object's bbox centre
                1 => {
                    let bb = b.get(id).unwrap().shape().bbox();
                    let c = Pt::new((bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2);
                    let (old, new) = b.upsert(Obj::single(
                        next,
                        Kind::Via,
                        LayerMask::single(0),
                        rand_net(&mut r),
                        Shape::Circle { c, r: 300 * UM },
                    ));
                    next += 1;
                    changed.extend(old);
                    changed.push(new);
                }
                2 => changed.extend(b.remove(id)),
                _ => {
                    let (old, new) = b.upsert(degen_obj(&mut r, next, tile));
                    next += 1;
                    changed.extend(old);
                    changed.push(new);
                }
            }
            tp.update(&b, &rule, &changed);
            edits += 1;
            let fresh = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile);
            assert_eq!(
                tp.merged(),
                fresh.merged(),
                "case {case} step {step}: incremental != fresh"
            );
            assert_eq!(
                (tp.components, tp.islands_removed),
                (fresh.components, fresh.islands_removed),
                "case {case} step {step}"
            );
        }
    }
    assert_eq!(edits, 240 * x);
}

/// Obstacles of collapsed polygons (flat ring, spike, two-point ring) cover
/// the collapsed parts grown by the distance, like the clearance distance
/// sees them; a regular polygon gets no extra segments.
#[test]
fn collapsed_polygon_parts_become_segment_obstacles() {
    let p = |x: Coord, y: Coord| Pt::new(x * UM, y * UM);
    let flat = Poly {
        outer: vec![p(0, 0), p(500, 0), p(1000, 0)],
        holes: vec![],
    };
    let spike = Poly {
        outer: vec![
            p(0, 0),
            p(1000, 0),
            p(1000, 1000),
            p(500, 1000),
            p(500, 3000),
            p(500, 1000),
            p(0, 1000),
        ],
        holes: vec![],
    };
    let square = Poly {
        outer: vec![p(0, 0), p(1000, 0), p(1000, 1000), p(0, 1000)],
        holes: vec![],
    };
    let d = 200 * UM;
    for (poly, probe) in [
        (&flat, p(1000, 150)),
        (&flat, p(0, -150)),
        (&spike, p(500, 2900)),
        (&spike, p(650, 2000)),
    ] {
        let ob = boolean::inflated(&Shape::Polygon(poly.clone()), d, UM, true);
        let probe_shape = Shape::Circle { c: probe, r: 0 };
        let inside = ob.iter().any(|s| {
            tr_geom::dist::intersects(
                &Shape::Polygon(Poly {
                    outer: s[0].iter().map(|q| boolean::pt(*q)).collect(),
                    holes: vec![],
                }),
                &probe_shape,
            )
        });
        assert!(
            inside,
            "{probe:?} (distance {} from {poly:?}) not inside the obstacle",
            distance(&Shape::Polygon(poly.clone()), &probe_shape)
        );
    }
    let n = boolean::normalize(boolean::to_polys(
        &Shape::Polygon(square.clone()),
        UM,
        false,
    ));
    assert!(boolean::stray_edges(std::slice::from_ref(&square.outer), &n).is_empty());
}
