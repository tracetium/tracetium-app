//! Pad shapes written by the fabrication set read back to the same outline on copper, solder mask and paste:
//! octagon, rounded rectangle, chamfered (some / all corners), a custom L-shaped pad and a custom donut (ring with a
//! hole), each also rotated. The written outline (flashes of the aperture at the pad, plus any region drawn there)
//! is sampled on a 10 µm grid and compared with the model shape: copper = the shape, mask = the shape grown by the
//! pad's manual mask expansion, paste = the shape shrunk by its manual (negative) paste expansion.

use tr_io_gerber::{read_gerber, GShape, Image};
use tr_model::units::UNITS_PER_MM;
use tr_model::{
    mm, ArcEdge, Contour, Expansion, Layer, PadShape, PadShapeKind, Point, Shape, Side, Vertex,
};
use tr_out::gerber::GerberOptions;

/// Mask expansion (grow) and paste expansion (shrink) every pad gets.
const MASK_MM: f64 = 0.1;
const PASTE_MM: f64 = -0.05;
/// Sampling step of the outline comparison.
const STEP: f64 = 0.01 * UNITS_PER_MM as f64;

/// One written object near a pad, board units: a polygon or a stroke (segment drawn with a round aperture of
/// radius `r`), dark or clear.
enum Part {
    /// A flash: the object's polarity and the aperture's polygons (exposure on / off inside the aperture only).
    Flash(bool, Vec<(bool, Vec<(f64, f64)>)>),
    Poly(bool, Vec<(f64, f64)>),
    Stroke(bool, (f64, f64), (f64, f64), f64),
}

/// A sampled region: ordered parts; a point is covered when the last part containing it is dark (Gerber exposure
/// order).
type Polys = Vec<Part>;

struct Case {
    name: &'static str,
    shape: PadShape,
    rotation: f64,
    /// Expected outline relative to the pad centre, unrotated, board units (outer contour + holes).
    outer: Vec<(f64, f64)>,
    holes: Vec<Vec<(f64, f64)>>,
    corners: usize,
}

fn u(v: f64) -> f64 {
    v * UNITS_PER_MM as f64
}

fn simple(kind: PadShapeKind, w: f64, h: f64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mm(w),
        size_y: mm(h),
        offset: Point::ORIGIN,
    }
}

fn circle_pts(r: f64, n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            (r * t.cos(), r * t.sin())
        })
        .collect()
}

/// Rectangle `w` × `h` (mm) with each corner (TL, TR, BL, BR) cut by `cut` (mm) when its bit is set.
fn chamfer_pts(w: f64, h: f64, cut: f64, corners: u8) -> Vec<(f64, f64)> {
    let (x, y) = (u(w) / 2.0, u(h) / 2.0);
    let c = u(cut);
    let mut v = Vec::new();
    // counter-clockwise from bottom-left
    if corners & 4 != 0 {
        v.push((-x, -y + c));
        v.push((-x + c, -y));
    } else {
        v.push((-x, -y));
    }
    if corners & 8 != 0 {
        v.push((x - c, -y));
        v.push((x, -y + c));
    } else {
        v.push((x, -y));
    }
    if corners & 2 != 0 {
        v.push((x, y - c));
        v.push((x - c, y));
    } else {
        v.push((x, y));
    }
    if corners & 1 != 0 {
        v.push((-x + c, y));
        v.push((-x, y - c));
    } else {
        v.push((-x, y));
    }
    v
}

fn round_rect_pts(w: f64, h: f64, r: f64) -> Vec<(f64, f64)> {
    let (x, y, r) = (u(w) / 2.0 - u(r), u(h) / 2.0 - u(r), u(r));
    let mut v = Vec::new();
    for (k, (cx, cy)) in [(x, y), (-x, y), (-x, -y), (x, -y)].into_iter().enumerate() {
        for i in 0..=32 {
            let t = (k as f64 * 90.0 + 90.0 * i as f64 / 32.0).to_radians();
            v.push((cx + r * t.cos(), cy + r * t.sin()));
        }
    }
    v
}

fn custom(pts_mm: &[(f64, f64)], holes: Vec<Contour>) -> PadShape {
    PadShape::Custom {
        shape: Shape {
            outer: Contour::from_points(pts_mm.iter().map(|&(x, y)| Point::mm(x, y))),
            holes,
        },
    }
}

fn cases() -> Vec<Case> {
    let oct = |w: f64, h: f64| chamfer_pts(w, h, 0.292_893_218_813_452_5 * w.min(h), 15);
    let l_mm = [
        (-1.0, -1.0),
        (1.0, -1.0),
        (1.0, -0.3),
        (-0.3, -0.3),
        (-0.3, 1.0),
        (-1.0, 1.0),
    ];
    let l_pts: Vec<(f64, f64)> = l_mm.iter().map(|&(x, y)| (u(x), u(y))).collect();
    let ring_hole = Contour {
        vertices: vec![
            Vertex {
                p: Point::mm(0.4, 0.0),
                arc: Some(ArcEdge {
                    center: Point::ORIGIN,
                    ccw: false,
                }),
            },
            Vertex {
                p: Point::mm(-0.4, 0.0),
                arc: Some(ArcEdge {
                    center: Point::ORIGIN,
                    ccw: false,
                }),
            },
        ],
    };
    let ring = PadShape::Custom {
        shape: Shape {
            outer: Contour::circle(Point::ORIGIN, mm(1.0)),
            holes: vec![ring_hole],
        },
    };
    vec![
        Case {
            name: "octagon square",
            shape: simple(PadShapeKind::Octagon, 2.0, 2.0),
            rotation: 0.0,
            outer: oct(2.0, 2.0),
            holes: vec![],
            corners: 8,
        },
        Case {
            name: "octagon oblong rotated",
            shape: simple(PadShapeKind::Octagon, 3.0, 1.6),
            rotation: 30.0,
            outer: oct(3.0, 1.6),
            holes: vec![],
            corners: 8,
        },
        Case {
            name: "rounded rect 50 %",
            shape: simple(PadShapeKind::RoundedRect { radius_pct: 50 }, 2.4, 1.2),
            rotation: 0.0,
            outer: round_rect_pts(2.4, 1.2, 0.3),
            holes: vec![],
            corners: 0,
        },
        Case {
            name: "rounded rect 25 % rotated",
            shape: simple(PadShapeKind::RoundedRect { radius_pct: 25 }, 1.6, 1.6),
            rotation: 45.0,
            outer: round_rect_pts(1.6, 1.6, 0.2),
            holes: vec![],
            corners: 0,
        },
        Case {
            name: "chamfered two corners",
            shape: simple(
                PadShapeKind::Chamfered {
                    chamfer_pct: 40,
                    corners: 0b1001,
                },
                2.0,
                1.4,
            ),
            rotation: 0.0,
            outer: chamfer_pts(2.0, 1.4, 0.4 * 0.7, 0b1001),
            holes: vec![],
            corners: 6,
        },
        Case {
            name: "chamfered all corners rotated",
            shape: simple(
                PadShapeKind::Chamfered {
                    chamfer_pct: 30,
                    corners: 0b1111,
                },
                2.0,
                2.0,
            ),
            rotation: 30.0,
            outer: chamfer_pts(2.0, 2.0, 0.3, 0b1111),
            holes: vec![],
            corners: 8,
        },
        Case {
            name: "custom L",
            shape: custom(&l_mm, vec![]),
            rotation: 0.0,
            outer: l_pts.clone(),
            holes: vec![],
            corners: 6,
        },
        Case {
            name: "custom L rotated",
            shape: custom(&l_mm, vec![]),
            rotation: 30.0,
            outer: l_pts,
            holes: vec![],
            corners: 6,
        },
        Case {
            name: "custom donut",
            shape: ring,
            rotation: 0.0,
            outer: circle_pts(u(1.0), 720),
            holes: vec![circle_pts(u(0.4), 720)],
            corners: 0,
        },
    ]
}

fn pad_at(i: usize) -> Point {
    Point::mm(5.0 + 6.0 * i as f64, 5.0)
}

fn board(cases: &[Case]) -> tr_model::Board {
    let mut b = tr_model::Board::builder(2, mm(1.6));
    b.outline_rect(tr_model::Rect::new(
        Point::ORIGIN,
        Point::mm(10.0 + 6.0 * cases.len() as f64, 10.0),
    ));
    let n = b.net("P");
    let c = b.add_component("U1", "X", Point::mm(5.0, 5.0), 0.0, Side::Top);
    for (i, cs) in cases.iter().enumerate() {
        let id = b.add_smd_pad(
            Some(c),
            &format!("{}", i + 1),
            pad_at(i),
            Layer::Copper(0),
            cs.shape.clone(),
            Some(n),
        );
        let p = b.pad_mut(id).unwrap();
        p.rotation = cs.rotation;
        p.solder_mask = Expansion::Manual(mm(MASK_MM));
        p.paste_mask = Expansion::Manual(mm(PASTE_MM));
    }
    b.build()
}

fn inside(pt: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut c = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > pt.1) != (b.1 > pt.1) && pt.0 < (b.0 - a.0) * (pt.1 - a.1) / (b.1 - a.1) + a.0 {
            c = !c;
        }
        j = i;
    }
    c
}

fn seg_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0)
    };
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

fn covered(pt: (f64, f64), polys: &Polys) -> bool {
    let mut on = false;
    for part in polys {
        match part {
            Part::Flash(dark, ps) => {
                let mut hit = false;
                for (exp, p) in ps {
                    if p.len() >= 3 && inside(pt, p) {
                        hit = *exp;
                    }
                }
                if hit {
                    on = *dark;
                }
            }
            Part::Poly(dark, p) if p.len() >= 3 && inside(pt, p) => on = *dark,
            Part::Stroke(dark, a, b, r) if seg_dist(pt, *a, *b) <= *r => on = *dark,
            _ => {}
        }
    }
    on
}

/// The written outline near `at`: every flash within 0.5 mm of it, every region whose first point and every
/// round-aperture line whose start lies within 3 mm, in file order, absolute board units.
fn written(img: &Image, at: Point) -> (Polys, usize) {
    let tol = (UNITS_PER_MM / 2000) as f64; // 0.5 µm
    let near = |p: Point, r: f64| {
        let (dx, dy) = ((p.x - at.x) as f64, (p.y - at.y) as f64);
        (dx * dx + dy * dy).sqrt() <= u(r)
    };
    let mut out = Polys::new();
    let mut n = 0;
    for o in &img.objects {
        match &o.shape {
            GShape::Flash { ap, at: f } if near(*f, 0.5) => {
                n += 1;
                let ps = img.apertures[ap]
                    .polygons(tol)
                    .into_iter()
                    .map(|(d, poly)| {
                        let pts = poly
                            .iter()
                            .map(|&(x, y)| (x + f.x as f64, y + f.y as f64))
                            .collect();
                        (d, pts)
                    })
                    .collect();
                out.push(Part::Flash(o.dark, ps));
            }
            GShape::Region(c) if c.vertices.first().is_some_and(|v| near(v.p, 3.0)) => {
                n += 1;
                out.push(Part::Poly(
                    o.dark,
                    c.flatten(mm(0.0005))
                        .iter()
                        .map(|p| (p.x as f64, p.y as f64))
                        .collect(),
                ));
            }
            GShape::Line { ap, a, b } if near(*a, 3.0) => {
                let Some(d) = img.apertures[ap].circle_d() else {
                    continue;
                };
                n += 1;
                out.push(Part::Stroke(
                    o.dark,
                    (a.x as f64, a.y as f64),
                    (b.x as f64, b.y as f64),
                    d as f64 / 2.0,
                ));
            }
            _ => {}
        }
    }
    (out, n)
}

/// Compare the written outline with the expected shape grown by `grow` (board units, negative = shrink) on a grid.
/// Returns (mismatched cells, expected dark cells, allowed mismatches).
fn compare(cs: &Case, at: Point, grow: f64, got: &Polys) -> (usize, usize, usize) {
    let (s, c) = cs.rotation.to_radians().sin_cos();
    let place = |pts: &[(f64, f64)]| -> Vec<(f64, f64)> {
        pts.iter()
            .map(|&(x, y)| (at.x as f64 + x * c - y * s, at.y as f64 + x * s + y * c))
            .collect()
    };
    let outer = place(&cs.outer);
    let holes: Vec<Vec<(f64, f64)>> = cs.holes.iter().map(|h| place(h)).collect();
    let dist = |p: (f64, f64)| {
        let mut d = f64::MAX;
        for poly in std::iter::once(&outer).chain(holes.iter()) {
            for i in 0..poly.len() {
                d = d.min(seg_dist(p, poly[i], poly[(i + 1) % poly.len()]));
            }
        }
        d
    };
    let expect = |p: (f64, f64)| {
        let ins = inside(p, &outer) && !holes.iter().any(|h| inside(p, h));
        if grow > 0.0 {
            ins || dist(p) <= grow
        } else if grow < 0.0 {
            ins && dist(p) >= -grow
        } else {
            ins
        }
    };
    let r = outer
        .iter()
        .map(|&(x, y)| ((x - at.x as f64).powi(2) + (y - at.y as f64).powi(2)).sqrt())
        .fold(0.0, f64::max)
        + u(0.3);
    let n = (2.0 * r / STEP).ceil() as i64;
    let (mut bad, mut dark, mut edge) = (0usize, 0usize, 0usize);
    let mut prev_row: Vec<bool> = Vec::new();
    for iy in 0..n {
        let mut row = Vec::with_capacity(n as usize);
        for ix in 0..n {
            let p = (
                at.x as f64 - r + (ix as f64 + 0.5) * STEP,
                at.y as f64 - r + (iy as f64 + 0.5) * STEP,
            );
            let e = expect(p);
            let g = covered(p, got);
            if e {
                dark += 1;
            }
            if e != g {
                bad += 1;
            }
            if (ix > 0 && row[ix as usize - 1] != e) || (iy > 0 && prev_row[ix as usize] != e) {
                edge += 1;
            }
            row.push(e);
        }
        prev_row = row;
    }
    // sampling on the same points as the expected predicate: a correct outline differs only by its chord error and
    // (mask) by a mitred instead of a rounded corner; a quarter of the edge cells plus 0.5 % covers both
    let allowed = edge / 4 + dark / 200 + cs.corners * 25;
    (bad, dark, allowed)
}

#[test]
fn pad_shapes_read_back_to_the_same_outline_on_copper_mask_and_paste() {
    let cs = cases();
    let bd = board(&cs);
    let files = tr_out::fabrication_set(&bd, &GerberOptions::default());
    let mut failures = Vec::new();
    for (file, grow) in [
        ("copper_l1.gbr", 0.0),
        ("mask_top.gbr", u(MASK_MM)),
        ("paste_top.gbr", u(PASTE_MM)),
    ] {
        let f = files
            .iter()
            .find(|f| f.name == file)
            .unwrap_or_else(|| panic!("{file} not written"));
        let img = read_gerber(&f.bytes, mm(0.0005));
        assert!(img.notes.is_empty(), "{file}: {:?}", img.notes);
        for (i, c) in cs.iter().enumerate() {
            let at = pad_at(i);
            let (got, n) = written(&img, at);
            if n == 0 {
                failures.push(format!("{file}: {}: nothing written at the pad", c.name));
                continue;
            }
            let (bad, dark, allowed) = compare(c, at, grow, &got);
            if bad > allowed {
                failures.push(format!(
                    "{file}: {}: {bad} of {dark} cells differ (allowed {allowed}, {n} objects)",
                    c.name
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
