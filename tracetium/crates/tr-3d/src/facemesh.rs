//! Own tessellator for faces on elementary surfaces (plane, cylinder, cone,
//! sphere, torus) – the fallback for faces truck leaves unmeshed.
//!
//! Boundary edges are sampled in 3D, mapped to the surface's (u, v)
//! parameters analytically (angles unwrapped around the largest gap so the
//! face is continuous), holes are bridged into the outer polygon, the polygon
//! is ear-clipped and every triangle uniformly subdivided until the chord
//! error is below the tolerance. Not watertight with neighbouring faces – it
//! is meant for display only.

use crate::geom::{v3, Transform, V3};
use crate::mesh::Mesh;
use crate::p21::{Param, StepFile};
use crate::pgeom::PSurf;
use crate::scene::placement;
use std::cell::Cell;
use std::f64::consts::PI;

fn refs(p: Option<&Param>) -> Vec<u64> {
    match p {
        Some(Param::List(l)) => l.iter().filter_map(|x| x.as_ref_id()).collect(),
        Some(Param::Ref(r)) => vec![*r],
        _ => vec![],
    }
}

fn point(f: &StepFile, id: u64) -> Option<V3> {
    let mut r = f.get(id)?;
    // VERTEX_POINT → point; a (malformed) vertex referring to a vertex is
    // followed a few steps only (cycles)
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

#[derive(Clone, Copy, Debug)]
enum Kind {
    Plane,
    Cylinder {
        r: f64,
    },
    Cone {
        r: f64,
        tan: f64,
    },
    Sphere {
        r: f64,
    },
    /// `outer`: for a self-intersecting (degenerate) torus, small > big, the
    /// branch a whole-domain face covers and ties go to (apple = true,
    /// lemon = false; DEGENERATE_TOROIDAL_SURFACE select_outer)
    Torus {
        big: f64,
        small: f64,
        outer: bool,
    },
    /// free-form / derived surface evaluated by [`crate::pgeom::PSurf`]
    Generic,
}

struct Surf {
    kind: Kind,
    fr: Transform,
    inv: Transform,
    /// angle offsets for unwrapping u (and v for tori); for generic surfaces
    /// the u offset of a periodic surface
    u0: f64,
    v0: f64,
    gen: Option<PSurf>,
    /// u period of a generic surface
    u_per: Option<f64>,
    /// v period of a generic surface
    v_per: Option<f64>,
    /// last foot point (raw parameters) – start guess for the next projection
    last: Cell<Option<[f64; 2]>>,
}

fn wrap_p(a: f64, per: f64) -> f64 {
    let t = a.rem_euclid(per);
    if t.is_nan() {
        0.0
    } else {
        t
    }
}

/// Map a difference into (−per/2, per/2].
fn principal(d: f64, per: f64) -> f64 {
    let t = (d + per * 0.5).rem_euclid(per) - per * 0.5;
    if t.is_nan() {
        0.0
    } else {
        t
    }
}

impl Surf {
    fn raw_angles(&self, p: V3) -> (f64, f64, f64) {
        if let Some(g) = &self.gen {
            let uv = g.project(p, self.last.get());
            self.last.set(Some(uv));
            // third value: "distance from the axis" analogue – |σu| relative
            // to |σv|, ~0 at a pole of a revolved / collapsed surface
            let (su, sv) = g.derivs(uv[0], uv[1]);
            let ratio = su.len() / (su.len() + sv.len() + 1e-300);
            return (uv[0], uv[1], if ratio < 1e-6 { 0.0 } else { 1.0 });
        }
        let q = self.inv.apply(p);
        let u = q.y.atan2(q.x);
        let rho = q.x.hypot(q.y);
        match self.kind {
            Kind::Torus { big, small, outer } if small > big => {
                // degenerate torus: a point lies on the outer branch (u = its
                // angle) or on the inner one (u + π, big + small·cos v < 0)
                let d_out = ((rho - big).hypot(q.z) - small).abs();
                let d_in = ((rho + big).hypot(q.z) - small).abs();
                let tie = (d_out - d_in).abs() < 1e-9 * (1.0 + small);
                if (tie && !outer) || (!tie && d_in < d_out) {
                    (u + PI, q.z.atan2(-rho - big), rho)
                } else {
                    (u, q.z.atan2(rho - big), rho)
                }
            }
            Kind::Torus { big, .. } => (u, (q.z).atan2(rho - big), rho),
            Kind::Sphere { .. } => (u, q.z.atan2(rho), rho),
            _ => (u, q.z, rho),
        }
    }
    /// Raw generic u (unwrapped offset + u0) mapped back into the domain of
    /// a periodic surface.
    fn gen_u(&self, u_off: f64) -> f64 {
        let u = u_off + self.u0;
        match (self.u_per, &self.gen) {
            (Some(per), Some(g)) => {
                let lo = g.domain()[0];
                lo + (u - lo).rem_euclid(per)
            }
            _ => u,
        }
    }
    /// Raw generic v (offset + v0) mapped back into the domain of a surface
    /// periodic in v.
    fn gen_v(&self, v_off: f64) -> f64 {
        let v = v_off + self.v0;
        match (self.v_per, &self.gen) {
            (Some(per), Some(g)) => {
                let lo = g.domain()[2];
                lo + (v - lo).rem_euclid(per)
            }
            _ => v,
        }
    }
    /// period of the second parameter (None: not periodic)
    fn v_period(&self) -> Option<f64> {
        match self.kind {
            Kind::Generic => self.v_per,
            Kind::Torus { .. } => Some(2.0 * PI),
            _ => None,
        }
    }
    /// period of the first parameter (None: not periodic)
    fn u_period(&self) -> Option<f64> {
        match self.kind {
            Kind::Plane => None,
            Kind::Generic => self.u_per,
            _ => Some(2.0 * PI),
        }
    }
    fn eval(&self, uv: [f64; 2]) -> (V3, V3) {
        let (p, n) = match self.kind {
            Kind::Generic => {
                let g = self.gen.as_ref().expect("generic surface");
                let (u, v) = (self.gen_u(uv[0]), self.gen_v(uv[1]));
                return (g.eval(u, v), g.normal(u, v));
            }
            Kind::Plane => (v3(uv[0], uv[1], 0.0), V3::Z),
            Kind::Cylinder { r } => {
                let (s, c) = (uv[0] + self.u0).sin_cos();
                (v3(r * c, r * s, uv[1]), v3(c, s, 0.0))
            }
            Kind::Cone { r, tan } => {
                let (s, c) = (uv[0] + self.u0).sin_cos();
                let rr = r + uv[1] * tan;
                (v3(rr * c, rr * s, uv[1]), v3(c, s, -tan).norm())
            }
            Kind::Sphere { r } => {
                let (s, c) = (uv[0] + self.u0).sin_cos();
                let (sv, cv) = uv[1].sin_cos();
                let n = v3(cv * c, cv * s, sv);
                (n * r, n)
            }
            Kind::Torus { big, small, .. } => {
                let (s, c) = (uv[0] + self.u0).sin_cos();
                let (sv, cv) = (uv[1] + self.v0).sin_cos();
                // σu × σv ∝ (big + small·cos v)·n: flips on the inner branch
                // of a degenerate torus
                let n = v3(cv * c, cv * s, sv) * if big + small * cv < 0.0 { -1.0 } else { 1.0 };
                (
                    v3((big + small * cv) * c, (big + small * cv) * s, small * sv),
                    n,
                )
            }
        };
        (self.fr.apply(p), self.fr.apply_vec(n))
    }
    fn curvature_radius(&self) -> f64 {
        match self.kind {
            Kind::Plane => f64::INFINITY,
            Kind::Cylinder { r } | Kind::Sphere { r } => r,
            Kind::Cone { r, .. } => r.max(1e-3),
            Kind::Torus { small, .. } => small,
            Kind::Generic => 1.0,
        }
    }
}

/// Elementary surface kind + frame; RECTANGULAR_TRIMMED_SURFACE resolves to
/// its basis (the face bounds trim), OFFSET_SURFACE of an elementary
/// surface is again elementary (plane moved along its normal, radii grown;
/// cone: r + d / cos α with the same frame and angle).
fn surface(f: &StepFile, sid: u64) -> Option<(Kind, Transform)> {
    surface_d(f, sid, 0)
}

fn surface_d(f: &StepFile, sid: u64, depth: usize) -> Option<(Kind, Transform)> {
    if depth > 8 {
        return None;
    }
    let r = f.get(sid)?;
    let n = r.name()?;
    let p = r.params();
    let g = |i: usize| p.get(i).and_then(|x| x.as_f64());
    if n == "RECTANGULAR_TRIMMED_SURFACE" || n == "CURVE_BOUNDED_SURFACE" {
        // the face bounds trim; only the basis matters here
        return surface_d(f, p.get(1)?.as_ref_id()?, depth + 1);
    }
    if n == "OFFSET_SURFACE" {
        let (k, fr) = surface_d(f, p.get(1)?.as_ref_id()?, depth + 1)?;
        let d = g(2)?;
        let k = match k {
            Kind::Plane => {
                return Some((
                    Kind::Plane,
                    Transform::translation(fr.apply_vec(V3::Z) * d).then_after(&fr),
                ))
            }
            Kind::Cylinder { r } => Kind::Cylinder { r: r + d },
            Kind::Sphere { r } => Kind::Sphere { r: r + d },
            Kind::Torus { big, small, outer } => Kind::Torus {
                big,
                small: small + d,
                outer,
            },
            Kind::Cone { r, tan } => Kind::Cone {
                r: r + d * (1.0 + tan * tan).sqrt(),
                tan,
            },
            Kind::Generic => return None,
        };
        let ok = match k {
            Kind::Cylinder { r } | Kind::Sphere { r } => r > 0.0,
            Kind::Torus { small, .. } => small > 0.0,
            _ => true,
        };
        return ok.then_some((k, fr));
    }
    let k = match n {
        "PLANE" => Kind::Plane,
        "CYLINDRICAL_SURFACE" => Kind::Cylinder { r: g(2)? },
        "CONICAL_SURFACE" => Kind::Cone {
            r: g(2)?,
            tan: g(3)?.tan(),
        },
        "SPHERICAL_SURFACE" => Kind::Sphere { r: g(2)? },
        "TOROIDAL_SURFACE" => Kind::Torus {
            big: g(2)?,
            small: g(3)?,
            outer: true,
        },
        // ISO 10303-42: major < minor, select_outer picks the apple (T) or lemon (F)
        "DEGENERATE_TOROIDAL_SURFACE" => Kind::Torus {
            big: g(2)?,
            small: g(3)?,
            outer: p.get(4).and_then(|x| x.as_enum()) != Some("F"),
        },
        _ => return None,
    };
    Some((k, placement(f, p.get(1)?.as_ref_id()?)))
}

/// Signed area of a 2D polygon.
fn area2(p: &[[f64; 2]]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum::<f64>()
        * 0.5
}

fn seg_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let cr = |o: [f64; 2], p: [f64; 2], q: [f64; 2]| {
        (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    };
    let (d1, d2, d3, d4) = (cr(c, d, a), cr(c, d, b), cr(a, b, c), cr(a, b, d));
    ((d1 > 1e-15 && d2 < -1e-15) || (d1 < -1e-15 && d2 > 1e-15))
        && ((d3 > 1e-15 && d4 < -1e-15) || (d3 < -1e-15 && d4 > 1e-15))
}

/// Merge holes (CW) into the outer polygon (CCW) with bridge edges; the
/// result lists (loop, index) of every polygon vertex (bridge ends twice).
fn bridge(loops: &[Vec<[f64; 2]>]) -> Vec<(usize, usize)> {
    let pt = |t: (usize, usize)| loops[t.0][t.1];
    let mut outer: Vec<(usize, usize)> = (0..loops[0].len()).map(|i| (0, i)).collect();
    let mut holes: Vec<usize> = (1..loops.len()).filter(|&h| !loops[h].is_empty()).collect();
    let maxx = |h: usize| loops[h].iter().map(|p| p[0]).fold(f64::MIN, f64::max);
    holes.sort_by(|&a, &b| {
        maxx(b)
            .partial_cmp(&maxx(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for h in holes {
        let hl = &loops[h];
        let hi = (0..hl.len())
            .max_by(|&i, &j| {
                hl[i][0]
                    .partial_cmp(&hl[j][0])
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(0);
        let hp = hl[hi];
        let mut best: Option<(usize, f64)> = None;
        for (oi, &ot) in outer.iter().enumerate() {
            let op = pt(ot);
            let d = (op[0] - hp[0]).hypot(op[1] - hp[1]);
            if best.is_some_and(|(_, bd)| bd <= d) {
                continue;
            }
            let n = outer.len();
            let blocked = (0..n)
                .any(|k| seg_intersect(hp, op, pt(outer[k]), pt(outer[(k + 1) % n])))
                || (0..hl.len()).any(|k| seg_intersect(hp, op, hl[k], hl[(k + 1) % hl.len()]));
            if !blocked {
                best = Some((oi, d));
            }
        }
        let Some((oi, _)) = best else { continue };
        let mut ins: Vec<(usize, usize)> =
            (0..=hl.len()).map(|k| (h, (hi + k) % hl.len())).collect();
        ins.push(outer[oi]);
        outer.splice(oi + 1..oi + 1, ins);
    }
    outer
}

/// Largest normal curvature along u and along v (per metric length) of a
/// generic surface over the parameter box of `poly` (5 × 5 samples, second
/// differences).
fn curvatures(
    g: &PSurf,
    poly: &[[f64; 2]],
    gen_u: &dyn Fn(f64) -> f64,
    gen_v: &dyn Fn(f64) -> f64,
) -> (f64, f64) {
    let (lo, hi) = poly
        .iter()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        });
    let (mut ku, mut kv): (f64, f64) = (0.0, 0.0);
    let (du, dv) = (
        ((hi[0] - lo[0]) * 1e-3).max(1e-9),
        ((hi[1] - lo[1]) * 1e-3).max(1e-9),
    );
    for i in 0..5 {
        for j in 0..5 {
            // samples kept off the box edges (periodic wrap, domain clamp)
            let u = gen_u(lo[0] + (hi[0] - lo[0]) * (0.05 + 0.9 * i as f64 / 4.0));
            let v = gen_v(lo[1] + (hi[1] - lo[1]) * (0.05 + 0.9 * j as f64 / 4.0));
            let p = g.eval(u, v);
            let n = g.normal(u, v);
            let (su, sv) = g.derivs(u, v);
            let suu = (g.eval(u + du, v) + g.eval(u - du, v) - p * 2.0) * (1.0 / (du * du));
            let svv = (g.eval(u, v + dv) + g.eval(u, v - dv) - p * 2.0) * (1.0 / (dv * dv));
            if su.len() > 1e-12 {
                ku = ku.max(n.dot(suu).abs() / su.dot(su));
            }
            if sv.len() > 1e-12 {
                kv = kv.max(n.dot(svv).abs() / sv.dot(sv));
            }
        }
    }
    (ku, kv)
}

/// Below this ratio of a triangle's doubled area to its longest edge squared
/// (≈ twice the sine of its smallest angle) its own normal does not decide its
/// winding (Q-226 phase 9).
const SLIVER_SINE: f64 = 1e-3;

/// A triangle's doubled area below this many f32 epsilons times its largest
/// coordinate times its longest edge is within the rounding of its stored
/// positions: its own normal does not decide its winding (Q-226 phase 9).
const POSITION_NOISE: f64 = 32.0 * f32::EPSILON as f64;

/// Points, triangles, and per vertex its (loop, index) in the caller's loops
/// (`usize::MAX` for helper grid points; refinement points beyond the end).
type CdtMesh = (Vec<[f64; 2]>, Vec<[usize; 3]>, Vec<(usize, usize)>);

/// Constrained Delaunay triangulation of `loops` (outer first, holes after)
/// refined to `max_area` with a 20° angle bound; `None` when the loops are
/// not a valid polygon with holes (the caller falls back to ear clipping).
/// An essential meshing phase (boundary projection, constraint insertion)
/// cannot be cut short without losing the face, so a face that starts past
/// the own-mesher budget still runs it; it is given up only when the budget
/// has expired AND the phase itself has run longer than [`PHASE_GRACE`] –
/// i.e. only on hostile input.
///
/// The phase time is the calling thread's CPU time where the platform has a
/// thread clock (unix; wall clock elsewhere): on a loaded machine a sound
/// phase gets less than its share of the wall clock, and run 19 found the
/// fine torus face given up (body drawn as a box) with three busy threads on
/// two cores. Hostile input is still stopped after the grace of CPU time.
///
/// Under the nominal clock of a deterministic tessellation (Q-226) the phase
/// time is that clock's (counted work), so the decision does not depend on
/// the machine's load either; uncounted work stays bounded by its wall cap.
struct PhaseGrace(std::time::Duration, std::time::Duration);

const PHASE_GRACE: std::time::Duration = std::time::Duration::from_millis(50);

impl PhaseGrace {
    fn start() -> Self {
        PhaseGrace(phase_time(), PHASE_GRACE)
    }
    /// A phase whose work is known to be large: the grace plus `extra`.
    fn with_extra(extra: std::time::Duration) -> Self {
        PhaseGrace(phase_time(), PHASE_GRACE + extra)
    }
    /// True (and the cut counted) when the face should be given up.
    fn give_up(&self) -> bool {
        let g = crate::uvfix::budget::expired() && phase_time().saturating_sub(self.0) > self.1;
        if g {
            crate::uvfix::budget::note_cut();
        }
        g
    }
}

/// The phase clock of [`PhaseGrace`]: the nominal budget clock when it runs
/// (time since the thread's first call), else [`thread_time`].
fn phase_time() -> std::time::Duration {
    thread_local! {
        static ORIGIN: std::time::Instant = std::time::Instant::now();
    }
    match ORIGIN.with(|o| crate::uvfix::budget::nominal_elapsed_since(*o)) {
        Some(d) => d,
        None => thread_time(),
    }
}

/// CPU time of the calling thread (unix), else wall time since the first call.
#[allow(unsafe_code)] // G6: libc clock_gettime for the thread CPU clock
pub fn thread_time() -> std::time::Duration {
    #[cfg(unix)]
    {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `ts` is a valid, writable timespec; the clock id is a constant.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) } == 0 {
            return std::time::Duration::new(
                ts.tv_sec.max(0) as u64,
                ts.tv_nsec.clamp(0, 999_999_999) as u32,
            );
        }
    }
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed()
}

/// The constrained triangulation used by the own mesher: spade's CDT with the
/// hierarchy hint generator (point location in O(log n) instead of a walk
/// from the last vertex – needed for the randomised insertion below and
/// faster for the refinement's inserts on large faces).
type Cdt = spade::ConstrainedDelaunayTriangulation<
    spade::Point2<f64>,
    (),
    (),
    (),
    spade::HierarchyHintGenerator<f64>,
>;

/// Boundaries with more vertices than this get the helper grid of
/// [`constrained_polled`]; smaller ones are inserted without it. spade's bulk
/// load is not used: it cannot be interrupted, is quadratic on some
/// boundaries (run 18) and its order depends on hash-set iteration (Q-226).
const CONSTRAINTS_POLLED_FROM: usize = 1024;

/// Extra phase grace per boundary vertex for the vertex insertion of
/// [`constrained_polled`] (≈ 1.3 µs per vertex measured on a 48 k seam rectangle).
const INSERT_GRACE_PER_VERTEX: f64 = 3e-6;

/// Extra phase grace per constraint edge of [`constrained_polled`] (run 19:
/// ≈ 2.9 µs per edge CPU on the fine torus face, 12 k edges = 35 ms of the
/// former fixed 50 ms grace; a loaded machine pushed it past and the face was
/// given up).
const CONSTRAIN_GRACE_PER_EDGE: f64 = 6e-6;

/// Constrained triangulation of `verts` by randomised incremental insertion
/// (fixed-seed shuffle, hierarchy point location: expected O(n log n) for any
/// boundary) and the constraint `edges` one at a time, polling the own-mesher
/// budget every 256 vertices / 32 edges. Returns the triangulation and, for
/// every input vertex, its vertex index in it.
///
/// Run 13 (mutation seed 95048): a 10 k-vertex boundary at an extreme
/// coordinate took 3.8 s inside one bulk load with its constraints – hence
/// constraints one by one. Run 18 (V2 seed 130005): the vertex bulk load
/// alone is quadratic on a long, nearly straight but not exactly collinear
/// run (9 k points 1 s; with run 16's Steiner grid > 60 s) – it was the last
/// uninterruptible step; the randomised insertion takes 7 ms there and
/// 30–80 ms on the 48 k seam rectangle / 60 k half disc the grid was made for.
/// `None` on a conflict (crossing constraints), duplicate vertices or an
/// expired budget.
fn constrained_polled(
    verts: &[spade::Point2<f64>],
    edges: &[[usize; 2]],
) -> Option<(Cdt, Vec<usize>)> {
    // with the helper grid first; a grid point on a boundary vertex or
    // segment (refused) means one more try without it
    match constrained_polled_with(verts, edges, true) {
        Err(true) => constrained_polled_with(verts, edges, false).ok(),
        r => r.ok(),
    }
}

/// Interior helper points for [`constrained_polled`]: a ⌈√n / 2⌉² grid over
/// the bounding box at irrational cell offsets, inserted in the same random
/// order as the boundary. The refinement of a boundary-only triangulation of
/// a long thin seam rectangle starts from fans of slivers; with the grid it
/// is ≈ 30 % faster (fine torus to the 200 k cap) – run 16's Steiner grid
/// had this as a side effect. Grid points outside the loops end in no
/// emitted triangle; inside ones are ordinary interior vertices.
fn helper_grid(verts: &[spade::Point2<f64>]) -> Vec<spade::Point2<f64>> {
    let (lo, hi) = verts
        .iter()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p.x), lo[1].min(p.y)],
                [hi[0].max(p.x), hi[1].max(p.y)],
            )
        });
    let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
        return vec![];
    }
    let g = ((verts.len() as f64).sqrt() * 0.5).ceil() as usize;
    let (fx, fy) = (
        0.5 + (2f64.sqrt() - 1.0) * 0.25,
        0.5 + (3f64.sqrt() - 1.5) * 0.3,
    );
    (0..g * g)
        .map(|k| {
            spade::Point2::new(
                lo[0] + w * ((k / g) as f64 + fx) / g as f64,
                lo[1] + h * ((k % g) as f64 + fy) / g as f64,
            )
        })
        .collect()
}

/// `Err(true)`: refused because of a grid point (worth a retry without).
fn constrained_polled_with(
    verts: &[spade::Point2<f64>],
    edges: &[[usize; 2]],
    grid: bool,
) -> Result<(Cdt, Vec<usize>), bool> {
    use spade::handles::FixedVertexHandle;
    use spade::Triangulation;
    let nv = verts.len();
    let extra = if grid { helper_grid(verts) } else { vec![] };
    let n = nv + extra.len();
    let mut order: Vec<usize> = (0..n).collect();
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in (1..n).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        order.swap(i, (x % (i as u64 + 1)) as usize);
    }
    let mut cdt = Cdt::new();
    let mut at = vec![usize::MAX; nv];
    // the insertion is an essential phase (no face without it): it gets the
    // usual grace plus a share per vertex, so a sound large face that starts
    // past the budget is still triangulated
    let phase = PhaseGrace::with_extra(std::time::Duration::from_secs_f64(
        n as f64 * INSERT_GRACE_PER_VERTEX,
    ));
    for (k, &i) in order.iter().enumerate() {
        if k % 256 == 255 && phase.give_up() {
            return Err(false);
        }
        let p = if i < nv { verts[i] } else { extra[i - nv] };
        let v = cdt.insert(p).map_err(|_| false)?.index();
        if i < nv {
            at[i] = v;
        }
    }
    if cdt.num_vertices() != n {
        // a repeated boundary vertex (refused), or a grid point on one (retry)
        return Err(grid && at.iter().collect::<std::collections::HashSet<_>>().len() == nv);
    }
    let phase = PhaseGrace::with_extra(std::time::Duration::from_secs_f64(
        edges.len() as f64 * CONSTRAIN_GRACE_PER_EDGE,
    ));
    for (k, e) in edges.iter().enumerate() {
        if k % 32 == 31 && phase.give_up() {
            return Err(false);
        }
        let before = cdt.num_constraints();
        let added = cdt.try_add_constraint(
            FixedVertexHandle::from_index(at[e[0]]),
            FixedVertexHandle::from_index(at[e[1]]),
        );
        if added.is_empty() && cdt.num_constraints() == before {
            return Err(grid);
        }
    }
    if cdt.num_constraints() != edges.len() {
        // a grid point on a boundary segment split it
        return Err(grid);
    }
    Ok((cdt, at))
}

/// Cheap rejection of input spade cannot triangulate as given, before its
/// bulk load: repeated vertices (a closed loop through one point twice, or a
/// hole touching the outer loop – the load drops one and the vertex count no
/// longer matches) and loops of (nearly) zero area. Run 15, mutation seed
/// 111092: a 16 k-point boundary on one line (x = ±0) took spade's bulk load
/// 2.3 s – past the 1 s budget, inside one uninterruptible call – only to be
/// refused; ear clipping handles both cases.
fn cdt_input_ok(verts: &[spade::Point2<f64>], loops: &[Vec<[f64; 2]>]) -> bool {
    // +0 and -0 are the same vertex
    let key = |x: f64| if x == 0.0 { 0u64 } else { x.to_bits() };
    let mut k: Vec<(u64, u64)> = verts.iter().map(|p| (key(p.x), key(p.y))).collect();
    k.sort_unstable();
    if k.windows(2).any(|w| w[0] == w[1]) {
        return false;
    }
    let (lo, hi) = verts
        .iter()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p.x), lo[1].min(p.y)],
                [hi[0].max(p.x), hi[1].max(p.y)],
            )
        });
    let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
        return false;
    }
    // shoelace area of every loop, relative to its bounding box (shifted to
    // the box corner against cancellation)
    loops.iter().all(|l| {
        let a: f64 = (0..l.len())
            .map(|i| {
                let (p, q) = (l[i], l[(i + 1) % l.len()]);
                (p[0] - lo[0]) * (q[1] - lo[1]) - (q[0] - lo[0]) * (p[1] - lo[1])
            })
            .sum();
        let (llo, lhi) = l.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(a, b), p| {
            (
                [a[0].min(p[0]), a[1].min(p[1])],
                [b[0].max(p[0]), b[1].max(p[1])],
            )
        });
        a.abs() > 1e-12 * (lhi[0] - llo[0]) * (lhi[1] - llo[1]) && a.is_finite()
    })
}

/// Finishing work per mesh vertex after a face's refinement (seconds),
/// reserved in the own-mesher budget until a measurement exists on the
/// thread (measured ≈ 0.8–1.1 µs in the run-17 container).
const FINISH_PER_VERTEX: f64 = 1.2e-6;

/// Run-time measured finishing cost (run 18): the constant above was right
/// for one machine only; a slower one overshot the budget by the difference.
/// Every face meshed through the CDT with at least [`finish::MIN_VERTICES`]
/// vertices updates a per-thread estimate (seconds per vertex) that the
/// reserve uses from then on. Run 19: the latest measured estimate is also
/// published process-wide and seeds threads without their own (each
/// tessellation's fresh truck worker started from the constant); a thread
/// whose estimate was set by hand ([`finish::set`]) does not publish.
pub mod finish {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    /// Process-wide estimate (f64 bits; 0 = none yet).
    static SHARED: AtomicU64 = AtomicU64::new(0);

    fn shared() -> Option<f64> {
        match SHARED.load(Ordering::Relaxed) {
            0 => None,
            b => Some(f64::from_bits(b)),
        }
    }

    /// The process-wide estimate (`None` before any thread measured one).
    pub fn shared_estimate() -> Option<f64> {
        shared()
    }

    /// The estimate this thread starts from: its own, else the shared one.
    fn current() -> Option<f64> {
        RATE.with(|r| r.get()).or_else(shared)
    }

    /// Faces below this size are dominated by fixed costs (not measured).
    pub const MIN_VERTICES: usize = 4096;
    /// Measurements are clamped to this range.
    pub const RANGE: (f64, f64) = (0.2e-6, 20e-6);
    /// Safety factor on the estimate.
    pub const MARGIN: f64 = 1.15;

    thread_local! {
        static RATE: Cell<Option<f64>> = const { Cell::new(None) };
        static PENDING: Cell<Option<(Instant, usize)>> = const { Cell::new(None) };
        static PRIVATE: Cell<bool> = const { Cell::new(false) };
    }

    /// Seconds per vertex to reserve for the finishing work.
    /// Under the nominal clock (Q-226) the reserve is the constant (a hand-set
    /// estimate still wins): a measured rate would carry the machine's load
    /// into the mesh.
    pub fn per_vertex() -> f64 {
        if crate::uvfix::budget::is_nominal() {
            return RATE
                .with(|r| r.get())
                .filter(|_| PRIVATE.with(|p| p.get()))
                .map_or(super::FINISH_PER_VERTEX, |r| r * MARGIN);
        }
        current().map_or(super::FINISH_PER_VERTEX, |r| r * MARGIN)
    }

    /// The current measured estimate (`None` before the first measurement).
    pub fn measured() -> Option<f64> {
        RATE.with(|r| r.get())
    }

    /// Replace this thread's estimate (tests; `None` = back to the shared
    /// estimate or the constant). While set by hand the thread's
    /// measurements stay private.
    pub fn set(rate: Option<f64>) {
        RATE.with(|r| r.set(rate));
        PRIVATE.with(|p| p.set(rate.is_some()));
    }

    /// The refinement of a face with `nv` vertices ended now.
    pub(super) fn start(nv: usize) {
        // under the nominal clock nothing is measured (the real time carries the load)
        let measure = nv >= MIN_VERTICES && !crate::uvfix::budget::is_nominal();
        PENDING.with(|p| p.set(measure.then(|| (Instant::now(), nv))));
    }

    /// The face's finishing work ended now: fold the measurement in.
    pub(super) fn end() {
        if let Some((t0, nv)) = PENDING.with(|p| p.take()) {
            let r = (t0.elapsed().as_secs_f64() / nv as f64).clamp(RANGE.0, RANGE.1);
            // a rise is taken up to twice the old estimate per face (one
            // pre-empted face must not starve the next ones' refinement), a
            // fall halfway (one fast face does not drop the reserve); the
            // first measurement starts from the constant
            let old = current().unwrap_or(super::FINISH_PER_VERTEX);
            let new = if r > old {
                r.min(2.0 * old)
            } else {
                0.5 * (old + r)
            };
            RATE.with(|c| c.set(Some(new)));
            if !PRIVATE.with(|p| p.get()) {
                SHARED.store(new.to_bits(), Ordering::Relaxed);
            }
        }
    }

    /// A face ended without finishing (refused, fallback): nothing measured.
    pub(super) fn discard() {
        PENDING.with(|p| p.set(None));
    }
}

/// Chord-error split of one triangle: its three corners in refinement space and, per edge k
/// (corner k to k + 1), whether it is a boundary (constraint) edge; returns the point to insert.
type SplitFn<'a> = dyn Fn([f64; 2], [f64; 2], [f64; 2], [bool; 3]) -> Option<[f64; 2]> + 'a;

fn cdt_refined(
    loops: &[Vec<[f64; 2]>],
    max_area: Option<f64>,
    max_new: usize,
    split: &SplitFn,
) -> Option<CdtMesh> {
    use spade::{AngleLimit, Point2, RefinementParameters, Triangulation};
    let mut verts: Vec<Point2<f64>> = vec![];
    let mut edges: Vec<[usize; 2]> = vec![];
    let mut src: Vec<(usize, usize)> = vec![];
    for (li, l) in loops.iter().enumerate() {
        let mut c: Vec<[f64; 2]> = vec![];
        let mut ci: Vec<usize> = vec![];
        for (pi, p) in l.iter().enumerate() {
            if !p[0].is_finite() || !p[1].is_finite() {
                return None;
            }
            if c.last()
                .is_none_or(|q: &[f64; 2]| (q[0] - p[0]).abs() + (q[1] - p[1]).abs() > 1e-12)
            {
                c.push(*p);
                ci.push(pi);
            }
        }
        while c.len() > 1
            && (c[0][0] - c[c.len() - 1][0]).abs() + (c[0][1] - c[c.len() - 1][1]).abs() <= 1e-12
        {
            c.pop();
            ci.pop();
        }
        src.extend(ci.iter().map(|&i| (li, i)));
        if c.len() < 3 {
            return None;
        }
        let b = verts.len();
        let n = c.len();
        verts.extend(c.iter().map(|p| Point2::new(p[0], p[1])));
        edges.extend((0..n).map(|i| [b + i, b + (i + 1) % n]));
    }
    let nv = verts.len();
    if !cdt_input_ok(&verts, loops) {
        return None;
    }
    // Q-226: never spade's bulk load – it inserts the vertices it skipped and their constraints by iterating
    // std hash sets (seeded per process), so the face order of the same face changed from run to run; the
    // fixed-seed incremental insertion is repeatable. The helper grid only for large boundaries.
    let (cdt, at) = if nv > CONSTRAINTS_POLLED_FROM {
        constrained_polled(&verts, &edges)?
    } else {
        constrained_polled_with(&verts, &edges, false).ok()?
    };
    // vertex indices follow the insertion order: move the sources along
    // (helper grid vertices get none)
    let mut moved = vec![(usize::MAX, usize::MAX); cdt.num_vertices()];
    for (i, &v) in at.iter().enumerate() {
        moved[v] = src[i];
    }
    src = moved;
    let mut cdt = cdt;
    // constraint (boundary) edges are never split, so neighbouring faces keep
    // identical boundary vertices
    // spade's refinement cannot be interrupted: run it in chunks of new
    // vertices and poll the own-mesher budget in between (run 12: a cylinder
    // face refined to the 200 k-vertex cap took ≈ 5 s inside one call, past
    // every budget; a call that adds fewer vertices than its chunk is done)
    // – and with thousands of boundary vertices the 20° angle bound is
    // dropped: spade then spent 10 s in one call on a face whose overflowing
    // boundary curve was sampled to 20 k points, adding no vertex at all
    // (circumcentres of the slivers along the boundary encroach on the kept
    // constraint edges); area-only refinement is linear there
    const CHUNK: usize = 8192;
    const CHUNK_PROBE: usize = 2048;
    const CHUNK_MIN: usize = 256;
    const ANGLE_MAX_BOUNDARY: usize = 4096;
    let angle = if nv > ANGLE_MAX_BOUNDARY { 0.0 } else { 20.0 };
    let mut left = max_new;
    // time-adaptive chunks (run 16): under a budget the first chunk is a
    // probe; later ones are sized from the measured cost per new vertex
    // (call overhead included) to end near the budget instead of up to a
    // full 8192-vertex chunk past it
    let mut per_vertex: Option<f64> = None;
    // the finishing work after the refinement (inside test, surface
    // evaluation, weld, orientation: ≈ 1 µs per vertex) is reserved in the
    // budget – run 17: a fine torus face refined to the 200 k cap ended
    // 0.2 s past a 1 s budget in that work
    let fpv = finish::per_vertex();
    let refine_left =
        |nv: usize| crate::uvfix::budget::remaining().map(|r| r.as_secs_f64() - nv as f64 * fpv);
    let over = |nv: usize| refine_left(nv).is_some_and(|r| r <= 0.0);
    while left > 0 {
        if over(cdt.num_vertices()) {
            crate::uvfix::budget::note_cut();
            break;
        }
        let chunk = match (refine_left(cdt.num_vertices()), per_vertex) {
            (None, _) => left.min(CHUNK),
            (Some(_), None) => left.min(CHUNK_PROBE),
            (Some(r), Some(pv)) => left.min(CHUNK).min(((r / pv) as usize).max(CHUNK_MIN)),
        };
        let t0 = crate::uvfix::budget::now();
        let mut params = RefinementParameters::<f64>::new()
            .exclude_outer_faces(true)
            .keep_constraint_edges()
            .with_max_additional_vertices(chunk);
        params = match max_area {
            Some(a) => params
                .with_max_allowed_area(a)
                .with_angle_limit(AngleLimit::from_deg(angle)),
            None => params.with_angle_limit(AngleLimit::from_deg(0.0)),
        };
        let before = cdt.num_vertices();
        cdt.refine(params);
        let added = cdt.num_vertices() - before;
        crate::uvfix::budget::work(added);
        crate::uvfix::budget::spend(
            crate::uvfix::budget::NS_REFINE_NEW * added as u64
                + crate::uvfix::budget::NS_REFINE_SCAN * before as u64,
        );
        if added > 0 {
            let pv = crate::uvfix::budget::now()
                .saturating_duration_since(t0)
                .as_secs_f64()
                / added as f64;
            per_vertex = Some(per_vertex.map_or(pv, |p: f64| p.max(pv)));
        }
        if added < chunk {
            break;
        }
        left -= added.min(left);
        if over(cdt.num_vertices()) {
            crate::uvfix::budget::note_cut();
            break;
        }
    }
    // chord-error refinement: interior points only (constraint edges stay
    // intact, so the face boundary keeps the shared edge samples)
    let mut budget = max_new;
    for _ in 0..8 {
        if over(cdt.num_vertices()) {
            crate::uvfix::budget::note_cut();
            break;
        }
        let inside = parity_inside(&cdt)?;
        let mut add: Vec<[f64; 2]> = vec![];
        // the scan evaluates the surface seven times per triangle: polled
        // too (run 15: one unpolled pass over 600 k triangles of a fine
        // torus took 0.25–0.8 s past the budget)
        let mut expired = false;
        for (k, f) in cdt.inner_faces().enumerate() {
            if k % 256 == 255 && over(cdt.num_vertices()) {
                expired = true;
                break;
            }
            if !inside[f.fix().index()] {
                continue;
            }
            crate::uvfix::budget::spend(crate::uvfix::budget::NS_CHORD_TRIANGLE);
            let [a, b, c] = f.vertices().map(|v| [v.position().x, v.position().y]);
            // edge k runs from vertex k to k + 1; a constraint (boundary) edge is never split,
            // so its chord error is the boundary sampling's and no interior point can lower it
            let fixed = f
                .adjacent_edges()
                .map(|e| cdt.is_constraint_edge(e.as_undirected().fix()));
            if let Some(p) = split(a, b, c, fixed) {
                add.push(p);
            }
        }
        if expired {
            // a partial pass would refine one corner of the face only
            crate::uvfix::budget::note_cut();
            break;
        }
        if add.is_empty() || add.len() > budget {
            break;
        }
        budget -= add.len();
        for (k, p) in add.into_iter().enumerate() {
            if k % 64 == 63 && over(cdt.num_vertices()) {
                crate::uvfix::budget::note_cut();
                break;
            }
            let _ = cdt.insert(Point2::new(p[0], p[1]));
            crate::uvfix::budget::work(1);
            crate::uvfix::budget::spend(crate::uvfix::budget::NS_INSERT);
        }
    }
    finish::start(cdt.num_vertices());
    let inside = parity_inside(&cdt)?;
    let pts: Vec<[f64; 2]> = cdt
        .vertices()
        .map(|v| [v.position().x, v.position().y])
        .collect();
    let tris: Vec<[usize; 3]> = cdt
        .inner_faces()
        .filter(|f| inside[f.fix().index()])
        .map(|f| f.vertices().map(|v| v.fix().index()))
        .collect();
    (!tris.is_empty()).then_some((pts, tris, src))
}

/// Faces inside the constraint loops (odd number of constraint crossings
/// from the convex hull), indexed by face index; `None` if inconsistent.
fn parity_inside(cdt: &Cdt) -> Option<Vec<bool>> {
    use spade::Triangulation;
    let mut state = vec![u8::MAX; cdt.num_all_faces()];
    let mut stack = vec![];
    for e in cdt.convex_hull() {
        let f = e.rev().face();
        let inside = cdt.is_constraint_edge(e.fix().as_undirected()) as u8;
        if state[f.fix().index()] == u8::MAX {
            state[f.fix().index()] = inside;
            stack.push(f.fix());
        }
    }
    while let Some(fh) = stack.pop() {
        let st = state[fh.index()];
        let Some(inner) = fh.as_inner() else { continue };
        for e in cdt.face(inner).adjacent_edges() {
            let nb = e.rev().face();
            if nb.is_outer() {
                continue;
            }
            let ns = st ^ cdt.is_constraint_edge(e.fix().as_undirected()) as u8;
            let k = nb.fix().index();
            if state[k] == u8::MAX {
                state[k] = ns;
                stack.push(nb.fix());
            } else if state[k] != ns {
                return None;
            }
        }
    }
    Some(state.into_iter().map(|s| s == 1).collect())
}

/// Planar faces with more loops than this are left to truck (the own path
/// triangulates with a CDT, O(n log n); the limit only guards memory).
pub const MAX_OWN_PLANE_LOOPS: usize = 100_000;

/// Faces tr-3d meshes itself in preference to truck: elementary surfaces
/// (plane, cylinder, cone, sphere, torus – also offset / rectangular-trimmed
/// ones) and free-form surfaces pgeom evaluates (B-spline incl. rational,
/// extrusion, revolution, offset), incl. seam faces and vertex loops, whose
/// edge curves pgeom reads. truck stays the rescue for faces the own mesher
/// fails on (and hangs on some rational surfaces – run 3).
/// On the OpenCascade-written model set the own mesher is closer to the
/// kernel volume than truck for every elementary-surface model (run 3);
/// truck 0.6 also mis-meshes some of these (planes bounded by reversed
/// FACE_BOUNDs, fillet cylinders/spheres from other kernels) without
/// reporting failure – found with OpenCascade-written fillet boxes.
pub fn prefers_own(f: &StepFile, face: u64) -> bool {
    let Some(r) = f.get(face) else { return false };
    let Some(fp) = r.part("ADVANCED_FACE").or_else(|| r.part("FACE_SURFACE")) else {
        return false;
    };
    let Some(sid) = fp.params.get(2).and_then(|x| x.as_ref_id()) else {
        return false;
    };
    let kind = match surface(f, sid) {
        Some((k, _)) => k,
        // free-form / derived surfaces evaluated by pgeom
        None if crate::pgeom::psurf(f, sid).is_some() => Kind::Generic,
        None => return false,
    };
    if matches!(kind, Kind::Plane) && refs(fp.params.get(1)).len() > MAX_OWN_PLANE_LOOPS {
        return false;
    }
    for b in refs(fp.params.get(1)) {
        let Some(lp) = f
            .get(b)
            .and_then(|r| r.params().get(1))
            .and_then(|x| x.as_ref_id())
            .and_then(|l| f.get(l))
        else {
            return false;
        };
        if lp.is("VERTEX_LOOP") {
            continue;
        }
        if !lp.is("EDGE_LOOP") {
            return false;
        }
        for oe in refs(lp.params().get(1)) {
            let Some(ec) = f
                .get(oe)
                .and_then(|r| r.params().get(3))
                .and_then(|x| x.as_ref_id())
            else {
                return false;
            };
            let Some(e) = f.get(ec).and_then(|r| r.part("EDGE_CURVE")) else {
                return false;
            };
            // every edge curve must be readable by pgeom (else the boundary
            // would be a chord)
            if e.params
                .get(3)
                .and_then(|x| x.as_ref_id())
                .and_then(|c| crate::pgeom::curve(f, c))
                .is_none()
            {
                return false;
            }
        }
    }
    true
}

/// Tessellate one face; returns `None` for unsupported surfaces.
/// How the own mesher triangulated a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacePath {
    /// constrained Delaunay + refinement on the loops as sampled
    Cdt,
    /// CDT after moving loop vertices in parameter space ([`crate::uvfix::untangle`])
    Untangled,
    /// ear clipping + boundary-preserving refinement (CDT refused the loops)
    Fallback,
}

/// Mesh one face with the own mesher (see [`mesh_face_with`]).
pub fn mesh_face(f: &StepFile, face: u64, tol: f64) -> Option<Mesh> {
    mesh_face_with(f, face, tol, false).map(|r| r.0)
}

/// Mesh one face; `force_fallback` skips the CDT (tests of the fallback
/// path). Returns the mesh and the path taken.
pub fn mesh_face_with(
    f: &StepFile,
    face: u64,
    tol: f64,
    force_fallback: bool,
) -> Option<(Mesh, FacePath)> {
    let fr_rec = f.get(face)?;
    let fp = fr_rec
        .part("ADVANCED_FACE")
        .or_else(|| fr_rec.part("FACE_SURFACE"))?;
    let sid = fp.params.get(2)?.as_ref_id()?;
    let mut same_sense = fp.params.get(3).and_then(|x| x.as_enum()) != Some("F");
    let mut s = match surface(f, sid) {
        Some((kind, fr)) => Surf {
            kind,
            fr,
            inv: fr.inverse(),
            u0: 0.0,
            v0: 0.0,
            gen: None,
            u_per: None,
            v_per: None,
            last: Cell::new(None),
        },
        None => {
            let g = crate::pgeom::psurf(f, sid)?;
            let (u_per, v_per) = (g.u_period(), g.v_period());
            Surf {
                kind: Kind::Generic,
                fr: Transform::IDENTITY,
                inv: Transform::IDENTITY,
                u0: 0.0,
                v0: 0.0,
                gen: Some(g),
                u_per,
                v_per,
                last: Cell::new(None),
            }
        }
    };
    let kind = s.kind;
    let rc = s.curvature_radius();
    // boundary loops as 3D polylines
    let mut loops3: Vec<(bool, Vec<V3>)> = vec![];
    let mut edge_seen = std::collections::HashSet::new();
    let mut seam = false;
    let mut labels: Vec<Vec<(u64, usize)>> = vec![];
    for (bi, b) in refs(fp.params.get(1)).into_iter().enumerate() {
        let br = f.get(b)?;
        let outer = br.is("FACE_OUTER_BOUND") || bi == 0;
        let flag = br.params().get(2).and_then(|x| x.as_enum()) != Some("F");
        let lr = f.get(br.params().get(1)?.as_ref_id()?)?;
        let mut pts: Vec<V3> = vec![];
        // label of each point: the edge of the segment leaving it
        let mut lab: Vec<(u64, usize)> = vec![];
        if let Some(vl) = lr.part("VERTEX_LOOP") {
            pts.push(point(f, vl.params.get(1)?.as_ref_id()?)?);
            lab.push((0, 0));
        } else {
            for (k_oe, oe) in refs(lr.params().get(1)).into_iter().enumerate() {
                let o = f.get(oe)?;
                let fwd = o.params().get(4).and_then(|x| x.as_enum()) != Some("F");
                let eid = o.params().get(3)?.as_ref_id()?;
                seam |= !edge_seen.insert(eid);
                let e = f.get(eid)?.part("EDGE_CURVE")?.clone();
                let a = point(f, e.params.get(1)?.as_ref_id()?)?;
                let bb = point(f, e.params.get(2)?.as_ref_id()?)?;
                let ss = e.params.get(4).and_then(|x| x.as_enum()) != Some("F");
                let mut seg =
                    crate::pgeom::sample_edge(f, e.params.get(3)?.as_ref_id()?, a, bb, ss, tol);
                if !fwd {
                    seg.reverse();
                }
                seg.pop(); // next edge starts here
                lab.extend(std::iter::repeat_n((eid, k_oe), seg.len()));
                pts.extend(seg);
            }
        }
        if !flag {
            pts.reverse();
            lab.reverse();
            if !lab.is_empty() {
                lab.rotate_left(1);
            }
        }
        // start the loop at the beginning of an edge traversal
        if let Some(k) = (0..lab.len()).find(|&i| lab[i] != lab[(i + lab.len() - 1) % lab.len()]) {
            lab.rotate_left(k);
            pts.rotate_left(k);
        }
        labels.push(lab);
        loops3.push((outer, pts));
    }
    if loops3.is_empty() {
        return None;
    }
    // closed surface bounded only by vertex loops (OCC writes a full sphere
    // as one face with a VERTEX_LOOP at a pole): the whole parameter domain
    let whole = loops3.iter().all(|l| l.1.len() <= 2);
    // parallel to the uv loops: the original 3D boundary point (None for
    // points inserted in parameter space – poles, whole-domain boxes) so
    // shared edges of neighbouring faces get identical vertices
    type Loops3 = (
        Vec<[f64; 2]>,
        Vec<Vec<[f64; 2]>>,
        Vec<Option<V3>>,
        Vec<Vec<Option<V3>>>,
    );
    // Q-226 phase 9: sides of a free-form surface's parameter rectangle that collapse to
    // one point (a B-spline corner patch whose whole side is a single control point):
    // (side index 0..4 = u lo, u hi, v lo, v hi; its parameter value)
    let collapsed: Vec<(usize, f64)> = match (&s.gen, s.u_period(), s.v_period()) {
        (Some(g), None, None)
            if {
                let d = g.domain();
                d[1] > d[0] && d[3] > d[2] && d.iter().all(|x| x.is_finite())
            } =>
        {
            let d = g.domain();
            (0..4)
                .filter(|&k| {
                    let at = |t: f64| -> [f64; 2] {
                        match k {
                            0 => [d[0], d[2] + (d[3] - d[2]) * t],
                            1 => [d[1], d[2] + (d[3] - d[2]) * t],
                            2 => [d[0] + (d[1] - d[0]) * t, d[2]],
                            _ => [d[0] + (d[1] - d[0]) * t, d[3]],
                        }
                    };
                    let p0 = s.eval(at(0.0)).0;
                    (1..=16).all(|i| (s.eval(at(i as f64 / 16.0)).0 - p0).len() <= 1e-3 * tol)
                })
                .map(|k| (k, d[k]))
                .collect()
        }
        _ => vec![],
    };
    let (mut outer2, mut holes2, mut outer3, mut holes3): Loops3 = if whole {
        let (u1, v0, v1) = match kind {
            Kind::Sphere { .. } => (2.0 * PI, -PI / 2.0, PI / 2.0),
            Kind::Torus { big, small, outer } if small > big && big > -small => {
                let a = (-big / small).acos();
                if outer {
                    (2.0 * PI, -a, a)
                } else {
                    (2.0 * PI, a, 2.0 * PI - a)
                }
            }
            Kind::Torus { .. } => (2.0 * PI, 0.0, 2.0 * PI),
            Kind::Generic => {
                let g = s.gen.as_ref()?;
                let d = g.domain();
                if d.iter().any(|x| x.abs() >= 1e5) {
                    return None;
                }
                s.u0 = d[0];
                (d[1] - d[0], d[2], d[3])
            }
            _ => return None,
        };
        // parameter rectangle; each side sampled to the chord tolerance (the
        // sides are the seams / pole lines: a coarse side would be a coarse
        // mesh edge that no refinement may split)
        let side_n = |p: [f64; 2], q: [f64; 2]| -> usize {
            let at = |t: f64| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
            let mut n = 8;
            while n < 1024 {
                let ok = (0..n).all(|i| {
                    let (a, b) = (
                        s.eval(at(i as f64 / n as f64)).0,
                        s.eval(at((i + 1) as f64 / n as f64)).0,
                    );
                    (s.eval(at((i as f64 + 0.5) / n as f64)).0 - (a + b) * 0.5).len() <= tol
                });
                if ok {
                    break;
                }
                n *= 2;
            }
            n
        };
        let corners = [[0.0, v0], [u1, v0], [u1, v1], [0.0, v1]];
        let mut r = vec![];
        for c in 0..4 {
            let (p, q) = (corners[c], corners[(c + 1) % 4]);
            // opposite sides get the same count (seam columns must match)
            let k = side_n(p, q).max(side_n(corners[(c + 2) % 4], corners[(c + 3) % 4]));
            for i in 0..k {
                let t = i as f64 / k as f64;
                r.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
            }
        }
        let n3 = r.len();
        (r, vec![], vec![None; n3], vec![])
    } else {
        // raw surface parameters of every boundary point (projection once per point)
        let is_plane = matches!(kind, Kind::Plane);
        // (projections onto a B-spline surface are iterative: past the budget
        // and the phase's grace the face is given up – run 13, mutation seed
        // 94093 spent > 1 s here; a face that merely starts past its budget
        // still meshes, coarse)
        let phase = PhaseGrace::start();
        let mut raw: Vec<Vec<(f64, f64, f64)>> = Vec::with_capacity(loops3.len());
        for (_, pts) in &loops3 {
            let mut l = Vec::with_capacity(pts.len());
            for (i, p) in pts.iter().enumerate() {
                if !is_plane && i % 64 == 63 && phase.give_up() {
                    return None;
                }
                l.push(if is_plane {
                    let q = s.inv.apply(*p);
                    (q.x, q.y, 1.0)
                } else {
                    s.raw_angles(*p)
                });
            }
            raw.push(l);
        }
        let per_u = s.u_period();
        let per_v = s.v_period();
        let gap_mid = |angs: Vec<f64>, per: f64| -> f64 {
            let mut a: Vec<f64> = angs.into_iter().map(|x| wrap_p(x, per)).collect();
            a.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
            if a.is_empty() {
                return 0.0;
            }
            let mut best = (a[a.len() - 1], a[0] + per - a[a.len() - 1]);
            for w in a.windows(2) {
                if w[1] - w[0] > best.1 {
                    best = (w[0], w[1] - w[0]);
                }
            }
            best.0 + best.1 * 0.5
        };
        // one periodic coordinate: either shifted so the largest boundary gap is
        // the cut (faces without seam edges) or unwrapped continuously along each
        // loop (seam faces: the seam edge then appears at u and at u + period)
        // consecutive values of a closed loop all closer than a quarter period
        let fine = |l: &[f64], per: f64| -> bool {
            let n = l.len();
            (0..n).all(|i| principal(l[(i + 1) % n] - l[i], per).abs() < per * 0.25)
        };
        let unwrap_coord = |vals: &[Vec<f64>],
                            valid: &[Vec<bool>],
                            per: f64|
         -> (f64, Vec<Vec<f64>>) {
            if !seam {
                let o = gap_mid(
                    vals.iter()
                        .zip(valid)
                        .flat_map(|(l, ok)| l.iter().zip(ok).filter(|(_, k)| **k).map(|(x, _)| *x))
                        .collect(),
                    per,
                );
                // each loop unwrapped continuously from its first point (wrapped into
                // [0, period)); a loop that then leaves [0, period) – its boundary covers every
                // angle, so no gap is free for the cut – moves by whole periods until its mean
                // lies inside (Q-226: wrapping point by point folded such loops at the cut, the
                // CDT refused them and the ear-clip fallback drew folded strips)
                let out = vals
                    .iter()
                    .zip(valid)
                    .map(|(l, ok)| {
                        // a loop through a pole (points on the axis) or with a step of a quarter
                        // period or more keeps the point-wise values: across a pole the angle
                        // jumps arbitrarily, and a large step is no continuous run
                        if ok.iter().any(|k| !*k) || !fine(l, per) {
                            return l.iter().map(|x| wrap_p(x - o, per)).collect();
                        }
                        let Some(&x0) = l.first() else {
                            return vec![];
                        };
                        let mut prev = (x0, wrap_p(x0 - o, per));
                        let mut acc: Vec<f64> = Vec::with_capacity(l.len());
                        for x in l {
                            prev = (*x, prev.1 + principal(x - prev.0, per));
                            acc.push(prev.1);
                        }
                        if acc.iter().any(|u| *u < 0.0 || *u >= per) {
                            let m = acc.iter().sum::<f64>() / acc.len() as f64;
                            let sh = -(m / per).floor() * per;
                            acc.iter_mut().for_each(|u| *u += sh);
                        }
                        acc
                    })
                    .collect();
                return (o, out);
            }
            let mut out: Vec<Vec<f64>> = vec![];
            let mut centre: Option<f64> = None;
            for ((l, ok), lab) in vals.iter().zip(valid).zip(&labels) {
                let mut acc: Vec<f64> = Vec::with_capacity(l.len());
                let mut prev: Option<(f64, f64)> = None; // (raw, unwrapped)
                                                         // first traversal of each edge: (constant in this coordinate?, mean unwrapped value)
                let mut first: std::collections::HashMap<u64, (bool, f64)> =
                    std::collections::HashMap::new();
                let mut run: Vec<usize> = vec![];
                for (i, (x, k)) in l.iter().zip(ok).enumerate() {
                    let starts_run = i == 0 || lab.get(i) != lab.get(i - 1);
                    if starts_run && !run.is_empty() {
                        // close the previous run: record the first traversal of its edge
                        let e = lab[run[0]].0;
                        if e != 0 {
                            first.entry(e).or_insert_with(|| {
                                let x0 = l[run[0]];
                                let spread = run
                                    .iter()
                                    .map(|&j| principal(l[j] - x0, per).abs())
                                    .fold(0.0, f64::max);
                                let mean =
                                    run.iter().map(|&j| acc[j]).sum::<f64>() / run.len() as f64;
                                (spread < 1e-4 * per, mean)
                            });
                        }
                        run.clear();
                    }
                    let cont = match (prev, *k) {
                        (None, _) => wrap_p(*x, per),
                        (Some((_, pu)), false) => pu,
                        (Some((pr, pu)), true) => pu + principal(x - pr, per),
                    };
                    // second traversal of a seam edge that is constant in this
                    // coordinate: it lies one period away from the first one
                    // (across a pole the continuous value cannot tell)
                    let u = match (starts_run, lab.get(i).and_then(|e| first.get(&e.0))) {
                        (true, Some(&(true, m))) => {
                            let (cp, cm) = (m + per, m - per);
                            if (cont - cp).abs() < per / 4.0 {
                                cp
                            } else if (cont - cm).abs() < per / 4.0 {
                                cm
                            } else {
                                let (lo, hi) = acc
                                    .iter()
                                    .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
                                let mid = (lo + hi) * 0.5;
                                if (cp - mid).abs() <= (cm - mid).abs() {
                                    cp
                                } else {
                                    cm
                                }
                            }
                        }
                        _ => cont,
                    };
                    run.push(i);
                    if *k || prev.is_none() {
                        prev = Some((*x, u));
                    } else if u != cont {
                        // a pole that starts the far traversal of a seam edge
                        prev = Some((wrap_p(u, per), u));
                    }
                    acc.push(u);
                }
                if let Some(c) = centre {
                    // move inner loops next to the outer one
                    let m = acc.iter().sum::<f64>() / acc.len().max(1) as f64;
                    let shift = ((c - m) / per).round() * per;
                    acc.iter_mut().for_each(|x| *x += shift);
                } else {
                    let (lo, hi) = acc
                        .iter()
                        .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
                    centre = Some((lo + hi) * 0.5);
                }
                out.push(acc);
            }
            (0.0, out)
        };
        let mut valid: Vec<Vec<bool>> = raw
            .iter()
            .map(|l| l.iter().map(|r| is_plane || r.2 > 1e-9).collect())
            .collect();
        let mut us_l: Vec<Vec<f64>> = raw
            .iter()
            .map(|l| l.iter().map(|r| r.0).collect())
            .collect();
        let mut vs_l: Vec<Vec<f64>> = raw
            .iter()
            .map(|l| l.iter().map(|r| r.1).collect())
            .collect();
        if let Some(per) = per_u {
            let (o, u) = unwrap_coord(&us_l, &valid, per);
            s.u0 = o;
            us_l = u;
        }
        if let Some(per) = per_v {
            let all_ok: Vec<Vec<bool>> = valid.iter().map(|l| vec![true; l.len()]).collect();
            let (o, v) = unwrap_coord(&vs_l, &all_ok, per);
            s.v0 = o;
            vs_l = v;
        }
        // boundary points inserted in parameter space below (no 3D sample of an edge)
        let mut synth: Vec<Vec<bool>> = loops3.iter().map(|l| vec![false; l.1.len()]).collect();
        // Q-226: a periodic face between two closed boundaries that each wind once around the
        // axis (a ring of a cylinder, cone or torus written without a seam edge) is the
        // parameter band between them: ONE loop = A across the period, a cut line to B, B back
        // across the period, the same cut line one period on. Without this both boundaries were
        // separate zero-area loops, the CDT refused the face and the ear clip folded it
        // The band runs along u, or along v when no boundary winds around u and exactly two
        // wind around v: a torus ring around its TUBE (a bent wire or pin written without a
        // seam edge; Q-226 phase 6 – such faces came out with no triangles). The v case runs
        // the same code with both coordinates exchanged.
        let winding = |l: &[(f64, f64, f64)], ok: &[bool], per: f64, second: bool| -> i64 {
            let xs: Vec<f64> = l
                .iter()
                .zip(ok)
                .filter(|(_, k)| **k)
                .map(|(r, _)| if second { r.1 } else { r.0 })
                .collect();
            let n = xs.len();
            if n < 2 {
                return 0;
            }
            let t: f64 = (0..n)
                .map(|i| principal(xs[(i + 1) % n] - xs[i], per))
                .sum();
            (t / per).round() as i64
        };
        let winders = |per: f64, second: bool| -> usize {
            raw.iter()
                .zip(&valid)
                .filter(|(l, ok)| winding(l, ok, per, second) != 0)
                .count()
        };
        let band_axis: Option<(f64, bool)> = match (seam, per_u, per_v) {
            (true, _, _) => None,
            (false, Some(pu), Some(pv)) if winders(pu, false) == 0 && winders(pv, true) == 2 => {
                Some((pv, true))
            }
            (false, Some(pu), _) => Some((pu, false)),
            _ => None,
        };
        if let Some((per, swapped)) = band_axis {
            if swapped {
                std::mem::swap(&mut us_l, &mut vs_l);
            }
            // the surface at a point of the (possibly exchanged) band coordinates
            let ev = |p: [f64; 2]| {
                if swapped {
                    s.eval([p[1], p[0]])
                } else {
                    s.eval(p)
                }
            };
            let wind: Vec<i64> = raw
                .iter()
                .zip(&valid)
                .map(|(l, ok)| {
                    let xs: Vec<f64> = l
                        .iter()
                        .zip(ok)
                        .filter(|(_, k)| **k)
                        .map(|(r, _)| if swapped { r.1 } else { r.0 })
                        .collect();
                    let n = xs.len();
                    if n < 2 {
                        return 0;
                    }
                    let t: f64 = (0..n)
                        .map(|i| principal(xs[(i + 1) % n] - xs[i], per))
                        .sum();
                    (t / per).round() as i64
                })
                .collect();
            let band: Vec<usize> = (0..wind.len()).filter(|&i| wind[i] != 0).collect();
            if band.len() == 2
                && band.iter().all(|&i| {
                    wind[i].abs() == 1
                        && valid[i].iter().all(|k| *k)
                        && fine(
                            &raw[i]
                                .iter()
                                .map(|r| if swapped { r.1 } else { r.0 })
                                .collect::<Vec<_>>(),
                            per,
                        )
                })
            {
                let (ia, ib) = (band[0], band[1]);
                // Q-226 phase 7: when the other coordinate is periodic too (a torus), B can sit a
                // period above or below A and both bands are closed – the face is the one its
                // boundaries bound. σu × σv points along the surface normal: in (u, v) the face
                // lies left of A when its normal is the surface's, right of it otherwise (the
                // exchanged coordinates mirror that). A torus half between its two equators
                // (both at v = 0 / π, equally near) was meshed as the other half: reversed
                // against every neighbour.
                let per_y = if swapped { per_u } else { per_v };
                if let Some(py) = per_y {
                    let mean = |l: usize| -> f64 {
                        vs_l[l].iter().sum::<f64>() / vs_l[l].len().max(1) as f64
                    };
                    let up = ((wind[ia] > 0) == same_sense) != swapped;
                    let d = mean(ib) - mean(ia);
                    let k = if up {
                        (d / py).floor()
                    } else {
                        (d / py).ceil()
                    };
                    let d2 = d - k * py;
                    if k != 0.0 && d2.abs() > 1e-9 * py && (py - d2.abs()) > 1e-9 * py {
                        vs_l[ib].iter_mut().for_each(|y| *y -= k * py);
                    }
                }
                // the cut lies in the largest free gap of the other loops (holes), at a vertex
                // of A and the vertex of B nearest to it in u
                let others: Vec<f64> = (0..us_l.len())
                    .filter(|i| !band.contains(i))
                    .flat_map(|i| {
                        us_l[i]
                            .iter()
                            .zip(&valid[i])
                            .filter(|(_, k)| **k)
                            .map(|(u, _)| *u)
                            .collect::<Vec<_>>()
                    })
                    .collect();
                let near = |l: usize, c: f64| -> Option<usize> {
                    (0..us_l[l].len())
                        .filter(|&j| valid[l][j])
                        .min_by(|&a, &b| {
                            principal(us_l[l][a] - c, per)
                                .abs()
                                .partial_cmp(&principal(us_l[l][b] - c, per).abs())
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                };
                let cut = if others.is_empty() {
                    valid[ia].iter().position(|k| *k).map(|j| us_l[ia][j])
                } else {
                    Some(gap_mid(others, per))
                };
                // loop l from vertex st, running in direction dir (+1: u grows), u continuous
                // from near `start`; closed by its first point one period on
                type Run = (Vec<[f64; 2]>, Vec<V3>, Vec<bool>);
                let run = |l: usize, st: usize, dir: i64, start: f64| -> Run {
                    let n = us_l[l].len();
                    let fwd = wind[l] == dir;
                    let mut prev = (us_l[l][st], start + principal(us_l[l][st] - start, per));
                    let (mut uv, mut p3, mut ok) = (vec![], vec![], vec![]);
                    for k in 0..n {
                        let j = if fwd { (st + k) % n } else { (st + n - k) % n };
                        if valid[l][j] {
                            prev = (us_l[l][j], prev.1 + principal(us_l[l][j] - prev.0, per));
                        }
                        uv.push([prev.1, vs_l[l][j]]);
                        p3.push(loops3[l].1[j]);
                        ok.push(valid[l][j]);
                    }
                    uv.push([uv[0][0] + dir as f64 * per, uv[0][1]]);
                    p3.push(p3[0]);
                    ok.push(ok[0]);
                    (uv, p3, ok)
                };
                // holes as the merged loop will hold them: next to the band's period
                let hole_uv = |ua: f64| -> Vec<Vec<[f64; 2]>> {
                    (0..loops3.len())
                        .filter(|i| !band.contains(i))
                        .map(|i| {
                            let m = us_l[i].iter().sum::<f64>() / us_l[i].len().max(1) as f64;
                            let sh = ((ua + per * 0.5 - m) / per).round() * per;
                            us_l[i]
                                .iter()
                                .zip(&vs_l[i])
                                .map(|(u, v)| [u + sh, *v])
                                .collect()
                        })
                        .collect()
                };
                // the cut must not cross a boundary (a castellated ring: a cut at a tooth
                // corner runs through the tooth): candidates by distance from `cut`, the first
                // clear one wins (else the nearest)
                let clear = |p: [f64; 2], q: [f64; 2], polys: &[&Vec<[f64; 2]>]| -> bool {
                    let o = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
                        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
                    };
                    let same = |a: [f64; 2], b: [f64; 2]| {
                        (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-12
                    };
                    let len = (q[0] - p[0]).hypot(q[1] - p[1]).max(1e-300);
                    for sh in [-per, 0.0, per] {
                        for poly in polys {
                            let n = poly.len();
                            for i in 0..n {
                                let a = [poly[i][0] + sh, poly[i][1]];
                                let b = [poly[(i + 1) % n][0] + sh, poly[(i + 1) % n][1]];
                                if same(a, p) || same(a, q) || same(b, p) || same(b, q) {
                                    continue;
                                }
                                if o(p, q, a) * o(p, q, b) < 0.0 && o(a, b, p) * o(a, b, q) < 0.0 {
                                    return false;
                                }
                                // a vertex lying on the cut (collinear overlap)
                                let t = ((a[0] - p[0]) * (q[0] - p[0])
                                    + (a[1] - p[1]) * (q[1] - p[1]))
                                    / (len * len);
                                if t > 0.0
                                    && t < 1.0
                                    && (o(p, q, a) / len).abs() < 1e-9 * (1.0 + per)
                                {
                                    return false;
                                }
                            }
                        }
                    }
                    true
                };
                let mut cands: Vec<usize> = (0..us_l[ia].len()).filter(|&j| valid[ia][j]).collect();
                if let Some(c) = cut {
                    cands.sort_by(|&a, &b| {
                        principal(us_l[ia][a] - c, per)
                            .abs()
                            .partial_cmp(&principal(us_l[ia][b] - c, per).abs())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                }
                let mut chosen: Option<(Run, Run)> = None;
                for &a0 in cands.iter().take(64) {
                    let Some(b0) = near(ib, us_l[ia][a0]) else {
                        break;
                    };
                    let ra = run(ia, a0, 1, us_l[ia][a0]);
                    let ua = ra.0[0][0];
                    let rb = run(ib, b0, -1, ua + per);
                    let holes = hole_uv(ua);
                    let mut polys: Vec<&Vec<[f64; 2]>> = vec![&ra.0, &rb.0];
                    polys.extend(holes.iter());
                    let ok = clear(*ra.0.last().expect("loop"), rb.0[0], &polys);
                    if ok || chosen.is_none() {
                        chosen = Some((ra, rb));
                    }
                    if ok {
                        break;
                    }
                }
                if let Some((ra, rb)) = chosen {
                    let ua = ra.0[0][0];
                    // cut line sampled to the chord tolerance (both copies alike)
                    let cut_pts = |p: [f64; 2], q: [f64; 2]| -> Vec<[f64; 2]> {
                        let at = |t: f64| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                        let mut n = 1;
                        while n < 1024 {
                            let ok = (0..n).all(|i| {
                                let (a, b) = (
                                    ev(at(i as f64 / n as f64)).0,
                                    ev(at((i + 1) as f64 / n as f64)).0,
                                );
                                (ev(at((i as f64 + 0.5) / n as f64)).0 - (a + b) * 0.5).len() <= tol
                            });
                            if ok {
                                break;
                            }
                            n *= 2;
                        }
                        (1..n).map(|i| at(i as f64 / n as f64)).collect()
                    };
                    let c1 = cut_pts(*ra.0.last().expect("loop"), rb.0[0]);
                    let c2 = cut_pts(*rb.0.last().expect("loop"), ra.0[0]);
                    let (mut mu, mut mv, mut m3, mut mok, mut msy) =
                        (vec![], vec![], vec![], vec![], vec![]);
                    for (r, c) in [(&ra, &c1), (&rb, &c2)] {
                        for ((p, q), k) in r.0.iter().zip(&r.1).zip(&r.2) {
                            mu.push(p[0]);
                            mv.push(p[1]);
                            m3.push(*q);
                            mok.push(*k);
                            msy.push(false);
                        }
                        for p in c {
                            mu.push(p[0]);
                            mv.push(p[1]);
                            m3.push(ev(*p).0);
                            mok.push(true);
                            msy.push(true);
                        }
                    }
                    let (mut l3, mut lu, mut lv, mut lok, mut lsy) =
                        (vec![(true, m3)], vec![mu], vec![mv], vec![mok], vec![msy]);
                    for i in (0..loops3.len()).filter(|i| !band.contains(i)) {
                        // holes next to the band's period
                        let m = us_l[i].iter().sum::<f64>() / us_l[i].len().max(1) as f64;
                        let sh = ((ua + per * 0.5 - m) / per).round() * per;
                        l3.push((false, loops3[i].1.clone()));
                        lu.push(us_l[i].iter().map(|u| u + sh).collect());
                        lv.push(vs_l[i].clone());
                        lok.push(valid[i].clone());
                        lsy.push(synth[i].clone());
                    }
                    loops3 = l3;
                    us_l = lu;
                    vs_l = lv;
                    valid = lok;
                    synth = lsy;
                }
            }
            if swapped {
                std::mem::swap(&mut us_l, &mut vs_l);
            }
        }
        // Q-226 phase 6: a sphere or cone face bounded by ONE closed boundary that winds once
        // around the axis (a dome or a tip written without a seam edge) reaches from it to the
        // pole / apex on the side the face lies on. Its loop: the boundary across the period, a
        // meridian up to the pole, the pole line back across the period, the same meridian one
        // period on back down. Before, the boundary alone was a zero-area line and the face
        // came out with no triangles.
        let pole_kind = matches!(kind, Kind::Sphere { .. } | Kind::Cone { .. });
        // (`raw` still holds the boundaries as read: a band merged above came from two)
        if let (Some(per), false, 1, 1, true) = (per_u, seam, raw.len(), loops3.len(), pole_kind) {
            let w = winding(&raw[0], &valid[0], per, false);
            let n = us_l[0].len();
            let us_raw: Vec<f64> = raw[0].iter().map(|r| r.0).collect();
            // σu × σv points along the surface normal of both kinds: in (u, v) the face lies
            // left of its boundary when its normal is the surface's, right of it otherwise
            let up = (w > 0) == same_sense;
            let vmean = vs_l[0].iter().sum::<f64>() / n.max(1) as f64;
            let pole = match kind {
                Kind::Sphere { .. } => Some(if up { PI / 2.0 } else { -PI / 2.0 }),
                Kind::Cone { r, tan } if tan.abs() > 1e-12 => {
                    let apex = -r / tan;
                    ((apex > vmean) == up).then_some(apex)
                }
                _ => None,
            };
            if let (Some(pv), 1, true, true) = (
                pole,
                w.abs(),
                n >= 3 && valid[0].iter().all(|k| *k),
                fine(&us_raw, per),
            ) {
                // the boundary from its first point, u continuous, closed one period on
                let mut prev = (us_raw[0], us_l[0][0]);
                let (mut mu, mut mv, mut m3) = (vec![], vec![], vec![]);
                for j in 0..n {
                    prev = (us_raw[j], prev.1 + principal(us_raw[j] - prev.0, per));
                    mu.push(prev.1);
                    mv.push(vs_l[0][j]);
                    m3.push(loops3[0].1[j]);
                }
                let (ua, ue) = (mu[0], mu[0] + w as f64 * per);
                let vb = mv[0];
                // meridian samples (v strictly between the boundary and the pole) to the
                // chord tolerance; both copies use the same values and the same 3D points
                let mut k = 1;
                while k < 1024 {
                    let ok = (0..k).all(|i| {
                        let at = |t: f64| [ua, vb + (pv - vb) * t];
                        let (a, b) = (
                            s.eval(at(i as f64 / k as f64)).0,
                            s.eval(at((i + 1) as f64 / k as f64)).0,
                        );
                        (s.eval(at((i as f64 + 0.5) / k as f64)).0 - (a + b) * 0.5).len() <= tol
                    });
                    if ok {
                        break;
                    }
                    k *= 2;
                }
                let mer: Vec<(f64, V3)> = (1..k)
                    .map(|i| {
                        let v = vb + (pv - vb) * i as f64 / k as f64;
                        (v, s.eval([ua, v]).0)
                    })
                    .collect();
                let polep = s.eval([ua, pv]).0;
                let mut msy = vec![false; n];
                // closing boundary point one period on
                mu.push(ue);
                mv.push(vb);
                m3.push(m3[0]);
                msy.push(false);
                for (v, p) in &mer {
                    mu.push(ue);
                    mv.push(*v);
                    m3.push(*p);
                    msy.push(true);
                }
                for u in [ue, ua] {
                    mu.push(u);
                    mv.push(pv);
                    m3.push(polep);
                    msy.push(true);
                }
                for (v, p) in mer.iter().rev() {
                    mu.push(ua);
                    mv.push(*v);
                    m3.push(*p);
                    msy.push(true);
                }
                let nm = mu.len();
                loops3 = vec![(true, m3)];
                us_l = vec![mu];
                vs_l = vec![mv];
                valid = vec![vec![true; nm]];
                synth = vec![msy];
            }
        }
        // to uv; points on the axis (sphere poles, cone apex) take the u of a neighbour
        let mut outer2: Vec<[f64; 2]> = vec![];
        let mut holes2: Vec<Vec<[f64; 2]>> = vec![];
        let mut outer3: Vec<Option<V3>> = vec![];
        let mut holes3: Vec<Vec<Option<V3>>> = vec![];
        for (li, (is_outer, pts3)) in loops3.iter().enumerate() {
            let mut uv: Vec<[f64; 2]> = us_l[li]
                .iter()
                .zip(&vs_l[li])
                .map(|(u, v)| [*u, *v])
                .collect();
            let mut p3: Vec<Option<V3>> = pts3
                .iter()
                .zip(&synth[li])
                .map(|(p, sy)| (!sy).then_some(*p))
                .collect();
            // a boundary point on a collapsed side (the side's single 3D point) between two
            // neighbours off that side: the boundary runs along the side from where the
            // incoming edge meets it to where the outgoing one leaves – without this the loop
            // cut the corner (a straight uv chord between the two edges), the CDT kept
            // refining towards it and folded triangles over the cut-off part
            let mut ok_l: Vec<bool> = valid[li].clone();
            if !collapsed.is_empty() && ok_l.len() == uv.len() {
                let d = s.gen.as_ref().map(|g| g.domain()).unwrap_or([0.0; 4]);
                let span = [d[1] - d[0], d[3] - d[2]];
                let mut out: Vec<[f64; 2]> = Vec::with_capacity(uv.len() + 2);
                let mut out3: Vec<Option<V3>> = Vec::with_capacity(uv.len() + 2);
                let mut out_ok: Vec<bool> = Vec::with_capacity(uv.len() + 2);
                let m = uv.len();
                for i in 0..m {
                    let side = collapsed.iter().find(|(k, x)| {
                        let c = k / 2;
                        (uv[i][c] - x).abs() <= 1e-6 * span[c]
                    });
                    if let (Some(&(k, x)), true) = (side, m >= 3) {
                        let (c, o) = (k / 2, 1 - k / 2);
                        let (a, b) = (uv[(i + m - 1) % m], uv[(i + 1) % m]);
                        let off = |q: [f64; 2]| (q[c] - x).abs() > 1e-6 * span[c];
                        if off(a) && off(b) && (a[o] - b[o]).abs() > 1e-6 * span[o] {
                            for t in [a[o], b[o]] {
                                let mut q = [0.0; 2];
                                q[c] = x;
                                q[o] = t;
                                out.push(q);
                                out3.push(p3[i]);
                                out_ok.push(true);
                            }
                            continue;
                        }
                    }
                    out.push(uv[i]);
                    out3.push(p3[i]);
                    out_ok.push(ok_l[i]);
                }
                uv = out;
                p3 = out3;
                ok_l = out_ok;
            }
            let n = uv.len();
            let on_axis: Vec<bool> = ok_l.iter().map(|k| !k).collect();
            for i in 0..n {
                if on_axis[i] {
                    let (pu, nu) = (uv[(i + n - 1) % n][0], uv[(i + 1) % n][0]);
                    uv[i][0] = pu;
                    if !on_axis[(i + 1) % n] && (nu - pu).abs() > 1e-9 {
                        // split the pole into two points so the polygon follows the pole line
                        uv.insert(i + 1, [nu, uv[i][1]]);
                        p3.insert(i + 1, p3[i]);
                        break;
                    }
                }
            }
            // a jump of the periodic coordinate between consecutive points
            // (seam edges meeting at a pole) runs along the pole line
            if let Some(per) = per_u {
                let mut out: Vec<[f64; 2]> = Vec::with_capacity(uv.len() + 2);
                let mut out3: Vec<Option<V3>> = Vec::with_capacity(uv.len() + 2);
                for i in 0..uv.len() {
                    if i > 0 && (uv[i][0] - uv[i - 1][0]).abs() > per * 0.5 {
                        out.push([uv[i - 1][0], uv[i][1]]);
                        out3.push(None);
                    }
                    out.push(uv[i]);
                    out3.push(p3[i]);
                }
                uv = out;
                p3 = out3;
            }
            if *is_outer && outer2.is_empty() {
                outer2 = uv;
                outer3 = p3;
            } else {
                holes2.push(uv);
                holes3.push(p3);
            }
        }
        (outer2, holes2, outer3, holes3)
    };
    if outer2.len() < 3 {
        return None;
    }
    // Q-226 phase 8: a free-form face (no period) with one boundary whose loop runs against
    // its normal (surface normal x same_sense) – the file's topology (every neighbour uses the
    // shared edges the other way) says the loop is right: the face is meshed to agree with
    // its loop. Such faces (a sense flag written wrong) were drawn reversed against all their
    // neighbours. Only when the loop clearly encloses area in (u, v).
    if matches!(kind, Kind::Generic)
        && s.u_period().is_none()
        && s.v_period().is_none()
        && holes2.is_empty()
    {
        let a = area2(&outer2);
        let (lo, hi) = outer2
            .iter()
            .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            });
        let box_a = (hi[0] - lo[0]) * (hi[1] - lo[1]);
        if box_a > 0.0 && a.abs() > 0.1 * box_a && (a > 0.0) != same_sense {
            same_sense = !same_sense;
        }
    }
    // orientation in uv: outer CCW, holes CW
    if area2(&outer2) < 0.0 {
        outer2.reverse();
        outer3.reverse();
    }
    for (h, h3) in holes2.iter_mut().zip(holes3.iter_mut()) {
        if area2(h) > 0.0 {
            h.reverse();
            h3.reverse();
        }
    }
    let loops_uv: Vec<Vec<[f64; 2]>> = std::iter::once(outer2.clone())
        .chain(holes2.iter().cloned())
        .collect();
    let loops_p3: Vec<Vec<Option<V3>>> = std::iter::once(outer3.clone())
        .chain(holes3.iter().cloned())
        .collect();
    // all boundary points (parameter box, curvature samples); the bridged
    // polygon is only built when the CDT path fails (bridging is quadratic)
    let poly: Vec<[f64; 2]> = loops_uv.iter().flatten().copied().collect();
    // generic surfaces: mean |∂σ/∂u|, |∂σ/∂v| over the boundary's parameter box
    let gen_scale = match &s.gen {
        Some(g) => {
            let (lo, hi) = poly
                .iter()
                .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                    (
                        [lo[0].min(p[0]), lo[1].min(p[1])],
                        [hi[0].max(p[0]), hi[1].max(p[1])],
                    )
                });
            let (mut a, mut b) = (0.0, 0.0);
            for i in 0..3 {
                for j in 0..3 {
                    let u = s.gen_u(lo[0] + (hi[0] - lo[0]) * (0.25 + 0.25 * i as f64));
                    let v = s.gen_v(lo[1] + (hi[1] - lo[1]) * (0.25 + 0.25 * j as f64));
                    let (su, sv) = g.derivs(u, v);
                    a += su.len() / 9.0;
                    b += sv.len() / 9.0;
                }
            }
            (a.max(1e-9), b.max(1e-9))
        }
        None => (1.0, 1.0),
    };
    // ear-clip in roughly metric coordinates so "short diagonal" means short in 3D
    let us = match kind {
        Kind::Plane => 1.0,
        Kind::Cylinder { r } | Kind::Sphere { r } | Kind::Cone { r, .. } => r.abs().max(1e-6),
        Kind::Torus { big, .. } => big.abs().max(1e-6),
        Kind::Generic => gen_scale.0,
    };
    let vs = match kind {
        Kind::Generic => gen_scale.1,
        Kind::Sphere { r } => r.abs().max(1e-6),
        Kind::Torus { small, .. } => small.abs().max(1e-6),
        _ => 1.0,
    };
    // zero-area face (both sides of a sliver on the same curve – seen in
    // kernel-written offset solids): nothing to draw, but not a failure.
    // Overflowing parameter loops (area / perimeter not finite): the face is
    // given up – untangling cannot move points at ±inf apart and ear clipping
    // a 16 k-point loop through them spent the whole budget, each for a
    // couple of non-finite triangles removed afterwards anyway (run 15,
    // mutation seed 111092: 2.3 s bulk load + 1.2 s untangle / ear clip).
    let overflowing: bool = {
        let sc = |l: &Vec<[f64; 2]>| l.iter().map(|p| [p[0] * us, p[1] * vs]).collect::<Vec<_>>();
        let area: f64 = loops_uv
            .iter()
            .map(|l| area2(&sc(l)).abs())
            .next()
            .unwrap_or(0.0)
            - loops_uv
                .iter()
                .skip(1)
                .map(|l| area2(&sc(l)).abs())
                .sum::<f64>();
        let o = sc(&loops_uv[0]);
        let perim: f64 = (0..o.len())
            .map(|i| {
                let (a, b) = (o[i], o[(i + 1) % o.len()]);
                (a[0] - b[0]).hypot(a[1] - b[1])
            })
            .sum();
        if area.abs() <= 1e-9 * perim * perim {
            return Some((Mesh::default(), FacePath::Cdt));
        }
        !(area.is_finite() && perim.is_finite())
    };
    if overflowing {
        return None;
    }
    // constrained Delaunay + Ruppert refinement in metric (u·su, v·sv) space:
    // maximum triangle area from the chord tolerance and the smallest
    // curvature radius (h² / 8r ≤ tol); ear clipping is the fallback
    // per-direction curvature (1/radius) in metric units; straight
    // directions (cylinder/cone generators, extrusions) get long triangles
    let (ku, kv) = match kind {
        Kind::Plane => (0.0, 0.0),
        Kind::Cylinder { r } => (1.0 / r.abs().max(1e-9), 0.0),
        Kind::Cone { .. } => {
            // smallest boundary radius (the face may reach close to the apex)
            let rmin = loops3
                .iter()
                .flat_map(|l| l.1.iter())
                .map(|p| {
                    let q = s.inv.apply(*p);
                    q.x.hypot(q.y)
                })
                .fold(f64::MAX, f64::min);
            (1.0 / rmin.max(tol * 4.0), 0.0)
        }
        Kind::Sphere { r } => (1.0 / r.abs().max(1e-9), 1.0 / r.abs().max(1e-9)),
        Kind::Torus { big, small, .. } => (
            1.0 / (big.abs() - small.abs()).abs().max(small.abs()).max(1e-9),
            1.0 / small.abs().max(1e-9),
        ),
        Kind::Generic => s.gen.as_ref().map_or((0.0, 0.0), |g| {
            curvatures(g, &poly, &|u| s.gen_u(u), &|v| s.gen_v(v))
        }),
    };
    let ext = {
        let (lo, hi) = poly
            .iter()
            .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            });
        [
            ((hi[0] - lo[0]) * us).max(1e-12),
            ((hi[1] - lo[1]) * vs).max(1e-12),
        ]
    };
    let step = |k: f64, e: f64| {
        if k > 1e-12 {
            ((8.0 * tol / k).sqrt() * 0.8).min(e)
        } else {
            e
        }
    };
    let (hu, hv) = (step(ku, ext[0]), step(kv, ext[1]));
    let refine = ku > 1e-12 || kv > 1e-12;
    let max_area = refine.then(|| 3f64.sqrt() / 4.0);
    let (su_r, sv_r) = (us / hu, vs / hv);
    let loops_m: Vec<Vec<[f64; 2]>> = loops_uv
        .iter()
        .map(|l| l.iter().map(|p| [p[0] * su_r, p[1] * sv_r]).collect())
        .collect();
    // a triangle (refinement space) whose surface deviates from its plane by
    // more than the tolerance at the centroid or an edge midpoint gets its
    // centroid inserted
    let to_uv = |p: [f64; 2]| [p[0] / su_r, p[1] / sv_r];
    // Q-226 phase 8: the midpoint of a boundary (constraint) edge is not checked – that edge
    // is never split, so its error (the 3D chord between two boundary samples vs the surface
    // at the parameter midpoint) stays whatever centroid goes in. Checking it inserted
    // centroids ever closer to the boundary until the area limit: slivers whose surface
    // point lies outside the 3D chord, folded over their neighbours (edges used twice in
    // one direction on revolved B-spline rings)
    let split = |a: [f64; 2], b: [f64; 2], c: [f64; 2], fixed: [bool; 3]| -> Option<[f64; 2]> {
        if rc.is_infinite() {
            return None;
        }
        let (pa, pb, pc) = (s.eval(to_uv(a)).0, s.eval(to_uv(b)).0, s.eval(to_uv(c)).0);
        let cen = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
        let mut err = (s.eval(to_uv(cen)).0 - (pa + pb + pc) * (1.0 / 3.0)).len();
        for (k, (x, y, px, py)) in [(a, b, pa, pb), (b, c, pb, pc), (c, a, pc, pa)]
            .into_iter()
            .enumerate()
        {
            if fixed[k] {
                continue;
            }
            let m = [(x[0] + y[0]) * 0.5, (x[1] + y[1]) * 0.5];
            err = err.max((s.eval(to_uv(m)).0 - (px + py) * 0.5).len());
        }
        let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
        // overflowing surfaces (positions at ±inf / NaN) are not refined:
        // no split makes their chord error finite (run 12)
        (err.is_finite() && err > tol && area > 1e-6).then_some(cen)
    };
    // CDT; on refusal untangle the loops in parameter space (3D boundary
    // points stay the shared edge samples) and retry; last resort ear clipping
    // refined without splitting boundary edges (watertight as well)
    let mut path = FacePath::Cdt;
    let mut fan_closed = false;
    finish::discard();
    let mut res = if force_fallback {
        None
    } else {
        cdt_refined(&loops_m, max_area, 200_000, &split)
    };
    let mut loops_fix = loops_m.clone();
    if res.is_none()
        && !force_fallback
        && crate::uvfix::untangle(&mut loops_fix, 20).is_some_and(|n| n > 0)
    {
        res = cdt_refined(&loops_fix, max_area, 200_000, &split);
        if res.is_some() {
            path = FacePath::Untangled;
        }
    }
    let (poly, tris, src) = match res {
        Some((pts, t, src)) => (
            pts.iter()
                .map(|p| [p[0] / su_r, p[1] / sv_r])
                .collect::<Vec<_>>(),
            t,
            src,
        ),
        None => {
            finish::discard();
            path = FacePath::Fallback;
            let tags = bridge(&loops_fix);
            let mut pts: Vec<[f64; 2]> = tags.iter().map(|&(l, i)| loops_fix[l][i]).collect();
            let metric: Vec<[f64; 2]> = pts
                .iter()
                .map(|p| [p[0] / su_r * us, p[1] / sv_r * vs])
                .collect();
            let (mut t, fc) = crate::facet::ear_clip_cut(&metric);
            fan_closed = fc;
            let n0 = pts.len();
            let fixed: std::collections::HashSet<(usize, usize)> = (0..n0)
                .map(|i| (i.min((i + 1) % n0), i.max((i + 1) % n0)))
                .collect();
            // chord error at the centroid and at midpoints of edges that may be
            // split (boundary edges are fixed: their error is the boundary
            // sampling's, refining next to them only makes slivers)
            let bad = |a: [f64; 2], b: [f64; 2], c: [f64; 2], fx: [bool; 3]| -> bool {
                let area =
                    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() * 0.5;
                if max_area.is_some_and(|ma| area > 4.0 * ma) {
                    return true;
                }
                if rc.is_infinite() || area <= 1e-6 {
                    return false;
                }
                let (pa, pb, pc) = (s.eval(to_uv(a)).0, s.eval(to_uv(b)).0, s.eval(to_uv(c)).0);
                let cen = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
                let mut err = (s.eval(to_uv(cen)).0 - (pa + pb + pc) * (1.0 / 3.0)).len();
                for (k, (x, y, px, py)) in [(a, b, pa, pb), (b, c, pb, pc), (c, a, pc, pa)]
                    .into_iter()
                    .enumerate()
                {
                    if !fx[k] {
                        let m = [(x[0] + y[0]) * 0.5, (x[1] + y[1]) * 0.5];
                        err = err.max((s.eval(to_uv(m)).0 - (px + py) * 0.5).len());
                    }
                }
                err.is_finite() && err > tol
            };
            crate::uvfix::refine_keep_boundary(&mut pts, &mut t, &fixed, &bad, 200_000);
            (
                pts.iter()
                    .map(|p| [p[0] / su_r, p[1] / sv_r])
                    .collect::<Vec<_>>(),
                t,
                tags,
            )
        }
    };
    // a budget-cut ear clip closes its remaining polygon with a fan whose
    // collinear triangles must stay (dropping them opens the mesh – run 16)
    let fan = path == FacePath::Fallback && fan_closed;
    // original 3D point of a CDT input vertex
    let orig = |vi: usize| -> Option<V3> {
        src.get(vi)
            .and_then(|&(l, i)| loops_p3.get(l).and_then(|lp| lp.get(i)).copied().flatten())
    };
    let metric: Vec<[f64; 2]> = poly.iter().map(|p| [p[0] * us, p[1] * vs]).collect();
    let uv_scale = {
        let (lo, hi) = metric
            .iter()
            .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            });
        ((hi[0] - lo[0]) * (hi[1] - lo[1])).max(1e-300)
    };
    // subdivision level from the chord tolerance
    // Q-226 phase 9: the normal at a point of a collapsed side (σ along the side is zero, the
    // evaluated cross product is noise) is the surface normal just inside the domain
    let pole_normal = |q: [f64; 2]| -> Option<V3> {
        let g = s.gen.as_ref()?;
        let d = g.domain();
        let (k, x) = collapsed.iter().find(|(k, x)| {
            let c = k / 2;
            (q[c] - x).abs() <= 1e-6 * (d[2 * c + 1] - d[2 * c])
        })?;
        let c = k / 2;
        let mut r = q;
        r[c] = x + if k % 2 == 0 { 1e-4 } else { -1e-4 } * (d[2 * c + 1] - d[2 * c]);
        Some(s.eval(r).1)
    };
    let mut m = Mesh::default();
    let mut shared = vec![u32::MAX; poly.len()];
    let mut is_orig: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    // per emitted triangle its CDT vertices (the winding fix of slivers below)
    let mut uv_tris: Vec<[usize; 3]> = Vec::new();
    for t in tris {
        let (a, b, c) = (poly[t[0]], poly[t[1]], poly[t[2]]);
        // degenerate in parameter space (collinear boundary points): the
        // image is a curve, a flat triangle across it would be a spurious membrane
        if !fan
            && area2(&[
                [a[0] * us, a[1] * vs],
                [b[0] * us, b[1] * vs],
                [c[0] * us, c[1] * vs],
            ])
            .abs()
                < 1e-14 * uv_scale
        {
            continue;
        }
        {
            let mut idx = [0u32; 3];
            for (k, &vi) in t.iter().enumerate() {
                if shared[vi] == u32::MAX {
                    let (p, nrm) = s.eval(poly[vi]);
                    let nrm = pole_normal(poly[vi]).unwrap_or(nrm);
                    let o = orig(vi);
                    let p = o.unwrap_or(p);
                    if o.is_some() {
                        is_orig.insert(m.positions.len());
                    }
                    let nrm = if same_sense { nrm } else { -nrm };
                    shared[vi] = m.positions.len() as u32;
                    m.positions.push([p.x as f32, p.y as f32, p.z as f32]);
                    m.normals.push([nrm.x as f32, nrm.y as f32, nrm.z as f32]);
                }
                idx[k] = shared[vi];
            }
            m.indices.extend(idx);
            uv_tris.push([t[0], t[1], t[2]]);
        }
    }
    // make winding agree with the face normal (per triangle): per triangle (swap?, |area|,
    // face normal)
    let mut dec: Vec<(bool, f64, V3)> = Vec::with_capacity(uv_tris.len());
    for (t, uvt) in m.indices.chunks(3).zip(&uv_tris) {
        let p = |i: u32| {
            let q = m.positions[i as usize];
            v3(q[0] as f64, q[1] as f64, q[2] as f64)
        };
        let mut geo = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
        // Q-226 phase 9: a sliver of original boundary samples (a nearly
        // straight run of edge points, e.g. the run-out of a fillet) has no
        // reliable normal of its own – its width is below the f32 grid of the
        // positions or the samples' distance from the surface, so the sign is
        // noise and a flip folds it against its neighbours. Its winding follows
        // its parameter-space triangle instead, i.e. the surface points at its
        // (u, v) corners.
        let longest = [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
            .iter()
            .map(|&(i, j)| (p(j) - p(i)).len())
            .fold(0.0, f64::max);
        let magnitude = t
            .iter()
            .flat_map(|&i| m.positions[i as usize])
            .fold(0.0_f64, |a, x| a.max((x as f64).abs()));
        let noise = POSITION_NOISE * magnitude * longest;
        if geo.len() < SLIVER_SINE * longest * longest || geo.len() < noise {
            let q = |vi: usize| s.eval(poly[vi]).0;
            let at = (q(uvt[1]) - q(uvt[0])).cross(q(uvt[2]) - q(uvt[0]));
            if at.len() > 0.0 {
                geo = at;
            }
        }
        // the face normal of the triangle: its first vertex's normal while the three vertex
        // normals agree; otherwise (a strongly curved coarse triangle, a vertex whose normal is
        // ill-defined) the surface normal at its parameter-space centroid
        let nv = |i: u32| {
            let q = m.normals[i as usize];
            v3(q[0] as f64, q[1] as f64, q[2] as f64)
        };
        let (n0, n1, n2) = (nv(t[0]), nv(t[1]), nv(t[2]));
        let agree = n0.dot(n1) > 0.5 && n1.dot(n2) > 0.5 && n0.dot(n2) > 0.5;
        let nn = if agree {
            n0
        } else {
            let c = [0, 1].map(|k| (poly[uvt[0]][k] + poly[uvt[1]][k] + poly[uvt[2]][k]) / 3.0);
            let n = s.eval(c).1;
            if same_sense {
                n
            } else {
                -n
            }
        };
        dec.push((geo.dot(nn) < 0.0, geo.len(), nn));
    }
    // Q-226 phase 9: the triangles of one face share their parameter-space orientation, so on a
    // regular surface they all keep or all turn their vertex order. A triangle whose stored
    // image is turned over (a narrow band bent within its own plane, sampled to a chord
    // tolerance wider than the band: a rim chord passes beyond the other rim and no refinement
    // can unfold it) would turn the other way and become a fold with edges used twice in one
    // direction. Such a minority triangle takes its winding from the surface's own orientation
    // around its (u, v) centroid instead.
    let (keep_w, swap_w) =
        dec.iter().fold(
            (0.0, 0.0),
            |(k, sw), d| {
                if d.0 {
                    (k, sw + d.1)
                } else {
                    (k + d.1, sw)
                }
            },
        );
    let majority_swaps = swap_w > keep_w;
    for (k, uvt) in uv_tris.iter().enumerate() {
        if dec[k].0 == majority_swaps {
            continue;
        }
        let [a, b, c] = uvt.map(|vi| poly[vi]);
        let cen = [0, 1].map(|j| (a[j] + b[j] + c[j]) / 3.0);
        // Q-226 phase 9 step 4: the orientation is the surface's Jacobian σu × σv at the
        // centroid times the sign of the (u, v) triangle. Its firmness is the sine between σu
        // and σv – a property of the surface there, not of the triangle: a long thin (u, v)
        // triangle (a fan from one inner point to a densely sampled boundary near a collapsed
        // side) has a well-defined orientation although its own image is a sliver; judging it
        // by its image left such fans folded against their neighbours.
        let ext = [0, 1].map(|j| {
            let (lo, hi) = [a[j], b[j], c[j]]
                .iter()
                .fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
            hi - lo
        });
        let e = 1e-3;
        let p0 = s.eval(cen).0;
        let su = s.eval([cen[0] + ext[0] * e, cen[1]]).0 - p0;
        let sv = s.eval([cen[0], cen[1] + ext[1] * e]).0 - p0;
        let jac = su.cross(sv);
        let uv_area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let local = jac * uv_area.signum();
        if uv_area != 0.0 && jac.len() > 0.0 && jac.len() >= SLIVER_SINE * su.len() * sv.len() {
            dec[k].0 = local.dot(dec[k].2) < 0.0;
        }
    }
    for (t, d) in m.indices.chunks_mut(3).zip(&dec) {
        if d.0 {
            t.swap(1, 2);
        }
    }
    // weld coincident vertices inside the face (seam column of a whole-domain
    // face, pole rows): rounding makes u = 0 / u = period and pole points
    // differ in the last bits
    {
        let eps = (tol * 1e-4).max(1e-12);
        let key = |p: [f32; 3]| p.map(|x| (x as f64 / eps).round() as i64);
        let mut first: std::collections::HashMap<[i64; 3], u32> = std::collections::HashMap::new();
        // shared boundary points (original edge samples) win over evaluated ones
        for &i in &is_orig {
            first.entry(key(m.positions[i])).or_insert(i as u32);
        }
        let remap: Vec<u32> = (0..m.positions.len())
            .map(|i| *first.entry(key(m.positions[i])).or_insert(i as u32))
            .collect();
        for x in m.indices.iter_mut() {
            *x = remap[*x as usize];
        }
    }
    // drop zero-area triangles (degenerate boundaries)
    let p = |i: u32| {
        let q = m.positions[i as usize];
        v3(q[0] as f64, q[1] as f64, q[2] as f64)
    };
    // – except slivers of three distinct original boundary samples: they
    // close T-junctions where a loop vertex touches another loop's edge
    // (untangled faces, collinear sample runs), keeping the mesh watertight
    let sliver = |t: &[u32]| {
        t[0] != t[1]
            && t[1] != t[2]
            && t[0] != t[2]
            && t.iter().all(|&i| is_orig.contains(&(i as usize)))
    };
    let kept: Vec<u32> = m
        .indices
        .chunks(3)
        .filter(|t| (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).len() > 1e-18 || sliver(t))
        .flatten()
        .copied()
        .collect();
    m.indices = kept;
    finish::end();
    (!m.indices.is_empty()).then_some((m, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run 19: the phase grace is thread CPU time – time the thread does not
    /// run (a loaded machine; here a sleep) does not use it up.
    #[test]
    #[cfg(unix)]
    fn phase_grace_counts_cpu_time_not_wall_time() {
        let _b = crate::uvfix::budget::set(Some(std::time::Instant::now()));
        let phase = PhaseGrace::start();
        std::thread::sleep(PHASE_GRACE * 2);
        assert!(crate::uvfix::budget::expired());
        assert!(!phase.give_up(), "a sleeping thread used up the grace");
        let t0 = thread_time();
        let mut x = 1u64;
        while thread_time() - t0 < PHASE_GRACE + std::time::Duration::from_millis(5) {
            x = std::hint::black_box(x.wrapping_mul(3));
        }
        assert!(phase.give_up(), "{x}");
        crate::uvfix::budget::take_cut();
    }

    fn rectangle(n: usize, w: f64, h: f64) -> Vec<[f64; 2]> {
        let mut v = vec![];
        let t = |i: usize| i as f64 / n as f64;
        v.extend((0..n).map(|i| [w * t(i), 0.0]));
        v.extend((0..n).map(|i| [w, h * t(i)]));
        v.extend((0..n).map(|i| [w - w * t(i), h]));
        v.extend((0..n).map(|i| [0.0, h - h * t(i)]));
        v
    }

    /// Machine speed reference for the CDT load budgets (run 19: the test
    /// host's speed varied by 3× between runs): the load of a regular n-gon
    /// (no collinear runs – the well-behaved case), best of two, in ms.
    fn ngon_load_ms(n: usize) -> f64 {
        let l: Vec<[f64; 2]> = (0..n)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / n as f64;
                [a.cos(), a.sin()]
            })
            .collect();
        (0..2)
            .map(|_| {
                let t = std::time::Instant::now();
                cdt_refined(std::slice::from_ref(&l), None, 0, &|_, _, _, _| None)
                    .expect("n-gon triangulates");
                t.elapsed().as_secs_f64() * 1e3
            })
            .fold(f64::MAX, f64::min)
    }

    /// Run 16: a 49 k-vertex seam rectangle took spade's load 0.66 s
    /// (quadratic in collinear runs); with the Steiner grid ≈ 50 ms, with
    /// the randomised insertion of run 18 ≈ 80 ms.
    #[test]
    fn timing_collinear_boundary_loads_near_linear() {
        let l = rectangle(12288, 18.5, 6.5);
        let t = std::time::Instant::now();
        let (p, tris, src) = cdt_refined(std::slice::from_ref(&l), None, 0, &|_, _, _, _| None)
            .expect("rectangle triangulates");
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let r = ngon_load_ms(l.len());
        // n-gon and rectangle load alike (run 19); the quadratic load this
        // guards against took 0.66 s where the rectangle now takes ≈ 80 ms
        // the n-gon reference is measured at another moment: the busy build machine's slack covers both (Q-304)
        let lim = crate::perf::budget_ms(300f64.max(2.5 * r));
        eprintln!("PERF 49 k collinear boundary CDT: {ms:.1} ms (budget {lim:.0} ms = slack × max(300, 2.5 × n-gon {r:.1} ms))");
        assert!(ms < lim, "{ms:.1} ms");
        // every boundary vertex kept, area covered exactly
        assert_eq!(src.iter().filter(|s| s.0 != usize::MAX).count(), l.len());
        let area: f64 = tris
            .iter()
            .map(|t| area2(&[p[t[0]], p[t[1]], p[t[2]]]).abs())
            .sum::<f64>();
        assert!((area - 18.5 * 6.5).abs() < 1e-6 * area, "{area}");
    }

    /// Run 17: one long straight run on an otherwise curved boundary (half
    /// disc, 30 k arc + 20 k diameter points) loaded plainly in 3.4 s; with
    /// the grid ≈ 90 ms, with the randomised insertion (run 18) similar.
    #[test]
    fn timing_long_collinear_run_on_a_curved_boundary_loads_fast() {
        let half_disc = |nc: usize, nl: usize| -> Vec<[f64; 2]> {
            let mut l: Vec<[f64; 2]> = (0..nc)
                .map(|i| {
                    let a = i as f64 * std::f64::consts::PI / nc as f64;
                    [a.cos(), a.sin()]
                })
                .collect();
            l.extend((0..nl).map(|i| [-1.0 + 2.0 * i as f64 / nl as f64, 0.0]));
            l
        };
        let l = half_disc(30_000, 20_000);
        let t = std::time::Instant::now();
        let (p, tris, src) = cdt_refined(std::slice::from_ref(&l), None, 0, &|_, _, _, _| None)
            .expect("half disc triangulates");
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let r = ngon_load_ms(l.len());
        let lim = crate::perf::budget_ms(400f64.max(3.0 * r));
        eprintln!("PERF half disc 30 k arc + 20 k line CDT: {ms:.1} ms (budget {lim:.0} ms = slack × max(400, 3 × n-gon {r:.1} ms))");
        assert!(ms < lim, "{ms:.1} ms");
        assert_eq!(src.iter().filter(|s| s.0 != usize::MAX).count(), l.len());
        // area of the inscribed 30 k-gon half
        let n = 30_000f64;
        let exact = 0.5 * n * (std::f64::consts::PI / n).sin();
        let area: f64 = tris
            .iter()
            .map(|t| area2(&[p[t[0]], p[t[1]], p[t[2]]]).abs())
            .sum::<f64>();
        assert!((area - exact).abs() < 1e-6, "{area} vs {exact}");
    }

    /// Run 18 (V2 sweep seed 130005, a cloned B-spline record): a 9 k-point
    /// boundary run that is nearly but not exactly straight (y = 1e-20 ·
    /// (1 + 2.3e-4 √x), the rest of the loop a unit triangle). spade's vertex
    /// bulk load took 1 s on it, with the Steiner grid > 60 s, both
    /// uninterruptible; the randomised insertion ≈ 10 ms.
    #[test]
    fn timing_nearly_straight_run_loads_fast() {
        for y0 in [1e-20, 1e-4] {
            let n = 9000;
            let mut l = vec![[0.0, 0.0], [2e-12, 0.0], [2e-12, y0]];
            l.extend((1..=n).map(|i| {
                let x = i as f64 / n as f64;
                [x, y0 * (1.0 + 2.32e-4 * x.sqrt())]
            }));
            l.push([0.0, 1.0]);
            let t = std::time::Instant::now();
            let (p, tris, src) = cdt_refined(std::slice::from_ref(&l), None, 0, &|_, _, _, _| None)
                .expect("triangulates");
            let ms = t.elapsed().as_secs_f64() * 1e3;
            eprintln!("PERF nearly straight 9 k run (y0 {y0:e}) CDT: {ms:.1} ms (budget 100 ms)");
            assert!(ms < crate::perf::budget_ms(100.0), "{ms:.1} ms");
            // (the 1e-20 step is below the 1e-12 duplicate distance: dropped)
            assert_eq!(
                src.iter().filter(|s| s.0 != usize::MAX).count(),
                if y0 < 1e-12 { l.len() - 1 } else { l.len() }
            );
            // every boundary vertex is its own source (sources moved along with
            // the insertion order; helper grid vertices have none)
            for (v, &(li, i)) in src.iter().enumerate().filter(|(_, s)| s.0 != usize::MAX) {
                assert_eq!((li, p[v]), (0, l[i]));
            }
            let area: f64 = tris
                .iter()
                .map(|t| area2(&[p[t[0]], p[t[1]], p[t[2]]]).abs())
                .sum::<f64>();
            let exact = area2(&l).abs();
            assert!((area - exact).abs() < 1e-9, "{area} vs {exact}");
        }
    }

    /// A helper grid point that coincides with a boundary vertex makes the
    /// grid load refuse; the retry without the grid triangulates the face.
    #[test]
    fn chord_refinement_is_told_which_triangle_edges_are_boundary_edges() {
        // Q-226 phase 8: the split callback gets, per triangle edge k (vertex k to k + 1),
        // whether it is a constraint (boundary) edge – the chord error of such an edge is not
        // lowered by any interior point, checking it inserted slivers along the boundary
        let l = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.5], [0.0, 1.0]];
        let seg = |a: [f64; 2], b: [f64; 2]| {
            (0..l.len()).any(|i| {
                let (p, q) = (l[i], l[(i + 1) % l.len()]);
                (p == a && q == b) || (p == b && q == a)
            })
        };
        let seen = std::cell::RefCell::new((0usize, 0usize));
        let split = |a: [f64; 2], b: [f64; 2], c: [f64; 2], fixed: [bool; 3]| {
            for (k, (x, y)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
                assert_eq!(fixed[k], seg(x, y), "edge {x:?}-{y:?}");
                let mut sn = seen.borrow_mut();
                if fixed[k] {
                    sn.0 += 1;
                } else {
                    sn.1 += 1;
                }
            }
            None
        };
        cdt_refined(std::slice::from_ref(&l), None, 0, &split).expect("triangulated");
        // 3 triangles: the 5 boundary edges once, the 2 diagonals from both sides
        assert_eq!(*seen.borrow(), (5, 4));
    }

    #[test]
    fn grid_point_on_the_boundary_retries_without_grid() {
        use spade::Triangulation;
        let mut l = rectangle(300, 10.0, 10.0);
        let pts = |l: &[[f64; 2]]| {
            l.iter()
                .map(|p| spade::Point2::new(p[0], p[1]))
                .collect::<Vec<_>>()
        };
        let g0 = helper_grid(&pts(&l))[0];
        // notch in the bottom edge through the first grid point
        let k = l.iter().position(|p| p[1] == 0.0 && p[0] > g0.x).unwrap();
        l.insert(k, [g0.x, g0.y]);
        let v = pts(&l);
        assert_eq!(helper_grid(&v)[0], g0);
        let edges: Vec<[usize; 2]> = (0..v.len()).map(|i| [i, (i + 1) % v.len()]).collect();
        assert!(matches!(
            constrained_polled_with(&v, &edges, true),
            Err(true)
        ));
        let (cdt, at) = constrained_polled(&v, &edges).expect("retried without the grid");
        assert_eq!(
            (cdt.num_vertices(), cdt.num_constraints(), at.len()),
            (v.len(), v.len(), v.len())
        );
    }

    /// Run 16: area refinement in time-adaptive chunks ends near the budget
    /// (the gain over fixed 8192-vertex chunks shows on large meshes – fine
    /// torus at 150 ms: 234 → 200 ms – where a chunk costs more). Q-157 /
    /// D-076: measured on the budget's work clock (10 µs per new vertex), not
    /// on the wall clock – desktop run 44089667987 failed here because a busy
    /// build machine gave the thread 47.8 ms for nothing. The same property:
    /// real work is done (> 1000 vertices) and the chunks end at the budget,
    /// at most one smallest chunk (256 vertices = 2.56 ms) past it, where one
    /// fixed 8192-vertex chunk alone would take 82 ms.
    #[test]
    fn area_refinement_chunks_end_near_the_budget() {
        use crate::uvfix::budget;
        let l = rectangle(64, 100.0, 100.0);
        let per = std::time::Duration::from_micros(10);
        let _clock = budget::work_clock(per);
        // the finishing reserve from the constant-sized estimate, not from other tests' measurements
        finish::set(Some(1e-6));
        let start = budget::now();
        let _b = budget::set(Some(start + std::time::Duration::from_millis(30)));
        let (p, _, _) =
            cdt_refined(&[l], Some(0.001), 200_000, &|_, _, _, _| None).expect("refined");
        let ms = budget::now().saturating_duration_since(start).as_secs_f64() * 1e3;
        finish::set(None);
        eprintln!(
            "area refinement at a 30 ms work budget (10 µs per vertex): {ms:.2} ms of work, {} vertices",
            p.len()
        );
        assert!(p.len() > 1000, "{} vertices", p.len());
        assert!(ms > 20.0, "{ms:.2} ms – stopped far before the budget");
        assert!(ms <= 30.0 + 2.56 + 1e-6, "{ms:.2} ms");
    }
}

#[cfg(test)]
mod repeatable_cdt_tests {
    /// Q-226: the same boundary gives the same triangles in the same order on every call (spade's bulk load
    /// inserted its skipped vertices in std hash-set order, which differs per set instance and per process).
    #[test]
    fn the_same_boundary_triangulates_in_the_same_order_every_time() {
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut checked = 0;
        for case in 0..600 {
            // unit parameter square of a ruled patch: one side densely sampled in pairs (pins along an
            // edge), the sides next to it sampled evenly, the far side by its corners only, every sample
            // off its side by evaluation noise (~1e-17) – nearly collinear runs on the convex hull, which
            // spade's bulk load skips and inserts afterwards in hash-set order
            let (pairs, m) = (4 + (rnd() * 13.0) as usize, 1 + (rnd() * 5.0) as usize);
            let half = (0.1 + 0.39 * rnd()) / pairs as f64;
            let mut noise = || {
                if rnd() < 0.5 {
                    0.0
                } else {
                    (rnd() - 0.3) * 1e-16
                }
            };
            let mut l: Vec<[f64; 2]> = vec![];
            for i in 0..m {
                l.push([noise().abs(), 1.0 - (i + 1) as f64 / (m + 1) as f64]);
            }
            l.push([0.0, 0.0]);
            for i in 0..pairs {
                let c = (i as f64 + 0.5) / pairs as f64;
                l.push([c - half, noise()]);
                l.push([c + half, noise()]);
            }
            l.push([1.0, 0.0]);
            for i in 0..m {
                l.push([1.0, (i + 1) as f64 / (m + 1) as f64]);
            }
            l.push([1.0, 1.0]);
            l.push([0.0, 1.0]);
            let none =
                |_: [f64; 2], _: [f64; 2], _: [f64; 2], _: [bool; 3]| -> Option<[f64; 2]> { None };
            let Some(first) = super::cdt_refined(std::slice::from_ref(&l), None, 0, &none) else {
                continue;
            };
            checked += 1;
            for _ in 0..6 {
                let again = super::cdt_refined(std::slice::from_ref(&l), None, 0, &none)
                    .expect("same input");
                assert_eq!(again.0, first.0, "case {case}: vertices");
                assert_eq!(again.1, first.1, "case {case}: triangle order");
            }
        }
        assert!(checked > 400, "{checked}");
    }
}
