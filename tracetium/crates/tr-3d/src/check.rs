//! STEP syntax / reference / topology checks (our own validator; no kernel).

use crate::p21::{self, Param, Record, StepFile};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Default, Clone)]
pub struct SyntaxReport {
    pub entities: usize,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl SyntaxReport {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Parse `text` and check: grammar, unique ids, no dangling references,
/// mandatory header records, AP214/AP203/AP242 schema, alphabetical order of
/// complex-instance leaves, and that every id referenced is defined.
pub fn check_syntax(text: &str) -> SyntaxReport {
    let mut rep = SyntaxReport::default();
    let f = match p21::parse(text) {
        Ok(f) => f,
        Err(e) => {
            rep.errors.push(e.to_string());
            return rep;
        }
    };
    rep.entities = f.entities.len();
    for h in ["FILE_DESCRIPTION", "FILE_NAME", "FILE_SCHEMA"] {
        if !f.header.iter().any(|p| p.name == h) {
            rep.errors.push(format!("header record {h} missing"));
        }
    }
    if let Some(fs) = f.header.iter().find(|p| p.name == "FILE_SCHEMA") {
        let txt = format!("{:?}", fs.params);
        if !(txt.contains("AUTOMOTIVE_DESIGN")
            || txt.contains("CONFIG_CONTROL_DESIGN")
            || txt.contains("AP242"))
        {
            rep.warnings.push(format!("unusual FILE_SCHEMA {txt}"));
        }
    }
    let mut dangling = 0usize;
    for (id, r) in &f.entities {
        r.for_each_ref(&mut |x| {
            if !f.entities.contains_key(&x) {
                dangling += 1;
                if dangling <= 20 {
                    rep.errors.push(format!("#{id} references undefined #{x}"));
                }
            }
        });
        if let Some(d) = r.part("DIRECTION") {
            let zero = d
                .params
                .get(1)
                .and_then(|l| l.as_list())
                .is_none_or(|l| l.iter().all(|x| x.as_f64().is_none_or(|v| v == 0.0)));
            if zero {
                rep.errors.push(format!("#{id} DIRECTION has zero length"));
            }
        }
        if let Record::Complex(ps) = r {
            let names: Vec<&str> = ps.iter().map(|p| p.name.as_str()).collect();
            let mut sorted = names.clone();
            sorted.sort();
            if names != sorted {
                rep.warnings.push(format!(
                    "#{id} complex instance leaves not in alphabetical order"
                ));
            }
        }
    }
    if dangling > 20 {
        rep.errors
            .push(format!("… {dangling} dangling references in total"));
    }
    rep
}

/// Topology summary of one MANIFOLD_SOLID_BREP.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SolidCheck {
    pub solid: u64,
    pub faces: usize,
    pub loops: usize,
    pub edges: usize,
    pub vertices: usize,
    /// Genus from Euler–Poincaré (V − E + F − (L − F) = 2(1 − G)); None if not integral.
    pub genus: Option<i64>,
    pub errors: Vec<String>,
}

fn refs_of(p: &Param) -> Vec<u64> {
    match p {
        Param::List(l) => l.iter().filter_map(|x| x.as_ref_id()).collect(),
        Param::Ref(r) => vec![*r],
        _ => vec![],
    }
}

/// Check closedness, edge-use consistency and loop continuity for every
/// MANIFOLD_SOLID_BREP in the file.
pub fn check_solids(f: &StepFile) -> Vec<SolidCheck> {
    let mut out = vec![];
    // solids sharing a shell share its check (run 14: 20 k solid records on
    // one shell checked the shell 20 k times)
    let mut by_shell: HashMap<Vec<u64>, SolidCheck> = HashMap::new();
    for sid in f.ids_of("MANIFOLD_SOLID_BREP").collect::<Vec<_>>() {
        let mut c = SolidCheck {
            solid: sid,
            ..Default::default()
        };
        let Some(shell) = f
            .get(sid)
            .and_then(|r| r.params().get(1))
            .and_then(|p| p.as_ref_id())
        else {
            c.errors.push("solid without shell".into());
            out.push(c);
            continue;
        };
        let faces = f
            .get(shell)
            .and_then(|r| r.params().get(1))
            .map(refs_of)
            .unwrap_or_default();
        // run 15: distinct shell records listing the same faces share too
        let key = {
            let mut k = faces.clone();
            k.sort_unstable();
            k
        };
        if let Some(prev) = by_shell.get(&key) {
            out.push(SolidCheck {
                solid: sid,
                ..prev.clone()
            });
            continue;
        }
        c.faces = faces.len();
        // edge id -> (forward uses, backward uses)
        let mut uses: HashMap<u64, (u32, u32)> = HashMap::new();
        let mut verts: HashSet<u64> = HashSet::new();
        for fid in &faces {
            let Some(face) = f.get(*fid) else { continue };
            for bnd in face.params().get(1).map(refs_of).unwrap_or_default() {
                let Some(br) = f.get(bnd) else { continue };
                let bflag = br.params().get(2).and_then(|p| p.as_enum()) != Some("F");
                let Some(lp) = br.params().get(1).and_then(|p| p.as_ref_id()) else {
                    continue;
                };
                let Some(lr) = f.get(lp) else { continue };
                c.loops += 1;
                if lr.name() == Some("VERTEX_LOOP") {
                    continue;
                }
                let oes = lr.params().get(1).map(refs_of).unwrap_or_default();
                let mut seq: Vec<(u64, u64)> = vec![];
                for oe in oes {
                    let Some(o) = f.get(oe) else { continue };
                    let ec = o.params().get(3).and_then(|p| p.as_ref_id()).unwrap_or(0);
                    let fwd = o.params().get(4).and_then(|p| p.as_enum()) != Some("F");
                    let eff = fwd == bflag;
                    let ent = uses.entry(ec).or_insert((0, 0));
                    if eff {
                        ent.0 += 1
                    } else {
                        ent.1 += 1
                    }
                    if let Some(e) = f.get(ec) {
                        let r =
                            |i: usize| e.params().get(i).and_then(|p| p.as_ref_id()).unwrap_or(0);
                        let (a, b) = (r(1), r(2));
                        verts.insert(a);
                        verts.insert(b);
                        seq.push(if fwd { (a, b) } else { (b, a) });
                    }
                }
                for i in 0..seq.len() {
                    if seq[i].1 != seq[(i + 1) % seq.len()].0 {
                        c.errors
                            .push(format!("loop #{lp} not continuous at position {i}"));
                        break;
                    }
                }
            }
        }
        c.edges = uses.len();
        c.vertices = verts.len();
        let mut bad = 0;
        for (e, (a, b)) in &uses {
            if (*a, *b) != (1, 1) {
                bad += 1;
                if bad <= 10 {
                    c.errors.push(format!(
                        "edge #{e} used {a}× forward, {b}× backward (expected 1/1)"
                    ));
                }
            }
        }
        let chi =
            c.vertices as i64 - c.edges as i64 + c.faces as i64 - (c.loops as i64 - c.faces as i64);
        c.genus = if chi % 2 == 0 {
            Some(1 - chi / 2)
        } else {
            None
        };
        by_shell.insert(key, c.clone());
        out.push(c);
    }
    out
}

/// Entity histogram as a sorted list (most frequent first).
pub fn histogram_sorted(f: &StepFile) -> Vec<(String, usize)> {
    let h: BTreeMap<String, usize> = f.type_histogram();
    let mut v: Vec<_> = h.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}
