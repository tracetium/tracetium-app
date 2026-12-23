//! Parametric curves and free-form surfaces read from STEP, evaluated by
//! tr-3d itself (written from ISO 10303-42 definitions and the standard
//! B-spline literature – de Boor recursion in homogeneous coordinates).
//!
//! Used by the own face mesher for geometry truck cannot read
//! (TRIMMED_CURVE, COMPOSITE_CURVE, RECTANGULAR_TRIMMED_SURFACE,
//! OFFSET_SURFACE) and as a rescue for free-form faces truck leaves
//! unmeshed.

use crate::geom::{v3, Transform, V3};
use crate::p21::{Param, Part, StepFile};
use crate::scene::placement;
use std::f64::consts::PI;

fn refs(p: Option<&Param>) -> Vec<u64> {
    match p {
        Some(Param::List(l)) => l.iter().filter_map(|x| x.as_ref_id()).collect(),
        Some(Param::Ref(r)) => vec![*r],
        _ => vec![],
    }
}

/// CARTESIAN_POINT or VERTEX_POINT → point.
pub fn point(f: &StepFile, id: u64) -> Option<V3> {
    let mut r = f.get(id)?;
    // VERTEX_POINT → point; malformed vertex chains are followed a few steps only (cycles)
    for _ in 0..4 {
        let Some(vp) = r.part("VERTEX_POINT") else {
            break;
        };
        r = f.get(vp.params.get(1)?.as_ref_id()?)?;
    }
    let c = r
        .part("CARTESIAN_POINT")?
        .params
        .get(1)?
        .as_list()?
        .to_vec();
    Some(v3(
        c.first()?.as_f64()?,
        c.get(1).and_then(|p| p.as_f64()).unwrap_or(0.0),
        c.get(2).and_then(|p| p.as_f64()).unwrap_or(0.0),
    ))
}

fn direction(f: &StepFile, id: u64) -> Option<V3> {
    let c = f
        .get(id)?
        .part("DIRECTION")?
        .params
        .get(1)?
        .as_list()?
        .to_vec();
    Some(v3(
        c.first()?.as_f64()?,
        c.get(1).and_then(|p| p.as_f64()).unwrap_or(0.0),
        c.get(2).and_then(|p| p.as_f64()).unwrap_or(0.0),
    ))
}

/// VECTOR → direction × magnitude.
fn vector(f: &StepFile, id: u64) -> Option<V3> {
    let r = f.get(id)?;
    if let Some(d) = direction(f, id) {
        return Some(d);
    }
    let p = r.part("VECTOR")?;
    let d = direction(f, p.params.get(1)?.as_ref_id()?)?.norm();
    Some(d * p.params.get(2)?.as_f64()?)
}

/// Parameters of a part without the leading name, so simple and complex
/// instances (where the name lives in REPRESENTATION_ITEM) index alike.
fn attrs<'a>(r: &'a crate::p21::Record, name: &str) -> Option<&'a [Param]> {
    let p: &Part = r.part(name)?;
    Some(match r {
        crate::p21::Record::Simple(_) => p.params.get(1..)?,
        crate::p21::Record::Complex(_) => &p.params[..],
    })
}

fn expand_knots(mults: &[Param], vals: &[Param]) -> Vec<f64> {
    let m: Vec<usize> = mults
        .iter()
        .filter_map(|x| x.as_f64())
        .map(|x| x.max(0.0) as usize)
        .collect();
    let k: Vec<f64> = vals.iter().filter_map(|x| x.as_f64()).collect();
    k.iter()
        .zip(&m)
        .flat_map(|(k, m)| std::iter::repeat_n(*k, *m))
        .collect()
}

/// Implicit knot vectors of the B-spline subtypes without explicit knots
/// (ISO 10303-42): `n` control points, degree `d`.
fn implicit_knots(form: &str, n: usize, d: usize) -> Option<Vec<f64>> {
    if n <= d || d == 0 {
        return None;
    }
    let k = n - 1; // upper index on control points
    Some(match form {
        "UNIFORM" => (0..n + d + 1).map(|i| i as f64 - d as f64).collect(),
        "QUASI_UNIFORM" => {
            let mut v = vec![0.0; d + 1];
            let inner = k - d;
            v.extend((1..=inner).map(|i| i as f64));
            v.extend(std::iter::repeat_n((inner + 1) as f64, d + 1));
            v
        }
        "BEZIER" => {
            // piecewise Bézier: k / d segments, interior knots of multiplicity d
            if !k.is_multiple_of(d) {
                return None;
            }
            let segs = k / d;
            let mut v = vec![0.0; d + 1];
            for s in 1..segs {
                v.extend(std::iter::repeat_n(s as f64, d));
            }
            v.extend(std::iter::repeat_n(segs as f64, d + 1));
            v
        }
        _ => return None,
    })
}

const IMPLICIT_CURVES: [(&str, &str); 3] = [
    ("UNIFORM_CURVE", "UNIFORM"),
    ("QUASI_UNIFORM_CURVE", "QUASI_UNIFORM"),
    ("BEZIER_CURVE", "BEZIER"),
];
const IMPLICIT_SURFACES: [(&str, &str); 3] = [
    ("UNIFORM_SURFACE", "UNIFORM"),
    ("QUASI_UNIFORM_SURFACE", "QUASI_UNIFORM"),
    ("BEZIER_SURFACE", "BEZIER"),
];

/// `x` clamped to `[lo, hi]` without `f64::clamp`'s panic on reversed or
/// NaN bounds (damaged files): `lo` then.
fn win_mid(w: [f64; 4]) -> [f64; 2] {
    [(w[0] + w[1]) * 0.5, (w[2] + w[3]) * 0.5]
}

pub fn clampf(x: f64, lo: f64, hi: f64) -> f64 {
    if lo <= hi {
        if x < lo {
            lo
        } else if x > hi {
            hi
        } else if x.is_nan() {
            lo
        } else {
            x
        }
    } else {
        lo
    }
}

/// Knot span of `t` for de Boor: the clamped parameter and the index `k` with knots[k] <= t < knots[k + 1]
/// (n = number of control points).
fn de_boor_span(deg: usize, n: usize, knots: &[f64], t: f64) -> (f64, usize) {
    let t = clampf(t, knots[deg], knots[n]);
    let mut k = deg;
    while k + 1 < n && knots[k + 1] <= t {
        k += 1;
    }
    (t, k)
}

/// de Boor recursion on the `deg + 1` points of one span (in place; the result is `d[deg]`).
fn de_boor_run(deg: usize, knots: &[f64], t: f64, k: usize, d: &mut [[f64; 4]]) -> [f64; 4] {
    for r in 1..=deg {
        for j in (r..=deg).rev() {
            let i = j + k - deg;
            let den = knots[i + deg + 1 - r] - knots[i];
            let a = if den.abs() < 1e-300 {
                0.0
            } else {
                (t - knots[i]) / den
            };
            let prev = d[j - 1];
            for (x, p) in d[j].iter_mut().zip(prev) {
                *x = p * (1.0 - a) + *x * a;
            }
        }
    }
    d[deg]
}

/// Degrees below this run de Boor on the stack (Q-226: the heap vector per evaluation was half the time of
/// meshing a B-spline face).
const DE_BOOR_STACK: usize = 16;

/// de Boor evaluation of a homogeneous B-spline (w-weighted points) whose `n` control points are given by
/// `ctrl(index)`; only the `deg + 1` points of the span of `t` are fetched.
fn de_boor_with(
    deg: usize,
    n: usize,
    knots: &[f64],
    t: f64,
    ctrl: impl Fn(usize) -> [f64; 4],
) -> [f64; 4] {
    let (t, k) = de_boor_span(deg, n, knots, t);
    let at = |j: usize| ctrl((j + k).saturating_sub(deg).min(n - 1));
    if deg < DE_BOOR_STACK {
        let mut d = [[0.0; 4]; DE_BOOR_STACK];
        for (j, x) in d.iter_mut().enumerate().take(deg + 1) {
            *x = at(j);
        }
        de_boor_run(deg, knots, t, k, &mut d[..=deg])
    } else {
        let mut d: Vec<[f64; 4]> = (0..=deg).map(at).collect();
        de_boor_run(deg, knots, t, k, &mut d)
    }
}

/// de Boor evaluation of a homogeneous B-spline (w-weighted points).
fn de_boor(deg: usize, ctrl: &[[f64; 4]], knots: &[f64], t: f64) -> [f64; 4] {
    de_boor_with(deg, ctrl.len(), knots, t, |i| ctrl[i])
}

fn homog(p: V3, w: f64) -> [f64; 4] {
    [p.x * w, p.y * w, p.z * w, w]
}

fn dehomog(h: [f64; 4]) -> V3 {
    let w = if h[3].abs() < 1e-300 { 1.0 } else { h[3] };
    v3(h[0] / w, h[1] / w, h[2] / w)
}

#[derive(Clone, Debug)]
pub struct BSplineCurve {
    pub deg: usize,
    /// homogeneous control points
    pub ctrl: Vec<[f64; 4]>,
    pub knots: Vec<f64>,
}

impl BSplineCurve {
    pub fn eval(&self, t: f64) -> V3 {
        dehomog(de_boor(self.deg, &self.ctrl, &self.knots, t))
    }
    pub fn domain(&self) -> (f64, f64) {
        (self.knots[self.deg], self.knots[self.ctrl.len()])
    }
}

/// A 3D curve with its own parameter.
#[derive(Clone, Debug)]
pub enum Curve {
    Line {
        p: V3,
        d: V3,
    },
    Circle {
        fr: Transform,
        r: f64,
    },
    Ellipse {
        fr: Transform,
        a: f64,
        b: f64,
    },
    BSpline(BSplineCurve),
    /// t ∈ [0, n − 1]
    Polyline(Vec<V3>),
    /// s ∈ [0, 1] maps to basis parameter `t0 + s (t1 − t0)` (t1 already
    /// adjusted for the sense and the basis period).
    Trimmed {
        basis: Box<Curve>,
        t0: f64,
        t1: f64,
    },
    /// segment i occupies [i, i + 1]; each segment bounded, `bool` = same sense
    Composite(Vec<(Curve, bool)>),
    /// PCURVE: a 2D curve (x, y = surface parameters) mapped by its surface
    OnSurface {
        s: Box<SurfMap>,
        c: Box<Curve>,
    },
    /// OFFSET_CURVE_3D: C(t) + d · (V × T) / |V × T|, V = ref_direction
    /// (ISO 10303-42; sign confirmed with the OCC reader as a black box)
    Offset {
        basis: Box<Curve>,
        d: f64,
        dir: V3,
    },
}

/// Any surface by its STEP parametrisation (ISO 10303-42), for evaluating
/// PCURVEs: elementary surfaces in closed form, the rest through [`PSurf`].
#[derive(Clone, Debug)]
pub enum SurfMap {
    Free(PSurf),
    Cylinder {
        fr: Transform,
        r: f64,
    },
    Cone {
        fr: Transform,
        r: f64,
        tan: f64,
    },
    Sphere {
        fr: Transform,
        r: f64,
    },
    /// also DEGENERATE_TOROIDAL_SURFACE (same map, the face bounds select the part)
    Torus {
        fr: Transform,
        big: f64,
        small: f64,
    },
}

impl SurfMap {
    pub fn eval(&self, u: f64, v: f64) -> V3 {
        let (s, c) = u.sin_cos();
        match self {
            SurfMap::Free(p) => p.eval(u, v),
            SurfMap::Cylinder { fr, r } => fr.apply(v3(r * c, r * s, v)),
            SurfMap::Cone { fr, r, tan } => {
                let rr = r + v * tan;
                fr.apply(v3(rr * c, rr * s, v))
            }
            SurfMap::Sphere { fr, r } => {
                let (sv, cv) = v.sin_cos();
                fr.apply(v3(r * cv * c, r * cv * s, r * sv))
            }
            SurfMap::Torus { fr, big, small } => {
                let (sv, cv) = v.sin_cos();
                let rr = big + small * cv;
                fr.apply(v3(rr * c, rr * s, small * sv))
            }
        }
    }
}

/// Surface map of any surface pgeom or the elementary forms know.
pub fn surf_map(f: &StepFile, id: u64) -> Option<SurfMap> {
    surf_map_d(f, id, 0)
}

fn surf_map_d(f: &StepFile, id: u64, depth: usize) -> Option<SurfMap> {
    if depth > 8 {
        return None;
    }
    let r = f.get(id)?;
    if let Some(a) =
        attrs(r, "RECTANGULAR_TRIMMED_SURFACE").or_else(|| attrs(r, "CURVE_BOUNDED_SURFACE"))
    {
        return surf_map_d(f, a.first()?.as_ref_id()?, depth + 1);
    }
    let g = |a: &[Param], i: usize| a.get(i).and_then(|x| x.as_f64());
    let fr = |a: &[Param]| {
        a.first()
            .and_then(|x| x.as_ref_id())
            .map(|i| placement(f, i))
    };
    if let Some(a) = attrs(r, "CYLINDRICAL_SURFACE") {
        return Some(SurfMap::Cylinder {
            fr: fr(a)?,
            r: g(a, 1)?,
        });
    }
    if let Some(a) = attrs(r, "CONICAL_SURFACE") {
        return Some(SurfMap::Cone {
            fr: fr(a)?,
            r: g(a, 1)?,
            tan: g(a, 2)?.tan(),
        });
    }
    if let Some(a) = attrs(r, "SPHERICAL_SURFACE") {
        return Some(SurfMap::Sphere {
            fr: fr(a)?,
            r: g(a, 1)?,
        });
    }
    if let Some(a) =
        attrs(r, "TOROIDAL_SURFACE").or_else(|| attrs(r, "DEGENERATE_TOROIDAL_SURFACE"))
    {
        return Some(SurfMap::Torus {
            fr: fr(a)?,
            big: g(a, 1)?,
            small: g(a, 2)?,
        });
    }
    psurf(f, id).map(SurfMap::Free)
}

/// The 2D curve of a PCURVE (first item of its DEFINITIONAL_REPRESENTATION)
/// mapped by its basis surface.
fn pcurve(f: &StepFile, a: &[Param], depth: usize) -> Option<Curve> {
    let s = surf_map(f, a.first()?.as_ref_id()?)?;
    let dr = f.get(a.get(1)?.as_ref_id()?)?;
    let items = dr
        .part("DEFINITIONAL_REPRESENTATION")
        .or_else(|| dr.part("REPRESENTATION"))?
        .params
        .get(1)?
        .as_list()?;
    let c = curve_d(f, items.first()?.as_ref_id()?, depth + 1)?;
    Some(Curve::OnSurface {
        s: Box::new(s),
        c: Box::new(c),
    })
}

/// Read a curve; SURFACE_CURVE / SEAM_CURVE resolve to their 3D curve.
pub fn curve(f: &StepFile, id: u64) -> Option<Curve> {
    // fresh walk state for this read (restored after: callers may nest)
    let saved = CURVE_WALK.with(|w| w.replace((Vec::new(), CURVE_WALK_STEPS)));
    let c = curve_d(f, id, 0);
    CURVE_WALK.with(|w| w.replace(saved));
    c
}

/// Records one curve read may enter (each a few lookups): composite curves
/// with thousands of segments stay far below it.
const CURVE_WALK_STEPS: usize = 1_000_000;

thread_local! {
    /// (records on the current path, steps left) of the running [`curve`]
    /// read – run 13: a SURFACE_CURVE whose 3D curve and PCURVEs all lead
    /// back to itself branched (1 + k)-fold per level up to depth 16.
    static CURVE_WALK: std::cell::RefCell<(Vec<u64>, usize)> = const { std::cell::RefCell::new((Vec::new(), CURVE_WALK_STEPS)) };
}

fn curve_d(f: &StepFile, id: u64, depth: usize) -> Option<Curve> {
    if depth > 16 {
        return None;
    }
    let enter = CURVE_WALK.with(|w| {
        let mut w = w.borrow_mut();
        if w.1 == 0 || w.0.contains(&id) {
            return false;
        }
        w.1 -= 1;
        w.0.push(id);
        true
    });
    if !enter {
        return None;
    }
    let c = curve_d_in(f, id, depth);
    CURVE_WALK.with(|w| {
        w.borrow_mut().0.pop();
    });
    c
}

fn curve_d_in(f: &StepFile, id: u64, depth: usize) -> Option<Curve> {
    let r = f.get(id)?;
    if let Some(sc) = r
        .part("SURFACE_CURVE")
        .or_else(|| r.part("SEAM_CURVE"))
        .or_else(|| r.part("INTERSECTION_CURVE"))
    {
        if let Some(c) = sc
            .params
            .get(1)
            .and_then(|x| x.as_ref_id())
            .and_then(|c| curve_d(f, c, depth + 1))
        {
            return Some(c);
        }
        // 3D curve unreadable: the first readable PCURVE of the associated geometry
        return refs(sc.params.get(2)).into_iter().find_map(|g| {
            f.get(g)
                .and_then(|gr| attrs(gr, "PCURVE"))
                .and_then(|a| pcurve(f, a, depth + 1))
        });
    }
    if let Some(a) = attrs(r, "PCURVE") {
        return pcurve(f, a, depth);
    }
    if let Some(a) = attrs(r, "OFFSET_CURVE_3D") {
        let basis = curve_d(f, a.first()?.as_ref_id()?, depth + 1)?;
        return Some(Curve::Offset {
            basis: Box::new(basis),
            d: a.get(1)?.as_f64()?,
            dir: direction(f, a.get(3)?.as_ref_id()?)?,
        });
    }
    if let Some(a) = attrs(r, "LINE") {
        return Some(Curve::Line {
            p: point(f, a.first()?.as_ref_id()?)?,
            d: vector(f, a.get(1)?.as_ref_id()?)?,
        });
    }
    if let Some(a) = attrs(r, "CIRCLE") {
        return Some(Curve::Circle {
            fr: placement(f, a.first()?.as_ref_id()?),
            r: a.get(1)?.as_f64()?,
        });
    }
    if let Some(a) = attrs(r, "ELLIPSE") {
        return Some(Curve::Ellipse {
            fr: placement(f, a.first()?.as_ref_id()?),
            a: a.get(1)?.as_f64()?,
            b: a.get(2)?.as_f64()?,
        });
    }
    if let Some(a) = attrs(r, "POLYLINE") {
        let pts: Vec<V3> = refs(a.first())
            .into_iter()
            .filter_map(|i| point(f, i))
            .collect();
        return (pts.len() >= 2).then_some(Curve::Polyline(pts));
    }
    if let Some((_, form)) = IMPLICIT_CURVES.iter().find(|(l, _)| r.part(l).is_some()) {
        let (deg, ctrl_ids) = match r {
            crate::p21::Record::Simple(p) => (p.params.get(1)?.as_f64()?, refs(p.params.get(2))),
            crate::p21::Record::Complex(_) => {
                let b = r.part("B_SPLINE_CURVE")?;
                (b.params.first()?.as_f64()?, refs(b.params.get(1)))
            }
        };
        let deg = deg as usize;
        let pts: Vec<V3> = ctrl_ids.iter().filter_map(|&i| point(f, i)).collect();
        if pts.len() != ctrl_ids.len() {
            return None;
        }
        let knots = implicit_knots(form, pts.len(), deg)?;
        let weights: Vec<f64> = r
            .part("RATIONAL_B_SPLINE_CURVE")
            .and_then(|w| w.params.first())
            .and_then(|l| l.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_f64()).collect())
            .unwrap_or_default();
        let ctrl = pts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                homog(
                    *p,
                    if weights.len() == pts.len() {
                        weights[i]
                    } else {
                        1.0
                    },
                )
            })
            .collect();
        return Some(Curve::BSpline(BSplineCurve { deg, ctrl, knots }));
    }
    if r.part("B_SPLINE_CURVE_WITH_KNOTS").is_some() {
        let (deg, ctrl_ids, mults, kv) = match r {
            crate::p21::Record::Simple(p) => (
                p.params.get(1)?.as_f64()?,
                refs(p.params.get(2)),
                p.params.get(6)?.as_list()?,
                p.params.get(7)?.as_list()?,
            ),
            crate::p21::Record::Complex(_) => {
                let b = r.part("B_SPLINE_CURVE")?;
                let k = r.part("B_SPLINE_CURVE_WITH_KNOTS")?;
                (
                    b.params.first()?.as_f64()?,
                    refs(b.params.get(1)),
                    k.params.first()?.as_list()?,
                    k.params.get(1)?.as_list()?,
                )
            }
        };
        let deg = deg as usize;
        let pts: Vec<V3> = ctrl_ids.iter().filter_map(|&i| point(f, i)).collect();
        let weights: Vec<f64> = r
            .part("RATIONAL_B_SPLINE_CURVE")
            .and_then(|w| w.params.first())
            .and_then(|l| l.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_f64()).collect())
            .unwrap_or_default();
        let knots = expand_knots(mults, kv);
        if deg == 0
            || pts.len() != ctrl_ids.len()
            || pts.len() <= deg
            || knots.len() != pts.len() + deg + 1
        {
            return None;
        }
        let ctrl = pts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                homog(
                    *p,
                    if weights.len() == pts.len() {
                        weights[i]
                    } else {
                        1.0
                    },
                )
            })
            .collect();
        return Some(Curve::BSpline(BSplineCurve { deg, ctrl, knots }));
    }
    if let Some(a) = attrs(r, "TRIMMED_CURVE") {
        let basis = curve_d(f, a.first()?.as_ref_id()?, depth + 1)?;
        let sense = a.get(3).and_then(|x| x.as_enum()) != Some("F");
        let trim = |p: Option<&Param>| -> Option<f64> {
            let l = p?.as_list()?;
            // prefer the parameter value, else project the point
            for x in l {
                if let Param::Typed(n, v) = x {
                    if n == "PARAMETER_VALUE" {
                        return v.as_f64();
                    }
                }
            }
            for x in l {
                if let Some(pt) = x.as_ref_id().and_then(|i| point(f, i)) {
                    return Some(basis.project(pt));
                }
            }
            None
        };
        let t0 = trim(a.get(1))?;
        let mut t1 = trim(a.get(2))?;
        if let Some(per) = basis.period() {
            if sense {
                while t1 <= t0 + 1e-12 {
                    t1 += per;
                }
            } else {
                while t1 >= t0 - 1e-12 {
                    t1 -= per;
                }
            }
        }
        return Some(Curve::Trimmed {
            basis: Box::new(basis),
            t0,
            t1,
        });
    }
    if let Some(a) = attrs(r, "COMPOSITE_CURVE") {
        let mut segs = vec![];
        for s in refs(a.first()) {
            let sr = f.get(s)?;
            let sp = sr
                .part("COMPOSITE_CURVE_SEGMENT")
                .or_else(|| sr.part("REPARAMETRISED_COMPOSITE_CURVE_SEGMENT"))?;
            let same = sp.params.get(1).and_then(|x| x.as_enum()) != Some("F");
            let c = curve_d(f, sp.params.get(2)?.as_ref_id()?, depth + 1)?;
            c.domain()?;
            segs.push((c, same));
        }
        return (!segs.is_empty()).then_some(Curve::Composite(segs));
    }
    None
}

/// Golden-section minimisation of g on [a, b].
fn golden(mut a: f64, mut b: f64, g: impl Fn(f64) -> f64) -> f64 {
    let r = 0.618_033_988_749_895;
    let mut c = b - r * (b - a);
    let mut d = a + r * (b - a);
    let (mut gc, mut gd) = (g(c), g(d));
    for _ in 0..60 {
        if (b - a).abs() < 1e-13 * (1.0 + a.abs()) {
            break;
        }
        if gc < gd {
            b = d;
            d = c;
            gd = gc;
            c = b - r * (b - a);
            gc = g(c);
        } else {
            a = c;
            c = d;
            gc = gd;
            d = a + r * (b - a);
            gd = g(d);
        }
    }
    (a + b) * 0.5
}

/// Closest parameter by sampling + golden-section refinement on [lo, hi].
fn project_sampled(lo: f64, hi: f64, n: usize, g: impl Fn(f64) -> f64) -> f64 {
    let step = (hi - lo) / n as f64;
    let mut best = (lo, f64::INFINITY);
    for i in 0..=n {
        let t = lo + step * i as f64;
        let d = g(t);
        if d < best.1 {
            best = (t, d);
        }
    }
    golden((best.0 - step).max(lo), (best.0 + step).min(hi), g)
}

/// Foot-point parameter on `[lo, hi]`: first a local golden-section search
/// around the previous point's parameter (`guess`, a window of 1/128 of the
/// domain), accepted when the distance is below `tol` (the point lies on the
/// curve / surface), else the global sampled search. Run 15: boundary points
/// of a finely sampled revolved face cost 256 + 60 profile evaluations each
/// (12 k points: 125 ms, past a 50 ms budget the face was given up); the
/// neighbour's parameter is almost always right next to the foot point.
fn warm_or_sampled(lo: f64, hi: f64, guess: Option<f64>, tol: f64, g: impl Fn(f64) -> f64) -> f64 {
    if let Some(t0) = guess.filter(|t| t.is_finite() && *t >= lo && *t <= hi) {
        let w = (hi - lo) / 128.0;
        let t = golden((t0 - w).max(lo), (t0 + w).min(hi), &g);
        if g(t) < tol.max(1e-6) {
            return t;
        }
    }
    project_sampled(lo, hi, 256, g)
}

impl Curve {
    pub fn eval(&self, t: f64) -> V3 {
        match self {
            Curve::Line { p, d } => *p + *d * t,
            Curve::Circle { fr, r } => fr.apply(v3(r * t.cos(), r * t.sin(), 0.0)),
            Curve::Ellipse { fr, a, b } => fr.apply(v3(a * t.cos(), b * t.sin(), 0.0)),
            Curve::BSpline(b) => b.eval(t),
            Curve::Polyline(p) if p.len() < 2 => p.first().copied().unwrap_or_default(),
            Curve::Polyline(p) => {
                let t = clampf(t, 0.0, (p.len() - 1) as f64);
                let i = (t.floor() as usize).min(p.len() - 2);
                let s = t - i as f64;
                p[i] * (1.0 - s) + p[i + 1] * s
            }
            Curve::Trimmed { basis, t0, t1 } => basis.eval(t0 + t.clamp(0.0, 1.0) * (t1 - t0)),
            Curve::Composite(segs) if segs.is_empty() => V3::default(),
            Curve::Composite(segs) => {
                let n = segs.len();
                let t = clampf(t, 0.0, n as f64);
                let i = (t.floor() as usize).min(n - 1);
                let s = t - i as f64;
                let (c, same) = &segs[i];
                let (a, b) = c.domain().unwrap_or((0.0, 1.0));
                c.eval(if *same {
                    a + s * (b - a)
                } else {
                    b - s * (b - a)
                })
            }
            Curve::OnSurface { s, c } => {
                let q = c.eval(t);
                s.eval(q.x, q.y)
            }
            Curve::Offset { basis, d, dir } => {
                let tan = match (&**basis, basis.domain()) {
                    (Curve::Line { d, .. }, _) => *d,
                    (_, Some((a, b))) => {
                        let h = (b - a).abs().max(1e-12) * 1e-6;
                        basis.eval((t + h).min(b)) - basis.eval((t - h).max(a))
                    }
                    (_, None) => basis.eval(t + 1e-6) - basis.eval(t - 1e-6),
                };
                let n = dir.cross(tan);
                let l = n.len();
                basis.eval(t)
                    + if l > 1e-300 {
                        n * (*d / l)
                    } else {
                        V3::default()
                    }
            }
        }
    }
    /// Parameter domain, `None` when unbounded (line).
    pub fn domain(&self) -> Option<(f64, f64)> {
        match self {
            Curve::Line { .. } => None,
            Curve::Circle { .. } | Curve::Ellipse { .. } => Some((0.0, 2.0 * PI)),
            Curve::BSpline(b) => Some(b.domain()),
            Curve::Polyline(p) => Some((0.0, (p.len() - 1) as f64)),
            Curve::Trimmed { .. } => Some((0.0, 1.0)),
            Curve::Composite(s) => Some((0.0, s.len() as f64)),
            Curve::OnSurface { c, .. } => c.domain(),
            Curve::Offset { basis, .. } => basis.domain(),
        }
    }
    pub fn period(&self) -> Option<f64> {
        match self {
            Curve::Circle { .. } | Curve::Ellipse { .. } => Some(2.0 * PI),
            Curve::BSpline(b) => {
                let (a, c) = b.domain();
                ((b.eval(a) - b.eval(c)).len() < 1e-9 * (1.0 + b.eval(a).len())).then_some(c - a)
            }
            Curve::Offset { basis, .. } => basis.period(),
            Curve::OnSurface { c, .. } => {
                let (a, b) = c.domain()?;
                let per = c.period()?;
                ((self.eval(a) - self.eval(b)).len() < 1e-9 * (1.0 + self.eval(a).len()))
                    .then_some(per)
            }
            _ => None,
        }
    }
    /// Is the curve a straight line (sampling needs no interior points)?
    pub fn is_straight(&self) -> bool {
        match self {
            Curve::Line { .. } => true,
            Curve::Trimmed { basis, .. } => basis.is_straight(),
            Curve::Offset { basis, .. } => matches!(**basis, Curve::Line { .. }),
            _ => false,
        }
    }
    /// Parameter of the point on the curve closest to `p`.
    pub fn project(&self, p: V3) -> f64 {
        match self {
            Curve::Line { p: o, d } => (p - *o).dot(*d) / d.dot(*d).max(1e-300),
            Curve::Circle { fr, .. } => {
                let q = fr.inverse().apply(p);
                q.y.atan2(q.x).rem_euclid(2.0 * PI)
            }
            Curve::Ellipse { fr, a, b } => {
                let q = fr.inverse().apply(p);
                let t0 = (q.y / b).atan2(q.x / a);
                let g = |t: f64| (self.eval(t) - p).len();
                golden(t0 - 0.3, t0 + 0.3, g).rem_euclid(2.0 * PI)
            }
            Curve::Polyline(pts) => {
                let mut best = (0.0, f64::INFINITY);
                for i in 0..pts.len() - 1 {
                    let d = pts[i + 1] - pts[i];
                    let s = ((p - pts[i]).dot(d) / d.dot(d).max(1e-300)).clamp(0.0, 1.0);
                    let dist = (pts[i] + d * s - p).len();
                    if dist < best.1 {
                        best = (i as f64 + s, dist);
                    }
                }
                best.0
            }
            // an offset line is the parallel line with the same parameter
            Curve::Offset { basis, .. } if matches!(**basis, Curve::Line { .. }) => {
                let (a, b) = (self.eval(0.0), self.eval(1.0));
                (p - a).dot(b - a) / (b - a).dot(b - a).max(1e-300)
            }
            Curve::Composite(s) => {
                let n = s.len();
                project_sampled(0.0, n as f64, 32 * n, |t| (self.eval(t) - p).len())
            }
            _ => {
                let (a, b) = self.domain().unwrap_or((0.0, 1.0));
                let n = match self {
                    Curve::BSpline(bs) => (bs.ctrl.len() * 8).clamp(32, 1024),
                    _ => 128,
                };
                project_sampled(a, b, n, |t| (self.eval(t) - p).len())
            }
        }
    }
}

/// Sample an edge from vertex `a` to vertex `b`; `same_sense` = edge
/// direction agrees with the curve parameter. Ends are pinned to the
/// vertices; interior points refined until the midpoint chord error is
/// below `tol`. Unknown curves give the straight chord.
pub fn sample_edge(
    f: &StepFile,
    curve_id: u64,
    a: V3,
    b: V3,
    same_sense: bool,
    tol: f64,
) -> Vec<V3> {
    let Some(c) = curve(f, curve_id) else {
        return vec![a, b];
    };
    sample_curve(&c, a, b, same_sense, tol)
}

pub fn sample_curve(c: &Curve, a: V3, b: V3, same_sense: bool, tol: f64) -> Vec<V3> {
    if c.is_straight() {
        return vec![a, b];
    }
    let (s, e) = if same_sense { (a, b) } else { (b, a) };
    let ts = c.project(s);
    let te = c.project(e);
    if let Some(per) = c.period() {
        let (lo, _) = c.domain().unwrap_or((0.0, per));
        let ts_n = lo + (ts - lo).rem_euclid(per);
        let te = lo + (te - lo).rem_euclid(per);
        let mut d = te - ts_n;
        while d <= 1e-9 * per {
            d += per;
        }
        return finish(c, ts_n, ts_n + d, s, e, same_sense, tol);
    } else if (s - e).len() < 1e-12 {
        // closed non-periodic edge: whole domain
        if let Some((lo, hi)) = c.domain() {
            return finish(c, lo, hi, s, e, same_sense, tol);
        }
    }
    finish(c, ts, te, s, e, same_sense, tol)
}

fn finish(c0: &Curve, t0: f64, t1: f64, s: V3, e: V3, same_sense: bool, tol: f64) -> Vec<V3> {
    // periodic curves are evaluated modulo the period (the range may run
    // past the end of the parameter domain)
    let wrap = c0.period().map(|p| (c0.domain().map_or(0.0, |d| d.0), p));
    struct W<'a>(&'a Curve, Option<(f64, f64)>);
    impl W<'_> {
        fn eval(&self, t: f64) -> V3 {
            match self.1 {
                Some((lo, p))
                    if !matches!(self.0, Curve::Circle { .. } | Curve::Ellipse { .. }) =>
                {
                    self.0.eval(lo + (t - lo).rem_euclid(p))
                }
                _ => self.0.eval(t),
            }
        }
    }
    let c = &W(c0, wrap);
    let init = match c0 {
        Curve::Circle { .. } | Curve::Ellipse { .. } => 4,
        Curve::Polyline(p) => p.len() * 2,
        Curve::Composite(sg) => 4 * sg.len(),
        Curve::BSpline(b) => (b.ctrl.len() * 2).clamp(4, 64),
        _ => 8,
    };
    let mut ts: Vec<f64> = (0..=init)
        .map(|i| t0 + (t1 - t0) * i as f64 / init as f64)
        .collect();
    // refine by midpoint sagitta (bounded)
    let tol = tol.max(1e-9);
    for _ in 0..12 {
        let mut out = vec![ts[0]];
        let mut changed = false;
        for w in ts.windows(2) {
            let (pa, pb) = (c.eval(w[0]), c.eval(w[1]));
            let m = (w[0] + w[1]) * 0.5;
            if (c.eval(m) - (pa + pb) * 0.5).len() > tol && out.len() < 4096 {
                out.push(m);
                changed = true;
            }
            out.push(w[1]);
        }
        ts = out;
        if !changed {
            break;
        }
    }
    let mut pts: Vec<V3> = ts.iter().map(|&t| c.eval(t)).collect();
    let n = pts.len() - 1;
    pts[0] = s;
    pts[n] = e;
    if !same_sense {
        pts.reverse();
    }
    pts
}

#[derive(Clone, Debug)]
pub struct BSplineSurf {
    pub du: usize,
    pub dv: usize,
    /// rows over u, each row over v (homogeneous)
    pub ctrl: Vec<Vec<[f64; 4]>>,
    pub uk: Vec<f64>,
    pub vk: Vec<f64>,
    /// values derived once from the fields above (build with [`BSplineSurf::new`]; the fields are not changed
    /// after construction)
    memo: SurfMemo,
}

/// Q-226: per-surface values a foot-point search needs on every call – the coarse start grid over the whole
/// domain (625 evaluations per projected point otherwise) and the closed / periodic tests.
#[derive(Clone, Debug, Default)]
struct SurfMemo {
    grid: std::sync::OnceLock<Vec<V3>>,
    u_period: std::sync::OnceLock<Option<f64>>,
    v_period: std::sync::OnceLock<Option<f64>>,
}

impl BSplineSurf {
    pub fn new(
        du: usize,
        dv: usize,
        ctrl: Vec<Vec<[f64; 4]>>,
        uk: Vec<f64>,
        vk: Vec<f64>,
    ) -> BSplineSurf {
        BSplineSurf {
            du,
            dv,
            ctrl,
            uk,
            vk,
            memo: SurfMemo::default(),
        }
    }
    pub fn eval(&self, u: f64, v: f64) -> V3 {
        crate::uvfix::budget::spend(
            crate::uvfix::budget::NS_BSPLINE_CP * ((self.du + 1) * (self.dv + 1)) as u64,
        );
        // only the du + 1 rows of the u span are evaluated in v (same arithmetic as evaluating every row)
        dehomog(de_boor_with(self.du, self.ctrl.len(), &self.uk, u, |i| {
            de_boor(self.dv, &self.ctrl[i], &self.vk, v)
        }))
    }
    pub fn domain(&self) -> [f64; 4] {
        [
            self.uk[self.du],
            self.uk[self.ctrl.len()],
            self.vk[self.dv],
            self.vk[self.ctrl[0].len()],
        ]
    }
}

/// A free-form or derived surface evaluated numerically.
#[derive(Clone, Debug)]
pub enum PSurf {
    BSpline(BSplineSurf),
    /// σ(u, v) = C(u) + v·dir
    Extrusion {
        c: Curve,
        dir: V3,
    },
    /// σ(u, v) = rotation of C(v) by angle u about the frame's z axis
    Revolution {
        c: Curve,
        fr: Transform,
    },
    /// σ + d·n
    Offset {
        basis: Box<PSurf>,
        d: f64,
    },
    /// elementary surface given as a closed-form map (used by offsets of
    /// elementary surfaces that are kept generic)
    Plane {
        fr: Transform,
    },
}

/// Free-form surface reader (RECTANGULAR_TRIMMED_SURFACE resolves to its
/// basis; the face bounds do the trimming).
pub fn psurf(f: &StepFile, id: u64) -> Option<PSurf> {
    psurf_d(f, id, 0)
}

fn psurf_d(f: &StepFile, id: u64, depth: usize) -> Option<PSurf> {
    if depth > 8 {
        return None;
    }
    let r = f.get(id)?;
    if let Some(a) =
        attrs(r, "RECTANGULAR_TRIMMED_SURFACE").or_else(|| attrs(r, "CURVE_BOUNDED_SURFACE"))
    {
        return psurf_d(f, a.first()?.as_ref_id()?, depth + 1);
    }
    if let Some(a) = attrs(r, "OFFSET_SURFACE") {
        let basis = psurf_d(f, a.first()?.as_ref_id()?, depth + 1)?;
        return Some(PSurf::Offset {
            basis: Box::new(basis),
            d: a.get(1)?.as_f64()?,
        });
    }
    if let Some(a) = attrs(r, "PLANE") {
        return Some(PSurf::Plane {
            fr: placement(f, a.first()?.as_ref_id()?),
        });
    }
    if let Some(a) = attrs(r, "SURFACE_OF_LINEAR_EXTRUSION") {
        return Some(PSurf::Extrusion {
            c: curve(f, a.first()?.as_ref_id()?)?,
            dir: vector(f, a.get(1)?.as_ref_id()?)?,
        });
    }
    if let Some(a) = attrs(r, "SURFACE_OF_REVOLUTION") {
        let c = curve(f, a.first()?.as_ref_id()?)?;
        let ax = f
            .get(a.get(1)?.as_ref_id()?)?
            .part("AXIS1_PLACEMENT")?
            .clone();
        let o = point(f, ax.params.get(1)?.as_ref_id()?)?;
        let z = ax
            .params
            .get(2)
            .and_then(|x| x.as_ref_id())
            .and_then(|d| direction(f, d))
            .unwrap_or(V3::Z)
            .norm();
        return Some(PSurf::Revolution {
            c,
            fr: Transform::from_axes(o, z, crate::geom::any_perp(z)),
        });
    }
    if let Some((_, form)) = IMPLICIT_SURFACES.iter().find(|(l, _)| r.part(l).is_some()) {
        let (du, dv, rows) = match r {
            crate::p21::Record::Simple(p) => (
                p.params.get(1)?.as_f64()?,
                p.params.get(2)?.as_f64()?,
                p.params.get(3)?.as_list()?,
            ),
            crate::p21::Record::Complex(_) => {
                let b = r.part("B_SPLINE_SURFACE")?;
                (
                    b.params.first()?.as_f64()?,
                    b.params.get(1)?.as_f64()?,
                    b.params.get(2)?.as_list()?,
                )
            }
        };
        let (du, dv) = (du as usize, dv as usize);
        let ctrl = surface_ctrl(f, r, rows)?;
        let uk = implicit_knots(form, ctrl.len(), du)?;
        let vk = implicit_knots(form, ctrl.first()?.len(), dv)?;
        if ctrl.iter().any(|row| row.len() != ctrl[0].len()) {
            return None;
        }
        return Some(PSurf::BSpline(BSplineSurf::new(du, dv, ctrl, uk, vk)));
    }
    if r.part("B_SPLINE_SURFACE_WITH_KNOTS").is_some() {
        let (du, dv, rows, um, vm, uk, vk) = match r {
            crate::p21::Record::Simple(p) => (
                p.params.get(1)?.as_f64()?,
                p.params.get(2)?.as_f64()?,
                p.params.get(3)?.as_list()?,
                p.params.get(8)?.as_list()?,
                p.params.get(9)?.as_list()?,
                p.params.get(10)?.as_list()?,
                p.params.get(11)?.as_list()?,
            ),
            crate::p21::Record::Complex(_) => {
                let b = r.part("B_SPLINE_SURFACE")?;
                let k = r.part("B_SPLINE_SURFACE_WITH_KNOTS")?;
                (
                    b.params.first()?.as_f64()?,
                    b.params.get(1)?.as_f64()?,
                    b.params.get(2)?.as_list()?,
                    k.params.first()?.as_list()?,
                    k.params.get(1)?.as_list()?,
                    k.params.get(2)?.as_list()?,
                    k.params.get(3)?.as_list()?,
                )
            }
        };
        let (du, dv) = (du as usize, dv as usize);
        let ctrl = surface_ctrl(f, r, rows)?;
        let (uk, vk) = (expand_knots(um, uk), expand_knots(vm, vk));
        let nu = ctrl.len();
        let nv = ctrl.first()?.len();
        if du == 0
            || dv == 0
            || nu <= du
            || nv <= dv
            || ctrl.iter().any(|r| r.len() != nv)
            || uk.len() != nu + du + 1
            || vk.len() != nv + dv + 1
        {
            return None;
        }
        return Some(PSurf::BSpline(BSplineSurf::new(du, dv, ctrl, uk, vk)));
    }
    None
}

/// Homogeneous control net of a (rational) B-spline surface.
fn surface_ctrl(
    f: &StepFile,
    r: &crate::p21::Record,
    rows: &[Param],
) -> Option<Vec<Vec<[f64; 4]>>> {
    let wrows: Vec<Vec<f64>> = r
        .part("RATIONAL_B_SPLINE_SURFACE")
        .and_then(|w| w.params.first())
        .and_then(|l| l.as_list())
        .map(|l| {
            l.iter()
                .map(|row| {
                    row.as_list()
                        .map(|x| x.iter().filter_map(|v| v.as_f64()).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let mut ctrl = vec![];
    for (i, row) in rows.iter().enumerate() {
        let ids = refs(Some(row));
        let mut out = vec![];
        for (j, id) in ids.iter().enumerate() {
            let w = wrows.get(i).and_then(|r| r.get(j)).copied().unwrap_or(1.0);
            out.push(homog(point(f, *id)?, w));
        }
        ctrl.push(out);
    }
    (!ctrl.is_empty()).then_some(ctrl)
}

impl PSurf {
    pub fn eval(&self, u: f64, v: f64) -> V3 {
        match self {
            PSurf::BSpline(b) => b.eval(u, v),
            PSurf::Extrusion { c, dir } => c.eval(u) + *dir * v,
            PSurf::Revolution { c, fr } => {
                let q = fr.inverse().apply(c.eval(v));
                let (s, co) = u.sin_cos();
                fr.apply(v3(q.x * co - q.y * s, q.x * s + q.y * co, q.z))
            }
            PSurf::Offset { basis, d } => basis.eval(u, v) + basis.normal(u, v) * *d,
            PSurf::Plane { fr } => fr.apply(v3(u, v, 0.0)),
        }
    }
    /// Parameter box (u0, u1, v0, v1); unbounded directions are ±1e6 – the
    /// boundary decides the actual range.
    pub fn domain(&self) -> [f64; 4] {
        match self {
            PSurf::BSpline(b) => b.domain(),
            PSurf::Extrusion { c, .. } => {
                let (a, b) = c.domain().unwrap_or((-1e6, 1e6));
                [a, b, -1e6, 1e6]
            }
            PSurf::Revolution { c, .. } => {
                let (a, b) = c.domain().unwrap_or((-1e6, 1e6));
                [0.0, 2.0 * PI, a, b]
            }
            PSurf::Offset { basis, .. } => basis.domain(),
            PSurf::Plane { .. } => [-1e6, 1e6, -1e6, 1e6],
        }
    }
    /// Period in u, if the surface is closed in u.
    pub fn u_period(&self) -> Option<f64> {
        match self {
            PSurf::Revolution { .. } => Some(2.0 * PI),
            PSurf::Extrusion { c, .. } => c.period(),
            PSurf::Offset { basis, .. } => basis.u_period(),
            PSurf::BSpline(b) => *b.memo.u_period.get_or_init(|| {
                let [u0, u1, v0, v1] = b.domain();
                let closed = (0..=4).all(|k| {
                    let v = v0 + (v1 - v0) * k as f64 / 4.0;
                    (b.eval(u0, v) - b.eval(u1, v)).len() < 1e-7 * (1.0 + b.eval(u0, v).len())
                });
                closed.then_some(u1 - u0)
            }),
            PSurf::Plane { .. } => None,
        }
    }
    /// Period in v, if the surface is closed in v (surface of revolution of a
    /// closed profile, B-spline closed in v).
    pub fn v_period(&self) -> Option<f64> {
        match self {
            PSurf::Revolution { c, .. } => c.period(),
            PSurf::Extrusion { .. } | PSurf::Plane { .. } => None,
            PSurf::Offset { basis, .. } => basis.v_period(),
            PSurf::BSpline(b) => *b.memo.v_period.get_or_init(|| {
                let [u0, u1, v0, v1] = b.domain();
                let closed = (0..=4).all(|k| {
                    let u = u0 + (u1 - u0) * k as f64 / 4.0;
                    (b.eval(u, v0) - b.eval(u, v1)).len() < 1e-7 * (1.0 + b.eval(u, v0).len())
                });
                closed.then_some(v1 - v0)
            }),
        }
    }
    fn step(&self) -> (f64, f64) {
        let [u0, u1, v0, v1] = self.domain();
        let su = if (u1 - u0) < 1e5 {
            (u1 - u0) * 1e-6
        } else {
            1e-6
        };
        let sv = if (v1 - v0) < 1e5 {
            (v1 - v0) * 1e-6
        } else {
            1e-6
        };
        (su.max(1e-12), sv.max(1e-12))
    }
    /// Partial derivatives by central differences.
    pub fn derivs(&self, u: f64, v: f64) -> (V3, V3) {
        if let PSurf::Offset { basis, .. } = self {
            // nested finite differences of the offset normal are noise
            // dominated; the basis tangents span the same tangent plane
            return basis.derivs(u, v);
        }
        let (hu, hv) = self.step();
        let su = (self.eval(u + hu, v) - self.eval(u - hu, v)) * (0.5 / hu);
        let sv = (self.eval(u, v + hv) - self.eval(u, v - hv)) * (0.5 / hv);
        (su, sv)
    }
    /// Unit normal Su × Sv (nudged off degenerate points such as poles).
    pub fn normal(&self, u: f64, v: f64) -> V3 {
        if let PSurf::Offset { basis, .. } = self {
            // an offset surface shares the basis normal (|d| below the
            // smallest curvature radius)
            return basis.normal(u, v);
        }
        let (su, sv) = self.derivs(u, v);
        let n = su.cross(sv);
        if n.len() > 1e-14 * (1.0 + su.len() * sv.len()) {
            return n.norm();
        }
        let [u0, u1, v0, v1] = self.domain();
        let du = if u1 - u0 < 1e5 {
            (u1 - u0) * 1e-4
        } else {
            1e-4
        };
        let dv = if v1 - v0 < 1e5 {
            (v1 - v0) * 1e-4
        } else {
            1e-4
        };
        let vv = if v + dv <= v1 { v + dv } else { v - dv };
        let uu = if u + du <= u1 { u + du } else { u - du };
        let (a, b) = self.derivs(uu, vv);
        a.cross(b).norm()
    }
    /// Up to `k` (u, v) starts from a coarse grid over `win` (u0, u1, v0, v1):
    /// the grid's local minima of the distance, nearest first. Several starts
    /// from distinct basins (Q-226): on a strongly curved or self-overlapping
    /// surface the nearest grid point often lies in the basin of a wrong
    /// local minimum.
    fn grid_guesses(&self, p: V3, win: [f64; 4], k: usize) -> Vec<[f64; 2]> {
        let n = 24;
        let at = |i: usize, j: usize| {
            [
                win[0] + (win[1] - win[0]) * i as f64 / n as f64,
                win[2] + (win[3] - win[2]) * j as f64 / n as f64,
            ]
        };
        let pts = |w: [f64; 4]| -> Vec<V3> {
            let mut v = Vec::with_capacity((n + 1) * (n + 1));
            for i in 0..=n {
                for j in 0..=n {
                    let q = [
                        w[0] + (w[1] - w[0]) * i as f64 / n as f64,
                        w[2] + (w[3] - w[2]) * j as f64 / n as f64,
                    ];
                    v.push(self.eval(q[0], q[1]));
                }
            }
            v
        };
        // the grid over the whole domain is the same for every point: evaluated once per surface
        let whole = match self {
            PSurf::BSpline(b) if b.domain().map(f64::to_bits) == win.map(f64::to_bits) => {
                Some(b.memo.grid.get_or_init(|| pts(win)))
            }
            _ => None,
        };
        let own;
        let grid = match whole {
            Some(g) => g,
            None => {
                own = pts(win);
                &own
            }
        };
        let mut d = vec![f64::INFINITY; (n + 1) * (n + 1)];
        for (x, g) in d.iter_mut().zip(grid) {
            let e = (*g - p).len();
            if !e.is_nan() {
                *x = e;
            }
        }
        let mut mins: Vec<(f64, [f64; 2])> = vec![];
        for i in 0..=n {
            for j in 0..=n {
                let x = d[i * (n + 1) + j];
                let local = (i.saturating_sub(1)..=(i + 1).min(n)).all(|a| {
                    (j.saturating_sub(1)..=(j + 1).min(n))
                        .all(|b| (a, b) == (i, j) || d[a * (n + 1) + b] >= x)
                });
                if local {
                    mins.push((x, at(i, j)));
                }
            }
        }
        if mins.is_empty() {
            mins.push((0.0, at(0, 0)));
        }
        mins.sort_by(|a, b| a.0.total_cmp(&b.0));
        mins.into_iter().take(k.max(1)).map(|x| x.1).collect()
    }
    /// Damped Gauss-Newton (Levenberg-Marquardt) foot-point iteration: a step
    /// is taken only when it brings the point closer (Q-226: the undamped
    /// iteration overshot on strongly curved B-splines and ended far from the
    /// foot point); returns (uv, distance).
    fn newton(
        &self,
        p: V3,
        mut uv: [f64; 2],
        win: [f64; 4],
        (u_per, v_per): (Option<f64>, Option<f64>),
    ) -> ([f64; 2], f64) {
        let mut dist = (self.eval(uv[0], uv[1]) - p).len();
        let mut lam = 1e-3;
        for _ in 0..60 {
            if !dist.is_finite() {
                break;
            }
            let r = self.eval(uv[0], uv[1]) - p;
            let (su, sv) = self.derivs(uv[0], uv[1]);
            let (a, b, c) = (su.dot(su), su.dot(sv), sv.dot(sv));
            let (g0, g1) = (su.dot(r), sv.dot(r));
            let (a, c) = (a * (1.0 + lam), c * (1.0 + lam));
            let det = a * c - b * b;
            if det.abs() < 1e-300 || !det.is_finite() {
                break;
            }
            let du = (c * g0 - b * g1) / det;
            let dv = (a * g1 - b * g0) / det;
            // periodic in u: wrap instead of clamping at the seam
            let nu = match u_per {
                Some(per) => win[0] + (uv[0] - du - win[0]).rem_euclid(per),
                None => clampf(uv[0] - du, win[0], win[1]),
            };
            let nv = match v_per {
                Some(per) => win[2] + (uv[1] - dv - win[2]).rem_euclid(per),
                None => clampf(uv[1] - dv, win[2], win[3]),
            };
            let moved = (nu - uv[0])
                .abs()
                .min(u_per.map_or(f64::MAX, |p| p - (nu - uv[0]).abs()))
                + (nv - uv[1])
                    .abs()
                    .min(v_per.map_or(f64::MAX, |p| p - (nv - uv[1]).abs()));
            let nd = (self.eval(nu, nv) - p).len();
            if nd < dist {
                uv = [nu, nv];
                dist = nd;
                lam = (lam * 0.3).max(1e-12);
                if moved < 1e-14 * (1.0 + uv[0].abs() + uv[1].abs()) {
                    break;
                }
            } else {
                lam *= 10.0;
                if lam > 1e12 || moved < 1e-14 * (1.0 + uv[0].abs() + uv[1].abs()) {
                    break;
                }
            }
        }
        (uv, dist)
    }
    /// (u, v) of the foot point of `p`; `guess` from a neighbouring point
    /// speeds up and stabilises the search along a boundary.
    pub fn project(&self, p: V3, guess: Option<[f64; 2]>) -> [f64; 2] {
        match self {
            PSurf::Plane { fr } => {
                let q = fr.inverse().apply(p);
                return [q.x, q.y];
            }
            PSurf::Extrusion { c, dir } => {
                let dn = dir.norm();
                let dl = dir.len().max(1e-300);
                // closest curve parameter in the plane perpendicular to dir
                let perp = |x: V3| x - dn * x.dot(dn);
                let g = |t: f64| perp(c.eval(t) - p).len();
                let u = match c {
                    Curve::Line { .. } => c.project(p),
                    _ => {
                        let (a, b) = c.domain().unwrap_or((-1e3, 1e3));
                        warm_or_sampled(a, b, guess.map(|g| g[0]), 1e-7 * (1.0 + p.len()), g)
                    }
                };
                let v = (p - c.eval(u)).dot(dn) / dl;
                return [u, v];
            }
            PSurf::Revolution { c, fr } => {
                let inv = fr.inverse();
                let q = inv.apply(p);
                let (rho, z, phi) = (q.x.hypot(q.y), q.z, q.y.atan2(q.x));
                let g = |t: f64| {
                    let cq = inv.apply(c.eval(t));
                    (cq.x.hypot(cq.y) - rho).hypot(cq.z - z)
                };
                let (a, b) = c.domain().unwrap_or((-1e3, 1e3));
                let v = warm_or_sampled(a, b, guess.map(|g| g[1]), 1e-7 * (1.0 + p.len()), g);
                let cq = inv.apply(c.eval(v));
                let u = (phi - cq.y.atan2(cq.x)).rem_euclid(2.0 * PI);
                return [u, v];
            }
            PSurf::Offset { basis, d } => {
                let mut uv = basis.project(p, guess);
                for _ in 0..3 {
                    let q = p - basis.normal(uv[0], uv[1]) * *d;
                    uv = basis.project(q, Some(uv));
                }
                return uv;
            }
            PSurf::BSpline(_) => {}
        }
        let win = self.domain();
        let per = (self.u_period(), self.v_period());
        let exact = (1e-7 * (1.0 + p.len())).max(1e-6);
        // boundary points come from edge curves that lie on the surface only
        // within the modelling tolerance: a warm foot point that close is
        // the foot point (searching again could jump to an overlapping sheet)
        let near = (1e-5 * (1.0 + p.len())).max(exact);
        let mut cands: Vec<([f64; 2], f64)> = Vec::with_capacity(10);
        if let Some(g) = guess {
            let r = self.newton(p, g, win, per);
            if r.1 < near {
                return r.0;
            }
            cands.push(r);
        }
        for g in self.grid_guesses(p, win, 8) {
            let r = self.newton(p, g, win, per);
            if r.1 < exact && guess.is_none() {
                return r.0;
            }
            cands.push(r);
        }
        let best = |c: &[([f64; 2], f64)]| {
            c.iter()
                .copied()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((win_mid(win), f64::INFINITY))
        };
        let (uv, d) = best(&cands);
        if d >= near {
            // finer local grid around the best and retry
            let w = [(win[1] - win[0]) / 24.0, (win[3] - win[2]) / 24.0];
            let sub = [
                (uv[0] - w[0]).max(win[0]),
                (uv[0] + w[0]).min(win[1]),
                (uv[1] - w[1]).max(win[2]),
                (uv[1] + w[1]).min(win[3]),
            ];
            for g in self.grid_guesses(p, sub, 2) {
                cands.push(self.newton(p, g, win, per));
            }
        }
        let (uv, d) = best(&cands);
        // several foot points equally close (a surface whose parameter range
        // overlaps itself): the one next to the neighbouring point keeps the
        // loop untangled in parameter space
        match guess {
            Some(g) => cands
                .iter()
                .filter(|c| c.1 <= d + near)
                .min_by(|a, b| {
                    let da = (a.0[0] - g[0]).hypot(a.0[1] - g[1]);
                    let db = (b.0[0] - g[0]).hypot(b.0[1] - g[1]);
                    da.total_cmp(&db)
                })
                .map_or(uv, |c| c.0),
            None => uv,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bspline_quarter_circle_rational() {
        // exact rational quadratic quarter circle
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let c = BSplineCurve {
            deg: 2,
            ctrl: vec![
                homog(V3::X, 1.0),
                homog(v3(1.0, 1.0, 0.0), w),
                homog(V3::Y, 1.0),
            ],
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        };
        for k in 0..=10 {
            let p = c.eval(k as f64 / 10.0);
            assert!((p.len() - 1.0).abs() < 1e-12, "{p:?}");
        }
        let cc = Curve::BSpline(c);
        let t = cc.project(v3(0.5f64.sqrt(), 0.5f64.sqrt(), 0.0));
        assert!((t - 0.5).abs() < 1e-6, "{t}");
    }

    #[test]
    fn composite_and_trimmed_sampling() {
        let circ = Curve::Circle {
            fr: Transform::IDENTITY,
            r: 2.0,
        };
        let tr = Curve::Trimmed {
            basis: Box::new(circ),
            t0: 0.0,
            t1: PI,
        };
        let line = Curve::Trimmed {
            basis: Box::new(Curve::Line {
                p: v3(-2.0, 0.0, 0.0),
                d: V3::X,
            }),
            t0: 0.0,
            t1: 4.0,
        };
        let comp = Curve::Composite(vec![(tr, true), (line, true)]);
        assert!((comp.eval(0.0) - v3(2.0, 0.0, 0.0)).len() < 1e-12);
        assert!((comp.eval(1.0) - v3(-2.0, 0.0, 0.0)).len() < 1e-12);
        assert!((comp.eval(1.5) - v3(0.0, 0.0, 0.0)).len() < 1e-12);
        let s = sample_curve(&comp, v3(2.0, 0.0, 0.0), v3(0.0, 0.0, 0.0), true, 1e-3);
        assert!(s.len() > 20);
        for p in &s {
            assert!(p.y >= -1e-9 && (p.y < 1e-9 || (p.len() - 2.0).abs() < 1e-9));
        }
    }

    /// A rational bicubic × biquadratic patch with uneven knots, uneven weights and a wavy shape.
    fn wavy_patch() -> BSplineSurf {
        let (nu, nv) = (9, 7);
        let ctrl: Vec<Vec<[f64; 4]>> = (0..nu)
            .map(|i| {
                (0..nv)
                    .map(|j| {
                        let (x, y) = (i as f64, j as f64 * 1.3);
                        let z = (0.9 * x).sin() * (0.7 * y).cos() + 0.1 * (i * j) as f64;
                        homog(v3(x, y, z), 0.6 + 0.15 * ((i + 2 * j) % 5) as f64)
                    })
                    .collect()
            })
            .collect();
        let uk = vec![
            0.0, 0.0, 0.0, 0.0, 0.1, 0.25, 0.3, 0.6, 0.85, 1.0, 1.0, 1.0, 1.0,
        ];
        let vk = vec![0.0, 0.0, 0.0, 0.2, 0.2, 0.55, 0.7, 1.0, 1.0, 1.0];
        BSplineSurf::new(3, 2, ctrl, uk, vk)
    }

    /// Q-226: the span-limited, allocation-free evaluation gives the very same bits as evaluating every row in v
    /// and then the column in u (the mesh of every face stays identical).
    #[test]
    fn bspline_surface_evaluation_of_the_span_rows_equals_evaluating_every_row() {
        let b = wavy_patch();
        let full = |u: f64, v: f64| {
            let col: Vec<[f64; 4]> = b
                .ctrl
                .iter()
                .map(|row| de_boor(b.dv, row, &b.vk, v))
                .collect();
            dehomog(de_boor(b.du, &col, &b.uk, u))
        };
        let mut n = 0;
        for i in -3..=103 {
            for j in -3..=103 {
                let (u, v) = (i as f64 / 100.0, j as f64 / 100.0 + 1e-9 * i as f64);
                let (a, c) = (b.eval(u, v), full(u, v));
                assert_eq!(
                    [a.x, a.y, a.z].map(f64::to_bits),
                    [c.x, c.y, c.z].map(f64::to_bits),
                    "({u}, {v})"
                );
                n += 1;
            }
        }
        // knots themselves (span boundaries) and a high degree that leaves the stack path
        for &u in &b.uk {
            for &v in &b.vk {
                assert_eq!(b.eval(u, v), full(u, v), "knot ({u}, {v})");
            }
        }
        let deg = DE_BOOR_STACK + 2;
        let ctrl: Vec<[f64; 4]> = (0..deg + 3)
            .map(|k| {
                homog(
                    v3(k as f64, (k * k) as f64 * 0.1, 1.0),
                    1.0 + 0.01 * k as f64,
                )
            })
            .collect();
        let mut kn = vec![0.0; deg + 1];
        kn.extend([0.3, 0.5]);
        kn.extend(vec![1.0; deg + 1]);
        let run = |t: f64| {
            let (t, k) = de_boor_span(deg, ctrl.len(), &kn, t);
            let mut d: Vec<[f64; 4]> = (0..=deg)
                .map(|j| ctrl[(j + k).saturating_sub(deg).min(ctrl.len() - 1)])
                .collect();
            de_boor_run(deg, &kn, t, k, &mut d)
        };
        for k in 0..=20 {
            let t = k as f64 / 20.0;
            assert_eq!(de_boor(deg, &ctrl, &kn, t), run(t), "degree {deg} at {t}");
        }
        assert!(n > 10_000);
    }

    /// Q-226: the whole-domain start grid kept per surface gives the same foot points as a surface that has to
    /// evaluate it first, and as a search over the grid recomputed for every point.
    #[test]
    fn bspline_foot_points_with_the_kept_start_grid_equal_a_fresh_search() {
        let warm = PSurf::BSpline(wavy_patch());
        for k in 0..60 {
            let p = v3(
                0.13 * k as f64,
                7.9 - 0.11 * k as f64,
                ((k % 7) as f64 - 3.0) * 0.4,
            );
            let cold = PSurf::BSpline(wavy_patch());
            let a = warm.project(p, None);
            let c = cold.project(p, None);
            assert_eq!(a.map(f64::to_bits), c.map(f64::to_bits), "point {k}");
            // the same window with -0.0 for its lower u bound (same values, other bits) bypasses the kept grid
            let win = warm.domain();
            assert_eq!(win[0].to_bits(), 0.0f64.to_bits());
            let fresh = [-0.0, win[1], win[2], win[3]];
            assert_eq!(
                warm.grid_guesses(p, win, 8),
                warm.grid_guesses(p, fresh, 8),
                "point {k}"
            );
        }
        assert_eq!(warm.u_period(), None);
        assert_eq!(warm.v_period(), None);
    }

    #[test]
    fn bspline_surface_projection() {
        // bilinear patch z = x·y on [0,1]²
        let ctrl = vec![
            vec![homog(v3(0.0, 0.0, 0.0), 1.0), homog(v3(0.0, 1.0, 0.0), 1.0)],
            vec![homog(v3(1.0, 0.0, 0.0), 1.0), homog(v3(1.0, 1.0, 1.0), 1.0)],
        ];
        let s = PSurf::BSpline(BSplineSurf::new(
            1,
            1,
            ctrl,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        ));
        let p = s.eval(0.3, 0.7);
        assert!((p - v3(0.3, 0.7, 0.21)).len() < 1e-12);
        let uv = s.project(p, None);
        assert!(
            (uv[0] - 0.3).abs() < 1e-8 && (uv[1] - 0.7).abs() < 1e-8,
            "{uv:?}"
        );
        let n = s.normal(0.3, 0.7);
        assert!((n - v3(-0.7, -0.3, 1.0).norm()).len() < 1e-6, "{n:?}");
    }

    /// A cubic sleeve wrapping 380° (the parameter range overlaps itself, as
    /// in kernel-extended surfaces) with a bulge: boundary points slightly off
    /// the surface (edge geometry within the modelling tolerance) projected
    /// along a closed loop with warm guesses, as the face mesher does. Q-226:
    /// the plain Gauss-Newton search lost ~25 % of such points (foot points
    /// 1 mm off on a 11 mm part) and jumped between the overlapping sheets,
    /// which tangled the loop in parameter space and folded the mesh.
    #[test]
    fn projection_follows_a_wrapped_sleeve_loop() {
        let nu = 14;
        let sweep = 380f64.to_radians();
        let ctrl: Vec<Vec<[f64; 4]>> = (0..nu)
            .map(|i| {
                let a = sweep * i as f64 / (nu - 1) as f64;
                let (sn, cs) = a.sin_cos();
                [(4.0, 0.0), (5.5, 2.5), (4.0, 5.0)]
                    .iter()
                    .map(|&(r, z)| homog(v3(r * cs, r * sn, z), 1.0))
                    .collect()
            })
            .collect();
        let mut uk = vec![0.0; 4];
        uk.extend((1..nu - 3).map(|k| k as f64 / (nu - 3) as f64));
        uk.extend([1.0; 4]);
        let s = PSurf::BSpline(BSplineSurf::new(
            3,
            2,
            ctrl,
            uk,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ));
        // closed loop in (u, v): bottom left→right, up, top right→left, down
        let mut loop_uv: Vec<[f64; 2]> = vec![];
        let n = 70;
        for k in 0..n {
            loop_uv.push([0.02 + 0.96 * k as f64 / n as f64, 0.15]);
        }
        for k in 0..n {
            loop_uv.push([0.98, 0.15 + 0.7 * k as f64 / n as f64]);
        }
        for k in 0..n {
            loop_uv.push([0.98 - 0.96 * k as f64 / n as f64, 0.85]);
        }
        for k in 0..n {
            loop_uv.push([0.02, 0.85 - 0.7 * k as f64 / n as f64]);
        }
        let mut guess = None;
        let (mut worst, mut jumps) = (0.0f64, 0);
        let mut prev: Option<[f64; 2]> = None;
        for (k, q) in loop_uv.iter().enumerate() {
            // 50 µm off the surface, alternating sides
            let off = if k % 2 == 0 { 5e-5 } else { -5e-5 };
            let p = s.eval(q[0], q[1]) + s.normal(q[0], q[1]) * off;
            let uv = s.project(p, guess);
            guess = Some(uv);
            worst = worst.max((s.eval(uv[0], uv[1]) - p).len());
            if let Some(pr) = prev {
                if (uv[0] - pr[0]).abs() > 0.25 || (uv[1] - pr[1]).abs() > 0.25 {
                    jumps += 1;
                }
            }
            prev = Some(uv);
        }
        assert!(worst < 1e-4, "worst foot-point distance {worst}");
        assert_eq!(jumps, 0, "jumps between overlapping sheets");
    }

    #[test]
    fn implicit_knot_forms() {
        assert_eq!(
            implicit_knots("BEZIER", 4, 3).unwrap(),
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(
            implicit_knots("BEZIER", 7, 3).unwrap(),
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0]
        );
        assert_eq!(
            implicit_knots("QUASI_UNIFORM", 5, 2).unwrap(),
            vec![0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0]
        );
        assert_eq!(
            implicit_knots("UNIFORM", 4, 2).unwrap(),
            vec![-2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0]
        );
        assert!(implicit_knots("BEZIER", 6, 3).is_none());
        // a Bézier curve read from STEP equals the explicit-knot B-spline
        let txt = "ISO-10303-21;HEADER;ENDSEC;DATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));#2=CARTESIAN_POINT('',(1.,2.,0.));#3=CARTESIAN_POINT('',(3.,2.,0.));#4=CARTESIAN_POINT('',(4.,0.,0.));\n#5=BEZIER_CURVE('',3,(#1,#2,#3,#4),.UNSPECIFIED.,.F.,.F.);\n#6=B_SPLINE_CURVE_WITH_KNOTS('',3,(#1,#2,#3,#4),.UNSPECIFIED.,.F.,.F.,(4,4),(0.,1.),.UNSPECIFIED.);\nENDSEC;END-ISO-10303-21;";
        let f = crate::p21::parse(txt).unwrap();
        let (a, b) = (curve(&f, 5).unwrap(), curve(&f, 6).unwrap());
        for k in 0..=8 {
            let t = k as f64 / 8.0;
            assert!((a.eval(t) - b.eval(t)).len() < 1e-12);
        }
        assert!((a.eval(0.5) - v3(2.0, 1.5, 0.0)).len() < 1e-12);
    }

    #[test]
    fn offset_surface_normals_are_stable() {
        // offset of a doubly curved rational patch: the normal must equal the
        // basis normal (nested finite differences used to be noise)
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let row = |x: f64| {
            vec![
                homog(v3(x, 1.0, 0.0), 1.0),
                homog(v3(x, 1.0, 1.0), w),
                homog(v3(x, 0.0, 1.0), 1.0),
            ]
        };
        let ctrl = [row(0.0), row(0.5), row(1.0)];
        let basis = PSurf::BSpline(BSplineSurf::new(
            1,
            2,
            vec![ctrl[0].clone(), ctrl[2].clone()],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ));
        let off = PSurf::Offset {
            basis: Box::new(basis.clone()),
            d: 0.25,
        };
        for k in 1..10 {
            let (u, v) = (k as f64 / 10.0, 1.0 - k as f64 / 10.0);
            let n = off.normal(u, v);
            assert!((n - basis.normal(u, v)).len() < 1e-9);
            // quarter cylinder of radius 1 about the x axis → offset radius 1.25 (or 0.75)
            let p = off.eval(u, v);
            let r = p.y.hypot(p.z);
            assert!((r - 1.25).abs() < 1e-6 || (r - 0.75).abs() < 1e-6, "{r}");
            let uv = off.project(p, None);
            assert!((off.eval(uv[0], uv[1]) - p).len() < 1e-6);
        }
    }
}
