//! Polygon booleans for the layer artwork: profiles ↔ tr-geom shapes (1 nm
//! integer grid, `i_overlay` underneath) and the solder-mask regions of one
//! board side.
//!
//! tr-3d has no boolean engine of its own; everything here goes through
//! `tr_geom::boolean` (LGEO lane, same project). Profiles are polygonised
//! with the layer-art chord tolerance (inscribed chords), results come back
//! as straight-segment profiles (outer loop first, then holes).

use crate::brep::{arc_sweep, polygon, Profile, Seg};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use tr_geom::boolean::{self as gb, Join, Shapes, IP};

/// Multiply-rotate hasher for small integer keys (grid points / cells) –
/// SipHash dominated the arc recovery on big boards.
#[derive(Default, Clone, Copy)]
pub(crate) struct FastHasher(u64);

impl Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }
    fn write_i32(&mut self, v: i32) {
        self.write_u64(v as u32 as u64);
    }
}

pub(crate) type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

/// Grid units (nm) per mm.
const NM_PER_MM: f64 = 1e6;

/// Solder-mask colour over bare laminate (linear RGB).
pub const MASK_BARE: [f32; 3] = [0.03, 0.22, 0.07];
/// Solder-mask colour over copper (lighter, as on a real board).
pub const MASK_OVER: [f32; 3] = [0.10, 0.45, 0.15];

/// Options of the solder-mask sheet (see [`crate::layers::LayerArtOptions::mask`]).
#[derive(Clone, Debug)]
pub struct MaskOptions {
    /// Mask thickness (mm) on bare laminate and on copper.
    pub thickness: f64,
    /// Unused since tr-model 0.6.0 (`Board::via_mask_expansion_on` resolves
    /// via rules); kept so existing option literals compile.
    pub via_expansion: f64,
}

impl Default for MaskOptions {
    fn default() -> Self {
        MaskOptions {
            thickness: 0.02,
            via_expansion: 0.1016,
        }
    }
}

fn ring_area(r: &[IP]) -> f64 {
    let n = r.len();
    let mut a = 0.0;
    for i in 0..n {
        let (p, q) = (r[i], r[(i + 1) % n]);
        a += p.x as f64 * q.y as f64 - q.x as f64 * p.y as f64;
    }
    a / 2.0
}

/// Largest coordinate (nm) of the booleans; a point beyond it would land somewhere else.
const REACH_NM: f64 = (1i64 << 30) as f64;

fn ring(pts: &[[f64; 2]], ccw: bool) -> Option<Vec<IP>> {
    let far = |v: &f64| (v * NM_PER_MM).abs() > REACH_NM;
    if pts.iter().flatten().any(far) {
        return None;
    }
    let mut out: Vec<IP> = Vec::with_capacity(pts.len());
    for p in pts {
        let q = IP::new(
            (p[0] * NM_PER_MM).round() as i32,
            (p[1] * NM_PER_MM).round() as i32,
        );
        if out.last() != Some(&q) {
            out.push(q);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    if out.len() < 3 {
        return None;
    }
    let a = ring_area(&out);
    if a == 0.0 {
        return None;
    }
    if (a > 0.0) != ccw {
        out.reverse();
    }
    Some(out)
}

/// Circle of an input arc on the nm grid: centre x, y and radius (rounded).
pub type CircleKey = (i64, i64, i64);

/// Which input vertex came from which circular arc. Booleans on the integer
/// grid keep input vertices bit-exact, so after a union / difference every
/// surviving vertex can be traced back to its arc; runs of such vertices on
/// one circle become arcs again ([`regions_of_arcs`]) – far smaller STEP
/// files (one cylindrical face instead of a strip of planes) and smooth
/// walls in the view.
#[derive(Clone, Debug, Default)]
pub struct ArcIndex {
    map: FastMap<(i32, i32), Option<CircleKey>>,
}

impl ArcIndex {
    fn record(&mut self, p: IP, k: CircleKey) {
        self.map
            .entry((p.x, p.y))
            .and_modify(|e| {
                if *e != Some(k) {
                    *e = None; // on two different circles: ambiguous
                }
            })
            .or_insert(Some(k));
    }
    fn get(&self, p: IP) -> Option<CircleKey> {
        self.map.get(&(p.x, p.y)).copied().flatten()
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

fn grid(p: [f64; 2]) -> IP {
    IP::new(
        (p[0] * NM_PER_MM).round() as i32,
        (p[1] * NM_PER_MM).round() as i32,
    )
}

/// Polygonised loop (inscribed chords, as the layer art) with the circle of
/// every vertex that lies on an arc (arc end points included).
fn sampled(p: &Profile, tol: f64) -> Vec<([f64; 2], Option<CircleKey>)> {
    let mut out = vec![];
    for (i, sg) in p.iter().enumerate() {
        let en = p[(i + 1) % p.len()].start();
        match *sg {
            Seg::Line { start } => out.push((start, None)),
            Seg::Arc { start, center, ccw } => {
                let r = (start[0] - center[0]).hypot(start[1] - center[1]);
                let key = (
                    (center[0] * NM_PER_MM).round() as i64,
                    (center[1] * NM_PER_MM).round() as i64,
                    (r * NM_PER_MM).round() as i64,
                );
                let (a0, d) = arc_sweep(start, en, center, ccw);
                let n = crate::view::arc_steps(r, d, tol).max(2);
                out.push((start, Some(key)));
                for k in 1..n {
                    let a = a0 + d * k as f64 / n as f64;
                    out.push((
                        [center[0] + r * a.cos(), center[1] + r * a.sin()],
                        Some(key),
                    ));
                }
                // the end point is the next segment's start: on this circle too
                out.push((en, Some(key)));
            }
        }
    }
    out
}

fn ring_of(p: &Profile, tol: f64, ccw: bool, idx: &mut Option<&mut ArcIndex>) -> Option<Vec<IP>> {
    let sm = sampled(p, tol);
    if let Some(ix) = idx.as_deref_mut() {
        for (q, k) in &sm {
            if let Some(k) = k {
                ix.record(grid(*q), *k);
            }
        }
    }
    let pts: Vec<[f64; 2]> = sm.into_iter().map(|(q, _)| q).collect();
    ring(&pts, ccw)
}

/// One region (outer loop + holes) as an tr-geom shape: outer CCW, holes CW.
pub fn shape_of(loops: &[Profile], tol: f64) -> Option<Vec<Vec<IP>>> {
    shape_of_rec(loops, tol, None)
}

/// [`shape_of`] recording arc vertices in `idx`.
pub fn shape_of_rec(
    loops: &[Profile],
    tol: f64,
    mut idx: Option<&mut ArcIndex>,
) -> Option<Vec<Vec<IP>>> {
    let outer = ring_of(loops.first()?, tol, true, &mut idx)?;
    let mut s = vec![outer];
    for h in &loops[1..] {
        if let Some(r) = ring_of(h, tol, false, &mut idx) {
            s.push(r);
        }
    }
    Some(s)
}

/// Regions as tr-geom shapes (degenerate regions dropped).
pub fn shapes_of<'a>(regions: impl IntoIterator<Item = &'a [Profile]>, tol: f64) -> Shapes {
    regions
        .into_iter()
        .filter_map(|r| shape_of(r, tol))
        .collect()
}

/// [`shapes_of`] recording arc vertices in `idx`.
pub fn shapes_of_rec<'a>(
    regions: impl IntoIterator<Item = &'a [Profile]>,
    tol: f64,
    idx: &mut ArcIndex,
) -> Shapes {
    regions
        .into_iter()
        .filter_map(|r| shape_of_rec(r, tol, Some(&mut *idx)))
        .collect()
}

/// tr-geom shapes back to regions (straight-segment profiles, mm).
pub fn regions_of(s: &Shapes) -> Vec<Vec<Profile>> {
    regions_of_arcs(s, &ArcIndex::default(), 0.0)
}

fn mm_of(p: IP) -> [f64; 2] {
    [p.x as f64 / NM_PER_MM, p.y as f64 / NM_PER_MM]
}

/// One contour back to a profile: runs of ≥ 2 consecutive chords whose
/// vertices all lie on the same recorded circle (and turn the same way, each
/// chord < 90°) become one arc; their vertices are projected onto the exact
/// circle (moves ≤ 1 nm). Chords to vertices created by the boolean
/// (intersections) stay straight.
fn contour_profile(c: &[IP], idx: &ArcIndex, clear: &dyn Fn(usize, usize, f64) -> bool) -> Profile {
    let n = c.len();
    let keys: Vec<Option<CircleKey>> = c.iter().map(|p| idx.get(*p)).collect();
    let cen = |k: CircleKey| [k.0 as f64 / NM_PER_MM, k.1 as f64 / NM_PER_MM];
    let rad = |k: CircleKey| k.2 as f64 / NM_PER_MM;
    // direction of chord i → i+1 on its circle: +1 ccw, −1 cw, 0 not an arc chord
    let dir: Vec<i8> = (0..n)
        .map(|i| {
            let j = (i + 1) % n;
            match (keys[i], keys[j]) {
                (Some(a), Some(b)) if a == b => {
                    let o = cen(a);
                    let (p, q) = (mm_of(c[i]), mm_of(c[j]));
                    let (u, v) = ([p[0] - o[0], p[1] - o[1]], [q[0] - o[0], q[1] - o[1]]);
                    let cr = u[0] * v[1] - u[1] * v[0];
                    let dt = u[0] * v[0] + u[1] * v[1];
                    if dt <= 0.0 || cr == 0.0 {
                        0
                    } else if cr > 0.0 {
                        1
                    } else {
                        -1
                    }
                }
                _ => 0,
            }
        })
        .collect();
    let same = |i: usize, j: usize| dir[i] != 0 && dir[i] == dir[j] && keys[i] == keys[j];
    let proj = |i: usize| -> [f64; 2] {
        let p = mm_of(c[i]);
        match keys[i] {
            Some(k) => {
                let (o, r) = (cen(k), rad(k));
                let (dx, dy) = (p[0] - o[0], p[1] - o[1]);
                let l = dx.hypot(dy);
                if l > 0.0 {
                    [o[0] + r * dx / l, o[1] + r * dy / l]
                } else {
                    p
                }
            }
            None => p,
        }
    };
    if dir.iter().all(|&d| d == 0) {
        return polygon(&c.iter().map(|p| mm_of(*p)).collect::<Vec<_>>());
    }
    // whole contour on one circle: two half arcs
    if n >= 4
        && (0..n).all(|i| same(i, 0))
        && clear(0, n, max_sagitta(c, 0, n, rad(keys[0].unwrap())))
    {
        let k = keys[0].unwrap();
        let ccw = dir[0] > 0;
        return vec![
            Seg::Arc {
                start: proj(0),
                center: cen(k),
                ccw,
            },
            Seg::Arc {
                start: proj(n / 2),
                center: cen(k),
                ccw,
            },
        ];
    }
    // start at a chord that does not continue the previous chord's run
    let s0 = (0..n).find(|&i| !same((i + n - 1) % n, i)).unwrap_or(0);
    let mut out: Profile = vec![];
    let mut i = 0;
    while i < n {
        let e = (s0 + i) % n;
        if dir[e] != 0 {
            let mut len = 1;
            while i + len < n && same(e, (e + len) % n) {
                len += 1;
            }
            let k = keys[e].unwrap();
            if len >= 2 && clear(e, len, max_sagitta(c, e, len, rad(k))) {
                // a run sweeping (almost) all the way round is split in two
                if len >= 4 && len + 1 >= n {
                    let h = len / 2;
                    out.push(Seg::Arc {
                        start: proj(e),
                        center: cen(k),
                        ccw: dir[e] > 0,
                    });
                    out.push(Seg::Arc {
                        start: proj((e + h) % n),
                        center: cen(k),
                        ccw: dir[e] > 0,
                    });
                } else {
                    out.push(Seg::Arc {
                        start: proj(e),
                        center: cen(k),
                        ccw: dir[e] > 0,
                    });
                }
                i += len;
                continue;
            }
        }
        // straight chord (vertices on a recorded circle are projected, so an
        // arc ending here meets the line exactly)
        out.push(Seg::Line { start: proj(e) });
        i += 1;
    }
    out
}

/// Largest sagitta (mm) of the chords `e .. e + len` of contour `c` on a circle of radius `r`.
fn max_sagitta(c: &[IP], e: usize, len: usize, r: f64) -> f64 {
    let n = c.len();
    (0..len)
        .map(|k| {
            let (p, q) = (mm_of(c[(e + k) % n]), mm_of(c[(e + k + 1) % n]));
            let h = (p[0] - q[0]).hypot(p[1] - q[1]) / 2.0;
            r - (r * r - h * h).max(0.0).sqrt()
        })
        .fold(0.0, f64::max)
}

fn seg_seg_dist(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> f64 {
    let o = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let (d1, d2, d3, d4) = (o(a, b, c), o(a, b, d), o(c, d, a), o(c, d, b));
    if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
        return 0.0;
    }
    let pd = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = vx * vx + vy * vy;
        let t = if l2 > 0.0 {
            (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p[0] - a[0] - t * vx).hypot(p[1] - a[1] - t * vy)
    };
    pd(a, c, d)
        .min(pd(b, c, d))
        .min(pd(c, a, b))
        .min(pd(d, a, b))
}

/// Uniform grid over the chords of one shape (all its contours), to keep a
/// recovered arc from bulging into another boundary of the same shape
/// (tangent openings, near-touching copper): such runs stay polygonal.
/// Shapes with at most this many chords are checked without a grid.
const SMALL_SHAPE: usize = 256;

struct SegGrid<'a> {
    sh: &'a [Vec<IP>],
    cell: f64,
    map: FastMap<(i64, i64), Vec<(u32, u32)>>,
}

impl<'a> SegGrid<'a> {
    fn new(sh: &'a [Vec<IP>], cell: f64) -> Self {
        let mut map: FastMap<(i64, i64), Vec<(u32, u32)>> = FastMap::default();
        if sh.iter().map(|c| c.len()).sum::<usize>() <= SMALL_SHAPE {
            return SegGrid { sh, cell, map }; // small shape: brute force in `clear`
        }
        for (ci, c) in sh.iter().enumerate() {
            let n = c.len();
            for i in 0..n {
                let (p, q) = (mm_of(c[i]), mm_of(c[(i + 1) % n]));
                let (x0, x1) = (
                    (p[0].min(q[0]) / cell).floor() as i64,
                    (p[0].max(q[0]) / cell).floor() as i64,
                );
                let (y0, y1) = (
                    (p[1].min(q[1]) / cell).floor() as i64,
                    (p[1].max(q[1]) / cell).floor() as i64,
                );
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        map.entry((x, y)).or_default().push((ci as u32, i as u32));
                    }
                }
            }
        }
        SegGrid { sh, cell, map }
    }

    /// No chord of the shape other than the run `e .. e + len` of contour
    /// `ci` (and its two neighbours) comes closer than `d` to the run.
    fn clear(&self, ci: usize, e: usize, len: usize, d: f64) -> bool {
        let c = &self.sh[ci];
        let n = c.len();
        let run: Vec<[f64; 2]> = (0..=len).map(|k| mm_of(c[(e + k) % n])).collect();
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in &run {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        let own = |cj: usize, j: usize| {
            cj == ci && (len + 2 >= n || (j + n - (e + n - 1) % n) % n <= len + 1)
        };
        let near = |cj: usize, j: usize| {
            let o = &self.sh[cj];
            let (a, b) = (mm_of(o[j]), mm_of(o[(j + 1) % o.len()]));
            run.windows(2).any(|w| seg_seg_dist(w[0], w[1], a, b) < d)
        };
        if self.map.is_empty() {
            return !self
                .sh
                .iter()
                .enumerate()
                .any(|(cj, o)| (0..o.len()).any(|j| !own(cj, j) && near(cj, j)));
        }
        for x in ((lo[0] - d) / self.cell).floor() as i64..=((hi[0] + d) / self.cell).floor() as i64
        {
            for y in
                ((lo[1] - d) / self.cell).floor() as i64..=((hi[1] + d) / self.cell).floor() as i64
            {
                let Some(v) = self.map.get(&(x, y)) else {
                    continue;
                };
                for &(cj, j) in v {
                    let (cj, j) = (cj as usize, j as usize);
                    if own(cj, j) {
                        continue;
                    }
                    if near(cj, j) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

/// tr-geom shapes back to regions, recovering the arcs recorded in `idx`
/// where the arc keeps clear (sagitta + `tol` + 1 µm) of every other
/// boundary of its shape.
pub fn regions_of_arcs(s: &Shapes, idx: &ArcIndex, tol: f64) -> Vec<Vec<Profile>> {
    s.iter()
        .filter(|sh| !sh.is_empty() && sh[0].len() >= 3)
        .map(|sh| {
            let mut own;
            let sh = match separate_pinches(sh, PINCH_SHIFT_NM) {
                Some(moved) => {
                    own = moved;
                    own.retain(|c| c.len() >= 3);
                    &own
                }
                None => sh,
            };
            let g = SegGrid::new(sh, 0.25);
            sh.iter()
                .enumerate()
                .filter(|(_, c)| c.len() >= 3)
                .map(|(ci, c)| {
                    contour_profile(c, idx, &|e, len, sag| g.clear(ci, e, len, sag + tol + 1e-3))
                })
                .collect()
        })
        .collect()
}

/// Distance (nm) a repeated boundary vertex is moved to separate a pinch.
pub const PINCH_SHIFT_NM: i32 = 10;

/// Separate pinch vertices of one shape: the integer booleans may return
/// contours that touch at a single vertex (a hole touching the outer contour or
/// another hole, an outer contour running through one point twice). Triangulators
/// (CDT) and B-rep readers want disjoint loops, so every repeated occurrence of a
/// vertex but the first is pulled off it into the one of its two sectors (left =
/// material, right = not; outer CCW, holes CW) that no other edge at the vertex
/// enters: a convex sector gets a chamfer through two points at `d` nm along the
/// occurrence's edges, a reflex one moves the vertex `d` nm along the sector
/// bisector. The region changes by a sliver of size `d` at the touching point
/// only. `None` when the shape has no repeated vertex.
pub fn separate_pinches(sh: &[Vec<IP>], d: i32) -> Option<Vec<Vec<IP>>> {
    use std::f64::consts::TAU;
    let mut seen: FastMap<(i32, i32), u32> = FastMap::default();
    let mut dup = false;
    for c in sh {
        for p in c {
            let n = seen.entry((p.x, p.y)).or_insert(0);
            *n += 1;
            dup |= *n > 1;
        }
    }
    if !dup {
        return None;
    }
    // edge directions (angles) at every repeated vertex, from all occurrences
    let mut fan: FastMap<(i32, i32), Vec<f64>> = FastMap::default();
    let ang = |p: IP, q: IP| ((q.y - p.y) as f64).atan2((q.x - p.x) as f64);
    for c in sh {
        let n = c.len();
        for i in 0..n {
            let p = c[i];
            if seen[&(p.x, p.y)] > 1 {
                let f = fan.entry((p.x, p.y)).or_default();
                f.push(ang(p, c[(i + n - 1) % n]));
                f.push(ang(p, c[(i + 1) % n]));
            }
        }
    }
    // is any fan direction strictly inside the sector ccw from `from` to `to`?
    let entered = |f: &[f64], from: f64, to: f64| {
        let span = (to - from).rem_euclid(TAU);
        f.iter().any(|&x| {
            let r = (x - from).rem_euclid(TAU);
            r > 1e-9 && r < span - 1e-9
        })
    };
    let mut first: FastMap<(i32, i32), ()> = FastMap::default();
    let at = |p: IP, a: f64, t: f64| {
        IP::new(
            p.x + (a.cos() * t).round() as i32,
            p.y + (a.sin() * t).round() as i32,
        )
    };
    let len = |p: IP, q: IP| (((q.x - p.x) as f64).powi(2) + ((q.y - p.y) as f64).powi(2)).sqrt();
    let out = sh
        .iter()
        .map(|c| {
            let n = c.len();
            let mut nc: Vec<IP> = Vec::with_capacity(n + 4);
            for i in 0..n {
                let p = c[i];
                if seen[&(p.x, p.y)] < 2 || first.insert((p.x, p.y), ()).is_none() {
                    nc.push(p);
                    continue;
                }
                let (a, b) = (c[(i + n - 1) % n], c[(i + 1) % n]);
                let t = (d as f64).min(len(p, a) / 3.0).min(len(p, b) / 3.0);
                if t < 2.0 {
                    nc.push(p); // edges too short to move on the grid
                    continue;
                }
                let (ar, ao) = (ang(p, a), ang(p, b));
                let f = &fan[&(p.x, p.y)];
                // left (material) sector: ccw from the outgoing to the incoming edge; right: the other way
                let (from, to) = if !entered(f, ao, ar) {
                    (ao, ar)
                } else if !entered(f, ar, ao) {
                    (ar, ao)
                } else {
                    nc.push(p); // not a two-sided pinch we understand: keep
                    continue;
                };
                let span = (to - from).rem_euclid(TAU);
                if span < std::f64::consts::PI - 1e-3 {
                    // convex: chamfer inside the sector, in loop order
                    nc.push(at(p, ar, t));
                    nc.push(at(p, ao, t));
                } else {
                    nc.push(at(p, from + span / 2.0, t));
                }
            }
            nc.dedup();
            nc
        })
        .collect();
    Some(out)
}

/// Union of regions.
pub fn union(s: &Shapes) -> Shapes {
    gb::union_all(std::iter::once(s))
}

pub fn difference(a: &Shapes, b: &Shapes) -> Shapes {
    gb::difference(a, b)
}

pub fn intersection(a: &Shapes, b: &Shapes) -> Shapes {
    gb::intersection(a, b)
}

/// Grow (d > 0) or shrink (d < 0) by `d` mm with round joins (chord tolerance `tol` mm).
pub fn offset(s: &Shapes, d: f64, tol: f64) -> Shapes {
    if d == 0.0 {
        return s.clone();
    }
    gb::offset(s, tr_model::mm(d), Join::Round(tr_model::mm(tol.max(1e-6))))
}

/// Board region from the board loops (outline first, then cut-outs, holes,
/// slots – as [`crate::assembly::BoardSpec::loops`]): outline minus the union
/// of the rest, so cut-outs touching the outline are handled too.
pub fn board_region(loops: &[Profile], tol: f64) -> Shapes {
    board_region_rec(loops, tol, &mut ArcIndex::default())
}

/// [`board_region`] recording arc vertices in `idx`.
pub fn board_region_rec(loops: &[Profile], tol: f64, idx: &mut ArcIndex) -> Shapes {
    let Some(outline) = loops
        .first()
        .and_then(|o| shape_of_rec(std::slice::from_ref(o), tol, Some(&mut *idx)))
    else {
        return vec![];
    };
    let holes: Shapes = loops[1..]
        .iter()
        .filter_map(|h| shape_of_rec(std::slice::from_ref(h), tol, Some(&mut *idx)))
        .collect();
    if holes.is_empty() {
        return union(&vec![outline]);
    }
    difference(&vec![outline], &union(&holes))
}

/// Area (mm²) of shapes (holes subtract).
pub fn area(s: &Shapes) -> f64 {
    s.iter()
        .flat_map(|sh| sh.iter())
        .map(|r| ring_area(r))
        .sum::<f64>()
        / (NM_PER_MM * NM_PER_MM)
}

/// Solder-mask regions of one side.
#[derive(Clone, Debug, Default)]
pub struct SideMask {
    /// Merged copper of the side's outer layer.
    pub copper: Shapes,
    /// Union of all mask openings.
    pub openings: Shapes,
    /// Mask on bare laminate: board − openings − copper.
    pub bare: Shapes,
    /// Mask on copper: (copper ∩ board) − openings.
    pub over: Shapes,
}

/// Mask regions from the board region, the side's copper regions and the
/// opening regions.
pub fn side_mask(board: &Shapes, copper: &Shapes, openings: &Shapes) -> SideMask {
    let cu = union(copper);
    let open = union(openings);
    let free = difference(board, &open);
    let bare = difference(&free, &cu);
    let over = intersection(&cu, &free);
    SideMask {
        copper: cu,
        openings: open,
        bare,
        over,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brep::{circle, rect};

    #[test]
    fn pinches_are_separated() {
        use crate::brep::polygon;
        // diamond hole touching the bottom edge of the square at (5, 0)
        let sq = shape_of(&[rect(0.0, 0.0, 10.0, 10.0)], 0.001).unwrap();
        let dia = shape_of(
            &[polygon(&[[5.0, 0.0], [7.0, 2.0], [5.0, 4.0], [3.0, 2.0]])],
            0.001,
        )
        .unwrap();
        let r = difference(&vec![sq], &vec![dia]);
        let mut pts = std::collections::HashMap::new();
        let mut dup = false;
        for c in r.iter().flatten() {
            for p in c {
                dup |= pts.insert((p.x, p.y), ()).is_some();
            }
        }
        // whatever form i_overlay returns, the profiles must triangulate
        let regs = regions_of(&r);
        let a: f64 = regs
            .iter()
            .map(|rg| {
                crate::brep::signed_area(&rg[0]).abs()
                    - rg[1..]
                        .iter()
                        .map(|h| crate::brep::signed_area(h).abs())
                        .sum::<f64>()
            })
            .sum();
        assert!((a - 92.0).abs() < 1e-4, "{a}");
        for rg in &regs {
            assert!(crate::view::cdt_ok(rg, 0.001), "dup {dup}: {rg:?}");
        }
        if dup {
            let sep = separate_pinches(&r[0], PINCH_SHIFT_NM).unwrap();
            let mut seen = std::collections::HashSet::new();
            assert!(sep.iter().flatten().all(|p| seen.insert((p.x, p.y))));
        }
        // two holes touching each other at a vertex, inside the square
        let sq = shape_of(&[rect(0.0, 0.0, 10.0, 10.0)], 0.001).unwrap();
        let h1 = shape_of(&[polygon(&[[2.0, 2.0], [5.0, 5.0], [2.0, 5.0]])], 0.001).unwrap();
        let h2 = shape_of(&[polygon(&[[5.0, 5.0], [8.0, 5.0], [8.0, 8.0]])], 0.001).unwrap();
        let r = difference(&vec![sq], &vec![h1, h2]);
        let regs = regions_of(&r);
        for rg in &regs {
            assert!(crate::view::cdt_ok(rg, 0.001), "{rg:?}");
        }
        let a: f64 = regs
            .iter()
            .map(|rg| {
                crate::brep::signed_area(&rg[0]).abs()
                    - rg[1..]
                        .iter()
                        .map(|h| crate::brep::signed_area(h).abs())
                        .sum::<f64>()
            })
            .sum();
        assert!((a - 91.0).abs() < 1e-4, "{a}");
        // two squares touching at a corner (union), and a square ring whose hole touches the outer at a corner
        let u = union(&vec![
            shape_of(&[rect(0.0, 0.0, 1.0, 1.0)], 0.001).unwrap(),
            shape_of(&[rect(1.0, 1.0, 2.0, 2.0)], 0.001).unwrap(),
        ]);
        let ring = difference(
            &vec![shape_of(&[rect(0.0, 0.0, 4.0, 4.0)], 0.001).unwrap()],
            &vec![
                shape_of(&[rect(0.0, 0.0, 2.0, 2.0)], 0.001).unwrap(),
                shape_of(&[rect(2.0, 2.0, 3.0, 3.0)], 0.001).unwrap(),
            ],
        );
        for (r, want) in [(u, 2.0), (ring, 11.0)] {
            let regs = regions_of(&r);
            for rg in &regs {
                assert!(crate::view::cdt_ok(rg, 0.001), "{rg:?}");
            }
            let a: f64 = regs
                .iter()
                .map(|rg| {
                    crate::brep::signed_area(&rg[0]).abs()
                        - rg[1..]
                            .iter()
                            .map(|h| crate::brep::signed_area(h).abs())
                            .sum::<f64>()
                })
                .sum();
            assert!((a - want).abs() < 1e-4, "{a} vs {want}");
        }
    }

    #[test]
    fn square_minus_disc() {
        let tol = 0.001;
        let b = board_region(&[rect(0.0, 0.0, 10.0, 10.0), circle([5.0, 5.0], 1.0)], tol);
        let a = area(&b);
        // inscribed chords: the hole loses ≈ ⅔ · sagitta · perimeter
        assert!(
            (a - (100.0 - std::f64::consts::PI)).abs() < 0.67 * tol * std::f64::consts::TAU * 1.05,
            "{a}"
        );
        let r = regions_of(&b);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].len(), 2);
    }

    #[test]
    fn mask_partition() {
        let tol = 0.001;
        let board = board_region(&[rect(0.0, 0.0, 10.0, 10.0)], tol);
        let cu = shapes_of(
            [
                &[rect(1.0, 1.0, 3.0, 3.0)][..],
                &[rect(2.0, 2.0, 4.0, 4.0)][..],
            ],
            tol,
        );
        let open = offset(&shapes_of([&[rect(1.0, 1.0, 2.0, 2.0)][..]], tol), 0.1, tol);
        let m = side_mask(&board, &cu, &open);
        let (acu, aop, abare, aover) = (
            area(&m.copper),
            area(&m.openings),
            area(&m.bare),
            area(&m.over),
        );
        assert!((acu - 7.0).abs() < 1e-6, "{acu}");
        // opening 1.2 × 1.2 square with rounded corners (r 0.1)
        let exp = 1.2 * 1.2 - (4.0 - std::f64::consts::PI) * 0.01;
        assert!((aop - exp).abs() < 1e-3, "{aop}");
        // bare + over + openings = board
        assert!(
            (abare + aover + aop - 100.0).abs() < 1e-6,
            "{}",
            abare + aover + aop
        );
        // opening lies 1.1 × 1.1 on copper (plus rounded corner), rest on laminate
        assert!(aover < 7.0 && aover > 7.0 - 1.21);
    }

    fn arcs(r: &[Profile]) -> usize {
        r.iter()
            .flat_map(|p| p.iter())
            .filter(|s| matches!(s, Seg::Arc { .. }))
            .count()
    }

    #[test]
    fn arcs_recovered_after_union_and_difference() {
        let tol = 0.001;
        let mut idx = ArcIndex::default();
        // two overlapping discs: the union outline is two arcs meeting at the intersection points
        let s = shapes_of_rec(
            [
                &[circle([0.0, 0.0], 1.0)][..],
                &[circle([1.5, 0.0], 1.0)][..],
            ],
            tol,
            &mut idx,
        );
        let u = union(&s);
        let r = regions_of_arcs(&u, &idx, tol);
        assert_eq!(r.len(), 1);
        assert_eq!(arcs(&r[0]), 2, "{:?}", r[0]);
        // every arc vertex lies exactly on its circle
        for sg in &r[0][0] {
            if let Seg::Arc { start, center, .. } = *sg {
                assert!(((start[0] - center[0]).hypot(start[1] - center[1]) - 1.0).abs() < 1e-9);
            }
        }
        // square minus disc: the hole comes back as two half arcs, exact area of the true circle
        let mut idx = ArcIndex::default();
        let b = board_region_rec(
            &[rect(-5.0, -5.0, 5.0, 5.0), circle([0.0, 0.0], 1.0)],
            tol,
            &mut idx,
        );
        let r = regions_of_arcs(&b, &idx, tol);
        assert_eq!(r[0].len(), 2);
        assert_eq!(r[0][1].len(), 2);
        let a: f64 =
            crate::brep::signed_area(&r[0][0]).abs() - crate::brep::signed_area(&r[0][1]).abs();
        assert!((a - (100.0 - std::f64::consts::PI)).abs() < 1e-6, "{a}");
        // the same without the index: polygons only
        assert_eq!(arcs(&regions_of(&b)[0]), 0);
    }

    #[test]
    fn tangent_holes_stay_polygonal() {
        let tol = 0.01;
        let mut idx = ArcIndex::default();
        // two holes touching at one point (not a sample point): true arcs would touch, chords keep a gap
        let b = board_region_rec(
            &[
                rect(-5.0, -5.0, 5.0, 5.0),
                circle([-0.6, -0.8], 1.0),
                circle([0.6, 0.8], 1.0),
            ],
            tol,
            &mut idx,
        );
        let r = regions_of_arcs(&b, &idx, tol);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].len(), 3, "two separate holes");
        assert!(crate::view::cdt_ok(&r[0], tol), "caps must triangulate");
        assert!(arcs(&r[0]) < 4, "runs at the touching point stay chords");
        // far apart: both holes are full arcs again
        let mut idx = ArcIndex::default();
        let b = board_region_rec(
            &[
                rect(-5.0, -5.0, 5.0, 5.0),
                circle([-2.0, 0.0], 1.0),
                circle([2.0, 0.0], 1.0),
            ],
            tol,
            &mut idx,
        );
        let r = regions_of_arcs(&b, &idx, tol);
        assert_eq!(arcs(&r[0]), 4);
    }
}
