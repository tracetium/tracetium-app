//! Remove Necks of a model pour (Q-432): copper stays from the full neck
//! width up, and what stays is really that wide.
//! * straight strips (separate piece, dead end, bridge; with and without a
//!   same-net via) stay from the neck width up and vanish whole below it –
//!   the limit measured in RefEDA (neck − 0.001 mil, the same for neck 5, 10
//!   and 20 mil and every arc approximation);
//! * on dense random boards every small separate piece holds a disk of the
//!   neck width (measured here by a search over point-to-edge distances, no
//!   code shared with the pour), and no thin lobe hangs on larger copper;
//! * an absurd neck width or arc approximation (a damaged file) pours
//!   without a panic.

use tr_geom::boolean;
use tr_geom::full_width::full_width_pieces;
use tr_geom::model::{from_model, pour_opts, pour_polygon, zone_of, ModelClearance, PourCache};
use tr_geom::neck::{neck_sites, FillCells};
use tr_geom::pour::{drop_thin_pieces, remove_necks_cuts, THIN_PIECE_SPAN};
use tr_geom::shape::{BBox, Pt, NM};
use tr_geom::tiled::TiledPour;
use tr_model::*;

const UM: Coord = 1000 * NM;
const MM: Coord = 1000 * UM;
const MIL: Coord = 25_400 * NM;

fn rect(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Contour {
    Contour::rect(Rect::new(Point::new(x0, y0), Point::new(x1, y1)))
}

fn direct(min_neck: Coord, arc_tolerance: Coord) -> PourSettings {
    PourSettings {
        connect: Some(ConnectStyle::Direct),
        remove_dead_copper: false,
        min_neck,
        arc_tolerance,
        ..PourSettings::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Strip {
    Piece,
    DeadEnd,
    Bridge,
}

/// Copper width in the middle of a 420 mil long channel, `w` + twice the
/// clearance wide, between regions of another net. `None`: no copper there.
fn strip_width(kind: Strip, neck: Coord, arc: Coord, w: Coord, via: bool) -> Option<Coord> {
    let cl = 10 * MIL;
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(
        Point::new(-200 * MIL, -300 * MIL),
        Point::new(800 * MIL, 300 * MIL),
    ));
    let (gnd, sig) = (b.net("GND"), b.net("S"));
    let gap = RuleKind::Clearance { gap: cl };
    b.add_rule("all", 1, Scope::All, Scope::All, gap);
    let layer = Layer::Copper(0);
    let (len, y) = (420 * MIL, w + 2 * cl);
    let mut wall = |c: Contour| {
        b.add_region(
            layer,
            tr_model::Shape::new(c),
            RegionKind::Copper,
            Some(sig),
        );
    };
    wall(rect(-50 * MIL, -60 * MIL, len + 50 * MIL, 0));
    wall(rect(-50 * MIL, y, len + 50 * MIL, y + 60 * MIL));
    if kind != Strip::Bridge {
        wall(rect(-50 * MIL, -60 * MIL, 0, y + 60 * MIL));
    }
    if kind == Strip::Piece {
        wall(rect(len, -60 * MIL, len + 50 * MIL, y + 60 * MIL));
    }
    if via {
        b.add_via(Point::new(100 * MIL, y / 2), w * 3 / 4, w / 3, Some(gnd));
    }
    let zone = rect(-180 * MIL, -280 * MIL, 780 * MIL, 280 * MIL);
    let id = b.add_polygon("G", layer, zone, Some(gnd), direct(neck, arc));
    let rule = ModelClearance::new(b.board());
    let fill = pour_polygon(&from_model(b.board()), b.board(), id, &rule)?;
    let cut = FillCells::of_model_fill(&fill, UM).window(BBox {
        min: Pt::new(200 * MIL, 0),
        max: Pt::new(210 * MIL, y),
    });
    let a = boolean::area(&cut);
    (a > 0.0).then(|| (a / (10 * MIL) as f64).round() as Coord)
}

#[test]
fn a_strip_stays_from_the_neck_width_up_and_vanishes_whole_below_it() {
    for neck in [5 * MIL, 10 * MIL, 20 * MIL] {
        for arc in [MIL / 20, MIL / 2, 2 * MIL] {
            for kind in [Strip::Piece, Strip::DeadEnd, Strip::Bridge] {
                for via in [false, true] {
                    // the copper the clearances leave, without Remove Necks
                    let w = neck + 5 * UM;
                    let free = strip_width(kind, 0, arc, w, via).expect("the channel holds copper");
                    let at = |width: Coord| strip_width(kind, neck, arc, w + width - free, via);
                    let ctx = format!("{kind:?} neck {neck} arc {arc} via {via}");
                    assert_eq!(
                        at(neck - 50 * NM),
                        None,
                        "{ctx}: 50 nm below the neck width"
                    );
                    for over in [10 * NM, UM] {
                        let got = at(neck + over).unwrap_or_else(|| panic!("{ctx}: vanished"));
                        assert!((got - neck - over).abs() <= 2 * NM, "{ctx}: {got} wide");
                    }
                }
            }
        }
    }
}

/// Radius of the largest disk in a polygon with holes: grid cells split
/// where they may still beat the best distance to the edges.
fn largest_disk(rings: &[Vec<boolean::IP>]) -> f64 {
    let rings: Vec<Vec<[f64; 2]>> = rings
        .iter()
        .map(|r| {
            r.iter()
                .map(|p| boolean::pt(*p))
                .map(|p| [p.x as f64, p.y as f64])
                .collect()
        })
        .collect();
    let edges: Vec<_> = rings
        .iter()
        .flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()])))
        .collect();
    let depth = |p: [f64; 2]| {
        let (mut inside, mut d2) = (false, f64::INFINITY);
        for &(a, b) in &edges {
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
            {
                inside = !inside;
            }
            let (ux, uy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = ux * ux + uy * uy;
            let t = if l2 > 0.0 {
                (((p[0] - a[0]) * ux + (p[1] - a[1]) * uy) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            d2 = d2.min((a[0] + t * ux - p[0]).powi(2) + (a[1] + t * uy - p[1]).powi(2));
        }
        if inside {
            d2.sqrt()
        } else {
            -d2.sqrt()
        }
    };
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in &rings[0] {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let half = (hi[0] - lo[0]).max(hi[1] - lo[1]) / 2.0;
    let mut cells = vec![([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], half)];
    let mut best = 0f64;
    while let Some((c, s)) = cells.pop() {
        let d = depth(c);
        best = best.max(d);
        if d + s * std::f64::consts::SQRT_2 > best + NM as f64 {
            let q = s / 2.0;
            for (sx, sy) in [(-q, -q), (-q, q), (q, -q), (q, q)] {
                cells.push(([c[0] + sx, c[1] + sy], q));
            }
        }
    }
    best
}

struct Rng(u64);

impl Rng {
    fn range(&mut self, a: i64, b: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        a + (self.0 % (b - a + 1) as u64) as i64
    }
}

/// A 14 × 14 mm board full of other-net copper with 40 same-net vias on
/// thermal reliefs; the seed also picks the neck width and the tolerance.
fn dense_board(seed: u64) -> (BoardBuilder, PolygonId) {
    dense_board_with(seed, 40, true)
}

/// [`dense_board`] with `vias` same-net vias; `remove_dead`: islands go.
fn dense_board_with(seed: u64, vias: usize, remove_dead: bool) -> (BoardBuilder, PolygonId) {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let neck = [100, 150, 250][(seed % 3) as usize] * UM;
    let tol = [127 * UM / 10, 5 * UM, 25 * UM][(seed / 3 % 3) as usize];
    let layer = Layer::Copper(0);
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(14 * MM, 14 * MM)));
    let (gnd, sig) = (b.net("GND"), Some(b.net("S")));
    let gap = RuleKind::Clearance {
        gap: r.range(100, 250) * UM,
    };
    b.add_rule("all", 1, Scope::All, Scope::All, gap);
    for _ in 0..70 {
        let q = Point::new(r.range(1000, 13000) * UM, r.range(1000, 13000) * UM);
        match r.range(0, 3) {
            0 => {
                b.add_via(q, r.range(400, 900) * UM, 200 * UM, sig);
            }
            1 => {
                let dx = r.range(-2500, 2500) * UM;
                let e = Point::new(q.x + dx, q.y + r.range(-2500, 2500) * UM);
                b.add_track(layer, q, e, r.range(100, 400) * UM, sig);
            }
            2 => {
                let from = r.range(0, 359) as f64;
                let radius = r.range(300, 2500) * UM;
                let to = from + r.range(30, 300) as f64;
                b.add_arc(layer, q, radius, from, to, r.range(100, 300) * UM, sig);
            }
            _ => {
                let w = r.range(300, 1500) * UM;
                let shape = PadShape::rect(w, r.range(300, 1500) * UM);
                let pad = b.add_smd_pad(None, "1", q, layer, shape, sig);
                b.pad_mut(pad).unwrap().rotation = r.range(0, 359) as f64;
            }
        }
    }
    for _ in 0..vias {
        let q = Point::new(r.range(1000, 13000) * UM, r.range(1000, 13000) * UM);
        b.add_via(q, 500 * UM, 250 * UM, Some(gnd));
    }
    let settings = PourSettings {
        min_neck: neck,
        arc_tolerance: tol,
        remove_dead_copper: remove_dead,
        ..PourSettings::default()
    };
    let zone = rect(MM / 2, MM / 2, 27 * MM / 2, 27 * MM / 2);
    let id = b.add_polygon("G", layer, zone, Some(gnd), settings);
    (b, id)
}

/// Seeds whose pour left scraps 0.20–0.24 mm wide at a 0.25 mm neck width
/// (2, 14, 20, 29, 41, 122, 425, 527) or a lobe on larger copper (500).
#[test]
fn every_small_piece_of_a_dense_pour_is_as_wide_as_the_neck_width() {
    let seeds = [2, 14, 20, 29, 41, 122, 425, 500, 527];
    let small = tr_geom::tiled::par_map(seeds.len(), |i| {
        let seed = seeds[i];
        let (b, id) = dense_board(seed);
        let g = from_model(b.board());
        let fill = pour_polygon(&g, b.board(), id, &ModelClearance::new(b.board())).unwrap();
        let opts = pour_opts(b.board(), b.board().polygon(id).unwrap());
        let (h, tol) = (opts.min_width / 2, opts.tol);
        let cells = FillCells::of_model_fill(&fill, tol);
        let copper = cells.window(cells.bbox().unwrap());
        let mut small = 0;
        for piece in &copper {
            let bb = BBox::of_points(&piece[0].iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>());
            if (bb.max.x - bb.min.x).max(bb.max.y - bb.min.y) > THIN_PIECE_SPAN * h {
                continue;
            }
            small += 1;
            let r = largest_disk(piece);
            assert!(
                r >= (h - 10 * NM) as f64,
                "seed {seed}: a piece at {:?} is only {:.1} µm wide, neck width {} µm",
                bb.min,
                2.0 * r / UM as f64,
                2 * h / UM
            );
        }
        let lobes = neck_sites(&copper, 2 * (h + tol), tol);
        assert!(lobes.is_empty(), "seed {seed}: {lobes:?}");
        small
    });
    // the scraps that are wide enough stay
    assert!(small.iter().sum::<usize>() >= 10, "{small:?}");
}

/// Q-433: a pour in tiles is the pour in one go, whatever the tile size. The
/// flat cut of a tip beside a round clearance depended on where a tile had
/// clipped the copper: scraps up to 0.1 mm wide and 0.3 mm long stayed (or
/// went) in the tiles only. Boards found by a sweep of seeds 1–1500 with and
/// without the vias, at tiles of 1, 2, 5, 8.33 and 12.5 mm; what is left
/// there is one difference 3 µm wide at a rounded corner (seed 1002).
#[test]
fn a_dense_pour_in_tiles_has_no_scrap_the_whole_pour_has_not() {
    let cases = [
        (138, 40, 1000),
        (348, 40, 1000),
        (573, 40, 1000),
        (1068, 40, 1000),
        (1077, 40, 1000),
        (1068, 40, 12_500),
        (374, 0, 1000),
        (474, 0, 1000),
        (1261, 0, 1000),
    ];
    let wrong = tr_geom::tiled::par_map(cases.len(), |i| {
        let (seed, vias, tile) = cases[i];
        let (b, id) = dense_board_with(seed, vias, false);
        let at = tiles_differ(&b, id, tile * UM);
        (!at.is_empty()).then(|| format!("seed {seed}, {vias} vias, tile {tile} µm: {at:?}"))
    });
    let wrong: Vec<_> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The difference between a pour in tiles and in one go, wider than 4 µm.
fn tiles_differ(b: &BoardBuilder, id: PolygonId, tile: Coord) -> Vec<BBox> {
    let (g, rule) = (from_model(b.board()), ModelClearance::new(b.board()));
    let p = b.board().polygon(id).unwrap();
    let opts = pour_opts(b.board(), p);
    let zone = zone_of(b.board(), p, opts.tol);
    let whole = tr_geom::pour::pour(&g, 0, p.net, &zone, &rule, &opts).copper;
    let tiled = TiledPour::new(&g, 0, p.net, &zone, &rule, &opts, tile).merged();
    let differ = boolean::xor(&whole, &tiled);
    let wide = boolean::offset(&differ, -2 * UM, boolean::Join::Miter(0.5));
    boolean::shape_bboxes(&wide)
}

/// Q-433, the review's boards 1665, 2069 and 1071 cut down to the objects that matter. Three more places where rounding
/// decided about the flat cut of a tip: an opened edge drifting 0.5 µm off the copper edge it follows, a strip exactly
/// the neck width wide, and a regrowth vertex touching the copper between two arcs.
#[test]
fn a_flat_cut_does_not_hang_on_the_rounding_of_a_tile() {
    let layer = Layer::Copper(0);
    let at = |(x, y): (i64, i64)| Point::new(x * UM, y * UM);
    let start = |size: i64, gap: i64| {
        let mut b = Board::builder(2, 1600 * UM);
        b.outline_rect(Rect::new(Point::new(0, 0), at((size, size))));
        let nets = (b.net("GND"), Some(b.net("S")));
        let gap = RuleKind::Clearance { gap };
        b.add_rule("all", 1, Scope::All, Scope::All, gap);
        (b, nets.0, nets.1)
    };
    let pour = |b: &mut BoardBuilder, gnd, zone: &[(i64, i64)], tol: Coord| {
        let settings = PourSettings {
            min_neck: 254 * UM,
            arc_tolerance: tol,
            remove_dead_copper: false,
            ..PourSettings::default()
        };
        let zone = Contour::from_points(zone.iter().map(|p| at(*p)));
        b.add_polygon("G", layer, zone, Some(gnd), settings)
    };

    let (mut b, gnd, sig) = start(16_000, 152_777 * NM);
    for (from, to) in [
        ((8980, 13820), (8000, 12840)),
        ((8000, 12840), (6160, 12840)),
        ((6160, 12840), (3950, 12840)),
    ] {
        b.add_track(layer, at(from), at(to), 150 * UM, sig);
    }
    let shape = PadShape::rect(1080 * UM, 324 * UM);
    let pad = b.add_smd_pad(None, "1", at((4240, 11900)), layer, shape, sig);
    b.pad_mut(pad).unwrap().rotation = 45.0;
    let zone = [(500, 500), (15500, 500), (15500, 15500), (500, 15500)];
    let id = pour(&mut b, gnd, &zone, UM);
    for tile in [1000, 3300, 6250] {
        assert_eq!(tiles_differ(&b, id, tile * UM), [], "drift, {tile} µm");
    }

    let (mut b, gnd, sig) = start(10_000, 300 * UM);
    b.add_via(at((3760, 907)), 500 * UM, 250 * UM, Some(gnd));
    b.add_arc(
        layer,
        at((3320, 3110)),
        2075 * UM,
        344.0,
        546.0,
        333 * UM,
        sig,
    );
    for (from, to, width) in [
        ((5740, 1750), (3770, 1750), 300),
        ((3770, 1750), (2420, 1750), 300),
        ((1080, 4520), (-290, 3150), 150),
    ] {
        b.add_track(layer, at(from), at(to), width * UM, sig);
    }
    let zone = [
        (500, 1000),
        (4000, 500),
        (9500, 2000),
        (9000, 9500),
        (5000, 7000),
        (500, 8500),
    ];
    let id = pour(&mut b, gnd, &zone, 127 * UM / 10);
    for tile in [1000, 2500] {
        assert_eq!(tiles_differ(&b, id, tile * UM), [], "strip, {tile} µm");
    }

    let (mut b, gnd, _) = start(9000, 300 * UM);
    b.add_via(at((8045, 3362)), 500 * UM, 250 * UM, Some(gnd));
    let zone = [
        (500, 1000),
        (3600, 500),
        (8500, 1800),
        (8000, 8500),
        (4500, 6300),
        (500, 7500),
    ];
    let id = pour(&mut b, gnd, &zone, 127 * UM / 10);
    assert_eq!(tiles_differ(&b, id, MM), [], "touch");
}

/// Equilateral triangles at neck width 15 mil, tips cut flat at their 15 mil
/// chords: the chords stand h from the centre at a side of 2h·(√3 + 1)·√3/2 =
/// 0.9014 mm. Smaller ones go, larger ones stay, at every tolerance.
#[test]
fn a_triangle_goes_when_its_tip_cuts_leave_it_narrower_than_the_neck_width() {
    let h = 15 * MIL / 2;
    for tol in [UM, 5 * UM, 25 * UM] {
        for (side, stays) in [(850, false), (890, false), (900, false), (903, true)] {
            let s = side * UM;
            let height = (s as f64 * 3f64.sqrt() / 2.0) as Coord;
            let ring = [(0, 0), (s, 0), (s / 2, height)];
            let tri = vec![vec![ring
                .iter()
                .map(|&(x, y)| boolean::ip(Pt::new(x, y)))
                .collect::<Vec<_>>()]];
            let erosion = tr_geom::model::NECK_EROSION;
            let (kept, cuts) = remove_necks_cuts(&tri, h, tol, None, erosion, true);
            let kept = drop_thin_pieces(kept, h, tol, None);
            let out = full_width_pieces(kept, &tri, &cuts, h, tol, None);
            assert_eq!(!out.is_empty(), stays, "side {side} µm, tolerance {tol}");
        }
    }
}

#[test]
fn an_absurd_neck_width_or_arc_approximation_pours_without_a_panic() {
    let huge = [100 * MM, 10_000 * MM, Coord::MAX / 4, Coord::MAX];
    let normal = (10 * MIL, MIL / 2);
    let cases = huge
        .iter()
        .flat_map(|&v| [(v, normal.1), (normal.0, v), (v, v)]);
    for (neck, arc) in cases {
        let (mut b, id) = dense_board(1);
        let p = b.polygon_mut(id).unwrap();
        (p.settings.min_neck, p.settings.arc_tolerance) = (neck, arc);
        let g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        let _ = pour_polygon(&g, b.board(), id, &rule);
        let _ = tr_geom::neck::polygon_necks(b.board().polygon(id).unwrap(), 0);
    }
}

/// Q-432 (second review): the tile margins are a few neck widths, so an absurd neck width took the tile windows out
/// of the coordinate range, already on a board of 75 mm. What is left is the same with and without tiles.
#[test]
fn an_absurd_neck_width_pours_in_tiles_on_a_large_board() {
    let hatched = PourFill::Hatched {
        track_width: MM,
        grid: 5 * MM,
        hatch_45: true,
        lines: HatchLines::Both,
    };
    for (size, neck, arc, fill) in [
        (150 * MM, 100 * MM, MIL / 2, PourFill::Solid),
        (150 * MM, Coord::MAX, MIL / 2, PourFill::Solid),
        (150 * MM, Coord::MAX, Coord::MAX, hatched),
        (600 * MM, 10 * MIL, Coord::MAX, PourFill::Solid),
        (600 * MM, Coord::MAX, Coord::MAX, PourFill::Solid),
    ] {
        let mut b = Board::builder(2, 1600 * UM);
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(size, size)));
        let (gnd, other) = (b.net("GND"), b.net("S"));
        let at = Point::new(size / 2, size / 2);
        b.add_via(at, 600 * UM, 300 * UM, Some(gnd));
        let settings = PourSettings {
            fill,
            ..direct(neck, arc)
        };
        // a large area of another net is clipped to the window too
        let first = rect(MM, MM, size / 5, size / 5);
        b.add_polygon("Q", Layer::Copper(0), first, Some(other), direct(0, 0));
        let area = rect(MM, MM, size - MM, size - MM);
        let id = b.add_polygon("P", Layer::Copper(0), area, Some(gnd), settings);
        b.polygon_mut(id).unwrap().settings.priority = 1;
        let _ = b.take_changes();
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(size / 5);
        cache.pour_all(&mut g, &mut b, &rule);
        cache.merge_fills(&mut g, &mut b);
        let copper = |fill: &Option<Vec<Shape>>| -> f64 {
            let cells = FillCells::of_model_fill(fill.as_deref().unwrap_or_default(), UM);
            cells
                .bbox()
                .map_or(0.0, |bb| boolean::area(&cells.window(bb)))
        };
        let tiled = copper(&b.board().polygon(id).unwrap().fill);
        let whole = copper(&pour_polygon(&g, b.board(), id, &rule));
        let mm2 = (MM * MM) as f64;
        let what = format!("board {size}, neck {neck}, arc {arc}");
        assert!((tiled - whole).abs() < mm2, "{what}: {tiled} / {whole}");
        assert_eq!(tiled > 0.0, neck != Coord::MAX || size > 250 * MM, "{what}");
    }
}

/// Q-432 (second review): the arc tolerance of the public function has a lower bound; 0 and less do not panic.
#[test]
fn a_piece_regrows_with_any_arc_tolerance() {
    let h = 5 * MIL;
    let square = |half: Coord| tr_geom::pour::rect_shapes(BBox::around(Pt::new(0, 0), half, half));
    let (pour, scrap) = (square(h + UM), square(h - UM));
    let full = |tol: Coord| {
        let out = full_width_pieces(scrap.clone(), &pour, &Vec::new(), h, tol, None);
        boolean::area(&out)
    };
    let want = full(NM);
    assert!(want > boolean::area(&scrap));
    for tol in [0, -1, -MM, Coord::MIN] {
        assert_eq!(full(tol), want, "tolerance {tol}");
    }
}
