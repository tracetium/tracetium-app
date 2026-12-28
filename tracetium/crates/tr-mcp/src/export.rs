//! QUEUE Q-225 (D-111): headless design export for an AI review – `tracetium --export-design <project> <folder>`.
//!
//! No window and no GPU: a bare [`TracetiumApp`] opens the project the way File › Open Project does, the schematics
//! are compiled by the same compilation Project › Validate and the MCP tool `list_nets` run, and the facts are
//! written as `design.json` (data) + `design.md` (the same facts for reading). Nothing is guessed: a part's pin
//! without a net says `net: null`, an electrical type the sheet does not store is left out, and what this export
//! does not cover yet is listed in `not_exported_yet` – silence never means "nothing there".
//!
//! Phase 1 (this module): project + documents, variants (not fitted / alternate part / parameter changes), parts
//! with parameters, footprint, hierarchy and the variants that do not fit them (DNP), every pin of every part with
//! its name, electrical type and net, nets with pins, net identifiers, classes and differential pairs. The output
//! is deterministic (no time stamps, no absolute paths), so two exports of one design compare with a plain diff.
//!
//! Phase 2: every schematic sheet with its size, border, the title-block facts the file stores (standard block flag,
//! template file, document parameters; project parameters once at the top), its free texts and notes as stored
//! and as the app shows them (special strings and object mentions resolved like the sheet painter does), and every
//! No-ERC marker with the pin or wire it sits on and that net.
//!
//! Phase 3: PNG tiles of every schematic sheet ([`crate::tiles`]: the sheet painter's own shapes, rasterised without
//! a GPU) under `sheets/`, each listed with the sheet area it shows; the MCP tool `export_design` answers the same
//! `design.json` facts (without the tiles – `get_image` shows a sheet in the window).

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::Path;

use tr_model::sch::{DocKind, SchKind, SchObject, Sheet};
use tr_model::units::{to_mil, Point};
use tr_ui::TracetiumApp;

/// The parts of the design an export does not cover yet (later phases of Q-225) – written into every export.
pub const NOT_EXPORTED_YET: &[&str] = &[];

/// Added to `not_exported_yet` by the MCP tool `export_design`: it answers the data only, no files.
pub const MCP_NO_TILES: &str =
    "PNG tiles of the sheets (tracetium --export-design writes them; get_image shows a sheet)";

/// Folder of the sheet tiles inside the export folder.
pub const TILES_FOLDER: &str = "sheets";

/// Added to `not_exported_yet` for a KiCad project: the reader does not keep a sheet's `title_block` fields.
pub const KICAD_TITLE_BLOCK: &str = "KiCad sheet title_block fields (not read)";

/// Version of the `design.json` layout; raised when a key changes meaning or disappears.
pub const FORMAT_VERSION: u32 = 1;

/// What an export wrote, for the command line.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub project: String,
    pub parts: usize,
    pub nets: usize,
    pub pins: usize,
    pub variants: usize,
    /// PNG tiles written (all sheets).
    pub tiles: usize,
    pub load_errors: Vec<String>,
}

impl Summary {
    pub fn lines(&self) -> Vec<String> {
        let mut l = vec![format!(
            "export-design: {} – {} parts, {} pins, {} nets, {} variants, {} sheet tiles",
            self.project, self.parts, self.pins, self.nets, self.variants, self.tiles
        )];
        for e in &self.load_errors {
            l.push(format!("export-design: not loaded: {e}"));
        }
        l
    }
}

fn electrical_name(e: tr_model::sch::PinElectrical) -> &'static str {
    use tr_model::sch::PinElectrical::*;
    match e {
        Input => "input",
        Io => "io",
        Output => "output",
        OpenCollector => "open_collector",
        Passive => "passive",
        HiZ => "hiz",
        OpenEmitter => "open_emitter",
        Power => "power",
    }
}

fn kind_name(k: DocKind) -> String {
    format!("{k:?}").to_lowercase()
}

/// The design facts of the project open in `app` (the data of `design.json`). Loads and compiles every schematic.
pub fn design_json(app: &mut TracetiumApp) -> Result<Value, String> {
    let p = app
        .project
        .as_mut()
        .ok_or_else(|| "no project is open".to_string())?;
    let documents: Vec<Value> = p
        .project
        .documents
        .iter()
        .map(|d| json!({"path": d.path, "kind": kind_name(d.kind)}))
        .collect();
    let variants = p.variants();
    let (nl, load_errors) = p.compiled_netlist();
    let variants_json: Vec<Value> = variants
        .iter()
        .map(|v| {
            json!({"name": v.name, "not_fitted": v.not_fitted, "alternate": v.alternate,
                "parameters": v.params})
        })
        .collect();
    let mut pins_total = 0;
    let parts: Vec<Value> = nl
        .components
        .iter()
        .map(|c| {
            let mut m = Map::new();
            m.insert("designator".into(), json!(c.designator));
            if c.source_designator != c.designator {
                m.insert("source_designator".into(), json!(c.source_designator));
            }
            m.insert("document".into(), json!(c.doc));
            m.insert("hierarchy".into(), json!(c.hierarchy));
            m.insert("comment".into(), json!(c.comment));
            m.insert("library_ref".into(), json!(c.lib_reference));
            m.insert("description".into(), json!(c.description));
            m.insert("footprint".into(), json!(c.footprint));
            if !c.footprint_library.is_empty() {
                m.insert("footprint_library".into(), json!(c.footprint_library));
            }
            m.insert("kind".into(), json!(format!("{:?}", c.kind)));
            m.insert(
                "parameters".into(),
                Value::Array(
                    c.parameters
                        .iter()
                        .map(|(n, t)| json!({"name": n, "text": t}))
                        .collect(),
                ),
            );
            let dnp: Vec<&str> = variants
                .iter()
                .filter(|v| v.not_fitted.contains(&c.designator))
                .map(|v| v.name.as_str())
                .collect();
            m.insert("not_fitted_in".into(), json!(dnp));
            // every visible pin of every part object (file order, a pin number once), its net from the compiled
            // netlist and the electrical type the sheet stores for it
            let mut pins: Vec<Value> = Vec::new();
            let mut seen: Vec<&str> = Vec::new();
            for part in &c.back.parts {
                let sheet = match p.sheets.get(&part.doc) {
                    Some(Ok(e)) => Some(&e.sheet),
                    _ => None,
                };
                for (name, number, id) in &part.pins {
                    if seen.contains(&number.as_str()) {
                        continue;
                    }
                    seen.push(number);
                    let mut pin = Map::new();
                    pin.insert("pin".into(), json!(number));
                    pin.insert("name".into(), json!(name));
                    if let Some(e) = sheet.and_then(|s| s.get(*id)).and_then(|o| o.electrical) {
                        pin.insert("electrical".into(), json!(electrical_name(e)));
                    }
                    pin.insert(
                        "net".into(),
                        json!(nl.net_of(&c.designator, number).map(|n| n.name.as_str())),
                    );
                    pins.push(Value::Object(pin));
                }
            }
            pins_total += pins.len();
            m.insert("pins".into(), Value::Array(pins));
            Value::Object(m)
        })
        .collect();
    let nets: Vec<Value> = nl
        .nets
        .iter()
        .map(|n| {
            let mut m = Map::new();
            m.insert("name".into(), json!(n.name));
            m.insert("named".into(), json!(n.named));
            m.insert(
                "pins".into(),
                json!(n
                    .pins
                    .iter()
                    .map(|r| format!("{}-{}", r.designator, r.pin))
                    .collect::<Vec<_>>()),
            );
            m.insert(
                "identifiers".into(),
                Value::Array(
                    n.identifiers
                        .iter()
                        .map(|(k, t)| json!({"kind": k, "text": t}))
                        .collect(),
                ),
            );
            let classes: Vec<&str> = nl
                .classes
                .net_classes
                .iter()
                .filter(|c| c.members.contains(&n.name))
                .map(|c| c.name.as_str())
                .collect();
            if !classes.is_empty() {
                m.insert("classes".into(), json!(classes));
            }
            if let Some(d) = nl
                .classes
                .diff_pairs
                .iter()
                .find(|d| d.positive == n.name || d.negative == n.name)
            {
                m.insert("differential_pair".into(), json!(d.name));
            }
            Value::Object(m)
        })
        .collect();
    let mentions = p.mention_names();
    let sheets: Vec<Value> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == DocKind::Schematic)
        .filter_map(|d| match p.sheets.get(&d.path) {
            Some(Ok(e)) => {
                let texts = p.system_texts(&d.path, app.variant.as_deref());
                Some(tr_render::sheet::with_system_texts(texts, || {
                    sheet_json(&d.path, &e.sheet, &nl, &mentions)
                }))
            }
            _ => None,
        })
        .collect();
    let project_parameters: Vec<Value> = p
        .parameters()
        .into_iter()
        .map(|(n, t)| json!({"name": n, "text": t}))
        .collect();
    let mut not_yet: Vec<&str> = NOT_EXPORTED_YET.to_vec();
    if p.is_kicad() {
        not_yet.push(KICAD_TITLE_BLOCK);
    }
    let duplicates: Vec<Value> = nl
        .duplicates
        .iter()
        .map(|(d, s)| json!({"designator": d, "document": s}))
        .collect();
    Ok(json!({
        "format": "tracetium-design-export",
        "format_version": FORMAT_VERSION,
        "tracetium": env!("CARGO_PKG_VERSION"),
        "project": {"name": p.project.name, "format": if p.is_kicad() { "kicad" } else { "prjpcb" }},
        "documents": documents,
        "project_parameters": project_parameters,
        "variants": variants_json,
        "parts": parts,
        "pins_total": pins_total,
        "nets": nets,
        "unannotated_parts": nl.unannotated,
        "duplicate_designators": duplicates,
        "not_compiled_yet": nl.unsupported,
        "class_warnings": nl.classes.warnings,
        "sheets": sheets,
        "load_errors": load_errors,
        "not_exported_yet": not_yet,
    }))
}

/// Sheet styles by the stored `SheetStyle` number (the sizes the reader gives them: tr-io-refeda `sheet_style_size`).
const SHEET_STYLES: &[&str] = &[
    "A4", "A3", "A2", "A1", "A0", "A", "B", "C", "D", "E", "Letter", "Legal", "Tabloid", "OrCAD A",
    "OrCAD B", "OrCAD C", "OrCAD D", "OrCAD E",
];

/// Mil with three decimals (deterministic text, no float noise).
fn mil3(c: tr_model::units::Coord) -> f64 {
    (to_mil(c) * 1000.0).round() / 1000.0
}

fn at(p: Point) -> Value {
    json!([mil3(p.x), mil3(p.y)])
}

/// A text as the sheet shows it: object mentions `@{"Id":"<sheet>\\<object>",…}` become the wire's net name / the
/// part's designator (the map of [`tr_ui::project::OpenProject::mention_names`], what the app hands the painter); a
/// mention that names nothing shows nothing, as in the app. Returns the text and the number of such dead mentions.
fn resolve_mentions(text: &str, names: &HashMap<String, String>) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut dead = 0;
    let mut rest = text;
    while let Some(i) = rest.find("@{\"Id\":\"") {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let Some(end) = after.find('}') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let id = after["@{\"Id\":\"".len()..].split('"').next().unwrap_or("");
        match names.get(id.rsplit('\\').next().unwrap_or(id)) {
            Some(n) => out.push_str(n),
            None => dead += 1,
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    (out, dead)
}

/// Is `p` on the polyline `pts` (a vertex or a point of a segment)?
fn on_polyline(p: Point, pts: &[Point]) -> bool {
    pts.contains(&p)
        || pts.windows(2).any(|ab| {
            let (a, b) = (ab[0], ab[1]);
            let cross = (b.x - a.x) as i128 * (p.y - a.y) as i128
                - (b.y - a.y) as i128 * (p.x - a.x) as i128;
            cross == 0
                && p.x >= a.x.min(b.x)
                && p.x <= a.x.max(b.x)
                && p.y >= a.y.min(b.y)
                && p.y <= a.y.max(b.y)
        })
}

/// A document parameter: a Parameter record the sheet owns (no owner, or the sheet record 0).
fn doc_param(o: &SchObject) -> bool {
    o.kind == SchKind::Parameter && o.owner.is_none_or(|w| w.0 == 0)
}

/// One schematic sheet of the export (phase 2): size, title-block facts, texts, No-ERC markers.
fn sheet_json(
    doc: &str,
    sheet: &Sheet,
    nl: &tr_conn::Netlist,
    mentions: &HashMap<String, String>,
) -> Value {
    let mut m = Map::new();
    m.insert("document".into(), json!(doc));
    let rec = sheet.objects.first().filter(|o| o.kind == SchKind::Sheet);
    let style = rec.and_then(|r| {
        if r.props.flag("UseCustomSheet") {
            Some("custom".to_string())
        } else {
            let n = r.props.get_i64("SheetStyle").unwrap_or(0);
            usize::try_from(n)
                .ok()
                .and_then(|i| SHEET_STYLES.get(i))
                .map(|s| s.to_string())
        }
    });
    m.insert(
        "size".into(),
        json!({"style": style, "width_mil": mil3(sheet.width), "height_mil": mil3(sheet.height)}),
    );
    m.insert("border".into(), json!(sheet.border));
    // the standard title block: what the file says, or null when it does not store the flag (default UNVERIFIED)
    let block = rec.and_then(|r| {
        r.props
            .get("TitleBlockOn")
            .map(|_| r.props.flag("TitleBlockOn"))
    });
    let template = rec
        .and_then(|r| r.props.get("TemplateFileName"))
        .filter(|t| !t.trim().is_empty());
    let params: Vec<Value> = sheet
        .live()
        .filter(|o| doc_param(o))
        .map(|o| json!({"name": o.name, "text": o.text}))
        .collect();
    m.insert(
        "title_block".into(),
        json!({"standard_block": block, "template": template, "document_parameters": params}),
    );
    // free texts and notes of the sheet and of its template (title-block fields); a part's own texts belong to the part
    let mut texts: Vec<Value> = Vec::new();
    for o in sheet.live() {
        let kind = match o.kind {
            SchKind::Label => "text",
            SchKind::TextFrame => "note",
            _ => continue,
        };
        let owner = o
            .owner
            .filter(|w| w.0 != 0)
            .map(|w| sheet.get(w).map(|x| x.kind));
        let in_template = match owner {
            None => false,
            Some(Some(SchKind::Template)) => true,
            Some(_) => continue,
        };
        let stored = o.text.replace("~1", "\n");
        let mut t = Map::new();
        t.insert("kind".into(), json!(kind));
        t.insert("text".into(), json!(stored));
        // the painter resolves special strings on texts only (a note shows its text as stored), mentions on both
        let (special, state) = if o.kind == SchKind::Label {
            tr_render::sheet::special_string_state(sheet, &o.text)
        } else {
            (
                std::borrow::Cow::Borrowed(o.text.as_str()),
                tr_render::sheet::Special::Plain,
            )
        };
        let (shown, dead) = resolve_mentions(&special, mentions);
        let shown = shown.replace("~1", "\n");
        if shown != stored {
            t.insert("shown".into(), json!(shown));
        }
        if state == tr_render::sheet::Special::Unresolved {
            t.insert("unresolved".into(), json!(true));
        }
        if dead > 0 {
            t.insert("dead_mentions".into(), json!(dead));
        }
        if o.hidden {
            t.insert("hidden".into(), json!(true));
        }
        if in_template {
            t.insert("in_template".into(), json!(true));
        }
        t.insert("at_mil".into(), at(o.location));
        texts.push(Value::Object(t));
    }
    m.insert("texts".into(), Value::Array(texts));
    // No-ERC markers: the pin (pin end) or wire they sit on and that net; `on: null` = on nothing the export knows
    let mut pins: Vec<(Point, String, String)> = Vec::new();
    for c in &nl.components {
        for part in c.back.parts.iter().filter(|x| x.doc == doc) {
            for (_, number, id) in &part.pins {
                if let Some(o) = sheet.get(*id) {
                    pins.push((o.pin_end(), c.designator.clone(), number.clone()));
                }
            }
        }
    }
    let mut marks: Vec<Value> = Vec::new();
    for x in sheet.of_kind(SchKind::NoErc) {
        let mut e = Map::new();
        e.insert("at_mil".into(), at(x.location));
        if let Some((_, des, pin)) = pins.iter().find(|(p, _, _)| *p == x.location) {
            e.insert("on".into(), json!(format!("{des}-{pin}")));
            e.insert(
                "net".into(),
                json!(nl.net_of(des, pin).map(|n| n.name.as_str())),
            );
        } else if let Some(w) = sheet
            .of_kind(SchKind::Wire)
            .find(|w| on_polyline(x.location, &w.points))
        {
            e.insert("on".into(), json!("wire"));
            let net = w.props.get("UniqueID").and_then(|u| nl.wire_nets.get(u));
            e.insert("net".into(), json!(net));
        } else {
            e.insert("on".into(), Value::Null);
            e.insert("net".into(), Value::Null);
        }
        marks.push(Value::Object(e));
    }
    m.insert("no_erc".into(), Value::Array(marks));
    Value::Object(m)
}

/// A Markdown table cell: `|` and line breaks would break the row.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// The same facts as `design.json`, for reading (an AI review reads this file first).
pub fn design_md(d: &Value) -> String {
    let mut o = String::new();
    let prj = s(&d["project"], "name");
    o.push_str(&format!("# Design export: {prj}\n\n"));
    o.push_str(&format!(
        "Tracetium {} · format {} v{} · {} parts · {} pins · {} nets · {} variants\n\n",
        s(d, "tracetium"),
        s(d, "format"),
        d["format_version"],
        d["parts"].as_array().map_or(0, Vec::len),
        d["pins_total"],
        d["nets"].as_array().map_or(0, Vec::len),
        d["variants"].as_array().map_or(0, Vec::len),
    ));
    o.push_str("Not exported yet: ");
    let not_yet = d["not_exported_yet"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    o.push_str(if not_yet.is_empty() {
        "nothing"
    } else {
        &not_yet
    });
    o.push_str(".\n");
    for (key, title) in [
        ("load_errors", "Documents that did not load"),
        ("class_warnings", "Class warnings"),
    ] {
        if let Some(a) = d[key].as_array().filter(|a| !a.is_empty()) {
            o.push_str(&format!("\n## {title}\n\n"));
            for e in a {
                o.push_str(&format!("- {}\n", e.as_str().unwrap_or("")));
            }
        }
    }
    if let Some(m) = d["not_compiled_yet"].as_object().filter(|m| !m.is_empty()) {
        o.push_str("\n## Not compiled yet\n\n");
        for (k, n) in m {
            o.push_str(&format!("- {k}: {n}\n"));
        }
    }
    if d["unannotated_parts"].as_u64().unwrap_or(0) > 0 {
        o.push_str(&format!(
            "\n{} placed parts are not annotated and are left out of parts and nets.\n",
            d["unannotated_parts"]
        ));
    }
    if let Some(a) = d["duplicate_designators"]
        .as_array()
        .filter(|a| !a.is_empty())
    {
        o.push_str("\n## Duplicate designators (left out after the first)\n\n");
        for x in a {
            o.push_str(&format!(
                "- {} on {}\n",
                s(x, "designator"),
                s(x, "document")
            ));
        }
    }
    o.push_str("\n## Documents\n\n");
    for x in d["documents"].as_array().into_iter().flatten() {
        o.push_str(&format!("- {} ({})\n", s(x, "path"), s(x, "kind")));
    }
    if let Some(vs) = d["variants"].as_array().filter(|a| !a.is_empty()) {
        o.push_str("\n## Variants\n\n| Variant | Not fitted | Alternate parts | Parameter changes |\n|---|---|---|---|\n");
        for v in vs {
            let nf: Vec<&str> = v["not_fitted"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let alt: Vec<String> = v["alternate"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, x)| format!("{k} → {}", x.as_str().unwrap_or("")))
                .collect();
            let par: Vec<String> = v["parameters"]
                .as_object()
                .into_iter()
                .flatten()
                .flat_map(|(des, m)| {
                    m.as_object()
                        .into_iter()
                        .flatten()
                        .map(move |(n, x)| format!("{des}.{n} = {}", x.as_str().unwrap_or("")))
                })
                .collect();
            o.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                cell(s(v, "name")),
                cell(&nf.join(", ")),
                cell(&alt.join(", ")),
                cell(&par.join(", "))
            ));
        }
    }
    o.push_str("\n## Parts\n\n| Designator | Comment | Footprint | Library ref | Sheet | Not fitted in |\n|---|---|---|---|---|---|\n");
    let parts = d["parts"].as_array().cloned().unwrap_or_default();
    for x in &parts {
        let dnp: Vec<&str> = x["not_fitted_in"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        o.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            cell(s(x, "designator")),
            cell(s(x, "comment")),
            cell(s(x, "footprint")),
            cell(s(x, "library_ref")),
            cell(s(x, "document")),
            cell(&dnp.join(", "))
        ));
    }
    o.push_str("\n## Part parameters\n\n");
    for x in &parts {
        let ps: Vec<String> = x["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| format!("{} = {}", s(p, "name"), s(p, "text")))
            .collect();
        if !ps.is_empty() {
            o.push_str(&format!("- {}: {}\n", s(x, "designator"), ps.join("; ")));
        }
    }
    // pin tables for parts with more than two pins (ICs, connectors); two-pin parts are fully in the nets list
    o.push_str("\n## Pins of parts with more than two pins\n");
    for x in &parts {
        let pins = x["pins"].as_array().cloned().unwrap_or_default();
        if pins.len() <= 2 {
            continue;
        }
        o.push_str(&format!(
            "\n### {} – {}\n\n| Pin | Name | Type | Net |\n|---|---|---|---|\n",
            cell(s(x, "designator")),
            cell(s(x, "comment"))
        ));
        for p in &pins {
            o.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                cell(s(p, "pin")),
                cell(s(p, "name")),
                cell(s(p, "electrical")),
                p["net"].as_str().map_or("(no net)".to_string(), cell)
            ));
        }
    }
    o.push_str("\n## Nets\n\n");
    for n in d["nets"].as_array().into_iter().flatten() {
        let pins: Vec<&str> = n["pins"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut extra = String::new();
        if let Some(c) = n["classes"].as_array() {
            let c: Vec<&str> = c.iter().filter_map(Value::as_str).collect();
            extra.push_str(&format!(" [classes: {}]", c.join(", ")));
        }
        if let Some(dp) = n["differential_pair"].as_str() {
            extra.push_str(&format!(" [pair: {dp}]"));
        }
        o.push_str(&format!(
            "- {}{}: {}{}\n",
            s(n, "name"),
            if n["named"].as_bool() == Some(true) {
                ""
            } else {
                " (auto name)"
            },
            pins.join(" "),
            extra
        ));
    }
    sheets_md(d, &mut o);
    o
}

/// The Markdown of phase 2: project parameters, then per sheet its title-block facts, texts and No-ERC markers.
fn sheets_md(d: &Value, o: &mut String) {
    let pair = |p: &Value| format!("{} = {}", s(p, "name"), s(p, "text"));
    if let Some(a) = d["project_parameters"].as_array().filter(|a| !a.is_empty()) {
        o.push_str(
            "
## Project parameters

",
        );
        for p in a {
            o.push_str(&format!(
                "- {}
",
                pair(p)
            ));
        }
    }
    o.push_str(
        "
## Sheets
",
    );
    for sh in d["sheets"].as_array().into_iter().flatten() {
        let tb = &sh["title_block"];
        let block = match tb["standard_block"].as_bool() {
            Some(true) => "standard title block on",
            Some(false) => "standard title block off",
            None => "standard title block not stored",
        };
        o.push_str(&format!(
            "
### {} – {} ({} × {} mil), border {}, {}{}
",
            s(sh, "document"),
            sh["size"]["style"].as_str().unwrap_or("unknown style"),
            sh["size"]["width_mil"],
            sh["size"]["height_mil"],
            if sh["border"].as_bool() == Some(true) {
                "on"
            } else {
                "off"
            },
            block,
            tb["template"]
                .as_str()
                .map(|t| format!(", template {t}"))
                .unwrap_or_default()
        ));
        let params: Vec<String> = tb["document_parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .map(pair)
            .collect();
        if !params.is_empty() {
            o.push_str(&format!(
                "
Document parameters: {}
",
                params.join("; ")
            ));
        }
        if let Some(tiles) = sh["tiles"].as_array().filter(|a| !a.is_empty()) {
            o.push_str(&format!(
                "\nTiles ({} dpi, row-col from the top left):",
                sh["tile_dpi"]
            ));
            for t in tiles {
                o.push_str(&format!(
                    " [r{}c{}]({}) x {}–{} y {}–{} mil;",
                    t["row"],
                    t["col"],
                    s(t, "file"),
                    t["left_mil"],
                    t["right_mil"],
                    t["bottom_mil"],
                    t["top_mil"]
                ));
            }
            o.push('\n');
        }
        let texts = sh["texts"].as_array().cloned().unwrap_or_default();
        if !texts.is_empty() {
            o.push_str(
                "
| Kind | Shown | Stored | At (mil) |
|---|---|---|---|
",
            );
            for t in &texts {
                let mut shown = t["shown"].as_str().unwrap_or(s(t, "text")).to_string();
                let mut flags = Vec::new();
                if t["unresolved"].as_bool() == Some(true) {
                    flags.push("unresolved".to_string());
                }
                if let Some(n) = t["dead_mentions"].as_u64() {
                    flags.push(format!("{n} dead mentions"));
                }
                if t["hidden"].as_bool() == Some(true) {
                    flags.push("hidden".to_string());
                }
                if t["in_template"].as_bool() == Some(true) {
                    flags.push("template".to_string());
                }
                if !flags.is_empty() {
                    shown.push_str(&format!(" ({})", flags.join(", ")));
                }
                let stored = if t["shown"].is_string() {
                    s(t, "text")
                } else {
                    ""
                };
                o.push_str(&format!(
                    "| {} | {} | {} | {}, {} |
",
                    s(t, "kind"),
                    cell(&shown),
                    cell(stored),
                    t["at_mil"][0],
                    t["at_mil"][1]
                ));
            }
        }
        for x in sh["no_erc"].as_array().into_iter().flatten() {
            o.push_str(&format!(
                "
- No-ERC at {}, {} mil on {} (net {})",
                x["at_mil"][0],
                x["at_mil"][1],
                x["on"].as_str().unwrap_or("nothing connected"),
                x["net"].as_str().unwrap_or("none")
            ));
        }
        if sh["no_erc"].as_array().is_some_and(|a| !a.is_empty()) {
            o.push('\n');
        }
    }
}

/// Render the PNG tiles of every exported sheet into `folder/sheets/` and list them in each sheet of `d`
/// (`tile_dpi`, `tiles`: file relative to `folder`, row, col, pixel size, sheet area in mil). Returns the tile count.
fn write_tiles(app: &mut TracetiumApp, d: &mut Value, folder: &Path) -> Result<usize, String> {
    let Some(p) = app.project.as_mut() else {
        return Ok(0);
    };
    // what the window hands the painter when it shows a sheet: the names of mentioned objects, and below the images
    let names = p.mention_names();
    let dir = folder.join(TILES_FOLDER);
    let mut renderer = crate::tiles::TileRenderer::new();
    let mut count = 0;
    let Some(sheets) = d["sheets"].as_array_mut() else {
        return Ok(0);
    };
    for (i, sh) in sheets.iter_mut().enumerate() {
        let doc = sh["document"].as_str().unwrap_or_default().to_string();
        let Some(Ok(e)) = p.sheets.get(&doc) else {
            continue;
        };
        let stem = crate::tiles::stem(i, &doc);
        let texts = p.system_texts(&doc, app.variant.as_deref());
        let tiles = tr_render::sheet::with_mentions(names.clone(), || {
            tr_render::sheet::with_images(p.sheet_images(&doc), || {
                tr_render::sheet::with_system_texts(texts, || {
                    renderer.sheet_tiles(&e.sheet, &dir, &stem)
                })
            })
        })?;
        count += tiles.len();
        let list: Vec<Value> = tiles
            .iter()
            .map(|t| {
                json!({"file": format!("{TILES_FOLDER}/{}", t.file), "row": t.row, "col": t.col,
                    "width_px": t.width_px, "height_px": t.height_px,
                    "left_mil": t.mil[0], "bottom_mil": t.mil[1], "right_mil": t.mil[2], "top_mil": t.mil[3]})
            })
            .collect();
        if let Some(m) = sh.as_object_mut() {
            m.insert("tile_dpi".into(), json!(crate::tiles::TILE_DPI));
            m.insert("tiles".into(), Value::Array(list));
        }
    }
    Ok(count)
}

/// `tracetium --export-design <project> <folder>`: open `project` (a PrjPcb, a KiCad project, its folder or one of
/// its documents – the rules of File › Open Project) without a window and write `design.json` + `design.md` and the
/// sheet tiles `sheets/*.png` into `folder` (created when missing). Never writes anything else and never saves a
/// document.
pub fn export_design(project: &str, folder: &Path) -> Result<Summary, String> {
    let mut app = TracetiumApp::new();
    app.open_input(project)?;
    if app.project.is_none() {
        return Err(format!("{project}: not a project"));
    }
    let mut d = design_json(&mut app)?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let tiles = write_tiles(&mut app, &mut d, folder)?;
    let mut text = serde_json::to_string_pretty(&d).map_err(|e| e.to_string())?;
    text.push('\n');
    for (name, body) in [("design.json", text), ("design.md", design_md(&d))] {
        let f = folder.join(name);
        std::fs::write(&f, body).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok(Summary {
        project: s(&d["project"], "name").to_string(),
        parts: d["parts"].as_array().map_or(0, Vec::len),
        nets: d["nets"].as_array().map_or(0, Vec::len),
        pins: d["pins_total"].as_u64().unwrap_or(0) as usize,
        variants: d["variants"].as_array().map_or(0, Vec::len),
        tiles,
        load_errors: d["load_errors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_string))
            .collect(),
    })
}
