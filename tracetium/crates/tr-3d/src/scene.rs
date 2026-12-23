//! Resolve the shape structure of a STEP file into a flat list of bodies
//! (shell id + placement), following SHAPE_REPRESENTATION_RELATIONSHIPs,
//! transformed representation relationships (assemblies) and MAPPED_ITEMs.

use crate::assembly::find_roots;
use crate::geom::{v3, Transform, V3};
use crate::p21::{Param, Record, StepFile};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// Shell instance id (CLOSED_SHELL / OPEN_SHELL …).
    pub shell: u64,
    /// The representation item that owns the shell (MANIFOLD_SOLID_BREP, …).
    pub item: u64,
    /// Body frame → root frame, both in millimetres.
    pub transform: Transform,
    /// Millimetres per length unit of the representation holding the body
    /// (scale shell coordinates by this before applying `transform`).
    pub unit: f64,
}

fn refs(p: Option<&Param>) -> Vec<u64> {
    match p {
        Some(Param::List(l)) => l.iter().filter_map(|x| x.as_ref_id()).collect(),
        Some(Param::Ref(r)) => vec![*r],
        _ => vec![],
    }
}

fn point(f: &StepFile, id: u64) -> Option<V3> {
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
fn direction(f: &StepFile, p: Option<&Param>) -> Option<V3> {
    let id = p?.as_ref_id()?;
    let c = f
        .get(id)?
        .part("DIRECTION")?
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

/// Frame of an AXIS2_PLACEMENT_3D with its origin scaled to millimetres.
pub fn placement_mm(f: &StepFile, id: u64, unit: f64) -> Transform {
    let mut t = placement(f, id);
    t.t = t.t * unit;
    t
}

/// Frame of an AXIS2_PLACEMENT_3D (AXIS2_PLACEMENT_2D: in the xy plane,
/// for 2D curves of PCURVEs; identity for anything else).
pub fn placement(f: &StepFile, id: u64) -> Transform {
    if let Some(p) = f.get(id).and_then(|r| r.part("AXIS2_PLACEMENT_2D")) {
        let o = p
            .params
            .get(1)
            .and_then(|x| x.as_ref_id())
            .and_then(|i| point(f, i))
            .unwrap_or_default();
        let x = direction(f, p.params.get(2)).unwrap_or(V3::X);
        return Transform::from_axes(o, V3::Z, x);
    }
    let Some(p) = f.get(id).and_then(|r| r.part("AXIS2_PLACEMENT_3D")) else {
        return Transform::IDENTITY;
    };
    let o = p
        .params
        .get(1)
        .and_then(|x| x.as_ref_id())
        .and_then(|i| point(f, i))
        .unwrap_or_default();
    let z = direction(f, p.params.get(2)).unwrap_or(V3::Z);
    let x = direction(f, p.params.get(3)).unwrap_or(V3::X);
    Transform::from_axes(o, z, x)
}

struct Graph<'a> {
    f: &'a StepFile,
    /// parent rep -> (child rep, child→parent transform)
    down: HashMap<u64, Vec<(u64, Transform)>>,
    /// untransformed links (both directions)
    same: HashMap<u64, Vec<u64>>,
    /// file default length unit (mm per unit) for representations without a readable context
    default_unit: f64,
    /// Visits left (items + representations): bounds the walk on hostile
    /// graphs whose sharing makes a tree walk exponential (run 13, mutation
    /// seed 95078: a GEOMETRIC_SET listing itself twice).
    work: std::cell::Cell<usize>,
    /// (item, transform, unit) already walked: the same item under the same
    /// placement yields the same bodies again – walked once, so shared
    /// sub-graphs (diamonds) cost their size, not their path count.
    seen: std::cell::RefCell<HashSet<u128>>,
    /// (representation, transform) already walked – run 14: the representation
    /// walk was a tree walk too (a rep related to the next one twice, 60 deep,
    /// ran into the work bound: 2.4 s).
    seen_rep: std::cell::RefCell<HashSet<u128>>,
    /// (unit, items) per representation, read once.
    reps: std::cell::RefCell<HashMap<u64, RepInfo>>,
}

/// (length unit, items) of one representation.
type RepInfo = std::rc::Rc<(f64, Vec<u64>)>;

/// 128-bit digest of a walk key (two independent multiply-xorshift chains):
/// 16 bytes per walked item / representation instead of 112 – the sets of a
/// walk at its work bound stay small (run 14).
fn key128(k: &(u64, [u64; 13])) -> u128 {
    let mix = |mut h: u64, m: u64| {
        for &w in std::iter::once(&k.0).chain(k.1.iter()) {
            h = (h ^ w).wrapping_mul(m);
            h ^= h >> 29;
        }
        h = h.wrapping_mul(m);
        h ^ (h >> 32)
    };
    (u128::from(mix(0x243F_6A88_85A3_08D3, 0x9E37_79B9_7F4A_7C15)) << 64)
        | u128::from(mix(0x1319_8A2E_0370_7344, 0xBF58_476D_1CE4_E5B9))
}

fn walk_key(item: u64, t: &Transform, u: f64) -> (u64, [u64; 13]) {
    let mut k = [0u64; 13];
    for i in 0..3 {
        for j in 0..3 {
            k[3 * i + j] = t.r[i][j].to_bits();
        }
    }
    k[9] = t.t.x.to_bits();
    k[10] = t.t.y.to_bits();
    k[11] = t.t.z.to_bits();
    k[12] = u.to_bits();
    (item, k)
}

/// Bodies one model may expand to (run 14: was 1 M; a representation diamond
/// with distinct placements reached 82 k bodies of one box – a component
/// model with more than 50 k bodies is not a component).
pub const MAX_BODIES: usize = 50_000;

/// Visits allowed per walk – far above any real model (a 1000-part assembly
/// takes a few thousand). Run 14: 20 M visits took 2.4 s on a hostile
/// representation graph; 1 M stay near 0.25 s.
const WALK_WORK: usize = 1_000_000;

fn rep_items(f: &StepFile, rep: u64) -> Vec<u64> {
    match f.get(rep) {
        Some(Record::Simple(p)) => refs(p.params.get(1)),
        Some(r @ Record::Complex(_)) => {
            refs(r.part("REPRESENTATION").and_then(|p| p.params.get(1)))
        }
        None => vec![],
    }
}

impl<'a> Graph<'a> {
    fn new(f: &'a StepFile) -> Self {
        // product-structure hint: which rep is the child of a transformed relationship
        let mut rep_of_pd: HashMap<u64, u64> = HashMap::new();
        let mut pd_of_pds: HashMap<u64, u64> = HashMap::new();
        for (id, r) in &f.entities {
            if let Some(p) = r.part("PRODUCT_DEFINITION_SHAPE") {
                if let Some(d) = p.params.get(2).and_then(|x| x.as_ref_id()) {
                    pd_of_pds.insert(*id, d);
                }
            }
        }
        for r in f.entities.values() {
            if let Some(p) = r.part("SHAPE_DEFINITION_REPRESENTATION") {
                if let (Some(pds), Some(rep)) = (
                    p.params.first().and_then(|x| x.as_ref_id()),
                    p.params.get(1).and_then(|x| x.as_ref_id()),
                ) {
                    if let Some(pd) = pd_of_pds.get(&pds) {
                        rep_of_pd.entry(*pd).or_insert(rep);
                    }
                }
            }
        }
        let mut child_hint: HashMap<u64, u64> = HashMap::new(); // relationship id -> child rep
        for r in f.entities.values() {
            if let Some(p) = r.part("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION") {
                let (Some(rel), Some(pds)) = (
                    p.params.first().and_then(|x| x.as_ref_id()),
                    p.params.get(1).and_then(|x| x.as_ref_id()),
                ) else {
                    continue;
                };
                let Some(nauo) = pd_of_pds.get(&pds) else {
                    continue;
                };
                let Some(nr) = f.get(*nauo) else { continue };
                let related = nr.type_names().iter().find_map(|n| {
                    nr.part(n)
                        .and_then(|p| p.params.get(4))
                        .and_then(|x| x.as_ref_id())
                });
                if let Some(rep) = related.and_then(|pd| rep_of_pd.get(&pd)) {
                    child_hint.insert(rel, *rep);
                }
            }
        }
        let default_unit = crate::units::file_unit_mm(f).unwrap_or(1.0);
        let unit = |rep: u64| crate::units::rep_unit_mm(f, rep).unwrap_or(default_unit);
        let mut down: HashMap<u64, Vec<(u64, Transform)>> = HashMap::new();
        let mut same: HashMap<u64, Vec<u64>> = HashMap::new();
        for (id, r) in &f.entities {
            let Some(rr) = r
                .part("REPRESENTATION_RELATIONSHIP")
                .or_else(|| r.part("SHAPE_REPRESENTATION_RELATIONSHIP"))
            else {
                continue;
            };
            let (Some(r1), Some(r2)) = (
                rr.params.get(2).and_then(|x| x.as_ref_id()),
                rr.params.get(3).and_then(|x| x.as_ref_id()),
            ) else {
                continue;
            };
            if let Some(t) = r.part("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION") {
                let Some(idt) = t
                    .params
                    .first()
                    .and_then(|x| x.as_ref_id())
                    .and_then(|i| f.get(i))
                    .and_then(|r| r.part("ITEM_DEFINED_TRANSFORMATION"))
                else {
                    continue;
                };
                let i1 = idt.params.get(2).and_then(|x| x.as_ref_id()).unwrap_or(0);
                let i2 = idt.params.get(3).and_then(|x| x.as_ref_id()).unwrap_or(0);
                let (a1, a2) = (placement_mm(f, i1, unit(r1)), placement_mm(f, i2, unit(r2)));
                // item1 lives in rep_1, item2 in rep_2: maps rep_1 frame onto rep_2 frame.
                let t12 = a2.then_after(&a1.inverse());
                if child_hint.get(id) == Some(&r2) {
                    down.entry(r2).or_default();
                    down.entry(r1).or_default().push((r2, t12.inverse()));
                } else {
                    down.entry(r2).or_default().push((r1, t12));
                }
            } else {
                same.entry(r1).or_default().push(r2);
                same.entry(r2).or_default().push(r1);
            }
        }
        Graph {
            f,
            down,
            same,
            default_unit,
            work: std::cell::Cell::new(WALK_WORK),
            seen: Default::default(),
            seen_rep: Default::default(),
            reps: Default::default(),
        }
    }

    /// Take one unit of walk work; false when the walk is exhausted.
    fn step(&self) -> bool {
        let w = self.work.get();
        if w == 0 {
            return false;
        }
        self.work.set(w - 1);
        true
    }

    fn visit(
        &self,
        rep: u64,
        t: Transform,
        path: &mut Vec<u64>,
        out: &mut Vec<Body>,
        budget: &mut usize,
    ) {
        if path.contains(&rep) || *budget == 0 || path.len() > 64 || !self.step() {
            return;
        }
        if !self
            .seen_rep
            .borrow_mut()
            .insert(key128(&walk_key(rep, &t, 0.0)))
        {
            return;
        }
        path.push(rep);
        let r = self.rep(rep);
        for &item in &r.1 {
            self.item(item, t, r.0, path, out, budget);
        }
        if let Some(ch) = self.down.get(&rep) {
            for (c, tc) in ch {
                self.visit(*c, t.then_after(tc), path, out, budget);
            }
        }
        if let Some(ss) = self.same.get(&rep) {
            for s in ss {
                self.visit(*s, t, path, out, budget);
            }
        }
        path.pop();
    }

    fn rep(&self, rep: u64) -> RepInfo {
        if let Some(r) = self.reps.borrow().get(&rep) {
            return r.clone();
        }
        let r: RepInfo = std::rc::Rc::new((self.unit(rep), rep_items(self.f, rep)));
        self.reps.borrow_mut().insert(rep, r.clone());
        r
    }

    fn unit(&self, rep: u64) -> f64 {
        crate::units::rep_unit_mm(self.f, rep).unwrap_or(self.default_unit)
    }

    /// `u`: length unit of the representation containing `item`.
    fn item(
        &self,
        item: u64,
        t: Transform,
        u: f64,
        path: &mut Vec<u64>,
        out: &mut Vec<Body>,
        budget: &mut usize,
    ) {
        if !self.step()
            || !self
                .seen
                .borrow_mut()
                .insert(key128(&walk_key(item, &t, u)))
        {
            return;
        }
        let Some(r) = self.f.get(item) else { return };
        let mut push = |shell: u64, out: &mut Vec<Body>| {
            if *budget > 0 {
                *budget -= 1;
                out.push(Body {
                    shell,
                    item,
                    transform: t,
                    unit: u,
                });
            }
        };
        if let Some(p) = r.part("MANIFOLD_SOLID_BREP") {
            if let Some(s) = p.params.get(1).and_then(|x| x.as_ref_id()) {
                push(s, out);
            }
        } else if let Some(p) = r.part("BREP_WITH_VOIDS") {
            // simple instance (name, outer, voids): the complex form has a
            // MANIFOLD_SOLID_BREP part and is handled above. The voids are
            // closed cavities inside the solid and never visible: only the
            // outer shell is drawn.
            if let Some(s) = p.params.get(1).and_then(|x| x.as_ref_id()) {
                push(s, out);
            }
        } else if let Some(p) = r.part("SHELL_BASED_SURFACE_MODEL") {
            for s in refs(p.params.get(1)) {
                push(s, out);
            }
        } else if let Some(p) = r.part("FACETED_BREP") {
            if let Some(s) = p.params.get(1).and_then(|x| x.as_ref_id()) {
                push(s, out);
            }
        } else if let Some(p) = r.part("GEOMETRIC_SET") {
            // surface models: elements (lowered CURVE_BOUNDED_SURFACEs are SHELL_BASED_SURFACE_MODELs by now)
            if path.len() < 64 && !path.contains(&item) {
                path.push(item);
                for e in refs(p.params.get(1)) {
                    self.item(e, t, u, path, out, budget);
                }
                path.pop();
            }
        } else if crate::tess::is_tessellated(self.f, item) {
            push(item, out);
        } else if let Some(p) = r.part("MAPPED_ITEM") {
            let (Some(map), Some(target)) = (
                p.params.get(1).and_then(|x| x.as_ref_id()),
                p.params.get(2).and_then(|x| x.as_ref_id()),
            ) else {
                return;
            };
            let Some(m) = self.f.get(map).and_then(|r| r.part("REPRESENTATION_MAP")) else {
                return;
            };
            let (Some(origin), Some(mrep)) = (
                m.params.first().and_then(|x| x.as_ref_id()),
                m.params.get(1).and_then(|x| x.as_ref_id()),
            ) else {
                return;
            };
            let tm = placement_mm(self.f, target, u)
                .then_after(&placement_mm(self.f, origin, self.unit(mrep)).inverse());
            self.visit(mrep, t.then_after(&tm), path, out, budget);
        }
    }
}

/// All bodies reachable from the root products, with their placement in the
/// root frame. Falls back to every shell-owning item at identity if the file
/// has no product structure.
pub fn bodies(f: &StepFile) -> Vec<Body> {
    let g = Graph::new(f);
    let mut out = vec![];
    let mut budget = MAX_BODIES;
    let roots = find_roots(f);
    for r in &roots {
        g.visit(
            r.rep,
            Transform::IDENTITY,
            &mut vec![],
            &mut out,
            &mut budget,
        );
    }
    if out.is_empty() {
        // no product structure: every body-like item, but tessellated faces
        // only when no tessellated container holds them
        let contained: HashSet<u64> = f
            .entities
            .keys()
            .filter(|&&id| {
                f.get(id)
                    .is_some_and(|r| crate::tess::CONTAINERS.iter().any(|c| r.is(c)))
            })
            .flat_map(|&id| crate::tess::leaves(f, id))
            .collect();
        for id in f.entities.keys().filter(|id| !contained.contains(id)) {
            g.item(
                *id,
                Transform::IDENTITY,
                g.default_unit,
                &mut vec![],
                &mut out,
                &mut budget,
            );
        }
        let mut seen = HashSet::new();
        out.retain(|b| seen.insert(b.shell));
    }
    // a tessellation that only approximates a B-rep body which is also present
    // is dropped: the exact geometry is meshed instead
    let exact: HashSet<u64> = out
        .iter()
        .filter(|b| !crate::tess::is_tessellated(f, b.shell))
        .flat_map(|b| [b.item, b.shell])
        .collect();
    out.retain(|b| {
        !crate::tess::is_tessellated(f, b.shell)
            || crate::tess::geometric_link(f, b.shell).is_none_or(|l| !exact.contains(&l))
    });
    out
}
