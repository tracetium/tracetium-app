//! tr-model pad shapes → Gerber apertures.
//!
//! Standard apertures (C/R/O) and the three fixed macros cover round, rect, obround and rounded-rect pads at any
//! rotation. Chamfered, octagonal and custom pads become an **outline macro** per distinct shape (primitive 4,
//! pre-rotated, holes as exposure-off outlines) so they stay flashes and keep `.P`/`.C` attributes.

use tr_model::{Angle, Coord, PadShape, PadShapeKind, Point};

use crate::geom::{mdeg, nm, pt, rot, Nm, Pt};
use crate::gerber::ApShape;

/// Arc flattening tolerance for custom pad outlines (model units: 0.5 µm).
pub const ARC_TOL: Coord = tr_model::units::UNITS_PER_UM / 2;

/// Aperture of a pad on one layer before registration in a table.
#[derive(Clone, Debug, PartialEq)]
pub enum PadAp {
    Std(ApShape),
    /// Contours relative to the flash point, nm, already rotated: first = dark, rest = clear (holes).
    Outline(Vec<Vec<Pt>>),
}

impl PadAp {
    /// No copper at all: an outline without a dark contour, or a standard shape with a zero dimension.
    pub fn is_empty(&self) -> bool {
        match self {
            PadAp::Outline(cs) => cs.is_empty(),
            PadAp::Std(s) => match *s {
                ApShape::Circle(d) => d <= 0,
                ApShape::Rect(w, h) | ApShape::Obround(w, h) => w <= 0 || h <= 0,
                ApShape::RoundRect { w, h, .. }
                | ApShape::RotRect { w, h, .. }
                | ApShape::RotObround { w, h, .. } => w <= 0 || h <= 0,
                ApShape::Donut { outer, inner } => outer <= inner.max(0),
                ApShape::Outline(_) => false,
            },
        }
    }
}

/// Result of converting one pad layer shape: flash offset (rotated, nm) and the aperture.
#[derive(Clone, Debug, PartialEq)]
pub struct PadGeom {
    pub offset: Pt,
    pub ap: PadAp,
    /// True when an expansion was requested but could not be applied (custom shape, needs tr-geom offsetting).
    pub grow_ignored: bool,
}

/// Normalise rect / obround / rounded rect (nm, millidegrees) into the cheapest exact standard aperture.
pub fn std_aperture(kind: StdKind, w: Nm, h: Nm, r: Nm, rot_mdeg: i32) -> ApShape {
    let rot = rot_mdeg.rem_euclid(360_000);
    let quarter = rot % 90_000 == 0;
    let swap = rot == 90_000 || rot == 270_000;
    let sw = |w: Nm, h: Nm| if swap { (h, w) } else { (w, h) };
    match kind {
        StdKind::Rect => {
            if quarter {
                let (w, h) = sw(w, h);
                ApShape::Rect(w, h)
            } else {
                ApShape::RotRect { w, h, rot }
            }
        }
        StdKind::Obround => {
            if w == h {
                ApShape::Circle(w)
            } else if quarter {
                let (w, h) = sw(w, h);
                ApShape::Obround(w, h)
            } else if w > h {
                ApShape::RotObround { w, h, rot }
            } else {
                ApShape::RotObround {
                    w: h,
                    h: w,
                    rot: (rot + 90_000) % 360_000,
                }
            }
        }
        StdKind::RoundRect => {
            if r <= 0 {
                return std_aperture(StdKind::Rect, w, h, 0, rot);
            }
            if 2 * r >= w.min(h) {
                return std_aperture(StdKind::Obround, w, h, 0, rot);
            }
            let (w, h, rot) = if swap {
                (h, w, 0)
            } else if rot == 180_000 {
                (w, h, 0)
            } else {
                (w, h, rot)
            };
            ApShape::RoundRect { w, h, r, rot }
        }
    }
}

/// `n / d` (d > 0) rounded to the nearest integer, ties to even (banker's rounding, like RefEDA's `Round`):
/// oracle 26 574.8 → 26 575, 408 464.5 → 408 464, 191 929.25 → 191 929.
pub fn div_half_even(n: i128, d: i128) -> i128 {
    let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
    match (2 * r).cmp(&d) {
        std::cmp::Ordering::Less => q,
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + (q & 1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StdKind {
    Rect,
    Obround,
    RoundRect,
}

/// Chamfered rectangle outline in the pad frame (model units, CCW from bottom-left). `corners` bits:
/// 0 = top-left, 1 = top-right, 2 = bottom-left, 3 = bottom-right (tr-model convention).
fn chamfer_outline(w: f64, h: f64, c: f64, corners: u8) -> Vec<(f64, f64)> {
    let (x, y) = (w / 2.0, h / 2.0);
    let mut v = Vec::with_capacity(8);
    // bottom-left
    if corners & 4 != 0 {
        v.push((-x, -y + c));
        v.push((-x + c, -y));
    } else {
        v.push((-x, -y));
    }
    // bottom-right
    if corners & 8 != 0 {
        v.push((x - c, -y));
        v.push((x, -y + c));
    } else {
        v.push((x, -y));
    }
    // top-right
    if corners & 2 != 0 {
        v.push((x, y - c));
        v.push((x - c, y));
    } else {
        v.push((x, y));
    }
    // top-left
    if corners & 1 != 0 {
        v.push((-x + c, y));
        v.push((-x, y - c));
    } else {
        v.push((-x, y));
    }
    v
}

fn to_nm_rotated(pts: impl Iterator<Item = Point>, deg: Angle) -> Vec<Pt> {
    let mut v: Vec<Pt> = pts.map(|p| pt(rot(p, deg))).collect();
    v.dedup();
    if v.len() > 1 && v.first() == v.last() {
        v.pop();
    }
    v
}

/// Convert a pad's layer shape with pad rotation `deg` and expansion `grow` (model units, may be negative).
pub fn pad_geom(shape: &PadShape, deg: Angle, grow: Coord) -> PadGeom {
    let rm = mdeg(deg);
    match shape {
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            let off = pt(rot(*offset, deg));
            let (w, h) = (size_x + 2 * grow, size_y + 2 * grow);
            let min = (*size_x).min(*size_y);
            let ap = match *kind {
                PadShapeKind::Round => {
                    PadAp::Std(std_aperture(StdKind::Obround, nm(w), nm(h), 0, rm))
                }
                PadShapeKind::Rect => PadAp::Std(std_aperture(StdKind::Rect, nm(w), nm(h), 0, rm)),
                PadShapeKind::RoundedRect { radius_pct } => {
                    // RefEDA's arithmetic (oracle: ODB++ symbol radii): integer 1e-4 mil units, half = min / 2 TRUNCATED
                    // to an integer, radius = round(pct / 100 × half) half to even (the reference runtime's rounding),
                    // plus the expansion. R20261107T0508: the truncation explains 350 µm 50 % → 137 795 u / 2 = 68 897
                    // → 34 448.5 → 34 448 u = 87.498 µm (xr87 like RefEDA, not xr88) – two reference boards 350x500, 750x350
                    let min_u = tr_model::units::to_refeda(min) as i128;
                    let r_u = div_half_even(min_u.div_euclid(2) * radius_pct.min(100) as i128, 100)
                        as i64;
                    let r = (tr_model::units::from_refeda(r_u) + grow).max(0);
                    PadAp::Std(std_aperture(StdKind::RoundRect, nm(w), nm(h), nm(r), rm))
                }
                PadShapeKind::Octagon | PadShapeKind::Chamfered { .. } => {
                    // a mask or paste opening of an octagon is the octagon of its own size (measured in RefEDA's
                    // Gerber, Q-438); a chamfer is offset with its corners mitred: the leg grows by g·(2 − √2)
                    let (side, mitre) = match *kind {
                        PadShapeKind::Octagon => (w.min(h), 0.0),
                        _ => (min, grow as f64 * (2.0 - std::f64::consts::SQRT_2)),
                    };
                    if w <= 0 || h <= 0 {
                        // the expansion swallows the whole pad: no opening (not an inverted outline)
                        PadAp::Outline(Vec::new())
                    } else if let Some((c, corners)) = kind.corner_cut(side as f64) {
                        let c = (c + mitre).max(0.0);
                        let o = chamfer_outline(w as f64, h as f64, c, corners);
                        let pts = o
                            .into_iter()
                            .map(|(x, y)| Point::new(x.round() as Coord, y.round() as Coord));
                        PadAp::Outline(vec![to_nm_rotated(pts, deg)])
                    } else {
                        PadAp::Std(std_aperture(StdKind::Rect, nm(w), nm(h), 0, rm))
                    }
                }
            };
            PadGeom {
                offset: off,
                ap,
                grow_ignored: false,
            }
        }
        PadShape::Custom { shape } => {
            let mut cs = vec![to_nm_rotated(shape.outer.flatten(ARC_TOL).into_iter(), deg)];
            for h in &shape.holes {
                cs.push(to_nm_rotated(h.flatten(ARC_TOL).into_iter(), deg));
            }
            // A degenerate outer contour means no copper – its holes must not become the dark contour.
            if cs[0].len() < 3 {
                cs.clear();
            }
            cs.retain(|c| c.len() >= 3);
            PadGeom {
                offset: Pt::default(),
                ap: PadAp::Outline(cs),
                grow_ignored: grow != 0,
            }
        }
    }
}

/// Inward offset (Minkowski difference with a disk of radius `d` > 0, nm) of one custom-pad outline `cs`
/// (first contour dark, rest holes). Returns zero or more shapes in the same convention (the shrink can split a
/// shape or make it vanish). Reflex corners become arcs (flattened to ≤ 0.5 µm sag), convex corners stay sharp –
/// exactly the eroded set. Uses `i_overlay` (MIT OR Apache-2.0, the same engine tr-geom uses).
pub fn shrink_outline(cs: &[Vec<Pt>], d: Nm) -> Vec<Vec<Vec<Pt>>> {
    offset_outline(cs, -d)
}

/// [`shrink_outline`] the other way: the outline grown by `d` > 0 with round corners (custom pad shape mask
/// openings, R20261104T1510).
pub fn grow_outline(cs: &[Vec<Pt>], d: Nm) -> Vec<Vec<Vec<Pt>>> {
    offset_outline(cs, d)
}

fn offset_outline(cs: &[Vec<Pt>], signed: Nm) -> Vec<Vec<Vec<Pt>>> {
    use i_overlay::mesh::float::outline::offset::OutlineOffset;
    use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
    let d = signed.abs();
    if cs.is_empty() || d == 0 {
        return vec![cs.to_vec()];
    }
    let area2 = |c: &Vec<Pt>| -> f64 {
        let n = c.len();
        (0..n)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % n]);
                a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
            })
            .sum()
    };
    // i_overlay: outer counter-clockwise, holes clockwise.
    let shape: Vec<Vec<[f64; 2]>> = cs
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut v: Vec<[f64; 2]> = c.iter().map(|p| [p.x as f64, p.y as f64]).collect();
            let ccw = area2(c) > 0.0;
            if (i == 0) != ccw {
                v.reverse();
            }
            v
        })
        .collect();
    let r = d as f64;
    let tol = (ARC_TOL / 100) as f64; // nm
    let step = 2.0 * (2.0 * tol / r).sqrt().min(0.5);
    let style = OutlineStyle::new(if signed < 0 { -r } else { r }).line_join(LineJoin::Round(step));
    let out = vec![shape].outline_as::<i64>(&style);
    out.into_iter()
        .map(|sh| {
            sh.into_iter()
                .map(|c| {
                    c.into_iter()
                        .map(|p| Pt::new(p[0].round() as Nm, p[1].round() as Nm))
                        .collect::<Vec<_>>()
                })
                .filter(|c| c.len() >= 3)
                .collect::<Vec<_>>()
        })
        .filter(|sh| !sh.is_empty())
        .collect()
}

#[cfg(test)]
mod t {
    use super::*;
    use tr_model::mm;

    fn simple(kind: PadShapeKind, x: f64, y: f64) -> PadShape {
        PadShape::Simple {
            kind,
            size_x: mm(x),
            size_y: mm(y),
            offset: Point::ORIGIN,
        }
    }

    #[test]
    fn normalise_shapes() {
        use StdKind::*;
        assert_eq!(std_aperture(Rect, 2, 1, 0, 90_000), ApShape::Rect(1, 2));
        assert_eq!(std_aperture(Rect, 2, 1, 0, -180_000), ApShape::Rect(2, 1));
        assert_eq!(
            std_aperture(Rect, 2, 1, 0, 45_000),
            ApShape::RotRect {
                w: 2,
                h: 1,
                rot: 45_000
            }
        );
        assert_eq!(
            std_aperture(Obround, 1, 2, 0, 30_000),
            ApShape::RotObround {
                w: 2,
                h: 1,
                rot: 120_000
            }
        );
        assert_eq!(
            std_aperture(RoundRect, 10, 4, 2, 0),
            ApShape::Obround(10, 4)
        );
        assert_eq!(std_aperture(RoundRect, 10, 4, 0, 0), ApShape::Rect(10, 4));
        assert_eq!(
            std_aperture(RoundRect, 10, 4, 1, 270_000),
            ApShape::RoundRect {
                w: 4,
                h: 10,
                r: 1,
                rot: 0
            }
        );
    }

    #[test]
    fn model_shapes() {
        let g = pad_geom(&PadShape::round(mm(1.0)), 0.0, mm(0.05));
        assert_eq!(g.ap, PadAp::Std(ApShape::Circle(1_100_000)));
        let g = pad_geom(&simple(PadShapeKind::Round, 2.0, 1.0), 90.0, 0);
        assert_eq!(g.ap, PadAp::Std(ApShape::Obround(1_000_000, 2_000_000)));
        // 25 % of 1.0/2 = 0.125 mm radius, in RefEDA's 1e-4 mil units: trunc(393 701 / 2) = 196 850, × 25 / 100 =
        // 49 212.5 → 49 212 u (ties to even) = 124 998 nm.
        let g = pad_geom(
            &simple(PadShapeKind::RoundedRect { radius_pct: 25 }, 1.0, 2.0),
            0.0,
            0,
        );
        assert_eq!(
            g.ap,
            PadAp::Std(ApShape::RoundRect {
                w: 1_000_000,
                h: 2_000_000,
                r: 124_998,
                rot: 0
            })
        );
        // Offset rotates with the pad.
        let s = PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mm(1.0),
            size_y: mm(1.0),
            offset: Point::mm(0.5, 0.0),
        };
        assert_eq!(pad_geom(&s, 90.0, 0).offset, Pt::new(0, 500_000));
    }

    #[test]
    fn chamfer_and_octagon() {
        // 50 % of 1.0/2 → 0.25 mm legs on top-left and bottom-right.
        let g = pad_geom(
            &simple(
                PadShapeKind::Chamfered {
                    chamfer_pct: 50,
                    corners: 0b1001,
                },
                2.0,
                1.0,
            ),
            0.0,
            0,
        );
        let PadAp::Outline(c) = g.ap else { panic!() };
        assert_eq!(
            c[0],
            vec![
                Pt::new(-1_000_000, -500_000),
                Pt::new(750_000, -500_000),
                Pt::new(1_000_000, -250_000),
                Pt::new(1_000_000, 500_000),
                Pt::new(-750_000, 500_000),
                Pt::new(-1_000_000, 250_000),
            ]
        );
    }

    /// A mask or paste expansion that swallows a chamfered or octagonal pad leaves no opening, never an inverted
    /// outline (review tracetium-app#37-r1-3).
    #[test]
    fn a_swallowed_cut_pad_has_no_opening() {
        for kind in [
            PadShapeKind::Chamfered {
                chamfer_pct: 50,
                corners: 0b1001,
            },
            PadShapeKind::Octagon,
        ] {
            for grow in [mm(-0.5), mm(-0.6)] {
                let g = pad_geom(&simple(kind, 2.0, 1.0), 0.0, grow);
                assert!(g.ap.is_empty(), "{kind:?} grow {grow}");
            }
            assert!(!pad_geom(&simple(kind, 2.0, 1.0), 0.0, -400_000)
                .ap
                .is_empty());
        }
    }

    /// The outlines RefEDA 26.10 writes for octagonal pads (`OCTAGOND…` macros, Q-438), in mil: size, rotation, mask
    /// or paste expansion and the corner cut.
    #[test]
    fn octagon_outlines_are_the_measured_ones() {
        for (x, y, deg, grow, cut) in [
            (80.0, 80.0, 0.0, 0.0, 20.0),
            (80.0, 80.0, 0.0, 4.0, 22.0),
            (80.0, 80.0, 0.0, -3.0, 18.5),
            (80.0, 80.0, 30.0, 0.0, 20.0),
            (80.0, 80.0, 30.0, 4.0, 22.0),
            (40.0, 40.0, 0.0, 0.0, 10.0),
            (40.0, 40.0, 0.0, 4.0, 12.0),
            (40.0, 40.0, 0.0, -3.0, 8.5),
            (100.0, 60.0, 0.0, 0.0, 15.0),
            (100.0, 60.0, 0.0, 4.0, 17.0),
            (100.0, 60.0, 0.0, -3.0, 13.5),
            (60.0, 100.0, 0.0, 0.0, 15.0),
            (200.0, 40.0, 0.0, 0.0, 10.0),
            (200.0, 40.0, 0.0, 4.0, 12.0),
            (200.0, 40.0, 0.0, -3.0, 8.5),
        ] {
            let shape = PadShape::Simple {
                kind: PadShapeKind::Octagon,
                size_x: tr_model::mil(x),
                size_y: tr_model::mil(y),
                offset: Point::ORIGIN,
            };
            let PadAp::Outline(c) = pad_geom(&shape, deg, tr_model::mil(grow)).ap else {
                panic!("{x} × {y}: not an outline")
            };
            let (hx, hy) = (x / 2.0 + grow, y / 2.0 + grow);
            let (sin, cos) = f64::to_radians(deg).sin_cos();
            assert_eq!(c[0].len(), 8);
            for (px, py) in [(hx, hy - cut), (hx - cut, hy)] {
                for (sx, sy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                    let (u, v) = (px * sx, py * sy);
                    let (wx, wy) = (
                        (u * cos - v * sin) * 25_400.0,
                        (u * sin + v * cos) * 25_400.0,
                    );
                    assert!(
                        c[0].iter()
                            .any(|p| (p.x as f64 - wx).hypot(p.y as f64 - wy) < 2.0),
                        "{x} × {y} at {deg}° grown {grow}: no corner at {u}, {v} mil in {c:?}"
                    );
                }
            }
        }
        // the corners of the 30° pad as they stand in the file
        let g = pad_geom(&simple(PadShapeKind::Octagon, 2.032, 2.032), 30.0, 0);
        let PadAp::Outline(c) = g.ap else { panic!() };
        for (x, y) in [
            (44.64, 2.68),
            (24.64, 37.32),
            (-2.68, 44.64),
            (-37.32, 24.64),
        ] {
            assert!(c[0]
                .iter()
                .any(|p| (p.x as f64 / 25_400.0 - x).hypot(p.y as f64 / 25_400.0 - y) < 0.01));
        }
    }

    #[test]
    fn custom_with_hole_and_arc() {
        use tr_model::{Contour, Shape};
        let mut sh = Shape::new(Contour::circle(Point::ORIGIN, mm(1.0)));
        sh.holes.push(Contour::rect(tr_model::Rect::new(
            Point::mm(-0.2, -0.2),
            Point::mm(0.2, 0.2),
        )));
        let g = pad_geom(&PadShape::Custom { shape: sh }, 0.0, mm(0.1));
        assert!(g.grow_ignored);
        let PadAp::Outline(c) = g.ap else { panic!() };
        assert_eq!(c.len(), 2);
        assert!(
            c[0].len() >= 64,
            "circle flattened at 0.5 µm: {}",
            c[0].len()
        );
        for p in &c[0] {
            let r = (p.x as f64).hypot(p.y as f64);
            assert!((r - 1_000_000.0).abs() <= 1.0);
        }
    }

    #[test]
    fn shrink_splits_and_vanishes() {
        let sq = |x0: Nm, y0: Nm, w: Nm, h: Nm| {
            vec![
                Pt::new(x0, y0),
                Pt::new(x0 + w, y0),
                Pt::new(x0 + w, y0 + h),
                Pt::new(x0, y0 + h),
            ]
        };
        // plain square, clockwise input: shrinks by d on every side, convex corners stay sharp
        let mut c = sq(0, 0, 1_000_000, 1_000_000);
        c.reverse();
        let r = shrink_outline(&[c], 100_000);
        assert_eq!(r.len(), 1);
        let (mut lo, mut hi) = (Pt::new(Nm::MAX, Nm::MAX), Pt::new(Nm::MIN, Nm::MIN));
        for p in &r[0][0] {
            lo = Pt::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Pt::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        assert!(
            (lo.x - 100_000).abs() <= 2 && (hi.y - 900_000).abs() <= 2,
            "{lo:?} {hi:?}"
        );
        assert_eq!(r[0][0].len(), 4, "sharp convex corners");
        // dumbbell: two 1 mm squares joined by a 0.1 mm bridge → two pieces after a 0.1 mm shrink
        let db = vec![
            Pt::new(0, 0),
            Pt::new(1_000_000, 0),
            Pt::new(1_000_000, 450_000),
            Pt::new(2_000_000, 450_000),
            Pt::new(2_000_000, 0),
            Pt::new(3_000_000, 0),
            Pt::new(3_000_000, 1_000_000),
            Pt::new(2_000_000, 1_000_000),
            Pt::new(2_000_000, 550_000),
            Pt::new(1_000_000, 550_000),
            Pt::new(1_000_000, 1_000_000),
            Pt::new(0, 1_000_000),
        ];
        assert_eq!(shrink_outline(&[db], 100_000).len(), 2);
        // thinner than 2d → nothing left
        assert!(shrink_outline(&[sq(0, 0, 150_000, 1_000_000)], 100_000).is_empty());
    }
}
