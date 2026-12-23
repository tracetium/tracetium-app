//! The read-only tools of the harness libraries (`.TrHlib`, QUEUE Q-216 phase 4): `harness_library_summary`,
//! `connector_family`, `mating_parts` and `contact_options`. They call the lookups Properties › HARNESS uses
//! (`tr_ui::harness_use`, `tr_model::harness_lookup`) over the libraries in use: the open assembly's own list first,
//! then Tools › Preferences › Harness Libraries (spec §5.7). Nothing is written, Messages stay as they are; a library
//! is read for the one call. A path from the client is read only when it is a library in use or lies inside the
//! open project's folder.

use std::path::{Path, PathBuf};

use crate::safety;
use crate::session::{board_doc, failed, no_project, norm, ok, paged, ToolError, ToolResult};
use serde_json::{json, Value};
use tr_model::harness_lib::{HarnessLibrary, Plating};
use tr_model::harness_lookup::{self, BoardLookup, MateOption, Wire};
use tr_model::units::{mm, to_mm};
use tr_ui::harness_use::{self, ConnectorView, LibsInUse};
use tr_ui::project::OpenProject;
use tr_ui::TracetiumApp;

/// The libraries in use for this call, read now.
struct Libraries {
    paths: Vec<String>,
    /// The open assembly whose own list comes first.
    assembly: Option<String>,
    used: LibsInUse,
    /// One sentence per listed file that could not be read.
    not_read: Vec<String>,
}

impl Libraries {
    fn read(app: &TracetiumApp) -> Libraries {
        let prefs = &app.autosave.prefs.harness_libraries;
        let assembly = app.focused_assembly().or_else(|| {
            let mut keys = app.assembly_docs.keys();
            match (keys.next(), keys.next()) {
                (Some(k), None) => Some(k.clone()),
                _ => None,
            }
        });
        let paths = match assembly.as_ref().and_then(|k| app.assembly_docs.get(k)) {
            Some(d) => d.assembly().harness_libraries_in_use(&d.dir(), prefs),
            None => prefs.clone(),
        };
        let mut used = LibsInUse::default();
        let mut lines = Vec::new();
        used.refresh(&paths, 0.0, &mut lines);
        let not_read = lines
            .into_iter()
            .map(|l| l.trim_start_matches("[Warning] ").to_string())
            .collect();
        Libraries {
            paths,
            assembly,
            used,
            not_read,
        }
    }

    fn none_in_use(&self) -> Option<ToolError> {
        self.paths.is_empty().then(|| {
            ToolError::new("not_found", "No harness library is in use").hint(
                "the user lists .TrHlib files in Tools › Preferences… › Harness Libraries (or an assembly lists its own)",
            )
        })
    }

    fn json(&self) -> Value {
        json!({"libraries": self.paths, "libraries_of_assembly": self.assembly, "not_read": self.not_read})
    }
}

fn merge(mut data: Value, more: Value) -> Value {
    if let (Some(d), Value::Object(m)) = (data.as_object_mut(), more) {
        d.extend(m);
    }
    data
}

/// Same file: both resolved (links followed when the file is there), else compared as absolute paths.
fn same_file(a: &Path, b: &Path) -> bool {
    let resolve = |p: &Path| p.canonicalize().or_else(|_| std::path::absolute(p)).ok();
    match (resolve(a), resolve(b)) {
        (Some(x), Some(y)) => norm(&x.to_string_lossy()) == norm(&y.to_string_lossy()),
        _ => false,
    }
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn harness_library_summary(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let name = str_arg(args, "path").ok_or_else(|| ToolError::new("invalid", "path is missing"))?;
    let given = Path::new(name);
    let ext_ok = given.extension().is_some_and(|e| {
        e.to_string_lossy()
            .eq_ignore_ascii_case(tr_model::harness_lib_file::EXTENSION)
    });
    if !ext_ok {
        return Err(ToolError::new(
            "invalid",
            format!("{name} is not a harness library – the file ends in .TrHlib"),
        ));
    }
    let project_dir = app.project.as_ref().map(|p| p.dir.clone());
    let path: PathBuf = match (&project_dir, given.is_absolute()) {
        (Some(dir), false) => dir.join(given),
        _ => given.to_path_buf(),
    };
    let libs = Libraries::read(app);
    let position = libs
        .paths
        .iter()
        .position(|p| same_file(Path::new(p), &path));
    if position.is_none() {
        let inside = project_dir
            .as_ref()
            .is_some_and(|dir| safety::inside_folder(dir, &path).is_ok());
        if !inside {
            return Err(ToolError::new(
                "not_allowed",
                format!(
                    "{name} is neither a harness library in use nor inside the open project's folder – this tool reads only those"
                ),
            )
            .hint(if libs.paths.is_empty() {
                "no harness library is in use (Tools › Preferences… › Harness Libraries)".to_string()
            } else {
                format!("libraries in use: {}", libs.paths.join(", "))
            }));
        }
    }
    let bytes = std::fs::read(&path)
        .map_err(|e| failed(format!("harness library {} not read: {e}", path.display())))?;
    let lib = HarnessLibrary::from_bytes(&bytes)
        .map_err(|e| failed(format!("harness library {}: {e}", path.display())))?;
    let incomplete: Vec<Value> = lib
        .incomplete()
        .iter()
        .map(|r| json!({"path": r.path, "id": r.id.to_string(), "missing": r.missing}))
        .collect();
    let families: Vec<Value> = lib
        .families
        .iter()
        .map(|f| {
            json!({"id": f.id.to_string(), "name": f.name, "maker": f.maker, "pitch_mm": to_mm(f.pitch),
                "rows": f.rows, "keying": f.keying})
        })
        .collect();
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let text = format!(
        "Harness library {} ({file}): {} families, {} housings, {} contacts, {} board MPNs{}{}",
        lib.name,
        lib.families.len(),
        lib.housings.len(),
        lib.contacts.len(),
        lib.board_mpns.len(),
        if incomplete.is_empty() {
            String::new()
        } else {
            format!(
                ", {} incomplete rows (skipped by the lookups)",
                incomplete.len()
            )
        },
        match position {
            Some(i) => format!(" – in use, {} of {}", i + 1, libs.paths.len()),
            None => " – not in use".to_string(),
        }
    );
    ok(
        text,
        json!({
            "path": path.display().to_string(),
            "in_use": position.is_some(),
            "position": position.map(|i| i + 1),
            "id": lib.id.to_string(),
            "name": lib.name,
            "counts": {"families": lib.families.len(), "housings": lib.housings.len(),
                "contacts": lib.contacts.len(), "board_mpns": lib.board_mpns.len()},
            "families": families,
            "incomplete": incomplete,
        }),
    )
}

/// `project` names the project open in the window (its file, file name or name); omitted = the open project.
fn project_arg(p: &OpenProject, args: &Value) -> Result<(), ToolError> {
    let Some(name) = str_arg(args, "project") else {
        return Ok(());
    };
    let file_name = p
        .file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if norm(name) == norm(&p.file.to_string_lossy())
        || file_name.eq_ignore_ascii_case(name)
        || p.project.name.eq_ignore_ascii_case(name)
        || same_file(Path::new(name), &p.file)
    {
        return Ok(());
    }
    Err(ToolError::new(
        "not_found",
        format!("The project {name:?} is not open in the window – this tool reads the boards of the open project"),
    )
    .hint(format!(
        "open project: {}; another one opens with open_project",
        p.file.display()
    )))
}

/// The board component `designator` of the open project's board and its lookup as Properties › HARNESS shows it.
fn connector(
    app: &mut TracetiumApp,
    args: &Value,
    libs: &Libraries,
) -> Result<(String, String, ConnectorView), ToolError> {
    let mpn_params = app.autosave.prefs.connector_mpn_params.clone();
    let p = app.project.as_mut().ok_or_else(no_project)?;
    project_arg(p, args)?;
    let doc = board_doc(p, args)?;
    let designator = str_arg(args, "designator")
        .ok_or_else(|| ToolError::new("invalid", "designator is missing"))?
        .to_string();
    let lb = match p.load_board(&doc) {
        Ok(lb) => lb,
        Err(e) => return Err(failed(e.clone())),
    };
    let b = lb.board();
    // the exact designator, else the only one that differs in case
    let found = b.component_by_designator(&designator).or_else(|| {
        let mut same = b
            .components()
            .iter()
            .filter(|c| c.designator.eq_ignore_ascii_case(&designator));
        match (same.next(), same.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    });
    let Some(c) = found else {
        let mut names: Vec<&str> = b
            .components()
            .iter()
            .map(|c| c.designator.as_str())
            .collect();
        names.sort_unstable();
        names.truncate(40);
        return Err(ToolError::new(
            "not_found",
            format!("The board {doc} has no component {designator}"),
        )
        .hint(format!("components: {}", names.join(", "))));
    };
    if let Some(e) = libs.none_in_use() {
        return Err(e);
    }
    let view = harness_use::connector_view(&libs.used, &mpn_params, b, c)
        .ok_or_else(|| libs.none_in_use().unwrap_or_else(|| failed("no library")))?;
    Ok((doc, c.designator.clone(), view))
}

fn lookup_json(l: &BoardLookup) -> Value {
    let family = l.found.as_ref().map(|m| {
        json!({
            "name": m.facts.family_name,
            "id": m.facts.family.map(|f| f.to_string()),
            "library": m.library_name,
            "row": m.row.to_string(),
            "role": m.facts.role.map(|r| r.as_str()),
            "positions": m.facts.positions,
            "rows": m.facts.rows,
            "keying": m.facts.keying,
        })
    });
    json!({
        "mpn": l.mpn,
        "mpn_parameter": l.mpn_param,
        "maker": l.maker,
        "known": l.found.is_some(),
        "family": family,
        "reason": l.reason,
        "warnings": l.warnings,
        "notes": l.notes,
    })
}

fn mate_json(m: &MateOption) -> Value {
    let mismatch = match m.compat {
        harness_lookup::Compat::Incompatible(x) => Some(x.to_string()),
        _ => None,
    };
    json!({
        "mpn": m.mpn,
        "maker": m.maker,
        "library": m.library_name,
        "housing": m.housing.to_string(),
        "compat": m.compat.word(),
        "offered": m.compat.offered(),
        "mismatch": mismatch,
        "reason": m.reason,
    })
}

fn family_text(designator: &str, l: &BoardLookup) -> String {
    match &l.found {
        Some(m) => format!(
            "{designator}: family {} ({}, {} positions) from {} – MPN {}",
            m.facts.family_name,
            m.facts.role.map_or("no role", |r| r.as_str()),
            m.facts.positions,
            m.library_name,
            l.mpn
        ),
        None => format!("{designator}: unknown family – {}", l.reason),
    }
}

pub(crate) fn connector_family(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let libs = Libraries::read(app);
    let (doc, designator, view) = connector(app, args, &libs)?;
    let data = merge(
        json!({"document": doc, "designator": designator}),
        lookup_json(&view.lookup),
    );
    ok(
        family_text(&designator, &view.lookup),
        merge(data, libs.json()),
    )
}

pub(crate) fn mating_parts(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let libs = Libraries::read(app);
    let (doc, designator, view) = connector(app, args, &libs)?;
    let offered = view.mates.iter().filter(|m| m.compat.offered()).count();
    let mates: Vec<Value> = view.mates.iter().map(mate_json).collect();
    let (total, shown) = paged(mates, args);
    let text = if view.lookup.found.is_some() {
        format!(
            "{}; {offered} mating housing(s) offered (verified / suggestion), {} housing(s) judged",
            family_text(&designator, &view.lookup),
            total
        )
    } else {
        format!(
            "{} – no mating parts without a family",
            family_text(&designator, &view.lookup)
        )
    };
    let data = json!({
        "document": doc,
        "designator": designator,
        "lookup": lookup_json(&view.lookup),
        "offered": offered,
        "total": total,
        "mates": shown,
    });
    ok(text, merge(data, libs.json()))
}

pub(crate) fn contact_options(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let mpn = str_arg(args, "housing_mpn")
        .ok_or_else(|| ToolError::new("invalid", "housing_mpn is missing"))?;
    let area_um2 = args
        .get("wire_um2")
        .and_then(Value::as_f64)
        .filter(|a| *a >= 1.0)
        .ok_or_else(|| {
            ToolError::new(
                "invalid",
                "wire_um2 is missing – give the wire's cross-section in µm² (0.5 mm² = 500000)",
            )
        })?
        .round() as u64;
    let insulation_mm = args
        .get("insulation")
        .and_then(Value::as_f64)
        .filter(|d| *d > 0.0)
        .ok_or_else(|| {
            ToolError::new(
                "invalid",
                "insulation is missing – give the wire's insulation diameter in mm",
            )
        })?;
    let mate_plating = match str_arg(args, "mate_plating") {
        None => None,
        Some(w) => Some(Plating::from_word(w).ok_or_else(|| {
            ToolError::new(
                "invalid",
                format!("mate_plating {w:?} is not one of Sn, Au, Ag, other"),
            )
        })?),
    };
    let libs = Libraries::read(app);
    if let Some(e) = libs.none_in_use() {
        return Err(e);
    }
    let refs = libs.used.libs();
    let Some((li, housing)) = harness_lookup::find_housing(&refs, mpn) else {
        return Err(ToolError::new(
            "not_found",
            format!("No housing {mpn:?} in the harness libraries in use"),
        )
        .hint(format!("libraries in use: {}", libs.paths.join(", "))));
    };
    let wire = Wire {
        area_um2,
        insulation: mm(insulation_mm),
    };
    let r = harness_lookup::contact_options(refs[li].lib, housing, wire, mate_plating);
    let fits: Vec<Value> = r
        .fits
        .iter()
        .map(|f| {
            json!({"id": f.id.to_string(), "mpn": f.mpn, "maker": f.maker,
                "plating": f.plating.map(Plating::as_str), "rating_ma": f.rating_ma, "warning": f.warning})
        })
        .collect();
    let rejected: Vec<Value> = r
        .rejected
        .iter()
        .map(|c| json!({"id": c.id.to_string(), "mpn": c.mpn, "reason": c.reason}))
        .collect();
    let wire_text = format!(
        "{} wire, {} mm insulation",
        harness_lookup::mm2_text(area_um2),
        insulation_mm
    );
    let text = if r.fits.is_empty() {
        format!("{}: no contact fits – {}", housing.mpn, r.reason)
    } else {
        format!(
            "{} ({}): {} contact(s) take a {wire_text}, {} do not",
            housing.mpn,
            refs[li].name,
            r.fits.len(),
            r.rejected.len()
        )
    };
    let data = json!({
        "housing": {"mpn": housing.mpn, "maker": housing.maker, "id": housing.id.to_string(),
            "library": refs[li].name},
        "wire": {"area_um2": area_um2, "insulation_mm": insulation_mm},
        "mate_plating": mate_plating.map(Plating::as_str),
        "fits": fits,
        "rejected": rejected,
        "reason": r.reason,
    });
    ok(text, merge(data, libs.json()))
}
