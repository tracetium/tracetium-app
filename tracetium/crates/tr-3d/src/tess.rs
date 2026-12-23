//! Tessellated geometry (ISO 10303-42 ed. 4, used by AP242 files):
//! TESSELLATED_SOLID / TESSELLATED_SHELL containers with TRIANGULATED_FACE,
//! COMPLEX_TRIANGULATED_FACE (strips and fans), TRIANGULATED_SURFACE_SET and
//! COMPLEX_TRIANGULATED_SURFACE_SET over a COORDINATES_LIST. truck does not
//! read these; the triangles are already there, so tr-3d copies them.
//!
//! Index semantics: indices are 1-based. With a non-empty `pnindex` a
//! triangle index `k` selects `coordinates[pnindex[k]]`; otherwise it selects
//! `coordinates[k]` directly. Normals are indexed like points (`pnmax` of
//! them), or a single normal applies to the whole face, or none are given.

use crate::geom::{v3, Transform, V3};
use crate::mesh::Mesh;
use crate::p21::{Param, Record, StepFile};

/// Containers whose `items` are tessellated faces / surface sets.
pub const CONTAINERS: &[&str] = &["TESSELLATED_SOLID", "TESSELLATED_SHELL"];
/// Leaf entities carrying triangles.
pub const LEAVES: &[&str] = &[
    "TRIANGULATED_FACE",
    "COMPLEX_TRIANGULATED_FACE",
    "TRIANGULATED_SURFACE_SET",
    "COMPLEX_TRIANGULATED_SURFACE_SET",
];

fn kind(r: &Record) -> Option<&'static str> {
    CONTAINERS.iter().chain(LEAVES).copied().find(|n| r.is(n))
}

/// True for tessellated containers and leaves.
pub fn is_tessellated(f: &StepFile, id: u64) -> bool {
    f.get(id).and_then(kind).is_some()
}

/// The B-rep item a tessellated container or face claims to approximate
/// (`geometric_link` / `topological_link`), if any.
pub fn geometric_link(f: &StepFile, id: u64) -> Option<u64> {
    let r = f.get(id)?;
    let k = kind(r)?;
    let p = r.part(k)?;
    match k {
        "TESSELLATED_SOLID" | "TESSELLATED_SHELL" => p.params.get(2)?.as_ref_id(),
        "TRIANGULATED_FACE" | "COMPLEX_TRIANGULATED_FACE" => p.params.get(4)?.as_ref_id(),
        _ => None,
    }
}

/// Leaf ids referenced by a container (or the leaf itself).
pub fn leaves(f: &StepFile, id: u64) -> Vec<u64> {
    let Some(r) = f.get(id) else { return vec![] };
    match kind(r) {
        Some(k) if CONTAINERS.contains(&k) => match r.part(k).and_then(|p| p.params.get(1)) {
            Some(Param::List(l)) => l
                .iter()
                .filter_map(|x| x.as_ref_id())
                .filter(|&i| f.get(i).and_then(kind).is_some_and(|k| LEAVES.contains(&k)))
                .collect(),
            _ => vec![],
        },
        Some(_) => vec![id],
        None => vec![],
    }
}

fn reals3(p: &Param) -> Option<V3> {
    let l = p.as_list()?;
    Some(v3(
        l.first()?.as_f64()?,
        l.get(1)?.as_f64()?,
        l.get(2)?.as_f64()?,
    ))
}

fn list_v3(p: Option<&Param>) -> Vec<V3> {
    p.and_then(|p| p.as_list())
        .map(|l| l.iter().filter_map(reals3).collect())
        .unwrap_or_default()
}

fn ints(p: &Param) -> Vec<i64> {
    p.as_list()
        .map(|l| {
            l.iter()
                .filter_map(|x| x.as_f64())
                .map(|x| x as i64)
                .collect()
        })
        .unwrap_or_default()
}

fn int_lists(p: Option<&Param>) -> Vec<Vec<i64>> {
    p.and_then(|p| p.as_list())
        .map(|l| l.iter().map(ints).collect())
        .unwrap_or_default()
}

/// Triangles (1-based point indices) of strips and fans.
pub fn strips_and_fans(strips: &[Vec<i64>], fans: &[Vec<i64>]) -> Vec<[i64; 3]> {
    let mut out = vec![];
    for s in strips {
        for i in 2..s.len() {
            // alternate orientation: (a,b,c), (c,b,d), (c,d,e), …
            let t = if i % 2 == 0 {
                [s[i - 2], s[i - 1], s[i]]
            } else {
                [s[i], s[i - 1], s[i - 2]]
            };
            if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
                out.push(t);
            }
        }
    }
    for fan in fans {
        for i in 2..fan.len() {
            let t = [fan[0], fan[i - 1], fan[i]];
            if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
                out.push(t);
            }
        }
    }
    out
}

/// Mesh one leaf. Returns `None` if it is malformed (bad references or indices).
fn mesh_leaf(f: &StepFile, id: u64, t: &Transform, scale: f64) -> Option<Mesh> {
    let r = f.get(id)?;
    let k = kind(r)?;
    let p = r.part(k)?;
    let is_face = k.ends_with("FACE");
    let coords = f
        .get(p.params.get(1)?.as_ref_id()?)?
        .part("COORDINATES_LIST")?;
    let pts = list_v3(coords.params.get(2));
    let normals = list_v3(p.params.get(3));
    let off = if is_face { 5 } else { 4 }; // index of pnindex
    let pnindex = p.params.get(off).map(ints).unwrap_or_default();
    let tris: Vec<[i64; 3]> = if k.starts_with("COMPLEX") {
        strips_and_fans(
            &int_lists(p.params.get(off + 1)),
            &int_lists(p.params.get(off + 2)),
        )
    } else {
        int_lists(p.params.get(off + 1))
            .into_iter()
            .filter(|t| t.len() == 3)
            .map(|t| [t[0], t[1], t[2]])
            .collect()
    };
    let n_pts = if pnindex.is_empty() {
        pts.len()
    } else {
        pnindex.len()
    };
    let point = |k: i64| -> Option<V3> {
        if k < 1 || k as usize > n_pts {
            return None;
        }
        let ci = if pnindex.is_empty() {
            k
        } else {
            pnindex[k as usize - 1]
        };
        (ci >= 1)
            .then(|| pts.get(ci as usize - 1).copied())
            .flatten()
    };
    let mut m = Mesh::default();
    for tri in &tris {
        let ps = [point(tri[0])?, point(tri[1])?, point(tri[2])?].map(|q| t.apply(q * scale));
        let fnorm = (ps[1] - ps[0]).cross(ps[2] - ps[0]).norm();
        if fnorm.len() == 0.0 {
            continue;
        }
        let base = m.positions.len() as u32;
        for (j, q) in ps.iter().enumerate() {
            let n = match normals.len() {
                0 => fnorm,
                1 => t.apply_vec(normals[0]).norm(),
                _ => normals
                    .get(tri[j] as usize - 1)
                    .map_or(fnorm, |n| t.apply_vec(*n).norm()),
            };
            m.positions.push(q.arr().map(|x| x as f32));
            m.normals.push(n.arr().map(|x| x as f32));
        }
        m.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    Some(m)
}

/// Mesh a tessellated container or leaf. Returns (mesh, leaves, malformed leaves).
pub fn mesh_tessellated(f: &StepFile, id: u64, t: &Transform, scale: f64) -> (Mesh, usize, usize) {
    let ls = leaves(f, id);
    let mut m = Mesh::default();
    let mut bad = 0;
    for l in &ls {
        match mesh_leaf(f, *l, t, scale) {
            Some(lm) => m.append(&lm),
            None => bad += 1,
        }
    }
    (m, ls.len(), bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_orientation() {
        // quad 1-2-3-4 (CCW) as a strip 1,2,4,3 → two CCW triangles
        let t = strips_and_fans(&[vec![1, 2, 4, 3]], &[]);
        assert_eq!(t, vec![[1, 2, 4], [3, 4, 2]]);
        let t = strips_and_fans(&[], &[vec![1, 2, 3, 4]]);
        assert_eq!(t, vec![[1, 2, 3], [1, 3, 4]]);
        // degenerate triangles in strips are dropped
        assert!(strips_and_fans(&[vec![1, 2, 2, 3]], &[]).is_empty());
    }
}
