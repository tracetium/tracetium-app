//! The sheet files of a design.
//!
//! A sheet file may be used several times (several sheet symbols name it, or a parent of it is used several
//! times): the drawing is one, the annotation – reference and unit of every symbol – is stored per placement
//! ([`placements`]). The model holds ONE sheet per file; [`show_placement`] says which placement's annotation that
//! sheet shows (the first one after [`read_design`]), and the writer saves an edited reference into that placement.

use crate::sch_read::{read_sch_bytes, ReadError, SheetFile};
use std::path::{Path, PathBuf};
use tr_model::sch::SchKind;

/// One sheet file of a design.
#[derive(Debug)]
pub struct DesignSheet {
    /// Path relative to the root sheet's folder, as the sheet symbols name it (`/` separators); the root sheet's
    /// own file name for the root.
    pub doc: String,
    pub path: PathBuf,
    pub file: Result<SheetFile, String>,
    /// Every placement of this file in the design: the chain of sheet-symbol uuids from the root sheet, each with
    /// a leading `/` (empty for the root sheet). A file placed three times has three chains.
    pub chains: Vec<String>,
}

/// Most sheet files one design may hold (a runaway guard, far above real designs).
pub const MAX_SHEETS: usize = 2000;

/// Read the root sheet and every sheet file reached through sheet symbols. Each file is read once, however many
/// sheet symbols point to it; a missing or unreadable child is listed with its error text and the rest still loads.
pub fn read_design(root: &Path) -> Result<Vec<DesignSheet>, String> {
    let dir = root.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let read = |doc: &str, path: &Path| -> Result<SheetFile, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        read_sch_bytes(doc, bytes).map_err(|e: ReadError| format!("{}: {e}", path.display()))
    };
    let first = read(&name, root)?;
    let mut out = vec![DesignSheet {
        doc: name,
        path: root.to_path_buf(),
        file: Ok(first),
        chains: vec![String::new()],
    }];
    let mut i = 0;
    while i < out.len() && out.len() < MAX_SHEETS {
        let children: Vec<String> = match &out[i].file {
            Ok(f) => f
                .sheet
                .of_kind(SchKind::SheetFileName)
                .map(|o| o.text.replace('\\', "/"))
                .collect(),
            Err(_) => Vec::new(),
        };
        // a child's own children are named relative to the child's folder
        let base = out[i]
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dir.clone());
        for c in children {
            let path: PathBuf = base.join(c.split('/').collect::<PathBuf>());
            if out.iter().any(|s| s.path == path) {
                continue;
            }
            let doc = path
                .strip_prefix(&dir)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| c.clone());
            let file = read(&doc, &path);
            out.push(DesignSheet {
                doc,
                path,
                file,
                chains: Vec::new(),
            });
        }
        i += 1;
    }
    place(&mut out);
    show_first_placement(&mut out);
    Ok(out)
}

/// Fill [`DesignSheet::chains`]: walk the sheet symbols from the root, breadth first (bounded: a file that
/// contains itself stops at depth 32).
fn place(design: &mut [DesignSheet]) {
    // (file index, chain)
    let mut todo: Vec<(usize, String, usize)> = vec![(0, String::new(), 0)];
    let mut k = 0;
    while k < todo.len() && todo.len() < 100_000 {
        let (fi, chain, depth) = todo[k].clone();
        k += 1;
        if depth >= 32 {
            continue;
        }
        let base = design[fi]
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let mut next: Vec<(PathBuf, String)> = Vec::new();
        if let Ok(f) = &design[fi].file {
            for sym in f.sheet.of_kind(SchKind::SheetSymbol) {
                let Some(file) = f
                    .sheet
                    .children(sym.id)
                    .find(|o| o.kind == SchKind::SheetFileName)
                else {
                    continue;
                };
                let rel: PathBuf = file.text.replace('\\', "/").split('/').collect();
                let uid = sym.props.get("UniqueID").unwrap_or_default();
                next.push((base.join(rel), format!("{chain}/{uid}")));
            }
        }
        for (path, chain) in next {
            if let Some(ci) = design.iter().position(|s| s.path == path) {
                design[ci].chains.push(chain.clone());
                todo.push((ci, chain, depth + 1));
            }
        }
    }
}

/// What the files store per placement of a symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub reference: String,
    pub unit: i32,
    pub value: Option<String>,
    pub footprint: Option<String>,
}

/// Every symbol in every placement of its sheet: key = (chain of sheet-symbol uuids, symbol uuid).
pub fn placements(design: &[DesignSheet]) -> std::collections::HashMap<(String, String), Placed> {
    let mut m = std::collections::HashMap::new();
    let root_uuid = match design.first().map(|s| &s.file) {
        Some(Ok(f)) => f.uuid.clone(),
        _ => String::new(),
    };
    let prefix = format!("/{root_uuid}");
    for s in design {
        let Ok(f) = &s.file else { continue };
        for i in &f.instances {
            let chain = if i.rooted {
                // other projects that share this sheet file have paths under other root uuids
                match i.path.strip_prefix(&prefix) {
                    Some(rest) if rest.is_empty() || rest.starts_with('/') => rest.to_string(),
                    _ => continue,
                }
            } else {
                i.path.clone()
            };
            m.insert(
                (chain, i.symbol.clone()),
                Placed {
                    reference: i.reference.clone(),
                    unit: i.unit,
                    value: i.value.clone(),
                    footprint: i.footprint.clone(),
                },
            );
        }
    }
    m
}

/// The designator of every symbol in every placement of its sheet (the form the connectivity engine takes).
pub fn instance_designators(
    design: &[DesignSheet],
) -> std::collections::HashMap<(String, String), String> {
    placements(design)
        .into_iter()
        .map(|(k, p)| (k, p.reference))
        .collect()
}

/// The unit of every symbol in every placement of its sheet.
pub fn instance_units(design: &[DesignSheet]) -> std::collections::HashMap<(String, String), i32> {
    placements(design)
        .into_iter()
        .map(|(k, p)| (k, p.unit))
        .collect()
}

/// Every bus alias of the design (alias name → members); a name defined in several sheet files keeps its first
/// definition.
pub fn bus_aliases(design: &[DesignSheet]) -> std::collections::HashMap<String, Vec<String>> {
    let mut m = std::collections::HashMap::new();
    for s in design {
        if let Ok(f) = &s.file {
            for (name, members) in &f.bus_aliases {
                m.entry(name.clone()).or_insert_with(|| members.clone());
            }
        }
    }
    m
}

/// The root sheet file's own uuid: the first part of every stored sheet path in formats 7.0 and newer.
pub fn root_uuid(design: &[DesignSheet]) -> String {
    match design.first().map(|s| &s.file) {
        Some(Ok(f)) => f.uuid.clone(),
        _ => String::new(),
    }
}

/// A placement's chain of sheet-symbol uuids as the sheet names along it: `/Load2/`, `/Amp/Left/` (`/` for the
/// root sheet) – the way the other program names a sheet placement in its reports. A link of the chain that is not
/// found shows its uuid.
pub fn chain_label(design: &[DesignSheet], chain: &str) -> String {
    let mut out = String::from("/");
    let mut at = 0usize;
    for uid in chain.split('/').filter(|u| !u.is_empty()) {
        let mut name = uid.to_string();
        let mut next = None;
        if let Some(Ok(f)) = design.get(at).map(|s| &s.file) {
            if let Some(sym) = f
                .sheet
                .of_kind(SchKind::SheetSymbol)
                .find(|o| o.props.get("UniqueID") == Some(uid))
            {
                for k in f.sheet.children(sym.id) {
                    match k.kind {
                        SchKind::SheetName => name = k.text.clone(),
                        SchKind::SheetFileName => {
                            let rel: PathBuf = k.text.replace('\\', "/").split('/').collect();
                            let path = design[at]
                                .path
                                .parent()
                                .map(Path::to_path_buf)
                                .unwrap_or_default()
                                .join(rel);
                            next = design.iter().position(|s| s.path == path);
                        }
                        _ => {}
                    }
                }
            }
        }
        out.push_str(&name);
        out.push('/');
        match next {
            Some(n) => at = n,
            None => at = usize::MAX,
        }
    }
    out
}

/// What a symbol's own lists say (the values a sheet read alone shows): reference, unit, value, footprint.
fn own_fields(f: &SheetFile, object: usize) -> Option<Placed> {
    let crate::sch_read::Link::Root(r) = *f.links.get(object)? else {
        return None;
    };
    let src = f.doc.src();
    let node = f.doc.root()?.items().get(r as usize)?;
    let prop = |name: &str| {
        node.children(src, "property")
            .find(|p| p.arg(src, 0).as_deref() == Some(name))
            .and_then(|p| p.arg(src, 1))
            .map(|v| v.into_owned())
    };
    Some(Placed {
        reference: prop("Reference").unwrap_or_default(),
        unit: node
            .prop(src, "unit")
            .and_then(|u| u.parse().ok())
            .unwrap_or(1),
        value: prop("Value"),
        footprint: prop("Footprint"),
    })
}

/// Make the model sheet of `design[index]` show the annotation of one of its placements (`chain`: an entry of
/// [`DesignSheet::chains`]): the references and units stored for that placement (format 6.0: values and footprints
/// too). A symbol the files hold nothing for in that placement shows its own properties. The file's text is not
/// touched; [`SheetFile::shown`] remembers the placement for the writer. `false`: no such sheet or placement.
pub fn show_placement(design: &mut [DesignSheet], index: usize, chain: &str) -> bool {
    if !design
        .get(index)
        .is_some_and(|s| s.file.is_ok() && s.chains.iter().any(|c| c == chain))
    {
        return false;
    }
    let table = placements(design);
    let root = root_uuid(design);
    let Ok(f) = &mut design[index].file else {
        return false;
    };
    let rooted = match f.instances.first() {
        Some(i) => i.rooted,
        None => f.version >= crate::sch_write::INSTANCES_IN_SYMBOL,
    };
    f.shown = Some(if rooted {
        format!("/{root}{chain}")
    } else {
        chain.to_string()
    });
    let ids: Vec<(tr_model::sch::SchId, Placed)> = f
        .sheet
        .of_kind(SchKind::Component)
        .filter_map(|c| {
            let uid = c.props.get("UniqueID")?.to_string();
            let own = own_fields(f, c.id.0 as usize);
            let placed = match (table.get(&(chain.to_string(), uid)), own) {
                // (values and footprints are per placement in format 6.0 only: there a placement without its
                // own value shows the symbol's; newer files keep the symbol's fields as they were read)
                (Some(t), Some(own)) if !rooted => Placed {
                    reference: t.reference.clone(),
                    unit: t.unit,
                    value: t.value.clone().or(own.value),
                    footprint: t.footprint.clone().or(own.footprint),
                },
                (Some(t), _) => t.clone(),
                (None, Some(own)) => Placed {
                    value: own.value.filter(|_| !rooted),
                    footprint: own.footprint.filter(|_| !rooted),
                    ..own
                },
                (None, None) => return None,
            };
            Some((c.id, placed))
        })
        .collect();
    for (cid, placed) in ids {
        for o in f.sheet.objects.iter_mut().filter(|o| o.owner == Some(cid)) {
            let text = match (o.kind, o.name.as_str()) {
                (SchKind::Designator, _) => Some(placed.reference.clone()),
                (SchKind::Parameter, "Comment") => placed.value.clone(),
                (SchKind::Parameter, "Footprint") => placed.footprint.clone(),
                _ => None,
            };
            if let Some(t) = text {
                if o.text != t {
                    o.props.set("Text", t.clone());
                    o.text = t;
                }
            }
        }
        if let Some(c) = f.sheet.objects.get_mut(cid.0 as usize) {
            c.current_part = placed.unit;
        }
    }
    true
}

/// The placement the model sheet of `design[index]` shows, as an entry of its [`DesignSheet::chains`].
pub fn shown_chain(design: &[DesignSheet], index: usize) -> Option<String> {
    let s = design.get(index)?;
    let shown = s.file.as_ref().ok()?.shown.as_deref()?;
    let root = root_uuid(design);
    s.chains
        .iter()
        .find(|c| {
            shown == c.as_str()
                || shown
                    .strip_prefix('/')
                    .and_then(|r| r.strip_prefix(root.as_str()))
                    == Some(c.as_str())
        })
        .cloned()
}

/// A sheet shows the annotation of its first placement (the `Reference` property in the file is a copy of one
/// placement's reference, not the truth).
fn show_first_placement(design: &mut [DesignSheet]) {
    if placements(design).is_empty() {
        return;
    }
    for i in 0..design.len() {
        if let Some(chain) = design[i].chains.first().cloned() {
            show_placement(design, i, &chain);
        }
    }
}
