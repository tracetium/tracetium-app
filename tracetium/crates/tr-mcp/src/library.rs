//! Library tools (R14, QUEUE Q-300): `footprint_wizard` = Tools › IPC Compliant Footprint Wizard… › Finish without the
//! window. The input is typed into the wizard's own fields ([`WizardSpec`]), the window's maths makes the footprint and
//! the window's Finish writes it ([`OpenProject::add_generated_footprint`]); a project without footprint library gets
//! a new one ([`OpenProject::new_footprint_library`]). Nothing here computes a pad.
//! `import_library_items` (Q-301 step 4) = a `.kicad_mod` footprint file imported into a project PcbLib
//! ([`OpenProject::import_footprint`]); a `.kicad_sym` symbol file goes to [`crate::library_symbol::import_symbols`]
//! (Q-301 step 7). Every library tool is dispatched from session.rs by ONE arm ([`handles`]).
use crate::safety;
use crate::session::{failed, ok, ToolError, ToolResult};
use serde_json::{json, Map, Value};
use std::path::Path;
use tr_ui::fpwizard::WizardSpec;
use tr_ui::libimport::ImportError;
use tr_ui::project::OpenProject;
use tr_ui::TracetiumApp;

fn file_of(d: &str) -> &str {
    d.rsplit(['/', '\\']).next().unwrap_or(d)
}

/// The pin count of the call: a whole number 1 to 1000 (12, 12.0 and 1.2e1 are 12); anything else is refused, never
/// replaced by the family's default count.
fn pin_count(v: &Value) -> Result<u64, ToolError> {
    let n = v.as_u64().or_else(|| {
        v.as_f64()
            .filter(|f| f.fract() == 0.0 && (1.0..=1000.0).contains(f))
            .map(|f| f as u64)
    });
    match n {
        Some(n) if (1..=1000).contains(&n) => Ok(n),
        _ => Err(ToolError::new(
            "invalid",
            format!("pins: {v} is not a whole pin count from 1 to 1000"),
        )),
    }
}

/// The wizard input of the call (the window's fields as plain values).
fn spec_of(args: &Value) -> Result<WizardSpec, ToolError> {
    let text = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_string);
    let mut dims = Vec::new();
    if let Some(o) = args.get("dimensions").and_then(Value::as_object) {
        for (k, v) in o {
            dims.push((
                k.clone(),
                v.get("min").and_then(Value::as_f64),
                v.get("max").and_then(Value::as_f64),
            ));
        }
    }
    let ep = match args.get("exposed_pad") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match (
            v.get("x").and_then(Value::as_f64),
            v.get("y").and_then(Value::as_f64),
        ) {
            (Some(x), Some(y)) => Some(Some((x, y))),
            _ => {
                return Err(ToolError::new(
                    "invalid",
                    "exposed_pad must be {\"x\": mm, \"y\": mm}, or null for no exposed pad",
                ))
            }
        },
    };
    Ok(WizardSpec {
        family: text("family").unwrap_or_default(),
        kind: text("kind"),
        density: text("density"),
        dims,
        pins: match args.get("pins") {
            None | Some(Value::Null) => None,
            Some(v) => Some(pin_count(v)?),
        },
        pitch: args.get("pitch").and_then(Value::as_f64),
        ep,
        name: text("name"),
    })
}

/// The PcbLib documents of the project, in project order.
fn pcblibs(p: &OpenProject) -> Vec<String> {
    p.project
        .documents
        .iter()
        .map(|d| d.path.clone())
        .filter(|d| d.to_ascii_lowercase().ends_with(".pcblib"))
        .collect()
}

/// Tools › IPC Compliant Footprint Wizard… › Finish through a tool: the footprint goes into the PcbLib `library` (or
/// the project's first PcbLib; none → a new `<project>.PcbLib` in the project folder, joined to the project).
/// The library tools session.rs hands to [`call`] (one shared dispatch arm, G23 ceiling of session.rs).
pub fn handles(name: &str) -> bool {
    matches!(
        name,
        "footprint_wizard" | "create_symbol" | "import_library_items" | "set_footprint_model"
    )
}

/// Run the library tool `name` (one of [`handles`]).
pub fn call(app: &mut TracetiumApp, name: &str, args: &Value) -> ToolResult {
    match name {
        "footprint_wizard" => footprint_wizard(app, args),
        "create_symbol" => crate::library_symbol::create_symbol(app, args),
        "set_footprint_model" => set_footprint_model(app, args),
        _ => import_library_items(app, args),
    }
}

fn listed(libs: &[String]) -> String {
    if libs.is_empty() {
        "the project has no .PcbLib document".to_string()
    } else {
        format!("PcbLib documents of the project: {}", libs.join(", "))
    }
}

/// The footprint library a call writes to: `library` of the call (a .PcbLib document of the project, path or file
/// name), else the project's first; `target` None = the project has none.
struct Pick {
    libs: Vec<String>,
    wanted: bool,
    target: Option<String>,
}

fn pick_pcblib(p: &OpenProject, args: &Value) -> Result<Pick, ToolError> {
    let libs = pcblibs(p);
    let wanted = args
        .get("library")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let target = match wanted {
        Some(w) => Some(
            libs.iter()
                .find(|d| d.eq_ignore_ascii_case(w) || file_of(d).eq_ignore_ascii_case(w))
                .cloned()
                .ok_or_else(|| {
                    ToolError::new(
                        "unknown_document",
                        format!("The project has no footprint library {w:?}"),
                    )
                    .hint(format!(
                        "{}; add_existing_document brings a .PcbLib into the project",
                        listed(&libs)
                    ))
                })?,
        ),
        None => libs.first().cloned(),
    };
    Ok(Pick {
        wanted: wanted.is_some(),
        libs,
        target,
    })
}

/// A library inside the project folder, else `outside_project`.
fn writable(p: &OpenProject, doc: &str, libs: &[String]) -> Result<(), ToolError> {
    safety::inside_folder(&p.dir, &p.resolve(doc)).map_err(|e| {
        ToolError::new("outside_project", format!("{doc}: {e}")).hint(format!(
            "footprints are written only into a library inside the project folder; library can name another \
             one ({})",
            listed(libs)
        ))
    })?;
    Ok(())
}

pub fn footprint_wizard(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let Some(p) = app.project.as_mut() else {
        return Err(
            ToolError::new("no_project", "No project is open in the window")
                .hint("open one with the tool open_project"),
        );
    };
    let spec = spec_of(args)?;
    let Pick {
        libs,
        wanted,
        target,
    } = pick_pcblib(p, args)?;
    if target.is_none() && p.is_kicad() {
        return Err(ToolError::new(
            "invalid",
            "This project format has no PcbLib – the wizard writes footprints only into a .PcbLib",
        )
        .hint("add an existing .PcbLib with add_existing_document, or use a .PrjPcb project"));
    }
    let new_file = format!("{}.PcbLib", p.project.name);
    let doc_for_spec = target.clone().unwrap_or_else(|| new_file.clone());
    let w = spec
        .wizard(&doc_for_spec)
        .map_err(|e| ToolError::new("invalid", e))?;
    let g = w.generate().map_err(|e| {
        ToolError::new("invalid", e)
            .hint("the same sentence the wizard window shows for these values – change the value it names")
    })?;
    let dimensions: Map<String, Value> = w
        .dims
        .iter()
        .map(|d| (d.key.to_string(), json!({"min": d.min, "max": d.max})))
        .collect();
    let mut warnings = Vec::new();
    let (library, text, created) = match target {
        Some(doc) => {
            writable(p, &doc, &libs)?;
            let taken = match p.load_fplib(&doc) {
                Ok(held) => held.iter().any(|f| f.name.eq_ignore_ascii_case(&g.name)),
                Err(e) => return Err(failed(format!("{doc}: {e}"))),
            };
            if taken {
                return Err(ToolError::new(
                    "invalid",
                    format!("{doc} already has a footprint {} – nothing written", g.name),
                )
                .hint("give another name, or list_footprints to see the names"));
            }
            if !wanted && libs.len() > 1 {
                warnings.push(format!(
                    "the project has {} PcbLib documents, used {doc} (library names another)",
                    libs.len()
                ));
            }
            let m = p
                .add_generated_footprint(&doc, &g)
                .map_err(|e| ToolError::new("invalid", e))?;
            (doc, m, false)
        }
        None => {
            let (doc, m) = p.new_footprint_library(&new_file, &g).map_err(|e| {
                ToolError::new("invalid", e).hint(
                    "a project without footprint library gets <project>.PcbLib; if that file exists outside the \
                     project, add it with add_existing_document and call again",
                )
            })?;
            (doc, m, true)
        }
    };
    app.messages.push(text.clone());
    let mut line = format!("{text} – written to disk at once, no undo step");
    if created {
        line.push_str(
            " – the project had no footprint library: created it and added it to the project",
        );
    }
    for w in &warnings {
        line.push_str(&format!(" – {w}"));
    }
    ok(
        line,
        json!({"name": g.name, "library": library, "created_library": created, "pads": g.pads.len(),
            "bodies": g.bodies.len(), "family": w.family.label(), "density": w.density.letter().to_string(),
            "dimensions": dimensions, "pins": (!w.pins.is_empty()).then_some(&w.pins),
            "pitch": (!w.pitch.is_empty()).then_some(&w.pitch),
            "exposed_pad": (!w.ep.0.is_empty()).then(|| json!({"x": w.ep.0, "y": w.ep.1})),
            "warnings": warnings}),
    )
}

/// The tool `import_library_items` (R14 phase 2; `.kicad_sym` → [`crate::library_symbol::import_symbols`]): the footprint of a `.kicad_mod` file (read only, anywhere, size
/// capped by its reader) → a new footprint in a PcbLib of the project (`library`, else the first; none → a new
/// `<project>.PcbLib`, joined to the project). Never overwrites; what the library cannot take is named in `losses`.
pub fn import_library_items(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let Some(p) = app.project.as_mut() else {
        return Err(
            ToolError::new("no_project", "No project is open in the window")
                .hint("open one with the tool open_project"),
        );
    };
    let raw = args["path"].as_str().map(str::trim).unwrap_or_default();
    if raw.is_empty() {
        return Err(ToolError::new(
            "invalid",
            "path: the library file to import is missing",
        ));
    }
    let lower = raw.to_ascii_lowercase();
    let src = Path::new(raw);
    let src = if src.is_absolute() {
        src.to_path_buf()
    } else {
        p.dir.join(src)
    };
    if lower.ends_with(".kicad_sym") {
        return crate::library_symbol::import_symbols(app, &src, args);
    }
    if !lower.ends_with(".kicad_mod") {
        return Err(ToolError::new(
            "invalid",
            format!("{raw}: not a library file this tool imports – .kicad_mod footprint or .kicad_sym symbol files"),
        )
        .hint("give the path of one .kicad_mod or .kicad_sym file"));
    }
    let name = args["name"].as_str();
    let Pick {
        libs,
        wanted,
        target,
    } = pick_pcblib(p, args)?;
    let done =
        match &target {
            Some(doc) => {
                writable(p, doc, &libs)?;
                p.import_footprint(&src, doc, name)
            }
            None if p.is_kicad() => return Err(ToolError::new(
                "invalid",
                "This project format has no PcbLib – footprints are imported only into a .PcbLib",
            )
            .hint("add an existing .PcbLib with add_existing_document, or use a .PrjPcb project")),
            None => {
                let file = format!("{}.PcbLib", p.project.name);
                p.import_footprint_new_library(&src, &file, name)
            }
        };
    let r = done.map_err(|e| match e {
        ImportError::Invalid(t) => ToolError::new("invalid", t)
            .hint("give another name, or list_footprints to see the names of the library"),
        ImportError::Failed(t) => failed(t),
    })?;
    let mut warnings = r.warnings.clone();
    if target.is_some() && !wanted && libs.len() > 1 {
        warnings.push(format!(
            "the project has {} PcbLib documents, used {} (library names another)",
            libs.len(),
            r.library
        ));
    }
    app.messages.push(r.message.clone());
    let mut line = r.message.clone();
    for w in &warnings {
        line.push_str(&format!(" – {w}"));
    }
    ok(
        line,
        json!({"name": r.name, "library": r.library, "created_library": target.is_none(), "pads": r.pads,
            "lines": r.lines, "warnings": warnings, "losses": r.losses}),
    )
}

/// The tool `set_footprint_model` = PCB Library › 3D Model… › Save to Library (or Remove 3D Model): the STEP file
/// `path` becomes the 3D model of a footprint of a PcbLib of the project; `remove` takes its 3D bodies away.
fn set_footprint_model(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::footprint_model::ModelPlace;
    let Some(p) = app.project.as_mut() else {
        return Err(
            ToolError::new("no_project", "No project is open in the window")
                .hint("open one with the tool open_project"),
        );
    };
    let invalid = |m: String| ToolError::new("invalid", m);
    let Pick { libs, target, .. } = pick_pcblib(p, args)?;
    let doc = target.ok_or_else(|| invalid(listed(&libs)))?;
    writable(p, &doc, &libs)?;
    let name = args["footprint"].as_str().unwrap_or_default();
    let axes = |key: &str| {
        ["x", "y", "z"].map(|k| {
            args[key][k]
                .as_f64()
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        })
    };
    // the window's own limits judge the place; only what no length can hold is cut here
    let offset = axes("offset").map(|v| tr_model::units::mm(v.clamp(-1e6, 1e6)));
    let place = ModelPlace {
        offset,
        rotation: axes("rotation"),
    };
    let path = args["path"].as_str().map(str::trim).unwrap_or_default();
    let remove = args["remove"].as_bool().unwrap_or(false);
    let model = match (remove, path.is_empty()) {
        (true, true) => None,
        (false, false) => {
            let file = p.dir.join(path);
            Some(tr_ui::footprint_model::Model::open(&file).map_err(failed)?)
        }
        _ => {
            return Err(invalid(
                "give path (a STEP file) or remove = true, one of them".into(),
            ))
        }
    };
    let size = model.as_ref().map(|m| {
        let (lo, hi) = m.bounds(&place);
        [0, 1, 2].map(|k| f64::from(hi[k] - lo[k]))
    });
    let text = p
        .set_footprint_model(&doc, name, model.as_ref().map(|m| (m, place)))
        .map_err(|e| invalid(e).hint("list_footprints shows the names of the footprints"))?;
    app.messages.push(text.clone());
    ok(
        format!("{text} – written to disk at once, no undo step"),
        json!({"library": doc, "footprint": name, "size_mm": size}),
    )
}

#[cfg(test)]
mod tests {
    use super::pin_count;
    use serde_json::json;

    /// tracetium#70-r1-1: a whole pin count in any JSON notation is kept; anything else is an error, never None.
    #[test]
    fn pin_counts() {
        let v: serde_json::Value = serde_json::from_str("[12, 12.0, 1.2e1, 1000]").unwrap();
        let got: Vec<u64> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|x| pin_count(x).unwrap())
            .collect();
        assert_eq!(got, [12, 12, 12, 1000]);
        for bad in [
            json!(12.5),
            json!(0),
            json!(-4),
            json!(1001),
            json!("12"),
            json!(1e300),
        ] {
            let e = pin_count(&bad).unwrap_err();
            assert_eq!(e.code, "invalid", "{bad}");
        }
    }
}
