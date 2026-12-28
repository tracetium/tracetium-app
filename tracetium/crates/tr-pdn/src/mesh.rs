//! Triangle meshes of the copper of one net on one layer (constrained Delaunay refinement, `spade`).

use spade::{
    AngleLimit, ConstrainedDelaunayTriangulation, Point2, RefinementParameters, Triangulation,
};

use crate::{PdnError, Point, Poly};

/// A triangle mesh of copper: nodes and counter-clockwise triangles that lie inside the copper.
#[derive(Debug, Clone)]
pub(crate) struct Mesh {
    pub nodes: Vec<Point>,
    pub triangles: Vec<[usize; 3]>,
    /// node is a vertex of at least one copper triangle
    pub used: Vec<bool>,
}

/// Largest number of vertices the refinement may add to one layer mesh (memory guard).
const MAX_ADDED_VERTICES: usize = 4_000_000;

/// The ring with every edge longer than `max_edge` split into equal pieces no longer than `max_edge`.
fn densify(ring: &[Point], max_edge: f64) -> Vec<Point> {
    let mut out = Vec::with_capacity(ring.len());
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        out.push(a);
        let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
        let pieces = (len / max_edge).ceil();
        if pieces > 1.0 && pieces < 1e7 {
            let k = pieces as usize;
            for j in 1..k {
                let t = j as f64 / pieces;
                out.push(Point::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y)));
            }
        }
    }
    out
}

/// Meshes the polygons of one layer. `extra` are points (barrel centres) that must become mesh nodes when they lie
/// inside the copper; `lines` are closed rings (pad outlines) whose edges the mesh follows where they cross copper.
pub(crate) fn mesh_layer(
    polys: &[Poly],
    extra: &[Point],
    lines: &[&[Point]],
    max_edge: f64,
    min_edge: f64,
) -> Result<Mesh, PdnError> {
    let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
    let insert = |cdt: &mut ConstrainedDelaunayTriangulation<Point2<f64>>, p: Point| {
        cdt.insert(Point2::new(p.x, p.y))
            .map_err(|e| PdnError::InvalidInput {
                field: "copper geometry".into(),
                reason: format!("point ({}, {}) cannot be meshed: {e:?}", p.x, p.y),
            })
    };
    for poly in polys {
        for ring in std::iter::once(&poly.outer).chain(poly.holes.iter()) {
            let handles: Vec<_> = densify(ring, max_edge)
                .into_iter()
                .map(|p| insert(&mut cdt, p))
                .collect::<Result<_, _>>()?;
            for i in 0..handles.len() {
                let (a, b) = (handles[i], handles[(i + 1) % handles.len()]);
                if a != b && cdt.try_add_constraint(a, b).is_empty() && !cdt.exists_constraint(a, b)
                {
                    return Err(PdnError::InvalidInput {
                        field: "copper geometry".into(),
                        reason: "polygon edges cross each other (self-intersecting or overlapping copper)".into(),
                    });
                }
            }
        }
    }
    for ring in lines {
        let handles: Vec<_> = densify(ring, max_edge)
            .into_iter()
            .map(|p| insert(&mut cdt, p))
            .collect::<Result<_, _>>()?;
        for i in 0..handles.len() {
            let (a, b) = (handles[i], handles[(i + 1) % handles.len()]);
            if a != b {
                // a pad edge that would cross a copper edge is left out; the pad then follows the mesh there
                let _ = cdt.try_add_constraint(a, b);
            }
        }
    }
    for p in extra {
        if polys.iter().any(|poly| strictly_inside(poly, *p)) {
            insert(&mut cdt, *p)?;
        }
    }
    let max_area = (3f64.sqrt() / 4.0) * max_edge * max_edge;
    let min_area = (3f64.sqrt() / 4.0) * min_edge * min_edge * 0.5;
    let params = RefinementParameters::<f64>::new()
        .with_max_allowed_area(max_area)
        .with_min_required_area(min_area)
        .with_angle_limit(AngleLimit::from_deg(25.0))
        .with_max_additional_vertices(MAX_ADDED_VERTICES)
        // Constraint edges are split beforehand (`densify`) and never by the refinement: splitting them to clear
        // encroachment cascades without end at the tiny edges and sharp angles of real copper outlines (a pad
        // merged into a track leaves sub-micrometre edges), which exhausted memory.
        .keep_constraint_edges();
    let result = cdt.refine(params);
    if !result.refinement_complete {
        return Err(PdnError::InvalidInput {
            field: "mesh.max_edge_m".into(),
            reason: format!(
                "the mesh would need more than {MAX_ADDED_VERTICES} extra nodes on one layer"
            ),
        });
    }
    let nodes: Vec<Point> = cdt
        .vertices()
        .map(|v| Point::new(v.position().x, v.position().y))
        .collect();
    let boxed = Boxed::new(polys);
    let mut triangles = Vec::new();
    for face in cdt.inner_faces() {
        let [a, b, c] = face.vertices().map(|v| v.fix().index());
        let centroid = Point::new(
            (nodes[a].x + nodes[b].x + nodes[c].x) / 3.0,
            (nodes[a].y + nodes[b].y + nodes[c].y) / 3.0,
        );
        if boxed.inside(centroid) && !flat([a, b, c], &nodes) {
            triangles.push(ccw([a, b, c], &nodes));
        }
    }
    let mut used = vec![false; nodes.len()];
    for t in &triangles {
        for &k in t {
            used[k] = true;
        }
    }
    Ok(Mesh {
        nodes,
        triangles,
        used,
    })
}

/// A triangle whose area is negligible against its longest edge (collinear points left by overlapping input edges).
/// Its conductance terms are huge and cancel only in exact arithmetic, so it is left out; it covers no copper.
fn flat(t: [usize; 3], nodes: &[Point]) -> bool {
    let [a, b, c] = t.map(|k| nodes[k]);
    let cross = ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs();
    let l2 = [(a, b), (b, c), (c, a)]
        .iter()
        .map(|(p, q)| (p.x - q.x).powi(2) + (p.y - q.y).powi(2))
        .fold(0.0, f64::max);
    cross <= 1e-8 * l2
}

fn ccw(t: [usize; 3], nodes: &[Point]) -> [usize; 3] {
    let [a, b, c] = t;
    let cross = (nodes[b].x - nodes[a].x) * (nodes[c].y - nodes[a].y)
        - (nodes[b].y - nodes[a].y) * (nodes[c].x - nodes[a].x);
    if cross < 0.0 {
        [a, c, b]
    } else {
        [a, b, c]
    }
}

/// Even-odd point in ring test.
fn in_ring(ring: &[Point], p: Point) -> bool {
    let mut inside = false;
    let n = ring.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Axis-aligned bounding box `[x0, y0, x1, y1]` of a ring.
pub(crate) fn ring_box(ring: &[Point]) -> [f64; 4] {
    ring.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)],
    )
}

/// `p` lies in the box.
pub(crate) fn in_box(b: &[f64; 4], p: Point) -> bool {
    p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3]
}

/// Polygons with the bounding box of every ring, for many point-in-copper tests (a ring is only walked when the
/// point is in its box: a plane with hundreds of drilled holes stays cheap).
struct Boxed<'a> {
    polys: Vec<BoxedPoly<'a>>,
}

/// A polygon with the box of its outer ring and of each hole.
type BoxedPoly<'a> = (&'a Poly, [f64; 4], Vec<[f64; 4]>);

impl<'a> Boxed<'a> {
    fn new(polys: &'a [Poly]) -> Self {
        Self {
            polys: polys
                .iter()
                .map(|q| {
                    (
                        q,
                        ring_box(&q.outer),
                        q.holes.iter().map(|h| ring_box(h)).collect(),
                    )
                })
                .collect(),
        }
    }

    /// Same as `polys.iter().any(|q| inside(q, p))`.
    fn inside(&self, p: Point) -> bool {
        self.polys.iter().any(|(q, ob, hb)| {
            in_box(ob, p)
                && in_ring(&q.outer, p)
                && !q
                    .holes
                    .iter()
                    .zip(hb)
                    .any(|(h, b)| in_box(b, p) && in_ring(h, p))
        })
    }
}

/// Point inside the polygon (outer ring, not in a hole); boundary points may go either way.
pub(crate) fn inside(poly: &Poly, p: Point) -> bool {
    in_ring(&poly.outer, p) && !poly.holes.iter().any(|h| in_ring(h, p))
}

/// Distance from `p` to the segment `a`–`b`.
fn seg_dist(a: Point, b: Point, p: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (a.x + t * dx - p.x, a.y + t * dy - p.y);
    (qx * qx + qy * qy).sqrt()
}

fn rings(poly: &Poly) -> impl Iterator<Item = &Vec<Point>> {
    std::iter::once(&poly.outer).chain(poly.holes.iter())
}

/// Distance from `p` to the nearest edge of the polygon.
pub(crate) fn boundary_dist(poly: &Poly, p: Point) -> f64 {
    let mut d = f64::INFINITY;
    for ring in rings(poly) {
        for i in 0..ring.len() {
            d = d.min(seg_dist(ring[i], ring[(i + 1) % ring.len()], p));
        }
    }
    d
}

/// The smallest polygon hole of `polys` that contains `p` (the drilled hole of a barrel at `p`), if any.
pub(crate) fn hole_around<'a>(polys: &[&'a Poly], p: Point) -> Option<&'a [Point]> {
    polys
        .iter()
        .flat_map(|q| q.holes.iter())
        .filter(|h| h.len() >= 3 && in_ring(h, p))
        .min_by(|a, b| ring_extent(a).total_cmp(&ring_extent(b)))
        .map(Vec::as_slice)
}

/// Length of the closed ring.
pub(crate) fn ring_perimeter(ring: &[Point]) -> f64 {
    (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt()
        })
        .sum()
}

/// Distance from `p` to the closed ring.
pub(crate) fn ring_dist(ring: &[Point], p: Point) -> f64 {
    (0..ring.len())
        .map(|i| seg_dist(ring[i], ring[(i + 1) % ring.len()], p))
        .fold(f64::INFINITY, f64::min)
}

/// Diagonal of the bounding box of a ring.
pub(crate) fn ring_extent(ring: &[Point]) -> f64 {
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in ring {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt()
}

/// Characteristic size of a polygon (diagonal of its bounding box).
pub(crate) fn size(poly: &Poly) -> f64 {
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in &poly.outer {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt()
}

/// Inside the polygon or on its boundary (within a relative tolerance).
pub(crate) fn inside_or_on(poly: &Poly, p: Point) -> bool {
    inside(poly, p) || boundary_dist(poly, p) <= 1e-9 * size(poly).max(1e-6)
}

/// Inside the polygon and not on its boundary.
fn strictly_inside(poly: &Poly, p: Point) -> bool {
    inside(poly, p) && boundary_dist(poly, p) > 1e-9 * size(poly).max(1e-6)
}

/// Area-weighted centroid of the outer ring (falls back to the vertex mean for degenerate rings).
pub(crate) fn centroid(poly: &Poly) -> Point {
    let ring = &poly.outer;
    let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
    for i in 0..ring.len() {
        let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
        let c = p.x * q.y - q.x * p.y;
        a += c;
        cx += (p.x + q.x) * c;
        cy += (p.y + q.y) * c;
    }
    if a.abs() > 0.0 {
        Point::new(cx / (3.0 * a), cy / (3.0 * a))
    } else {
        let n = ring.len().max(1) as f64;
        Point::new(
            ring.iter().map(|p| p.x).sum::<f64>() / n,
            ring.iter().map(|p| p.y).sum::<f64>() / n,
        )
    }
}
