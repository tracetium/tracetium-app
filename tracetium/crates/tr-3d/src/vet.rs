//! Vetting of component models before they are merged into a board STEP.
//!
//! The assembly export copies each model's entity graph verbatim. A damaged
//! library model then damages the board file for every downstream reader: in
//! the run-10 black-box check, OpenCascade (FreeCAD's kernel) crashed with a
//! segmentation fault or aborted the whole transfer on assemblies containing
//! one mutated model (dangling topology references, an EDGE_LOOP listing
//! itself, a zero DIRECTION). [`model_defect`] finds such defects so the
//! export can leave the model out (reported) instead.
//!
//! Checked over every record: references to missing entities (except in
//! presentation records, which the export writes as `$`), reference cycles,
//! the reference-type table of [`crate::mesh`] (VECTOR → DIRECTION, …),
//! zero / non-finite DIRECTIONs, non-finite or out-of-range reals and
//! degenerate AXIS2_PLACEMENT_3D frames.

use crate::p21::{DenseIndex, Param, Record, StepFile};

/// Records whose broken references only lose a colour or a layer.
fn presentation(r: &Record) -> bool {
    // "PRESENTATION" as a word: every *REPRESENTATION name contains the
    // letters too (run 10 tolerated dangling references in shape
    // representations because of that)
    r.type_names().iter().any(|n| {
        n.contains("STYLE")
            || n.starts_with("PRESENTATION")
            || n.contains("_PRESENTATION")
            || n.contains("COLOUR")
            || n.contains("DRAUGHTING")
            || n.contains("LAYER")
    })
}

/// Defect of one record (everything [`model_defect`] checks except cycles).
fn record_defect(f: &DenseIndex, id: u64, r: &Record) -> Option<String> {
    let mut dangling = None;
    r.for_each_ref(&mut |x| {
        if dangling.is_none() && !f.contains(x) {
            dangling = Some(x);
        }
    });
    if let Some(x) = dangling {
        if !presentation(r) {
            return Some(format!(
                "#{id} {} refers to missing #{x}",
                r.name().unwrap_or("(complex)")
            ));
        }
    }
    if let Some(e) = crate::mesh::wrong_ref_type(f, r) {
        return Some(format!("#{id} {e}"));
    }
    if let Some(e) = crate::mesh::degenerate_frame(f, r) {
        return Some(format!("#{id} {e}"));
    }
    if let Some(p) = r.part("DIRECTION") {
        let l = p.params.get(1).and_then(|l| l.as_list()).unwrap_or(&[]);
        let v: Vec<f64> = l.iter().filter_map(|x| x.as_f64()).collect();
        let n2: f64 = v.iter().map(|x| x * x).sum();
        if v.is_empty() || !n2.is_finite() || n2 == 0.0 {
            return Some(format!("#{id} DIRECTION of zero or non-finite length"));
        }
    }
    if let Some(v) = crate::mesh::extreme_real(r) {
        return Some(format!("#{id} value {v:e} out of range"));
    }
    None
}

/// First fatal defect of a model file, if any.
pub fn model_defect(f: &StepFile) -> Option<String> {
    let ix = DenseIndex::new(f);
    for (&id, r) in &f.entities {
        if let Some(e) = record_defect(&ix, id, r) {
            return Some(e);
        }
    }
    cycle(f).map(|id| format!("reference cycle through #{id}"))
}

/// Records that carry the product structure or the shape: a pruning that
/// would remove one of them changes what the model is, so it is refused.
fn carries_shape(r: &Record) -> bool {
    r.type_names().iter().any(|n| {
        matches!(
            *n,
            "PRODUCT"
                | "PRODUCT_DEFINITION"
                | "PRODUCT_DEFINITION_FORMATION"
                | "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"
                | "PRODUCT_DEFINITION_SHAPE"
                | "SHAPE_DEFINITION_REPRESENTATION"
                | "NEXT_ASSEMBLY_USAGE_OCCURRENCE"
                | "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"
                | "REPRESENTATION_RELATIONSHIP"
                | "SHAPE_REPRESENTATION_RELATIONSHIP"
                | "MANIFOLD_SOLID_BREP"
                | "BREP_WITH_VOIDS"
                | "FACETED_BREP"
                | "SHELL_BASED_SURFACE_MODEL"
                | "MAPPED_ITEM"
                | "REPRESENTATION_MAP"
                | "ITEM_DEFINED_TRANSFORMATION"
        ) || n.contains("TESSELLATED")
            || n.contains("TRIANGULATED")
            || (n.ends_with("REPRESENTATION") && n.contains("SHAPE"))
    })
}

/// Outcome of [`prune`].
#[derive(Debug, Clone, PartialEq)]
pub struct Pruned {
    /// The model without the damaged records.
    pub file: StepFile,
    /// Records removed (damaged ones and everything that refers to them).
    pub removed: usize,
    /// The first defect found (for the warning).
    pub first_defect: String,
    /// Presentation records (colours, layers) among the removed ones.
    pub presentation_removed: usize,
    /// Presentation records kept with removed elements dropped from a list.
    pub lists_edited: usize,
}

/// Remove the damaged records of a model when the damage lies outside its
/// shape: every record with a defect, every record on a reference cycle and
/// every record that refers (directly or not) to one of them is removed –
/// provided none of the removed records carries the product structure or the
/// shape (product, representation, solid / shell / tessellated item,
/// assembly link). `Err` with the first defect otherwise; `Ok(None)` for a
/// model without defects. Run 10 left every model with any defect out; a
/// library model with one broken unused record (a property, an orphan point)
/// is now kept with that record removed.
pub fn prune(f: &StepFile) -> Result<Option<Pruned>, String> {
    let Some(first) = model_defect(f) else {
        return Ok(None);
    };
    use std::collections::{HashMap, HashSet};
    let mut referrers: HashMap<u64, Vec<u64>> = HashMap::new();
    for (&id, r) in &f.entities {
        r.for_each_ref(&mut |x| referrers.entry(x).or_default().push(id));
    }
    let mut cur = f.clone();
    let mut removed: HashSet<u64> = HashSet::new();
    let mut edited: HashSet<u64> = HashSet::new();
    let mut emptied: Vec<u64> = vec![];
    // a few rounds: cycles are found one at a time, and an edited list that
    // became empty removes its record in the next round
    for _ in 0..64 {
        let ix = DenseIndex::new(&cur);
        let mut seeds: Vec<u64> = cur
            .entities
            .iter()
            .filter(|(&id, r)| record_defect(&ix, id, r).is_some())
            .map(|(&id, _)| id)
            .collect();
        drop(ix);
        seeds.append(&mut emptied);
        if seeds.is_empty() {
            match cycle(&cur) {
                Some(c) => seeds.push(c),
                None => break,
            }
        }
        // upward closure over the original file's referrers; a presentation
        // record listing a removed record among others (the styled items of
        // a presentation representation, the items of a layer) only loses
        // that list element – one damaged colour must not cost all colours
        let mut stack = seeds;
        while let Some(id) = stack.pop() {
            if !removed.insert(id) {
                continue;
            }
            if let Some(r) = f.entities.get(&id) {
                if carries_shape(r) {
                    return Err(first);
                }
            }
            for &y in referrers.get(&id).map(|v| v.as_slice()).unwrap_or(&[]) {
                if removed.contains(&y) {
                    continue;
                }
                if f.entities
                    .get(&y)
                    .is_some_and(|r| presentation(r) && only_in_lists(r, id))
                {
                    edited.insert(y);
                } else {
                    stack.push(y);
                }
            }
        }
        cur.entities.retain(|id, _| !removed.contains(id));
        for &y in &edited {
            if let Some(r) = cur.entities.get_mut(&y) {
                if drop_list_refs(r, &removed) {
                    emptied.push(y);
                }
            }
        }
    }
    if model_defect(&cur).is_some() {
        return Err(first);
    }
    let removed_ids: Vec<u64> = removed
        .iter()
        .copied()
        .filter(|id| f.entities.contains_key(id))
        .collect();
    let presentation_removed = removed_ids
        .iter()
        .filter(|id| presentation(&f.entities[id]))
        .count();
    let lists_edited = edited.iter().filter(|y| !removed.contains(y)).count();
    Ok(Some(Pruned {
        file: cur,
        removed: removed_ids.len(),
        first_defect: first,
        presentation_removed,
        lists_edited,
    }))
}

/// Every reference of `r` to `x` is an element of a top-level list
/// parameter with other elements.
fn only_in_lists(r: &Record, x: u64) -> bool {
    let parts: &[crate::p21::Part] = match r {
        Record::Simple(p) => std::slice::from_ref(p),
        Record::Complex(ps) => ps,
    };
    let mut ok = true;
    for p in parts {
        for prm in &p.params {
            match prm {
                Param::List(l) if l.len() >= 2 => {
                    for e in l {
                        if !matches!(e, Param::Ref(_)) {
                            e.for_each_ref(&mut |y| ok &= y != x);
                        }
                    }
                }
                other => other.for_each_ref(&mut |y| ok &= y != x),
            }
        }
    }
    ok
}

/// Remove the references to `gone` from the top-level lists of `r`; true
/// when a list became empty.
fn drop_list_refs(r: &mut Record, gone: &std::collections::HashSet<u64>) -> bool {
    let parts: &mut [crate::p21::Part] = match r {
        Record::Simple(p) => std::slice::from_mut(p),
        Record::Complex(ps) => ps,
    };
    let mut emptied = false;
    for p in parts {
        for prm in &mut p.params {
            if let Param::List(l) = prm {
                let n = l.len();
                l.retain(|e| !matches!(e, Param::Ref(y) if gone.contains(y)));
                emptied |= n > 0 && l.is_empty();
            }
        }
    }
    emptied
}

/// An entity on a reference cycle (iterative three-colour DFS over a dense
/// adjacency array: run 12 replaced the hash map / per-node vectors, 43 →
/// ≈ 10 ms on a 100 k-record file; same visiting order, same answer).
pub fn cycle(f: &StepFile) -> Option<u64> {
    let ids: Vec<u64> = f.entities.keys().copied().collect();
    let n = ids.len();
    // CSR adjacency in reference order; dangling references dropped
    // id → position: a table when ids are dense, binary search otherwise
    let max = ids.last().copied().unwrap_or(0) as usize;
    let table: Vec<u32> = if max <= 4 * n + 1024 {
        let mut t = vec![u32::MAX; max + 1];
        for (k, &id) in ids.iter().enumerate() {
            t[id as usize] = k as u32;
        }
        t
    } else {
        vec![]
    };
    let pos = |x: u64| -> Option<u32> {
        if table.is_empty() {
            ids.binary_search(&x).ok().map(|k| k as u32)
        } else {
            table.get(x as usize).copied().filter(|&k| k != u32::MAX)
        }
    };
    let mut start: Vec<u32> = Vec::with_capacity(n + 1);
    let mut adj: Vec<u32> = Vec::with_capacity(n * 3);
    for r in f.entities.values() {
        start.push(adj.len() as u32);
        r.for_each_ref(&mut |x| {
            if let Some(k) = pos(x) {
                adj.push(k);
            }
        });
    }
    start.push(adj.len() as u32);
    // 0 = new, 1 = on the stack, 2 = done
    let mut state: Vec<u8> = vec![0; n];
    let mut stack: Vec<(u32, u32)> = vec![];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        stack.push((root as u32, start[root]));
        while let Some(top) = stack.last_mut() {
            let (v, k) = *top;
            if k < start[v as usize + 1] {
                top.1 += 1;
                let c = adj[k as usize] as usize;
                match state[c] {
                    1 => return Some(ids[c]),
                    0 => {
                        state[c] = 1;
                        stack.push((c as u32, start[c]));
                    }
                    _ => {}
                }
            } else {
                state[v as usize] = 2;
                stack.pop();
            }
        }
    }
    None
}

/// Vetting outcome of a model as the 3D view reports it (run 12): the same
/// decision the board STEP export takes, so the viewer can say up front which
/// models the board file will carry pruned or leave out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VetStatus {
    /// No defect found.
    #[default]
    Clean,
    /// Damaged records outside the shape removed ([`prune`]); the view
    /// meshes the pruned model, the board export merges it.
    Pruned {
        removed: usize,
        first_defect: String,
    },
    /// Damage inside the shape: the board export leaves the model out; the
    /// view still meshes what it can of the original.
    Defective(String),
}

impl VetStatus {
    /// Short tag stored in the mesh cache (`"clean"`, `"pruned"`, `"defective"`).
    pub fn tag(&self) -> &'static str {
        match self {
            VetStatus::Clean => "clean",
            VetStatus::Pruned { .. } => "pruned",
            VetStatus::Defective(_) => "defective",
        }
    }
    /// One line for reports (empty for a clean model).
    pub fn line(&self) -> String {
        match self {
            VetStatus::Clean => String::new(),
            VetStatus::Pruned {
                removed,
                first_defect,
            } => {
                format!("vetting: {removed} damaged record(s) outside the shape removed (board STEP merges the pruned model) – first defect: {first_defect}")
            }
            VetStatus::Defective(e) => {
                format!("vetting: damage inside the shape, model left out of the board STEP – {e}")
            }
        }
    }
}

/// Vet a model for the 3D view: the status and, when pruned, the pruned file.
pub fn vet(f: &StepFile) -> (VetStatus, Option<StepFile>) {
    match prune(f) {
        Ok(None) => (VetStatus::Clean, None),
        Ok(Some(p)) => (
            VetStatus::Pruned {
                removed: p.removed,
                first_defect: p.first_defect,
            },
            Some(p.file),
        ),
        Err(e) => (VetStatus::Defective(e), None),
    }
}

/// One model of a scene's model list ([`model_list`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelEntry {
    /// Model key as in [`crate::assembly::Placement::model`].
    pub model: String,
    /// Vetting tag ([`VetStatus::tag`]): `"clean"`, `"pruned"`, `"defective"`,
    /// or `"unknown"` when the caller has no tag (not meshed yet, external
    /// mesh, cache entry written before run 12).
    pub tag: String,
    /// Designators placing this model, in natural order (R2 before R10).
    pub refdes: Vec<String>,
    /// Native tessellation was incomplete (failed faces or placeholder
    /// boxes, [`crate::glb::GlbMeta::needs_fallback`]): the view may offer the
    /// external-mesher fallback for this model (run 14). False when unknown.
    pub needs_fallback: bool,
}

/// Scene-level vetting summary for the 3D view's model list (run 13): every
/// model of the placements once, with its tag and the designators using it.
/// Order: defective, pruned, unknown, clean; then by model key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelList {
    pub entries: Vec<ModelEntry>,
}

impl ModelList {
    fn with_tag<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a ModelEntry> + 'a {
        self.entries.iter().filter(move |e| e.tag == tag)
    }
    /// Models the board STEP export leaves out.
    pub fn defective(&self) -> impl Iterator<Item = &ModelEntry> {
        self.with_tag("defective")
    }
    /// Models the board STEP export merges pruned.
    pub fn pruned(&self) -> impl Iterator<Item = &ModelEntry> {
        self.with_tag("pruned")
    }
    /// Models without a tag.
    pub fn unknown(&self) -> impl Iterator<Item = &ModelEntry> {
        self.with_tag("unknown")
    }
    /// Models whose native mesh is incomplete (fallback mesher candidates).
    pub fn needing_fallback(&self) -> impl Iterator<Item = &ModelEntry> {
        self.entries.iter().filter(|e| e.needs_fallback)
    }
    /// Designators whose model the board STEP export leaves out (natural order).
    pub fn left_out_refdes(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .defective()
            .flat_map(|e| e.refdes.iter().cloned())
            .collect();
        v.sort_by(|a, b| natural_cmp(a, b));
        v
    }
    /// Report lines, one per model that is not clean or needs the fallback
    /// mesher; empty when none.
    pub fn lines(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.tag != "clean" || e.needs_fallback)
            .map(|e| {
                let what = match e.tag.as_str() {
                    "defective" => "left out of the board STEP",
                    "pruned" => "merged pruned into the board STEP",
                    "clean" => "clean",
                    _ => "not vetted yet",
                };
                let fb = if e.needs_fallback {
                    ", 3D mesh incomplete (fallback mesher)"
                } else {
                    ""
                };
                format!(
                    "{} ({}): {what}{fb} – {}",
                    e.model,
                    e.tag,
                    e.refdes.join(", ")
                )
            })
            .collect()
    }
}

/// Natural order of designators: digit runs compare by value (`R2 < R10`).
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.as_bytes(), b.as_bytes());
    loop {
        match (x.first(), y.first()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let n = x.iter().take_while(|c| c.is_ascii_digit()).count();
                let m = y.iter().take_while(|c| c.is_ascii_digit()).count();
                let (dx, dy) = (&x[..n], &y[..m]);
                // compare by value without parsing (no overflow): strip leading zeros
                let tx = &dx[dx.iter().take_while(|c| **c == b'0').count()..];
                let ty = &dy[dy.iter().take_while(|c| **c == b'0').count()..];
                let o = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if o != Ordering::Equal {
                    return o;
                }
                x = &x[n..];
                y = &y[m..];
            }
            (Some(p), Some(q)) => {
                if p != q {
                    return p.cmp(q);
                }
                x = &x[1..];
                y = &y[1..];
            }
        }
    }
}

/// Build the scene's model list. `tag_of(model)` returns the vetting tag of a
/// model key (e.g. `GlbMeta::vet` of its cache entry), `None` or an empty
/// string when unknown.
pub fn model_list(
    placements: &[crate::assembly::Placement],
    tag_of: &dyn Fn(&str) -> Option<String>,
) -> ModelList {
    model_list_meta(placements, &|m: &str| {
        tag_of(m).map(|vet| crate::glb::GlbMeta {
            vet,
            ..Default::default()
        })
    })
}

/// [`model_list`] from the cache metadata of each model (`GlbMeta` of its
/// .glb entry): tag from `vet`, `needs_fallback` from
/// [`crate::glb::GlbMeta::needs_fallback`]. Order: defective, pruned, unknown,
/// clean; within a tag, models needing the fallback first, then by key.
pub fn model_list_meta(
    placements: &[crate::assembly::Placement],
    meta_of: &dyn Fn(&str) -> Option<crate::glb::GlbMeta>,
) -> ModelList {
    let mut by: std::collections::BTreeMap<&str, Vec<String>> = std::collections::BTreeMap::new();
    for p in placements {
        by.entry(p.model.as_str())
            .or_default()
            .push(p.refdes.clone());
    }
    let rank = |t: &str| match t {
        "defective" => 0,
        "pruned" => 1,
        "clean" => 3,
        _ => 2,
    };
    let mut entries: Vec<ModelEntry> = by
        .into_iter()
        .map(|(model, mut refdes)| {
            refdes.sort_by(|a, b| natural_cmp(a, b));
            refdes.dedup();
            let meta = meta_of(model);
            let needs_fallback = meta.as_ref().is_some_and(|m| m.needs_fallback());
            let tag = match meta.map(|m| m.vet) {
                Some(t) if matches!(t.as_str(), "clean" | "pruned" | "defective") => t,
                _ => "unknown".to_string(),
            };
            ModelEntry {
                model: model.to_string(),
                tag,
                refdes,
                needs_fallback,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        rank(&a.tag)
            .cmp(&rank(&b.tag))
            .then_with(|| b.needs_fallback.cmp(&a.needs_fallback))
            .then_with(|| a.model.cmp(&b.model))
    });
    ModelList { entries }
}
