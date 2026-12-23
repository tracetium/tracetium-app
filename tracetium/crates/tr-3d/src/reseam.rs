//! Move the parametric seam of periodic elementary surfaces out of faces.
//!
//! truck fails to mesh faces of cylinders/cones/spheres/tori whose boundary
//! crosses the surface's angle-0 meridian (typical of fillet faces written by
//! other kernels). Rotating a surface's reference direction about its own
//! axis does not change the surface as a point set, so we give each such face
//! a private copy of its surface whose seam sits in the largest angular gap of
//! the face boundary. Faces that contain a seam edge (full revolutions) are
//! left alone. The rewritten graph is only fed to the mesher, never exported.

use crate::geom::{v3, Transform, V3};
use crate::p21::{Param, Record, StepFile};
use crate::scene::placement;
use std::collections::HashSet;
use std::f64::consts::PI;

const PERIODIC: &[&str] = &[
    "CYLINDRICAL_SURFACE",
    "CONICAL_SURFACE",
    "SPHERICAL_SURFACE",
    "TOROIDAL_SURFACE",
];

fn refs(p: Option<&Param>) -> Vec<u64> {
    match p {
        Some(Param::List(l)) => l.iter().filter_map(|x| x.as_ref_id()).collect(),
        Some(Param::Ref(r)) => vec![*r],
        _ => vec![],
    }
}

fn point(f: &StepFile, id: u64) -> Option<V3> {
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

/// Representative interior points of an edge curve (arc midpoints, middle control points).
fn edge_samples(
    f: &StepFile,
    curve: u64,
    a: V3,
    b: V3,
    same_sense: bool,
    out: &mut Vec<V3>,
    depth: usize,
) {
    if depth > 4 {
        return;
    }
    let Some(r) = f.get(curve) else { return };
    if let Some(sc) = r.part("SURFACE_CURVE").or_else(|| r.part("SEAM_CURVE")) {
        if let Some(c3) = sc.params.get(1).and_then(|x| x.as_ref_id()) {
            edge_samples(f, c3, a, b, same_sense, out, depth + 1);
        }
        return;
    }
    if let Some(c) = r.part("CIRCLE").or_else(|| r.part("ELLIPSE")) {
        let fr = placement(f, c.params.get(1).and_then(|x| x.as_ref_id()).unwrap_or(0));
        let inv = fr.inverse();
        let ang = |p: V3| {
            let q = inv.apply(p);
            q.y.atan2(q.x)
        };
        let (s, e) = if same_sense { (a, b) } else { (b, a) };
        let (a0, a1) = (ang(s), ang(e));
        let mut d = a1 - a0;
        while d <= 1e-9 {
            d += 2.0 * PI;
        }
        let rad = (s - fr.t).len();
        for k in 1..4 {
            let t = a0 + d * k as f64 / 4.0;
            out.push(fr.apply(v3(rad * t.cos(), rad * t.sin(), inv.apply(s).z)));
        }
        return;
    }
    if let Some(bs) = r
        .part("B_SPLINE_CURVE_WITH_KNOTS")
        .or_else(|| r.part("B_SPLINE_CURVE"))
    {
        for id in refs(bs.params.get(2)) {
            if let Some(p) = point(f, id) {
                out.push(p);
            }
        }
    }
}

fn wrap(a: f64) -> f64 {
    let mut a = a % (2.0 * PI);
    if a < 0.0 {
        a += 2.0 * PI;
    }
    a
}

/// Largest angular gap (start angle, width) of a set of angles in [0, 2π).
fn largest_gap(mut angs: Vec<f64>) -> Option<(f64, f64)> {
    if angs.is_empty() {
        return None;
    }
    angs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut best = (
        angs[angs.len() - 1],
        angs[0] + 2.0 * PI - angs[angs.len() - 1],
    );
    for w in angs.windows(2) {
        if w[1] - w[0] > best.1 {
            best = (w[0], w[1] - w[0]);
        }
    }
    Some(best)
}

/// Return a copy of `f` with seams moved out of faces, plus the number of faces changed.
pub fn reseam(f: &StepFile) -> (StepFile, usize) {
    let mut out = f.clone();
    let mut next = f.max_id() + 1;
    let mut changed = 0;
    for (&fid, face) in &f.entities {
        let Some(fp) = face
            .part("ADVANCED_FACE")
            .or_else(|| face.part("FACE_SURFACE"))
        else {
            continue;
        };
        let Some(sid) = fp.params.get(2).and_then(|x| x.as_ref_id()) else {
            continue;
        };
        let Some(Record::Simple(surf)) = f.get(sid) else {
            continue;
        };
        if !PERIODIC.contains(&surf.name.as_str()) {
            continue;
        }
        let Some(pos) = surf.params.get(1).and_then(|x| x.as_ref_id()) else {
            continue;
        };
        let frame: Transform = placement(f, pos);
        let inv = frame.inverse();
        // gather boundary samples; detect seam edges (used twice in this face)
        let mut pts = vec![];
        let mut used = HashSet::new();
        let mut seam = false;
        for b in refs(fp.params.get(1)) {
            let Some(lp) = f
                .get(b)
                .and_then(|r| r.params().get(1))
                .and_then(|x| x.as_ref_id())
            else {
                continue;
            };
            let Some(lr) = f.get(lp) else { continue };
            if lr.is("VERTEX_LOOP") {
                seam = true; // poles / degenerate loops: leave alone
                continue;
            }
            for oe in refs(lr.params().get(1)) {
                let Some(ec) = f
                    .get(oe)
                    .and_then(|r| r.params().get(3))
                    .and_then(|x| x.as_ref_id())
                else {
                    continue;
                };
                if !used.insert(ec) {
                    seam = true;
                }
                let Some(e) = f.get(ec).and_then(|r| r.part("EDGE_CURVE")) else {
                    continue;
                };
                let (Some(a), Some(bb)) = (
                    e.params
                        .get(1)
                        .and_then(|x| x.as_ref_id())
                        .and_then(|v| point(f, v)),
                    e.params
                        .get(2)
                        .and_then(|x| x.as_ref_id())
                        .and_then(|v| point(f, v)),
                ) else {
                    continue;
                };
                if f.get(e.params.get(3).and_then(|x| x.as_ref_id()).unwrap_or(0))
                    .is_some_and(|c| c.is("SEAM_CURVE"))
                {
                    seam = true;
                }
                pts.push(a);
                pts.push(bb);
                let ss = e.params.get(4).and_then(|x| x.as_enum()) != Some("F");
                edge_samples(
                    f,
                    e.params.get(3).and_then(|x| x.as_ref_id()).unwrap_or(0),
                    a,
                    bb,
                    ss,
                    &mut pts,
                    0,
                );
            }
        }
        if seam || pts.is_empty() {
            continue;
        }
        let angs: Vec<f64> = pts
            .iter()
            .filter_map(|p| {
                let q = inv.apply(*p);
                (q.x.hypot(q.y) > 1e-9).then(|| wrap(q.y.atan2(q.x)))
            })
            .collect();
        let Some((g0, gw)) = largest_gap(angs) else {
            continue;
        };
        if gw < 1e-3 {
            continue;
        }
        // seam (angle 0) already well inside the gap?
        let rel0 = wrap(0.0 - g0);
        if rel0 > 0.1 * gw && rel0 < 0.9 * gw {
            continue;
        }
        let mid = g0 + gw * 0.5;
        let xd = frame.apply_vec(v3(mid.cos(), mid.sin(), 0.0));
        // new placement sharing location and axis
        let Some(Record::Simple(ap)) = f.get(pos) else {
            continue;
        };
        let mut ap = ap.clone();
        let dir_id = next;
        next += 1;
        out.entities.insert(
            dir_id,
            Record::simple(
                "DIRECTION",
                vec![
                    Param::Str(String::new()),
                    Param::List(vec![
                        Param::Real(xd.x),
                        Param::Real(xd.y),
                        Param::Real(xd.z),
                    ]),
                ],
            ),
        );
        if ap.params.len() < 4 {
            ap.params.resize(4, Param::Unset);
        }
        if matches!(ap.params[2], Param::Unset) {
            let z_id = next;
            next += 1;
            let z = frame.col(2);
            out.entities.insert(
                z_id,
                Record::simple(
                    "DIRECTION",
                    vec![
                        Param::Str(String::new()),
                        Param::List(vec![Param::Real(z.x), Param::Real(z.y), Param::Real(z.z)]),
                    ],
                ),
            );
            ap.params[2] = Param::Ref(z_id);
        }
        ap.params[3] = Param::Ref(dir_id);
        let ap_id = next;
        next += 1;
        out.entities.insert(ap_id, Record::Simple(ap));
        let mut ns = surf.clone();
        ns.params[1] = Param::Ref(ap_id);
        let ns_id = next;
        next += 1;
        out.entities.insert(ns_id, Record::Simple(ns));
        if let Some(rec) = out.entities.get_mut(&fid) {
            if let Some(p) = rec.part_mut("ADVANCED_FACE") {
                p.params[2] = Param::Ref(ns_id);
            } else if let Some(p) = rec.part_mut("FACE_SURFACE") {
                p.params[2] = Param::Ref(ns_id);
            }
        }
        changed += 1;
    }
    // circle edges: per-edge copy of the circle with angle 0 opposite the arc midpoint
    for (&eid, rec) in &f.entities {
        let Some(e) = rec.part("EDGE_CURVE") else {
            continue;
        };
        let (Some(va), Some(vb), Some(cid)) = (
            e.params.get(1).and_then(|x| x.as_ref_id()),
            e.params.get(2).and_then(|x| x.as_ref_id()),
            e.params.get(3).and_then(|x| x.as_ref_id()),
        ) else {
            continue;
        };
        if va == vb {
            continue; // full circle: seam vertex is legitimately on the curve
        }
        // follow SURFACE_CURVE to its 3D curve
        let mut cref = cid;
        let mut path = vec![];
        for _ in 0..3 {
            match f.get(cref) {
                Some(r) if r.is("SURFACE_CURVE") || r.is("SEAM_CURVE") => {
                    path.push(cref);
                    cref = r
                        .part("SURFACE_CURVE")
                        .or_else(|| r.part("SEAM_CURVE"))
                        .and_then(|p| p.params.get(1))
                        .and_then(|x| x.as_ref_id())
                        .unwrap_or(0);
                }
                _ => break,
            }
        }
        let Some(Record::Simple(circ)) = f.get(cref) else {
            continue;
        };
        if circ.name != "CIRCLE" {
            continue;
        }
        let (Some(a), Some(b)) = (point(f, va), point(f, vb)) else {
            continue;
        };
        let Some(pos) = circ.params.get(1).and_then(|x| x.as_ref_id()) else {
            continue;
        };
        let fr = placement(f, pos);
        let inv = fr.inverse();
        let ss = e.params.get(4).and_then(|x| x.as_enum()) != Some("F");
        let (st, en) = if ss { (a, b) } else { (b, a) };
        let ang = |p: V3| {
            let q = inv.apply(p);
            q.y.atan2(q.x)
        };
        let a0 = ang(st);
        let mut d = ang(en) - a0;
        while d <= 1e-9 {
            d += 2.0 * PI;
        }
        // already clear of angle 0?
        let rel = wrap(-a0);
        if rel > d + 0.05 && rel < 2.0 * PI - 0.05 {
            continue;
        }
        let mid = a0 + d * 0.5 + PI;
        let xd = fr.apply_vec(v3(mid.cos(), mid.sin(), 0.0));
        let Some(Record::Simple(ap)) = f.get(pos) else {
            continue;
        };
        let mut ap = ap.clone();
        if ap.params.len() < 4 {
            ap.params.resize(4, Param::Unset);
        }
        let dir_id = next;
        next += 1;
        out.entities.insert(
            dir_id,
            Record::simple(
                "DIRECTION",
                vec![
                    Param::Str(String::new()),
                    Param::List(vec![
                        Param::Real(xd.x),
                        Param::Real(xd.y),
                        Param::Real(xd.z),
                    ]),
                ],
            ),
        );
        if matches!(ap.params[2], Param::Unset) {
            let z = fr.col(2);
            out.entities.insert(
                next,
                Record::simple(
                    "DIRECTION",
                    vec![
                        Param::Str(String::new()),
                        Param::List(vec![Param::Real(z.x), Param::Real(z.y), Param::Real(z.z)]),
                    ],
                ),
            );
            ap.params[2] = Param::Ref(next);
            next += 1;
        }
        ap.params[3] = Param::Ref(dir_id);
        let ap_id = next;
        next += 1;
        out.entities.insert(ap_id, Record::Simple(ap));
        let mut nc = circ.clone();
        nc.params[1] = Param::Ref(ap_id);
        let nc_id = next;
        next += 1;
        out.entities.insert(nc_id, Record::Simple(nc));
        // re-point the innermost holder (edge or surface curve) at the copy
        let holder = path.last().copied().unwrap_or(eid);
        if path.is_empty() {
            if let Some(p) = out
                .entities
                .get_mut(&eid)
                .and_then(|r| r.part_mut("EDGE_CURVE"))
            {
                p.params[3] = Param::Ref(nc_id);
            }
        } else {
            // copy the surface-curve chain so other edges sharing it stay untouched
            let mut sc = out.entities.get(&holder).cloned().unwrap();
            if let Some(p) = sc.part_mut("SURFACE_CURVE").or(None) {
                p.params[1] = Param::Ref(nc_id);
            } else if let Some(p) = sc.part_mut("SEAM_CURVE") {
                p.params[1] = Param::Ref(nc_id);
            }
            let sc_id = next;
            next += 1;
            out.entities.insert(sc_id, sc);
            if let Some(p) = out
                .entities
                .get_mut(&eid)
                .and_then(|r| r.part_mut("EDGE_CURVE"))
            {
                p.params[3] = Param::Ref(sc_id);
            }
        }
        changed += 1;
    }
    (out, changed)
}
