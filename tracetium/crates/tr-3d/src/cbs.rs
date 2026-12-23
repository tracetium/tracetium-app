//! CURVE_BOUNDED_SURFACE (ISO 10303-42) items of surface models – elements of a
//! GEOMETRIC_SET (GEOMETRICALLY_BOUNDED_SURFACE_SHAPE_REPRESENTATION) or plain
//! representation items – are lowered to topology the mesher understands:
//! FACE_SURFACE (geometry = the CBS itself, whose basis the surface readers
//! pass through) with one bound per BOUNDARY_CURVE, each composite-curve
//! segment an EDGE_CURVE on its parent curve, in an OPEN_SHELL of a
//! SHELL_BASED_SURFACE_MODEL that replaces the CBS reference. The input file is
//! not changed; the lowered copy gets fresh ids above the input's maximum.
//!
//! A CBS used as the geometry of a face is left alone (the face bounds trim
//! it). `implicit_outer` with no boundaries becomes a face over the whole
//! parameter domain (VERTEX_LOOP – the mesher's whole-domain path); implicit
//! outer plus inner boundaries gets an outer loop of four PCURVE edges along
//! the parameter rectangle (bounded, non-periodic bases only – otherwise not
//! lowered, counted as skipped).

use crate::geom::V3;
use crate::p21::{Param, Record, StepFile};
use std::collections::{HashMap, HashSet};

/// Result of [`lower`].
#[derive(Debug, Default)]
pub struct Lowered {
    pub file: StepFile,
    pub lowered: usize,
    pub skipped: usize,
}

fn refs(p: Option<&Param>) -> Vec<u64> {
    p.and_then(|x| x.as_list())
        .map(|l| l.iter().filter_map(|x| x.as_ref_id()).collect())
        .unwrap_or_default()
}

/// Segments of a boundary composite curve: (same_sense, parent curve).
fn segments(f: &StepFile, id: u64) -> Option<Vec<(bool, u64)>> {
    let r = f.get(id)?;
    let segs = match r {
        Record::Simple(p) => refs(p.params.get(1)),
        Record::Complex(ps) => refs(
            ps.iter()
                .find(|p| p.name == "COMPOSITE_CURVE")?
                .params
                .first(),
        ),
    };
    segs.into_iter()
        .map(|s| {
            let sp = f.get(s)?.params();
            Some((
                sp.get(1).and_then(|x| x.as_enum()) != Some("F"),
                sp.get(2)?.as_ref_id()?,
            ))
        })
        .collect()
}

struct Out {
    next: u64,
    recs: Vec<(u64, Record)>,
    ctx2d: Option<u64>,
}

impl Out {
    fn add(&mut self, name: &str, params: Vec<Param>) -> u64 {
        let id = self.next;
        self.next += 1;
        self.recs.push((id, Record::simple(name, params)));
        id
    }
    fn vertex(&mut self, p: V3) -> u64 {
        let c = self.add(
            "CARTESIAN_POINT",
            vec![
                Param::text(""),
                Param::List(p.arr().iter().map(|&x| Param::Real(x)).collect()),
            ],
        );
        self.add("VERTEX_POINT", vec![Param::text(""), Param::Ref(c)])
    }
}

/// Oriented edges of one boundary loop, or `None` if a parent curve cannot be read.
fn boundary_loop(f: &StepFile, o: &mut Out, segs: &[(bool, u64)]) -> Option<Vec<u64>> {
    let mut oes = vec![];
    for &(sense, pc) in segs {
        let c = crate::pgeom::curve(f, pc)?;
        let (t0, t1) = c.domain().or_else(|| c.period().map(|p| (0.0, p)))?;
        let (a, b) = (c.eval(t0), c.eval(t1));
        let scale = (a.len() + b.len()).max(1.0);
        let edge = |o: &mut Out, va: u64, vb: u64, curve: u64| {
            let ec = o.add(
                "EDGE_CURVE",
                vec![
                    Param::text(""),
                    Param::Ref(va),
                    Param::Ref(vb),
                    Param::Ref(curve),
                    Param::Enum("T".into()),
                ],
            );
            o.add(
                "ORIENTED_EDGE",
                vec![
                    Param::text(""),
                    Param::Derived,
                    Param::Derived,
                    Param::Ref(ec),
                    Param::Enum(if sense { "T" } else { "F" }.into()),
                ],
            )
        };
        let mut part = if (a - b).len() < 1e-9 * scale {
            // closed segment (full circle, closed polyline …): two edges on
            // parameter-trimmed halves – a vertex projected onto a closed
            // curve would not tell its start from its end
            let tm = 0.5 * (t0 + t1);
            let (va, vm) = (o.vertex(a), o.vertex(c.eval(tm)));
            let pv = |t: f64| {
                Param::List(vec![Param::Typed(
                    "PARAMETER_VALUE".into(),
                    Box::new(Param::Real(t)),
                )])
            };
            let h1 = o.add(
                "TRIMMED_CURVE",
                vec![
                    Param::text(""),
                    Param::Ref(pc),
                    pv(t0),
                    pv(tm),
                    Param::Enum("T".into()),
                    Param::Enum("PARAMETER".into()),
                ],
            );
            let h2 = o.add(
                "TRIMMED_CURVE",
                vec![
                    Param::text(""),
                    Param::Ref(pc),
                    pv(tm),
                    pv(t1),
                    Param::Enum("T".into()),
                    Param::Enum("PARAMETER".into()),
                ],
            );
            vec![edge(o, va, vm, h1), edge(o, vm, va, h2)]
        } else {
            let (va, vb) = (o.vertex(a), o.vertex(b));
            vec![edge(o, va, vb, pc)]
        };
        if !sense {
            part.reverse();
        }
        oes.extend(part);
    }
    (!oes.is_empty()).then_some(oes)
}

/// Outer loop along the parameter rectangle of a bounded, non-periodic basis
/// surface (implicit outer boundary with inner boundaries): four PCURVE edges
/// (2D polylines in the surface's parameter space). `None` for unbounded or
/// periodic surfaces and for collapsed sides (poles).
fn domain_outer(f: &StepFile, o: &mut Out, basis: u64) -> Option<Vec<u64>> {
    let g = crate::pgeom::psurf(f, basis)?;
    let d = g.domain();
    if d.iter().any(|x| !x.is_finite() || x.abs() >= 1e5)
        || g.u_period().is_some()
        || g.v_period().is_some()
    {
        return None;
    }
    let uv = [[d[0], d[2]], [d[1], d[2]], [d[1], d[3]], [d[0], d[3]]];
    let p: Vec<V3> = uv.iter().map(|c| g.eval(c[0], c[1])).collect();
    let scale = p.iter().map(|q| q.len()).fold(1.0, f64::max);
    if (0..4).any(|i| (p[i] - p[(i + 1) % 4]).len() < 1e-9 * scale) {
        return None;
    }
    let ctx = match o.ctx2d {
        Some(c) => c,
        None => {
            let id = o.next;
            o.next += 1;
            o.recs.push((
                id,
                Record::Complex(vec![
                    crate::p21::Part {
                        name: "GEOMETRIC_REPRESENTATION_CONTEXT".into(),
                        params: vec![Param::Int(2)],
                    },
                    crate::p21::Part {
                        name: "PARAMETRIC_REPRESENTATION_CONTEXT".into(),
                        params: vec![],
                    },
                    crate::p21::Part {
                        name: "REPRESENTATION_CONTEXT".into(),
                        params: vec![Param::text("2D SPACE"), Param::text("")],
                    },
                ]),
            ));
            o.ctx2d = Some(id);
            id
        }
    };
    let vs: Vec<u64> = p.iter().map(|&q| o.vertex(q)).collect();
    let mut oes = vec![];
    for i in 0..4 {
        let j = (i + 1) % 4;
        let pt = |o: &mut Out, c: [f64; 2]| {
            o.add(
                "CARTESIAN_POINT",
                vec![
                    Param::text(""),
                    Param::List(vec![Param::Real(c[0]), Param::Real(c[1])]),
                ],
            )
        };
        let (a, b) = (pt(o, uv[i]), pt(o, uv[j]));
        let pl = o.add(
            "POLYLINE",
            vec![
                Param::text(""),
                Param::List(vec![Param::Ref(a), Param::Ref(b)]),
            ],
        );
        let dr = o.add(
            "DEFINITIONAL_REPRESENTATION",
            vec![
                Param::text(""),
                Param::List(vec![Param::Ref(pl)]),
                Param::Ref(ctx),
            ],
        );
        let pc = o.add(
            "PCURVE",
            vec![Param::text(""), Param::Ref(basis), Param::Ref(dr)],
        );
        let ec = o.add(
            "EDGE_CURVE",
            vec![
                Param::text(""),
                Param::Ref(vs[i]),
                Param::Ref(vs[j]),
                Param::Ref(pc),
                Param::Enum("T".into()),
            ],
        );
        oes.push(o.add(
            "ORIENTED_EDGE",
            vec![
                Param::text(""),
                Param::Derived,
                Param::Derived,
                Param::Ref(ec),
                Param::Enum("T".into()),
            ],
        ));
    }
    Some(oes)
}

/// Lower every standalone CURVE_BOUNDED_SURFACE; `None` when there is none.
pub fn lower(f: &StepFile) -> Option<Lowered> {
    let cbs: Vec<u64> = f.ids_of("CURVE_BOUNDED_SURFACE").collect();
    if cbs.is_empty() {
        return None;
    }
    let face_geom: HashSet<u64> = f
        .entities
        .values()
        .filter_map(|r| r.part("ADVANCED_FACE").or_else(|| r.part("FACE_SURFACE")))
        .filter_map(|p| p.params.get(2).and_then(|x| x.as_ref_id()))
        .collect();
    let mut o = Out {
        next: f.max_id() + 1,
        recs: vec![],
        ctx2d: None,
    };
    let mut map: HashMap<u64, u64> = HashMap::new();
    let mut out = Lowered::default();
    for id in cbs {
        if face_geom.contains(&id) {
            continue;
        }
        let Some(r) = f.get(id) else { continue };
        let p = r
            .part("CURVE_BOUNDED_SURFACE")
            .map(|p| p.params.clone())
            .unwrap_or_default();
        // simple instance: (name, basis, boundaries, implicit_outer)
        let off = usize::from(matches!(r, Record::Simple(_)));
        let (Some(basis), bounds) = (p.get(off).and_then(|x| x.as_ref_id()), refs(p.get(off + 1)))
        else {
            out.skipped += 1;
            continue;
        };
        let implicit = p.get(off + 2).and_then(|x| x.as_enum()) == Some("T");
        let save = (o.next, o.recs.len());
        let mut loops: Vec<(bool, Vec<u64>)> = vec![];
        let mut ok = true;
        for b in &bounds {
            let outer = f.get(*b).is_some_and(|r| r.is("OUTER_BOUNDARY_CURVE"));
            match segments(f, *b).and_then(|s| boundary_loop(f, &mut o, &s)) {
                Some(l) => loops.push((outer, l)),
                None => ok = false,
            }
        }
        if ok && implicit && !loops.is_empty() {
            // implicit outer plus inner boundaries: the outer runs along the parameter rectangle
            match domain_outer(f, &mut o, basis) {
                Some(outer) => {
                    loops.iter_mut().for_each(|l| l.0 = false);
                    loops.insert(0, (true, outer));
                }
                None => ok = false,
            }
        }
        let mut face_bounds = vec![];
        if ok && implicit && loops.is_empty() {
            match crate::pgeom::psurf(f, basis) {
                Some(g) => {
                    let d = g.domain();
                    let v = o.vertex(g.eval(d[0], d[2]));
                    let vl = o.add("VERTEX_LOOP", vec![Param::text(""), Param::Ref(v)]);
                    face_bounds.push(o.add(
                        "FACE_OUTER_BOUND",
                        vec![Param::text(""), Param::Ref(vl), Param::Enum("T".into())],
                    ));
                }
                None => ok = false,
            }
        } else if ok && !loops.is_empty() {
            // the outer boundary first (the mesher takes bound 0 as outer when none is marked)
            if let Some(k) = loops.iter().position(|l| l.0) {
                loops.swap(0, k);
            }
            for (i, (_, l)) in loops.iter().enumerate() {
                let el = o.add(
                    "EDGE_LOOP",
                    vec![
                        Param::text(""),
                        Param::List(l.iter().map(|&e| Param::Ref(e)).collect()),
                    ],
                );
                let kind = if i == 0 {
                    "FACE_OUTER_BOUND"
                } else {
                    "FACE_BOUND"
                };
                face_bounds.push(o.add(
                    kind,
                    vec![Param::text(""), Param::Ref(el), Param::Enum("T".into())],
                ));
            }
        } else {
            ok = false;
        }
        if !ok {
            o.next = save.0;
            o.recs.truncate(save.1);
            out.skipped += 1;
            continue;
        }
        let name = p
            .get(off.saturating_sub(1))
            .filter(|_| off == 1)
            .cloned()
            .unwrap_or_else(|| Param::text(""));
        let face = o.add(
            "FACE_SURFACE",
            vec![
                name,
                Param::List(face_bounds.iter().map(|&b| Param::Ref(b)).collect()),
                Param::Ref(id),
                Param::Enum("T".into()),
            ],
        );
        let shell = o.add(
            "OPEN_SHELL",
            vec![Param::text(""), Param::List(vec![Param::Ref(face)])],
        );
        let sbsm = o.add(
            "SHELL_BASED_SURFACE_MODEL",
            vec![Param::text(""), Param::List(vec![Param::Ref(shell)])],
        );
        map.insert(id, sbsm);
        out.lowered += 1;
    }
    let mut file = f.clone();
    if !map.is_empty() {
        let new_faces: HashSet<u64> = o
            .recs
            .iter()
            .filter(|(_, r)| r.is("FACE_SURFACE"))
            .map(|(id, _)| *id)
            .collect();
        for (id, r) in file.entities.iter_mut() {
            if map.contains_key(id) || new_faces.contains(id) {
                continue;
            }
            r.map_refs(&|x| *map.get(&x).unwrap_or(&x));
        }
    }
    file.entities.extend(o.recs);
    out.file = file;
    Some(out)
}
