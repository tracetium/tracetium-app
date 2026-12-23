//! Probe P1d's `Keep` answer on the check side (run 55, DESIGN.md §7b
//! addendum 15): every whole piece the pour's neck removal leaves thinner
//! than the min width – a small acute piece whose tips were cut flat – is
//! recognised by `neck::is_flat_cut_piece`, so a fill poured under `Keep`
//! (`model::THIN_PIECES`) checks clean; slivers and small pieces a `2h` disk
//! never fitted in stay neck findings.

use tr_geom::boolean::{ip, Shapes};
use tr_geom::neck::{
    is_flat_cut_piece, neck_sites, THIN_PIECE_MIN_AREA, THIN_PIECE_MIN_FILL, THIN_PIECE_MIN_SIDE,
};
use tr_geom::pour::{remove_necks, THIN_PIECE_SPAN};
use tr_geom::shape::{Coord, Pt, MM, UM};

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

struct Lcg(u64);
impl Lcg {
    fn f(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A random triangle (angles ≥ 12°) or convex quadrilateral whose inradius
/// (triangle) / inscribed-disk scale is 0.9–1.7 h, randomly rotated, at `c`.
fn random_piece(r: &mut Lcg, h: f64, c: (f64, f64)) -> Shapes {
    let quad = r.f() < 0.3;
    let n = if quad { 4 } else { 3 };
    // directions of the n outward normals: random gaps ≥ 25° (triangle
    // angles = π − gap ≥ … ; gaps < 180° keep it bounded)
    let mut gaps: Vec<f64>;
    loop {
        gaps = (0..n).map(|_| 0.2 + r.f()).collect();
        let s: f64 = gaps.iter().sum();
        gaps.iter_mut()
            .for_each(|g| *g *= 2.0 * std::f64::consts::PI / s);
        if gaps
            .iter()
            .all(|g| *g < std::f64::consts::PI - 0.21 && *g > 0.44)
        {
            break;
        }
    }
    let rot = r.f() * 2.0 * std::f64::consts::PI;
    let mut a = rot;
    let mut normals = Vec::new();
    for g in &gaps {
        normals.push(a);
        a += g;
    }
    // tangent lines at distance d_i from the centre (a disk of radius
    // min d fits); quads get one line a bit farther
    let base = h * (0.9 + 0.8 * r.f());
    let d: Vec<f64> = (0..n)
        .map(|i| {
            if quad && i == 0 {
                base * (1.0 + 0.5 * r.f())
            } else {
                base
            }
        })
        .collect();
    let mut pts = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        let (a1, a2) = (normals[i], normals[j]);
        // intersection of x·n1 = d1 and x·n2 = d2
        let (c1, s1, c2, s2) = (a1.cos(), a1.sin(), a2.cos(), a2.sin());
        let det = c1 * s2 - s1 * c2;
        let x = (d[i] * s2 - d[j] * s1) / det;
        let y = (c1 * d[j] - c2 * d[i]) / det;
        pts.push(ip(Pt::new(
            (c.0 + x).round() as Coord,
            (c.1 + y).round() as Coord,
        )));
    }
    vec![vec![pts]]
}

/// Sweep: random small triangles / quads near the disk size at the four
/// corpus widths. Every whole thin piece the neck removal leaves is exempt;
/// the exemption's bounds keep a margin to the worst piece seen.
#[test]
fn every_flat_cut_piece_is_exempt() {
    let mut r = Lcg(0x5eed_0055);
    let tol = 5 * UM;
    let (mut seen, mut min_t, mut min_side, mut min_area, mut max_span, mut min_fill) =
        (0usize, f64::MAX, f64::MAX, f64::MAX, 0f64, f64::MAX);
    for case in 0..3000 {
        let w: Coord = [127, 203, 254, 381][case % 4] * UM;
        let h = w / 2;
        let hf = h as f64;
        let piece = random_piece(&mut r, hf, (5.0 * MM as f64, 5.0 * MM as f64));
        let out = remove_necks(&piece, h, tol, None);
        for s in neck_sites(&out, w, tol) {
            assert_eq!(
                s.contacts, 0,
                "case {case}: a lone piece has whole-piece sites only"
            );
            seen += 1;
            let (bw, bh) = (
                (s.bbox.max.x - s.bbox.min.x) as f64,
                (s.bbox.max.y - s.bbox.min.y) as f64,
            );
            min_t = min_t.min(s.thickness as f64 / hf);
            min_side = min_side.min(bw.min(bh) / hf);
            min_area = min_area.min(s.area / (hf * hf));
            max_span = max_span.max(bw.max(bh) / hf);
            min_fill = min_fill.min(s.area / (bw * bh));
            assert!(
                is_flat_cut_piece(&s, w),
                "case {case} (w {w}): thin piece not exempt: {s:?}"
            );
        }
    }
    println!(
        "P1d Keep: {seen} thin pieces; min thickness {min_t:.3} h, min bbox side {min_side:.3} h, min area {min_area:.3} h², min fill {min_fill:.3}, max span {max_span:.3} h"
    );
    assert!(seen >= 30, "the sweep must make thin pieces ({seen})");
    assert!(
        min_area >= 1.1 * THIN_PIECE_MIN_AREA,
        "area bound has no margin: {min_area}"
    );
    assert!(
        min_side >= 1.1 * THIN_PIECE_MIN_SIDE,
        "side bound has no margin: {min_side}"
    );
    assert!(
        min_fill >= 1.1 * THIN_PIECE_MIN_FILL,
        "fill bound has no margin: {min_fill}"
    );
    assert!(
        max_span <= 0.8 * THIN_PIECE_SPAN as f64,
        "span bound has no margin: {max_span}"
    );
}

/// Small pieces no `2h` disk ever fitted in stay findings: a sliver
/// 0.1 × 0.8 mm (also at 45°), a 0.12 mm square, a thin triangle; a 1.8 h bar wider than the
/// span stays one too.
#[test]
fn slivers_are_not_exempt() {
    let w = 15 * MIL;
    let h = w / 2;
    let tol = 5 * UM;
    let rect = |x0: Coord, y0: Coord, dx: Coord, dy: Coord| -> Shapes {
        vec![vec![[
            (x0, y0),
            (x0 + dx, y0),
            (x0 + dx, y0 + dy),
            (x0, y0 + dy),
        ]
        .iter()
        .map(|&(x, y)| ip(Pt::new(x, y)))
        .collect()]]
    };
    let cases: Vec<(&str, Shapes)> = vec![
        ("sliver 0.1 x 0.8 mm", rect(0, 0, 100 * UM, 800 * UM)),
        ("square 0.12 mm", rect(0, 0, 120 * UM, 120 * UM)),
        (
            "diagonal sliver 0.1 x 0.8 mm",
            vec![vec![[
                (0, 0),
                (71 * UM, -71 * UM),
                (637 * UM, 495 * UM),
                (566 * UM, 566 * UM),
            ]
            .iter()
            .map(|&(x, y)| ip(Pt::new(x, y)))
            .collect()]],
        ),
        (
            "thin triangle",
            vec![vec![[(0, 0), (MM, 0), (MM / 2, 150 * UM)]
                .iter()
                .map(|&(x, y)| ip(Pt::new(x, y)))
                .collect()]],
        ),
        (
            "bar 1.8 h x 7 h",
            rect(0, 0, (THIN_PIECE_SPAN + 1) * h, 18 * h / 10),
        ),
    ];
    for (name, x) in cases {
        let sites = neck_sites(&x, w, tol);
        assert!(!sites.is_empty(), "{name}: thinner than the width");
        assert!(
            sites.iter().all(|s| !is_flat_cut_piece(s, w)),
            "{name}: exempt: {sites:?}"
        );
    }
}

/// The check side on a model board: a stored GND fill holding the probe-P1d
/// hexagon (a 0.85 mm triangle after neck removal at 15 mil) and a large
/// rectangle checks clean under `Keep`; a 0.1 mm sliver added to the fill
/// is a neck finding there. The sites themselves are all still listed.
#[test]
fn stored_fill_with_flat_cut_piece_checks_clean() {
    use tr_geom::check::{check_all, CheckOpts, FindingKind};
    use tr_geom::model::{from_model, gid, PourCache};
    use tr_model::{Board, Contour, Layer, Point, PourSettings, Rect};
    // RefEDA drops such pieces (probe P1d, run 59: `Drop`); a stored fill
    // that still holds one is then a neck finding like any other site
    let keep = tr_geom::model::THIN_PIECES == tr_geom::pour::ThinPieces::Keep;
    let w = 15 * MIL;
    let tol = 5 * UM;
    let side = 0.85;
    let mmf = |v: f64| (v * MM as f64).round() as Coord;
    let ht = side * 3f64.sqrt() / 2.0;
    let x0 = 2.0;
    let tri: Shapes = vec![vec![[
        (mmf(x0), mmf(2.0)),
        (mmf(x0 + side), mmf(2.0)),
        (mmf(x0 + side / 2.0), mmf(2.0 + ht)),
    ]
    .iter()
    .map(|&(x, y)| ip(Pt::new(x, y)))
    .collect()]];
    let hex = remove_necks(&tri, w / 2, tol, None);
    assert_eq!(hex.len(), 1);
    let to_model = |x: &Shapes| -> Vec<tr_model::Shape> {
        x.iter()
            .map(|piece| {
                let ring = |r: &Vec<tr_geom::boolean::IP>| {
                    Contour::from_points(r.iter().map(|p| {
                        let q = tr_geom::boolean::pt(*p);
                        Point::new(q.x, q.y)
                    }))
                };
                let mut sh = tr_model::Shape::new(ring(&piece[0]));
                sh.holes = piece[1..].iter().map(ring).collect();
                sh
            })
            .collect()
    };
    let big = tr_model::Shape::new(Contour::rect(Rect::new(
        Point::new(5 * MM, MM),
        Point::new(15 * MM, 9 * MM),
    )));
    let sliver = tr_model::Shape::new(Contour::rect(Rect::new(
        Point::new(17 * MM, 2 * MM),
        Point::new(17 * MM + 100 * UM, 2 * MM + 800 * UM),
    )));
    let run = |with_sliver: bool| {
        let mut b = Board::builder(2, MM * 16 / 10);
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(20 * MM, 10 * MM)));
        let gnd = b.net("GND");
        let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(19 * MM, 9 * MM)));
        let settings = PourSettings {
            min_neck: w,
            ..PourSettings::default()
        };
        let poly = b.add_polygon("G", Layer::Copper(0), zone, Some(gnd), settings);
        let mut fill = to_model(&hex);
        fill.push(big.clone());
        if with_sliver {
            fill.push(sliver.clone());
        }
        b.polygon_mut(poly).unwrap().fill = Some(fill);
        let _ = b.take_changes();
        let g = from_model(b.board());
        let sites = tr_geom::neck::polygon_necks(b.board().polygon(poly).unwrap(), 0);
        let f = check_all(
            &g,
            b.board(),
            None::<&PourCache>,
            &CheckOpts {
                necks: true,
                ..CheckOpts::none()
            },
        );
        (poly, sites, f)
    };
    let (_, sites, f) = run(false);
    assert_eq!(sites.len(), 1, "the hexagon is a site: {sites:?}");
    assert!(is_flat_cut_piece(&sites[0], w));
    if keep {
        assert!(
            f.is_empty(),
            "Keep: no neck finding for the flat-cut piece: {f:#?}"
        );
    } else {
        assert_eq!(
            f.len(),
            1,
            "Drop: the flat-cut piece is a neck finding: {f:#?}"
        );
        assert_eq!(f[0].kind, FindingKind::Neck);
        assert!(f[0].at.x < 5 * MM, "at the hexagon: {:?}", f[0].at);
    }
    let (poly, sites, f) = run(true);
    assert_eq!(sites.len(), 2, "{sites:?}");
    assert_eq!(f.len(), 1, "{f:#?}");
    assert_eq!(
        (f[0].kind, f[0].objs.clone()),
        (FindingKind::Neck, vec![gid(poly)])
    );
    if keep {
        assert!(
            f[0].at.x >= 17 * MM && f[0].at.x <= 17 * MM + 100 * UM,
            "at the sliver: {:?}",
            f[0].at
        );
    }
}
