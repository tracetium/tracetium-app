//! Collisions between the solids of an assembly: boards, their parts, mechanical parts and cables.
//!
//! A [`Solid`] is a closed triangle mesh in the frame of the document it comes from; a query places it with a
//! [`Transform`], so moving a board builds nothing again. Two solids collide when a point of one is deeper than
//! [`TOLERANCE`] inside the other. Touching is no collision: a spacer stands on its board, and meshes are only as
//! exact as their chords. Two sheets that are both thinner than twice the tolerance are therefore never reported
//! against each other.
//!
//! All lengths in mm.

use std::collections::{HashMap, HashSet};

use crate::geom::{v3, Transform, V3};

/// Overlaps up to this depth count as touching.
pub const TOLERANCE: f64 = 0.1;

/// Triangles in a leaf of the box tree.
const LEAF: usize = 4;

/// Points inside a solid that are tried besides its surface: two equal solids at the same place have no corner
/// inside each other.
const CORE_POINTS: usize = 48;

/// A shell with free edges is a sheet, not a body, when its faces add up to more than this share of its area: 1 for a
/// flat face. A plate of 10 × 10 × 2 mm without one wall has 0.56 at most and stays a body.
const SHEET: f64 = 0.9;

/// Directions of the rays that decide whether a point is inside. Askew, so they rarely run along a face or edge.
const RAYS: [V3; 3] = [
    v3(0.36270, 0.21830, 0.90600),
    v3(-0.57130, 0.79010, -0.22240),
    v3(0.81510, -0.31170, -0.48830),
];

/// An axis-parallel box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box3 {
    pub min: V3,
    pub max: V3,
}

impl Box3 {
    const EMPTY: Box3 = Box3 {
        min: v3(f64::INFINITY, f64::INFINITY, f64::INFINITY),
        max: v3(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
    };

    fn of(points: &[V3]) -> Box3 {
        points.iter().fold(Box3::EMPTY, |b, p| b.with(*p))
    }

    fn with(self, p: V3) -> Box3 {
        Box3 {
            min: v3(
                self.min.x.min(p.x),
                self.min.y.min(p.y),
                self.min.z.min(p.z),
            ),
            max: v3(
                self.max.x.max(p.x),
                self.max.y.max(p.y),
                self.max.z.max(p.z),
            ),
        }
    }

    fn join(self, o: Box3) -> Box3 {
        self.with(o.min).with(o.max)
    }

    pub fn grown(self, by: f64) -> Box3 {
        let d = v3(by, by, by);
        Box3 {
            min: self.min - d,
            max: self.max + d,
        }
    }

    pub fn meets(&self, o: &Box3) -> bool {
        let (a, b, c, d) = (self.min.arr(), self.max.arr(), o.min.arr(), o.max.arr());
        (0..3).all(|k| a[k] <= d[k] && c[k] <= b[k])
    }

    pub fn holds(&self, p: V3) -> bool {
        self.meets(&Box3 { min: p, max: p })
    }

    /// The box around this one after `t`.
    pub fn placed(&self, t: &Transform) -> Box3 {
        let mut out = Box3::EMPTY;
        for i in 0..8 {
            let pick = |bit: usize, a: f64, b: f64| if i >> bit & 1 == 0 { a } else { b };
            out = out.with(t.apply(v3(
                pick(0, self.min.x, self.max.x),
                pick(1, self.min.y, self.max.y),
                pick(2, self.min.z, self.max.z),
            )));
        }
        out
    }

    /// Distance of `p` from the box, 0 inside.
    fn distance(&self, p: V3) -> f64 {
        let (lo, hi, p) = (self.min.arr(), self.max.arr(), p.arr());
        (0..3)
            .map(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// The part of the line `from + t · dir`, `t` in `t0..=t1`, inside the box.
    fn cut(&self, from: V3, dir: V3, t0: f64, t1: f64) -> Option<(f64, f64)> {
        let (lo, hi, o, d) = (self.min.arr(), self.max.arr(), from.arr(), dir.arr());
        let (mut a, mut b) = (t0, t1);
        for k in 0..3 {
            if d[k].abs() < 1e-12 {
                if o[k] < lo[k] || o[k] > hi[k] {
                    return None;
                }
            } else {
                let (x, y) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
                a = a.max(x.min(y));
                b = b.min(x.max(y));
            }
        }
        (a <= b).then_some((a, b))
    }
}

struct Node {
    bounds: Box3,
    /// A leaf: the first triangle. Otherwise the second child; the first one follows its parent.
    at: usize,
    /// Triangles of a leaf, 0 for an inner node.
    count: usize,
}

struct Tri {
    p: [V3; 3],
    /// Which closed surface of the solid it belongs to.
    shell: u32,
}

/// A closed triangle mesh that can be asked for collisions.
pub struct Solid {
    /// In the order of the tree.
    tris: Vec<Tri>,
    nodes: Vec<Node>,
    /// The different corners of the mesh.
    corners: Vec<V3>,
    core: Vec<V3>,
    /// The shells that enclose nothing, e.g. a label drawn as one face: no point is inside of them.
    sheets: HashSet<u32>,
}

/// What the triangles of one shell add up to.
#[derive(Default)]
struct Faces {
    /// Edges that an odd number of triangles has.
    free: HashSet<(usize, usize)>,
    area: f64,
    /// The sum of the triangles as vectors: zero for a closed surface.
    sum: V3,
}

impl Faces {
    fn add(&mut self, p: &[V3; 3], id: [usize; 3]) {
        for (a, b) in [(id[0], id[1]), (id[1], id[2]), (id[2], id[0])] {
            let edge = (a.min(b), a.max(b));
            if a != b && !self.free.remove(&edge) {
                self.free.insert(edge);
            }
        }
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        self.area += n.len();
        self.sum = self.sum + n;
    }

    /// Whether the shell is nearly flat. Models often have small gaps or miss a wall; those are bodies.
    fn is_sheet(&self) -> bool {
        !self.free.is_empty() && self.sum.len() > SHEET * self.area
    }
}

/// Where two solids run into each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlap {
    /// The deepest point found.
    pub at: V3,
    /// How far that point of one solid is from the surface of the other one.
    pub depth: f64,
}

impl Solid {
    /// The solid of a mesh. Triangles with a corner that is not a number are left out.
    pub fn new(triangles: impl IntoIterator<Item = [V3; 3]>) -> Solid {
        let mut corners = Vec::new();
        let mut ids: HashMap<[i64; 3], usize> = HashMap::new();
        let mut parent: Vec<usize> = Vec::new();
        let mut tris = Vec::new();
        for p in triangles {
            if !p.iter().all(|c| c.dot(*c).is_finite()) {
                continue;
            }
            let id = p.map(|c| {
                // corners of neighbouring faces differ in the last digits of an f32
                let key = c.arr().map(|v| (v * 1e4).round() as i64);
                *ids.entry(key).or_insert_with(|| {
                    corners.push(c);
                    parent.push(parent.len());
                    parent.len() - 1
                })
            });
            let root = find(&mut parent, id[0]);
            for i in &id[1..] {
                let r = find(&mut parent, *i);
                parent[r] = root;
            }
            tris.push((p, id));
        }
        let mut shells: HashMap<usize, u32> = HashMap::new();
        let mut faces: HashMap<u32, Faces> = HashMap::new();
        let mut tris: Vec<Tri> = tris
            .into_iter()
            .map(|(p, id)| {
                let next = shells.len() as u32;
                let shell = *shells.entry(find(&mut parent, id[0])).or_insert(next);
                faces.entry(shell).or_default().add(&p, id);
                Tri { p, shell }
            })
            .collect();
        let sheets = faces.into_iter().filter(|(_, f)| f.is_sheet());
        let sheets = sheets.map(|(shell, _)| shell).collect();
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            build(&mut tris, 0, &mut nodes);
        }
        let mut solid = Solid {
            tris,
            nodes,
            corners,
            core: Vec::new(),
            sheets,
        };
        solid.core = solid.core_points();
        solid
    }

    /// The solid of `mesh` placed by `t`.
    pub fn of_mesh(mesh: &crate::mesh::Mesh, t: &Transform) -> Solid {
        let p = |i: u32| {
            let [x, y, z] = mesh.positions[i as usize].map(f64::from);
            t.apply(v3(x, y, z))
        };
        Solid::new(
            mesh.indices
                .chunks_exact(3)
                .map(|t| [p(t[0]), p(t[1]), p(t[2])]),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    /// `None` for an empty solid.
    pub fn bounds(&self) -> Option<Box3> {
        self.nodes.first().map(|n| n.bounds)
    }

    /// Calls `leaf` with every triangle in a box `enter` lets through.
    fn walk<'a>(&'a self, enter: &mut dyn FnMut(&Box3) -> bool, leaf: &mut dyn FnMut(&'a Tri)) {
        let mut todo = Vec::new();
        if !self.nodes.is_empty() {
            todo.push(0);
        }
        while let Some(i) = todo.pop() {
            let n = &self.nodes[i];
            if !enter(&n.bounds) {
                continue;
            }
            if n.count == 0 {
                todo.push(n.at);
                todo.push(i + 1);
            } else {
                self.tris[n.at..n.at + n.count].iter().for_each(&mut *leaf);
            }
        }
    }

    /// The shells `p` is inside of. Two of the three rays decide, which forgives a gap in a mesh.
    fn shells_around(&self, p: V3) -> Vec<u32> {
        if !self.bounds().is_some_and(|b| b.holds(p)) {
            return Vec::new();
        }
        let mut votes: HashMap<u32, usize> = HashMap::new();
        for dir in RAYS {
            let mut crossed: HashMap<u32, usize> = HashMap::new();
            self.walk(
                &mut |b| b.cut(p, dir, 0.0, f64::INFINITY).is_some(),
                &mut |t| {
                    if crossing(p, dir, &t.p).is_some_and(|x| x > 0.0) {
                        *crossed.entry(t.shell).or_default() += 1;
                    }
                },
            );
            for (shell, n) in crossed {
                *votes.entry(shell).or_default() += n % 2;
            }
        }
        votes
            .into_iter()
            .filter(|(shell, n)| *n >= 2 && !self.sheets.contains(shell))
            .map(|(shell, _)| shell)
            .collect()
    }

    /// Distance of `p` from the surface, or from one shell of it.
    fn surface_distance(&self, p: V3, shell: Option<u32>) -> f64 {
        let best = std::cell::Cell::new(f64::INFINITY);
        self.walk(&mut |b| b.distance(p) < best.get(), &mut |t| {
            if shell.is_none_or(|s| s == t.shell) {
                best.set(best.get().min((nearest_in_triangle(p, &t.p) - p).len()));
            }
        });
        best.get()
    }

    /// How deep `p` is inside the solid; `None` outside.
    pub fn depth(&self, p: V3) -> Option<f64> {
        self.shells_around(p)
            .into_iter()
            .map(|s| self.surface_distance(p, Some(s)))
            .max_by(f64::total_cmp)
    }

    /// Distance of the segment `a`–`b` from the solid when it is less than `limit`, and where on the segment that is.
    /// Negative inside: the depth of the deepest point.
    fn segment_distance(&self, a: V3, b: V3, limit: f64) -> Option<(f64, V3)> {
        let near = Box3::of(&[a, b]).grown(limit.max(0.0));
        if !self.bounds()?.meets(&near) {
            return None;
        }
        let dir = b - a;
        let mut cuts = vec![0.0, 1.0];
        self.walk(&mut |n| n.cut(a, dir, 0.0, 1.0).is_some(), &mut |t| {
            cuts.extend(crossing(a, dir, &t.p).filter(|x| *x > 0.0 && *x < 1.0));
        });
        cuts.sort_by(f64::total_cmp);
        let deepest = cuts
            .windows(2)
            .flat_map(|w| [0.0, 0.25, 0.5, 0.75, 1.0].map(|k| a + dir * (w[0] + (w[1] - w[0]) * k)))
            .filter_map(|p| Some((-self.depth(p)?, p)))
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let best = std::cell::Cell::new(deepest.unwrap_or((limit, a)));
        if deepest.is_none() {
            self.walk(
                &mut |n| n.grown(best.get().0).cut(a, dir, 0.0, 1.0).is_some(),
                &mut |t| {
                    let d = segment_triangle([a, b], &t.p);
                    if d.0 < best.get().0 {
                        best.set(d);
                    }
                },
            );
        }
        Some(best.get()).filter(|(d, _)| *d < limit)
    }

    /// Points in the middle of the material under the largest triangles.
    fn core_points(&self) -> Vec<V3> {
        let area = |t: &Tri| (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).len();
        let mut large: Vec<&Tri> = self.tris.iter().filter(|t| area(t) > 1e-9).collect();
        if large.len() > CORE_POINTS {
            large.select_nth_unstable_by(CORE_POINTS, |a, b| area(b).total_cmp(&area(a)));
            large.truncate(CORE_POINTS);
        }
        let mut out = Vec::new();
        for t in large {
            let mid = (t.p[0] + t.p[1] + t.p[2]) * (1.0 / 3.0);
            let normal = (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).norm();
            for dir in [normal, -normal] {
                let mut far = f64::INFINITY;
                self.walk(
                    &mut |b| b.cut(mid, dir, 0.0, f64::INFINITY).is_some(),
                    &mut |o| {
                        if o.shell == t.shell {
                            if let Some(x) = crossing(mid, dir, &o.p).filter(|x| *x > 1e-6) {
                                far = far.min(x);
                            }
                        }
                    },
                );
                if far.is_finite() {
                    let p = mid + dir * (far / 2.0);
                    if self.depth(p).is_some_and(|d| d > TOLERANCE) {
                        out.push(p);
                    }
                }
            }
        }
        out
    }

    /// The points of `self` that may be inside `other`: corners, core points, and points on the edges next to
    /// where they pass through the surface of `other`. `to_other` maps into the frame of `other`.
    fn probes(&self, to_other: &Transform, other: &Solid) -> Vec<V3> {
        let Some(area) = other.bounds() else {
            return Vec::new();
        };
        let back = to_other.inverse();
        let mine = area.placed(&back);
        let mut out: Vec<V3> = self
            .corners
            .iter()
            .chain(&self.core)
            .filter(|p| mine.holds(**p))
            .map(|p| to_other.apply(*p))
            .filter(|p| area.holds(*p))
            .collect();
        self.walk(&mut |b| b.meets(&mine), &mut |t| {
            let p = t.p.map(|p| to_other.apply(p));
            if !Box3::of(&p).meets(&area) {
                return;
            }
            for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                let length = (b - a).len();
                // the neighbour has the same edge the other way round
                if length < 1e-9 || a.arr() > b.arr() {
                    continue;
                }
                let dir = (b - a) * (1.0 / length);
                let mut cuts = vec![0.0, length];
                other.walk(&mut |b| b.cut(a, dir, 0.0, length).is_some(), &mut |o| {
                    cuts.extend(crossing(a, dir, &o.p).filter(|x| *x > 0.0 && *x < length));
                });
                if cuts.len() == 2 {
                    continue;
                }
                cuts.sort_by(f64::total_cmp);
                for w in cuts.windows(2).filter(|w| w[1] - w[0] > TOLERANCE) {
                    out.extend([0.25, 0.5, 0.75].map(|k| a + dir * (w[0] + (w[1] - w[0]) * k)));
                }
            }
        });
        out
    }
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Appends the tree over `tris`, whose first one is triangle `first` of the solid.
fn build(tris: &mut [Tri], first: usize, nodes: &mut Vec<Node>) {
    let bounds = tris.iter().fold(Box3::EMPTY, |b, t| b.join(Box3::of(&t.p)));
    let me = nodes.len();
    nodes.push(Node {
        bounds,
        at: first,
        count: tris.len(),
    });
    if tris.len() <= LEAF {
        return;
    }
    let size = (bounds.max - bounds.min).arr();
    let axis = (0..3)
        .max_by(|a, b| size[*a].total_cmp(&size[*b]))
        .unwrap_or(0);
    let key = |t: &Tri| t.p.iter().map(|p| p.arr()[axis]).sum::<f64>();
    let half = tris.len() / 2;
    tris.select_nth_unstable_by(half, |a, b| key(a).total_cmp(&key(b)));
    let (left, right) = tris.split_at_mut(half);
    build(left, first, nodes);
    let second = nodes.len();
    build(right, first + half, nodes);
    nodes[me].at = second;
    nodes[me].count = 0;
}

/// Where the line `from + t · dir` passes through the triangle.
fn crossing(from: V3, dir: V3, p: &[V3; 3]) -> Option<f64> {
    let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-14 {
        return None;
    }
    let s = from - p[0];
    let u = s.dot(h) / det;
    let q = s.cross(e1);
    let v = dir.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| e2.dot(q) / det)
}

/// The point of the triangle nearest to `p`.
fn nearest_in_triangle(p: V3, t: &[V3; 3]) -> V3 {
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let nn = n.dot(n);
    if nn > 1e-24 {
        let on = p - n * ((p - t[0]).dot(n) / nn);
        let inside = |a: V3, b: V3| (b - a).cross(on - a).dot(n) >= 0.0;
        if inside(t[0], t[1]) && inside(t[1], t[2]) && inside(t[2], t[0]) {
            return on;
        }
    }
    [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
        .map(|(a, b)| a + (b - a) * along(p, a, b))
        .into_iter()
        .min_by(|a, b| (*a - p).len().total_cmp(&(*b - p).len()))
        .unwrap_or(t[0])
}

/// The place (0..=1) on `a`–`b` nearest to `p`.
fn along(p: V3, a: V3, b: V3) -> f64 {
    let d = b - a;
    let l = d.dot(d);
    if l < 1e-24 {
        0.0
    } else {
        ((p - a).dot(d) / l).clamp(0.0, 1.0)
    }
}

/// Distance of a line segment from a triangle, and where on the segment that is.
fn segment_triangle(s: [V3; 2], t: &[V3; 3]) -> (f64, V3) {
    let dir = s[1] - s[0];
    if let Some(x) = crossing(s[0], dir, t).filter(|x| (0.0..=1.0).contains(x)) {
        return (0.0, s[0] + dir * x);
    }
    let ends = s.map(|p| ((nearest_in_triangle(p, t) - p).len(), p));
    [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]
        .map(|e| {
            let (p, q) = nearest_of_segments(s, e);
            ((p - q).len(), p)
        })
        .into_iter()
        .chain(ends)
        .fold((f64::INFINITY, s[0]), |a, b| if b.0 < a.0 { b } else { a })
}

/// The nearest points of the line segments `a` and `b`.
fn nearest_of_segments(a: [V3; 2], b: [V3; 2]) -> (V3, V3) {
    let (d1, d2, r) = (a[1] - a[0], b[1] - b[0], a[0] - b[0]);
    let (aa, bb, ab) = (d1.dot(d1), d2.dot(d2), d1.dot(d2));
    let det = aa * bb - ab * ab;
    let mut best = (a[0], b[0]);
    let mut keep = |p: V3, q: V3| {
        if (p - q).len() < (best.0 - best.1).len() {
            best = (p, q);
        }
    };
    if det > 1e-12 * aa * bb && det > 0.0 {
        let s = (ab * d2.dot(r) - bb * d1.dot(r)) / det;
        let t = (aa * d2.dot(r) - ab * d1.dot(r)) / det;
        if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
            keep(a[0] + d1 * s, b[0] + d2 * t);
        }
    }
    for p in a {
        keep(p, b[0] + d2 * along(p, b[0], b[1]));
    }
    for q in b {
        keep(a[0] + d1 * along(q, a[0], a[1]), q);
    }
    best
}

/// Where the placed solids `a` and `b` run into each other deeper than [`TOLERANCE`].
pub fn overlap(a: (&Solid, &Transform), b: (&Solid, &Transform)) -> Option<Overlap> {
    let (ba, bb) = (a.0.bounds()?, b.0.bounds()?);
    if !ba.placed(a.1).meets(&bb.placed(b.1)) {
        return None;
    }
    let mut best: Option<Overlap> = None;
    for (from, to) in [(a, b), (b, a)] {
        let into = to.1.inverse().then_after(from.1);
        for p in from.0.probes(&into, to.0) {
            let limit = best.map_or(TOLERANCE, |o| o.depth);
            if let Some(depth) = to.0.depth(p).filter(|d| *d > limit) {
                best = Some(Overlap {
                    at: to.1.apply(p),
                    depth,
                });
            }
        }
    }
    best
}

/// A solid of an assembly at its place.
#[derive(Clone, Copy)]
pub struct Placed<'a> {
    pub solid: &'a Solid,
    pub at: &'a Transform,
}

/// The obstacle nearest to a cable piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    /// Free distance between the cable and the obstacle; negative when they run into each other.
    pub distance: f64,
    /// Index of the obstacle.
    pub obstacle: usize,
    /// Where on the middle line of the cable.
    pub at: V3,
}

/// What is nearest to a round cable piece (`from`–`to`, `radius`) of `obstacles`; `None` when nothing is nearer than
/// `within`.
pub fn clearance(
    from: V3,
    to: V3,
    radius: f64,
    obstacles: &[Placed],
    within: f64,
) -> Option<Nearest> {
    let mut best: Option<Nearest> = None;
    for (obstacle, o) in obstacles.iter().enumerate() {
        let limit = best.map_or(within, |b| b.distance) + radius;
        let back = o.at.inverse();
        if let Some((d, p)) = o
            .solid
            .segment_distance(back.apply(from), back.apply(to), limit)
        {
            best = Some(Nearest {
                distance: d - radius,
                obstacle,
                at: o.at.apply(p),
            });
        }
    }
    best
}

/// A cable or a wire: round pieces between neighbouring points.
#[derive(Clone, Debug, PartialEq)]
pub struct Tube {
    pub points: Vec<V3>,
    pub radius: f64,
}

/// Where the tube runs into the solid deeper than [`TOLERANCE`]. Pieces inside one of the boxes `except` do not
/// count: there the tube ends in its connector.
pub fn tube_overlap(tube: &Tube, solid: Placed, except: &[Box3]) -> Option<Overlap> {
    let mut best: Option<Overlap> = None;
    for [a, b] in pieces(tube, except) {
        let limit = best.map_or(TOLERANCE, |o| o.depth);
        if let Some(n) = clearance(a, b, tube.radius, &[solid], -limit) {
            best = Some(Overlap {
                at: n.at,
                depth: -n.distance,
            });
        }
    }
    best
}

/// Where two tubes run into each other deeper than [`TOLERANCE`], outside the boxes `except`.
pub fn tubes_overlap(a: &Tube, b: &Tube, except: &[Box3]) -> Option<Overlap> {
    let others = pieces(b, except);
    let mut best: Option<Overlap> = None;
    for p in pieces(a, except) {
        for q in &others {
            let (x, y) = nearest_of_segments(p, *q);
            let depth = a.radius + b.radius - (x - y).len();
            if depth > best.map_or(TOLERANCE, |o| o.depth) {
                best = Some(Overlap {
                    at: (x + y) * 0.5,
                    depth,
                });
            }
        }
    }
    best
}

/// The pieces of the tube outside the boxes.
fn pieces(tube: &Tube, except: &[Box3]) -> Vec<[V3; 2]> {
    let mut out: Vec<[V3; 2]> = tube.points.windows(2).map(|w| [w[0], w[1]]).collect();
    for b in except {
        out = out
            .into_iter()
            .flat_map(|[p, q]| match b.cut(p, q - p, 0.0, 1.0) {
                None => vec![[p, q]],
                Some((s, t)) => {
                    let at = |k: f64| p + (q - p) * k;
                    let mut rest = Vec::new();
                    if s > 0.0 {
                        rest.push([p, at(s)]);
                    }
                    if t < 1.0 {
                        rest.push([at(t), q]);
                    }
                    rest
                }
            })
            .collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuboid(min: [f64; 3], max: [f64; 3]) -> Vec<[V3; 3]> {
        let c = |i: usize| {
            let k = |b: usize| if i >> b & 1 == 0 { min[b] } else { max[b] };
            v3(k(0), k(1), k(2))
        };
        [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ]
        .iter()
        .flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]])
        .map(|t| t.map(c))
        .collect()
    }

    fn block(min: [f64; 3], max: [f64; 3]) -> Solid {
        Solid::new(cuboid(min, max))
    }

    fn shift(x: f64, y: f64, z: f64) -> Transform {
        Transform::translation(v3(x, y, z))
    }

    const HERE: Transform = Transform::IDENTITY;

    #[test]
    fn touching_is_free_and_deeper_is_not() {
        let a = block([0.0; 3], [10.0, 10.0, 2.0]);
        let b = block([0.0; 3], [4.0, 4.0, 4.0]);
        let at = |z: f64| overlap((&a, &HERE), (&b, &shift(3.0, 3.0, z)));
        assert_eq!(at(2.5), None);
        assert_eq!(at(2.0), None);
        assert_eq!(at(1.95), None);
        let hit = at(1.5).unwrap();
        assert!((hit.depth - 0.5).abs() < 1e-6, "{hit:?}");
        assert!((1.5..=2.0).contains(&hit.at.z), "{hit:?}");
    }

    /// A label drawn as one face beside a taller body of the same model.
    #[test]
    fn nothing_is_inside_a_single_face() {
        let mut model = cuboid([20.0, 0.0, 0.0], [30.0, 10.0, 8.0]);
        model.extend([
            [v3(0.0, 0.0, 1.0), v3(10.0, 0.0, 1.0), v3(10.0, 10.0, 1.0)],
            [v3(0.0, 0.0, 1.0), v3(10.0, 10.0, 1.0), v3(0.0, 10.0, 1.0)],
        ]);
        let model = Solid::new(model);
        let b = block([0.0; 3], [4.0, 4.0, 4.0]);
        for z in [-3.5, 1.5, 2.5] {
            let at = shift(3.0, 3.0, z);
            assert_eq!(overlap((&model, &HERE), (&b, &at)), None, "{z}");
        }
        assert!(overlap((&model, &HERE), (&b, &shift(18.0, 3.0, 2.0))).is_some());
        // the face passes through the block
        assert!(overlap((&model, &HERE), (&b, &shift(8.0, 8.0, -1.0))).is_some());
    }

    /// A gap of 0.02 mm along an edge does not turn a body into a sheet.
    #[test]
    fn a_body_with_a_narrow_gap_is_a_body() {
        let mut t = cuboid([0.0; 3], [10.0, 10.0, 2.0]);
        for p in &mut t[2..4] {
            for c in p.iter_mut().filter(|c| c.x == 10.0) {
                c.x = 9.98;
            }
        }
        let a = Solid::new(t);
        let b = block([0.0; 3], [4.0, 4.0, 4.0]);
        let hit = overlap((&a, &HERE), (&b, &shift(3.0, 3.0, 1.0))).unwrap();
        assert!((hit.depth - 1.0).abs() < 1e-6, "{hit:?}");
    }

    /// Models without a bottom face, or with a wall that was not converted.
    #[test]
    fn a_body_without_one_wall_is_a_body() {
        let pin = block([4.3, 4.6, 0.0], [5.3, 5.6, 20.0]);
        for height in [2.0, 10.0] {
            for wall in 0..6 {
                let mut t = cuboid([0.0; 3], [10.0, 10.0, height]);
                t.drain(2 * wall..2 * wall + 2);
                let body = Solid::new(t);
                let at = |z: f64| overlap((&body, &HERE), (&pin, &shift(0.0, 0.0, z)));
                assert!(at(height - 1.0).is_some(), "{height} {wall}");
                assert_eq!(at(height + 0.5), None, "{height} {wall}");
            }
        }
    }

    /// No corner of either plate is inside the other one.
    #[test]
    fn crossed_plates_collide() {
        let a = block([-20.0, -5.0, 0.0], [20.0, 5.0, 1.6]);
        let up = Transform::rot_x(90.0);
        assert!(overlap((&a, &HERE), (&a, &up)).is_some());
        let turned = shift(0.0, 0.0, 0.3).then_after(&Transform::rot_z(90.0));
        assert!(overlap((&a, &HERE), (&a, &turned)).is_some());
        let above = shift(0.0, 0.0, 1.6).then_after(&Transform::rot_z(90.0));
        assert_eq!(overlap((&a, &HERE), (&a, &above)), None);
    }

    #[test]
    fn the_same_solid_twice_at_one_place_and_one_inside_the_other() {
        let a = block([0.0; 3], [30.0, 20.0, 1.6]);
        let hit = overlap((&a, &HERE), (&a, &HERE)).unwrap();
        assert!((hit.depth - 0.8).abs() < 1e-6, "{hit:?}");
        let small = block([10.0, 10.0, 0.4], [11.0, 11.0, 1.2]);
        assert!(overlap((&a, &HERE), (&small, &HERE)).is_some());
        assert!(overlap((&small, &HERE), (&a, &HERE)).is_some());
    }

    /// A pin in the hole of a plate is free, beside the hole it is not.
    #[test]
    fn a_pin_goes_through_a_hole() {
        let ring = |r: f64, turn: f64| {
            (0..24)
                .map(|i| {
                    let a = turn * f64::from(i) * std::f64::consts::TAU / 24.0;
                    [r * a.cos(), r * a.sin()]
                })
                .collect::<Vec<_>>()
        };
        let mut plate = Vec::new();
        let (outer, inner) = (ring(10.0, 1.0), ring(1.0, 1.0));
        let p = |q: [f64; 2], z: f64| v3(q[0], q[1], z);
        for i in 0..24 {
            let k = (i + 1) % 24;
            for z in [0.0, 1.6] {
                plate.push([p(outer[i], z), p(outer[k], z), p(inner[k], z)]);
                plate.push([p(outer[i], z), p(inner[k], z), p(inner[i], z)]);
            }
            for r in [&outer, &inner] {
                plate.push([p(r[i], 0.0), p(r[k], 0.0), p(r[k], 1.6)]);
                plate.push([p(r[i], 0.0), p(r[k], 1.6), p(r[i], 1.6)]);
            }
        }
        let plate = Solid::new(plate);
        let pin = block([-0.4, -0.4, -5.0], [0.4, 0.4, 5.0]);
        assert_eq!(overlap((&plate, &HERE), (&pin, &HERE)), None);
        assert!(overlap((&plate, &HERE), (&pin, &shift(3.0, 0.0, 0.0))).is_some());
        assert!(overlap((&plate, &HERE), (&pin, &shift(1.0, 0.0, 0.0))).is_some());
    }

    /// A lead that ends inside its case: the two shells of a model do not cancel each other out.
    #[test]
    fn shells_of_one_model_that_overlap() {
        let mut part = cuboid([0.0; 3], [10.0, 10.0, 4.0]);
        part.extend(cuboid([4.0, 4.0, -3.0], [6.0, 6.0, 2.0]));
        let part = Solid::new(part);
        assert!(part.depth(v3(5.0, 5.0, 1.0)).is_some());
        assert!(part.depth(v3(5.0, 5.0, -1.0)).is_some());
        assert!(part.depth(v3(1.0, 1.0, -1.0)).is_none());
    }

    /// Against a calculation that shares nothing with the search: two spheres overlap by r1 + r2 − distance.
    #[test]
    fn spheres_against_the_formula() {
        let sphere = |r: f64| {
            let n = 40;
            let at = |i: usize, k: usize| {
                let (a, b) = (
                    std::f64::consts::PI * i as f64 / n as f64,
                    std::f64::consts::TAU * (k % n) as f64 / n as f64,
                );
                v3(a.sin() * b.cos(), a.sin() * b.sin(), a.cos()) * r
            };
            Solid::new((0..n).flat_map(|i| {
                (0..n).flat_map(move |k| {
                    [
                        [at(i, k), at(i + 1, k), at(i + 1, k + 1)],
                        [at(i, k), at(i + 1, k + 1), at(i, k + 1)],
                    ]
                })
            }))
        };
        let (a, b) = (sphere(5.0), sphere(3.0));
        for i in 0..60 {
            let d = 6.5 + 0.05 * f64::from(i);
            let dir = v3(1.0, 0.37 * f64::from(i % 7) - 1.0, 0.2 * f64::from(i % 5)).norm();
            let t = Transform::translation(dir * d);
            let real = 8.0 - d;
            let hit = overlap((&a, &HERE), (&b, &t));
            if real > TOLERANCE + 0.06 {
                let hit = hit.unwrap_or_else(|| panic!("{real} mm deep and not found"));
                assert!((hit.depth - real).abs() < 0.06, "{real} {hit:?}");
            } else if real < TOLERANCE {
                assert_eq!(hit, None, "{real}");
            }
        }
    }

    #[test]
    fn broken_triangles_and_empty_solids() {
        let bad = v3(f64::NAN, 0.0, 0.0);
        let far = v3(f64::INFINITY, 0.0, 0.0);
        let s = Solid::new([[bad; 3], [far, V3::X, V3::Y]]);
        assert!(s.is_empty());
        let a = block([0.0; 3], [1.0; 3]);
        assert_eq!(overlap((&s, &HERE), (&a, &HERE)), None);
        let flat = Solid::new([[V3::X; 3], [V3::X, V3::Y, V3::X]]);
        assert_eq!(overlap((&flat, &HERE), (&a, &HERE)), None);
    }

    #[test]
    fn the_free_distance_of_a_cable() {
        let a = block([0.0; 3], [10.0, 10.0, 2.0]);
        let at = shift(100.0, 0.0, 0.0);
        let far = block([0.0, 0.0, 50.0], [10.0, 10.0, 52.0]);
        let all = [
            Placed {
                solid: &far,
                at: &at,
            },
            Placed { solid: &a, at: &at },
        ];
        let line = |z: f64| clearance(v3(90.0, 5.0, z), v3(120.0, 5.0, z), 1.0, &all, 10.0);
        let n = line(6.0).unwrap();
        assert_eq!(n.obstacle, 1);
        assert!((n.distance - 3.0).abs() < 1e-9, "{n:?}");
        assert!((line(2.5).unwrap().distance + 0.5).abs() < 1e-9);
        // through the middle: 1 mm to both faces, and the radius
        assert!((line(1.0).unwrap().distance + 2.0).abs() < 1e-9);
        assert_eq!(line(20.0), None);
    }

    #[test]
    fn cables_against_solids_and_each_other() {
        let tube = |points: &[[f64; 3]]| Tube {
            points: points.iter().map(|p| v3(p[0], p[1], p[2])).collect(),
            radius: 1.0,
        };
        let a = tube(&[[0.0, 0.0, 0.0], [20.0, 0.0, 0.0], [20.0, 20.0, 0.0]]);
        let across = |z: f64| tube(&[[10.0, -10.0, z], [10.0, 10.0, z]]);
        assert_eq!(tubes_overlap(&a, &across(2.0), &[]), None);
        let hit = tubes_overlap(&a, &across(1.0), &[]).unwrap();
        assert!((hit.depth - 1.0).abs() < 1e-9, "{hit:?}");
        assert!((hit.at - v3(10.0, 0.0, 0.5)).len() < 1e-9, "{hit:?}");
        let around = Box3 {
            min: v3(5.0, -5.0, -5.0),
            max: v3(15.0, 5.0, 5.0),
        };
        assert_eq!(tubes_overlap(&a, &across(1.0), &[around]), None);

        let wall = block([15.0, -5.0, -5.0], [16.0, 5.0, 5.0]);
        let wall = Placed {
            solid: &wall,
            at: &HERE,
        };
        assert!(tube_overlap(&a, wall, &[]).is_some());
        assert_eq!(tube_overlap(&a, wall, &[around.grown(3.0)]), None);
        assert_eq!(tube_overlap(&across(0.0), wall, &[]), None);
    }
}
