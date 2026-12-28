//! Own triangulation of faceted geometry (FACETED_BREP / POLY_LOOP faces),
//! which truck does not read. Ear clipping per planar polygon.

use crate::geom::{v3, Transform, V3};
use crate::mesh::Mesh;
use crate::p21::{Param, StepFile};

fn refs(p: Option<&Param>) -> Vec<u64> {
    match p {
        Some(Param::List(l)) => l.iter().filter_map(|x| x.as_ref_id()).collect(),
        Some(Param::Ref(r)) => vec![*r],
        _ => vec![],
    }
}

fn pt(f: &StepFile, id: u64) -> Option<V3> {
    let c = f
        .get(id)?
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

/// True if the shell's faces are bounded by POLY_LOOPs (faceted representation).
pub fn is_faceted(f: &StepFile, shell: u64) -> bool {
    let Some(sh) = f.get(shell) else { return false };
    let faces = refs(sh.params().get(1));
    faces.first().and_then(|&fc| f.get(fc)).is_some_and(|face| {
        refs(face.params().get(1)).iter().any(|&b| {
            f.get(b)
                .and_then(|r| r.params().get(1))
                .and_then(|x| x.as_ref_id())
                .and_then(|l| f.get(l))
                .is_some_and(|l| l.is("POLY_LOOP"))
        })
    })
}

/// Ear-clip a simple polygon given in 2D (counter-clockwise). Returns index triples.
pub fn ear_clip(p: &[[f64; 2]]) -> Vec<[usize; 3]> {
    ear_clip_cut(p).0
}

/// [`ear_clip`], also telling whether the rest of the polygon was closed
/// with a fan (own-mesher budget expired or self-intersecting input): the
/// fan covers every boundary edge once, but may overlap and hold collinear
/// triangles that the caller must keep for a closed mesh.
pub fn ear_clip_cut(p: &[[f64; 2]]) -> (Vec<[usize; 3]>, bool) {
    let n = p.len();
    if n < 3 {
        return (vec![], false);
    }
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = vec![];
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        // O(n²) per ear in the worst case: stop at the own-mesher budget and
        // close the rest with a fan (keeps the boundary, may overlap)
        if guard % 64 == 0 && crate::uvfix::budget::expired() {
            crate::uvfix::budget::note_cut();
            break;
        }
        let m = idx.len();
        let mut clipped = false;
        // pick the ear with the shortest closing diagonal (gives zipper-like
        // strips instead of long fans); first ear only for very large polygons
        let best_mode = m <= 1500;
        let mut best: Option<(usize, f64)> = None;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (p[ia], p[ib], p[ic]);
            if cross(a, b, c) <= 1e-14 {
                continue; // reflex or degenerate
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let q = p[j];
                let same = |r: [f64; 2]| (r[0] - q[0]).abs() < 1e-12 && (r[1] - q[1]).abs() < 1e-12;
                if same(a) || same(b) || same(c) {
                    return false; // duplicated bridge vertex
                }
                cross(a, b, q) >= 0.0 && cross(b, c, q) >= 0.0 && cross(c, a, q) >= 0.0
            });
            if !inside {
                let diag = (a[0] - c[0]).powi(2) + (a[1] - c[1]).powi(2);
                if best.is_none_or(|(_, d)| diag < d) {
                    best = Some((i, diag));
                }
                if !best_mode {
                    break;
                }
            }
        }
        if let Some((i, _)) = best {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            out.push([ia, ib, ic]);
            idx.remove(i);
            clipped = true;
        }
        if !clipped {
            break; // self-intersecting input: fall back to a fan below
        }
    }
    let fan = idx.len() > 3;
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    } else if idx.len() > 3 {
        for k in 1..idx.len() - 1 {
            out.push([idx[0], idx[k], idx[k + 1]]);
        }
    }
    (out, fan)
}

/// Triangulate a faceted shell. Returns (mesh, faces, failed faces).
pub fn mesh_faceted(f: &StepFile, shell: u64, t: &Transform, scale: f64) -> (Mesh, usize, usize) {
    let mut m = Mesh::default();
    let Some(sh) = f.get(shell) else {
        return (m, 0, 0);
    };
    let faces = refs(sh.params().get(1));
    let mut failed = 0;
    for (i, &fc) in faces.iter().enumerate() {
        let Some(face) = f.get(fc) else {
            failed += 1;
            continue;
        };
        let bounds = refs(face.params().get(1));
        // every bound: POLY_LOOP points (world frame, mm), reversed for orientation .F.
        let mut loops: Vec<(bool, Vec<V3>)> = vec![];
        let mut ok = !bounds.is_empty();
        for &b in &bounds {
            let Some(br) = f.get(b) else {
                ok = false;
                break;
            };
            let flag = br.params().get(2).and_then(|x| x.as_enum()) != Some("F");
            let Some(lp) = br
                .params()
                .get(1)
                .and_then(|x| x.as_ref_id())
                .and_then(|l| f.get(l))
                .filter(|l| l.is("POLY_LOOP"))
            else {
                ok = false;
                break;
            };
            let mut pts: Vec<V3> = refs(lp.params().get(1))
                .into_iter()
                .filter_map(|i| pt(f, i))
                .map(|p| t.apply(p * scale))
                .collect();
            if !flag {
                pts.reverse();
            }
            if pts.len() < 3 {
                ok = false;
                break;
            }
            loops.push((br.is("FACE_OUTER_BOUND"), pts));
        }
        if !ok {
            failed += 1;
            continue;
        }
        let newell = |pts: &[V3]| {
            let mut n = V3::default();
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                n = n + v3(
                    (a.y - b.y) * (a.z + b.z),
                    (a.z - b.z) * (a.x + b.x),
                    (a.x - b.x) * (a.y + b.y),
                );
            }
            n
        };
        // outer loop: the FACE_OUTER_BOUND, else the one with the largest area
        let outer = loops.iter().position(|l| l.0).unwrap_or_else(|| {
            (0..loops.len())
                .max_by(|&a, &b| {
                    newell(&loops[a].1)
                        .len()
                        .total_cmp(&newell(&loops[b].1).len())
                })
                .unwrap_or(0)
        });
        loops.swap(0, outer);
        let nrm = newell(&loops[0].1).norm();
        if nrm.len() == 0.0 {
            failed += 1;
            continue;
        }
        let u = crate::geom::any_perp(nrm);
        let w = nrm.cross(u);
        let base = m.positions.len() as u32;
        let mut p2: Vec<[f64; 2]> = vec![];
        let mut holes: Vec<u32> = vec![];
        for (k, (_, pts)) in loops.iter().enumerate() {
            if k > 0 {
                holes.push(p2.len() as u32);
            }
            for p in pts {
                p2.push([p.dot(u), p.dot(w)]);
                m.positions.push([p.x as f32, p.y as f32, p.z as f32]);
                m.normals.push([nrm.x as f32, nrm.y as f32, nrm.z as f32]);
            }
        }
        let tris: Vec<[usize; 3]> = if loops.len() == 1 {
            ear_clip(&p2)
        } else {
            crate::view::cap_triangles(&p2, &holes)
                .chunks(3)
                .map(|c| [c[0] as usize, c[1] as usize, c[2] as usize])
                .collect()
        };
        for tri in tris {
            let (a, b, c) = (p2[tri[0]], p2[tri[1]], p2[tri[2]]);
            let ccw = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) >= 0.0;
            let tri = if ccw { tri } else { [tri[0], tri[2], tri[1]] };
            m.indices.extend(tri.iter().map(|&i| base + i as u32));
        }
        m.colors
            .resize(m.positions.len(), crate::mesh::face_mark(Some(i)));
    }
    (m, faces.len(), failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ear_clip_concave() {
        // L shape, CCW
        let p = [
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [0.0, 2.0],
        ];
        let t = ear_clip(&p);
        assert_eq!(t.len(), 4);
        let area: f64 = t
            .iter()
            .map(|&[a, b, c]| {
                ((p[b][0] - p[a][0]) * (p[c][1] - p[a][1])
                    - (p[b][1] - p[a][1]) * (p[c][0] - p[a][0]))
                    / 2.0
            })
            .sum();
        assert!((area - 3.0).abs() < 1e-12);
    }

    #[test]
    fn ear_clip_bridged_hole() {
        // 4x4 square with a 2x2 hole bridged from (3,1) to (4,0)
        let p = [
            [0.0, 0.0],
            [4.0, 0.0],
            [3.0, 1.0],
            [1.0, 1.0],
            [1.0, 3.0],
            [3.0, 3.0],
            [3.0, 1.0],
            [4.0, 0.0],
            [4.0, 4.0],
            [0.0, 4.0],
        ];
        let t = ear_clip(&p);
        let area: f64 = t
            .iter()
            .map(|&[a, b, c]| {
                ((p[b][0] - p[a][0]) * (p[c][1] - p[a][1])
                    - (p[b][1] - p[a][1]) * (p[c][0] - p[a][0]))
                    / 2.0
            })
            .sum();
        assert!((area - 12.0).abs() < 1e-9, "{area}");
        assert!(t
            .iter()
            .all(|&[a, b, c]| ((p[b][0] - p[a][0]) * (p[c][1] - p[a][1])
                - (p[b][1] - p[a][1]) * (p[c][0] - p[a][0]))
                >= -1e-12));
    }
}
