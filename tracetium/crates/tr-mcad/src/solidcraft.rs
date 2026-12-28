//! A board document as a SolidCraft design: what the importer plugin (`tr-solidcraft-plugin`) hands to SolidCraft when
//! it opens a board file, or reads it again for a component that is linked to it.
//!
//! Only the bytes of the board file are used. The design has one Import feature; the only form a design file has for
//! exact solids that were not modelled in it is STEP text inside that feature, so that is what the board is written
//! as. No file is written.

use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use tr_3d::assembly::{export_assembly_to, find_roots, Placement};
use tr_3d::from_model::{board_spec, embedded_step, placed_bodies, ModelExportOptions};
use tr_3d::p21::StepFile;
use tr_io_refeda::pcbdoc::{read_pcbdoc_bytes, EmbeddedModels};
use tr_model::BodyModel;

/// The design format the text follows; newer versions of SolidCraft read it too.
const FORMAT: &str = "solidcraft/101";

/// At most so many designators in one line of the report.
const NAMED: usize = 20;

/// A board as a SolidCraft design.
#[derive(Debug)]
pub struct Design {
    /// The design file.
    pub json: String,
    /// The report SolidCraft shows after the import: `{"summary", "items"}`.
    pub report: String,
}

/// Reads the board document `name` (`Main.PcbDoc`) from `bytes`.
pub fn board_design(name: &str, bytes: &[u8]) -> Result<Design, String> {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let (board, read) = read_pcbdoc_bytes(name, bytes).map_err(|e| e.to_string())?;
    let used: BTreeSet<&str> = board
        .bodies()
        .iter()
        .filter_map(|b| match &b.model {
            BodyModel::Step { model_id } => Some(model_id.as_str()),
            BodyModel::Extruded => None,
        })
        .collect();
    let mut streams = EmbeddedModels::of(bytes).map_err(|e| e.to_string())?;
    let mut models = BTreeMap::new();
    let mut unread: BTreeMap<&str, String> = BTreeMap::new();
    for &id in &used {
        let stream = board.embedded_model(id).and_then(|m| m.stream);
        let model = stream
            .ok_or_else(|| "the board file has no data of it".to_string())
            .and_then(|n| streams.raw(n).map_err(|e| e.to_string()))
            .and_then(|raw| embedded_step(&raw).map_err(|e| e.to_string()))
            .and_then(|text| tr_3d::p21::parse(&text).map_err(|e| e.to_string()));
        match model {
            Ok(m) => {
                models.insert(id.to_string(), m);
            }
            Err(why) => {
                unread.insert(id, why);
            }
        }
    }
    // what the export would leave out is known before the bodies are named
    models.retain(|id, m| {
        let why = match tr_3d::vet::prune(m) {
            Err(e) => e.to_string(),
            Ok(_) if find_roots(m).is_empty() => "the model has no shape".to_string(),
            Ok(_) => return true,
        };
        if let Some(id) = used.get(id.as_str()) {
            unread.insert(id, why);
        }
        false
    });

    let (spec, mut notes) = board_spec(&board, &ModelExportOptions::default());
    let (placed, extruded, more) = placed_bodies(&board, spec.thickness);
    notes.extend(more);
    models.extend(extruded);
    // SolidCraft numbers the bodies in the order of the file. A model whose bodies cannot be counted comes last, so
    // that it does not shift the names of the others.
    let solids: BTreeMap<&str, Option<usize>> = models
        .iter()
        .map(|(id, m)| (id.as_str(), solids_of(m)))
        .collect();
    let mut placements: Vec<Placement> = placed
        .into_iter()
        .map(|(_, p)| p)
        .filter(|p| models.contains_key(&p.model))
        .collect();
    placements.sort_by_key(|p| solids[p.model.as_str()].is_none());
    let (step, rep) = export_assembly_to(
        &spec,
        &models,
        Vec::new(),
        &placements,
        &format!("{stem}.step"),
        "2026-01-01T00:00:00",
        None,
    )
    .map_err(|e| e.to_string())?;
    notes.extend(rep.warnings);
    let names = if rep.skipped.is_empty() {
        body_names(
            placements
                .iter()
                .map(|p| (p.refdes.as_str(), solids[p.model.as_str()])),
        )
    } else {
        Vec::new()
    };

    let mut items = Vec::new();
    let mut lost = |severity: &str, title: &str, subject: &str, message: String, code: &str| {
        items.push(json!({
            "severity": severity, "title": title, "subject": subject, "message": message, "code": code
        }));
    };
    for (id, why) in &unread {
        let of = board
            .bodies()
            .iter()
            .filter(|b| matches!(&b.model, BodyModel::Step { model_id } if model_id == id));
        let parts: BTreeSet<&str> = of
            .filter_map(|b| Some(board.component(b.component?)?.designator.as_str()))
            .collect();
        lost(
            "dropped",
            "3D models that could not be read",
            &some_of(parts),
            why.clone(),
            "model-unread",
        );
    }
    for w in &notes {
        lost(
            "degraded",
            "Details of the board or its models",
            stem,
            w.clone(),
            "geometry",
        );
    }
    for (severity, title, lines) in [
        (
            "dropped",
            "Records of the board file that were left out",
            &read.skipped,
        ),
        (
            "degraded",
            "Values of the board file that could not be used",
            &read.notes,
        ),
    ] {
        for l in lines.iter().take(NAMED) {
            lost(severity, title, stem, l.clone(), "record");
        }
        if let Some(more) = lines.len().checked_sub(NAMED).filter(|n| *n > 0) {
            lost(severity, title, stem, format!("and {more} more"), "record");
        }
    }
    let with_body: BTreeSet<&str> = placements.iter().map(|p| p.refdes.as_str()).collect();
    let without: BTreeSet<&str> = board
        .components()
        .iter()
        .filter(|c| !with_body.contains(c.designator.as_str()))
        .map(|c| c.designator.as_str())
        .collect();
    let shown = board.components().iter().count() - without.len();
    if !without.is_empty() {
        let message = "the board has no 3D body for them".to_string();
        lost(
            "info",
            "Parts without a 3D model",
            &some_of(without),
            message,
            "no-model",
        );
    }
    let summary = format!("Board {stem} from Tracetium, {shown} parts with a 3D model");
    let design = json!({
        "format": FORMAT, "name": stem, "units": "mm", "params": [],
        "features": [{
            "id": 1, "name": stem, "suppressed": false, "body_names": names, "type": "import",
            "file": format!("{stem}.step"), "step": step
        }],
        "next_id": 2, "next_component_color_index": 0
    });
    Ok(Design {
        json: design.to_string(),
        report: json!({"summary": summary, "items": items}).to_string(),
    })
}

/// How many bodies a reader makes of the model: the solids of a file that is one part. `None` for an assembly or for
/// surfaces, where readers differ.
fn solids_of(model: &StepFile) -> Option<usize> {
    let mut solids = 0;
    for r in model.entities.values() {
        for t in r.type_names() {
            match t {
                "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS" => solids += 1,
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE"
                | "MAPPED_ITEM"
                | "SHELL_BASED_SURFACE_MODEL"
                | "FACE_BASED_SURFACE_MODEL"
                | "FACETED_BREP" => return None,
                _ => {}
            }
        }
    }
    (solids > 0 && find_roots(model).len() == 1).then_some(solids)
}

/// The names of the bodies in the order of the file: the board, then every part by its designator (`U1`, `U1 (2)`).
/// They stay the same when parts are added or moved, so what is drawn against a part keeps its reference.
fn body_names<'a>(parts: impl Iterator<Item = (&'a str, Option<usize>)>) -> Vec<String> {
    let mut names = vec!["PCB".to_string()];
    let mut taken = BTreeSet::from(["pcb".to_string()]);
    let mut next: BTreeMap<&str, usize> = BTreeMap::new();
    for (part, solids) in parts {
        let Some(solids) = solids else { break };
        for _ in 0..solids {
            let n = next.entry(part).or_insert(1);
            let name = loop {
                let name = match *n {
                    1 => part.to_string(),
                    n => format!("{part} ({n})"),
                };
                *n += 1;
                if taken.insert(name.to_lowercase()) {
                    break name;
                }
            };
            names.push(name);
        }
    }
    names
}

/// `C1, C2, R3 and 14 more`.
fn some_of(names: BTreeSet<&str>) -> String {
    let more = names.len().saturating_sub(NAMED);
    let mut text = names.into_iter().take(NAMED).collect::<Vec<_>>().join(", ");
    if more > 0 {
        text += &format!(" and {more} more");
    }
    text
}
