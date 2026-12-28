//! STEP → triangle mesh via the `truck` crates (Apache-2.0), with a coverage
//! report by entity type and per-body success accounting.

use crate::assembly::length_unit_mm;
use crate::p21::{self, StepFile};
use crate::scene::{bodies, Body};
use std::collections::{BTreeMap, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use truck_meshalgo::prelude::*;
use truck_stepio::r#in::Table;

/// Indexed triangle mesh in millimetres (glTF-ready: f32, u32 indices).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Per-vertex linear RGB colour (same length as `positions`).
    pub colors: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
    /// Signed enclosed volume (divergence theorem); meaningful for closed meshes.
    pub fn volume(&self) -> f64 {
        self.indices
            .chunks(3)
            .map(|t| {
                let p = |i: u32| self.positions[i as usize].map(|x| x as f64);
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0
            })
            .sum()
    }
    /// Edges used by exactly one triangle after welding identical positions
    /// (0 for a watertight mesh).
    pub fn open_edges(&self) -> usize {
        let mut id: HashMap<[u32; 3], u32> = HashMap::new();
        let w: Vec<u32> = self
            .positions
            .iter()
            .map(|p| {
                let n = id.len() as u32;
                *id.entry(p.map(f32::to_bits)).or_insert(n)
            })
            .collect();
        let mut e: HashMap<(u32, u32), i32> = HashMap::new();
        for t in self.indices.chunks(3) {
            for k in 0..3 {
                let (a, b) = (w[t[k] as usize], w[t[(k + 1) % 3] as usize]);
                if a != b {
                    *e.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
        }
        e.values().filter(|&&c| c == 1).count()
    }
    pub fn bbox(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut it = self.positions.iter();
        let first = *it.next()?;
        Some(it.fold((first, first), |(mut lo, mut hi), p| {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
            (lo, hi)
        }))
    }
    pub fn append(&mut self, o: &Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&o.positions);
        self.normals.extend_from_slice(&o.normals);
        self.colors.extend_from_slice(&o.colors);
        self.indices.extend(o.indices.iter().map(|i| i + base));
    }
    /// Remove triangles with a non-finite vertex position (overflowing or
    /// NaN geometry of a damaged model) and the vertices only they used;
    /// non-finite normals become +Z. Returns the number of triangles removed.
    pub fn drop_non_finite(&mut self) -> usize {
        for n in self.normals.iter_mut() {
            if n.iter().any(|v| !v.is_finite()) {
                *n = [0.0, 0.0, 1.0];
            }
        }
        fn bad(p: &[f32; 3]) -> bool {
            p.iter().any(|v| !v.is_finite())
        }
        if !self.positions.iter().any(bad) {
            return 0;
        }
        let before = self.triangles();
        let mut keep: Vec<u32> = Vec::with_capacity(self.indices.len());
        for t in self.indices.chunks(3) {
            if t.len() == 3
                && t.iter().all(|&i| {
                    (i as usize) < self.positions.len() && !bad(&self.positions[i as usize])
                })
            {
                keep.extend_from_slice(t);
            }
        }
        let mut remap = vec![u32::MAX; self.positions.len()];
        let mut out = Mesh::default();
        for i in keep.iter_mut() {
            let k = *i as usize;
            if remap[k] == u32::MAX {
                remap[k] = out.positions.len() as u32;
                out.positions.push(self.positions[k]);
                if k < self.normals.len() {
                    out.normals.push(self.normals[k]);
                }
                if k < self.colors.len() {
                    out.colors.push(self.colors[k]);
                }
            }
            *i = remap[k];
        }
        out.indices = keep;
        *self = out;
        before - self.triangles()
    }
    /// A copy moved by the rigid transform `t` (positions and normals).
    pub fn transformed(&self, t: &crate::geom::Transform) -> Mesh {
        let v = |p: &[f32; 3]| crate::geom::v3(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
        let f = |q: crate::geom::V3| [q.x as f32, q.y as f32, q.z as f32];
        Mesh {
            positions: self.positions.iter().map(|p| f(t.apply(v(p)))).collect(),
            normals: self.normals.iter().map(|n| f(t.apply_vec(v(n)))).collect(),
            colors: self.colors.clone(),
            indices: self.indices.clone(),
        }
    }
    /// Set every vertex colour.
    pub fn paint(&mut self, c: [f32; 3]) {
        self.colors = vec![c; self.positions.len()];
    }
}

/// Colour of bounding-box placeholders for bodies that failed to mesh.
pub const FALLBACK_COLOR: [f32; 3] = [1.0, 0.0, 1.0];

/// Axis-aligned box (in the body frame, then transformed) around every
/// CARTESIAN_POINT reachable from the body's shell.
pub fn bbox_mesh(f: &StepFile, b: &Body, unit: f64) -> Option<Mesh> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut stack = vec![b.shell];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(r) = f.get(id) else { continue };
        if let Some(p) = r.part("CARTESIAN_POINT") {
            if let Some(c) = p.params.get(1).and_then(|l| l.as_list()) {
                for k in 0..3 {
                    let v = c.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) * unit;
                    lo[k] = lo[k].min(v);
                    hi[k] = hi[k].max(v);
                }
            }
            continue;
        }
        r.for_each_ref(&mut |x| stack.push(x));
    }
    if lo[0] > hi[0] {
        return None;
    }
    let mut m = Mesh::default();
    let corner = |i: usize| {
        crate::geom::v3(
            if i & 1 == 0 { lo[0] } else { hi[0] },
            if i & 2 == 0 { lo[1] } else { hi[1] },
            if i & 4 == 0 { lo[2] } else { hi[2] },
        )
    };
    // 6 quads, outward winding, flat normals
    let quads: [([usize; 4], [f64; 3]); 6] = [
        ([0, 2, 3, 1], [0.0, 0.0, -1.0]),
        ([4, 5, 7, 6], [0.0, 0.0, 1.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([2, 6, 7, 3], [0.0, 1.0, 0.0]),
        ([0, 4, 6, 2], [-1.0, 0.0, 0.0]),
        ([1, 3, 7, 5], [1.0, 0.0, 0.0]),
    ];
    for (q, n) in quads {
        let base = m.positions.len() as u32;
        let nn = b.transform.apply_vec(crate::geom::v3(n[0], n[1], n[2]));
        for i in q {
            let p = b.transform.apply(corner(i));
            m.positions.push([p.x as f32, p.y as f32, p.z as f32]);
            m.normals.push([nn.x as f32, nn.y as f32, nn.z as f32]);
        }
        m.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Some(m)
}

/// Default colour for bodies without a STEP style.
pub const DEFAULT_COLOR: [f32; 3] = [0.6, 0.6, 0.6];

/// How well an entity type is handled on the mesh path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Support {
    /// Geometry/topology read by truck.
    Truck,
    /// Handled by tr-3d itself (product/assembly structure, placements,
    /// units, faceted B-reps, tessellated AP242 geometry).
    Structure,
    /// Presentation, units, metadata – not needed for the mesh.
    Ignored,
    /// Geometry truck cannot read, evaluated and meshed by tr-3d itself
    /// (`pgeom` + `facemesh`).
    Own,
    /// Geometry or topology that neither truck nor tr-3d understands.
    Unsupported,
}

const TRUCK: &[&str] = &[
    "ADVANCED_FACE",
    "AXIS1_PLACEMENT",
    "AXIS2_PLACEMENT_2D",
    "AXIS2_PLACEMENT_3D",
    "BEZIER_CURVE",
    "BEZIER_SURFACE",
    "B_SPLINE_CURVE_WITH_KNOTS",
    "B_SPLINE_SURFACE_WITH_KNOTS",
    "CARTESIAN_POINT",
    "CIRCLE",
    "CLOSED_SHELL",
    "CONICAL_SURFACE",
    "CYLINDRICAL_SURFACE",
    "DEFINITIONAL_REPRESENTATION",
    "DIRECTION",
    "EDGE_CURVE",
    "EDGE_LOOP",
    "ELLIPSE",
    "FACE_BOUND",
    "FACE_OUTER_BOUND",
    "FACE_SURFACE",
    "HYPERBOLA",
    "LINE",
    "OPEN_SHELL",
    "ORIENTED_CLOSED_SHELL",
    "ORIENTED_EDGE",
    "ORIENTED_FACE",
    "ORIENTED_OPEN_SHELL",
    "PARABOLA",
    "PCURVE",
    "PLACEMENT",
    "PLANE",
    "POLYLINE",
    "QUASI_UNIFORM_CURVE",
    "QUASI_UNIFORM_SURFACE",
    "SEAM_CURVE",
    "SPHERICAL_SURFACE",
    "SURFACE_CURVE",
    "SURFACE_OF_LINEAR_EXTRUSION",
    "SURFACE_OF_REVOLUTION",
    "TOROIDAL_SURFACE",
    "UNIFORM_CURVE",
    "UNIFORM_SURFACE",
    "VECTOR",
    "VERTEX_POINT",
    // leaves of complex rational B-spline instances truck recognises
    "RATIONAL_B_SPLINE_CURVE",
    "RATIONAL_B_SPLINE_SURFACE",
    "B_SPLINE_CURVE",
    "B_SPLINE_SURFACE",
    "BOUNDED_CURVE",
    "BOUNDED_SURFACE",
    "CURVE",
    "SURFACE",
    "GEOMETRIC_REPRESENTATION_ITEM",
    "REPRESENTATION_ITEM",
];

const STRUCTURE: &[&str] = &[
    "MANIFOLD_SOLID_BREP",
    "BREP_WITH_VOIDS",
    "SHELL_BASED_SURFACE_MODEL",
    "MAPPED_ITEM",
    "REPRESENTATION_MAP",
    "SHAPE_REPRESENTATION",
    "ADVANCED_BREP_SHAPE_REPRESENTATION",
    "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
    "SHAPE_REPRESENTATION_RELATIONSHIP",
    "REPRESENTATION_RELATIONSHIP",
    "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION",
    "ITEM_DEFINED_TRANSFORMATION",
    "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION",
    "NEXT_ASSEMBLY_USAGE_OCCURRENCE",
    "PRODUCT_DEFINITION_SHAPE",
    "SHAPE_DEFINITION_REPRESENTATION",
    "PRODUCT_DEFINITION",
    "PRODUCT",
    "PRODUCT_DEFINITION_FORMATION",
    "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE",
    "REPRESENTATION",
    "GEOMETRIC_REPRESENTATION_CONTEXT",
    "REPRESENTATION_CONTEXT",
    "GLOBAL_UNIT_ASSIGNED_CONTEXT",
    "GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT",
    "LENGTH_UNIT",
    "SI_UNIT",
    "NAMED_UNIT",
    "CONVERSION_BASED_UNIT",
    "LENGTH_MEASURE_WITH_UNIT",
    "DIMENSIONAL_EXPONENTS",
    "GEOMETRIC_SET",
    // topology subsets, lowered to FACE_SURFACE / OPEN_SHELL by `subface`
    "SUBFACE",
    "CONNECTED_FACE_SUB_SET",
    "GEOMETRICALLY_BOUNDED_SURFACE_SHAPE_REPRESENTATION",
    "FACETED_BREP",
    "POLY_LOOP",
    "FACE",
    "STYLED_ITEM",
    "OVER_RIDING_STYLED_ITEM",
    "COLOUR_RGB",
    "DRAUGHTING_PRE_DEFINED_COLOUR",
    // tessellated geometry (AP242), triangles copied by tr-3d
    "TESSELLATED_SHAPE_REPRESENTATION",
    "TESSELLATED_SOLID",
    "TESSELLATED_SHELL",
    "TRIANGULATED_FACE",
    "COMPLEX_TRIANGULATED_FACE",
    "TRIANGULATED_SURFACE_SET",
    "COMPLEX_TRIANGULATED_SURFACE_SET",
    "COORDINATES_LIST",
];

const OWN: &[&str] = &[
    "OFFSET_SURFACE",
    "TRIMMED_CURVE",
    "COMPOSITE_CURVE",
    "COMPOSITE_CURVE_SEGMENT",
    "REPARAMETRISED_COMPOSITE_CURVE_SEGMENT",
    "RECTANGULAR_TRIMMED_SURFACE",
    "INTERSECTION_CURVE",
    "DEGENERATE_TOROIDAL_SURFACE",
    "OFFSET_CURVE_3D",
    "VERTEX_LOOP",
    // surface models: lowered to faces by `cbs`
    "CURVE_BOUNDED_SURFACE",
    "BOUNDARY_CURVE",
    "OUTER_BOUNDARY_CURVE",
];

pub fn classify(name: &str) -> Support {
    if TRUCK.contains(&name) {
        Support::Truck
    } else if STRUCTURE.contains(&name) {
        Support::Structure
    } else if OWN.contains(&name) {
        Support::Own
    } else if name == "GEOMETRIC_CURVE_SET" {
        Support::Unsupported
    } else {
        Support::Ignored
    }
}

#[derive(Clone, Debug, Default)]
pub struct Coverage {
    /// entity type -> (count, support)
    pub entities: BTreeMap<String, (usize, Option<Support>)>,
    pub bodies: usize,
    pub bodies_meshed: usize,
    pub faces: usize,
    pub faces_failed: usize,
    pub triangles: usize,
    /// Faces truck left unmeshed that tr-3d tessellated itself.
    pub faces_own: usize,
    /// Faces whose periodic-surface seam was moved before meshing.
    pub faces_reseamed: usize,
    /// Bodies shown as bounding boxes because meshing failed.
    pub bodies_boxed: usize,
    /// Own-meshed faces whose parameter-space loops had to be untangled
    /// before the CDT accepted them.
    pub faces_untangled: usize,
    /// Own-meshed faces triangulated by the ear-clip fallback (CDT refused
    /// the loops even after untangling); still watertight, lower quality.
    pub faces_fallback: usize,
    /// Own-meshed faces whose refinement stopped at the own-mesher budget
    /// ([`MeshOptions::own_budget`]): watertight but coarser than the tolerance.
    pub faces_cut: usize,
    /// Bodies not given to truck because an abandoned truck job was still
    /// running ([`abandoned_truck_jobs`]); meshed by tr-3d only.
    pub truck_skipped: usize,
    /// Bodies whose truck job passed the deadline (meshed by tr-3d instead,
    /// or boxed).
    pub deadline_bodies: usize,
    /// Standalone CURVE_BOUNDED_SURFACEs lowered to faces / left out ([`crate::cbs`]).
    pub curve_bounded: [usize; 2],
    /// SUBFACE / CONNECTED_FACE_SUB_SET records lowered, SUBFACEs left out ([`crate::subface`]).
    pub subfaces: [usize; 2],
    /// Plane-angle unit normalisation (files in degrees …; [`crate::units::normalise_angles`]).
    pub angles: crate::units::AngleReport,
    /// Vetting outcome ([`crate::vet::vet`]): pruned models are meshed without
    /// their damaged records, defective ones as they are (board STEP leaves them out).
    pub vet: crate::vet::VetStatus,
    /// Bodies that repeat an earlier body's (shell, unit) – under another
    /// placement or another solid record: meshed once, copied with the
    /// relative transform.
    pub bodies_shared: usize,
    /// Own-meshed faces whose record repeats an earlier face of the same
    /// shell without its name (a face cloned under a new id, a face listed
    /// twice): meshed once, the copy reused.
    pub faces_shared: usize,
    /// Budget checks of this (calling) thread that found the wall-clock
    /// cap of the nominal clock passed ([`MeshOptions::nominal_clock`]); > 0
    /// means a refinement may have stopped at a load-dependent point.
    pub budget_wall_cuts: usize,
    pub errors: Vec<String>,
    pub unit_mm: f64,
}

impl Coverage {
    pub fn unsupported(&self) -> Vec<(&str, usize)> {
        self.entities
            .iter()
            .filter(|(_, (_, s))| *s == Some(Support::Unsupported))
            .map(|(n, (c, _))| (n.as_str(), *c))
            .collect()
    }
    /// Fraction of faces meshed (1.0 when there are no faces).
    pub fn face_ratio(&self) -> f64 {
        if self.faces == 0 {
            1.0
        } else {
            1.0 - self.faces_failed as f64 / self.faces as f64
        }
    }
    /// Human-readable multi-line report.
    pub fn report(&self) -> String {
        let mut s = format!(
            "bodies {}/{} meshed ({} shared, {} as boxes, {} past the truck deadline, {} without truck while busy), faces {}/{} meshed ({:.1} %, {} reseamed, {} by tr-3d, {} untangled, {} fallback, {} cut short, {} shared), {} triangles, unit {} mm\n",
            self.bodies_meshed,
            self.bodies,
            self.bodies_shared,
            self.bodies_boxed,
            self.deadline_bodies,
            self.truck_skipped,
            self.faces - self.faces_failed,
            self.faces,
            100.0 * self.face_ratio(),
            self.faces_reseamed,
            self.faces_own,
            self.faces_untangled,
            self.faces_fallback,
            self.faces_cut,
            self.faces_shared,
            self.triangles,
            self.unit_mm
        );
        for sup in [
            Support::Unsupported,
            Support::Own,
            Support::Truck,
            Support::Structure,
            Support::Ignored,
        ] {
            let v: Vec<String> = self
                .entities
                .iter()
                .filter(|(_, (_, s))| *s == Some(sup))
                .map(|(n, (c, _))| format!("{n}×{c}"))
                .collect();
            if !v.is_empty() {
                s += &format!("  {sup:?}: {}\n", v.join(" "));
            }
        }
        let v = self.vet.line();
        if !v.is_empty() {
            s += &format!("  {v}\n");
        }
        for e in &self.errors {
            s += &format!("  error: {e}\n");
        }
        s
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MeshOptions {
    /// Chord tolerance as a fraction of each body's bounding-box diagonal.
    pub rel_tolerance: f64,
    /// Upper bound for the absolute chord tolerance (mm).
    pub max_tolerance: f64,
    /// Wall-clock limit for the truck part of one file. truck can loop
    /// forever on degenerate input; meshing runs on a worker thread and is
    /// abandoned (thread detached) when the deadline passes.
    pub deadline: Option<Duration>,
    /// Replace bodies that could not be meshed by their bounding box (from
    /// the STEP points of the shell) so placement stays visible.
    pub fallback_boxes: bool,
    /// Move periodic-surface seams out of faces before truck sees them.
    pub reseam: bool,
    /// Tessellate faces truck leaves unmeshed with tr-3d's own mesher.
    pub own_faces: bool,
    /// Skip truck entirely and mesh every B-rep face with the own mesher
    /// (tests, and the app's retry after a truck deadline).
    pub own_only: bool,
    /// Tests: skip the CDT and triangulate every own-meshed face with the
    /// ear-clip fallback.
    pub force_fallback: bool,
    /// Wall-clock budget of the own mesher per body: past it, refinement
    /// stops (faces stay watertight, only coarser; counted in
    /// [`Coverage::faces_cut`]). Bounds the caller's time after a truck
    /// deadline on hostile geometry.
    pub own_budget: Option<Duration>,
    /// `Some(cap)` runs the own-mesher budgets on the nominal work
    /// clock (`uvfix::budget::nominal_clock`): a budget ends after the same
    /// work on every machine and at every load, so a mesh is repeatable
    /// (tests, corpus probes); `cap` times a budget is still the wall-clock
    /// safety limit. `None` (default, the app): budgets on the wall clock.
    pub nominal_clock: Option<u32>,
}

impl Default for MeshOptions {
    fn default() -> Self {
        MeshOptions {
            rel_tolerance: 0.002,
            max_tolerance: 0.05,
            deadline: Some(Duration::from_secs(30)),
            fallback_boxes: true,
            reseam: true,
            own_faces: true,
            own_only: false,
            force_fallback: false,
            own_budget: Some(Duration::from_secs(4)),
            nominal_clock: None,
        }
    }
}

impl MeshOptions {
    pub fn with_tolerance(rel_tolerance: f64, max_tolerance: f64) -> Self {
        MeshOptions {
            rel_tolerance,
            max_tolerance,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MeshError {
    Parse(String),
    NoBodies,
    Thread(String),
}

impl std::fmt::Display for MeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MeshError::Parse(m) => write!(f, "parse: {m}"),
            MeshError::NoBodies => write!(f, "no solid or shell bodies found"),
            MeshError::Thread(m) => write!(f, "mesh worker: {m}"),
        }
    }
}
impl std::error::Error for MeshError {}

/// Bounding box of every CARTESIAN_POINT reachable from `root`.
pub fn points_bbox(f: &StepFile, root: u64) -> Option<([f64; 3], [f64; 3])> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut stack = vec![root];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(r) = f.get(id) else { continue };
        if let Some(p) = r.part("CARTESIAN_POINT") {
            if let Some(c) = p.params.get(1).and_then(|l| l.as_list()) {
                for k in 0..3 {
                    let v = c.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
                    lo[k] = lo[k].min(v);
                    hi[k] = hi[k].max(v);
                }
            }
            continue;
        }
        r.for_each_ref(&mut |x| stack.push(x));
    }
    (lo[0] <= hi[0]).then_some((lo, hi))
}

fn mesh_shell(
    table: &Table,
    f: &StepFile,
    body: &Body,
    opts: &MeshOptions,
    scale: f64,
) -> BodyResult {
    let holder = table
        .shell
        .get(&body.shell)
        .ok_or_else(|| format!("shell #{} not readable by truck", body.shell))?;
    let shell = table
        .to_compressed_shell(holder)
        .map_err(|e| format!("shell #{}: {e:?}", body.shell))?;
    let faces = shell.faces.len();
    if faces == 0 {
        return Err(format!("shell #{}: no faces readable by truck", body.shell));
    }
    let diag = points_bbox(f, body.shell).map_or(1.0, |(lo, hi)| {
        ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt()
    });
    let tol = (diag * opts.rel_tolerance)
        .min(opts.max_tolerance / scale)
        .max(1e-6);
    // split faces between truck and the own mesher
    let step_faces: Vec<u64> = f
        .get(body.shell)
        .and_then(|r| r.params().get(1))
        .and_then(|p| p.as_list())
        .map(|l| l.iter().filter_map(|x| x.as_ref_id()).collect())
        .unwrap_or_default();
    if faces < step_faces.len() {
        // truck skips faces whose geometry it cannot look up (it logs
        // "Lookup failed") and returns a smaller shell – never accept that
        return Err(format!(
            "shell #{}: truck read {faces} of {} faces",
            body.shell,
            step_faces.len()
        ));
    }
    let aligned = step_faces.len() == faces;
    let own: Vec<bool> = (0..faces)
        .map(|i| opts.own_faces && aligned && crate::facemesh::prefers_own(f, step_faces[i]))
        .collect();
    let truck_idx: Vec<usize> = (0..faces).filter(|&i| !own[i]).collect();
    let sub = truck_topology::compress::CompressedShell {
        vertices: shell.vertices.clone(),
        edges: shell.edges.clone(),
        faces: truck_idx.iter().map(|&i| shell.faces[i].clone()).collect(),
    };
    let meshed = sub.robust_triangulation(tol);
    let mut retry: Vec<usize> = meshed
        .faces
        .iter()
        .enumerate()
        .filter(|(_, f)| f.surface.is_none())
        .map(|(k, _)| truck_idx[k])
        .collect();
    retry.extend((0..faces).filter(|&i| own[i]));
    let failed_idx = retry;
    // vertices of the merged polygon come face by face: first vertex → step face
    let mut first_vertex: Vec<(usize, usize)> = vec![];
    let mut count = 0;
    for (k, face) in meshed.faces.iter().enumerate() {
        if let Some(s) = &face.surface {
            first_vertex.push((count, truck_idx[k]));
            count += s.positions().len();
        }
    }
    let poly = meshed.to_polygon();
    let t = body.transform;
    let mut m = Mesh::default();
    let mut map: HashMap<(usize, Option<usize>), u32> = HashMap::new();
    let pos = poly.positions();
    let nor = poly.normals();
    let face_known = aligned && count == pos.len();
    for tri in poly.faces().triangle_iter() {
        let ps: Vec<[f64; 3]> = tri
            .iter()
            .map(|v| {
                let p = pos[v.pos];
                let q = t.apply(crate::geom::v3(p.x * scale, p.y * scale, p.z * scale));
                [q.x, q.y, q.z]
            })
            .collect();
        let fnorm = {
            let a = crate::geom::v3(
                ps[1][0] - ps[0][0],
                ps[1][1] - ps[0][1],
                ps[1][2] - ps[0][2],
            );
            let b = crate::geom::v3(
                ps[2][0] - ps[0][0],
                ps[2][1] - ps[0][1],
                ps[2][2] - ps[0][2],
            );
            a.cross(b).norm()
        };
        if fnorm.len() == 0.0 {
            continue; // degenerate
        }
        for (k, v) in tri.iter().enumerate() {
            let key = (v.pos, v.nor);
            let idx = *map.entry(key).or_insert_with(|| {
                let n = match v.nor {
                    Some(ni) if ni < nor.len() => {
                        let n = nor[ni];
                        t.apply_vec(crate::geom::v3(n.x, n.y, n.z)).norm()
                    }
                    _ => fnorm,
                };
                m.positions.push(ps[k].map(|x| x as f32));
                m.normals.push(n.arr().map(|x| x as f32));
                m.colors.push(if face_known {
                    let k = first_vertex.partition_point(|&(p, _)| p <= v.pos);
                    face_mark(k.checked_sub(1).map(|k| first_vertex[k].1))
                } else {
                    face_mark(None)
                });
                (m.positions.len() - 1) as u32
            });
            m.indices.push(idx);
        }
    }
    // own tessellation for faces truck could not mesh (elementary surfaces)
    let mut failed = failed_idx.len();
    let mut rescued = 0;
    let mut paths = [0usize; 4];
    let _clock = opts.nominal_clock.map(crate::uvfix::budget::nominal_clock);
    let _budget = crate::uvfix::budget::set(crate::uvfix::budget::after(opts.own_budget));
    crate::uvfix::budget::take_cut();
    if !failed_idx.is_empty() && opts.own_faces && aligned {
        for i in failed_idx {
            if let Some((fm, path)) =
                crate::facemesh::mesh_face_with(f, step_faces[i], tol, opts.force_fallback)
            {
                count_path(&mut paths, path);
                paths[2] += crate::uvfix::budget::take_cut().min(1);
                let mut fm = fm;
                for p in fm.positions.iter_mut() {
                    let q = t.apply(crate::geom::v3(
                        p[0] as f64 * scale,
                        p[1] as f64 * scale,
                        p[2] as f64 * scale,
                    ));
                    *p = [q.x as f32, q.y as f32, q.z as f32];
                }
                for n in fm.normals.iter_mut() {
                    let q = t.apply_vec(crate::geom::v3(n[0] as f64, n[1] as f64, n[2] as f64));
                    *n = [q.x as f32, q.y as f32, q.z as f32];
                }
                fm.paint(face_mark(Some(i)));
                m.append(&fm);
                failed -= 1;
                rescued += 1;
            }
        }
    }
    Ok((m, faces, failed, rescued, paths))
}

/// While a body is meshed its vertex colours carry the position of the face
/// in the shell's face list, so that bodies sharing one mesh still get the
/// colours of their own faces. [`paint_faces`] turns the marks into colours.
/// `f32` holds the position exactly up to 2^24 faces, later ones stay unmarked.
pub(crate) fn face_mark(face: Option<usize>) -> [f32; 3] {
    match face {
        Some(i) if i < (1 << 24) => [i as f32, 0.0, 0.0],
        _ => [-1.0, 0.0, 0.0],
    }
}

/// The own style of every face of a shell, in the order of its face list
/// (empty when no face has one).
fn face_colours(
    f: &StepFile,
    shell: u64,
    colours: &HashMap<u64, [f32; 3]>,
) -> Vec<Option<[f32; 3]>> {
    if colours.is_empty() {
        return vec![];
    }
    let of_face = |id: u64| {
        colours.get(&id).copied().or_else(|| {
            let r = f.get(id).filter(|r| r.is("ORIENTED_FACE"))?;
            let element = r.params().get(1).and_then(|x| x.as_ref_id())?;
            colours.get(&element).copied()
        })
    };
    let all: Vec<_> = shell_faces(f, shell).into_iter().map(of_face).collect();
    if all.iter().all(Option::is_none) {
        return vec![];
    }
    all
}

/// Colour a body: a face with its own style keeps it, everything else takes
/// the colour of the body.
fn paint_faces(m: &mut Mesh, faces: &[Option<[f32; 3]>], body: [f32; 3]) {
    if faces.is_empty() || m.colors.len() != m.positions.len() {
        return m.paint(body);
    }
    for c in &mut m.colors {
        let own = (c[0] >= 0.0).then(|| faces.get(c[0] as usize)).flatten();
        *c = own.copied().flatten().unwrap_or(body);
    }
}

/// Sharing key of a shell: plain CLOSED_SHELL / OPEN_SHELL records by their
/// face list (as a multiset – the order only changes the triangle order),
/// everything else (oriented shells, tessellated / faceted items, complex
/// records) by its own id. The two kinds never collide (tag bit).
fn shell_content_key(f: &StepFile, shell: u64) -> u128 {
    let by_id = u128::from(shell);
    let Some(p21::Record::Simple(p)) = f.get(shell) else {
        return by_id;
    };
    let tag: u64 = match p.name.as_str() {
        "CLOSED_SHELL" => 1,
        "OPEN_SHELL" => 2,
        _ => return by_id,
    };
    let mut faces = shell_faces(f, shell);
    if faces.is_empty() {
        return by_id;
    }
    faces.sort_unstable();
    let mix = |mut h: u64, m: u64| {
        h = (h ^ tag).wrapping_mul(m);
        for &w in &faces {
            h = (h ^ w).wrapping_mul(m);
            h ^= h >> 29;
        }
        h = (h ^ faces.len() as u64).wrapping_mul(m);
        h ^ (h >> 32)
    };
    (1u128 << 127)
        | (u128::from(mix(0x243F_6A88_85A3_08D3, 0x9E37_79B9_7F4A_7C15) >> 1) << 64)
        | u128::from(mix(0x1319_8A2E_0370_7344, 0xBF58_476D_1CE4_E5B9))
}

fn shell_faces(f: &StepFile, shell: u64) -> Vec<u64> {
    f.get(shell)
        .and_then(|r| r.params().get(1))
        .and_then(|p| p.as_list())
        .map(|l| l.iter().filter_map(|x| x.as_ref_id()).collect())
        .unwrap_or_default()
}

/// Mesh a shell with the own face mesher only (no truck): used when truck
/// cannot read the shell, panics on it, or the shell failed the pre-check.
/// Faces are meshed independently (display quality, not watertight).
pub fn mesh_shell_own(f: &StepFile, body: &Body, opts: &MeshOptions, scale: f64) -> BodyResult {
    let shell = f
        .get(body.shell)
        .ok_or_else(|| format!("shell #{} missing", body.shell))?;
    let faces: Vec<u64> = shell
        .params()
        .get(1)
        .and_then(|p| p.as_list())
        .map(|l| l.iter().filter_map(|x| x.as_ref_id()).collect())
        .unwrap_or_default();
    if faces.is_empty() {
        return Err(format!("shell #{}: no faces", body.shell));
    }
    let diag = points_bbox(f, body.shell).map_or(1.0, |(lo, hi)| {
        ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt()
    });
    let tol = (diag * opts.rel_tolerance)
        .min(opts.max_tolerance / scale)
        .max(1e-6);
    let t = body.transform;
    let mut m = Mesh::default();
    let mut failed = 0;
    let mut paths = [0usize; 4];
    let _clock = opts.nominal_clock.map(crate::uvfix::budget::nominal_clock);
    let _budget = crate::uvfix::budget::set(crate::uvfix::budget::after(opts.own_budget));
    crate::uvfix::budget::take_cut();
    let mut memo: std::collections::HashMap<
        String,
        Option<(Mesh, crate::facemesh::FacePath, usize)>,
    > = std::collections::HashMap::new();
    let mut shared_faces = 0usize;
    for (i, &fid) in faces.iter().enumerate() {
        // ORIENTED_FACE(name, face_element, orientation)
        let (face, flip) = match f.get(fid) {
            Some(r) if r.is("ORIENTED_FACE") => (
                r.params().get(1).and_then(|x| x.as_ref_id()).unwrap_or(0),
                r.params().get(2).and_then(|x| x.as_enum()) == Some("F"),
            ),
            _ => (fid, false),
        };
        // faces with the same content (a face record cloned under a new id,
        // one face listed twice) are meshed once: the content is
        // the record without its name, so clones share every boundary and
        // the surface and give the identical mesh
        let key = face_key(f, face);
        let r = match key.as_ref().and_then(|k| memo.get(k)) {
            Some(hit) => {
                shared_faces += 1;
                hit.clone()
            }
            None => {
                let r = catch_unwind(AssertUnwindSafe(|| {
                    crate::facemesh::mesh_face_with(f, face, tol, opts.force_fallback)
                }))
                .ok()
                .flatten();
                let r = r.map(|(m, p)| (m, p, crate::uvfix::budget::take_cut().min(1)));
                if let Some(k) = key {
                    memo.insert(k, r.clone());
                }
                r
            }
        };
        let Some((mut fm, path, cut)) = r else {
            failed += 1;
            continue;
        };
        count_path(&mut paths, path);
        paths[2] += cut;
        if flip {
            for tri in fm.indices.chunks_mut(3) {
                tri.swap(1, 2);
            }
            for n in fm.normals.iter_mut() {
                *n = n.map(|x| -x);
            }
        }
        for p in fm.positions.iter_mut() {
            let q = t.apply(crate::geom::v3(
                p[0] as f64 * scale,
                p[1] as f64 * scale,
                p[2] as f64 * scale,
            ));
            *p = [q.x as f32, q.y as f32, q.z as f32];
        }
        for n in fm.normals.iter_mut() {
            let q = t.apply_vec(crate::geom::v3(n[0] as f64, n[1] as f64, n[2] as f64));
            *n = [q.x as f32, q.y as f32, q.z as f32];
        }
        fm.paint(face_mark(Some(i)));
        m.append(&fm);
    }
    paths[3] = shared_faces;
    if failed == faces.len() || m.indices.is_empty() {
        return Err(format!("shell #{}: no face meshable by tr-3d", body.shell));
    }
    Ok((m, faces.len(), failed, faces.len() - failed, paths))
}

/// Content key of a simple face record: type name and every parameter but
/// the name (`None` for complex records and missing ones – meshed by id).
fn face_key(f: &StepFile, face: u64) -> Option<String> {
    let r = f.get(face)?;
    let name = r.name()?;
    let mut k = String::with_capacity(64);
    k.push_str(name);
    for p in r.params().iter().skip(1) {
        use std::fmt::Write as _;
        let _ = write!(k, "|{p:?}");
    }
    Some(k)
}

/// How a B-rep body is meshed.
/// A body for the mesher threads: index, body, route.
type Job = (usize, Body, Route);

#[derive(Clone, Debug)]
enum Route {
    /// truck for faces tr-3d does not prefer, own mesher for the rest and as rescue
    Truck,
    /// every face is readable by tr-3d: own mesher, truck only as rescue
    PreferOwn,
    /// own mesher only (forced, or truck must not see the shell – reason)
    OwnOnly(String),
}

fn count_path(c: &mut [usize; 4], p: crate::facemesh::FacePath) {
    match p {
        crate::facemesh::FacePath::Cdt => {}
        crate::facemesh::FacePath::Untangled => c[0] += 1,
        crate::facemesh::FacePath::Fallback => c[1] += 1,
    }
}

fn better(a: BodyResult, b: BodyResult) -> BodyResult {
    match (a, b) {
        (Ok(x), Ok(y)) => Ok(if y.2 < x.2 { y } else { x }),
        (Ok(x), Err(_)) | (Err(_), Ok(x)) => Ok(x),
        (Err(e1), Err(e2)) => Err(format!("{e1}; {e2}")),
    }
}

/// truck result, else (when truck cannot read the shell, panics, or meshes
/// nothing) the own mesher if it does better.
fn mesh_body_truck(
    table: Option<&Table>,
    f: &StepFile,
    b: &Body,
    opts: &MeshOptions,
) -> BodyResult {
    let truck = match table {
        Some(t) => catch_unwind(AssertUnwindSafe(|| mesh_shell(t, f, b, opts, b.unit)))
            .unwrap_or_else(|_| Err(format!("truck panicked on shell #{}", b.shell))),
        None => Err("truck could not read the file".into()),
    };
    match truck {
        Ok(r) if r.2 == 0 || !opts.own_faces => Ok(r),
        Ok(r) => better(Ok(r), mesh_shell_own(f, b, opts, b.unit)),
        Err(e) if opts.own_faces => {
            mesh_shell_own(f, b, opts, b.unit).map_err(|e2| format!("{e}; {e2}"))
        }
        Err(e) => Err(e),
    }
}

/// Parse and tessellate a STEP file. Never panics on bad input: truck panics
/// are caught per body and reported in the coverage.
pub fn tessellate(text: &str, opts: &MeshOptions) -> Result<(Mesh, Coverage), MeshError> {
    let f: StepFile = p21::parse(text).map_err(|e| MeshError::Parse(e.to_string()))?;
    tessellate_parsed(text, &f, opts)
}

/// Reject shells with geometry that is known to make truck loop forever:
/// straight edges of zero length and zero-length direction vectors.
pub fn precheck_shell(f: &StepFile, shell: u64) -> Result<(), String> {
    let mut stack = vec![shell];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) || seen.len() > 2_000_000 {
            continue;
        }
        let Some(r) = f.get(id) else { continue };
        if let Some(p) = r.part("EDGE_CURVE") {
            let (a, b) = (
                p.params.get(1).and_then(|x| x.as_ref_id()),
                p.params.get(2).and_then(|x| x.as_ref_id()),
            );
            let is_line = p
                .params
                .get(3)
                .and_then(|x| x.as_ref_id())
                .and_then(|c| f.get(c))
                .is_some_and(|c| c.is("LINE"));
            if is_line && a == b {
                return Err(format!("shell #{shell}: zero-length line edge #{id}"));
            }
        }
        if let Some(e) = wrong_ref_type(f, r) {
            return Err(format!("shell #{shell}: #{id} {e}"));
        }
        if let Some(e) = degenerate_frame(f, r) {
            return Err(format!("shell #{shell}: #{id} {e}"));
        }
        if let Some(v) = extreme_real(r) {
            return Err(format!(
                "shell #{shell}: value {v:e} in #{id} out of range for truck"
            ));
        }
        if let Some(p) = r.part("DIRECTION") {
            if p.params
                .get(1)
                .and_then(|l| l.as_list())
                .is_none_or(|l| l.iter().all(|x| x.as_f64().unwrap_or(0.0) == 0.0))
            {
                return Err(format!("shell #{shell}: zero DIRECTION #{id}"));
            }
            continue;
        }
        if let Some(w) = r
            .part("RATIONAL_B_SPLINE_SURFACE")
            .or_else(|| r.part("RATIONAL_B_SPLINE_CURVE"))
            .and_then(|p| p.params.first())
        {
            let mut bad = false;
            each_real(w, &mut |x| bad |= x.is_nan() || x <= 0.0);
            if bad {
                return Err(format!(
                    "shell #{shell}: non-positive rational weight in #{id}"
                ));
            }
        }
        if r.is("CARTESIAN_POINT") {
            continue;
        }
        r.for_each_ref(&mut |x| stack.push(x));
    }
    Ok(())
}

/// Expected types of the references of common geometry / topology records
/// (record, parameter index, accepted type names; a list parameter is
/// checked element-wise; `$` is accepted). Type confusion in damaged files
/// (a VECTOR where a DIRECTION belongs, an EDGE_LOOP listing itself) made
/// truck recurse without end in combination with degenerate frames; such
/// shells go to the own mesher, whose readers reject wrong types cleanly.
const REF_TYPES: &[(&str, usize, &[&str])] = &[
    ("VECTOR", 1, &["DIRECTION"]),
    ("LINE", 1, &["CARTESIAN_POINT"]),
    ("LINE", 2, &["VECTOR"]),
    ("AXIS2_PLACEMENT_3D", 1, &["CARTESIAN_POINT"]),
    ("AXIS2_PLACEMENT_3D", 2, &["DIRECTION"]),
    ("AXIS2_PLACEMENT_3D", 3, &["DIRECTION"]),
    ("AXIS1_PLACEMENT", 1, &["CARTESIAN_POINT"]),
    ("AXIS1_PLACEMENT", 2, &["DIRECTION"]),
    (
        "VERTEX_POINT",
        1,
        &["CARTESIAN_POINT", "POINT_ON_CURVE", "POINT_ON_SURFACE"],
    ),
    ("EDGE_CURVE", 1, &["VERTEX_POINT"]),
    ("EDGE_CURVE", 2, &["VERTEX_POINT"]),
    ("ORIENTED_EDGE", 3, &["EDGE_CURVE", "ORIENTED_EDGE"]),
    ("EDGE_LOOP", 1, &["ORIENTED_EDGE"]),
    ("FACE_BOUND", 1, &["EDGE_LOOP", "VERTEX_LOOP", "POLY_LOOP"]),
    (
        "FACE_OUTER_BOUND",
        1,
        &["EDGE_LOOP", "VERTEX_LOOP", "POLY_LOOP"],
    ),
    ("CIRCLE", 1, &["AXIS2_PLACEMENT_3D", "AXIS2_PLACEMENT_2D"]),
    ("ELLIPSE", 1, &["AXIS2_PLACEMENT_3D", "AXIS2_PLACEMENT_2D"]),
    ("PLANE", 1, &["AXIS2_PLACEMENT_3D"]),
    ("CYLINDRICAL_SURFACE", 1, &["AXIS2_PLACEMENT_3D"]),
    ("CONICAL_SURFACE", 1, &["AXIS2_PLACEMENT_3D"]),
    ("SPHERICAL_SURFACE", 1, &["AXIS2_PLACEMENT_3D"]),
    ("TOROIDAL_SURFACE", 1, &["AXIS2_PLACEMENT_3D"]),
];

pub(crate) fn wrong_ref_type<L: crate::p21::Lookup + ?Sized>(
    f: &L,
    r: &crate::p21::Record,
) -> Option<String> {
    // simple records (nearly all): one match on the name instead of a part
    // lookup per table row (30 → ≈ 10 ms on a 100 k-record file)
    if let crate::p21::Record::Simple(p) = r {
        if !matches!(
            p.name.as_str(),
            "VECTOR"
                | "LINE"
                | "AXIS2_PLACEMENT_3D"
                | "AXIS1_PLACEMENT"
                | "VERTEX_POINT"
                | "EDGE_CURVE"
                | "ORIENTED_EDGE"
                | "EDGE_LOOP"
                | "FACE_BOUND"
                | "FACE_OUTER_BOUND"
                | "CIRCLE"
                | "ELLIPSE"
                | "PLANE"
                | "CYLINDRICAL_SURFACE"
                | "CONICAL_SURFACE"
                | "SPHERICAL_SURFACE"
                | "TOROIDAL_SURFACE"
        ) {
            return None;
        }
    }
    for &(name, idx, ok) in REF_TYPES {
        let Some(p) = r.part(name) else { continue };
        let Some(v) = p.params.get(idx) else { continue };
        let check = |x: &crate::p21::Param| -> Option<String> {
            let id = x.as_ref_id()?;
            match f.rec(id) {
                Some(t) if ok.iter().any(|k| t.is(k)) => None,
                Some(t) => Some(format!(
                    "{name} parameter {idx} refers to {} #{id}",
                    t.name().unwrap_or("(complex)")
                )),
                None => None, // dangling: readers skip it
            }
        };
        let e = match v {
            crate::p21::Param::List(l) => l.iter().find_map(check),
            x => check(x),
        };
        if e.is_some() {
            return e;
        }
    }
    None
}

/// AXIS2_PLACEMENT_3D whose axis and reference direction are parallel (no
/// x axis can be derived).
pub(crate) fn degenerate_frame<L: crate::p21::Lookup + ?Sized>(
    f: &L,
    r: &crate::p21::Record,
) -> Option<String> {
    let p = r.part("AXIS2_PLACEMENT_3D")?;
    let dir = |i: usize| -> Option<[f64; 3]> {
        let l = f
            .rec(p.params.get(i)?.as_ref_id()?)?
            .part("DIRECTION")?
            .params
            .get(1)?
            .as_list()?
            .to_vec();
        Some([
            l.first()?.as_f64()?,
            l.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0),
            l.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0),
        ])
    };
    let (z, x) = (dir(2)?, dir(3)?);
    let c = [
        z[1] * x[2] - z[2] * x[1],
        z[2] * x[0] - z[0] * x[2],
        z[0] * x[1] - z[1] * x[0],
    ];
    let (lc, lz, lx) = (
        c.iter().map(|v| v * v).sum::<f64>().sqrt(),
        z.iter().map(|v| v * v).sum::<f64>().sqrt(),
        x.iter().map(|v| v * v).sum::<f64>().sqrt(),
    );
    (lc <= 1e-9 * lz * lx)
        .then(|| "AXIS2_PLACEMENT_3D axis parallel to its reference direction".to_string())
}

/// Largest coordinate / parameter magnitude truck is given (file units).
/// Beyond it (component models are millimetres to decimetres in any unit),
/// truck's recursive curve division never converges – found by the mutation
/// run: overflowing chord errors made `sub_parameter_division` recurse and
/// allocate until the process ran out of memory, in a thread that cannot be
/// stopped. The own mesher has wall-clock and point budgets instead.
pub const TRUCK_MAX_ABS: f64 = 1e7;

fn each_real(p: &crate::p21::Param, f: &mut impl FnMut(f64)) {
    match p {
        crate::p21::Param::Real(x) => f(*x),
        crate::p21::Param::Int(i) => f(*i as f64),
        crate::p21::Param::List(l) => l.iter().for_each(|q| each_real(q, f)),
        crate::p21::Param::Typed(_, q) => each_real(q, f),
        _ => {}
    }
}

/// A non-finite or out-of-range real in a geometry record.
pub(crate) fn extreme_real(r: &crate::p21::Record) -> Option<f64> {
    let mut worst: Option<f64> = None;
    let parts: &[crate::p21::Part] = match r {
        crate::p21::Record::Simple(p) => std::slice::from_ref(p),
        crate::p21::Record::Complex(ps) => ps,
    };
    for p in parts {
        for q in &p.params {
            each_real(q, &mut |x| {
                if !x.is_finite() || x.abs() > TRUCK_MAX_ABS {
                    worst = Some(x);
                }
            });
        }
    }
    worst
}

/// (mesh, faces, failed, own-meshed, [untangled, fallback, cut short] own faces)
type BodyResult = Result<(Mesh, usize, usize, usize, [usize; 4]), String>;

/// Why truck should not be trusted first with a shell: it references an
/// entity truck does not read (truck then meshes faces with missing edges
/// without reporting failure – "Lookup failed", found with OFFSET_CURVE_3D
/// seam edges: 2.4 % volume lost, 248 open edges), or a closed rational
/// B-spline surface (NURBS-converted cylinders / spheres, on which truck
/// 0.6 can loop until the deadline). Such shells go to the own mesher first;
/// truck stays the rescue for faces it fails on.
pub fn truck_risky(f: &StepFile, shell: u64) -> Option<String> {
    let mut stack = vec![shell];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) || seen.len() > 2_000_000 {
            continue;
        }
        let Some(r) = f.get(id) else { continue };
        if r.is("CARTESIAN_POINT") || r.is("DIRECTION") {
            continue;
        }
        let names: Vec<&str> = match r {
            crate::p21::Record::Simple(p) => vec![p.name.as_str()],
            crate::p21::Record::Complex(ps) => ps.iter().map(|p| p.name.as_str()).collect(),
        };
        for n in &names {
            if matches!(classify(n), Support::Own | Support::Unsupported) {
                return Some(format!("#{id} {n} not read by truck"));
            }
        }
        if r.part("RATIONAL_B_SPLINE_SURFACE").is_some() {
            if let Some(b) = r.part("B_SPLINE_SURFACE") {
                // (u_degree, v_degree, control_points_list, surface_form, u_closed, v_closed, self_intersect)
                let closed = |i: usize| b.params.get(i).and_then(|x| x.as_enum()) == Some("T");
                if closed(4)
                    || closed(5)
                    || crate::pgeom::psurf(f, id).is_some_and(|s| s.u_period().is_some())
                {
                    return Some(format!("#{id} closed rational B-spline surface"));
                }
            }
        }
        r.for_each_ref(&mut |x| stack.push(x));
    }
    None
}

/// truck jobs abandoned at a deadline that are still running (a thread
/// cannot be stopped from outside). While one is, new files skip truck.
static ABANDONED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Abandoned truck jobs still running past their deadline. While this is not
/// zero, tessellation does not start new truck jobs (own mesher only,
/// `Coverage::truck_skipped`), so one hostile model costs at most one thread.
pub fn abandoned_truck_jobs() -> usize {
    ABANDONED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Life cycle of a truck worker: 0 running, 1 abandoned by the caller, 2 done.
struct JobState(Arc<std::sync::atomic::AtomicU8>);

impl Drop for JobState {
    fn drop(&mut self) {
        if self.0.swap(2, std::sync::atomic::Ordering::SeqCst) == 1 {
            ABANDONED.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

pub fn tessellate_parsed(
    text: &str,
    f: &StepFile,
    opts: &MeshOptions,
) -> Result<(Mesh, Coverage), MeshError> {
    let mut cov = Coverage::default();
    // deterministic budgets on request (tests, probes); the app keeps the wall clock
    let _clock = opts.nominal_clock.map(crate::uvfix::budget::nominal_clock);
    crate::uvfix::budget::take_wall_cut();
    for (n, c) in f.type_histogram() {
        let s = classify(&n);
        cov.entities.insert(n, (c, Some(s)));
    }
    cov.unit_mm = length_unit_mm(f).unwrap_or(1.0);
    // vetting first (same decision as the board export): damaged records
    // outside the shape are removed before anything reads them
    let (vet, pruned) = crate::vet::vet(f);
    cov.vet = vet;
    let mut owned: Option<StepFile> = pruned;
    // angles next: the CBS lowering writes radian trims
    if let Some((g, r)) = crate::units::normalise_angles(owned.as_ref().unwrap_or(f)) {
        cov.angles = r;
        owned = Some(g);
    }
    if let Some(l) = crate::subface::lower(owned.as_ref().unwrap_or(f)) {
        cov.subfaces = [l.lowered, l.skipped];
        if l.skipped > 0 {
            cov.errors.push(format!(
                "{} SUBFACE(s) without a readable parent face",
                l.skipped
            ));
        }
        owned = Some(l.file);
    }
    if let Some(l) = crate::cbs::lower(owned.as_ref().unwrap_or(f)) {
        cov.curve_bounded = [l.lowered, l.skipped];
        if l.skipped > 0 {
            cov.errors.push(format!("{} CURVE_BOUNDED_SURFACE(s) not meshed (implicit outer with inner boundaries, or unreadable boundary curves)", l.skipped));
        }
        owned = Some(l.file);
    }
    let f: &StepFile = owned.as_ref().unwrap_or(f);
    // truck reads text: give it the converted file
    let owned_text = owned.as_ref().map(|g| g.to_string());
    let text: &str = owned_text.as_deref().unwrap_or(text);
    let bs = bodies(f);
    cov.bodies = bs.len();
    if bs.is_empty() {
        return Err(MeshError::NoBodies);
    }
    if bs.len() >= crate::scene::MAX_BODIES {
        cov.errors.push(format!(
            "more than {} bodies: the rest left out",
            crate::scene::MAX_BODIES
        ));
    }
    let colours = crate::style::item_colours(f);
    // a body repeating an earlier (shell, unit) is meshed once: a
    // representation diamond with 82 k placements of one box meshed body by
    // body (6.9 s past a 1 s budget), and 20 k solid records on one shell.
    // The item only picks the colour (painted per body below).
    // Distinct plain shell records listing the same faces (a cloned
    // shell record) share as well – keyed by their face list.
    let leader: Vec<usize> = {
        let mut content: HashMap<u64, u128> = HashMap::new();
        let mut first: HashMap<(u128, u64), usize> = HashMap::new();
        bs.iter()
            .enumerate()
            .map(|(i, b)| {
                let k = *content
                    .entry(b.shell)
                    .or_insert_with(|| shell_content_key(f, b.shell));
                *first.entry((k, b.unit.to_bits())).or_insert(i)
            })
            .collect()
    };
    let mut results: Vec<Option<BodyResult>> = vec![None; bs.len()];
    let mut for_truck: Vec<(usize, Body, Route)> = vec![];
    for (i, b) in bs.iter().enumerate() {
        if leader[i] != i {
            continue;
        }
        if crate::tess::is_tessellated(f, b.shell) {
            let (m, n, bad) = crate::tess::mesh_tessellated(f, b.shell, &b.transform, b.unit);
            results[i] = Some(if n == 0 {
                Err(format!("tessellated item #{} has no faces", b.shell))
            } else {
                Ok((m, n, bad, 0, [0; 4]))
            });
        } else if crate::facet::is_faceted(f, b.shell) {
            let _budget = crate::uvfix::budget::set(crate::uvfix::budget::after(opts.own_budget));
            let (m, n, bad) = crate::facet::mesh_faceted(f, b.shell, &b.transform, b.unit);
            results[i] = Some(Ok((m, n, bad, 0, [0; 4])));
        } else if let Err(e) = precheck_shell(f, b.shell) {
            if opts.own_faces || opts.own_only {
                for_truck.push((i, b.clone(), Route::OwnOnly(e)));
            } else {
                results[i] = Some(Err(e));
            }
        } else {
            // shells whose faces all go to the own mesher skip truck (no
            // table) unless the own mesher fails on a face
            let route = if opts.own_only {
                Route::OwnOnly(String::new())
            } else if abandoned_truck_jobs() > 0 {
                cov.truck_skipped += 1;
                Route::OwnOnly(String::new())
            } else if opts.own_faces
                && (shell_faces(f, b.shell)
                    .iter()
                    .all(|&fc| crate::facemesh::prefers_own(f, fc))
                    || truck_risky(f, b.shell).is_some())
            {
                Route::PreferOwn
            } else {
                Route::Truck
            };
            for_truck.push((i, b.clone(), route));
        }
    }
    // bodies that never go to truck are meshed here, in parallel with the
    // truck worker, each under its own budget (in the worker their
    // meshing was cut at the truck deadline and then done a second time here)
    let (own_jobs, for_truck): (Vec<Job>, Vec<Job>) = for_truck
        .into_iter()
        .partition(|j| matches!(j.2, Route::OwnOnly(_)));
    // all of them together stay within deadline + own budget (the bound
    // they had as late bodies of the worker), each within the own budget
    let own_start = crate::uvfix::budget::now();
    let own_cap = opts
        .deadline
        .map(|d| own_start + d + opts.own_budget.unwrap_or_default());
    let run_own = |results: &mut Vec<Option<BodyResult>>| {
        let _all = crate::uvfix::budget::set(own_cap);
        for (i, b, route) in &own_jobs {
            let Route::OwnOnly(reason) = route else {
                continue;
            };
            let _per_body = crate::uvfix::budget::set(crate::uvfix::budget::after(opts.own_budget));
            results[*i] = Some(mesh_shell_own(f, b, opts, b.unit).map_err(|e| {
                if reason.is_empty() {
                    e
                } else {
                    format!("{reason}; {e}")
                }
            }));
        }
    };
    if for_truck.is_empty() {
        run_own(&mut results);
    }
    if !for_truck.is_empty() {
        let (tx, rx) = mpsc::channel::<(usize, BodyResult)>();
        let o = *opts;
        let fa: Arc<StepFile> = Arc::new(f.clone());
        let text_a: Arc<str> = Arc::from(text);
        let jobs = for_truck.clone();
        let (ntx, nrx) = mpsc::channel::<usize>();
        let state = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let job = JobState(state.clone());
        let end = opts.deadline.map(|d| Instant::now() + d);
        std::thread::Builder::new()
            .name("es3d-truck".into())
            .spawn(move || {
                let _job = job;
                let _clock = o.nominal_clock.map(crate::uvfix::budget::nominal_clock);
                // own meshing in the worker stops at the truck deadline (past
                // it the caller re-meshes the body itself and abandons this
                // thread) and after the own budget per body: a
                // CBS face on a cylinder at 1e308 meshed here without any
                // budget, still running long after the caller had given up
                let _deadline = crate::uvfix::budget::set_wall(end);
                // truck table built on first need (reseamed copy of the file)
                let mut table: Option<Option<Table>> = None;
                let get_table = |table: &mut Option<Option<Table>>| {
                    if table.is_none() {
                        let (rf, n) = if o.reseam {
                            crate::reseam::reseam(&fa)
                        } else {
                            (StepFile::default(), 0)
                        };
                        let _ = ntx.send(n);
                        let owned: String = if n > 0 {
                            rf.to_string()
                        } else {
                            text_a.to_string()
                        };
                        *table = Some(catch_unwind(|| Table::from_step(&owned)).ok().flatten());
                    }
                };
                for (i, b, route) in &jobs {
                    let _per_body =
                        crate::uvfix::budget::set(crate::uvfix::budget::after(o.own_budget));
                    let r = match route {
                        Route::OwnOnly(reason) => mesh_shell_own(&fa, b, &o, b.unit).map_err(|e| {
                            if reason.is_empty() {
                                e
                            } else {
                                format!("{reason}; {e}")
                            }
                        }),
                        Route::PreferOwn => match mesh_shell_own(&fa, b, &o, b.unit) {
                            Ok(r) if r.2 == 0 => Ok(r),
                            own => {
                                get_table(&mut table);
                                better(
                                    own,
                                    mesh_body_truck(
                                        table.as_ref().and_then(|t| t.as_ref()),
                                        &fa,
                                        b,
                                        &o,
                                    ),
                                )
                            }
                        },
                        Route::Truck => {
                            get_table(&mut table);
                            mesh_body_truck(table.as_ref().and_then(|t| t.as_ref()), &fa, b, &o)
                        }
                    };
                    if tx.send((*i, r)).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| MeshError::Thread(e.to_string()))?;
        run_own(&mut results);
        let mut pending = for_truck.len();
        while pending > 0 {
            if let Ok(n) = nrx.try_recv() {
                cov.faces_reseamed = n;
            }
            let msg = match end {
                Some(end) => rx
                    .recv_timeout(end.saturating_duration_since(Instant::now()))
                    .ok(),
                None => rx.recv().ok(),
            };
            match msg {
                Some((i, r)) => {
                    results[i] = Some(r);
                    pending -= 1;
                }
                None => break,
            }
        }
        if let Ok(n) = nrx.try_recv() {
            cov.faces_reseamed = n;
        }
        if pending > 0
            && state
                .compare_exchange(
                    0,
                    1,
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                )
                .is_ok()
        {
            ABANDONED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        // one own-mesher budget for all bodies past the truck deadline together
        let _late = crate::uvfix::budget::set(crate::uvfix::budget::after(opts.own_budget));
        for (i, b, _) in &for_truck {
            if results[*i].is_none() {
                // truck hung (or is slow) on this body: the own mesher has no
                // unbounded loops, run it here; box only if that fails too
                let msg = format!(
                    "shell #{}: deadline exceeded (truck still running, abandoned)",
                    b.shell
                );
                results[*i] = Some(if opts.own_faces {
                    mesh_shell_own(f, b, opts, b.unit).map_err(|e| format!("{msg}; {e}"))
                } else {
                    Err(msg)
                });
                cov.deadline_bodies += 1;
            }
        }
    }
    let mut mesh = Mesh::default();
    let mut boxes: HashMap<usize, Option<Mesh>> = HashMap::new();
    let mut shared_by = vec![false; bs.len()];
    for (i, &l) in leader.iter().enumerate() {
        if l != i {
            shared_by[l] = true;
        }
    }
    for (i, b) in bs.iter().enumerate() {
        let r = if leader[i] == i {
            // copied only when later bodies share it
            if shared_by[i] {
                results[i].clone()
            } else {
                results[i].take()
            }
            .expect("every body has a result")
        } else {
            cov.bodies_shared += 1;
            let l = leader[i];
            match results[l].as_ref().expect("every leader has a result") {
                Ok((m, faces, failed, rescued, paths)) => Ok((
                    m.transformed(&b.transform.then_after(&bs[l].transform.inverse())),
                    *faces,
                    *failed,
                    *rescued,
                    *paths,
                )),
                // the leader's error is reported once
                Err(_) => Err(String::new()),
            }
        };
        match r {
            Ok((mut m, faces, failed, rescued, paths)) => {
                cov.faces_own += rescued;
                cov.faces_untangled += paths[0];
                cov.faces_fallback += paths[1];
                cov.faces_cut += paths[2];
                cov.faces_shared += paths[3];
                cov.faces += faces;
                cov.faces_failed += failed;
                if failed < faces {
                    cov.bodies_meshed += 1;
                }
                let c = colours
                    .get(&b.item)
                    .or_else(|| colours.get(&b.shell))
                    .copied()
                    .unwrap_or(DEFAULT_COLOR);
                // the marks count along the face list of the shell that was meshed
                let meshed = bs[leader[i]].shell;
                paint_faces(&mut m, &face_colours(f, meshed, &colours), c);
                mesh.append(&m);
            }
            Err(e) => {
                if !e.is_empty() {
                    cov.errors.push(e);
                }
                if opts.fallback_boxes {
                    // the box of a shared body: the leader's, moved (one walk of the shell)
                    let l = leader[i];
                    let boxed = boxes
                        .entry(l)
                        .or_insert_with(|| bbox_mesh(f, &bs[l], bs[l].unit))
                        .as_ref()
                        .map(|m| {
                            if l == i {
                                m.clone()
                            } else {
                                m.transformed(&b.transform.then_after(&bs[l].transform.inverse()))
                            }
                        });
                    if let Some(mut m) = boxed {
                        m.paint(FALLBACK_COLOR);
                        mesh.append(&m);
                        cov.bodies_boxed += 1;
                    }
                }
            }
        }
    }
    let dropped = mesh.drop_non_finite();
    if dropped > 0 {
        cov.errors.push(format!(
            "{dropped} triangle(s) with non-finite coordinates removed (overflowing geometry)"
        ));
    }
    cov.triangles = mesh.triangles();
    cov.budget_wall_cuts = crate::uvfix::budget::take_wall_cut();
    Ok((mesh, cov))
}

#[cfg(test)]
mod ref_type_table_tests {
    /// The name pre-filter of `wrong_ref_type` lists every table row's record.
    #[test]
    fn prefilter_covers_the_table() {
        let src = include_str!("mesh.rs");
        let i = src.find("if !matches!(").unwrap();
        let filter = &src[i..i + src[i..].find(") {").unwrap()];
        for (name, _, _) in super::REF_TYPES {
            assert!(
                filter.contains(&format!("\"{name}\"")),
                "{name} missing from the pre-filter"
            );
        }
    }
}

#[cfg(test)]
mod nominal_clock_tests {
    use super::*;

    /// On the nominal work clock the own-mesher budget ends after the same work at any machine speed or
    /// load, so the same file gives the very same mesh. A fine torus whose refinement the budget cuts is meshed
    /// at normal speed and on a pretended much slower machine (every counted nanosecond of work burns 10 more of
    /// CPU): identical positions and indices, and the wall-clock cap never hit. Control: on the wall clock the
    /// same slowdown changes the mesh (the budget cuts it at another point).
    #[test]
    fn nominal_clock_budget_gives_the_same_mesh_on_a_slower_machine() {
        let text = crate::synth::revolved_torus(3.0, 1.0, true).to_string();
        let run = |nominal: Option<u32>, slow: u32| {
            let o = MeshOptions {
                own_only: true,
                own_budget: Some(Duration::from_millis(250)),
                nominal_clock: nominal,
                ..MeshOptions::with_tolerance(1e-6, 2e-5)
            };
            crate::uvfix::budget::set_slowdown(slow);
            let r = tessellate(&text, &o).unwrap();
            crate::uvfix::budget::set_slowdown(0);
            r
        };
        let (a, ca) = run(Some(100), 0);
        let (b, cb) = run(Some(100), 10);
        eprintln!(
            "nominal clock: {} / {} triangles, cut {} / {}, wall-cap checks {} / {}",
            a.triangles(),
            b.triangles(),
            ca.faces_cut,
            cb.faces_cut,
            ca.budget_wall_cuts,
            cb.budget_wall_cuts
        );
        assert!(
            ca.faces_cut > 0,
            "the budget must cut the refinement: {}",
            ca.report()
        );
        assert_eq!((ca.budget_wall_cuts, cb.budget_wall_cuts), (0, 0));
        assert_eq!((ca.faces_failed, a.open_edges()), (0, 0), "{}", ca.report());
        assert_eq!(a.indices, b.indices);
        let bits = |m: &Mesh| -> Vec<[u32; 3]> {
            m.positions.iter().map(|p| p.map(f32::to_bits)).collect()
        };
        assert_eq!(bits(&a), bits(&b));
        // control: the wall clock gives the slower machine a coarser mesh. On a busy shared test machine
        // both wall-clock runs can be cut at their first budget check and give the same coarsest mesh (seen on
        // linux-wsl: 22654 / 22654), so the control is tried up to 5 times with a growing pause.
        let mut pause = Duration::from_secs(1);
        let (w, ws) = loop {
            let (w, cw) = run(None, 0);
            let (ws, cws) = run(None, 10);
            eprintln!(
                "wall clock: {} / {} triangles, cut {} / {}",
                w.triangles(),
                ws.triangles(),
                cw.faces_cut,
                cws.faces_cut
            );
            if ws.triangles() < w.triangles() || pause > Duration::from_secs(8) {
                break (w, ws);
            }
            std::thread::sleep(pause);
            pause *= 2;
        };
        assert!(
            ws.triangles() < w.triangles(),
            "{} vs {}",
            ws.triangles(),
            w.triangles()
        );
    }
}
