//! Length units of STEP representation contexts. Every representation has
//! its own context; an assembly may mix millimetre and inch parts, so
//! geometry and placements are converted to millimetres per representation.

use crate::p21::{Param, Record, StepFile};

fn si_prefix(p: Option<&str>) -> Option<f64> {
    Some(match p {
        None => 1000.0,
        Some("KILO") => 1e6,
        Some("DECI") => 100.0,
        Some("CENTI") => 10.0,
        Some("MILLI") => 1.0,
        Some("MICRO") => 1e-3,
        Some("NANO") => 1e-6,
        _ => return None,
    })
}

/// Millimetres per unit for a LENGTH_UNIT entity (SI with prefix, or a
/// CONVERSION_BASED_UNIT through its conversion factor; INCH/FOOT by name if
/// the factor is unreadable).
pub fn unit_mm(f: &StepFile, id: u64) -> Option<f64> {
    unit_mm_depth(f, id, 0)
}

fn unit_mm_depth(f: &StepFile, id: u64, depth: usize) -> Option<f64> {
    if depth > 8 {
        return None;
    }
    let r = f.get(id)?;
    if !r.is("LENGTH_UNIT") {
        return None;
    }
    if let Some(si) = r.part("SI_UNIT") {
        return si_prefix(si.params.first().and_then(|p| p.as_enum()));
    }
    let cbu = r.part("CONVERSION_BASED_UNIT")?;
    let by_factor = cbu
        .params
        .get(1)
        .and_then(|p| p.as_ref_id())
        .and_then(|m| f.get(m))
        .and_then(|m| {
            let mw = m
                .part("LENGTH_MEASURE_WITH_UNIT")
                .or_else(|| m.part("MEASURE_WITH_UNIT"))
                .or(match m {
                    Record::Simple(p) => Some(p),
                    _ => None,
                })?;
            let v = mw.params.first()?.as_f64()?;
            let base = unit_mm_depth(f, mw.params.get(1)?.as_ref_id()?, depth + 1)?;
            (v > 0.0).then_some(v * base)
        });
    by_factor.or_else(|| {
        match cbu
            .params
            .first()
            .and_then(|p| p.as_str())?
            .to_ascii_uppercase()
            .as_str()
        {
            "INCH" => Some(25.4),
            "FOOT" => Some(304.8),
            "MIL" | "THOU" => Some(0.0254),
            _ => None,
        }
    })
}

/// Length unit (mm per unit) of a representation context.
pub fn context_unit_mm(f: &StepFile, ctx: u64) -> Option<f64> {
    let g = f.get(ctx)?.part("GLOBAL_UNIT_ASSIGNED_CONTEXT")?;
    match g.params.first()? {
        Param::List(l) => l
            .iter()
            .filter_map(|p| p.as_ref_id())
            .find_map(|u| unit_mm(f, u)),
        _ => None,
    }
}

/// Length unit (mm per unit) of a representation (via its context).
pub fn rep_unit_mm(f: &StepFile, rep: u64) -> Option<f64> {
    let r = f.get(rep)?;
    let p = match r {
        Record::Simple(p) => p,
        Record::Complex(_) => r.part("REPRESENTATION")?,
    };
    context_unit_mm(f, p.params.get(2)?.as_ref_id()?)
}

/// Length unit of the first length unit in the file (file default).
pub fn file_unit_mm(f: &StepFile) -> Option<f64> {
    f.entities
        .iter()
        .find(|(_, r)| r.is("LENGTH_UNIT"))
        .and_then(|(id, _)| unit_mm(f, *id))
}

// ---------------------------------------------------------------------------
// Plane angle units

/// Radians per unit for a PLANE_ANGLE_UNIT entity (SI radian, or a
/// CONVERSION_BASED_UNIT through its factor; 'DEGREE' by name if the factor is
/// unreadable).
pub fn angle_unit_rad(f: &StepFile, id: u64) -> Option<f64> {
    angle_unit_rad_d(f, id, 0)
}

fn angle_unit_rad_d(f: &StepFile, id: u64, depth: usize) -> Option<f64> {
    if depth > 8 {
        return None;
    }
    let r = f.get(id)?;
    if !r.is("PLANE_ANGLE_UNIT") {
        return None;
    }
    if r.part("SI_UNIT").is_some() {
        return Some(1.0);
    }
    let cbu = r.part("CONVERSION_BASED_UNIT")?;
    let by_factor = cbu
        .params
        .get(1)
        .and_then(|p| p.as_ref_id())
        .and_then(|m| f.get(m))
        .and_then(|m| {
            let mw = m
                .part("PLANE_ANGLE_MEASURE_WITH_UNIT")
                .or_else(|| m.part("MEASURE_WITH_UNIT"))
                .or(match m {
                    Record::Simple(p) => Some(p),
                    _ => None,
                })?;
            let v = mw.params.first()?.as_f64()?;
            let base = angle_unit_rad_d(f, mw.params.get(1)?.as_ref_id()?, depth + 1)?;
            (v > 0.0).then_some(v * base)
        });
    by_factor.or_else(|| {
        match cbu
            .params
            .first()
            .and_then(|p| p.as_str())?
            .to_ascii_uppercase()
            .as_str()
        {
            "DEGREE" | "DEGREES" => Some(std::f64::consts::PI / 180.0),
            "GRAD" | "GON" => Some(std::f64::consts::PI / 200.0),
            _ => None,
        }
    })
}

/// (unit id, radians per unit) of a context's plane angle unit.
fn context_angle(f: &StepFile, ctx: u64) -> Option<(u64, f64)> {
    let g = f.get(ctx)?.part("GLOBAL_UNIT_ASSIGNED_CONTEXT")?;
    g.params
        .first()?
        .as_list()?
        .iter()
        .filter_map(|p| p.as_ref_id())
        .find_map(|u| angle_unit_rad(f, u).map(|k| (u, k)))
}

/// Which parameters of a surface are angles: (u, v). Looks through trimmed /
/// bounded / offset wrappers.
fn angular_params(f: &StepFile, id: u64, depth: usize) -> (bool, bool) {
    let Some(r) = f.get(id) else {
        return (false, false);
    };
    if depth < 8 {
        for w in [
            "RECTANGULAR_TRIMMED_SURFACE",
            "CURVE_BOUNDED_SURFACE",
            "OFFSET_SURFACE",
        ] {
            if let Some(p) = r.part(w) {
                let i = usize::from(matches!(r, Record::Simple(_)));
                if let Some(b) = p.params.get(i).and_then(|x| x.as_ref_id()) {
                    return angular_params(f, b, depth + 1);
                }
            }
        }
    }
    if r.is("CYLINDRICAL_SURFACE") || r.is("CONICAL_SURFACE") || r.is("SURFACE_OF_REVOLUTION") {
        (true, false)
    } else if r.is("SPHERICAL_SURFACE")
        || r.is("TOROIDAL_SURFACE")
        || r.is("DEGENERATE_TOROIDAL_SURFACE")
    {
        (true, true)
    } else {
        (false, false)
    }
}

fn scale_real(p: &mut Param, s: f64) {
    match p {
        Param::Real(x) => *x *= s,
        Param::Int(i) => *p = Param::Real(*i as f64 * s),
        Param::Typed(_, v) => scale_real(v, s),
        _ => {}
    }
}

/// A parameter-space conic after the scale `diag(sx, sy)`.
struct ConicFix {
    /// Semi-axes along the new X / Y.
    a: f64,
    b: f64,
    /// New X direction when the conic had to be re-fitted (turned conic,
    /// non-uniform scale); `None`: the scaled placement direction is right.
    x: Option<[f64; 2]>,
    /// Parameter shift t' = t + phase (radians) of a re-fitted conic.
    phase: f64,
}

/// CIRCLE / ELLIPSE `id` (2D) under `diag(sx, sy)`: c + a cos t X + b sin t Y
/// ↦ S c + M (cos t, sin t), M = S [a X, b Y]. Axis-parallel or uniform: the
/// same placement with semi-axes a |S X|, b |S Y|. Otherwise the affine image
/// is still an ellipse: M = R(ψ) diag(σ1, σ2) R(θ) (closed-form 2 × 2 SVD), so
/// X' = (cos ψ, sin ψ), semi-axes σ1, σ2 and t' = t + θ.
fn conic_rescale(src: &StepFile, id: u64, sx: f64, sy: f64) -> Option<ConicFix> {
    let r = src.get(id)?;
    let Record::Simple(q) = r else { return None };
    let (a, b) = match q.name.as_str() {
        "CIRCLE" => (q.params.get(2)?.as_f64()?, q.params.get(2)?.as_f64()?),
        "ELLIPSE" => (q.params.get(2)?.as_f64()?, q.params.get(3)?.as_f64()?),
        _ => return None,
    };
    let pl = src
        .get(q.params.get(1)?.as_ref_id()?)?
        .part("AXIS2_PLACEMENT_2D")?;
    let x = match pl.params.get(2).and_then(|x| x.as_ref_id()) {
        Some(d) => {
            let v: Vec<f64> = src
                .get(d)?
                .params()
                .get(1)?
                .as_list()?
                .iter()
                .filter_map(|v| v.as_f64())
                .collect();
            (v.len() == 2).then_some([v[0], v[1]])?
        }
        None => [1.0, 0.0],
    };
    let l = (x[0] * x[0] + x[1] * x[1]).sqrt();
    if l.is_nan() || l <= 0.0 {
        return None;
    }
    let x = [x[0] / l, x[1] / l];
    let y = [-x[1], x[0]];
    let uniform = (sx - sy).abs() <= 1e-15 * sx.abs().max(sy.abs());
    if uniform || x[0].abs() < 1e-12 || x[1].abs() < 1e-12 {
        let ka = ((x[0] * sx).powi(2) + (x[1] * sy).powi(2)).sqrt();
        let kb = ((y[0] * sx).powi(2) + (y[1] * sy).powi(2)).sqrt();
        return Some(ConicFix {
            a: a * ka,
            b: b * kb,
            x: None,
            phase: 0.0,
        });
    }
    if sx <= 0.0 || sy <= 0.0 {
        return None;
    }
    // M columns: S a X, S b Y
    let (m00, m10, m01, m11) = (sx * a * x[0], sy * a * x[1], sx * b * y[0], sy * b * y[1]);
    let (e, f, g, h) = (
        (m00 + m11) / 2.0,
        (m00 - m11) / 2.0,
        (m10 + m01) / 2.0,
        (m10 - m01) / 2.0,
    );
    let (qq, rr) = (e.hypot(h), f.hypot(g));
    let (a1, a2) = (g.atan2(f), h.atan2(e));
    let (theta, psi) = ((a2 - a1) / 2.0, (a2 + a1) / 2.0);
    Some(ConicFix {
        a: qq + rr,
        b: qq - rr,
        x: Some([psi.cos(), psi.sin()]),
        phase: theta,
    })
}

/// Report of [`rescale_angles`].
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct AngleReport {
    /// Contexts whose angle unit was replaced.
    pub contexts: usize,
    /// Angle-valued attributes / parameter-space curves converted.
    pub converted: usize,
    /// Parameter-space circles / ellipses that stay approximate: a
    /// non-uniform scale of a conic whose axes are not parallel to the
    /// parameter axes (axis-parallel conics become exact ellipses / circles).
    pub approximate: usize,
}

/// Multiply every plane-angle value in the geometry of the representations
/// whose context is a key of `factors` by its factor and give those contexts
/// the plane angle unit `new_unit` creates (called once). Converted:
/// CONICAL_SURFACE semi-angles, PARAMETER_VALUE trims of TRIMMED_CURVEs on
/// circles / ellipses, angular parameter bounds of RECTANGULAR_TRIMMED_SURFACEs,
/// and the angular coordinates of PCURVE parameter-space curves on cylinders,
/// cones, spheres, tori and surfaces of revolution (the 2D subgraph is copied
/// before scaling, so shared points stay intact). Parameter-space conics stay
/// exact: axis-parallel ones get scaled semi-axes, turned ones are re-fitted
/// ([`conic_rescale`]) and the trims on them shifted by the new phase.
pub fn rescale_angles(
    src: &StepFile,
    factors: &std::collections::HashMap<u64, f64>,
    new_unit: impl FnOnce(&mut StepFile) -> u64,
) -> (StepFile, AngleReport) {
    use std::collections::HashSet;
    let mut f = src.clone();
    let mut rep = AngleReport::default();
    if factors.is_empty() {
        return (f, rep);
    }
    let rep_parts = |r: &Record| -> Option<(Vec<u64>, u64)> {
        let p = match r {
            Record::Simple(p)
                if p.name.ends_with("REPRESENTATION")
                    && p.name != "DEFINITIONAL_REPRESENTATION" =>
            {
                p
            }
            Record::Complex(_) => r.part("REPRESENTATION")?,
            _ => return None,
        };
        let items = p
            .params
            .get(1)?
            .as_list()?
            .iter()
            .filter_map(|x| x.as_ref_id())
            .collect();
        Some((items, p.params.get(2)?.as_ref_id()?))
    };
    // entity → factor, from the representations' items (not into other representations / maps)
    let mut factor_of: std::collections::HashMap<u64, (f64, f64)> = Default::default();
    for r in src.entities.values() {
        let Some((items, ctx)) = rep_parts(r) else {
            continue;
        };
        let Some(&k) = factors.get(&ctx) else {
            continue;
        };
        let mut stack = items;
        while let Some(id) = stack.pop() {
            if factor_of.contains_key(&id) {
                continue;
            }
            let Some(e) = src.get(id) else { continue };
            if rep_parts(e).is_some()
                || e.is("REPRESENTATION_MAP")
                || e.part("GLOBAL_UNIT_ASSIGNED_CONTEXT").is_some()
            {
                continue;
            }
            factor_of.insert(id, (k, context_angle(src, ctx).map_or(1.0, |x| x.1)));
            if let Some(m) = e.part("MAPPED_ITEM") {
                // the mapped representation has its own context; only the target placement is ours
                if let Some(t) = m.params.get(2).and_then(|x| x.as_ref_id()) {
                    stack.push(t);
                }
                continue;
            }
            e.for_each_ref(&mut |x| stack.push(x));
        }
    }
    let mut next = src.max_id() + 1;
    let mut added: Vec<(u64, Record)> = vec![];
    let mut pcurves = vec![];
    // in id order (Q-226): the new records get their ids here, and a hash order made them differ run to run
    let mut converted: Vec<(u64, f64)> = factor_of.iter().map(|(&id, &(k, _))| (id, k)).collect();
    converted.sort_unstable_by_key(|c| c.0);
    for (id, k) in converted {
        let Some(r) = f.entities.get_mut(&id) else {
            continue;
        };
        let Record::Simple(p) = r else { continue };
        match p.name.as_str() {
            "CONICAL_SURFACE" => {
                if let Some(a) = p.params.get_mut(3) {
                    scale_real(a, k);
                    rep.converted += 1;
                }
            }
            "TRIMMED_CURVE" => {
                // 3D conics only: trims of parameter-space (2D) conics are converted in the PCURVE copies below
                let on_conic = p
                    .params
                    .get(1)
                    .and_then(|x| x.as_ref_id())
                    .and_then(|b| src.get(b))
                    .is_some_and(|b| {
                        (b.is("CIRCLE") || b.is("ELLIPSE"))
                            && !b
                                .params()
                                .get(1)
                                .and_then(|x| x.as_ref_id())
                                .and_then(|pl| src.get(pl))
                                .is_some_and(|pl| pl.is("AXIS2_PLACEMENT_2D"))
                    });
                if on_conic {
                    for i in [2, 3] {
                        if let Some(Param::List(l)) = p.params.get_mut(i) {
                            for x in l.iter_mut() {
                                if matches!(x, Param::Typed(n, _) if n == "PARAMETER_VALUE") {
                                    scale_real(x, k);
                                    rep.converted += 1;
                                }
                            }
                        }
                    }
                }
            }
            "RECTANGULAR_TRIMMED_SURFACE" => {
                let (su, sv) = p
                    .params
                    .get(1)
                    .and_then(|x| x.as_ref_id())
                    .map_or((false, false), |b| angular_params(src, b, 0));
                for (i, on) in [(2, su), (3, su), (4, sv), (5, sv)] {
                    if on {
                        if let Some(x) = p.params.get_mut(i) {
                            scale_real(x, k);
                            rep.converted += 1;
                        }
                    }
                }
            }
            "PCURVE" => pcurves.push((id, k, factor_of[&id].1)),
            _ => {}
        }
    }
    pcurves.sort_by_key(|x| x.0);
    for (id, k, u_old) in pcurves {
        let Some(p) = src.get(id).map(|r| r.params().to_vec()) else {
            continue;
        };
        let (su, sv) = p
            .get(1)
            .and_then(|x| x.as_ref_id())
            .map_or((false, false), |b| angular_params(src, b, 0));
        if !su && !sv {
            continue;
        }
        let Some(dr) = p.get(2).and_then(|x| x.as_ref_id()) else {
            continue;
        };
        let Some(drr) = src.get(dr) else { continue };
        let sx = if su { k } else { 1.0 };
        let sy = if sv { k } else { 1.0 };
        // copy the 2D subgraph below the definitional representation's items
        let items: Vec<u64> = drr
            .params()
            .get(1)
            .and_then(|x| x.as_list())
            .map(|l| l.iter().filter_map(|x| x.as_ref_id()).collect())
            .unwrap_or_default();
        let mut map: std::collections::HashMap<u64, u64> = Default::default();
        let mut order = vec![];
        let mut stack = items.clone();
        let mut seen = HashSet::new();
        while let Some(x) = stack.pop() {
            if !seen.insert(x) {
                continue;
            }
            let Some(e) = src.get(x) else { continue };
            map.insert(x, next);
            next += 1;
            order.push(x);
            e.for_each_ref(&mut |y| stack.push(y));
        }
        let conic_fix: std::collections::HashMap<u64, ConicFix> = order
            .iter()
            .filter_map(|&x| Some((x, conic_rescale(src, x, sx, sy)?)))
            .collect();
        for x in order {
            let mut e = src.get(x).cloned().unwrap();
            match &mut e {
                Record::Simple(q) if q.name == "CARTESIAN_POINT" => {
                    if let Some(Param::List(c)) = q.params.get_mut(1) {
                        if let Some(v) = c.get_mut(0) {
                            scale_real(v, sx);
                        }
                        if let Some(v) = c.get_mut(1) {
                            scale_real(v, sy);
                        }
                    }
                }
                Record::Simple(q) if q.name == "VECTOR" => {
                    // VECTOR(dir, magnitude) → a fresh direction and magnitude
                    let d =
                        q.params
                            .get(1)
                            .and_then(|x| x.as_ref_id())
                            .and_then(|d| src.get(d))
                            .and_then(|d| {
                                d.params().get(1)?.as_list().map(|l| {
                                    l.iter().filter_map(|v| v.as_f64()).collect::<Vec<_>>()
                                })
                            });
                    let m = q.params.get(2).and_then(|x| x.as_f64()).unwrap_or(1.0);
                    if let Some(d) = d.filter(|d| d.len() == 2) {
                        let (x2, y2) = (d[0] * m * sx, d[1] * m * sy);
                        let l = (x2 * x2 + y2 * y2).sqrt();
                        if l > 0.0 {
                            let did = next;
                            next += 1;
                            added.push((
                                did,
                                Record::simple(
                                    "DIRECTION",
                                    vec![
                                        Param::text(""),
                                        Param::List(vec![Param::Real(x2 / l), Param::Real(y2 / l)]),
                                    ],
                                ),
                            ));
                            q.params[1] = Param::Ref(did);
                            q.params[2] = Param::Real(l);
                        }
                    }
                }
                Record::Simple(q) if q.name == "CIRCLE" || q.name == "ELLIPSE" => match conic_fix
                    .get(&x)
                {
                    Some(c) => {
                        if let Some(xd) = c.x {
                            // turned conic: own placement with the new major-axis direction
                            let loc = src
                                .get(q.params[1].as_ref_id().unwrap_or(0))
                                .and_then(|pl| pl.params().get(1)?.as_ref_id());
                            let did = next;
                            let pid = next + 1;
                            next += 2;
                            added.push((
                                did,
                                Record::simple(
                                    "DIRECTION",
                                    vec![
                                        Param::text(""),
                                        Param::List(vec![Param::Real(xd[0]), Param::Real(xd[1])]),
                                    ],
                                ),
                            ));
                            let loc = loc
                                .map_or(Param::Unset, |l| Param::Ref(*map.get(&l).unwrap_or(&l)));
                            added.push((
                                pid,
                                Record::simple(
                                    "AXIS2_PLACEMENT_2D",
                                    vec![Param::text(""), loc, Param::Ref(did)],
                                ),
                            ));
                            q.params[1] = Param::Ref(pid);
                        }
                        if q.name == "CIRCLE" && (c.a - c.b).abs() <= 1e-15 * c.a.abs() {
                            q.params[2] = Param::Real(c.a);
                        } else {
                            q.name = "ELLIPSE".into();
                            q.params.truncate(2);
                            q.params.push(Param::Real(c.a));
                            q.params.push(Param::Real(c.b));
                        }
                    }
                    None => rep.approximate += 1,
                },
                Record::Simple(q) if q.name == "TRIMMED_CURVE" => {
                    // trims of a parameter-space conic: its parameter is an angle too, plus the phase of a re-fitted conic
                    let basis = q.params.get(1).and_then(|x| x.as_ref_id());
                    let on_conic = basis
                        .and_then(|b| src.get(b))
                        .is_some_and(|b| b.is("CIRCLE") || b.is("ELLIPSE"));
                    if on_conic {
                        let shift = basis
                            .and_then(|b| conic_fix.get(&b))
                            .map_or(0.0, |c| c.phase / (u_old / k));
                        for i in [2, 3] {
                            if let Some(Param::List(l)) = q.params.get_mut(i) {
                                for v in l.iter_mut() {
                                    if let Param::Typed(n, inner) = v {
                                        if n == "PARAMETER_VALUE" {
                                            if let Some(t) = inner.as_f64() {
                                                **inner = Param::Real(t * k + shift);
                                                rep.converted += 1;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            // directions of 2D placements: scale and renormalise
            if let Record::Simple(q) = &mut e {
                if q.name == "DIRECTION" {
                    if let Some(Param::List(c)) = q.params.get_mut(1) {
                        if c.len() == 2 {
                            let (x, y) = (
                                c[0].as_f64().unwrap_or(0.0) * sx,
                                c[1].as_f64().unwrap_or(0.0) * sy,
                            );
                            let l = (x * x + y * y).sqrt().max(1e-300);
                            c[0] = Param::Real(x / l);
                            c[1] = Param::Real(y / l);
                        }
                    }
                }
            }
            e.map_refs(&|y| *map.get(&y).unwrap_or(&y));
            added.push((map[&x], e));
        }
        let mut ndr = drr.clone();
        // only the items list is remapped; the 2D context stays shared
        if let Some(Param::List(l)) = match &mut ndr {
            Record::Simple(q) => q.params.get_mut(1),
            Record::Complex(ps) => ps
                .iter_mut()
                .find(|q| q.name == "DEFINITIONAL_REPRESENTATION" || q.name == "REPRESENTATION")
                .and_then(|q| q.params.get_mut(1)),
        } {
            for it in l.iter_mut() {
                if let Some(y) = it.as_ref_id() {
                    *it = Param::Ref(*map.get(&y).unwrap_or(&y));
                }
            }
        }
        let nid = next;
        next += 1;
        added.push((nid, ndr));
        if let Some(Record::Simple(q)) = f.entities.get_mut(&id) {
            q.params[2] = Param::Ref(nid);
        }
        rep.converted += 1;
    }
    f.entities.extend(added);
    // the contexts' new angle unit
    let unit = new_unit(&mut f);
    let mut contexts: Vec<u64> = factors.keys().copied().collect();
    contexts.sort_unstable();
    for ctx in contexts {
        let old = context_angle(src, ctx).map(|x| x.0);
        if let Some(Record::Complex(ps)) = f.entities.get_mut(&ctx) {
            if let Some(g) = ps
                .iter_mut()
                .find(|p| p.name == "GLOBAL_UNIT_ASSIGNED_CONTEXT")
            {
                if let Some(Param::List(l)) = g.params.get_mut(0) {
                    match old.and_then(|o| l.iter().position(|x| x.as_ref_id() == Some(o))) {
                        Some(i) => l[i] = Param::Ref(unit),
                        None => l.push(Param::Ref(unit)),
                    }
                    rep.contexts += 1;
                }
            }
        }
    }
    (f, rep)
}

/// Convert all geometry to radians when some context declares another plane
/// angle unit (degrees …): the readers and truck assume radians. `None` when
/// every context is in radians (or declares no angle unit).
pub fn normalise_angles(f: &StepFile) -> Option<(StepFile, AngleReport)> {
    let factors: std::collections::HashMap<u64, f64> = f
        .entities
        .keys()
        .filter_map(|&c| context_angle(f, c).map(|(_, k)| (c, k)))
        .filter(|(_, k)| (k - 1.0).abs() > 1e-12)
        .collect();
    if factors.is_empty() {
        return None;
    }
    Some(rescale_angles(f, &factors, |g| {
        let id = g.max_id() + 1;
        g.entities.insert(
            id,
            Record::Complex(vec![
                crate::p21::Part {
                    name: "NAMED_UNIT".into(),
                    params: vec![Param::Derived],
                },
                crate::p21::Part {
                    name: "PLANE_ANGLE_UNIT".into(),
                    params: vec![],
                },
                crate::p21::Part {
                    name: "SI_UNIT".into(),
                    params: vec![Param::Unset, Param::Enum("RADIAN".into())],
                },
            ]),
        );
        id
    }))
}

#[cfg(test)]
mod conic_tests {
    use super::*;
    use crate::p21::Record;

    #[test]
    fn refitted_conic_matches_the_scaled_points() {
        // turned ellipse at (1, 2), semi-axes 0.6 / 0.3, X at 30°
        for &(ang, sx, sy) in &[
            (30f64, 57.29577951308232, 1.0),
            (30.0, 1.0 / 57.29577951308232, 1.0),
            (-70.0, 2.0, 0.5),
            (0.0, 3.0, 1.0),
            (90.0, 3.0, 1.0),
            (45.0, 2.0, 2.0),
        ] {
            let mut f = StepFile::default();
            let (c, s) = (ang.to_radians().cos(), ang.to_radians().sin());
            f.entities.insert(
                1,
                Record::simple(
                    "CARTESIAN_POINT",
                    vec![
                        Param::text(""),
                        Param::List(vec![Param::Real(1.0), Param::Real(2.0)]),
                    ],
                ),
            );
            f.entities.insert(
                2,
                Record::simple(
                    "DIRECTION",
                    vec![
                        Param::text(""),
                        Param::List(vec![Param::Real(c), Param::Real(s)]),
                    ],
                ),
            );
            f.entities.insert(
                3,
                Record::simple(
                    "AXIS2_PLACEMENT_2D",
                    vec![Param::text(""), Param::Ref(1), Param::Ref(2)],
                ),
            );
            f.entities.insert(
                4,
                Record::simple(
                    "ELLIPSE",
                    vec![
                        Param::text(""),
                        Param::Ref(3),
                        Param::Real(0.6),
                        Param::Real(0.3),
                    ],
                ),
            );
            let fix = conic_rescale(&f, 4, sx, sy).unwrap();
            let x2 = fix.x.unwrap_or_else(|| {
                let (x, y) = (c * sx, s * sy);
                let l = x.hypot(y);
                [x / l, y / l]
            });
            let y2 = [-x2[1], x2[0]];
            for i in 0..16 {
                let t = i as f64 * 0.4;
                let want = [
                    sx * (1.0 + 0.6 * t.cos() * c - 0.3 * t.sin() * s),
                    sy * (2.0 + 0.6 * t.cos() * s + 0.3 * t.sin() * c),
                ];
                let t2 = t + fix.phase;
                let got = [
                    sx * 1.0 + fix.a * t2.cos() * x2[0] + fix.b * t2.sin() * y2[0],
                    sy * 2.0 + fix.a * t2.cos() * x2[1] + fix.b * t2.sin() * y2[1],
                ];
                let err = (want[0] - got[0]).hypot(want[1] - got[1]);
                assert!(
                    err < 1e-9 * (sx.max(sy)),
                    "ang {ang} s ({sx}, {sy}) t {t}: {want:?} vs {got:?}"
                );
            }
        }
    }
}
