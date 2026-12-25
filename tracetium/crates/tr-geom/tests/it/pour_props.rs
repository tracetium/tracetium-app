//! Property tests of the copper pour on random small boards with awkward
//! zones (non-convex stars, zones with holes, unions of overlapping and
//! touching rectangles) and objects of every shape kind (circles, capsules,
//! arcs, rounded / chamfered rectangles, octagons, polygons) on random nets,
//! partly straddling the zone edge, under random options (thermal / direct /
//! no connect, min width, hatch, island removal, pour over same net).
//!
//! Checked for every pour:
//! * deterministic (two runs give identical shapes);
//! * copper ⊆ zone (area outside the zone ≤ vertex rounding);
//! * clearance: every copper edge keeps at least the rule from every other-net
//!   object (exact shape distance, [`SLACK`] for nm rounding);
//! * with island removal: every copper piece overlaps some same-net object
//!   that connects (no dead copper is kept);
//! * tiled pour (random tile size) = untiled pour (area, piece count).

use tr_geom::board::{GeomBoard, Kind, Obj};
use tr_geom::boolean::{self, Shapes, GRID, IP};
use tr_geom::dist::{distance, intersects};
use tr_geom::drc::UniformClearance;
use tr_geom::hatch::hatch_holes;
use tr_geom::index::LayerMask;
use tr_geom::pour::{pour, Hatch, NeckErosion, PadConnect, PourOpts, Zone};
use tr_geom::shape::*;
use tr_geom::synth::Rng;
use tr_geom::tiled::TiledPour;
use tr_model::NetId;

/// Allowed shortfall of a copper edge below the rule (nm rounding of the
/// overlay; obstacles are grown by `OBSTACLE_SLACK` to cover it).
/// Measured smallest margin over 4 seeds × 1 500 boards: +1.34 nm.
const SLACK: f64 = 0.0;

const ZNET: NetId = NetId(1);

fn rand_shape(r: &mut Rng, field: Coord) -> Shape {
    let c = Pt::new(r.range(-field, field), r.range(-field, field));
    let len = |r: &mut Rng| r.range(200 * UM, 3 * MM);
    match r.range(0, 6) {
        0 => Shape::Circle { c, r: len(r) / 2 },
        1 => Shape::Capsule {
            a: c,
            b: Pt::new(
                c.x + r.range(-4 * MM, 4 * MM),
                c.y + r.range(-4 * MM, 4 * MM),
            ),
            hw: r.range(50 * UM, 300 * UM),
        },
        2 => Shape::Arc {
            c,
            radius: r.range(500 * UM, 4 * MM),
            start_deg: r.range(0, 359) as f64,
            sweep_deg: r.range(10, 340) as f64,
            hw: r.range(50 * UM, 250 * UM),
        },
        3 => {
            let (hx, hy) = (len(r) / 2, len(r) / 2);
            let corner = match r.range(0, 2) {
                0 => Corner::Sharp,
                1 => Corner::Round(r.range(0, hx.min(hy))),
                _ => Corner::Chamfer(r.range(0, hx.min(hy))),
            };
            Shape::Rect {
                c,
                hx,
                hy,
                rot_deg: r.range(0, 359) as f64,
                corner,
            }
        }
        4 => Shape::Octagon {
            c,
            hx: len(r) / 2,
            hy: len(r) / 2,
            rot_deg: (r.range(0, 7) * 45) as f64,
        },
        _ => {
            let n = r.range(3, 9) as usize;
            let mut angs: Vec<i64> = (0..n).map(|_| r.range(0, 3599)).collect();
            angs.sort_unstable();
            angs.dedup();
            let outer: Vec<Pt> = angs
                .iter()
                .map(|&a| {
                    let rr = r.range(300 * UM, 2 * MM) as f64;
                    let t = (a as f64 / 10.0).to_radians();
                    Pt::new(c.x + (rr * t.cos()) as Coord, c.y + (rr * t.sin()) as Coord)
                })
                .collect();
            if outer.len() < 3 {
                Shape::Circle { c, r: MM / 2 }
            } else {
                Shape::Polygon(Poly {
                    outer,
                    holes: vec![],
                })
            }
        }
    }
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

fn rand_zone(r: &mut Rng) -> Zone {
    let raw: Shapes = match r.range(0, 2) {
        0 => {
            // non-convex star around the origin
            let n = r.range(5, 16) as usize;
            let ring: Vec<IP> = (0..n)
                .map(|k| {
                    let t = std::f64::consts::TAU * k as f64 / n as f64;
                    let rr = r.range(3 * MM, 9 * MM) as f64;
                    IP::new(g((rr * t.cos()) as Coord), g((rr * t.sin()) as Coord))
                })
                .collect();
            vec![vec![ring]]
        }
        1 => {
            // square with 1–3 rectangular holes (may touch each other)
            let mut s = vec![grect(-8 * MM, -8 * MM, 8 * MM, 8 * MM)];
            for _ in 0..r.range(1, 3) {
                let (x, y) = (r.range(-6 * MM, 3 * MM), r.range(-6 * MM, 3 * MM));
                let mut h = grect(x, y, x + r.range(MM, 3 * MM), y + r.range(MM, 3 * MM));
                h.reverse();
                s.push(h);
            }
            vec![s]
        }
        _ => {
            // union of overlapping / edge-touching rectangles (L, T, ring shapes)
            let mut s = Shapes::new();
            for _ in 0..r.range(2, 5) {
                let (x, y) = (r.range(-8, 4) * MM, r.range(-8, 4) * MM);
                s.push(vec![grect(
                    x,
                    y,
                    x + r.range(2, 8) * MM,
                    y + r.range(2, 8) * MM,
                )]);
            }
            s
        }
    };
    Zone::from_shapes(boolean::union_all(std::iter::once(&raw)))
}

fn rand_connect(r: &mut Rng) -> PadConnect {
    match r.range(0, 3) {
        0 => PadConnect::Direct,
        1 => PadConnect::None,
        _ => PadConnect::Thermal {
            gap: r.range(150, 400) * UM,
            spoke_hw: r.range(100, 200) * UM,
            spokes: [2, 3, 4][r.range(0, 2) as usize],
            angle_deg: r.range(0, 89) as f64,
        },
    }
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

fn piece_shape(s: &[Vec<IP>]) -> Shape {
    let ring = |c: &Vec<IP>| c.iter().map(|p| boolean::pt(*p)).collect::<Vec<Pt>>();
    Shape::Polygon(Poly {
        outer: ring(&s[0]),
        holes: s[1..].iter().map(ring).collect(),
    })
}

fn rand_obj(r: &mut Rng, id: u64) -> Obj {
    let shape = rand_shape(r, 9 * MM);
    let kind = match &shape {
        Shape::Circle { .. } => {
            if r.chance(0.5) {
                Kind::Via
            } else {
                Kind::Pad
            }
        }
        Shape::Capsule { .. } => Kind::Track,
        Shape::Arc { .. } => Kind::Arc,
        Shape::Rect { .. } | Shape::Octagon { .. } => {
            if r.chance(0.7) {
                Kind::Pad
            } else {
                Kind::Fill
            }
        }
        Shape::Polygon(_) => Kind::Region,
    };
    let net = match r.range(0, 9) {
        0..=3 => Some(ZNET),
        4 | 5 => Some(NetId(2)),
        6 | 7 => Some(NetId(3)),
        _ => None,
    };
    let mut o = Obj::single(id, kind, LayerMask::single(0), net, shape);
    o.smd = kind == Kind::Pad && r.chance(0.5);
    if kind == Kind::Pad && r.chance(0.2) {
        o.connect = Some(rand_connect(r));
    }
    o
}

/// A random board (8–30 objects on one layer), clearance, zone and options.
fn rand_case(r: &mut Rng) -> (GeomBoard, Coord, Zone, PourOpts) {
    let n = r.range(8, 30) as u64;
    let objs: Vec<Obj> = (0..n).map(|id| rand_obj(r, id)).collect();
    let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), 12 * MM, 12 * MM), objs);
    let clear = r.range(100, 300) * UM;
    let zone = rand_zone(r);
    let opts = PourOpts {
        connect: rand_connect(r),
        smd_connect: rand_connect(r),
        via_connect: rand_connect(r),
        relief_angles: tr_geom::pour::ReliefAngles::all(r.range(0, 89) as f64),
        pour_over_same_net: r.chance(0.7),
        min_width: if r.chance(0.3) {
            r.range(50, 190) * UM
        } else {
            0
        },
        remove_islands: r.chance(0.8),
        hatch: if r.chance(0.25) {
            Some(Hatch {
                line: r.range(200, 400) * UM,
                pitch: r.range(800, 2000) * UM,
                diagonal: r.chance(0.5),
                lines: Default::default(),
            })
        } else {
            None
        },
        tol: r.range(1, 10) * UM,
        ..PourOpts::default()
    };
    (b, clear, zone, opts)
}

#[test]
fn random_pours_are_clean_contained_anchored_and_tile_independent() {
    let mut r = Rng::new(0x9077);
    let (mut pieces, mut checked_edges) = (0usize, 0usize);
    let mut margin = f64::INFINITY;
    for case in 0..200 {
        let (b, clear, zone, opts) = rand_case(&mut r);
        let rule = UniformClearance(clear);
        let res = pour(&b, 0, Some(ZNET), &zone, &rule, &opts);
        // deterministic
        assert_eq!(
            res.copper,
            pour(&b, 0, Some(ZNET), &zone, &rule, &opts).copper,
            "case {case}: not deterministic"
        );
        // inside the zone
        let outside = boolean::area(&boolean::difference(&res.copper, &zone.shapes));
        // a slanted zone edge and the copper edge on it differ by vertex
        // rounding only: ≤ 1 nm × perimeter
        let per: f64 = copper_edges(&res.copper)
            .iter()
            .map(|e| match e {
                Shape::Capsule { a, b, .. } => {
                    (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt()
                }
                _ => 0.0,
            })
            .sum();
        assert!(
            outside <= per * GRID as f64,
            "case {case}: {outside} units² of copper outside the zone (perimeter {per})"
        );
        // clearance to every other-net object
        let edges = copper_edges(&res.copper);
        let ebb: Vec<BBox> = edges.iter().map(|e| e.bbox()).collect();
        for o in b.iter().filter(|o| o.net != Some(ZNET)) {
            let sh = o.shape();
            let obb = sh.bbox().inflate(clear);
            for (e, bb) in edges.iter().zip(&ebb) {
                if !obb.intersects(bb) {
                    continue;
                }
                checked_edges += 1;
                let d = distance(sh, e);
                margin = margin.min(d - clear as f64);
                assert!(d + SLACK >= clear as f64, "case {case}: copper edge {:.1} nm from object {} ({:?}), rule {clear}, min_width {}, hatch {:?}, shape {:?}", d / NM as f64, o.id, o.kind, opts.min_width, opts.hatch, sh);
            }
        }
        // anchored: each piece overlaps a same-net object that connects
        if opts.remove_islands {
            for s in &res.copper {
                let ps = piece_shape(s);
                let ok = b.iter().filter(|o| o.net == Some(ZNET)).any(|o| {
                    let mode = match o.connect {
                        Some(c) => c,
                        None => match o.kind {
                            Kind::Pad if o.smd => opts.smd_connect,
                            Kind::Pad => opts.connect,
                            Kind::Via => opts.via_connect,
                            _ if !opts.pour_over_same_net => PadConnect::None,
                            _ => PadConnect::Direct,
                        },
                    };
                    mode != PadConnect::None && intersects(&ps, o.shape())
                });
                assert!(
                    ok,
                    "case {case}: copper piece touches no connecting same-net object"
                );
            }
        }
        pieces += res.copper.len();
        // tiled = untiled
        let tile = r.range(2, 9) * MM;
        let t = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile);
        let (af, at) = (boolean::area(&res.copper), t.area());
        // min-width opening, outlines of a hatched pour: tile and board offsets place their round-join
        // vertices differently – slivers up to the chord tolerance along the
        // re-grown boundary
        let atol = 1e-6 * af
            + 1e6 * (NM * NM) as f64
            + if opts.min_width > 0 || opts.hatch.is_some() {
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
    println!("pour props: {pieces} copper pieces, {checked_edges} edge/object distances checked, smallest margin over the rule {:.2} nm", margin / NM as f64);
    assert!(pieces > 60 && checked_edges > 10_000);
}

/// Tiled pour = untiled pour *as copper*, with the neck removal always on
/// (run 73). `random_pours_are_clean_contained_anchored_and_tile_independent`
/// compares the two by area and piece count only, and has min width on 30 %
/// of its cases; here every case opens (both erosion joins, min width
/// 100–400 µm, hatch on a quarter of the cases) and the symmetric
/// difference of `pour` and `TiledPour::merged`, eroded by the
/// polygonization band (2 tol + 10 nm, as in `neck_tiled.rs`), must be
/// empty – no neck kept or cut on one side of a tile seam only, no island
/// kept by one and dropped by the other.
///
/// `POUR_TILED_SEED=k` runs seed k (sweeps), `POUR_TILED_CASES=n` n cases,
/// `POUR_TILED_CASE=c` only case c.
#[test]
fn random_neck_pours_tiled_equal_untiled_as_copper() {
    pour_tiled_xor(None);
}

/// Run 74 (DESIGN §7b addendum 35): pour sweep seeds where `cusp_caps`'
/// chain started on a near-tangent straight side at a tile-dependent vertex
/// – fixed by reading the tip from the copper apex.
#[test]
fn random_neck_pours_tiled_sweep_seeds_3_52_227_288_391_copper_apex() {
    for k in [3, 52, 227, 288, 391] {
        pour_tiled_xor(Some(k));
    }
}

/// Run 76 (DESIGN §7b addendum 37): pour sweep seeds 1636 / 1757 (a 1.25 µm
/// side edge in the curved-side test, now ≥ `CUSP_SIMPLIFY` = 4 µm) and 1818
/// (a straight side run across a hatch line's root, now cut at the copper
/// corner).
#[test]
fn random_neck_pours_tiled_sweep_seeds_1636_1757_1818_short_arm_and_run_end() {
    for k in [1636, 1757, 1818] {
        pour_tiled_xor(Some(k));
    }
}

/// Run 77 (DESIGN §7b addendum 38): pour sweep seed 1518 – the regrowth's
/// last arc vertex 124 nm off the copper untiled (on it in the tiles), then
/// a 197 µm edge converging on the copper; now snapped onto the copper
/// corner 0.76 µm away. Seeds 502 / 613 / 822 broke under the first
/// (offset / edge length) variant of that snap.
#[test]
fn random_neck_pours_tiled_sweep_seeds_1518_502_613_822_chain_end_snap() {
    for k in [1518, 502, 613, 822] {
        pour_tiled_xor(Some(k));
    }
}

/// Run 79 (DESIGN §7b addendum 39): pour sweep seed 2057 case 18 – the
/// opened ring ran straight on 2.011 µm past a copper vertex (just beyond
/// the run-77 snap distance) in some clippings and had its vertex exactly
/// there in others; the copper vertex the opened edge passes through is now
/// inserted as the chain's end. Seed 791 case 6: the edge grid returned the
/// copper edge leaving that vertex twice untiled (a false pinch).
#[test]
fn random_neck_pours_tiled_sweep_seed_2057_edge_through_copper_vertex() {
    for k in [2057, 791] {
        pour_tiled_xor(Some(k));
    }
}

fn pour_tiled_xor(seed: Option<u64>) {
    let fixed = 0x7469_6c65_6470u64;
    let mixed = match seed.or_else(|| {
        std::env::var("POUR_TILED_SEED")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
    }) {
        Some(k) => fixed ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15),
        None => fixed,
    };
    let mut r = Rng::new(mixed);
    let cases: usize = std::env::var("POUR_TILED_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let only_case = std::env::var("POUR_TILED_CASE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok());
    let um2 = (UM * UM) as f64;
    let (mut differing, mut max_xor, mut ran) = (0usize, 0.0f64, 0usize);
    for case in 0..cases {
        let (b, clear, zone, mut opts) = rand_case(&mut r);
        opts.min_width = r.range(100, 400) * UM;
        opts.neck_erosion = if case % 2 == 0 {
            NeckErosion::Miter
        } else {
            NeckErosion::Round
        };
        let tile = r.range(2, 9) * MM + r.range(0, 999) * UM;
        if only_case.is_some_and(|c| c != case) {
            continue;
        }
        ran += 1;
        let rule = UniformClearance(clear);
        let full = pour(&b, 0, Some(ZNET), &zone, &rule, &opts).copper;
        let tiled = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile).merged();
        let x = boolean::xor(&full, &tiled);
        let ax = boolean::area(&x);
        if std::env::var("POUR_TILED_DEBUG").is_ok() {
            println!(
                "case {case}: full {} pieces {:.1} µm², tiled {} pieces {:.1} µm²",
                full.len(),
                boolean::area(&full) / um2,
                tiled.len(),
                boolean::area(&tiled) / um2
            );
            let in_full = boolean::difference(&full, &tiled);
            let in_tiled = boolean::difference(&tiled, &full);
            for (name, d) in [("only untiled", &in_full), ("only tiled", &in_tiled)] {
                for s in d
                    .iter()
                    .filter(|s| boolean::area(&vec![(*s).clone()]) > 100.0 * um2)
                {
                    let bb = boolean::shape_bboxes(&vec![s.clone()])[0];
                    println!(
                        "  {name}: {:.1} µm² bbox {:?}",
                        boolean::area(&vec![s.clone()]) / um2,
                        bb
                    );
                }
            }
            for o in b.iter() {
                println!(
                    "  obj {} {:?} net {:?} connect {:?} smd {} {:?}",
                    o.id,
                    o.kind,
                    o.net,
                    o.connect,
                    o.smd,
                    o.shape().bbox()
                );
            }
            if let Ok(path) = std::env::var("POUR_TILED_DUMP") {
                let ring = |r: &Vec<IP>| {
                    r.iter()
                        .map(|p| format!("[{},{}]", p.x, p.y))
                        .collect::<Vec<_>>()
                        .join(",")
                };
                let sh = |s: &Shapes| {
                    s.iter()
                        .map(|p| {
                            format!(
                                "[{}]",
                                p.iter()
                                    .map(|r| format!("[{}]", ring(r)))
                                    .collect::<Vec<_>>()
                                    .join(",")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                };
                std::fs::write(
                    path,
                    format!(
                        "{{\"full\":[{}],\"tiled\":[{}],\"zone\":[{}]}}",
                        sh(&full),
                        sh(&tiled),
                        sh(&zone.shapes)
                    ),
                )
                .unwrap();
            }
            // `PX` / `PY` (µm): the neck removal replayed on the untiled
            // pre-opening copper clipped to the tile around that point at
            // growing margins (with and without window) – run 73 found the
            // result flipping with the clip extent alone
            if let (Ok(px), Ok(py)) = (std::env::var("PX"), std::env::var("PY")) {
                let (px, py): (Coord, Coord) = (
                    px.parse::<Coord>().unwrap() * UM,
                    py.parse::<Coord>().unwrap() * UM,
                );
                let mut o0 = opts.clone();
                o0.min_width = 0;
                let raw = pour(&b, 0, Some(ZNET), &zone, &rule, &o0).copper;
                let h = opts.min_width / 2;
                let t = tile - tile % 100;
                let rect = BBox {
                    min: Pt::new(px.div_euclid(t) * t, py.div_euclid(t) * t),
                    max: Pt::new((px.div_euclid(t) + 1) * t, (py.div_euclid(t) + 1) * t),
                };
                let inner =
                    tr_geom::pour::rect_shapes(BBox::around(Pt::new(px, py), 300 * UM, 300 * UM));
                let near = |s: &Shapes| boolean::area(&boolean::intersection(s, &inner)) / um2;
                for extra in [0i64, 200, 500, 1000, 3000] {
                    let margin = tr_geom::pour::neck_reach(opts.min_width)
                        + 2 * opts.tol
                        + 10 * UM
                        + extra * UM;
                    let mrect = rect.inflate(margin);
                    let sub = boolean::intersection(&raw, &tr_geom::pour::rect_shapes(mrect));
                    let a = tr_geom::pour::remove_necks_with(
                        &sub,
                        h,
                        opts.tol,
                        Some(mrect),
                        opts.neck_erosion,
                    );
                    let a0 = tr_geom::pour::remove_necks_with(
                        &sub,
                        h,
                        opts.tol,
                        None,
                        opts.neck_erosion,
                    );
                    println!("  tile {rect:?} margin +{extra} µm: raw-replica {:.1} (no window {:.1}); full {:.1} tiled {:.1}", near(&a), near(&a0), near(&full), near(&tiled));
                }
            }
            println!(
                "  opts {:?} / {:?} / {:?} pour_over {} islands {}",
                opts.connect,
                opts.smd_connect,
                opts.via_connect,
                opts.pour_over_same_net,
                opts.remove_islands
            );
        }
        max_xor = max_xor.max(ax);
        differing += (ax > 0.0) as usize;
        let band = 2 * opts.tol + 10 * NM;
        let core = boolean::offset(&x, -band, boolean::Join::Miter(0.5));
        assert!(
            boolean::area(&core) <= 1.0,
            "case {case} (min width {}, {:?}, tol {}, tile {tile}, hatch {:?}): tiled and untiled differ by {:.1} µm², {:.3} µm² thicker than {band} units, at {:?}",
            opts.min_width,
            opts.neck_erosion,
            opts.tol,
            opts.hatch,
            ax / um2,
            boolean::area(&core) / um2,
            core.first().map(|s| boolean::pt(s[0][0]))
        );
    }
    println!(
        "pour tiled xor: {differing} / {ran} cases differ within the band, largest XOR {:.1} µm²",
        max_xor / um2
    );
}

/// Incremental re-pour after random edits (move / reshape, re-net, relief
/// override changes – including gaps larger than any before – add, remove)
/// equals a fresh tiled pour of the edited board.
#[test]
fn random_incremental_repour_equals_fresh() {
    let mut r = Rng::new(0x1DC4);
    let mut edits = 0;
    for case in 0..60 {
        let (mut b, clear, zone, opts) = rand_case(&mut r);
        let rule = UniformClearance(clear);
        let tile = r.range(2, 6) * MM;
        let mut tp = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile);
        let mut next_id = b.iter().map(|o| o.id).max().unwrap() + 1;
        for step in 0..6 {
            let ids: Vec<u64> = b.iter().map(|o| o.id).collect();
            let id = ids[r.range(0, ids.len() as i64 - 1) as usize];
            let mut changed = Vec::new();
            match r.range(0, 4) {
                0 => {
                    // replace the object by a random one (new shape / kind / net)
                    let o = rand_obj(&mut r, id);
                    let (old, new) = b.upsert(o);
                    changed.extend(old);
                    changed.push(new);
                }
                1 => {
                    // relief override, sometimes wider than every gap so far
                    let mut o = b.get(id).unwrap().clone();
                    o.connect = Some(PadConnect::Thermal {
                        gap: r.range(300, 900) * UM,
                        spoke_hw: 150 * UM,
                        spokes: 4,
                        angle_deg: 0.0,
                    });
                    o.kind = Kind::Pad;
                    o.net = Some(ZNET);
                    let (old, new) = b.upsert(o);
                    changed.extend(old);
                    changed.push(new);
                }
                2 => {
                    changed.extend(b.remove(id));
                }
                _ => {
                    let o = rand_obj(&mut r, next_id);
                    next_id += 1;
                    let (old, new) = b.upsert(o);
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
    assert_eq!(edits, 360);
}

/// Distance from `p` to the edges of `rings` (grid rings) and whether `p` is
/// inside them (even-odd), model units.
fn ring_info(p: Pt, rings: &[&Vec<IP>]) -> (f64, bool) {
    let (mut d2, mut inside) = (f64::INFINITY, false);
    let (px, py) = (p.x as f64, p.y as f64);
    for r in rings {
        let n = r.len();
        for i in 0..n {
            let (a, b) = (boolean::pt(r[i]), boolean::pt(r[(i + 1) % n]));
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let (dx, dy) = (bx - ax, by - ay);
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 {
                (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (qx, qy) = (ax + t * dx - px, ay + t * dy - py);
            d2 = d2.min(qx * qx + qy * qy);
            if (ay > py) != (by > py) && px < ax + (py - ay) * dx / dy {
                inside = !inside;
            }
        }
    }
    (d2.sqrt(), inside)
}

/// Hatched pours and min-width pours against a point oracle (run 14). For
/// random sample points p:
/// * p in copper (by more than the vertex rounding) ⇒ p in the zone, in no
///   hatch hole unless an edge or an object is near enough for an outline
///   (measured, Q-438), and at least the rule from every other-net object;
/// * without island removal: p in the zone and in no hole with a free disc of
///   radius min_width/2 around it (zone boundary, hole boundaries and every
///   object − its largest possible gap all farther than min_width/2 + margin)
///   ⇒ p is copper (the opening keeps every point of a free disc);
/// * min width (a hatched pour: at most its line width): opening the copper again changes nothing (area within the
///   chord tolerance × perimeter) – no neck thinner than min_width survives;
/// * tiled (random tile) = untiled at every sample point.
#[test]
fn random_hatched_and_min_width_pours_match_the_point_oracle() {
    let mut r = Rng::new(0x4A7C);
    let (mut inside_pts, mut forced_pts, mut cases_hatch, mut cases_mw) = (0usize, 0usize, 0, 0);
    for case in 0..160 {
        let (b, clear, zone, mut opts) = rand_case(&mut r);
        if r.chance(0.7) {
            let line = r.range(150, 400) * UM;
            opts.hatch = Some(Hatch {
                line,
                pitch: line + r.range(300, 1500) * UM,
                diagonal: r.chance(0.5),
                lines: Default::default(),
            });
        } else {
            opts.hatch = None;
        }
        opts.min_width = if r.chance(0.5) {
            r.range(50, 250) * UM
        } else {
            0
        };
        opts.remove_islands = r.chance(0.4);
        cases_hatch += opts.hatch.is_some() as usize;
        cases_mw += (opts.min_width > 0) as usize;
        let rule = UniformClearance(clear);
        let res = pour(&b, 0, Some(ZNET), &zone, &rule, &opts);
        let tile = r.range(2, 7) * MM;
        let tp = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile);
        let tiled = tp.merged();
        let holes = opts
            .hatch
            .map(|h| hatch_holes(zone.bbox, &h))
            .unwrap_or_default();
        let zr: Vec<&Vec<IP>> = zone.shapes.iter().flatten().collect();
        let cr: Vec<&Vec<IP>> = res.copper.iter().flatten().collect();
        let tr: Vec<&Vec<IP>> = tiled.iter().flatten().collect();
        let h = opts.min_width / 2;
        let gap_max = 400 * UM;
        let m = 3 * opts.tol + 10 * NM;
        for _ in 0..1500 {
            let p = Pt::new(
                r.range(zone.bbox.min.x, zone.bbox.max.x),
                r.range(zone.bbox.min.y, zone.bbox.max.y),
            );
            let (dc, inc) = ring_info(p, &cr);
            let (dz, inz) = ring_info(p, &zr);
            // nearest hatch hole boundary and whether p is in a hole
            let (mut dh, mut inh) = (f64::INFINITY, false);
            for hole in &holes {
                let (d, i) = ring_info(p, &[hole]);
                dh = dh.min(d);
                inh |= i;
            }
            let pc = Shape::Circle { c: p, r: 0 };
            if inc && dc > m as f64 {
                inside_pts += 1;
                assert!(
                    inz || dz <= m as f64,
                    "case {case}: copper point {p:?} outside the zone"
                );
                // in a grid cell only the closed outlines (one line wide, along the zone edge and what the
                // pour keeps clear of) and the lands with their reliefs have copper
                let line = opts.hatch.map_or(0, |h| h.line);
                let outlined = || {
                    dz <= (line + m) as f64
                        || b.iter().any(|o| {
                            distance(o.shape(), &pc) <= (gap_max.max(clear) + line + m) as f64
                        })
                };
                assert!(
                    !inh || dh <= m as f64 || outlined(),
                    "case {case}: copper point {p:?} inside a hatch hole"
                );
                for o in b.iter().filter(|o| o.net != Some(ZNET)) {
                    let d = distance(o.shape(), &pc);
                    assert!(d >= clear as f64, "case {case}: copper point {p:?} {d} from other-net object {} (rule {clear})", o.id);
                }
            }
            if !opts.remove_islands && inz && !inh {
                // an outline takes the place of a grid line up to one line width from the edge
                let free = (h.max(opts.hatch.map_or(0, |h| h.line)) + m) as f64;
                if dz > free
                    && dh > (h + m) as f64
                    && b.iter()
                        .all(|o| distance(o.shape(), &pc) > (gap_max.max(clear)) as f64 + free)
                {
                    forced_pts += 1;
                    assert!(inc, "case {case}: free point {p:?} (zone {dz:.0}, hole {dh:.0}) is not copper; min_width {}, hatch {:?}", opts.min_width, opts.hatch);
                }
            }
            // tiled = untiled away from the boundary
            let (dt, int) = ring_info(p, &tr);
            if dc > m as f64 && dt > m as f64 {
                assert_eq!(
                    inc, int,
                    "case {case}: tiled (tile {tile}) and untiled differ at {p:?}"
                );
            }
        }
        // the lines of a hatched pour are drawn also where they are thinner than the neck width
        let min_width = opts.hatch.map_or(opts.min_width, |h| {
            opts.min_width.min(h.line - 2 * opts.tol)
        });
        if min_width > 0 && !res.copper.is_empty() {
            let h = min_width / 2;
            let again = boolean::offset(
                &boolean::offset(&res.copper, -h, boolean::Join::Miter(0.5)),
                h,
                boolean::Join::Round(opts.tol.max(100)),
            );
            let lost = boolean::area(&boolean::difference(&res.copper, &again));
            let per: f64 = copper_edges(&res.copper)
                .iter()
                .map(|e| match e {
                    Shape::Capsule { a, b, .. } => {
                        (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt()
                    }
                    _ => 0.0,
                })
                .sum();
            assert!(lost <= per * (opts.tol + 10 * NM) as f64, "case {case}: re-opening removes {lost} units² (perimeter {per}, tol {}): necks below min width", opts.tol);
        }
    }
    println!("hatch / min-width oracle: {inside_pts} copper points, {forced_pts} free points, {cases_hatch} hatched, {cases_mw} min-width cases");
    assert!(inside_pts > 20_000 && forced_pts > 2_000 && cases_hatch > 80 && cases_mw > 50);
}

/// The thermal report's shortcuts (box-clipped overlay operands, the spoke
/// axis fast path, the empty-channel reject) never change a verdict: on random boards (every land kind, random relief gaps / spoke
/// widths / counts / angles, min width, hatch, random tiles) the thermal
/// report equals the overlay-only reference pad for pad; the busy
/// budget-style boards are covered by `budgets::timing_budget_thermal_report`.
#[test]
fn thermal_axis_fast_path_equals_overlay_reference() {
    let mut r = Rng::new(0x7E12);
    let (mut pads, mut spokes, mut connected) = (0usize, 0usize, 0usize);
    for case in 0..600 {
        let (mut b, clear, zone, mut opts) = rand_case(&mut r);
        // thermal everywhere most of the time, so many reliefs are checked
        if r.chance(0.7) {
            let t = PadConnect::Thermal {
                gap: r.range(150, 400) * UM,
                spoke_hw: r.range(80, 200) * UM,
                spokes: [2, 3, 4, 6, 8][r.range(0, 4) as usize],
                angle_deg: r.range(0, 89) as f64,
            };
            opts.connect = t;
            opts.smd_connect = t;
            opts.via_connect = t;
        }
        // a few extra zone-net vias / round and rectangular pads inside the zone
        let first = b.iter().map(|o| o.id).max().unwrap() + 1;
        let extra = r.range(2, 8) as u64;
        for next in first..first + extra {
            let c = Pt::new(r.range(-8 * MM, 8 * MM), r.range(-8 * MM, 8 * MM));
            let (kind, shape) = match r.range(0, 2) {
                0 => (
                    Kind::Via,
                    Shape::Circle {
                        c,
                        r: r.range(150, 400) * UM,
                    },
                ),
                1 => (
                    Kind::Pad,
                    Shape::Rect {
                        c,
                        hx: r.range(200, 800) * UM,
                        hy: r.range(200, 800) * UM,
                        rot_deg: r.range(0, 89) as f64,
                        corner: Corner::Round(r.range(0, 150) * UM),
                    },
                ),
                _ => (
                    Kind::Pad,
                    Shape::Octagon {
                        c,
                        hx: r.range(200, 700) * UM,
                        hy: r.range(200, 700) * UM,
                        rot_deg: 0.0,
                    },
                ),
            };
            let _ = b.upsert(Obj::single(
                next,
                kind,
                LayerMask::single(0),
                Some(ZNET),
                shape,
            ));
        }
        let rule = UniformClearance(clear);
        let tile = r.range(2, 8) * MM;
        let tp = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, tile);
        let fast = tp.thermal_report_in(&b, None);
        let slow = tp.thermal_report_overlay_only(&b, None);
        assert_eq!(fast, slow, "case {case}");
        pads += fast.len();
        spokes += fast.iter().map(|t| t.expected as usize).sum::<usize>();
        connected += fast.iter().map(|t| t.connected as usize).sum::<usize>();
    }
    println!("thermal fast path: {pads} reliefs, {spokes} spokes, {connected} connected");
    assert!(
        pads > 2000 && connected > 2000,
        "{pads} reliefs / {connected} connected spokes: too few to mean anything"
    );
}

/// Run 75 (DESIGN §7b addendum 36): pour sweep seeds where `cusp_caps`
/// decided on knife edges – a side walk ended at the opening's tangent
/// points of a shallow corner untiled only (97, 11, 525), at a mid-edge
/// vertex kept by `drop_collinear` in some tiles only (60), crossed a hatched
/// pour on a 10 mm segment untiled (734), the side direction read at the
/// first vertex ≥ h / 2 (172), the width at the chain's ends 2h ± nm (394),
/// a 1.9 µm first edge from the chain's end read as an arc turn (392), a
/// straight run's midpoint 8.4 / 7.7 nm off the zone edge (782), a tangent
/// point past the tile-visible reach (757), an opened edge running on off the
/// copper there (421).
#[test]
fn random_neck_pours_tiled_sweep_seeds_11_60_97_172_392_394_421_525_734_757_782_knife_edges() {
    for k in [11, 60, 97, 172, 392, 394, 421, 525, 734, 757, 782] {
        pour_tiled_xor(Some(k));
    }
}
