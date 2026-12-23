//! 3D view preparation without STEP round trip: the board solid is
//! triangulated straight from its profile (earcut for the caps, analytic
//! normals on the walls), and the board + placed component meshes are written
//! as one instanced glTF scene (one mesh per distinct model, one node per
//! placement) so the renderer uploads each model once.

use crate::assembly::{BoardSpec, Placement};
use crate::brep::{arc_sweep, dedup, reverse, signed_area, Profile, Seg};
use crate::geom::Transform;
use crate::mesh::Mesh;
use std::collections::{BTreeMap, HashMap};

/// Default board colour (solder-mask green, linear RGB).
pub const BOARD_COLOR: [f32; 3] = [0.05, 0.30, 0.10];

/// Number of chords for an arc of radius `r` sweeping `|sweep|` radians so the
/// sagitta stays below `tol`.
pub fn arc_steps(r: f64, sweep: f64, tol: f64) -> usize {
    let tol = tol.max(1e-6);
    let step = if tol >= r {
        std::f64::consts::FRAC_PI_2
    } else {
        2.0 * (1.0 - tol / r).acos()
    };
    let step = step.clamp(1e-3, std::f64::consts::FRAC_PI_2);
    ((sweep.abs() / step).ceil() as usize).clamp(1, 512)
}

/// Sample one segment (start point inclusive, end exclusive). Returns points
/// and, for arcs, the centre and direction sense.
/// Arc centre and direction sense of a sampled segment.
type ArcInfo = Option<([f64; 2], bool)>;

fn sample_seg(sg: &Seg, en: [f64; 2], tol: f64) -> (Vec<[f64; 2]>, ArcInfo) {
    match *sg {
        Seg::Line { start } => (vec![start], None),
        Seg::Arc { start, center, ccw } => {
            let r = (start[0] - center[0]).hypot(start[1] - center[1]);
            let (a0, d) = arc_sweep(start, en, center, ccw);
            let n = arc_steps(r, d, tol);
            let mut v = vec![start];
            for k in 1..n {
                let a = a0 + d * k as f64 / n as f64;
                v.push([center[0] + r * a.cos(), center[1] + r * a.sin()]);
            }
            (v, Some((center, ccw)))
        }
    }
}

/// Orient loops like [`crate::brep::extrude`]: outer CCW, inner CW, zero-length segments removed.
fn normalised(loops: &[Profile]) -> Vec<Profile> {
    loops
        .iter()
        .map(dedup)
        .filter(|l| !l.is_empty())
        .enumerate()
        .map(|(i, l)| {
            if (i == 0) == (signed_area(&l) > 0.0) {
                l
            } else {
                reverse(&l)
            }
        })
        .collect()
}

/// Triangulate an extruded profile (outer loop + holes) between `z0` and `z1`
/// with chord tolerance `tol` (mm). Closed, consistently oriented (outward
/// normals); caps and walls share sample positions, so the mesh is watertight
/// in geometry (vertices are split at sharp edges for flat shading).
pub fn extrusion_mesh(loops: &[Profile], z0: f64, z1: f64, tol: f64) -> Mesh {
    let mut m = Mesh::default();
    extrusion_into(&mut m, loops, z0, z1, tol);
    m
}

/// [`extrusion_mesh`] appended to `m` (vertex colours `color` when given and
/// `m` carries colours for all its vertices).
pub fn extrusion_mesh_into(
    m: &mut Mesh,
    loops: &[Profile],
    z0: f64,
    z1: f64,
    tol: f64,
    color: Option<[f32; 3]>,
) {
    let start = m.positions.len();
    extrusion_into(m, loops, z0, z1, tol);
    if let Some(c) = color {
        if m.colors.len() == start {
            m.colors.resize(m.positions.len(), c);
        }
    }
}

/// Whether the caps of `loops` triangulate with the constrained Delaunay
/// path (simple loops, no duplicate points, no crossings at the sampling of
/// `tol`) – a validity check for generated profiles.
pub fn cdt_ok(loops: &[Profile], tol: f64) -> bool {
    let loops = normalised(loops);
    if loops.is_empty() {
        return false;
    }
    let mut pts: Vec<[f64; 2]> = vec![];
    let mut holes: Vec<u32> = vec![];
    for (li, l) in loops.iter().enumerate() {
        if li > 0 {
            holes.push(pts.len() as u32);
        }
        for i in 0..l.len() {
            pts.extend(sample_seg(&l[i], l[(i + 1) % l.len()].start(), tol).0);
        }
    }
    cdt_triangles(&pts, &holes).is_some()
}

fn extrusion_into(m: &mut Mesh, loops: &[Profile], z0: f64, z1: f64, tol: f64) {
    let loops = normalised(loops);
    if loops.is_empty() || z1 <= z0 {
        return;
    }
    let mut cap_pts: Vec<[f64; 2]> = vec![];
    let mut holes: Vec<u32> = vec![];
    for (li, l) in loops.iter().enumerate() {
        if li > 0 {
            holes.push(cap_pts.len() as u32);
        }
        let n = l.len();
        for i in 0..n {
            let en = l[(i + 1) % n].start();
            let (pts, arc) = sample_seg(&l[i], en, tol);
            cap_pts.extend_from_slice(&pts);
            // wall strip for this segment: pts + end point
            let mut strip = pts;
            strip.push(en);
            let normal_at = |p: [f64; 2], k: usize| -> [f32; 3] {
                match arc {
                    Some((c, ccw)) => {
                        let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                        let r = dx.hypot(dy).max(1e-12);
                        let s = if ccw { 1.0 } else { -1.0 };
                        [(s * dx / r) as f32, (s * dy / r) as f32, 0.0]
                    }
                    None => {
                        let (a, b) = (
                            strip[k.min(strip.len() - 2)],
                            strip[k.min(strip.len() - 2) + 1],
                        );
                        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                        let l = dx.hypot(dy).max(1e-12);
                        [(dy / l) as f32, (-dx / l) as f32, 0.0]
                    }
                }
            };
            let base = m.positions.len() as u32;
            for (k, p) in strip.iter().enumerate() {
                let nr = normal_at(*p, k);
                m.positions.push([p[0] as f32, p[1] as f32, z0 as f32]);
                m.normals.push(nr);
                m.positions.push([p[0] as f32, p[1] as f32, z1 as f32]);
                m.normals.push(nr);
            }
            for k in 0..strip.len() as u32 - 1 {
                let (a0, a1, b0, b1) = (
                    base + 2 * k,
                    base + 2 * k + 1,
                    base + 2 * k + 2,
                    base + 2 * k + 3,
                );
                m.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
            }
        }
    }
    // caps
    let tris = cap_triangles(&cap_pts, &holes);
    for (z, up) in [(z1, true), (z0, false)] {
        let base = m.positions.len() as u32;
        let nz = if up { 1.0 } else { -1.0 };
        for p in &cap_pts {
            m.positions.push([p[0] as f32, p[1] as f32, z as f32]);
            m.normals.push([0.0, 0.0, nz]);
        }
        for t in tris.chunks(3) {
            let (a, b, c) = (
                cap_pts[t[0] as usize],
                cap_pts[t[1] as usize],
                cap_pts[t[2] as usize],
            );
            let ccw = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0.0;
            if ccw == up {
                m.indices
                    .extend_from_slice(&[base + t[0], base + t[1], base + t[2]]);
            } else {
                m.indices
                    .extend_from_slice(&[base + t[0], base + t[2], base + t[1]]);
            }
        }
    }
}

/// Triangulate a polygon with holes given as one point list (`holes` = start
/// index of each hole ring). Constrained Delaunay (spade, O(n log n)) with
/// inside/outside by parity of crossed boundary edges; earcut is the fallback
/// when the CDT would have to change the input (duplicate points or crossing
/// boundaries – invalid outlines), since earcut never adds or merges points.
pub fn cap_triangles(pts: &[[f64; 2]], holes: &[u32]) -> Vec<u32> {
    if holes.is_empty() {
        if let Some(t) = convex_fan(pts) {
            return t;
        }
    }
    if let Some(t) = cdt_triangles(pts, holes) {
        return t;
    }
    let mut tris: Vec<u32> = vec![];
    earcut::Earcut::new().earcut(pts.iter().copied(), holes, &mut tris);
    tris
}

/// Fan triangulation of a strictly convex ring (no collinear or reflex
/// vertices, simple – total turning 2π); `None` otherwise. Fast path for the
/// many small convex profiles of the layer artwork (tracks, round pads, vias
/// need the CDT for their hole).
fn convex_fan(pts: &[[f64; 2]]) -> Option<Vec<u32>> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let mut sign = 0.0f64;
    let mut turn = 0.0f64;
    for i in 0..n {
        let (a, b, c) = (pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
        let (ux, uy, vx, vy) = (b[0] - a[0], b[1] - a[1], c[0] - b[0], c[1] - b[1]);
        let cr = ux * vy - uy * vx;
        let scale = (ux.hypot(uy) * vx.hypot(vy)).max(1e-300);
        if cr.abs() <= 1e-12 * scale {
            return None;
        }
        if sign == 0.0 {
            sign = cr.signum();
        } else if cr.signum() != sign {
            return None;
        }
        turn += cr.atan2(ux * vx + uy * vy);
    }
    if (turn.abs() - 2.0 * std::f64::consts::PI).abs() > 1e-6 {
        return None;
    }
    let mut out = Vec::with_capacity(3 * (n - 2));
    for i in 1..n as u32 - 1 {
        out.extend_from_slice(&[0, i, i + 1]);
    }
    Some(out)
}

fn cdt_triangles(pts: &[[f64; 2]], holes: &[u32]) -> Option<Vec<u32>> {
    use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};
    let mut starts: Vec<usize> = vec![0];
    starts.extend(holes.iter().map(|&h| h as usize));
    starts.push(pts.len());
    let mut edges = Vec::with_capacity(pts.len());
    for w in starts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b < a + 3 {
            return None;
        }
        for i in a..b {
            edges.push([i, if i + 1 == b { a } else { i + 1 }]);
        }
    }
    let verts: Vec<Point2<f64>> = pts.iter().map(|p| Point2::new(p[0], p[1])).collect();
    // vertices and constraints one by one in input order, not spade's bulk load: that inserts the vertices it
    // skipped by iterating a std hash set (seeded per process), so the triangle order changed run to run (Q-226)
    let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
    let mut at = Vec::with_capacity(verts.len());
    for v in verts {
        at.push(cdt.insert(v).ok()?);
    }
    if cdt.num_vertices() != pts.len() {
        return None;
    }
    for e in &edges {
        if cdt.try_add_constraint(at[e[0]], at[e[1]]).is_empty() {
            return None;
        }
    }
    if cdt.num_constraints() != edges.len() {
        return None;
    }
    // parity flood fill from the convex hull: crossing a constraint toggles inside/outside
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
                return None; // inconsistent parity: not a valid polygon with holes
            }
        }
    }
    let mut out = Vec::with_capacity(pts.len() * 3);
    for f in cdt.inner_faces() {
        if state[f.fix().index()] == 1 {
            out.extend(f.vertices().map(|v| v.fix().index() as u32));
        }
    }
    Some(out)
}

/// Mesh of the bare board (bottom z = 0, top z = thickness), painted with the
/// board colour.
pub fn board_mesh(board: &BoardSpec, tol: f64) -> Mesh {
    let mut m = extrusion_mesh(&board.loops(), 0.0, board.thickness, tol);
    let c = board.color.map_or(BOARD_COLOR, |c| c.map(|x| x as f32));
    m.paint(c);
    m
}

/// A node of an instanced scene.
#[derive(Clone, Debug)]
pub struct Instance {
    pub name: String,
    /// Index into the mesh list.
    pub mesh: usize,
    /// Mesh frame (mm) → board frame (mm).
    pub transform: Transform,
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// glTF column-major 4×4 matrix of a rigid transform.
pub fn gltf_matrix(t: &Transform) -> [f64; 16] {
    let r = &t.r;
    [
        r[0][0], r[1][0], r[2][0], 0.0, r[0][1], r[1][1], r[2][1], 0.0, r[0][2], r[1][2], r[2][2],
        0.0, t.t.x, t.t.y, t.t.z, 1.0,
    ]
}

fn fmt_num(x: f64) -> String {
    if x == 0.0 {
        "0".into()
    } else {
        format!("{x}")
    }
}

/// Write meshes + instances as one .glb. A root node scales mm → m; each
/// instance is a child node with its matrix. Meshes without instances are
/// still written (not referenced by a node).
pub fn write_scene_glb(meshes: &[Mesh], instances: &[Instance]) -> Vec<u8> {
    write_scene_glb_refs(&meshes.iter().collect::<Vec<_>>(), instances)
}

/// Triangle `t` of `m` is drawable: three distinct indices and a non-zero
/// area in the f32 positions that go into the file (exact test in f64 on the
/// f32 values). Zero-area slivers the face mesher keeps for watertightness
/// render as nothing and are dropped from the .glb.
fn drawable(m: &Mesh, t: &[u32]) -> bool {
    if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
        return false;
    }
    let p = |i: u32| m.positions[i as usize].map(|c| c as f64);
    let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
    let (u, v) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    n != [0.0; 3]
}

/// Index count written for `m`: the drawable triangles, or all of them when
/// none is drawable (an accessor must not be empty).
fn written_indices(m: &Mesh) -> (usize, bool) {
    let full = m.indices.len() / 3 * 3;
    let kept = m.indices.chunks_exact(3).filter(|t| drawable(m, t)).count() * 3;
    if kept == 0 || kept == full {
        (full, false)
    } else {
        (kept, true)
    }
}

/// [`write_scene_glb`] over borrowed meshes, into memory.
pub fn write_scene_glb_refs(meshes: &[&Mesh], instances: &[Instance]) -> Vec<u8> {
    let mut out = vec![];
    write_scene_glb_to(meshes, instances, &mut out).expect("writing to a Vec cannot fail");
    out
}

/// What [`write_scene_glb_to`] wrote.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GlbStats {
    /// Bytes written (whole .glb).
    pub bytes: u64,
    /// Zero-area / repeated-index triangles left out.
    pub dropped_triangles: usize,
}

/// [`write_scene_glb`] over borrowed meshes, streamed to `w`. Two passes: the
/// buffer layout (every attribute block is a multiple of 4 bytes, so no
/// padding inside the buffer) and the JSON first, then the binary chunk goes
/// to the sink through a small staging buffer – no copy of the scene in
/// memory. Degenerate triangles are dropped (see [`drawable`]); vertices stay.
pub fn write_scene_glb_to<W: std::io::Write>(
    meshes: &[&Mesh],
    instances: &[Instance],
    w: &mut W,
) -> std::io::Result<GlbStats> {
    let mut views = vec![];
    let mut accessors = vec![];
    let mut json_meshes = vec![];
    let mut off = 0usize;
    let mut push_view = |len: usize, target: u32, views: &mut Vec<String>| -> usize {
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len},"target":{target}}}"#
        ));
        off += len;
        views.len() - 1
    };
    // (positions, normals?, colours?, filter indices?) per mesh, in buffer order
    let mut blocks: Vec<(bool, bool, bool)> = vec![];
    let mut dropped = 0usize;
    // uniform mesh colours → materials 1.. (material 0: white, vertex colours)
    let mut materials: Vec<[f32; 3]> = vec![];
    for m in meshes {
        let nv = m.positions.len();
        let (lo, hi) = m.bbox().unwrap_or(([0.0; 3], [0.0; 3]));
        let pv = push_view(nv * 12, 34962, &mut views);
        accessors.push(format!(
            r#"{{"bufferView":{pv},"componentType":5126,"count":{nv},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
            lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
        ));
        let mut attrs = format!(r#""POSITION":{}"#, accessors.len() - 1);
        let has_n = m.normals.len() == nv;
        if has_n {
            let v = push_view(nv * 12, 34962, &mut views);
            accessors.push(format!(
                r#"{{"bufferView":{v},"componentType":5126,"count":{nv},"type":"VEC3"}}"#
            ));
            attrs += &format!(r#","NORMAL":{}"#, accessors.len() - 1);
        }
        let mut has_c = m.colors.len() == nv && nv > 0;
        // one colour for the whole mesh (most layers, single-colour models): a material instead of COLOR_0
        let mut material = 0usize;
        if has_c && m.colors.iter().all(|c| *c == m.colors[0]) {
            has_c = false;
            let c = m.colors[0];
            material = match materials.iter().position(|x| *x == c) {
                Some(i) => i + 1,
                None => {
                    materials.push(c);
                    materials.len()
                }
            };
        }
        if has_c {
            let v = push_view(nv * 12, 34962, &mut views);
            accessors.push(format!(
                r#"{{"bufferView":{v},"componentType":5126,"count":{nv},"type":"VEC3"}}"#
            ));
            attrs += &format!(r#","COLOR_0":{}"#, accessors.len() - 1);
        }
        let (ni, filter) = written_indices(m);
        dropped += (m.indices.len() - ni) / 3;
        let v = push_view(ni * 4, 34963, &mut views);
        accessors.push(format!(
            r#"{{"bufferView":{v},"componentType":5125,"count":{ni},"type":"SCALAR"}}"#
        ));
        json_meshes.push(format!(
            r#"{{"primitives":[{{"attributes":{{{attrs}}},"indices":{},"material":{material}}}]}}"#,
            accessors.len() - 1
        ));
        blocks.push((has_n, has_c, filter));
    }
    let bin_len = off;
    let mut nodes = vec![format!(
        r#"{{"name":"board_assembly","scale":[0.001,0.001,0.001],"children":[{}]}}"#,
        (1..=instances.len())
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    )];
    for ins in instances {
        if ins.transform.approx_eq(&Transform::IDENTITY, 1e-15) {
            nodes.push(format!(
                r#"{{"name":{},"mesh":{}}}"#,
                json_str(&ins.name),
                ins.mesh
            ));
        } else {
            let mat = gltf_matrix(&ins.transform)
                .iter()
                .map(|&x| fmt_num(x))
                .collect::<Vec<_>>()
                .join(",");
            nodes.push(format!(
                r#"{{"name":{},"mesh":{},"matrix":[{mat}]}}"#,
                json_str(&ins.name),
                ins.mesh
            ));
        }
    }
    let json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"tr-3d scene"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{}],"meshes":[{}],"materials":[{}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        nodes.join(","),
        json_meshes.join(","),
        std::iter::once([1.0f32; 3])
            .chain(materials.iter().copied())
            .map(|c| format!(
                r#"{{"pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},1],"metallicFactor":0.1,"roughnessFactor":0.7}},"doubleSided":false}}"#,
                fmt_num(c[0] as f64),
                fmt_num(c[1] as f64),
                fmt_num(c[2] as f64)
            ))
            .collect::<Vec<_>>()
            .join(","),
        bin_len,
        views.join(","),
        accessors.join(",")
    );
    let mut js = json.into_bytes();
    while !js.len().is_multiple_of(4) {
        js.push(b' ');
    }
    let total = 28 + js.len() + bin_len;
    if total > u32::MAX as usize {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(".glb of {total} bytes exceeds the 4 GiB container limit"),
        ));
    }
    let mut head = Vec::with_capacity(28 + js.len());
    head.extend_from_slice(b"glTF");
    head.extend_from_slice(&2u32.to_le_bytes());
    head.extend_from_slice(&(total as u32).to_le_bytes());
    head.extend_from_slice(&(js.len() as u32).to_le_bytes());
    head.extend_from_slice(b"JSON");
    head.extend_from_slice(&js);
    head.extend_from_slice(&(bin_len as u32).to_le_bytes());
    head.extend_from_slice(b"BIN\0");
    w.write_all(&head)?;
    drop(head);
    // staging buffer, flushed whenever it passes 1 MiB
    const STAGE: usize = 1 << 20;
    let mut buf: Vec<u8> = Vec::with_capacity(STAGE + 64);
    let mut written = 0usize;
    let mut flush = |buf: &mut Vec<u8>, w: &mut W, force: bool| -> std::io::Result<()> {
        if force || buf.len() >= STAGE {
            w.write_all(buf)?;
            written += buf.len();
            buf.clear();
        }
        Ok(())
    };
    for (m, &(has_n, has_c, filter)) in meshes.iter().zip(&blocks) {
        let mut attrs: Vec<&[[f32; 3]]> = vec![&m.positions];
        if has_n {
            attrs.push(&m.normals);
        }
        if has_c {
            attrs.push(&m.colors);
        }
        for a in attrs {
            for p in a {
                buf.extend_from_slice(&p[0].to_le_bytes());
                buf.extend_from_slice(&p[1].to_le_bytes());
                buf.extend_from_slice(&p[2].to_le_bytes());
                flush(&mut buf, w, false)?;
            }
        }
        for t in m.indices.chunks_exact(3) {
            if filter && !drawable(m, t) {
                continue;
            }
            for i in t {
                buf.extend_from_slice(&i.to_le_bytes());
            }
            flush(&mut buf, w, false)?;
        }
    }
    flush(&mut buf, w, true)?;
    debug_assert_eq!(written, bin_len);
    Ok(GlbStats {
        bytes: total as u64,
        dropped_triangles: dropped,
    })
}

/// Result of [`board_scene`].
#[derive(Debug, Default, Clone)]
pub struct SceneReport {
    pub meshes: usize,
    pub instances: usize,
    /// Triangles uploaded (each distinct mesh once).
    pub triangles_unique: usize,
    /// Triangles drawn (instances expanded).
    pub triangles_drawn: usize,
    /// Reference designators whose model mesh was not provided.
    pub missing: Vec<String>,
    /// Degenerate triangles left out of the .glb (counted in neither
    /// `triangles_unique` nor `triangles_drawn`).
    pub dropped_triangles: usize,
    /// Size of the written .glb.
    pub bytes: u64,
}

/// Board + placed component meshes (`models`: model key → mesh in the model
/// frame, mm – e.g. from [`crate::cache::MeshCache`]) as an instanced scene.
/// Placement semantics are exactly those of the STEP export
/// ([`Placement::transform`]), so the view and the exported file agree.
pub fn board_scene(
    board: &BoardSpec,
    placements: &[Placement],
    models: &BTreeMap<String, Mesh>,
    tol: f64,
) -> (Vec<u8>, SceneReport) {
    board_scene_with(board, placements, models, &[], tol)
}

/// [`board_scene`] plus extra meshes in the board frame (e.g. the layer
/// artwork of [`crate::layers::layer_art`]), one node each, named.
pub fn board_scene_with(
    board: &BoardSpec,
    placements: &[Placement],
    models: &BTreeMap<String, Mesh>,
    extra: &[(String, Mesh)],
    tol: f64,
) -> (Vec<u8>, SceneReport) {
    board_scene_lookup(board, placements, &|k: &str| models.get(k), extra, tol)
}

/// [`board_scene_with`] with the models found by a lookup (no map to build or clone).
pub fn board_scene_lookup<'m>(
    board: &BoardSpec,
    placements: &[Placement],
    models: &dyn Fn(&str) -> Option<&'m Mesh>,
    extra: &'m [(String, Mesh)],
    tol: f64,
) -> (Vec<u8>, SceneReport) {
    let mut out = vec![];
    let rep = board_scene_lookup_to(board, placements, models, extra, tol, &mut out)
        .expect("writing to a Vec cannot fail");
    (out, rep)
}

/// [`board_scene_lookup`] streamed to `w` (e.g. a buffered file): the scene
/// never exists in memory as one buffer.
pub fn board_scene_lookup_to<'m, W: std::io::Write>(
    board: &BoardSpec,
    placements: &[Placement],
    models: &dyn Fn(&str) -> Option<&'m Mesh>,
    extra: &'m [(String, Mesh)],
    tol: f64,
    w: &mut W,
) -> std::io::Result<SceneReport> {
    let mut rep = SceneReport::default();
    let bm = board_mesh(board, tol);
    let mut meshes: Vec<&Mesh> = vec![&bm];
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut inst = vec![Instance {
        name: board.name.clone(),
        mesh: 0,
        transform: Transform::IDENTITY,
    }];
    for (name, m) in extra {
        if m.indices.is_empty() {
            continue;
        }
        meshes.push(m);
        inst.push(Instance {
            name: name.clone(),
            mesh: meshes.len() - 1,
            transform: Transform::IDENTITY,
        });
    }
    for pl in placements {
        let Some(m) = models(&pl.model) else {
            rep.missing.push(pl.refdes.clone());
            continue;
        };
        let k = *index.entry(pl.model.as_str()).or_insert_with(|| {
            meshes.push(m);
            meshes.len() - 1
        });
        inst.push(Instance {
            name: pl.refdes.clone(),
            mesh: k,
            transform: pl.transform(board.thickness),
        });
    }
    // triangles as written (degenerate ones dropped), per mesh
    let tris: Vec<usize> = meshes.iter().map(|m| written_indices(m).0 / 3).collect();
    rep.meshes = meshes.len();
    rep.instances = inst.len();
    rep.triangles_unique = tris.iter().sum();
    rep.triangles_drawn = inst.iter().map(|i| tris[i.mesh]).sum();
    let st = write_scene_glb_to(&meshes, &inst, w)?;
    rep.dropped_triangles = st.dropped_triangles;
    rep.bytes = st.bytes;
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brep::{circle, extrusion_volume, rect, rounded_rect, slot};

    fn tri_mesh(pos: Vec<[f32; 3]>, idx: Vec<u32>) -> Mesh {
        Mesh {
            normals: vec![[0.0, 0.0, 1.0]; pos.len()],
            colors: vec![],
            positions: pos,
            indices: idx,
        }
    }

    #[test]
    fn degenerate_triangles_dropped_and_stream_matches_vec() {
        // 0-1-2 good, 0-1-3 collinear (zero area), 2-2-1 repeated index
        let m = tri_mesh(
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [2.0, 0.0, 0.0],
            ],
            vec![0, 1, 2, 0, 1, 3, 2, 2, 1],
        );
        // only degenerate triangles: kept (an accessor must not be empty)
        let d = tri_mesh(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            vec![0, 1, 2],
        );
        let inst = [
            Instance {
                name: "a".into(),
                mesh: 0,
                transform: Transform::IDENTITY,
            },
            Instance {
                name: "b".into(),
                mesh: 1,
                transform: Transform::IDENTITY,
            },
        ];
        let mut streamed = vec![];
        let st = write_scene_glb_to(&[&m, &d], &inst, &mut streamed).unwrap();
        assert_eq!(st.dropped_triangles, 2);
        assert_eq!(st.bytes as usize, streamed.len());
        assert_eq!(streamed, write_scene_glb_refs(&[&m, &d], &inst));
        let js = std::str::from_utf8(
            &streamed[20..20 + u32::from_le_bytes(streamed[12..16].try_into().unwrap()) as usize],
        )
        .unwrap();
        assert!(js.contains(r#""componentType":5125,"count":3,"#), "{js}");
        assert!(!js.contains(r#""count":9"#));
        // binary chunk length = declared
        let jl = u32::from_le_bytes(streamed[12..16].try_into().unwrap()) as usize;
        let bl = u32::from_le_bytes(streamed[20 + jl..24 + jl].try_into().unwrap()) as usize;
        assert_eq!(28 + jl + bl, streamed.len());
        // index block of mesh 0 = 0 1 2
        let i0 = 28 + jl + 4 * 12 * 2;
        let idx: Vec<u32> = streamed[i0..i0 + 12]
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        assert_eq!(idx, [0, 1, 2]);
    }

    #[test]
    fn stream_write_errors_are_reported() {
        struct Fail(usize);
        impl std::io::Write for Fail {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if self.0 < b.len() {
                    return Err(std::io::Error::other("disk full"));
                }
                self.0 -= b.len();
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let n = 300_000u32;
        let m = tri_mesh(
            (0..n).map(|i| [i as f32, (i % 7) as f32, 0.0]).collect(),
            (0..n - 2).flat_map(|i| [i, i + 1, i + 2]).collect(),
        );
        let inst = [Instance {
            name: "a".into(),
            mesh: 0,
            transform: Transform::IDENTITY,
        }];
        let full = write_scene_glb_refs(&[&m], &inst).len();
        assert!(write_scene_glb_to(&[&m], &inst, &mut Fail(full / 2)).is_err());
        assert!(write_scene_glb_to(&[&m], &inst, &mut Fail(full)).is_ok());
    }

    #[test]
    fn arc_steps_bounds_sagitta() {
        for &(r, tol) in &[(0.15, 0.01), (5.0, 0.01), (100.0, 0.05), (0.1, 1.0)] {
            let n = arc_steps(r, std::f64::consts::PI, tol);
            let step = std::f64::consts::PI / n as f64;
            assert!(
                r * (1.0 - (step / 2.0).cos()) <= tol + 1e-12,
                "r={r} tol={tol} n={n}"
            );
        }
    }

    #[test]
    fn extrusion_volume_matches() {
        let loops = vec![
            rounded_rect(0.0, 0.0, 50.0, 30.0, 3.0),
            circle([10.0, 10.0], 1.5),
            slot([20.0, 10.0], [30.0, 15.0], 2.0),
            reverse(&rect(35.0, 5.0, 45.0, 25.0)),
        ];
        let m = extrusion_mesh(&loops, 0.0, 1.6, 0.002);
        let exact = extrusion_volume(&loops, 1.6);
        assert!(
            (m.volume() - exact).abs() / exact < 2e-3,
            "{} vs {exact}",
            m.volume()
        );
        assert_eq!(m.normals.len(), m.positions.len());
    }

    #[test]
    fn cdt_and_earcut_agree_and_fallback() {
        let area = |pts: &[[f64; 2]], t: &[u32]| -> f64 {
            t.chunks(3)
                .map(|t| {
                    let (a, b, c) = (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]);
                    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
                })
                .sum()
        };
        // square 10×10 with two square holes 1×1 (CW)
        let pts = vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [2.0, 2.0],
            [2.0, 3.0],
            [3.0, 3.0],
            [3.0, 2.0],
            [6.0, 6.0],
            [6.0, 7.0],
            [7.0, 7.0],
            [7.0, 6.0],
        ];
        let holes = [4u32, 8];
        let t = cdt_triangles(&pts, &holes).expect("valid input uses the CDT");
        assert!((area(&pts, &t) - 98.0).abs() < 1e-9);
        let mut e = vec![];
        earcut::Earcut::new().earcut(pts.iter().copied(), &holes, &mut e);
        assert!((area(&pts, &e) - 98.0).abs() < 1e-9);
        // self-crossing ring → CDT refuses, earcut fallback still returns triangles
        let bow = [[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [0.0, 4.0]];
        assert!(cdt_triangles(&bow, &[]).is_none());
        assert!(!cap_triangles(&bow, &[]).is_empty());
    }
}
