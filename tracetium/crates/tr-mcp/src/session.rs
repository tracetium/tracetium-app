//! One function per tool. A tool never builds an object, a file or a check result itself: it calls a public method
//! of [`TracetiumApp`] that a menu item calls, or reads the model the editors hold (spec R3 §4).

use crate::safety;
use serde_json::{json, Map, Value};
use tr_model::sch::{DocKind, SchKind, SchObject, Sheet};
use tr_model::units::{to_mil, to_mm, Point};
use tr_ui::project::OpenProject;
use tr_ui::TracetiumApp;

mod off_sheet;
mod params;
use params::set_parameter;
mod text_frame;
mod title_block;

/// A tool's answer: one or two lines for a person + the same facts as data.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolOk {
    pub text: String,
    pub data: Value,
}

/// A tool error (spec R3 §6): `code` is stable, `message` is one sentence a person can act on.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
}

impl ToolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> ToolError {
        ToolError {
            code,
            message: message.into(),
            hint: None,
        }
    }
    pub fn hint(mut self, h: impl Into<String>) -> ToolError {
        self.hint = Some(h.into());
        self
    }
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("code".into(), json!(self.code));
        m.insert("message".into(), json!(self.message));
        if let Some(h) = &self.hint {
            m.insert("hint".into(), json!(h));
        }
        Value::Object(m)
    }
}

pub type ToolResult = Result<ToolOk, ToolError>;

pub(crate) fn ok(text: impl Into<String>, data: Value) -> ToolResult {
    Ok(ToolOk {
        text: text.into(),
        data,
    })
}

pub(crate) fn failed(e: impl Into<String>) -> ToolError {
    ToolError::new("failed", e)
}

pub(crate) fn no_project() -> ToolError {
    ToolError::new("no_project", "No project is open in the window")
        .hint("open one with the tool open_project")
}

/// Run tool `name` with schema-checked `args`. `Err` with code `unknown_tool` is the caller's protocol error.
pub fn call(app: &mut TracetiumApp, name: &str, args: &Value) -> ToolResult {
    let kicad = app.project.as_ref().is_some_and(OpenProject::is_kicad);
    NANOMETRE_FILES.with(|k| k.set(kicad));
    // the window's own placement helpers a tool calls put their values on the same file grid (Q-115)
    tr_ui::route::set_file_unit(if kicad {
        tr_ui::route::FILE_UNIT_KICAD
    } else {
        tr_ui::route::FILE_UNIT_REFEDA
    });
    // a tool the table marks read_only changes nothing – no board needs the cutout watch around it
    let writes = !crate::tools::all()
        .iter()
        .any(|t| t.name == name && t.read_only);
    let beta_warned_before = app.project.as_ref().is_none_or(|p| p.editor_beta_warned);
    if writes {
        prime_cutout_watch(app);
    }
    let mut r = call_tool(app, name, args)?;
    if writes {
        follow_cutouts(app, &mut r);
    }
    note_cannot_save(app, name, &mut r);
    note_editor_beta_warning(app, name, writes, beta_warned_before, &mut r);
    Ok(r)
}

/// Q-236 (D-129): once per project session, when `open_document` opens an editable schematic / PCB tab or when a
/// non-`read_only` MCP tool targets or modifies a schematic / PCB document (without opening a tab first), attach
/// [`tr_ui::EDITOR_BETA_WARNING`] to the response (`data["beta_warning"]`, and `data["warning"]` when no other warning
/// is set) and emit it to Messages outside any tool's own message-collection window (S3-3).
fn note_editor_beta_warning(
    app: &mut TracetiumApp,
    name: &str,
    writes: bool,
    warned_before: bool,
    r: &mut ToolOk,
) {
    if !writes || matches!(name, "open_project" | "create_project") {
        return;
    }
    let warned_during =
        !warned_before && app.project.as_ref().is_some_and(|p| p.editor_beta_warned);
    let touched_editor = warned_during
        || (!warned_before
            && app.project.as_ref().is_some_and(|p| {
                let is_ed = |d: &str| matches!(p.kind(d), DocKind::Schematic | DocKind::Pcb);
                r.data["document"].as_str().is_some_and(is_ed)
                    || ["modified", "saved"].iter().any(|k| {
                        r.data[k]
                            .as_array()
                            .is_some_and(|a| a.iter().filter_map(Value::as_str).any(is_ed))
                    })
                    || (name == "annotate" && r.data["changed"].as_u64().unwrap_or(0) > 0)
            }));
    if !touched_editor {
        return;
    }
    if !warned_during {
        let _ = app.editor_beta_warning_once();
    }
    let w = tr_ui::EDITOR_BETA_WARNING;
    r.text.push_str(&format!(" – warning: {w}"));
    if let Some(m) = r.data.as_object_mut() {
        m.insert("beta_warning".into(), json!(w));
        if !m.contains_key("warning") {
            m.insert("warning".into(), json!(w));
        }
    }
}

/// The cutout watch of the board canvas (`pour_edit::watch_cutouts`: once per frame after a board's edits, the
/// pours a changed cutout region reaches are poured again inside the step that changed it) acts only on a change
/// whose "before" it has seen. A tool call can come before the board was ever drawn, so every loaded board is
/// shown to the watch before a tool that may change it.
fn prime_cutout_watch(app: &mut TracetiumApp) {
    let auto = !app.board_defaults.no_auto_repour;
    let Some(p) = app.project.as_mut() else {
        return;
    };
    for lb in p.boards.values_mut().flatten() {
        tr_ui::pour_edit::watch_cutouts(lb, auto, false);
    }
}

/// After a tool changed boards: the frame's cutout watch, run now – so the pours around a placed, moved, deleted
/// or re-shaped cutout follow inside the tool's own undo step (as they do in the window one frame later) and the
/// answer can say so: `repoured` = the pours whose copper the step changed that way, `modified_pours` = the pours
/// waiting for Repour Modified when the user switched automatic repour off.
fn follow_cutouts(app: &mut TracetiumApp, r: &mut ToolOk) {
    let auto = !app.board_defaults.no_auto_repour;
    let Some(p) = app.project.as_mut() else {
        return;
    };
    let mut docs: Vec<String> = r.data["modified"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| d.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    docs.extend(r.data["document"].as_str().map(str::to_string));
    docs.sort();
    docs.dedup();
    for doc in docs {
        let Some(Ok(lb)) = p.boards.get_mut(&doc) else {
            continue;
        };
        let state = |b: &tr_model::Board| -> Vec<(u64, usize, f64)> {
            b.polygons()
                .iter()
                .map(|g| {
                    (
                        g.id.0,
                        g.fill.as_ref().map_or(0, Vec::len),
                        tr_ui::pour_edit::fill_area_mm2(g),
                    )
                })
                .collect()
        };
        let before = state(lb.board());
        let waiting = lb.modified_pours.len();
        tr_ui::pour_edit::watch_cutouts(lb, auto, false);
        let b = lb.board();
        let repoured: Vec<Value> = state(b)
            .iter()
            .filter(|s| !before.contains(s))
            .filter_map(|s| b.polygon(tr_model::PolygonId(s.0)))
            .map(|g| polygon_json(b, g))
            .collect();
        let Some(m) = r.data.as_object_mut() else {
            continue;
        };
        if !repoured.is_empty() {
            r.text.push_str(&format!(
                " – {} polygon pour(s) poured again around the changed cutout, in the same undo step",
                repoured.len()
            ));
            m.insert("repoured".into(), Value::Array(repoured));
        }
        if lb.modified_pours.len() > waiting {
            r.text.push_str(
                " – automatic repour is switched off: the pours around the changed cutout wait for repour (which: modified)",
            );
            m.insert(
                "modified_pours".into(),
                lb.modified_pours.iter().map(|i| json!(i.0)).collect(),
            );
        }
    }
}

/// Why File › Save would refuse `doc` right now: `Some(sentence)` only for a modified sheet or board of a KiCad
/// project holding an edit the writer of that format cannot express yet. The sentence is File › Save's own
/// (`OpenProject::kicad_text` – the text Save would write; nothing is written here).
fn cannot_save(p: &OpenProject, doc: &str) -> Option<String> {
    if !(p.is_kicad() && tr_ui::kicad::is_kicad_document(doc) && p.is_dirty(doc)) {
        return None;
    }
    p.kicad_text(doc).err()
}

/// A tool that changed a document of a KiCad project says at once when the document can no longer be saved, so
/// an assistant does not find out many steps later: the answer gets `cannot_save` [{document, reason}] and one
/// more sentence. The change itself stays (the window shows it, undo takes it back) – exactly what happens when
/// the user makes the same edit by hand.
fn note_cannot_save(app: &TracetiumApp, name: &str, r: &mut ToolOk) {
    if name == "save" {
        return;
    }
    let Some(p) = app.project.as_ref().filter(|p| p.is_kicad()) else {
        return;
    };
    let mut docs: Vec<String> = r.data["modified"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| d.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if matches!(name, "undo" | "redo") {
        docs.extend(r.data["document"].as_str().map(str::to_string));
    }
    let notes: Vec<(String, String)> = docs
        .into_iter()
        .filter_map(|d| cannot_save(p, &d).map(|why| (d, why)))
        .collect();
    if notes.is_empty() {
        return;
    }
    for (_, why) in &notes {
        r.text.push_str(&format!(
            " – File › Save will refuse this document now: {why} (undo takes the step back)"
        ));
    }
    if let Some(m) = r.data.as_object_mut() {
        m.insert(
            "cannot_save".into(),
            notes
                .iter()
                .map(|(d, why)| json!({"document": d, "reason": why}))
                .collect(),
        );
    }
}

fn call_tool(app: &mut TracetiumApp, name: &str, args: &Value) -> ToolResult {
    match name {
        "get_status" => get_status(app),
        "open_project" => open_project(app, args),
        "open_document" => open_document(app, args),
        "get_sheet" => get_sheet(app, args),
        "get_board" => get_board(app, args),
        "list_parts" => list_parts(app, args),
        "list_nets" => list_nets(app, args),
        "export_design" => export_design(app),
        "get_rules" => get_rules(app, args),
        "get_messages" => get_messages(app, args),
        "assembly_summary" => crate::assembly::assembly_summary(app, args),
        "assembly_check" => crate::assembly::assembly_check(app, args),
        "harness_library_summary" => crate::harness::harness_library_summary(app, args),
        "connector_family" => crate::harness::connector_family(app, args),
        "mating_parts" => crate::harness::mating_parts(app, args),
        "contact_options" => crate::harness::contact_options(app, args),
        "validate" => validate(app),
        "create_project" => create_project(app, args),
        "add_document" => add_document(app, args),
        "list_library_parts" => list_library_parts(app, args),
        "place_part" => place_part(app, args),
        "place_wire" => place_wire(app, args),
        "place_net_label" => place_net_label(app, args),
        "place_power_port" => place_power_port(app, args),
        "place_off_sheet_connector" => off_sheet::place_off_sheet_connector(app, args),
        "place_bus" => place_bus(app, args),
        "place_bus_entry" => place_bus_entry(app, args),
        "place_text" => place_text(app, args),
        "place_text_frame" => text_frame::place_text_frame(app, args),
        "fill_title_block" => title_block::fill_title_block(app, args),
        "draw_line" => draw_shape(app, args, Draw::Line),
        "draw_polygon" => draw_shape(app, args, Draw::Polygon),
        "draw_rectangle" => draw_shape(app, args, Draw::Rectangle),
        "draw_ellipse" => draw_shape(app, args, Draw::Ellipse),
        "draw_arc" => draw_shape(app, args, Draw::Arc),
        "place_sheet_symbol" => place_sheet_symbol(app, args),
        "place_port" => place_port(app, args),
        "list_footprints" => list_footprints(app, args),
        "add_existing_document" => add_existing_document(app, args),
        "set_footprint" => set_footprint(app, args),
        "place_junction" => place_junction(app, args),
        "place_no_erc" => place_no_erc(app, args),
        "place_directive" => place_directive(app, args),
        "place_compile_mask" => place_compile_mask(app, args),
        "set_compile_mask" => set_compile_mask(app, args),
        "move_objects" => move_objects(app, args),
        "delete_objects" => delete_objects(app, args),
        "set_text" => set_text(app, args),
        "set_parameter" => set_parameter(app, args),
        "set_text_frame" => text_frame::set_text_frame(app, args),
        "select" => select(app, args),
        "filter" => filter(app, args),
        "list_filter_keywords" => list_filter_keywords(args),
        "place_via" => place_via(app, args),
        "place_track" => place_track(app, args),
        "place_pad" => place_pad(app, args),
        "place_dimension" => place_dimension(app, args),
        "move_component" => move_component(app, args),
        "route_track" => route_track(app, args),
        "set_rule" => set_rule(app, args),
        "add_rule" => add_rule(app, args),
        "delete_rule" => delete_rule(app, args),
        "set_grid" => set_grid(app, args),
        "place_arc" => place_arc(app, args),
        "place_fill" => place_fill(app, args),
        "place_region" => place_region(app, args),
        "place_string" => place_string(app, args),
        "set_board_shape" => set_board_shape(app, args),
        "place_polygon_pour" => place_polygon_pour(app, args),
        "place_cutout" => place_cutout(app, args),
        "repour" => repour(app, args),
        "set_polygon_pour" => set_polygon_pour(app, args),
        "set_pour_order" => set_pour_order(app, args),
        "set_net" => set_net(app, args),
        "set_connections" => set_connections(app, args),
        "measure_distance" => measure_distance(app, args),
        "convert_selection" => convert_selection(app, args),
        "slice_polygon_pour" => slice_polygon_pour(app, args),
        "combine_polygons" => combine_polygons(app, args),
        "subtract_polygon" => subtract_polygon(app, args),
        "explode_polygons" => explode_polygons(app, args),
        "move_board_shape" => move_board_shape(app, args),
        "update_pcb" => update_pcb(app, args),
        "annotate" => annotate(app, args),
        "number_sheets" => number_sheets(app, args),
        "get_project_options" => get_project_options(app),
        "set_project_options" => set_project_options(app, args),
        "run_drc" => run_drc(app, args),
        "get_violations" => get_violations(app, args),
        "list_dfm_profiles" => list_dfm_profiles(app),
        "dfm_check" => dfm_check(app, args),
        "get_drc_options" => get_drc_options(app, args),
        "set_drc_options" => set_drc_options(app, args),
        "generate_outputs" => generate_outputs(app, args),
        n if crate::power::handles(n) => crate::power::call(app, n, args),
        "save" => crate::power::save(app, args).unwrap_or_else(|| save(app, args)),
        "undo" | "redo" => {
            let back = name == "undo";
            crate::power::undo_redo(app, args, back).unwrap_or_else(|| undo_redo(app, args, back))
        }
        n if crate::library::handles(n) => crate::library::call(app, n, args),
        _ => Err(ToolError::new(
            "unknown_tool",
            format!("no tool named {name}"),
        )),
    }
}

// ---------------------------------------------------------------------------------------------------- helpers

fn round(v: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    // + 0.0: a value that rounds to zero from below is 0, not -0 (it reads as "-0.0" in an answer)
    (v * k).round() / k + 0.0
}

/// Sheet point in mil.
fn pt_mil(p: Point) -> Value {
    json!([round(to_mil(p.x), 3), round(to_mil(p.y), 3)])
}

/// Board point in mm.
fn pt_mm(p: Point) -> Value {
    json!([round(to_mm(p.x), 5), round(to_mm(p.y), 5)])
}

fn mm(c: tr_model::Coord) -> f64 {
    round(to_mm(c), 5)
}

fn kind_str(k: DocKind) -> &'static str {
    match k {
        DocKind::Schematic => "schematic",
        DocKind::Pcb => "pcb",
        DocKind::OutJob => "outjob",
        DocKind::Library => "library",
        DocKind::Harness => "harness",
        DocKind::Other => "other",
    }
}

pub(crate) fn norm(d: &str) -> String {
    d.replace('/', "\\").to_ascii_lowercase()
}

/// The project's document named by the argument `document`: its path as listed (separators / case aside), else
/// its file name.
fn resolve_doc(p: &OpenProject, name: &str) -> Result<String, ToolError> {
    let want = norm(name.trim());
    if let Some(d) = p.project.documents.iter().find(|d| norm(&d.path) == want) {
        return Ok(d.path.clone());
    }
    p.find_by_file_name(name.trim()).ok_or_else(|| {
        let names: Vec<&str> = p
            .project
            .documents
            .iter()
            .map(|d| d.path.as_str())
            .collect();
        ToolError::new(
            "unknown_document",
            format!("The project has no document {name:?}"),
        )
        .hint(format!("documents: {}", names.join(", ")))
    })
}

fn doc_arg(p: &OpenProject, args: &Value) -> Result<String, ToolError> {
    let name = args
        .get("document")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::new("invalid", "document is missing"))?;
    resolve_doc(p, name)
}

fn want_kind(p: &OpenProject, doc: &str, kind: DocKind) -> Result<(), ToolError> {
    let k = p.kind(doc);
    if k == kind {
        return Ok(());
    }
    Err(ToolError::new(
        "wrong_document_kind",
        format!(
            "{doc} is a {} document – this tool needs a {} document",
            kind_str(k),
            kind_str(kind)
        ),
    ))
}

fn page(args: &Value) -> (usize, usize) {
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(200)
        .clamp(1, safety::MAX_LIMIT) as usize;
    (offset, limit)
}

pub(crate) fn paged<T>(items: Vec<T>, args: &Value) -> (usize, Vec<T>) {
    let (offset, limit) = page(args);
    let total = items.len();
    (total, items.into_iter().skip(offset).take(limit).collect())
}

fn project_json(p: &OpenProject) -> Value {
    json!({
        "name": p.project.name,
        "file": p.file.display().to_string(),
        "folder": p.dir.display().to_string(),
        "format": if p.is_kicad() { "kicad" } else { "prjpcb" },
    })
}

fn documents_json(app: &TracetiumApp) -> Vec<Value> {
    let Some(p) = app.project.as_ref() else {
        return Vec::new();
    };
    let tabs = app.open_document_tabs();
    p.project
        .documents
        .iter()
        .map(|d| {
            let mut m = Map::new();
            m.insert("document".into(), json!(d.path));
            m.insert("kind".into(), json!(kind_str(p.kind(&d.path))));
            m.insert("open".into(), json!(tabs.contains(&d.path)));
            m.insert("modified".into(), json!(p.is_dirty(&d.path)));
            m.insert("saved_once".into(), json!(!p.is_new(&d.path)));
            let (undo, redo) = match (p.sheets.get(&d.path), p.boards.get(&d.path)) {
                (Some(Ok(e)), _) => (e.undo_label(), e.redo_label()),
                (_, Some(Ok(lb))) => (lb.ed.undo_label(), lb.ed.redo_label()),
                _ => (None, None),
            };
            let loaded = matches!(p.sheets.get(&d.path), Some(Ok(_)))
                || matches!(p.boards.get(&d.path), Some(Ok(_)));
            m.insert("loaded".into(), json!(loaded));
            m.insert("next_undo".into(), json!(undo));
            m.insert("next_redo".into(), json!(redo));
            if let Some(why) = cannot_save(p, &d.path) {
                m.insert("cannot_save".into(), json!(why));
            }
            Value::Object(m)
        })
        .collect()
}

/// Refuse a tool that changes documents while the application waits for the person in front of it.
pub fn not_busy(app: &TracetiumApp) -> Result<(), ToolError> {
    match safety::waiting_for_user(app) {
        None => Ok(()),
        Some(w) => Err(ToolError::new(
            "busy",
            format!("The application is waiting for the user: {w}"),
        )
        .hint(
            "ask the user to finish or close it in the Tracetium window, then call the tool again",
        )),
    }
}

// ---------------------------------------------------------------------------------------------------- tools

fn get_status(app: &mut TracetiumApp) -> ToolResult {
    let docs = documents_json(app);
    let waiting = safety::waiting_for_user(app);
    let project = app.project.as_ref().map(project_json);
    let text = match &app.project {
        None => "No project is open.".to_string(),
        Some(p) => format!(
            "Project {} in {}: {} documents, {} modified{}",
            p.project.name,
            p.dir.display(),
            docs.len(),
            docs.iter().filter(|d| d["modified"] == true).count(),
            match &waiting {
                Some(w) => format!("; waiting for the user: {w}"),
                None => String::new(),
            }
        ),
    };
    ok(
        text,
        json!({
            "version": tr_ui::VERSION,
            "project": project,
            "documents": docs,
            "active_document": app.active_doc,
            "waiting_for_user": waiting,
        }),
    )
}

fn open_project(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let path = args["path"].as_str().unwrap_or_default();
    unsaved_first(app, "opening another project")?;
    app.open_input(path).map_err(failed)?;
    let Some(p) = app.project.as_ref() else {
        return Err(failed("The project did not open"));
    };
    let docs = documents_json(app);
    let mut data = json!({"project": project_json(p), "documents": docs});
    let mut text = format!(
        "Opened project {} ({} documents) from {}",
        p.project.name,
        docs.len(),
        p.dir.display()
    );
    // D-080 (Q-163): a project linked to a Workspace – the window shows the same warning; nothing is refused
    if p.workspace_linked {
        data["warning"] = json!(tr_ui::wslink::WARNING);
        text.push_str(&format!(" – warning: {}", tr_ui::wslink::WARNING));
    }
    ok(text, data)
}

fn open_document(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    let kind = p.kind(&doc);
    app.open_document(&doc);
    let p = app.project.as_ref().ok_or_else(no_project)?;
    match kind {
        DocKind::Schematic => {
            if let Some(Err(e)) = p.sheets.get(&doc) {
                return Err(failed(e.clone()));
            }
        }
        DocKind::Pcb => {
            if let Some(Err(e)) = p.boards.get(&doc) {
                return Err(failed(e.clone()));
            }
        }
        _ => {}
    }
    if !app.open_document_tabs().contains(&doc) {
        return Err(failed(format!("{doc} did not open as a tab")));
    }
    ok(
        format!("{doc} is shown in the window"),
        json!({"document": doc, "kind": kind_str(kind)}),
    )
}

fn sch_kind(k: SchKind) -> String {
    format!("{k:?}")
}

/// One top-level sheet object as data.
fn sch_object(sheet: &Sheet, o: &SchObject) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(o.id.0));
    m.insert("kind".into(), json!(sch_kind(o.kind)));
    m.insert("at".into(), pt_mil(o.location));
    if !o.text.is_empty() {
        m.insert("text".into(), json!(o.text));
    }
    if !o.name.is_empty() {
        m.insert("name".into(), json!(o.name));
    }
    if !o.points.is_empty() {
        m.insert(
            "points".into(),
            Value::Array(o.points.iter().map(|p| pt_mil(*p)).collect()),
        );
    }
    if let Some(c) = o.corner {
        m.insert("corner".into(), pt_mil(c));
    }
    if matches!(
        o.kind,
        SchKind::Component | SchKind::PowerPort | SchKind::NetLabel | SchKind::Port
    ) {
        m.insert("rotation".into(), json!(u32::from(o.orientation & 3) * 90));
    }
    if o.is_off_sheet_connector() {
        // the same record as a power port, but it joins only connectors and ports of its name
        m.insert("off_sheet_connector".into(), json!(true));
        let (_, style) = tr_render::off_sheet::drawn_style(o.style);
        m.insert("style".into(), json!(style));
    }
    if o.kind == SchKind::Port {
        let io = o.props.get_i64("IOType").unwrap_or(0).clamp(0, 3) as usize;
        m.insert("io_type".into(), json!(PORT_IO[io]));
        // the drawn length (a record without Width is drawn with the painter's default)
        let (a, b) = tr_render::port::ends(o);
        m.insert(
            "width".into(),
            json!(round(to_mil((b.x - a.x) + (b.y - a.y)), 3)),
        );
    }
    if matches!(
        o.kind,
        SchKind::Polyline | SchKind::Polygon | SchKind::Rectangle | SchKind::Ellipse | SchKind::Arc
    ) {
        m.insert(
            "line_width".into(),
            json!(DRAW_WIDTHS[usize::from(o.line_width.min(3))]),
        );
        let ends = tr_render::line_ends::stored(o);
        for (key, end) in ["start_shape", "end_shape"].into_iter().zip(ends) {
            if let Some(e) = end {
                m.insert(key.into(), json!(LINE_ENDS[e as usize]));
                let size = tr_render::line_ends::size(o);
                m.insert("shape_size".into(), json!(DRAW_WIDTHS[usize::from(size)]));
            }
        }
        if !matches!(o.kind, SchKind::Polyline | SchKind::Arc) {
            m.insert("filled".into(), json!(o.solid));
        }
        match o.kind {
            SchKind::Ellipse => {
                m.insert("radius_x".into(), json!(round(to_mil(o.radius), 4)));
                m.insert("radius_y".into(), json!(round(to_mil(o.radius2), 4)));
            }
            SchKind::Arc => {
                m.insert("radius".into(), json!(round(to_mil(o.radius), 4)));
                m.insert("start_angle".into(), json!(o.start_angle));
                m.insert("end_angle".into(), json!(o.end_angle));
            }
            _ => {}
        }
    }
    if o.kind == SchKind::ParameterSet {
        m.insert("rotation".into(), json!(u32::from(o.orientation & 3) * 90));
        m.insert("parameters".into(), directive_parameters(sheet, o.id));
    }
    if o.kind == SchKind::SheetSymbol {
        let child = |k: SchKind| {
            sheet
                .children(o.id)
                .find(|c| c.kind == k)
                .map(|c| c.text.clone())
        };
        m.insert("sheet_name".into(), json!(child(SchKind::SheetName)));
        m.insert("file_name".into(), json!(child(SchKind::SheetFileName)));
    }
    text_frame::style(o, &mut m);
    if o.kind == SchKind::CompileMask {
        m.insert("collapsed".into(), json!(!tr_conn::mask::is_active(o)));
    }
    if o.kind == SchKind::Component {
        let child = |k: SchKind| sheet.children(o.id).find(|c| c.kind == k);
        m.insert(
            "designator".into(),
            json!(child(SchKind::Designator).map(|d| d.text.clone())),
        );
        let comment = sheet
            .children(o.id)
            .find(|c| c.kind == SchKind::Parameter && c.name.eq_ignore_ascii_case("Comment"))
            .map(|c| c.text.clone());
        m.insert("comment".into(), json!(comment));
        m.insert(
            "library_ref".into(),
            json!(o.props.get("LibReference").unwrap_or_default()),
        );
        m.insert("mirrored".into(), json!(o.mirrored));
        m.insert(
            "footprint".into(),
            json!(tr_ui::place::current_footprint(sheet, o.id).map(|f| f.1)),
        );
        m.insert("parameters".into(), part_parameters(sheet, o.id));
        // PartCount is stored as parts + 1
        let parts = (o.part_count - 1).max(1);
        if parts > 1 {
            m.insert("part".into(), json!(o.current_part.max(1)));
            m.insert("parts".into(), json!(parts));
        }
        let pins: Vec<Value> = sheet
            .children(o.id)
            .filter(|c| c.kind == SchKind::Pin && sheet.child_visible(c))
            .map(|c| json!({"id": c.id.0, "number": c.text, "name": c.name, "at": pt_mil(c.pin_end())}))
            .collect();
        m.insert("pins".into(), Value::Array(pins));
    }
    Value::Object(m)
}

/// The parameters of a Parameter Set directive as {name: value}, in the sheet's order (ClassName,
/// DifferentialPair, DifferentialPairClassName and whatever else the user gave it).
fn directive_parameters(sheet: &Sheet, id: tr_model::sch::SchId) -> Value {
    let m: Map<String, Value> = sheet
        .children(id)
        .filter(|c| c.kind == SchKind::Parameter)
        .map(|c| (c.name.clone(), json!(c.text)))
        .collect();
    Value::Object(m)
}

/// The parameters of a part as Properties › Parameters lists them (Comment has its own field above the table and
/// is left out): {name: {value, visible, id}} in the sheet's order.
fn part_parameters(sheet: &Sheet, id: tr_model::sch::SchId) -> Value {
    let m: Map<String, Value> = sheet
        .children(id)
        .filter(|c| c.kind == SchKind::Parameter && !c.name.eq_ignore_ascii_case("Comment"))
        .map(|c| {
            (
                c.name.clone(),
                json!({"value": c.text, "visible": !c.hidden, "id": c.id.0}),
            )
        })
        .collect();
    Value::Object(m)
}

fn get_sheet(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    want_kind(p, &doc, DocKind::Schematic)?;
    let sheet = p.load(&doc).map_err(failed)?;
    let kinds: Vec<String> = args
        .get("kinds")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_ascii_lowercase)
                .collect()
        })
        .unwrap_or_default();
    let top: Vec<&SchObject> = sheet
        .live()
        .filter(|o| o.owner.is_none() && o.kind != SchKind::Sheet)
        .filter(|o| kinds.is_empty() || kinds.contains(&sch_kind(o.kind).to_ascii_lowercase()))
        .collect();
    let (total, shown) = paged(top, args);
    // what the sheet's active compile masks hide from the compiler is marked: such an object is in no net, is
    // not checked by validate and does not reach the board
    let masked = tr_conn::mask::masked_ids(sheet);
    let objects: Vec<Value> = shown
        .iter()
        .map(|o| {
            let mut v = sch_object(sheet, o);
            if masked.contains(&o.id) {
                if let Some(m) = v.as_object_mut() {
                    m.insert("masked".into(), json!(true));
                }
            }
            v
        })
        .collect();
    ok(
        format!(
            "{doc}: {total} objects{} ({} returned), sheet {} x {} mil",
            if kinds.is_empty() {
                String::new()
            } else {
                format!(" of kind {}", kinds.join(" / "))
            },
            objects.len(),
            round(to_mil(sheet.width), 1),
            round(to_mil(sheet.height), 1)
        ),
        json!({
            "document": doc,
            "sheet": {
                "width": round(to_mil(sheet.width), 3),
                "height": round(to_mil(sheet.height), 3),
                "snap_grid": round(to_mil(sheet.snap_grid), 3),
                "snap_on": sheet.snap().on,
                "units": "mil",
            },
            "total": total,
            "objects": objects,
        }),
    )
}

fn get_board(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    if args.get("part").and_then(Value::as_str) == Some("connections") {
        return board_connections(app, args);
    }
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    want_kind(p, &doc, DocKind::Pcb)?;
    let lb = match p.load_board(&doc) {
        Ok(lb) => lb,
        Err(e) => return Err(failed(e.clone())),
    };
    let b = lb.board();
    let part = args
        .get("part")
        .and_then(Value::as_str)
        .unwrap_or("summary");
    let net = |n: Option<tr_model::NetId>| json!(b.net_name(n));
    let layer = |l: tr_model::Layer| json!(b.stackup().layer_name(l));
    let items: Vec<Value> = match part {
        "summary" => {
            let bb = b.bbox();
            let summary = json!({
                "name": b.name(),
                "units": "mm",
                "bbox": if bb.is_empty() { Value::Null } else { json!({"min": pt_mm(bb.min), "max": pt_mm(bb.max)}) },
                "outline_vertices": b.outline().vertices.len(),
                "outline": outline_json(b.outline())["vertices"],
                "board_cutouts": b.board_cutouts().count(),
                "copper_layers": b.copper_count(),
                "snap_grid": snap_grid_json(&b.grids_or_default()),
                "counts": {
                    "components": b.components().len(), "pads": b.pads().len(), "nets": b.nets().len(),
                    "tracks": b.tracks().len(), "arcs": b.arcs().len(), "vias": b.vias().len(),
                    "fills": b.fills().len(), "regions": b.regions().len(), "polygons": b.polygons().len(),
                    "texts": b.texts().len(), "rules": b.rules().len(), "dimensions": b.dimensions().len(),
                    "net_classes": b.net_classes().len(), "component_classes": b.component_classes().len(),
                    "differential_pairs": b.diff_pairs().len(),
                    "differential_pair_classes": b.diff_pair_classes().len(),
                },
            });
            return ok(
                format!(
                    "{doc}: {} copper layers, {} components, {} nets, {} tracks, {} vias, {} polygons, {} rules",
                    b.copper_count(),
                    b.components().len(),
                    b.nets().len(),
                    b.tracks().len(),
                    b.vias().len(),
                    b.polygons().len(),
                    b.rules().len()
                ),
                json!({"document": doc, "part": part, "summary": summary}),
            );
        }
        "components" => b
            .components()
            .iter()
            .map(|c| {
                let pads: Vec<Value> = b
                    .pads_of(c.id)
                    .map(|p| json!({"id": p.id.0, "name": p.name, "net": net(p.net), "at": pt_mm(p.position)}))
                    .collect();
                let mut v = json!({"id": c.id.0, "designator": c.designator, "footprint": c.footprint, "comment": c.comment,
                    "at": pt_mm(c.position), "rotation": round(c.rotation, 3), "side": format!("{:?}", c.side),
                    "locked": c.locked, "pads": pads});
                // the component's own parameter list in the board file (what Update PCB Document compares) –
                // only when the file keeps one
                if let Some(list) = &c.user_parameters {
                    let m: Map<String, Value> =
                        list.iter().map(|(n, t)| (n.clone(), json!(t))).collect();
                    v["parameters"] = Value::Object(m);
                }
                v
            })
            .collect(),
        "nets" => b
            .nets()
            .iter()
            .map(|n| {
                let id = Some(n.id);
                let mut v = json!({"id": n.id.0, "name": n.name,
                    "pads": b.pads().iter().filter(|p| p.net == id).count(),
                    "tracks": b.tracks().iter().filter(|t| t.net == id).count(),
                    "vias": b.vias().iter().filter(|v| v.net == id).count()});
                // only where there is something to say – most nets are in no class and in no pair
                let classes: Vec<&str> = b.classes_of(n.id).map(|c| c.name.as_str()).collect();
                if !classes.is_empty() {
                    v["classes"] = json!(classes);
                }
                if let Some(d) = b.diff_pair_of(n.id) {
                    v["differential_pair"] = json!(d.name);
                }
                // the switches of Edit Net, where they are not the default (set_net changes them)
                if n.hide_connections {
                    v["connections_hidden"] = json!(true);
                }
                if n.keep_loops {
                    v["remove_loops"] = json!(false);
                }
                if n.color.is_some() {
                    v["connection_color"] = json!(tr_ui::editnet::color_text(n.color));
                }
                v
            })
            .collect(),
        "classes" => board_classes_json(b),
        "differential_pairs" => b
            .diff_pairs()
            .iter()
            .map(|d| {
                let classes: Vec<&str> = b
                    .diff_pair_classes()
                    .iter()
                    .filter(|c| !c.auto && c.members.contains(&d.name))
                    .map(|c| c.name.as_str())
                    .collect();
                json!({"id": d.id.0, "name": d.name, "positive": b.net_name(Some(d.positive)),
                    "negative": b.net_name(Some(d.negative)), "classes": classes})
            })
            .collect(),
        "tracks" => b
            .tracks()
            .iter()
            .map(|t| {
                json!({"id": t.id.0, "layer": layer(t.layer), "net": net(t.net), "start": pt_mm(t.start),
                    "end": pt_mm(t.end), "width": mm(t.width), "component": t.component.map(|c| c.0)})
            })
            .collect(),
        "vias" => b
            .vias()
            .iter()
            .map(|v| {
                json!({"id": v.id.0, "net": net(v.net), "at": pt_mm(v.position), "diameter": mm(v.diameter),
                    "hole": mm(v.hole), "from_layer": v.from, "to_layer": v.to})
            })
            .collect(),
        "pads" => b
            .pads()
            .iter()
            .map(|p| {
                let des = p.component.and_then(|c| b.component(c)).map(|c| c.designator.clone());
                json!({"id": p.id.0, "component": des, "name": p.name, "net": net(p.net), "at": pt_mm(p.position),
                    "rotation": round(p.rotation, 3), "smd": p.is_smd(), "hole": p.hole.is_some()})
            })
            .collect(),
        "polygons" => b
            .polygons()
            .iter()
            .map(|g| polygon_json(b, g))
            .collect(),
        "regions" => b.regions().iter().map(|g| region_json(b, g)).collect(),
        "arcs" => b.arcs().iter().map(|a| arc_json(b, a)).collect(),
        "fills" => b.fills().iter().map(|f| fill_json(b, f)).collect(),
        "dimensions" => (0..b.dimensions().len())
            .map(|i| dimension_json(b, i))
            .collect(),
        _ => b.texts().iter().map(|t| text_json(b, t)).collect(),
    };
    let (total, shown) = paged(items, args);
    let mut data = json!({"document": doc, "part": part, "total": total, "items": shown});
    if part == "polygons" {
        // the place of a pour in the order belongs to the list, not to the pour: it shifts when another pour
        // comes or goes
        data["pour_order"] = pour_order_json(b);
    }
    ok(
        format!("{doc}: {total} {part} ({} returned)", shown.len()),
        data,
    )
}

/// The pour order of every copper layer that has pours: the pour poured first (it wins every overlap with the
/// pours after it) first – what Edit › Move › Bring To Front / Send To Back change.
fn pour_order_json(b: &tr_model::Board) -> Value {
    let mut layers: Vec<tr_model::Layer> = b.polygons().iter().map(|g| g.layer).collect();
    layers.sort();
    layers.dedup();
    layers.into_iter().map(|l| layer_order_json(b, l)).collect()
}

fn layer_order_json(b: &tr_model::Board, l: tr_model::Layer) -> Value {
    let pours: Vec<Value> = tr_ui::pour_edit::layer_order(b, l)
        .into_iter()
        .filter_map(|x| b.polygon(x))
        .map(|g| json!({"id": g.id.0, "name": g.name, "net": b.net_name(g.net)}))
        .collect();
    json!({"layer": b.stackup().layer_name(l), "pours": pours})
}

/// The classes of a board as the PCB panel's class lists show them: net classes first, then component classes, then
/// differential pair classes – each group in the board's own order. `auto` = a class the file format keeps itself
/// ("All Components", "All Differential Pairs", a generated one): its member list in the file is not what it holds.
fn board_classes_json(b: &tr_model::Board) -> Vec<Value> {
    let mut out: Vec<Value> = b
        .net_classes()
        .iter()
        .map(|c| {
            let members: Vec<Value> = c.nets.iter().map(|n| json!(b.net_name(Some(*n)))).collect();
            json!({"kind": "net", "id": c.id.0, "name": c.name, "members": members})
        })
        .collect();
    out.extend(b.component_classes().iter().map(
        |c| json!({"kind": "component", "name": c.name, "members": c.members, "auto": c.auto}),
    ));
    out.extend(b.diff_pair_classes().iter().map(
        |c| json!({"kind": "differential_pair", "name": c.name, "members": c.members, "auto": c.auto}),
    ));
    out
}

fn list_parts(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    if app.project.is_none() {
        return Err(no_project());
    }
    let docs = app.schematic_docs();
    let parts = app.annotate_parts(&docs, tr_edit::annotate::LocationOf::Part);
    // component classes of the design (per sheet, ClassName parameters) – what Update PCB Document would bring
    let design_classes = app
        .project
        .as_mut()
        .map(|p| p.compiled_netlist().0.classes.component_classes)
        .unwrap_or_default();
    // parts an active compile mask hides from the compiler (they stay on the sheet, but are in no net and do not
    // reach the board)
    let mut masked: Vec<(usize, tr_model::sch::SchId)> = Vec::new();
    if let Some(p) = app.project.as_mut() {
        for (i, d) in docs.iter().enumerate() {
            if let Ok(sh) = p.load(d) {
                masked.extend(tr_conn::mask::masked_ids(sh).into_iter().map(|id| (i, id)));
            }
        }
    }
    let items: Vec<Value> = parts
        .iter()
        .map(|a| {
            let mut m = Map::new();
            m.insert("designator".into(), json!(a.designator));
            let classes: Vec<&str> = design_classes
                .iter()
                .filter(|c| c.members.contains(&a.designator))
                .map(|c| c.name.as_str())
                .collect();
            if !classes.is_empty() {
                m.insert("classes".into(), json!(classes));
            }
            if a.parts > 1 {
                m.insert("part".into(), json!(a.part));
                m.insert("parts".into(), json!(a.parts));
            }
            m.insert("comment".into(), json!(a.comment));
            m.insert("library_ref".into(), json!(a.lib_ref));
            m.insert("document".into(), json!(docs.get(a.sheet)));
            m.insert("id".into(), json!(a.component.0));
            m.insert("at".into(), pt_mil(a.at));
            if masked.contains(&(a.sheet, a.component)) {
                m.insert("masked".into(), json!(true));
            }
            Value::Object(m)
        })
        .collect();
    let (total, shown) = paged(items, args);
    ok(
        format!(
            "{total} parts on {} schematic sheets ({} returned)",
            docs.len(),
            shown.len()
        ),
        json!({"total": total, "parts": shown}),
    )
}

/// The only board of the project, or the one named by `document`.
pub(crate) fn board_doc(p: &OpenProject, args: &Value) -> Result<String, ToolError> {
    if args.get("document").is_some() {
        let d = doc_arg(p, args)?;
        want_kind(p, &d, DocKind::Pcb)?;
        return Ok(d);
    }
    let boards: Vec<&str> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == DocKind::Pcb)
        .map(|d| d.path.as_str())
        .collect();
    match boards.as_slice() {
        [one] => Ok(one.to_string()),
        [] => Err(ToolError::new(
            "not_found",
            "The project has no board document",
        )),
        many => Err(ToolError::new(
            "invalid",
            "The project has several board documents – name one in document",
        )
        .hint(format!("boards: {}", many.join(", ")))),
    }
}

/// The design facts of `tracetium --export-design` (Q-225 phase 3, D-111): the same `design.json` data, without the
/// sheet tiles (files) – those are named in `not_exported_yet`.
fn export_design(app: &mut TracetiumApp) -> ToolResult {
    if app.project.is_none() {
        return Err(no_project());
    }
    let mut d = crate::export::design_json(app).map_err(failed)?;
    if let Some(a) = d["not_exported_yet"].as_array_mut() {
        a.push(json!(crate::export::MCP_NO_TILES));
    }
    let n = |k: &str| d[k].as_array().map_or(0, Vec::len);
    let text = format!(
        "{}: {} parts, {} pins, {} nets, {} sheets",
        d["project"]["name"].as_str().unwrap_or_default(),
        n("parts"),
        d["pins_total"],
        n("nets"),
        n("sheets")
    );
    ok(text, d)
}

fn list_nets(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let source = args
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("schematic");
    if source == "board" {
        let doc = board_doc(p, args)?;
        let lb = match p.load_board(&doc) {
            Ok(lb) => lb,
            Err(e) => return Err(failed(e.clone())),
        };
        let b = lb.board();
        let items: Vec<Value> = b
            .nets()
            .iter()
            .map(|n| {
                let id = Some(n.id);
                json!({"name": n.name,
                    "pads": b.pads().iter().filter(|p| p.net == id).count(),
                    "tracks": b.tracks().iter().filter(|t| t.net == id).count(),
                    "vias": b.vias().iter().filter(|v| v.net == id).count()})
            })
            .collect();
        let (total, shown) = paged(items, args);
        return ok(
            format!("{doc}: {total} nets ({} returned)", shown.len()),
            json!({"source": source, "document": doc, "total": total, "nets": shown}),
        );
    }
    let (nl, errs) = p.compiled_netlist();
    let items: Vec<Value> = nl
        .nets
        .iter()
        .map(|n| {
            let pins: Vec<String> = n
                .pins
                .iter()
                .map(|r| format!("{}-{}", r.designator, r.pin))
                .collect();
            let mut v = json!({"name": n.name, "named": n.named, "pins": pins});
            // what the directives, buses and the project's class options make of the net (the classes and pairs
            // Update PCB Document would bring to the board) – only where there is something to say
            let classes: Vec<&str> = nl
                .classes
                .net_classes
                .iter()
                .filter(|c| c.members.contains(&n.name))
                .map(|c| c.name.as_str())
                .collect();
            if !classes.is_empty() {
                v["classes"] = json!(classes);
            }
            if let Some(d) = nl
                .classes
                .diff_pairs
                .iter()
                .find(|d| d.positive == n.name || d.negative == n.name)
            {
                v["differential_pair"] = json!(d.name);
            }
            v
        })
        .collect();
    let (total, shown) = paged(items, args);
    let unsupported: Map<String, Value> = nl
        .unsupported
        .iter()
        .map(|(k, n)| (k.clone(), json!(n)))
        .collect();
    ok(
        format!(
            "{total} nets in the compiled schematics ({} returned){}",
            shown.len(),
            if errs.is_empty() {
                String::new()
            } else {
                format!("; {} sheets did not load", errs.len())
            }
        ),
        json!({"source": source, "total": total, "nets": shown, "load_errors": errs,
            "not_compiled_yet": unsupported, "class_warnings": nl.classes.warnings}),
    )
}

fn get_rules(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    want_kind(p, &doc, DocKind::Pcb)?;
    let lb = match p.load_board(&doc) {
        Ok(lb) => lb,
        Err(e) => return Err(failed(e.clone())),
    };
    // the working copy the Rules editor opens: its Constraints form names the values set_rule can change
    let form = tr_ui::rules_editor::RulesEditor::open(&doc, lb.board(), false);
    let rules: Vec<Value> = lb
        .board()
        .rules()
        .iter()
        .map(|r| {
            let work = form.rules.iter().find(|w| w.id == Some(r.id));
            let fields = work.map(|w| rule_fields_json(&form, w.key)).unwrap_or_default();
            json!({"id": r.id.0, "name": r.name, "kind": tr_ui::rule_kind_name(&r.kind),
                "type": work.map(|w| w.ty.display_name().to_string()), "enabled": r.enabled,
                "priority": r.priority, "scope1": format!("{:?}", r.scope1), "scope2": format!("{:?}", r.scope2),
                "scope1_text": work.map(|w| w.scope(1)), "scope2_text": work.filter(|w| w.binary()).map(|w| w.scope(2)),
                "value": tr_ui::rule_value(&r.kind), "comment": r.comment, "fields": fields})
        })
        .collect();
    ok(
        format!("{doc}: {} design rules", rules.len()),
        json!({"document": doc, "total": rules.len(), "rules": rules}),
    )
}

/// The values of a rule's Constraints form: `field` = the name set_rule takes, lengths in mm.
fn rule_fields_json(form: &tr_ui::rules_editor::RulesEditor, key: u32) -> Vec<Value> {
    use tr_model::rule_fields::FieldKind as K;
    form.form_fields(key)
        .into_iter()
        .map(|f| {
            let (ty, value, choices) = match f.kind {
                K::Length => (
                    "length_mm",
                    json!(mm(tr_model::rule_record::parse_length(&f.value))),
                    None,
                ),
                K::Bool | K::Flag => (
                    "boolean",
                    json!(f.value.trim().eq_ignore_ascii_case("TRUE")),
                    None,
                ),
                K::Int => (
                    "integer",
                    f.value
                        .trim()
                        .parse::<i64>()
                        .map_or(json!(f.value), |v| json!(v)),
                    None,
                ),
                K::Float => (
                    "number",
                    f.value
                        .trim()
                        .parse::<f64>()
                        .map_or(json!(f.value), |v| json!(v)),
                    None,
                ),
                K::Choice(list) => ("choice", json!(f.value), Some(list)),
                K::Text => ("read_only", json!(f.value), None),
            };
            let mut m = Map::new();
            m.insert("field".into(), json!(f.key));
            m.insert("label".into(), json!(f.label));
            m.insert("type".into(), json!(ty));
            m.insert("value".into(), value);
            if let Some(list) = choices {
                m.insert("choices".into(), json!(list));
            }
            Value::Object(m)
        })
        .collect()
}

fn message_rows(app: &TracetiumApp) -> Vec<Value> {
    use tr_ui::messages::{Severity, Target};
    tr_ui::messages::rows(&app.messages)
        .iter()
        .map(|r| {
            let mut m = Map::new();
            m.insert("line".into(), json!(r.line));
            m.insert(
                "severity".into(),
                json!(match r.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Info => "info",
                }),
            );
            m.insert(
                "text".into(),
                json!(app.messages.get(r.line).cloned().unwrap_or_default()),
            );
            if !r.source.is_empty() {
                m.insert("source".into(), json!(r.source));
            }
            match app.message_target(r.line) {
                Some(Target::Sheet { doc, objects, .. }) => {
                    m.insert("document".into(), json!(doc));
                    m.insert(
                        "objects".into(),
                        json!(objects.iter().map(|o| o.0).collect::<Vec<_>>()),
                    );
                }
                Some(Target::Board {
                    doc, at, objects, ..
                }) => {
                    m.insert("document".into(), json!(doc));
                    m.insert("at".into(), pt_mm(*at));
                    m.insert(
                        "objects".into(),
                        json!(objects.iter().map(|o| o.0).collect::<Vec<_>>()),
                    );
                }
                Some(Target::Assembly { key, .. }) => {
                    m.insert("document".into(), json!(key));
                }
                None => {}
            }
            Value::Object(m)
        })
        .collect()
}

fn get_messages(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let (total, shown) = paged(message_rows(app), args);
    ok(
        format!("{total} lines in Messages ({} returned)", shown.len()),
        json!({"total": total, "messages": shown}),
    )
}

fn validate(app: &mut TracetiumApp) -> ToolResult {
    if app.project.is_none() {
        return Err(no_project());
    }
    app.validate();
    let rows = message_rows(app);
    let count = |s: &str| rows.iter().filter(|r| r["severity"] == s).count();
    let (errors, warnings) = (count("error"), count("warning"));
    let summary = app.messages.first().cloned().unwrap_or_default();
    let total = rows.len();
    let shown: Vec<Value> = rows.into_iter().take(100).collect();
    ok(
        format!("{summary} ({errors} errors, {warnings} warnings)"),
        json!({"summary": summary, "errors": errors, "warnings": warnings, "total": total, "messages": shown}),
    )
}

fn save(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    app.project.as_ref().ok_or_else(no_project)?;
    // D-080 (Q-163): the first save of a Workspace-linked project answers the warning (a tool never waits for the
    // window's question; the save goes ahead, the warning is also in Messages)
    let warning = app.ws_save_warning_once();
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let file_name = args.get("file_name").and_then(Value::as_str);
    let mut saved = Vec::new();
    if args.get("document").is_some() {
        let doc = doc_arg(p, args)?;
        // a new KiCad document has the name its project gives it (Q-354 D2 c): saved directly, as File › Save does
        let named_by_project = p.is_kicad() && p.is_new(&doc);
        if p.is_new(&doc) && !named_by_project {
            // first save: the Save As window's own model and its Save button (the window never shows)
            let name = safety::bare_file_name(file_name.unwrap_or(&doc))
                .map_err(|e| ToolError::new("outside_project", e))?;
            let target = safety::inside_folder(&p.dir, std::path::Path::new(name))
                .map_err(|e| ToolError::new("outside_project", e))?;
            app.open_save_as(&doc, tr_ui::saveas::SaveMode::SaveAs);
            let Some(w) = app.save_as.as_mut() else {
                return Err(failed(format!("{doc} cannot be saved under a name")));
            };
            w.path = target.display().to_string();
            let r = app.confirm_save_as();
            app.save_as = None;
            r.map_err(failed)?;
            let p = app.project.as_ref().ok_or_else(no_project)?;
            saved.push(resolve_doc(p, name).unwrap_or_else(|_| name.to_string()));
        } else {
            if let Some(name) = file_name.filter(|n| !named_by_project || *n != doc) {
                return Err(ToolError::new(
                    "invalid",
                    if named_by_project {
                        format!("{doc} cannot be saved as {name} – a KiCad project gives a new document its name; save it without file_name")
                    } else {
                        format!("{doc} already has a file – file_name is only for the first save of a new document")
                    },
                ));
            }
            let before = app.dirty_documents();
            let p = app.project.as_mut().ok_or_else(no_project)?;
            let m = p.save(&doc).map_err(failed)?;
            app.messages.push(m);
            // a new KiCad sheet and its root sheet are written together (Q-354 D2 d): both are named
            let still = app.dirty_documents();
            let with_it = before
                .into_iter()
                .filter(|d| *d != doc && !still.contains(d));
            saved.extend(std::iter::once(doc.clone()).chain(with_it));
        }
    } else {
        if file_name.is_some() {
            return Err(ToolError::new(
                "invalid",
                "file_name needs document (the new document it names)",
            ));
        }
        let new: Vec<String> = app
            .dirty_documents()
            .into_iter()
            .filter(|d| p.is_new(d) && !p.is_kicad())
            .collect();
        if let Some(d) = new.first() {
            return Err(ToolError::new(
                "invalid",
                format!("{d} was never saved and has no file name yet"),
            )
            .hint("call save with document and file_name for each new document first"));
        }
        let before = app.messages.len();
        saved = app.save_all();
        saved.extend(crate::power::save_all(app)?);
        let still = app.dirty_documents();
        if !still.is_empty() {
            let why = app.messages[before.min(app.messages.len())..].join(" | ");
            return Err(failed(format!("Not saved: {} – {why}", still.join(", "))));
        }
    }
    let mut still = app.dirty_documents();
    still.extend(crate::power::unsaved(app));
    let mut data = json!({"saved": saved, "still_modified": still});
    if let Some(w) = &warning {
        data["warning"] = json!(w);
    }
    ok(
        if saved.is_empty() {
            "Nothing to save – no document is modified".to_string()
        } else {
            format!("Saved {}", saved.join(", "))
        },
        data,
    )
}

fn undo_redo(app: &mut TracetiumApp, args: &Value, undo: bool) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    let word = if undo { "undo" } else { "redo" };
    let nothing = |doc: &str| ToolError::new("not_found", format!("{doc}: nothing to {word}"));
    let (label, next_undo, next_redo);
    if let Some(Ok(ed)) = p.sheets.get_mut(&doc) {
        label = if undo {
            ed.undo_label()
        } else {
            ed.redo_label()
        }
        .map(str::to_string)
        .ok_or_else(|| nothing(&doc))?;
        if undo {
            ed.undo();
        } else {
            ed.redo();
        }
        next_undo = ed.undo_label().map(str::to_string);
        next_redo = ed.redo_label().map(str::to_string);
    } else if let Some(ed) = p.board_editor(&doc) {
        label = if undo {
            ed.undo_label()
        } else {
            ed.redo_label()
        }
        .map(str::to_string)
        .ok_or_else(|| nothing(&doc))?;
        if undo {
            ed.undo();
        } else {
            ed.redo();
        }
        next_undo = ed.undo_label().map(str::to_string);
        next_redo = ed.redo_label().map(str::to_string);
    } else {
        return Err(nothing(&doc).hint("the document is not loaded – nothing was changed in it"));
    }
    let key = if undo { "undone" } else { "redone" };
    ok(
        format!("{doc}: {key} \"{label}\""),
        json!({"document": doc, key: label, "next_undo": next_undo, "next_redo": next_redo}),
    )
}

// ------------------------------------------------------------------------------------- project and documents

/// Refuse `what` (it closes the project) while the application would ask about unsaved documents or about windows with
/// changes nobody applied.
fn unsaved_first(app: &mut TracetiumApp, what: &str) -> Result<(), ToolError> {
    let mut dirty = app.dirty_documents();
    dirty.extend(crate::power::unsaved(app));
    if !dirty.is_empty() {
        return Err(ToolError::new(
            "busy",
            format!(
                "Unsaved changes in {} – {what} would ask the user what to do with them",
                dirty.join(", ")
            ),
        )
        .hint("save them with the tool save, or ask the user"));
    }
    let windows = app.unapplied_windows(tr_ui::project_windows::Gone::Project);
    if !windows.is_empty() {
        return Err(ToolError::new(
            "busy",
            format!(
                "Changes not applied yet in the open window {} – {what} would drop them",
                windows.join(", ")
            ),
        )
        .hint("ask the user to apply them or to close the window"));
    }
    Ok(())
}

/// D-079 (Q-162): the folders `create_project` may create projects in – the application's projects folder
/// (`<Documents>/Tracetium/Projects`) and the folders allowed at start with `--mcp-root`.
pub fn project_roots(app: &TracetiumApp) -> Vec<std::path::PathBuf> {
    app.projects_dir
        .iter()
        .chain(app.mcp_project_roots.iter())
        .cloned()
        .collect()
}

fn create_project(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    unsaved_first(app, "creating another project")?;
    let given = args["location"]
        .as_str()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let default = app.projects_dir.clone();
    let location = match (given, &default) {
        (Some(l), _) => std::path::PathBuf::from(l),
        (None, Some(d)) => d.clone(),
        (None, None) => {
            return Err(ToolError::new(
                "invalid",
                "No projects folder is known (the user's Documents folder was not found) – give location",
            )
            .hint("a folder allowed with --mcp-root"))
        }
    };
    // the application's projects folder is created when the first project goes into it (D-079)
    if let Some(d) = default.as_ref().filter(|d| **d == location && !d.is_dir()) {
        std::fs::create_dir_all(d).map_err(|e| {
            failed(format!(
                "The projects folder {} could not be created: {e}",
                d.display()
            ))
        })?;
    }
    // Q-207: a relative location (given, or a projects folder that is relative itself) means the server's working
    // directory – that is where the project is created. Checked as given, the folder test below read it as a path
    // INSIDE each allowed folder and let it through; the opened project's file is absolute as well.
    let location = std::path::absolute(&location).unwrap_or(location);
    if !location.is_dir() {
        return Err(ToolError::new(
            "invalid",
            format!(
                "The folder {} does not exist – location must be an existing folder",
                location.display()
            ),
        ));
    }
    let roots = project_roots(app);
    if !roots
        .iter()
        .any(|r| crate::safety::inside_folder(r, &location).is_ok())
    {
        let named: Vec<String> = roots.iter().map(|r| r.display().to_string()).collect();
        return Err(ToolError::new(
            "not_allowed",
            format!(
                "create_project creates projects only in {} – {} is outside{}",
                if named.is_empty() {
                    "folders allowed with --mcp-root (no projects folder is known)".to_string()
                } else {
                    named.join(", ")
                },
                location.display(),
                if named.len() > 1 { " all of them" } else { " it" }
            ),
        )
        .hint(format!(
            "omit location to use the projects folder, or ask the user to add --mcp-root \"{}\" to the \
             command that starts Tracetium (tracetium --mcp --mcp-root <folder>, may be repeated)",
            location.display()
        )));
    }
    let location = location.display().to_string();
    let location = location.as_str();
    // the Create Project window's own model and its Create button (the window never shows)
    app.open_new_project();
    let Some(np) = app.new_project.as_mut() else {
        return Err(failed("The Create Project window did not open"));
    };
    np.location = location.to_string();
    np.name = args["name"].as_str().unwrap_or_default().to_string();
    np.make_folder = args
        .get("create_folder")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let r = app.create_new_project();
    app.new_project = None;
    let file = r.map_err(failed)?;
    let Some(p) = app.project.as_ref().filter(|p| p.file == file) else {
        return Err(failed(format!(
            "{} was written but did not open",
            file.display()
        )));
    };
    ok(
        format!(
            "Created and opened project {} in {}",
            p.project.name,
            p.dir.display()
        ),
        json!({"project": project_json(p), "documents": documents_json(app)}),
    )
}

fn add_document(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    if app.project.is_none() {
        return Err(no_project());
    }
    let kind = match args["kind"].as_str() {
        Some("pcb") => tr_ui::adddoc::NewDocKind::Pcb,
        _ => tr_ui::adddoc::NewDocKind::Schematic,
    };
    let doc = app.add_new_document(kind).map_err(failed)?;
    let how = if app.project.as_ref().is_some_and(|p| p.is_kicad()) {
        "save it with document; its file name is fixed"
    } else {
        "save it with document and file_name"
    };
    ok(
        format!("Added {doc} to the project – not saved yet ({how})"),
        json!({"document": doc, "kind": args["kind"], "saved_once": false}),
    )
}

/// Projects › Add Existing to Project…: the window's own model and its Add button (the window never shows).
fn add_existing_document(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    if app.project.is_none() {
        return Err(no_project());
    }
    let path = args["path"].as_str().unwrap_or_default().trim();
    // documents this version works with – nothing else becomes a project document through a tool
    let lower = path.to_ascii_lowercase();
    if ![
        ".schdoc", ".pcbdoc", ".schlib", ".pcblib", ".intlib", ".outjob",
    ]
    .iter()
    .any(|e| lower.ends_with(e))
    {
        return Err(ToolError::new(
            "invalid",
            format!("{path} is not a document a project of this version holds"),
        )
        .hint("a .SchDoc, .PcbDoc, .SchLib, .PcbLib, .IntLib or .OutJob file"));
    }
    // a sheet, board or output job could later be changed and saved through tools – those stay inside the
    // project folder (safety rule 1). Libraries are only ever read, from wherever they are.
    let library = [".schlib", ".pcblib", ".intlib"]
        .iter()
        .any(|e| lower.ends_with(e));
    if !library {
        let dir = app
            .project
            .as_ref()
            .map(|p| p.dir.clone())
            .unwrap_or_default();
        let given = std::path::Path::new(path);
        let full = if given.is_absolute() {
            given.to_path_buf()
        } else {
            dir.join(given)
        };
        safety::inside_folder(&dir, &full).map_err(|e| {
            ToolError::new("outside_project", e)
                .hint("a sheet or board joins the project from inside the project folder; libraries may lie anywhere")
        })?;
    }
    app.open_add_existing();
    let Some(ae) = app.add_existing.as_mut() else {
        return Err(failed("The Add Existing to Project window did not open"));
    };
    ae.path = path.to_string();
    let r = app.confirm_add_existing();
    app.add_existing = None;
    let doc = r.map_err(failed)?;
    let kind = app
        .project
        .as_ref()
        .map(|p| kind_str(p.kind(&doc)))
        .unwrap_or_default();
    ok(
        format!("Added {doc} to the project – written into the project file at once (undo does not take it back)"),
        json!({"document": doc, "kind": kind, "documents": documents_json(app)}),
    )
}

// ------------------------------------------------------------------------------------- schematic placement

/// Load the library the placement tools use: the one named by `library` (inside the project folder), else the one
/// already loaded, else the project's first schematic library – the Place › Part window's own choice.
fn ensure_library(app: &mut TracetiumApp, args: &Value) -> Result<(), ToolError> {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    if let Some(lib) = args.get("library").and_then(Value::as_str) {
        // reading only: a library may lie anywhere (shared libraries usually do); a relative name is looked up
        // in the project folder. Only schematic library files are read.
        let given = std::path::Path::new(lib.trim());
        let path = if given.is_absolute() {
            given.to_path_buf()
        } else {
            p.dir.join(given)
        };
        let ext_ok = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("schlib") || e.eq_ignore_ascii_case("intlib"));
        if !ext_ok {
            return Err(ToolError::new(
                "invalid",
                format!("{lib} is not a schematic library (.SchLib or .IntLib)"),
            ));
        }
        if !path.is_file() {
            return Err(ToolError::new(
                "not_found",
                format!("There is no library file {}", path.display()),
            ));
        }
        let text = path.display().to_string();
        if app.library_path != text || app.library.is_empty() {
            let before = app.messages.len();
            app.library_path = text;
            app.load_library();
            if app.messages.len() > before {
                return Err(failed(app.messages.last().cloned().unwrap_or_default()));
            }
        }
    } else if app.library.is_empty() {
        let before = app.messages.len();
        app.open_place_part();
        app.show_place_part = false;
        if app.messages.len() > before {
            return Err(failed(app.messages.last().cloned().unwrap_or_default()));
        }
    }
    if app.library.is_empty() {
        return Err(ToolError::new(
            "not_found",
            "No schematic library is loaded and the project folder has none (.SchLib / .IntLib)",
        )
        .hint("name one with the argument library"));
    }
    Ok(())
}

/// The loaded library as the tools name it: relative to the project folder when it lies there, else its full path.
fn library_name(app: &TracetiumApp) -> String {
    let path = std::path::Path::new(app.library_path.trim());
    app.project
        .as_ref()
        .and_then(|p| {
            let dir = p.dir.canonicalize().ok()?;
            let full = path.canonicalize().ok()?;
            Some(full.strip_prefix(&dir).ok()?.display().to_string())
        })
        .unwrap_or_else(|| path.display().to_string())
}

/// The libraries Place › Part… offers on a KiCad sheet: the sheet's own symbols first, then the symbol libraries
/// of the project's table that are found and not switched off.
fn kicad_part_libraries(p: &OpenProject) -> Vec<String> {
    let mut libs = vec![tr_ui::kicad::SHEET_SYMBOLS.to_string()];
    if let Some(k) = p.kicad.as_ref() {
        libs.extend(k.part_libraries());
    }
    libs
}

/// The sheet of a KiCad project a part tool means: `document`, else the project's first sheet.
fn kicad_sheet(p: &OpenProject, args: &Value) -> Result<String, ToolError> {
    let doc = match args.get("document") {
        Some(_) => doc_arg(p, args)?,
        None => p
            .project
            .documents
            .iter()
            .find(|d| p.kind(&d.path) == DocKind::Schematic)
            .map(|d| d.path.clone())
            .ok_or_else(|| ToolError::new("invalid", "The project has no schematic sheet"))?,
    };
    want_kind(p, &doc, DocKind::Schematic)?;
    Ok(doc)
}

/// Place › Part… on a KiCad sheet, the window's two columns: the libraries and the symbols of one of them.
fn kicad_library_parts(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let doc = kicad_sheet(p, args)?;
    let libs = kicad_part_libraries(p);
    let lib = match args.get("library").and_then(Value::as_str).map(str::trim) {
        None => tr_ui::kicad::SHEET_SYMBOLS.to_string(),
        Some(w) => libs
            .iter()
            .find(|l| l.eq_ignore_ascii_case(w))
            .cloned()
            .ok_or_else(|| {
                ToolError::new(
                    "not_found",
                    format!("Place › Part offers no library {w:?} on {doc}"),
                )
                .hint(format!("libraries: {}", libs.join(", ")))
            })?,
    };
    let entries = p.kicad_part_entries(&doc, &lib).map_err(failed)?;
    let items: Vec<Value> = entries
        .iter()
        .map(|e| json!({"name": e.lib_id, "symbol": e.name, "description": e.description, "power": e.power}))
        .collect();
    let (total, shown) = paged(items, args);
    ok(
        format!("{lib}: {total} symbols ({} returned)", shown.len()),
        json!({"library": lib, "libraries": libs, "document": doc, "total": total, "parts": shown}),
    )
}

fn list_library_parts(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    if app.project.as_ref().is_some_and(OpenProject::is_kicad) {
        return kicad_library_parts(app, args);
    }
    ensure_library(app, args)?;
    let items: Vec<Value> = app
        .library
        .iter()
        .map(|c| {
            let comp = c.objects.first().filter(|o| o.kind == SchKind::Component);
            // PartCount is stored as parts + 1
            let parts = comp.map(|o| (o.part_count - 1).max(1)).unwrap_or(1);
            let designator = c
                .objects
                .iter()
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| o.text.clone());
            json!({"name": c.name, "description": c.description, "parts": parts, "designator": designator,
                "pins": c.objects.iter().filter(|o| o.kind == SchKind::Pin).count()})
        })
        .collect();
    let (total, shown) = paged(items, args);
    let lib = library_name(app);
    ok(
        format!("{lib}: {total} components ({} returned)", shown.len()),
        json!({"library": lib, "total": total, "parts": shown}),
    )
}

/// What [`project_footprints`] read: per library document its footprints (as the tools list them), and the
/// libraries that could not be read (document: reason).
type FootprintLibraries = (Vec<(String, Vec<Value>)>, Vec<String>);

/// The project's footprint libraries (PcbLib / IntLib documents) as (document, footprints) – the libraries
/// Update PCB Document looks a part's footprint up in. A library that cannot be read is left out and named.
fn project_footprints(app: &mut TracetiumApp) -> Result<FootprintLibraries, ToolError> {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let docs: Vec<String> = p
        .project
        .documents
        .iter()
        .map(|d| d.path.clone())
        .filter(|d| {
            let l = d.to_ascii_lowercase();
            l.ends_with(".pcblib") || l.ends_with(".intlib")
        })
        .collect();
    let (mut libs, mut unread) = (Vec::new(), Vec::new());
    for d in docs {
        match p.load_fplib(&d) {
            Ok(fps) => {
                let items = fps
                    .iter()
                    .map(|f| {
                        json!({"name": f.name, "description": f.description, "pads": f.board.pads().len(),
                            "library": d})
                    })
                    .collect();
                libs.push((d, items));
            }
            Err(e) => unread.push(format!("{d}: {e}")),
        }
    }
    Ok((libs, unread))
}

/// The footprints of the project's footprint libraries – the names set_footprint and update_pcb know.
fn list_footprints(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let (libs, unread) = project_footprints(app)?;
    let wanted = args.get("library").and_then(Value::as_str);
    let file = |d: &str| d.rsplit(['/', '\\']).next().unwrap_or(d).to_string();
    if let Some(w) = wanted {
        if !libs
            .iter()
            .any(|(d, _)| d.eq_ignore_ascii_case(w) || file(d).eq_ignore_ascii_case(w))
        {
            let names: Vec<&str> = libs.iter().map(|(d, _)| d.as_str()).collect();
            return Err(ToolError::new(
                "unknown_document",
                format!("The project has no footprint library {w:?}"),
            )
            .hint(format!("footprint libraries: {}", names.join(", "))));
        }
    }
    let libraries: Vec<&str> = libs.iter().map(|(d, _)| d.as_str()).collect();
    let libraries = json!(libraries);
    let items: Vec<Value> = libs
        .into_iter()
        .filter(|(d, _)| {
            wanted.is_none_or(|w| d.eq_ignore_ascii_case(w) || file(d).eq_ignore_ascii_case(w))
        })
        .flat_map(|(_, items)| items)
        .collect();
    let (total, shown) = paged(items, args);
    let mut text = format!("{total} footprints ({} returned)", shown.len());
    if !unread.is_empty() {
        text.push_str(&format!(" – not readable: {}", unread.join("; ")));
    }
    ok(
        text,
        json!({"libraries": libraries, "total": total, "footprints": shown, "unreadable": unread}),
    )
}

/// Properties › Footprint of a part: the name of its current PCB model.
fn set_footprint(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let Some(name) = tr_ui::place::clip_text(args["footprint"].as_str().unwrap_or_default()) else {
        return Err(ToolError::new(
            "invalid",
            "footprint is empty, longer than 255 characters or contains |",
        ));
    };
    let holders: Vec<String> = project_footprints(app)?
        .0
        .into_iter()
        .filter(|(_, items)| items.iter().any(|f| f["name"] == name.as_str()))
        .map(|(d, _)| d)
        .collect();
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let given = sheet_ids(&ed.sheet, &id_list(&json!({"ids": [args["id"].clone()]})))?;
    let Some(part) = given.first().copied() else {
        return Err(ToolError::new("invalid", "id is missing"));
    };
    let o = ed
        .sheet
        .get(part)
        .ok_or_else(|| failed("object vanished"))?;
    if o.kind != SchKind::Component {
        return Err(ToolError::new(
            "invalid",
            format!(
                "Object {} is a {} – a footprint belongs to a part (kind Component)",
                part.0,
                sch_kind(o.kind)
            ),
        )
        .hint("get_sheet with kinds [\"Component\"] or list_parts gives the ids of the parts"));
    }
    let designator = ed
        .sheet
        .children(part)
        .find(|c| c.kind == SchKind::Designator)
        .map(|d| d.text.clone())
        .unwrap_or_default();
    let Some((_, current)) = tr_ui::place::current_footprint(&ed.sheet, part) else {
        return Err(ToolError::new(
            "invalid",
            format!("{designator}: The part has no PCB footprint model"),
        )
        .hint("Properties shows – for it; a part placed from a library component with a footprint has one"));
    };
    let Some(before) = tr_ui::place::change_footprint(ed, part, &name) else {
        return Err(ToolError::new(
            "invalid",
            format!("The footprint of {designator} already is {current} – nothing changed"),
        ));
    };
    let undo = ed.undo_label().unwrap_or_default().to_string();
    let mut text = format!("{doc}: footprint of {designator} {before} → {name} (undo: {undo})");
    if holders.is_empty() {
        text.push_str(&format!(
            " – no footprint library of the project holds {name} (list_footprints): update_pcb can place it only from the library file the part names"
        ));
    } else {
        text.push_str(" – update_pcb brings the change to the board");
    }
    ok(
        text,
        json!({"document": doc, "id": part.0, "designator": designator, "before": before, "footprint": name,
            "in_libraries": holders, "undo": undo, "modified": [doc]}),
    )
}

/// The argument point (mil) on the sheet of `ed`; refused outside the sheet – nothing is placed where the user
/// cannot see it.
fn sheet_point(sheet: &Sheet, v: &Value, what: &str) -> Result<Point, ToolError> {
    let (x, y) = (
        v["x"].as_f64().unwrap_or_default(),
        v["y"].as_f64().unwrap_or_default(),
    );
    let p = Point::mil(x, y);
    if p.x < 0 || p.y < 0 || p.x > sheet.width || p.y > sheet.height {
        return Err(ToolError::new(
            "invalid",
            format!(
                "{what} ({x}, {y}) mil is outside the sheet ({} x {} mil)",
                round(to_mil(sheet.width), 1),
                round(to_mil(sheet.height), 1)
            ),
        ));
    }
    Ok(p)
}

/// The schematic document of a placement tool: shown in the window (the user watches), loaded, not mid-drag.
fn sheet_for_edit(app: &mut TracetiumApp, args: &Value) -> Result<String, ToolError> {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    want_kind(p, &doc, DocKind::Schematic)?;
    app.open_document(&doc);
    let p = app.project.as_mut().ok_or_else(no_project)?;
    p.load(&doc).map_err(failed)?;
    Ok(doc)
}

/// The answer of a placement tool: the new object as get_sheet returns it and the undo step it made.
fn placed(app: &mut TracetiumApp, doc: &str, id: tr_model::sch::SchId, what: &str) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .editor(doc)
        .ok_or_else(|| failed(format!("{doc} is not loaded")))?;
    let o = ed
        .sheet
        .get(id)
        .ok_or_else(|| failed(format!("{what} was not placed")))?;
    let object = sch_object(&ed.sheet, o);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!("{doc}: {what} placed, id {} (undo: {undo})", id.0),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

/// The part on the cursor prepared the way the placement keys and Properties do it: turned, mirrored, with the
/// designator and comment the call names.
fn prepare_clip(clip: &mut Vec<SchObject>, args: &Value) -> Result<(), ToolError> {
    let turns = (args.get("rotation").and_then(Value::as_u64).unwrap_or(0) / 90 % 4) as u8;
    if turns != 0 {
        tr_ui::turn_clip(clip, turns);
    }
    if args.get("mirror").and_then(Value::as_bool) == Some(true) {
        tr_ui::mirror_clip(clip, true);
    }
    if let Some(d) = args.get("designator").and_then(Value::as_str) {
        if !tr_ui::place::set_clip_designator(clip, d) {
            return Err(ToolError::new(
                "invalid",
                format!("{d:?} cannot be the designator (empty, longer than 255 characters or contains |)"),
            ));
        }
    }
    if let Some(c) = args.get("comment").and_then(Value::as_str) {
        if !tr_ui::place::set_clip_comment(clip, c) {
            return Err(ToolError::new(
                "invalid",
                format!(
                    "{c:?} cannot be the comment (empty, longer than 255 characters or contains |)"
                ),
            ));
        }
    }
    Ok(())
}

/// Place › Part on a KiCad sheet: the symbol picked in the window's list (`name` = its lib_id `library:Symbol`,
/// or the bare symbol name with `library`, or a symbol of the sheet itself), then the click.
fn place_part_kicad(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let name = args["name"].as_str().unwrap_or_default().trim().to_string();
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let libs = kicad_part_libraries(p);
    let wanted_lib = args.get("library").and_then(Value::as_str).map(str::trim);
    // the library column the user would click: named by the call, by the lib_id's prefix, else the sheet's own
    let column = match wanted_lib {
        Some(w) => libs
            .iter()
            .find(|l| l.eq_ignore_ascii_case(w))
            .cloned()
            .ok_or_else(|| {
                ToolError::new(
                    "not_found",
                    format!("Place › Part offers no library {w:?} on {doc}"),
                )
                .hint(format!("libraries: {}", libs.join(", ")))
            })?,
        None => name
            .split_once(':')
            .and_then(|(nick, _)| libs.iter().find(|l| l.as_str() == nick).cloned())
            .unwrap_or_else(|| tr_ui::kicad::SHEET_SYMBOLS.to_string()),
    };
    // reading the column's list is what loads a library of the table (the window does it on the click)
    let entries = p.kicad_part_entries(&doc, &column).map_err(failed)?;
    let Some(entry) = entries
        .iter()
        .find(|e| e.lib_id == name)
        .or_else(|| entries.iter().find(|e| e.name == name))
        .or_else(|| {
            entries
                .iter()
                .find(|e| e.lib_id.eq_ignore_ascii_case(&name))
        })
        .cloned()
    else {
        let names: Vec<&str> = entries.iter().take(40).map(|e| e.lib_id.as_str()).collect();
        return Err(
            ToolError::new("not_found", format!("{column} has no symbol {name:?}")).hint(format!(
                "symbols: {} – other libraries: {}",
                names.join(", "),
                libs.join(", ")
            )),
        );
    };
    let mut clip = p
        .kicad_part_clip(&doc, &entry.lib_id)
        .map_err(|why| failed(format!("Place Part – {}: {why}", entry.lib_id)))?;
    if clip.is_empty() {
        return Err(failed(format!(
            "{}: the symbol draws nothing",
            entry.lib_id
        )));
    }
    prepare_clip(&mut clip, args)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let ids = tr_ui::place::part(ed, &entry.name, &clip, at);
    let Some(id) = ids.first().copied() else {
        return Err(failed(format!("{} was not placed", entry.lib_id)));
    };
    placed(app, &doc, id, &format!("part {}", entry.lib_id))
}

fn place_part(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    if app.project.as_ref().is_some_and(OpenProject::is_kicad) {
        return place_part_kicad(app, args);
    }
    ensure_library(app, args)?;
    let name = args["name"].as_str().unwrap_or_default().trim();
    let Some(comp) = app
        .library
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
    else {
        let names: Vec<&str> = app
            .library
            .iter()
            .take(40)
            .map(|c| c.name.as_str())
            .collect();
        return Err(ToolError::new(
            "not_found",
            format!(
                "The library {} has no component {name:?}",
                library_name(app)
            ),
        )
        .hint(format!("components: {}", names.join(", "))));
    };
    let (lib_name, mut clip) = (comp.name.clone(), tr_ui::libclip::library_clip(comp));
    if clip.first().map(|o| o.kind) != Some(SchKind::Component) {
        return Err(failed(format!(
            "{lib_name} cannot be placed – its library record has no component"
        )));
    }
    prepare_clip(&mut clip, args)?;
    tr_ui::libclip::settle_texts(&mut clip);
    let doc = sheet_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let ids = tr_ui::place::part(ed, &lib_name, &clip, at);
    let Some(id) = ids.first().copied() else {
        return Err(failed(format!("{lib_name} was not placed")));
    };
    placed(app, &doc, id, &format!("part {lib_name}"))
}

fn place_wire(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    place_wire_or_bus(app, args, false)
}

/// Place › Bus: the same vertices and the same commit step as a wire, with the bus tool's own width.
fn place_bus(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    place_wire_or_bus(app, args, true)
}

fn place_wire_or_bus(app: &mut TracetiumApp, args: &Value, bus: bool) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let (what, width) = if bus {
        ("bus", app.sheet_defaults.bus_width)
    } else {
        ("wire", app.sheet_defaults.wire_width)
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let mut pts = Vec::new();
    for (i, v) in args["points"].as_array().into_iter().flatten().enumerate() {
        let pt = sheet_point(&ed.sheet, v, &format!("points[{i}]"))?;
        if pts.last() == Some(&pt) {
            return Err(ToolError::new(
                "invalid",
                format!("points[{i}] repeats the vertex before it – a {what} segment needs two different ends"),
            ));
        }
        pts.push(pt);
    }
    let id = tr_ui::place::wire(ed, &pts, width, bus);
    placed(app, &doc, id, what)
}

/// Place › Bus Entry: one click with the orientation Space gives the tool.
fn place_bus_entry(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let orientation = (args.get("orientation").and_then(Value::as_u64).unwrap_or(0) / 90 % 4) as u8;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    // the far end is part of the object: it has to be on the sheet too
    let far = at + tr_ui::bus_entry_dir(orientation);
    if far.x < 0 || far.y < 0 || far.x > ed.sheet.width || far.y > ed.sheet.height {
        return Err(ToolError::new(
            "invalid",
            format!(
                "the other end of the entry ({}, {}) mil is outside the sheet",
                round(to_mil(far.x), 3),
                round(to_mil(far.y), 3)
            ),
        )
        .hint("another orientation, or a point 100 mil further inside"));
    }
    let id = tr_ui::place::bus_entry(ed, at, orientation);
    placed(app, &doc, id, "bus entry")
}

/// Place › Text String: one click with the text the user would type in Properties while the tool is paused.
fn place_text(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let typed = args["text"].as_str().unwrap_or_default();
    let Some(text) = tr_ui::place::clip_text(&tr_ui::place::stored_text(typed, false)) else {
        return Err(ToolError::new(
            "invalid",
            "text is empty, longer than 255 characters or contains |",
        )
        .hint("several lines belong into a text frame: place_text_frame"));
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::text_string(ed, at, &text);
    placed(app, &doc, id, "text string")
}

/// Place › Text Frame: the two corner clicks, with the text of Properties (line breaks kept).
/// The five tools of Place › Drawing Tools on a sheet.
#[derive(Clone, Copy, PartialEq)]
enum Draw {
    Line,
    Polygon,
    Rectangle,
    Ellipse,
    Arc,
}

/// The names of the four line widths of a sheet drawing, as Properties lists them.
const DRAW_WIDTHS: [&str; 4] = ["smallest", "small", "medium", "large"];
/// Names of the line end shapes by stored value.
const LINE_ENDS: [&str; 7] = [
    "none",
    "arrow",
    "solid_arrow",
    "tail",
    "solid_tail",
    "circle",
    "square",
];

/// The value of the word argument `key` in `names`; `None` = not given.
fn draw_word(args: &Value, key: &str, names: &[&str]) -> Result<Option<usize>, ToolError> {
    let Some(w) = args.get(key).and_then(Value::as_str) else {
        return Ok(None);
    };
    let i = names.iter().position(|n| n.eq_ignore_ascii_case(w));
    i.map(Some).ok_or_else(|| {
        ToolError::new(
            "invalid",
            format!("{key} {w:?} is not one of {}", names.join(", ")),
        )
    })
}

/// The keys of the end shapes a draw_line call asks for, as the reference stores them (0 = no key).
fn line_end_keys(args: &Value) -> Result<Vec<(&'static str, usize)>, ToolError> {
    let start = draw_word(args, "start_shape", &LINE_ENDS)?.unwrap_or(0);
    let end = draw_word(args, "end_shape", &LINE_ENDS)?.unwrap_or(0);
    let size = draw_word(args, "shape_size", &DRAW_WIDTHS)?;
    if size.is_some() && start == 0 && end == 0 {
        return Err(ToolError::new(
            "invalid",
            "shape_size needs a start_shape or an end_shape",
        ));
    }
    let mut keys = vec![
        ("StartLineShape", start),
        ("EndLineShape", end),
        ("LineShapeSize", size.unwrap_or(0)),
    ];
    keys.retain(|k| k.1 != 0);
    Ok(keys)
}

/// A length argument of a sheet drawing (mil, > 0) as the canvas tools store it.
fn draw_len(args: &Value, key: &str) -> Result<tr_model::Coord, ToolError> {
    let mil = args[key].as_f64().unwrap_or_default();
    let v = tr_ui::place::draw_length(Point::mil(mil, 0.0).x as f64);
    if !(mil.is_finite() && v > 0) {
        return Err(ToolError::new(
            "invalid",
            format!("{key} must be greater than 0 mil"),
        ));
    }
    Ok(v)
}

/// Place › Drawing Tools › Line / Polygon / Rectangle / Ellipse / Arc: the clicks of the canvas tool as arguments,
/// with the width and fill the paused tool's Properties would give it. line_width / filled are arguments of this
/// call only – the session's own values for the user's next drawing stay as they are.
fn draw_shape(app: &mut TracetiumApp, args: &Value, kind: Draw) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let (k, what) = match kind {
        Draw::Line => (0, "line"),
        Draw::Polygon => (1, "polygon"),
        Draw::Rectangle => (2, "rectangle"),
        Draw::Ellipse => (3, "ellipse"),
        Draw::Arc => (4, "arc"),
    };
    let mut d = app.sheet_defaults.clone();
    if let Some(i) = draw_word(args, "line_width", &DRAW_WIDTHS)? {
        d.draw_width[k] = i as u8;
    }
    let ends = line_end_keys(args)?;
    if let Some(f) = args.get("filled").and_then(Value::as_bool) {
        if (1..=3).contains(&k) {
            d.draw_solid[k - 1] = f;
        }
    }
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let id = match kind {
        Draw::Line | Draw::Polygon => {
            let mut pts: Vec<Point> = Vec::new();
            for (i, v) in args["points"].as_array().into_iter().flatten().enumerate() {
                let pt = sheet_point(&ed.sheet, v, &format!("points[{i}]"))?;
                if pts.last() == Some(&pt) {
                    return Err(ToolError::new(
                        "invalid",
                        format!("points[{i}] repeats the vertex before it"),
                    ));
                }
                pts.push(pt);
            }
            if kind == Draw::Polygon {
                if pts.len() > 1 && pts.first() == pts.last() {
                    return Err(ToolError::new(
                        "invalid",
                        "the last vertex repeats the first – a polygon closes by itself",
                    ));
                }
                // twice the area (shoelace) in mil²: 0 = every vertex on one line
                let a2: f64 = (0..pts.len())
                    .map(|i| {
                        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                        to_mil(a.x) * to_mil(b.y) - to_mil(b.x) * to_mil(a.y)
                    })
                    .sum();
                if pts.len() < 3 || a2.abs() < 1e-6 {
                    return Err(ToolError::new(
                        "invalid",
                        "a polygon needs at least three vertices that are not on one line",
                    ));
                }
                tr_ui::place::draw_polygon(ed, &pts, &d)
            } else {
                tr_ui::place::draw_line_with(ed, &pts, &d, |o| {
                    for (key, v) in ends {
                        o.props.set(key, v.to_string());
                    }
                })
            }
        }
        Draw::Rectangle => {
            let a = sheet_point(&ed.sheet, &args["from"], "from")?;
            let c = sheet_point(&ed.sheet, &args["to"], "to")?;
            if a.x == c.x || a.y == c.y {
                return Err(ToolError::new(
                    "invalid",
                    "from and to share an x or a y – a rectangle has an area",
                )
                .hint("give two opposite corners; a straight line is draw_line"));
            }
            tr_ui::place::draw_rect(ed, a, c, &d)
        }
        Draw::Ellipse | Draw::Arc => {
            let m = sheet_point(&ed.sheet, &args["center"], "center")?;
            let (rx, ry) = if kind == Draw::Ellipse {
                (draw_len(args, "radius_x")?, draw_len(args, "radius_y")?)
            } else {
                let r = draw_len(args, "radius")?;
                (r, r)
            };
            // the whole curve has to be on the sheet (for an arc: its whole circle – the simple rule)
            if m.x - rx < 0
                || m.y - ry < 0
                || m.x + rx > ed.sheet.width
                || m.y + ry > ed.sheet.height
            {
                return Err(ToolError::new(
                    "invalid",
                    format!(
                        "the {} around center reaches outside the sheet ({} x {} mil)",
                        if kind == Draw::Ellipse {
                            "ellipse"
                        } else {
                            "circle of the arc"
                        },
                        round(to_mil(ed.sheet.width), 1),
                        round(to_mil(ed.sheet.height), 1)
                    ),
                )
                .hint("a smaller radius, or a center further inside"));
            }
            if kind == Draw::Ellipse {
                tr_ui::place::draw_ellipse(ed, m, rx, ry, &d)
            } else {
                let mut ang = [0.0; 2];
                for (a, key) in ang.iter_mut().zip(["start_angle", "end_angle"]) {
                    let v = args[key].as_f64().unwrap_or_default();
                    if !v.is_finite() {
                        return Err(ToolError::new("invalid", format!("{key} is not a number")));
                    }
                    *a = tr_ui::place::draw_angle(v);
                }
                tr_ui::place::draw_arc(ed, m, rx, ang[0], ang[1], &d)
            }
        }
    };
    let id = id.ok_or_else(|| failed(format!("the {what} was not placed")))?;
    placed(app, &doc, id, what)
}

/// Place › Sheet Symbol: the two corner clicks, with the Designator and File Name of Properties. The names are
/// arguments of this call only – the session's own values for the user's next sheet symbol stay as they are.
fn place_sheet_symbol(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let Some(name) = tr_ui::place::clip_text(args["name"].as_str().unwrap_or_default()) else {
        return Err(ToolError::new(
            "invalid",
            "name is empty, longer than 255 characters or contains |",
        ));
    };
    let file = match args.get("file_name").and_then(Value::as_str) {
        None => format!("{name}.SchDoc"),
        Some(f) => tr_ui::place::clip_text(f).ok_or_else(|| {
            ToolError::new(
                "invalid",
                "file_name is empty, longer than 255 characters or contains |",
            )
        })?,
    };
    // a child sheet lives beside the project's other documents: a bare file name, never a path
    if file.contains(['/', '\\', ':']) || file == "." || file == ".." {
        return Err(ToolError::new(
            "invalid",
            format!("file_name {file:?} is a path – give the bare file name of the child sheet"),
        )
        .hint("for example Power.SchDoc"));
    }
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let child_known = p.project.documents.iter().any(|d| {
        d.path
            .rsplit(['/', '\\'])
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(&file))
    });
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let a = sheet_point(&ed.sheet, &args["from"], "from")?;
    let c = sheet_point(&ed.sheet, &args["to"], "to")?;
    let ids = tr_ui::place::sheet_symbol(ed, a, c, &name, &file);
    let Some(id) = ids.first().copied() else {
        return Err(ToolError::new(
            "invalid",
            "from and to share an x or a y – a sheet symbol is a rectangle with an area",
        )
        .hint("give two opposite corners"));
    };
    let mut r = placed(app, &doc, id, &format!("sheet symbol {name}"))?;
    if !child_known {
        r.text.push_str(&format!(
            " – the project has no document {file} yet: add_document (schematic) and save with file_name {file} make the child sheet"
        ));
    }
    if let Some(m) = r.data.as_object_mut() {
        m.insert("file_name".into(), json!(file));
        m.insert("child_in_project".into(), json!(child_known));
    }
    Ok(r)
}

fn place_net_label(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let Some(name) = tr_ui::place::clip_text(args["name"].as_str().unwrap_or_default()) else {
        return Err(ToolError::new("invalid", "name is empty or contains |"));
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::net_label(ed, at, &name);
    placed(app, &doc, id, &format!("net label {name}"))
}

fn place_power_port(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let Some(name) = tr_ui::place::clip_text(args["name"].as_str().unwrap_or_default()) else {
        return Err(ToolError::new("invalid", "name is empty or contains |"));
    };
    let style = match args.get("style").and_then(Value::as_str) {
        None => tr_ui::place::power_style_by_name("Bar").unwrap_or(app.sheet_defaults.power_style),
        Some(s) => tr_ui::place::power_style_by_name(s).ok_or_else(|| {
            ToolError::new("invalid", format!("{s:?} is not a power port style")).hint(format!(
                "styles: {}",
                tr_ui::place::power_style_names().join(", ")
            ))
        })?,
    };
    let orientation = (args.get("orientation").and_then(Value::as_u64).unwrap_or(0) / 90 % 4) as u8;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::power_port(ed, at, &name, style, orientation);
    placed(app, &doc, id, &format!("power port {name}"))
}

fn place_port(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let Some(name) = tr_ui::place::clip_text(args["name"].as_str().unwrap_or_default()) else {
        return Err(ToolError::new("invalid", "name is empty or contains |"));
    };
    let io_type = match args.get("io_type").filter(|v| !v.is_null()) {
        None => 0,
        Some(v) => v
            .as_str()
            .and_then(|t| PORT_IO.iter().position(|n| *n == t))
            .ok_or_else(|| {
                ToolError::new("invalid", format!("io_type {v} is not known"))
                    .hint("unspecified, output, input or bidirectional")
            })? as u8,
    };
    let width = match args.get("width").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(tr_model::units::mil(
            v.as_f64()
                .filter(|w| (100.0..=10000.0).contains(w))
                .ok_or_else(|| ToolError::new("invalid", "width must be 100 to 10000 mil"))?,
        )),
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::typed_port(ed, at, &name, io_type, width);
    placed(app, &doc, id, &format!("port {name}"))
}

/// Port `IOType` 0..3 as the MCP tools name it.
const PORT_IO: [&str; 4] = ["unspecified", "output", "input", "bidirectional"];

fn place_junction(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let color = app.sheet_defaults.junction_color;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::junction(ed, at, color);
    placed(app, &doc, id, "junction")
}

fn place_no_erc(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let (color, all) = (
        app.sheet_defaults.no_erc_color,
        app.sheet_defaults.no_erc_suppress_all,
    );
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::no_erc(ed, at, color, all);
    placed(app, &doc, id, "No ERC directive")
}

/// Place › Directives › Parameter Set / Differential Pair: one click, with the class names the user would type in
/// Properties while the placement is paused. The names are arguments of this call only – the session's own values
/// for the user's next directive stay as they are.
fn place_directive(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let pair = args["kind"].as_str() == Some("differential_pair");
    let name = |key: &str| -> Result<String, ToolError> {
        match args.get(key).and_then(Value::as_str) {
            None => Ok(String::new()),
            Some(t) => tr_ui::place::clip_text(t)
                .ok_or_else(|| ToolError::new("invalid", format!("{key} is empty or contains |"))),
        }
    };
    let (net_class, pair_class) = (name("net_class")?, name("pair_class")?);
    if !pair && args.get("pair_class").is_some() {
        return Err(ToolError::new(
            "invalid",
            "pair_class belongs to a differential pair directive",
        )
        .hint("kind differential_pair, or net_class for a net class"));
    }
    let orientation = (args.get("orientation").and_then(Value::as_u64).unwrap_or(0) / 90 % 4) as u8;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::directive(ed, at, pair, orientation, &net_class, &pair_class)
        .ok_or_else(|| failed("the directive was not placed"))?;
    let parameters = directive_parameters(&ed.sheet, id);
    // what the compiled design makes of it: the net (or bus) the directive stands on
    let (nl, _) = p.compiled_netlist();
    let found = nl
        .directives
        .iter()
        .find(|d| d.object == id && d.doc.eq_ignore_ascii_case(&doc));
    let net = found.and_then(|d| d.net.clone());
    let bus = found
        .and_then(|d| d.bus.as_ref())
        .map(|(name, nets)| json!({"name": name, "nets": nets}));
    let what = if pair {
        "differential pair directive"
    } else {
        "parameter set directive"
    };
    let mut r = placed(app, &doc, id, what)?;
    match (&net, &bus) {
        (Some(n), _) => r.text.push_str(&format!(" on net {n}")),
        (None, Some(b)) => r.text.push_str(&format!(" on bus {}", b["name"])),
        (None, None) => r.text.push_str(
            " – it touches no net: its class / differential pair will not be transferred (put it on a wire, \
             on the end of a pin or on a bus; undo takes it back)",
        ),
    }
    if let Some(m) = r.data.as_object_mut() {
        m.insert("parameters".into(), parameters);
        m.insert("net".into(), json!(net));
        m.insert("bus".into(), bus.unwrap_or(Value::Null));
    }
    Ok(r)
}

/// What the sheet's active compile masks hide from the compiler, as data: id, kind and the text a user knows the
/// object by (designator of a part, name / text of the others).
fn hidden_by_masks(sheet: &Sheet) -> Vec<Value> {
    tr_conn::mask::masked_ids(sheet)
        .into_iter()
        .filter_map(|id| sheet.get(id))
        .map(|o| {
            let label = if o.kind == SchKind::Component {
                sheet
                    .children(o.id)
                    .find(|c| c.kind == SchKind::Designator)
                    .map(|d| d.text.clone())
                    .unwrap_or_default()
            } else if o.text.is_empty() {
                o.name.clone()
            } else {
                o.text.clone()
            };
            json!({"id": o.id.0, "kind": sch_kind(o.kind), "label": label})
        })
        .collect()
}

/// The ids of `after` that are not in `before` and the other way round (both lists as [`hidden_by_masks`] gives).
fn hidden_change(before: &[Value], after: &[Value]) -> (Vec<Value>, Vec<Value>) {
    let ids = |l: &[Value]| -> Vec<Value> { l.iter().map(|v| v["id"].clone()).collect() };
    let (b, a) = (ids(before), ids(after));
    (
        a.iter().filter(|i| !b.contains(i)).cloned().collect(),
        b.iter().filter(|i| !a.contains(i)).cloned().collect(),
    )
}

/// Place › Directives › Compile Mask: the two clicks of the tool (opposite corners). The answer says what the
/// compiler no longer sees.
fn place_compile_mask(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let a = sheet_point(&ed.sheet, &args["from"], "from")?;
    let c = sheet_point(&ed.sheet, &args["to"], "to")?;
    let before = hidden_by_masks(&ed.sheet);
    let id = tr_ui::place::compile_mask(ed, a, c).ok_or_else(|| {
        ToolError::new(
            "invalid",
            "from and to share an x or a y – a compile mask is a rectangle with an area",
        )
        .hint("give two opposite corners")
    })?;
    let hidden = hidden_by_masks(&ed.sheet);
    let (newly, _) = hidden_change(&before, &hidden);
    let mut r = placed(app, &doc, id, "compile mask")?;
    if newly.is_empty() {
        r.text.push_str(
            " – it hides nothing: an object is hidden only when it lies WHOLLY inside (a part with every pin              end, a wire with every vertex)",
        );
    } else {
        r.text.push_str(&format!(
            " – {} object(s) are now hidden from the compiler (no nets, no Validate, no Update PCB)",
            newly.len()
        ));
    }
    if let Some(m) = r.data.as_object_mut() {
        m.insert("newly_hidden".into(), Value::Array(newly));
        m.insert("hidden".into(), Value::Array(hidden));
    }
    Ok(r)
}

/// Properties › Collapsed of a compile mask: collapsed = the mask is disabled and hides nothing.
fn set_compile_mask(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let Some(collapsed) = args.get("collapsed").and_then(Value::as_bool) else {
        return Err(ToolError::new("invalid", "collapsed is missing"));
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let given = sheet_ids(&ed.sheet, &id_list(&json!({"ids": [args["id"].clone()]})))?;
    let Some(id) = given.first().copied() else {
        return Err(ToolError::new("invalid", "id is missing"));
    };
    let o = ed.sheet.get(id).ok_or_else(|| failed("object vanished"))?;
    if o.kind != SchKind::CompileMask {
        return Err(ToolError::new(
            "invalid",
            format!(
                "Object {} is a {} – Collapsed belongs to a compile mask (kind CompileMask)",
                id.0,
                sch_kind(o.kind)
            ),
        )
        .hint("get_sheet with kinds [\"CompileMask\"] gives the ids of the masks"));
    }
    let was = !tr_conn::mask::is_active(o);
    let before = hidden_by_masks(&ed.sheet);
    if was == collapsed {
        return ok(
            format!(
                "{doc}: compile mask {} is already {} – nothing changed",
                id.0,
                if collapsed { "collapsed" } else { "expanded" }
            ),
            json!({"document": doc, "id": id.0, "collapsed": collapsed, "before": was, "changed": false,
                "newly_hidden": [], "no_longer_hidden": [], "hidden": before, "undo": Value::Null,
                "modified": []}),
        );
    }
    tr_ui::place::set_masks_collapsed(ed, &[id], collapsed);
    let hidden = hidden_by_masks(&ed.sheet);
    let (newly, back) = hidden_change(&before, &hidden);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: compile mask {} is now {} – {} object(s) newly hidden, {} back in the design (undo: {undo})",
            id.0,
            if collapsed { "collapsed (disabled)" } else { "expanded (active)" },
            newly.len(),
            back.len()
        ),
        json!({"document": doc, "id": id.0, "collapsed": collapsed, "before": was, "changed": true,
            "newly_hidden": newly, "no_longer_hidden": back, "hidden": hidden, "undo": undo,
            "modified": [doc]}),
    )
}

/// The argument `ids` (object ids of one document), without repeats, in the order given.
fn id_list(args: &Value) -> Vec<u64> {
    let mut ids: Vec<u64> = Vec::new();
    for v in args["ids"].as_array().into_iter().flatten() {
        if let Some(i) = v.as_u64() {
            if !ids.contains(&i) {
                ids.push(i);
            }
        }
    }
    ids
}

/// The document of a tool that works on sheets and boards alike: shown in the window and loaded.
fn doc_for_edit(app: &mut TracetiumApp, args: &Value) -> Result<(String, DocKind), ToolError> {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    let kind = p.kind(&doc);
    match kind {
        DocKind::Schematic => {
            app.open_document(&doc);
            let p = app.project.as_mut().ok_or_else(no_project)?;
            p.load(&doc).map_err(failed)?;
        }
        DocKind::Pcb => {
            app.open_document(&doc);
            let p = app.project.as_mut().ok_or_else(no_project)?;
            if let Err(e) = p.load_board(&doc) {
                return Err(failed(e.clone()));
            }
        }
        k => {
            return Err(ToolError::new(
                "wrong_document_kind",
                format!(
                    "{doc} is a {} document – this tool needs a schematic or pcb document",
                    kind_str(k)
                ),
            ))
        }
    }
    Ok((doc, kind))
}

/// The sheet objects `ids` name; an id that is not an object of the sheet is the error `not_found`.
fn sheet_ids(sheet: &Sheet, ids: &[u64]) -> Result<Vec<tr_model::sch::SchId>, ToolError> {
    let mut out = Vec::new();
    for i in ids {
        let id = tr_model::sch::SchId(u32::try_from(*i).unwrap_or(u32::MAX));
        match sheet.get(id) {
            Some(o) if !o.deleted => out.push(id),
            _ => {
                return Err(ToolError::new(
                    "not_found",
                    format!("The sheet has no object with id {i}"),
                )
                .hint("ids come from get_sheet and from the placement tools"))
            }
        }
    }
    Ok(out)
}

/// The board objects `ids` name; an id that is not an object of the board is the error `not_found`.
fn board_ids(board: &tr_model::Board, ids: &[u64]) -> Result<Vec<tr_model::ObjectId>, ToolError> {
    let mut out = Vec::new();
    for i in ids {
        let id = tr_model::ObjectId(*i);
        if board.kind_of(id).is_none() {
            return Err(ToolError::new(
                "not_found",
                format!("The board has no object with id {i}"),
            )
            .hint("ids come from get_board and from the placement tools"));
        }
        out.push(id);
    }
    Ok(out)
}

fn move_objects(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let (doc, kind) = doc_for_edit(app, args)?;
    let ids = id_list(args);
    let (dx, dy) = (
        args["dx"].as_f64().unwrap_or_default(),
        args["dy"].as_f64().unwrap_or_default(),
    );
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let (delta, unit, undo) = if kind == DocKind::Schematic {
        let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
        let sids = sheet_ids(&ed.sheet, &ids)?;
        let delta = Point::mil(dx, dy);
        if delta == Point::ORIGIN {
            return Err(ToolError::new(
                "invalid",
                "dx and dy are both 0 – nothing to move",
            ));
        }
        ed.move_by(&sids, delta, "Move");
        (
            delta,
            "mil",
            ed.undo_label().unwrap_or_default().to_string(),
        )
    } else {
        let ed = p
            .board_editor(&doc)
            .ok_or_else(|| failed("board not loaded"))?;
        let bids = board_ids(&ed.board, &ids)?;
        let locked = ed.locked_objects(&bids);
        if !locked.is_empty() {
            return Err(ToolError::new(
                "invalid",
                format!(
                    "Locked – the window would ask the user before moving: {}",
                    locked.join(", ")
                ),
            )
            .hint("ask the user to unlock it (Properties › Locked) or leave it where it is"));
        }
        let delta = board_xy(dx, dy);
        if delta == Point::ORIGIN {
            return Err(ToolError::new(
                "invalid",
                "dx and dy are both 0 – nothing to move",
            ));
        }
        ed.move_by(&bids, delta, "Move");
        (delta, "mm", ed.undo_label().unwrap_or_default().to_string())
    };
    let _ = delta;
    ok(
        format!(
            "{doc}: moved {} object(s) by ({dx}, {dy}) {unit} (undo: {undo})",
            ids.len()
        ),
        json!({"document": doc, "moved": ids, "by": [dx, dy], "units": unit, "undo": undo, "modified": [doc]}),
    )
}

fn delete_objects(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let (doc, kind) = doc_for_edit(app, args)?;
    let ids = id_list(args);
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let (deleted, kept, undo): (Vec<u64>, Vec<u64>, String);
    if kind == DocKind::Schematic {
        let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
        let sids = sheet_ids(&ed.sheet, &ids)?;
        // what the Delete key removes: top-level objects (a part goes with its pins and texts); a part's own
        // designator / pin cannot be deleted alone
        for id in &sids {
            let o = ed.sheet.get(*id).ok_or_else(|| failed("object vanished"))?;
            if o.owner.is_some() || o.kind.is_non_graphical() || o.kind == SchKind::Sheet {
                return Err(ToolError::new(
                    "invalid",
                    format!(
                        "Object {} ({}) belongs to another object or to the sheet itself and cannot be deleted alone",
                        id.0,
                        sch_kind(o.kind)
                    ),
                )
                .hint("delete the owning object (get_sheet lists the top-level objects)"));
            }
        }
        ed.delete(&sids, "Delete");
        p.selection.remove(&doc);
        let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
        deleted = ids.clone();
        kept = Vec::new();
        undo = ed.undo_label().unwrap_or_default().to_string();
    } else {
        let ed = p
            .board_editor(&doc)
            .ok_or_else(|| failed("board not loaded"))?;
        let bids = board_ids(&ed.board, &ids)?;
        let del = ed.deletable(&bids);
        if del.is_empty() {
            return Err(ToolError::new(
                "invalid",
                "None of these objects can be deleted in the board editor (free tracks, arcs, vias, free pads, \
                 fills, strings, copper regions and polygon pours can; components and their parts cannot)",
            ));
        }
        ed.delete(&bids, "Delete");
        undo = ed.undo_label().unwrap_or_default().to_string();
        deleted = del.iter().map(|i| i.0).collect();
        kept = ids
            .iter()
            .copied()
            .filter(|i| !deleted.contains(i))
            .collect();
        p.board_selection.remove(&doc);
    }
    ok(
        format!(
            "{doc}: deleted {} object(s){} (undo: {undo})",
            deleted.len(),
            if kept.is_empty() {
                String::new()
            } else {
                format!(", {} cannot be deleted and stayed", kept.len())
            }
        ),
        json!({"document": doc, "deleted": deleted, "not_deleted": kept, "undo": undo, "modified": [doc]}),
    )
}

fn set_text(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let text = args["text"].as_str().unwrap_or_default();
    let field = args.get("field").and_then(Value::as_str);
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let given = sheet_ids(&ed.sheet, &id_list(&json!({"ids": [args["id"].clone()]})))?;
    let Some(mut id) = given.first().copied() else {
        return Err(ToolError::new("invalid", "id is missing"));
    };
    let o = ed.sheet.get(id).ok_or_else(|| failed("object vanished"))?;
    if o.kind == SchKind::Component {
        // a part's texts are its children: the designator, or the parameter named by `field`
        let want = field.unwrap_or("designator");
        let child = ed.sheet.children(id).find(|c| {
            if want.eq_ignore_ascii_case("designator") {
                c.kind == SchKind::Designator
            } else {
                c.kind == SchKind::Parameter && c.name.eq_ignore_ascii_case(want)
            }
        });
        let Some(c) = child else {
            let names: Vec<String> = ed
                .sheet
                .children(id)
                .filter(|c| c.kind == SchKind::Parameter)
                .map(|c| c.name.clone())
                .collect();
            return Err(ToolError::new(
                "not_found",
                format!("The part {} has no text field {want:?}", id.0),
            )
            .hint(format!("fields: designator, {}", names.join(", "))));
        };
        id = c.id;
    } else if field.is_some() {
        return Err(ToolError::new(
            "invalid",
            "field is only for a part (kind Component); for other objects give just id and text",
        ));
    }
    let o = ed.sheet.get(id).ok_or_else(|| failed("object vanished"))?;
    let kind = o.kind;
    if !tr_ui::place::text_editable(kind) {
        return Err(ToolError::new(
            "invalid",
            format!("A {} has no text that is edited in place", sch_kind(kind)),
        )
        .hint("text can be set on: a part (designator, comment and other parameters), NetLabel, PowerPort, Port, Label, TextFrame"));
    }
    let multiline = kind == SchKind::TextFrame;
    let stored = if multiline {
        if text.contains('|') {
            return Err(ToolError::new("invalid", "text contains |"));
        }
        tr_ui::place::stored_text(text, true)
    } else {
        tr_ui::place::clip_text(&tr_ui::place::stored_text(text, false)).ok_or_else(|| {
            ToolError::new(
                "invalid",
                "text is empty, longer than 255 characters or contains |",
            )
        })?
    };
    let before = if kind == SchKind::Port {
        o.name.clone()
    } else {
        o.text.clone()
    };
    if before == stored {
        return Err(ToolError::new(
            "invalid",
            format!("The text already is {stored:?} – nothing changed"),
        ));
    }
    if let Some(reason) = tr_ui::place::text_locked_reason(&ed.sheet, id) {
        return Err(ToolError::new("invalid", reason));
    }
    let label =
        tr_ui::place::edit_text(ed, id, &stored).ok_or_else(|| failed("object vanished"))?;
    ok(
        format!(
            "{doc}: {} {} text {before:?} → {stored:?} (undo: {label})",
            sch_kind(kind),
            id.0
        ),
        json!({"document": doc, "id": id.0, "kind": sch_kind(kind), "before": before, "text": stored,
            "undo": label, "modified": [doc]}),
    )
}

fn select(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    not_busy(app)?;
    let (doc, kind) = doc_for_edit(app, args)?;
    let ids = id_list(args);
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let target = if kind == DocKind::Schematic {
        let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
        let mut sids = Vec::new();
        let mut bbox = tr_model::Rect::EMPTY;
        for id in sheet_ids(&ed.sheet, &ids)? {
            // a pin or a text of a part selects the part, like a click on it
            let top = match ed.sheet.get(id).and_then(|o| o.owner) {
                Some(owner)
                    if ed
                        .sheet
                        .get(owner)
                        .is_some_and(|x| x.kind != SchKind::Sheet) =>
                {
                    owner
                }
                _ => id,
            };
            if !sids.contains(&top) {
                bbox = bbox.union(tr_render::pick::object_box(&ed.sheet, top));
                sids.push(top);
            }
        }
        tr_ui::messages::Target::Sheet {
            doc: doc.clone(),
            objects: sids,
            bbox,
        }
    } else {
        let ed = p
            .board_editor(&doc)
            .ok_or_else(|| failed("board not loaded"))?;
        let bids = board_ids(&ed.board, &ids)?;
        let mut bbox = tr_model::Rect::EMPTY;
        for id in &bids {
            // a polygon pour has no pick box of its own: its outline is what the user sees selected
            bbox = bbox.union(match ed.board.polygon(tr_model::PolygonId(id.0)) {
                Some(g) if ed.board.kind_of(*id) == Some(tr_model::ObjKind::Polygon) => {
                    tr_ui::pour_edit::outline_box(&g.outline)
                }
                _ => tr_render::board_pick::object_box(&ed.board, *id),
            });
        }
        if bbox.is_empty() {
            // an object kind without a box (a dimension, …): the view stays on the board
            bbox = tr_ui::pour_edit::outline_box(ed.board.outline());
        }
        tr_ui::messages::Target::Board {
            doc: doc.clone(),
            at: bbox.center(),
            bbox,
            layer: None,
            objects: bids,
        }
    };
    if !app.show_target(target) {
        return Err(failed(format!("{doc} could not be shown")));
    }
    // the jump of a Messages row takes only objects with a pick box; a polygon pour is selected by its id, as a
    // click on its copper selects it (its Properties form then shows)
    if kind != DocKind::Schematic {
        if let Some(p) = app.project.as_mut() {
            let pours: Vec<tr_model::ObjectId> = match p.boards.get(&doc) {
                Some(Ok(lb)) => ids
                    .iter()
                    .map(|i| tr_model::ObjectId(*i))
                    .filter(|i| lb.board().kind_of(*i) == Some(tr_model::ObjKind::Polygon))
                    .collect(),
                _ => Vec::new(),
            };
            let sel = p.board_selection.entry(doc.clone()).or_default();
            for id in pours {
                if !sel.contains(&id) {
                    sel.push(id);
                }
            }
        }
    }
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let selected: Vec<u64> = if kind == DocKind::Schematic {
        p.selection
            .get(&doc)
            .map(|v| v.iter().map(|i| u64::from(i.0)).collect())
            .unwrap_or_default()
    } else {
        p.board_selection
            .get(&doc)
            .map(|v| v.iter().map(|i| i.0).collect())
            .unwrap_or_default()
    };
    ok(
        format!(
            "{doc}: {} object(s) selected and shown to the user",
            selected.len()
        ),
        json!({"document": doc, "selected": selected}),
    )
}

/// Filter panel › Apply Filter on a sheet or a board (the panel's own fields and its Apply), or Clear Filter.
fn filter(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::find_similar::Filtering;
    let clear = args["clear"].as_bool().unwrap_or(false);
    let expr = args.get("expression").and_then(Value::as_str);
    if clear == expr.is_some() {
        return Err(ToolError::new(
            "invalid",
            "Give an expression (Apply Filter), or clear true alone (Clear Filter)",
        ));
    }
    let (doc, kind) = doc_for_edit(app, args)?;
    let sheet = kind == DocKind::Schematic;
    if clear {
        let cleared = app.clear_result_filter(&doc);
        return ok(
            if cleared {
                format!("Clear Filter: {doc} shows every object again")
            } else {
                format!("{doc} has no masked or dimmed filter result – nothing to clear")
            },
            json!({"document": doc, "cleared": cleared, "modified": []}),
        );
    }
    let expr = expr.unwrap_or_default();
    // the panel's fields, as the user would set them before pressing Apply Filter
    let f = &mut app.filter_panel;
    f.expr = expr.to_string();
    f.board = !sheet;
    f.select = args["select"].as_bool().unwrap_or(true);
    f.zoom = args["zoom"].as_bool().unwrap_or(true);
    f.clear_existing = args["clear_existing"].as_bool().unwrap_or(true);
    f.filtering = match args["filtering"].as_str() {
        Some("mask") => Filtering::Mask,
        Some("dim") => Filtering::Dim,
        _ => Filtering::Normal,
    };
    let said = app.messages.len();
    app.last_matches.clear();
    // Apply works on the active document: the tab the call just brought to the front (the next frame would say so)
    app.active_doc = Some(doc.clone());
    let Some(matched) = app.filter_panel_apply() else {
        return Err(ToolError::new(
            "invalid",
            app.filter_panel
                .error
                .clone()
                .unwrap_or_else(|| "The filter could not be applied".into()),
        )
        .hint(
            "the reference query language: (ObjectKind = 'Pad') And (Net = 'GND'); list_filter_keywords lists the keywords",
        ));
    };
    let ids: Vec<u64> = app
        .last_matches
        .iter()
        .find(|(d, _)| *d == doc)
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let message = if app.messages.len() > said {
        app.messages.last().cloned().unwrap_or_default()
    } else {
        String::new()
    };
    let warning = app.filter_panel.note.clone();
    let filtering = app.filter_panel.filtering.label().to_lowercase();
    let p = app.project.as_ref().ok_or_else(no_project)?;
    // what was matched, by kind
    let mut kinds: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    for id in &ids {
        let k = if sheet {
            match p.sheets.get(&doc) {
                Some(Ok(ed)) => ed
                    .sheet
                    .get(tr_model::sch::SchId(u32::try_from(*id).unwrap_or(u32::MAX)))
                    .map(|o| format!("{:?}", o.kind)),
                _ => None,
            }
        } else {
            match p.boards.get(&doc) {
                Some(Ok(lb)) => lb
                    .board()
                    .kind_of(tr_model::ObjectId(*id))
                    .map(|k| format!("{k:?}")),
                _ => None,
            }
        };
        *kinds
            .entry(k.unwrap_or_else(|| "Other".into()))
            .or_default() += 1;
    }
    let selected = if sheet {
        p.selection.get(&doc).map_or(0, Vec::len)
    } else {
        p.board_selection.get(&doc).map_or(0, Vec::len)
    };
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(200) as usize;
    let page: Vec<u64> = ids.iter().skip(offset).take(limit).copied().collect();
    let mut text = format!("{doc}: {message}");
    if let Some(w) = &warning {
        text.push_str(&format!(" – {w}"));
    }
    ok(
        text,
        json!({"document": doc, "expression": expr, "matched": matched, "ids": page, "offset": offset,
            "kinds": kinds, "selected": selected, "filtering": filtering, "message": message,
            "warning": warning, "modified": []}),
    )
}

/// The keyword lists of the Query Helper window.
fn list_filter_keywords(args: &Value) -> ToolResult {
    use tr_ui::find_similar::{helper_keywords, HelperCategory, SYNTAX_WORDS};
    let cat = match args["category"].as_str() {
        Some("pcb_functions") => HelperCategory::PcbFunctions,
        Some("system_functions") => HelperCategory::SystemFunctions,
        _ => HelperCategory::Attributes,
    };
    let mask = args["mask"].as_str().unwrap_or_default();
    let words = helper_keywords(cat, mask);
    ok(
        format!(
            "{}: {} keyword(s){}",
            cat.label(),
            words.len(),
            if mask.trim().is_empty() {
                String::new()
            } else {
                format!(" matching {mask:?}")
            }
        ),
        json!({"category": cat.label(), "keywords": words, "total": words.len(), "syntax": SYNTAX_WORDS}),
    )
}

// ------------------------------------------------------------------------------------------------ board edits

/// The board document of a board placement tool: shown in the window and loaded.
fn board_for_edit(app: &mut TracetiumApp, args: &Value) -> Result<String, ToolError> {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = board_doc(p, args)?;
    app.open_document(&doc);
    let p = app.project.as_mut().ok_or_else(no_project)?;
    if let Err(e) = p.load_board(&doc) {
        return Err(failed(e.clone()));
    }
    Ok(doc)
}

thread_local! {
    /// The open project is a KiCad project (set at the start of every tool call): its files hold lengths in
    /// whole nanometres, not in the 1e-4 mil steps of a PcbDoc.
    static NANOMETRE_FILES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A length on the length grid of the open project's files: 1e-4 mil (2.54 nm) for a PcbDoc – the placement
/// tools of the window put every point there and the writer refuses anything else –, 1 nm for a KiCad board or
/// project file (0.3 mm stays 0.3 mm in the file instead of 0.299999).
fn file_grid(c: tr_model::Coord) -> tr_model::Coord {
    if NANOMETRE_FILES.with(std::cell::Cell::get) {
        let nm = tr_model::units::UNITS_PER_MM / 1_000_000;
        let (q, r) = (c / nm, c % nm);
        (q + if r.abs() * 2 >= nm { r.signum() } else { 0 }) * nm
    } else {
        tr_model::units::from_refeda(tr_model::units::to_refeda(c))
    }
}

/// A board point or offset given in mm, on the file's own length grid ([`file_grid`]).
fn board_point(v: &Value) -> Point {
    board_xy(
        v["x"].as_f64().unwrap_or_default(),
        v["y"].as_f64().unwrap_or_default(),
    )
}

fn board_xy(x: f64, y: f64) -> Point {
    let fr = |v: f64| file_grid(tr_model::units::mm(v));
    Point::new(fr(x), fr(y))
}

/// A length argument in mm on the file's own length grid; None when the argument is absent.
fn length_mm(args: &Value, key: &str) -> Option<tr_model::Coord> {
    args.get(key)
        .and_then(Value::as_f64)
        .map(|v| file_grid(tr_model::units::mm(v)))
}

/// The net of a board tool: the argument `net` by name (error `not_found` when the board has no such net), else
/// the net of the copper at `at` on `layer` – what a click there would pick up.
fn board_net(
    board: &tr_model::Board,
    args: &Value,
    at: Point,
    layer: Option<tr_model::Layer>,
) -> Result<Option<tr_model::NetId>, ToolError> {
    match args.get("net").and_then(Value::as_str) {
        Some(name) => board
            .net_by_name(name.trim())
            .map(|n| Some(n.id))
            .ok_or_else(|| {
                ToolError::new("not_found", format!("The board has no net {name:?}"))
                    .hint("list_nets with source board lists them")
            }),
        None => Ok(tr_render::board_pick::net_at(board, at, 0, layer)),
    }
}

/// A copper layer by its name in the layer stack (any case).
fn copper_layer(board: &tr_model::Board, name: &str) -> Result<tr_model::Layer, ToolError> {
    let st = board.stackup();
    let want = name.trim();
    st.copper_layers()
        .find(|l| st.layer_name(*l).eq_ignore_ascii_case(want))
        .ok_or_else(|| {
            let names: Vec<String> = st.copper_layers().map(|l| st.layer_name(l)).collect();
            ToolError::new(
                "not_found",
                format!("The board has no copper layer {name:?}"),
            )
            .hint(format!("copper layers: {}", names.join(", ")))
        })
}

fn place_via(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let at = board_point(&args["at"]);
    let net = board_net(&ed.board, args, at, None)?;
    let (d, h) = (length_mm(args, "diameter"), length_mm(args, "hole"));
    if let (Some(d), Some(h)) = (d, h) {
        if h >= d {
            return Err(ToolError::new(
                "invalid",
                "hole must be smaller than diameter",
            ));
        }
    }
    let fr = file_grid;
    let id = tr_ui::place::via(ed, at, net, d, h, fr);
    let v = ed
        .board
        .via(id)
        .ok_or_else(|| failed("the via was not placed"))?;
    let object = json!({"id": id.0, "at": pt_mm(v.position), "diameter": mm(v.diameter), "hole": mm(v.hole),
        "net": ed.board.net_name(v.net)});
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: via placed, id {}{} (undo: {undo})",
            id.0,
            ed.board
                .net_name(v.net)
                .map(|n| format!(" on net {n}"))
                .unwrap_or_default()
        ),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

fn place_track(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let layer = copper_layer(&ed.board, args["layer"].as_str().unwrap_or_default())?;
    let mut pts: Vec<Point> = Vec::new();
    for (i, v) in args["points"].as_array().into_iter().flatten().enumerate() {
        let pt = board_point(v);
        if pts.last() == Some(&pt) {
            return Err(ToolError::new(
                "invalid",
                format!("points[{i}] repeats the corner before it – a track segment needs two different ends"),
            ));
        }
        pts.push(pt);
    }
    let Some(first) = pts.first().copied() else {
        return Err(ToolError::new("invalid", "points is empty"));
    };
    let net = board_net(&ed.board, args, first, Some(layer))?;
    let ids = tr_ui::place::track(ed, layer, &pts, net, length_mm(args, "width"));
    if ids.is_empty() {
        return Err(failed("no track was placed"));
    }
    let width = ed.board.track(ids[0]).map(|t| mm(t.width));
    let undo = ed.undo_label().unwrap_or_default().to_string();
    let raw: Vec<u64> = ids.iter().map(|i| i.0).collect();
    ok(
        format!(
            "{doc}: {} track segment(s) placed on {}{} (undo: {undo})",
            raw.len(),
            ed.board.stackup().layer_name(layer),
            ed.board
                .net_name(net)
                .map(|n| format!(", net {n}"))
                .unwrap_or_default()
        ),
        json!({"document": doc, "ids": raw, "layer": ed.board.stackup().layer_name(layer), "width": width,
            "net": ed.board.net_name(net), "undo": undo, "modified": [doc]}),
    )
}

/// A layer the board's drawing tools place on – the list Properties › Layer of the paused tool offers (copper,
/// overlays, paste, solder mask, keep-out, mechanical) – by its name in the layer stack, any case.
fn placement_layer(board: &tr_model::Board, name: &str) -> Result<tr_model::Layer, ToolError> {
    let st = board.stackup();
    let layers = tr_ui::placement_layers(board, false);
    let want = name.trim();
    layers
        .iter()
        .copied()
        .find(|l| st.layer_name(*l).eq_ignore_ascii_case(want))
        .ok_or_else(|| {
            let names: Vec<String> = layers.iter().map(|l| st.layer_name(*l)).collect();
            ToolError::new("not_found", format!("The board has no layer {name:?}"))
                .hint(format!("layers: {}", names.join(", ")))
        })
}

fn arc_json(b: &tr_model::Board, a: &tr_model::Arc) -> Value {
    json!({"id": a.id.0, "layer": b.stackup().layer_name(a.layer), "net": b.net_name(a.net),
        "center": pt_mm(a.center), "radius": mm(a.radius), "start_angle": round(a.start_angle, 3),
        "end_angle": round(a.end_angle, 3), "width": mm(a.width), "component": a.component.map(|c| c.0)})
}

fn fill_json(b: &tr_model::Board, f: &tr_model::Fill) -> Value {
    json!({"id": f.id.0, "layer": b.stackup().layer_name(f.layer), "net": b.net_name(f.net),
        "from": pt_mm(f.corner1), "to": pt_mm(f.corner2), "rotation": round(f.rotation, 3),
        "component": f.component.map(|c| c.0)})
}

fn text_json(b: &tr_model::Board, t: &tr_model::Text) -> Value {
    json!({"id": t.id.0, "layer": b.stackup().layer_name(t.layer), "text": t.text, "at": pt_mm(t.position),
        "height": mm(t.height), "stroke_width": mm(t.stroke_width), "rotation": round(t.rotation, 3),
        "mirrored": t.mirrored, "hidden": t.hidden, "component": t.component.map(|c| c.0)})
}

/// Place › Arc (Center): the three clicks – centre, radius + start angle, end angle – as numbers.
fn place_arc(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    // the width the paused tool's Properties holds for the session, else its 10 mil
    let default_width = app
        .board_defaults
        .arc_width
        .unwrap_or(tr_model::units::mil(10.0));
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let layer = placement_layer(&ed.board, args["layer"].as_str().unwrap_or_default())?;
    let center = board_point(&args["center"]);
    let radius = length_mm(args, "radius").unwrap_or(0);
    let angle = |k: &str| args.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let (a0, a1) = (angle("start_angle"), angle("end_angle"));
    let width = length_mm(args, "width").unwrap_or_else(|| file_grid(default_width));
    let id = tr_ui::place::board_arc(ed, layer, center, radius, a0, a1, width).ok_or_else(|| {
        ToolError::new(
            "invalid",
            "the radius is not above 0 or start_angle equals end_angle – an arc needs both (a full circle: 0 to 360)",
        )
    })?;
    let a = ed
        .board
        .arc(id)
        .ok_or_else(|| failed("the arc was not placed"))?;
    let object = arc_json(&ed.board, a);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: arc placed on {}, id {} (undo: {undo})",
            ed.board.stackup().layer_name(layer),
            id.0
        ),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

/// Place › Fill: the two corner clicks.
fn place_fill(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let layer = placement_layer(&ed.board, args["layer"].as_str().unwrap_or_default())?;
    let (a, c) = (board_point(&args["from"]), board_point(&args["to"]));
    let id = tr_ui::place::board_fill(ed, layer, a, c).ok_or_else(|| {
        ToolError::new(
            "invalid",
            "from and to share an x or a y – a fill is a rectangle with an area",
        )
        .hint("give two opposite corners")
    })?;
    let f = ed
        .board
        .fill(id)
        .ok_or_else(|| failed("the fill was not placed"))?;
    let object = fill_json(&ed.board, f);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: fill placed on {}, id {} (undo: {undo})",
            ed.board.stackup().layer_name(layer),
            id.0
        ),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

/// Place › Solid Region: the corner clicks and the closing double-click.
fn place_region(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let layer = placement_layer(&ed.board, args["layer"].as_str().unwrap_or_default())?;
    let mut pts: Vec<Point> = Vec::new();
    for (i, v) in args["points"].as_array().into_iter().flatten().enumerate() {
        let pt = board_point(v);
        if pts.contains(&pt) {
            return Err(ToolError::new(
                "invalid",
                format!("points[{i}] repeats a corner – give each corner once, the outline closes by itself"),
            ));
        }
        pts.push(pt);
    }
    let Some(first) = pts.first().copied() else {
        return Err(ToolError::new("invalid", "points is empty"));
    };
    // like the tool's first click: on copper the region takes the net of the copper there (or the named one)
    let net = if matches!(layer, tr_model::Layer::Copper(_)) {
        board_net(&ed.board, args, first, Some(layer))?
    } else if args.get("net").is_some() {
        return Err(ToolError::new(
            "invalid",
            format!(
                "{} is not a copper layer – only copper has a net",
                ed.board.stackup().layer_name(layer)
            ),
        ));
    } else {
        None
    };
    let id = tr_ui::place::board_region(ed, layer, &pts, net).ok_or_else(|| {
        ToolError::new(
            "invalid",
            "the corners lie on one line – a solid region needs an outline with an area",
        )
    })?;
    let g = ed
        .board
        .region(id)
        .ok_or_else(|| failed("the region was not placed"))?;
    let object = region_json(&ed.board, g);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: solid region placed on {}{}, id {} (undo: {undo})",
            ed.board.stackup().layer_name(layer),
            ed.board
                .net_name(net)
                .map(|n| format!(", net {n}"))
                .unwrap_or_default(),
            id.0
        ),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

/// Place › String: one click, with the text, height and stroke width of Properties and the turn / mirror of the
/// placement keys. The session's own values for the user's next string stay as they are.
fn place_string(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let defaults = app.string_defaults.clone();
    let Some(text) = tr_ui::place::clip_text(args["text"].as_str().unwrap_or_default()) else {
        return Err(ToolError::new(
            "invalid",
            "text is empty, longer than 255 characters or contains |",
        ));
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let layer = placement_layer(&ed.board, args["layer"].as_str().unwrap_or_default())?;
    let height = length_mm(args, "height").unwrap_or_else(|| file_grid(defaults.height));
    let stroke_width =
        length_mm(args, "stroke_width").unwrap_or_else(|| file_grid(defaults.stroke_width));
    if stroke_width >= height {
        return Err(ToolError::new(
            "invalid",
            "stroke_width must be below height – the strokes would fill the letters",
        ));
    }
    let id = tr_ui::place::board_string(
        ed,
        &tr_ui::place::BoardString {
            layer,
            at: board_point(&args["at"]),
            height,
            stroke_width,
            text: &text,
            rotation: args
                .get("rotation")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .rem_euclid(360.0),
            mirrored: args
                .get("mirrored")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        },
    );
    let t = ed
        .board
        .texts()
        .get(id)
        .ok_or_else(|| failed("the string was not placed"))?;
    let object = text_json(&ed.board, t);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: string {text:?} placed on {}, id {} (undo: {undo})",
            ed.board.stackup().layer_name(layer),
            id.0
        ),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

fn place_pad(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let at = board_point(&args["at"]);
    let net = board_net(&ed.board, args, at, None)?;
    let name = match args.get("name").and_then(Value::as_str) {
        Some(n) => tr_ui::place::clip_text(n)
            .ok_or_else(|| ToolError::new("invalid", "name is empty or contains |"))?,
        None => tr_ui::place::next_free_pad_name(&ed.board),
    };
    let id = tr_ui::place::free_pad(
        ed,
        at,
        &name,
        length_mm(args, "size"),
        length_mm(args, "hole"),
        net,
    );
    let pad = ed
        .board
        .pad(id)
        .ok_or_else(|| failed("the pad was not placed"))?;
    let object = json!({"id": id.0, "name": pad.name, "at": pt_mm(pad.position), "net": ed.board.net_name(pad.net)});
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!("{doc}: pad {name} placed, id {} (undo: {undo})", id.0),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

/// A dimension of a board as get_board lists it: its index, kind, layer, the value text the editor shows and the
/// box of its lines.
fn dimension_json(b: &tr_model::Board, index: usize) -> Value {
    let Some(d) = b.dimensions().get(index) else {
        return Value::Null;
    };
    let mut m = Map::new();
    m.insert("index".into(), json!(index));
    m.insert(
        "kind".into(),
        json!(if d.kind == 1 {
            "linear".to_string()
        } else {
            format!("kind {}", d.kind)
        }),
    );
    m.insert("layer".into(), json!(b.stackup().layer_name(d.layer)));
    if let Some(t) = &d.text {
        m.insert("value".into(), json!(t.text));
        m.insert("text_at".into(), pt_mm(t.position));
    }
    let mut bbox = tr_model::Rect::EMPTY;
    for l in &d.lines {
        bbox.include(l.start);
        bbox.include(l.end);
    }
    if !d.lines.is_empty() {
        m.insert("box".into(), json!([pt_mm(bbox.min), pt_mm(bbox.max)]));
    }
    m.insert("lines".into(), json!(d.lines.len()));
    m.insert(
        "associative".into(),
        json!(b.dimension_is_associative(index)),
    );
    Value::Object(m)
}

/// Place › Dimension › Linear: the three clicks of the tool (two reference points, the dimension line).
fn place_dimension(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    // the layers the paused tool offers in Properties › Layer
    let layers = tr_ui::placement_layers(&ed.board, false);
    let st = ed.board.stackup();
    let want = args["layer"].as_str().unwrap_or_default().trim();
    let Some(layer) = layers
        .iter()
        .copied()
        .find(|l| st.layer_name(*l).eq_ignore_ascii_case(want))
    else {
        let names: Vec<String> = layers.iter().map(|l| st.layer_name(*l)).collect();
        return Err(ToolError::new(
            "not_found",
            format!("The board has no layer {want:?} for a dimension"),
        )
        .hint(format!("layers: {}", names.join(", "))));
    };
    let (from, to) = (board_point(&args["from"]), board_point(&args["to"]));
    let line_at = board_point(&args["line_at"]);
    let vertical = args.get("direction").and_then(Value::as_str) == Some("vertical");
    let angle = if vertical { 90.0 } else { 0.0 };
    if from == to {
        return Err(ToolError::new(
            "invalid",
            "from and to are the same point – a dimension needs two",
        ));
    }
    let layer_name = st.layer_name(layer);
    let Some(index) = tr_ui::place::linear_dimension(ed, layer, from, to, line_at, angle) else {
        // the sentences the window puts into Messages
        return Err(if matches!(layer, tr_model::Layer::Copper(_)) {
            ToolError::new(
                "invalid",
                "Place Dimension: no length along this direction or an inner copper layer – pick a mechanical layer",
            )
        } else {
            ToolError::new(
                "invalid",
                "Place Dimension: the points have no length along this direction",
            )
        }
        .hint(if vertical {
            "direction horizontal measures along x"
        } else {
            "direction vertical measures along y"
        }));
    };
    let object = dimension_json(&ed.board, index);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: linear dimension {} placed on {layer_name}, index {index} (undo: {undo})",
            object["value"].as_str().unwrap_or_default()
        ),
        json!({"document": doc, "index": index, "object": object, "undo": undo, "modified": [doc]}),
    )
}

fn move_component(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let des = args["designator"].as_str().unwrap_or_default().trim();
    let Some(c) = ed.board.component_by_designator(des) else {
        return Err(
            ToolError::new("not_found", format!("The board has no component {des:?}"))
                .hint("get_board with part components lists them"),
        );
    };
    let (cid, pos, locked) = (c.id, c.position, c.locked);
    let id: tr_model::ObjectId = cid.into();
    if locked {
        return Err(ToolError::new(
            "invalid",
            format!("Component {des} is locked – the window would ask the user before moving it"),
        )
        .hint("ask the user to unlock it (Properties › Locked) or leave it where it is"));
    }
    let to = args.get("to").map(board_point);
    let turn = args.get("rotate_by").and_then(Value::as_f64);
    let flip = args.get("flip").and_then(Value::as_bool) == Some(true);
    if to.is_none() && turn.is_none() && !flip {
        return Err(ToolError::new(
            "invalid",
            "give at least one of to, rotate_by, flip",
        ));
    }
    // the same commands as Properties › Location / Rotation / Layer of the selected component: one undo step each
    let mut steps: Vec<&str> = Vec::new();
    if let Some(to) = to {
        let d = to - pos;
        if d != Point::ORIGIN {
            ed.move_by(&[id], d, "Move");
            steps.push("Move");
        }
    }
    if let Some(deg) = turn {
        if deg % 360.0 != 0.0 && tr_ui::place::rotate_component(ed, id, deg) {
            steps.push("Rotate");
        }
    }
    if flip {
        // `to` names the place of the reference point, so it stays there; without it the part stays where it is
        let flipped = if to.is_some() {
            ed.flip_by(&[id], "Flip Component")
        } else {
            tr_ui::flip::flip_component(ed, cid, "Flip Component")
        };
        if flipped {
            steps.push("Flip Component");
        }
    }
    if steps.is_empty() {
        return Err(ToolError::new(
            "invalid",
            format!("Component {des} already is there – nothing changed"),
        ));
    }
    let c = ed
        .board
        .component(cid)
        .ok_or_else(|| failed("the component vanished"))?;
    let side = format!("{:?}", c.side).to_ascii_lowercase();
    ok(
        format!(
            "{doc}: component {des} now at ({}, {}) mm, rotation {}, {side} side ({} undo step(s): {})",
            mm(c.position.x),
            mm(c.position.y),
            round(c.rotation, 3),
            steps.len(),
            steps.join(", ")
        ),
        json!({"document": doc, "designator": des, "id": id.0, "at": pt_mm(c.position),
            "rotation": round(c.rotation, 3), "side": side, "undo": steps, "modified": [doc]}),
    )
}

/// Router: the point where the copper of a preview ends (the last segment's end).
fn head_end(rs: &tr_ui::route::RouteSession) -> Option<Point> {
    rs.preview.last().map(|(_, b, _, _)| *b)
}

/// Place › Interactive Routing driven by two points: the session's own per-frame step gets a click at `from`, the
/// pointer at `to`, and a click (or `*` for a via) there – exactly what the board canvas hands it.
fn route_track(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::route::{BoardSession, Frame, RouteCorner, RouteSession, RouteUiMode};
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let Some(Ok(lb)) = p.boards.get_mut(&doc) else {
        return Err(failed("board not loaded"));
    };
    let layer = copper_layer(lb.board(), args["layer"].as_str().unwrap_or_default())?;
    let (from, to) = (board_point(&args["from"]), board_point(&args["to"]));
    if from == to {
        return Err(ToolError::new("invalid", "from and to are the same point"));
    }
    let via_at_end = args.get("via_at_end").and_then(Value::as_bool) == Some(true);
    if via_at_end && lb.board().copper_count() < 2 {
        return Err(ToolError::new(
            "invalid",
            "via_at_end needs a board with at least two copper layers",
        ));
    }
    let mode = match args.get("mode").and_then(Value::as_str) {
        Some("push") => RouteUiMode::Push,
        Some("hug_and_push") => RouteUiMode::HugNPush,
        Some("ignore") => RouteUiMode::Ignore,
        _ => RouteUiMode::Walkaround,
    };
    let corner = match args.get("corners").and_then(Value::as_str) {
        Some("90") => RouteCorner::C90,
        Some("arc") => RouteCorner::Arc,
        _ => RouteCorner::C45,
    };
    let width = length_mm(args, "width");
    let before_tracks: std::collections::BTreeSet<u64> =
        lb.board().tracks().iter().map(|t| t.id.0).collect();
    let before_vias: std::collections::BTreeSet<u64> =
        lb.board().vias().iter().map(|v| v.id.0).collect();
    let rev0 = lb.ed.revision;
    let mut slot: Option<RouteSession> = None;
    // the start: a click at `from` (a pad under it gives its centre and net, like in the window)
    let mut f = Frame::at(from, layer, 0);
    f.click = true;
    BoardSession::Route(&mut slot).frame(&doc, lb, &f);
    let Some(rs) = slot.as_mut() else {
        return Err(failed("the routing session did not start"));
    };
    let Some((start, _, net)) = rs.start else {
        return Err(failed("the routing session took no start point"));
    };
    rs.mode = mode;
    rs.corner = corner;
    rs.width = width;
    // the head follows the pointer to `to`
    let mut f = Frame::at(to, layer, 0);
    let mut msgs: Vec<String> = Vec::new();
    for _ in 0..50 {
        let out = BoardSession::Route(&mut slot).frame(&doc, lb, &f);
        msgs.extend(out.messages);
        if !out.unsettled {
            break;
        }
    }
    let (reached, end, pieces) = slot
        .as_ref()
        .map(|rs| (rs.reached, head_end(rs), rs.preview.len()))
        .unwrap_or((false, None, 0));
    if !reached || pieces == 0 {
        let how_far = end
            .map(|e| format!(" – it gets as far as ({}, {}) mm", mm(e.x), mm(e.y)))
            .unwrap_or_default();
        return Err(ToolError::new(
            "failed",
            if pieces == 0 {
                format!(
                    "Interactive Routing cannot start at ({}, {}) mm on {}: the point is blocked by other copper",
                    mm(start.x),
                    mm(start.y),
                    lb.board().stackup().layer_name(layer)
                )
            } else {
                format!(
                    "Interactive Routing ({}) finds no way to the end point on {}{how_far}; nothing was placed",
                    mode.long_name(),
                    lb.board().stackup().layer_name(layer)
                )
            },
        )
        .hint("try mode push, another layer, a via (via_at_end) or a point in between; get_image shows the obstacles"));
    }
    // fix it: a click places the head, `*` places it with a via at its end (one undo step either way)
    if via_at_end {
        f.star = true;
    } else {
        f.click = true;
    }
    let out = BoardSession::Route(&mut slot).frame(&doc, lb, &f);
    msgs.extend(out.messages);
    let note = slot.as_ref().and_then(|rs| rs.note);
    if lb.ed.revision == rev0 {
        return Err(failed(match (note, msgs.last()) {
            (Some(n), _) => n.to_string(),
            (None, Some(m)) => m.clone(),
            (None, None) => "Interactive Routing placed nothing".to_string(),
        }));
    }
    let (routed, next) = slot
        .as_ref()
        .map(|rs| (rs.routed, rs.start))
        .unwrap_or((0, None));
    let board = lb.board();
    let tracks: Vec<u64> = board
        .tracks()
        .iter()
        .map(|t| t.id.0)
        .filter(|i| !before_tracks.contains(i))
        .collect();
    let vias: Vec<u64> = board
        .vias()
        .iter()
        .map(|v| v.id.0)
        .filter(|i| !before_vias.contains(i))
        .collect();
    let removed = before_tracks
        .iter()
        .filter(|i| board.track(tr_model::TrackId(**i)).is_none())
        .count();
    let net_name = board.net_name(net);
    let st = board.stackup();
    let next_json = next.map(
        |(at, l, _)| json!({"at": pt_mm(at), "layer": st.layer_name(tr_model::Layer::Copper(l))}),
    );
    let undo = lb.ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: routed {} mm on {}{}{} – {} new track segment(s){}{} (undo: {undo})",
            round(to_mm(routed), 4),
            st.layer_name(layer),
            net_name
                .as_ref()
                .map(|n| format!(", net {n}"))
                .unwrap_or_default(),
            if mode == RouteUiMode::Walkaround {
                String::new()
            } else {
                format!(", mode {}", mode.long_name())
            },
            tracks.len(),
            if vias.is_empty() { "" } else { ", 1 via" },
            if removed > 0 {
                format!(", {removed} existing segment(s) reshaped by the push")
            } else {
                String::new()
            },
        ),
        json!({"document": doc, "layer": st.layer_name(layer), "net": net_name, "from": pt_mm(start),
            "length": round(to_mm(routed), 5), "tracks": tracks, "vias": vias, "reshaped": removed,
            "continue_at": next_json, "messages": msgs, "undo": undo, "modified": [doc]}),
    )
}

/// One value of set_rule's `values` written into the working copy; Err = the sentence for the client.
fn set_rule_value(
    w: &mut tr_ui::rules_editor::RulesEditor,
    key: u32,
    name: &str,
    v: &Value,
) -> Result<(), String> {
    use tr_model::rule_fields::FieldKind as K;
    let fields = w.form_fields(key);
    let Some(f) = fields
        .iter()
        .find(|f| f.key.eq_ignore_ascii_case(name))
        .or_else(|| fields.iter().find(|f| f.label.eq_ignore_ascii_case(name)))
    else {
        let names: Vec<&str> = fields
            .iter()
            .filter(|f| f.kind != K::Text)
            .map(|f| f.key.as_str())
            .collect();
        return Err(if names.is_empty() {
            format!("the rule has no value named {name:?} (this rule type has no editable values in this version)")
        } else {
            format!(
                "the rule has no value named {name:?}; its values: {}",
                names.join(", ")
            )
        });
    };
    let k = f.key.clone();
    match f.kind {
        K::Length => {
            let Some(n) = v
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=1000.0).contains(n))
            else {
                return Err(format!(
                    "{k} is a length: give a number of mm between 0 and 1000"
                ));
            };
            let c = file_grid(tr_model::units::mm(n));
            if k == tr_ui::rules_editor::CLEARANCE_FIELD {
                w.commit_clearance(key, c);
            } else {
                w.commit_length(key, &k, c);
            }
        }
        K::Bool => {
            let Some(on) = v.as_bool() else {
                return Err(format!("{k} is true or false"));
            };
            w.commit_bool(key, &k, on);
        }
        K::Flag => {
            let Some(on) = v.as_bool() else {
                return Err(format!("{k} is true or false"));
            };
            w.commit_flag(key, &k, on);
        }
        K::Int => {
            let Some(n) = v.as_i64().filter(|n| (0..=1_000_000).contains(n)) else {
                return Err(format!("{k} is a whole number between 0 and 1000000"));
            };
            w.set_param(key, &k, &n.to_string());
        }
        K::Float => {
            let Some(n) = v.as_f64().filter(|n| n.is_finite()) else {
                return Err(format!("{k} is a number"));
            };
            w.commit_float(key, &k, n);
        }
        K::Choice(list) => {
            let Some(t) = v.as_str() else {
                return Err(format!("{k} is one of: {}", list.join(", ")));
            };
            let Some(pick) = list
                .iter()
                .copied()
                .find(|c| c.eq_ignore_ascii_case(t.trim()))
            else {
                return Err(format!("{k} is one of: {}", list.join(", ")));
            };
            w.set_param(key, &k, pick);
        }
        K::Text => {
            return Err(format!("{k} is shown but not editable in this version"));
        }
    }
    Ok(())
}

/// The edits of one rule a tool call asks for, made in the Rules editor's working copy exactly as its form makes
/// them: enabled, the scopes, the values of the Constraints form, the name and the place in the priority order
/// of its type. Returns how many things were asked for.
fn rule_edits(
    w: &mut tr_ui::rules_editor::RulesEditor,
    key: u32,
    args: &Value,
) -> Result<usize, ToolError> {
    let invalid =
        |m: String| ToolError::new("invalid", m).hint("get_rules lists each rule's fields");
    let (rule_name, binary, ty) = match w.rule(key) {
        Some(r) => (r.name().to_string(), r.binary(), r.ty.clone()),
        None => return Err(failed("the rule vanished")),
    };
    let mut asked = 0;
    if let Some(on) = args.get("enabled").and_then(Value::as_bool) {
        asked += 1;
        w.commit_bool(key, "ENABLED", on);
    }
    for (n, arg) in [(1u8, "scope1"), (2, "scope2")] {
        let Some(t) = args.get(arg).and_then(Value::as_str) else {
            continue;
        };
        asked += 1;
        if n == 2 && !binary {
            return Err(invalid(format!(
                "Rule {rule_name:?} has one scope only (scope2 is for rules between two objects)"
            )));
        }
        let param = if n == 2 {
            "SCOPE2EXPRESSION"
        } else {
            "SCOPE1EXPRESSION"
        };
        w.set_param(key, param, t.trim());
    }
    if let Some(vals) = args.get("values").and_then(Value::as_object) {
        for (field, v) in vals {
            asked += 1;
            set_rule_value(w, key, field, v)
                .map_err(|m| invalid(format!("Rule {rule_name:?}: {m}")))?;
        }
    }
    if let Some(n) = args.get("priority").and_then(Value::as_u64) {
        asked += 1;
        // the Priorities window's order of the type, with this rule at the asked place (1 = highest)
        let mut order: Vec<u32> = w
            .of_type(&ty)
            .iter()
            .filter(|r| !r.deleted && r.key != key)
            .map(|r| r.key)
            .collect();
        let at = (n.max(1) as usize - 1).min(order.len());
        order.insert(at, key);
        w.set_order(&order);
    }
    if let Some(t) = args.get("new_name").and_then(Value::as_str) {
        asked += 1;
        let Some(t) = tr_ui::place::clip_text(t) else {
            return Err(invalid(
                "new_name is empty, longer than 255 characters or contains |".to_string(),
            ));
        };
        w.set_param(key, "NAME", &t);
    }
    Ok(asked)
}

/// One rule of a Rules editor working copy as the rule tools answer it.
fn rule_json(w: &tr_ui::rules_editor::RulesEditor, key: u32) -> Value {
    let r = w.rule(key);
    json!({"name": r.map(|r| r.name().to_string()), "type": r.map(|r| r.ty.display_name().to_string()),
        "enabled": r.map(|r| r.enabled()), "priority": r.map(|r| r.priority()),
        "scope1_text": r.map(|r| r.scope(1)), "scope2_text": r.filter(|r| r.binary()).map(|r| r.scope(2)),
        "fields": rule_fields_json(w, key)})
}

/// Apply + close of the Rules editor window holding the working copy `w`: ONE undo step "Edit Design Rules".
/// Returns the undo label; an Apply the window refuses is the tool's error with the window's own sentence.
fn rules_apply(
    app: &mut TracetiumApp,
    doc: &str,
    w: tr_ui::rules_editor::RulesEditor,
) -> Result<String, ToolError> {
    app.rules_editor = Some(w);
    if !app.rules_apply(true, true) {
        // the window keeps the editor open and says why in its status line (e.g. a KiCad project file has no
        // place for the edit) – the tool hands that sentence on and leaves no window behind
        let why = app
            .rules_editor
            .take()
            .map(|w| w.status)
            .filter(|s| !s.is_empty());
        return Err(match why {
            Some(s) => ToolError::new("invalid", s).hint("get_rules lists each rule's fields"),
            None => failed("the Rules editor applied nothing"),
        });
    }
    app.rules_editor = None;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let Some(Ok(lb)) = p.boards.get(doc) else {
        return Err(failed("board not loaded"));
    };
    Ok(lb.ed.undo_label().unwrap_or_default().to_string())
}

/// The board's rules as a fresh Rules editor reads them (after an Apply).
fn rules_after(
    app: &mut TracetiumApp,
    doc: &str,
) -> Result<tr_ui::rules_editor::RulesEditor, ToolError> {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let Some(Ok(lb)) = p.boards.get(doc) else {
        return Err(failed("board not loaded"));
    };
    Ok(tr_ui::rules_editor::RulesEditor::open(
        doc,
        lb.board(),
        false,
    ))
}

/// The key of the rule called `name` (exact, else any case).
fn rule_key(w: &tr_ui::rules_editor::RulesEditor, name: &str) -> Result<u32, ToolError> {
    w.key_of(name)
        .or_else(|| {
            w.rules
                .iter()
                .find(|r| !r.deleted && r.name().eq_ignore_ascii_case(name))
                .map(|r| r.key)
        })
        .ok_or_else(|| {
            ToolError::new(
                "not_found",
                format!("The board has no design rule named {name:?}"),
            )
            .hint("get_rules lists the rules with the values each one has")
        })
}

/// Design › Rules…: change one rule in the editor's working copy and apply it (one undo step).
fn set_rule(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    // the window's own open (Design › Rules…): on a KiCad project the working copy then knows that its rules are
    // a view of the project file, and Apply refuses an edit that file has no place for
    app.open_rules_editor(&doc);
    let Some(mut w) = app.rules_editor.take() else {
        return Err(failed("board not loaded"));
    };
    let name = args["name"].as_str().unwrap_or_default().trim();
    let key = rule_key(&w, name)?;
    let invalid =
        |m: String| ToolError::new("invalid", m).hint("get_rules lists each rule's fields");
    let (rule_name, fixed) = match w.rule(key) {
        Some(r) => (r.name().to_string(), r.fixed.is_some()),
        None => return Err(failed("the rule vanished")),
    };
    if fixed {
        return Err(invalid(format!(
            "Rule {rule_name:?} has no record in the board file – the Rules editor lists it but cannot change it"
        )));
    }
    if rule_edits(&mut w, key, args)? == 0 {
        return Err(invalid(
            "give at least one of enabled, scope1, scope2, values, priority, new_name".to_string(),
        ));
    }
    // what the editor draws red is never applied by a tool (the window would ask the user first)
    let errors = w.errors(key);
    if !errors.is_empty() {
        return Err(invalid(format!(
            "Not applied – the rule would be invalid: {}",
            errors.join("; ")
        )));
    }
    if !w.pending() {
        return Err(invalid(format!(
            "Rule {rule_name:?} already has these values – nothing changed"
        )));
    }
    let now_named = w
        .rule(key)
        .map(|r| r.name().to_string())
        .unwrap_or_default();
    let undo = rules_apply(app, &doc, w)?;
    let after = rules_after(app, &doc)?;
    let rule = after.key_of(&now_named).map(|k| rule_json(&after, k));
    ok(
        format!("{doc}: design rule {now_named} changed (undo: {undo}); run run_drc to check the board against it"),
        json!({"document": doc, "rule": rule, "undo": undo, "modified": [doc]}),
    )
}

/// Design › Rules… › New Rule on a rule type, the new rule's form filled in, Apply: one undo step.
fn add_rule(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    app.open_rules_editor(&doc);
    let Some(mut w) = app.rules_editor.take() else {
        return Err(failed("board not loaded"));
    };
    let asked_type = args["type"].as_str().unwrap_or_default();
    let can: Vec<&str> = tr_model::rule_types::RULE_TYPES
        .iter()
        .filter(|i| w.new_rule_blocked(&i.ty).is_none())
        .map(|i| i.name)
        .collect();
    let types_hint = format!(
        "rule types a new rule can be made of on this board: {}",
        can.join(", ")
    );
    let Ok(ty) = rule_type_arg(asked_type) else {
        return Err(ToolError::new(
            "invalid",
            format!("{asked_type:?} is not a rule type of the Rules editor"),
        )
        .hint(types_hint));
    };
    let key = w.new_rule(&ty).map_err(|why| {
        ToolError::new(
            "invalid",
            format!("New Rule is not possible for {}: {why}", ty.display_name()),
        )
        .hint(types_hint)
    })?;
    if let Some(t) = args.get("name").and_then(Value::as_str) {
        let Some(t) = tr_ui::place::clip_text(t) else {
            return Err(ToolError::new(
                "invalid",
                "name is empty, longer than 255 characters or contains |",
            ));
        };
        w.set_param(key, "NAME", &t);
    }
    rule_edits(&mut w, key, args)?;
    let errors = w.errors(key);
    if !errors.is_empty() {
        return Err(ToolError::new(
            "invalid",
            format!(
                "Not created – the rule would be invalid: {}",
                errors.join("; ")
            ),
        )
        .hint("get_rules lists each rule's fields"));
    }
    let name = w
        .rule(key)
        .map(|r| r.name().to_string())
        .unwrap_or_default();
    let undo = rules_apply(app, &doc, w)?;
    let after = rules_after(app, &doc)?;
    let rule = after.key_of(&name).map(|k| rule_json(&after, k));
    let same_type = after.of_type(&ty).iter().filter(|r| !r.deleted).count();
    ok(
        format!(
            "{doc}: design rule {name} ({}) created, {same_type} rule(s) of that type (undo: {undo}); run run_drc to check the board against it",
            ty.display_name()
        ),
        json!({"document": doc, "rule": rule, "rules_of_type": same_type, "undo": undo, "modified": [doc]}),
    )
}

/// Design › Rules… › Delete Rule, Apply: one undo step.
fn delete_rule(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    app.open_rules_editor(&doc);
    let Some(mut w) = app.rules_editor.take() else {
        return Err(failed("board not loaded"));
    };
    let name = args["name"].as_str().unwrap_or_default().trim();
    let key = rule_key(&w, name)?;
    let (rule_name, ty) = match w.rule(key) {
        Some(r) => (r.name().to_string(), r.ty.clone()),
        None => return Err(failed("the rule vanished")),
    };
    if w.delete(&[key]) != 1 {
        return Err(ToolError::new(
            "invalid",
            format!(
                "Rule {rule_name:?} has no record in the board file – the Rules editor lists it but cannot delete it"
            ),
        ));
    }
    let undo = rules_apply(app, &doc, w)?;
    let after = rules_after(app, &doc)?;
    let left: Vec<Value> = after
        .of_type(&ty)
        .iter()
        .filter(|r| !r.deleted)
        .map(|r| json!({"name": r.name(), "priority": r.priority()}))
        .collect();
    let mut text = format!(
        "{doc}: design rule {rule_name} ({}) deleted (undo: {undo})",
        ty.display_name()
    );
    if left.is_empty() {
        text.push_str(
            " – the board has no rule of that type any more: what it limited is no longer checked",
        );
    }
    ok(
        text,
        json!({"document": doc, "deleted": rule_name, "type": ty.display_name(), "rules_of_type": left,
            "undo": undo, "modified": [doc]}),
    )
}

fn snap_grid_json(grids: &[tr_model::grid::BoardGrid]) -> Value {
    match grids.first() {
        Some(g) => {
            json!({"x": mm(g.step_x), "y": mm(g.step_y), "unit": if g.metric { "mm" } else { "mil" },
            "text": g.step_text(), "local_grids": grids.len().saturating_sub(1)})
        }
        None => Value::Null,
    }
}

/// The closed outline through the corners `points` (mm), built by the window's own outline editor in its Any Angle
/// corner mode: one click per corner, then the close step – so an outline the window refuses (fewer than three
/// corners with an area, an outline that crosses itself) is refused here with the same sentence.
fn outline_arg(args: &Value, what: &str) -> Result<tr_model::Contour, ToolError> {
    let mut op = tr_ui::outline_edit::OutlinePlace::default();
    op.mode = tr_ui::outline_edit::CornerMode::Any;
    for v in args["points"].as_array().into_iter().flatten() {
        op.click(board_point(v));
    }
    op.close().map_err(|e| {
        ToolError::new("invalid", format!("{what}: {}", e.text()))
            .hint("give the corners in order around the outline, each once; the last corner is joined to the first")
    })
}

fn outline_json(c: &tr_model::Contour) -> Value {
    let bb = tr_ui::pour_edit::outline_box(c);
    json!({"vertices": c.vertices.iter().map(|v| pt_mm(v.p)).collect::<Vec<_>>(),
        "bbox": {"min": pt_mm(bb.min), "max": pt_mm(bb.max)}})
}

/// Design › Board Shape › Redefine Board Shape: the outline through `points` replaces the board shape.
fn set_board_shape(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    if let Some(why) = app.board_shape_refused(&doc) {
        return Err(ToolError::new("not_available", why));
    }
    let c = outline_arg(args, "Redefine Board Shape")?;
    let auto = !app.board_defaults.no_auto_repour;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let Some(Ok(lb)) = p.boards.get_mut(&doc) else {
        return Err(failed("board not loaded"));
    };
    let before = lb.ed.revision;
    let outside_text = tr_ui::place::board_shape(lb, c, auto);
    if lb.ed.revision == before {
        return Err(failed("the board shape was not changed"));
    }
    let b = lb.board();
    let outside: Vec<u64> = tr_ui::pour_edit::objects_outside(b, b.outline())
        .iter()
        .map(|o| o.0)
        .collect();
    let shape = outline_json(b.outline());
    let modified_pours: Vec<u64> = lb.modified_pours.iter().map(|i| i.0).collect();
    let undo = lb.ed.undo_label().unwrap_or_default().to_string();
    if let Some(t) = &outside_text {
        app.messages.push(t.clone());
    }
    ok(
        format!(
            "{doc}: board shape replaced, {} corner(s){} (undo: {undo})",
            shape["vertices"].as_array().map_or(0, Vec::len),
            if outside.is_empty() {
                String::new()
            } else {
                format!(
                    "; {} object(s) are now outside the shape – not moved, not deleted",
                    outside.len()
                )
            }
        ),
        json!({"document": doc, "outline": shape, "outside": outside, "modified_pours": modified_pours,
            "undo": undo, "modified": [doc]}),
    )
}

fn polygon_json(b: &tr_model::Board, g: &tr_model::Polygon) -> Value {
    json!({"id": g.id.0, "name": g.name, "layer": b.stackup().layer_name(g.layer), "net": b.net_name(g.net),
        "outline": g.outline.vertices.iter().map(|v| pt_mm(v.p)).collect::<Vec<_>>(),
        "poured": g.fill.is_some(), "shelved": g.shelved,
        "copper_regions": g.fill.as_ref().map_or(0, Vec::len),
        "copper_area_mm2": round(tr_ui::pour_edit::fill_area_mm2(g), 3),
        "auto_naming": g.auto_name, "locked": g.flags.locked, "ignore_online_drc": g.ignore_violations,
        "settings": pour_settings_json(&g.settings)})
}

const FILL_MODES: [(&str, tr_ui::pour_edit::FillKind); 3] = [
    ("solid", tr_ui::pour_edit::FillKind::Solid),
    ("hatched", tr_ui::pour_edit::FillKind::Hatched),
    ("outline_only", tr_ui::pour_edit::FillKind::OutlineOnly),
];
const HATCH_MODES: [(&str, tr_model::HatchMode); 4] = [
    ("90", tr_model::HatchMode::Deg90),
    ("45", tr_model::HatchMode::Deg45),
    ("horizontal", tr_model::HatchMode::Horizontal),
    ("vertical", tr_model::HatchMode::Vertical),
];
const POUR_OVERS: [(&str, tr_model::PourOver); 3] = [
    (
        "all_same_net_objects",
        tr_model::PourOver::AllSameNetObjects,
    ),
    (
        "same_net_polygons_only",
        tr_model::PourOver::SameNetPolygonsOnly,
    ),
    ("none", tr_model::PourOver::Nothing),
];

/// The fields of the Properties form of a pour (section FILL), in the words set_polygon_pour takes.
fn pour_settings_json(s: &tr_model::PourSettings) -> Value {
    let word = |list: &[(&'static str, tr_ui::pour_edit::FillKind)]| {
        list.iter()
            .find(|(_, k)| *k == tr_ui::pour_edit::FillKind::of(&s.fill))
            .map(|(w, _)| *w)
    };
    let mut m = serde_json::Map::new();
    m.insert("fill_mode".into(), json!(word(&FILL_MODES)));
    match s.fill {
        tr_model::PourFill::Solid => {}
        tr_model::PourFill::Hatched {
            track_width, grid, ..
        } => {
            m.insert("track_width".into(), json!(mm(track_width)));
            m.insert("grid_size".into(), json!(mm(grid)));
            m.insert(
                "hatch_mode".into(),
                json!(HATCH_MODES
                    .iter()
                    .find(|(_, k)| Some(*k) == s.fill.hatch_mode())
                    .map(|(w, _)| *w)),
            );
        }
        tr_model::PourFill::None => {
            m.insert("track_width".into(), json!(mm(s.outline_width)));
        }
    }
    m.insert(
        "pour_over".into(),
        json!(POUR_OVERS
            .iter()
            .find(|(_, k)| *k == s.pour_over())
            .map(|(w, _)| *w)),
    );
    m.insert("remove_dead_copper".into(), json!(s.remove_dead_copper));
    m.insert(
        "remove_islands_less_than".into(),
        json!(round(
            s.min_island_area / (tr_model::units::UNITS_PER_MM as f64).powi(2),
            6
        )),
    );
    m.insert("remove_necks_less_than".into(), json!(mm(s.min_neck)));
    m.insert("necks_obey_rules".into(), json!(s.neck_from_rule));
    m.insert("arc_approximation".into(), json!(mm(s.arc_tolerance)));
    m.insert("priority".into(), json!(s.priority));
    Value::Object(m)
}

/// Properties of the selected polygon pours: every given field is the form's own change (`pour_edit::PourProp`) –
/// one undo step each, in the form's order; everything is checked before the first write.
fn set_polygon_pour(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::pour_edit::{FillKind, PourProp};
    let doc = board_for_edit(app, args)?;
    let auto = !app.board_defaults.no_auto_repour;
    let lb = loaded(app, &doc)?;
    let board = lb.board();
    let ids = polygon_ids(board, &doc, &id_list(args))?;
    if ids.is_empty() {
        return Err(ToolError::new(
            "invalid",
            "Name at least one polygon pour in ids",
        ));
    }
    let invalid = |m: String| ToolError::new("invalid", m);
    let polys: Vec<&tr_model::Polygon> = ids.iter().filter_map(|i| board.polygon(*i)).collect();
    let flag = |k: &str| args.get(k).and_then(Value::as_bool);
    let word = |k: &str| args.get(k).and_then(Value::as_str);
    let positive = |k: &str| -> Result<Option<tr_model::Coord>, ToolError> {
        match length_mm(args, k) {
            Some(v) if v <= 0 => Err(invalid(format!(
                "{k} must be above 0 (and not smaller than the file can hold)"
            ))),
            v => Ok(v),
        }
    };
    // the form's fields top to bottom (Auto Naming before Name: a name can be typed only while it is off)
    let mut props: Vec<(&'static str, PourProp)> = Vec::new();
    if let Some(n) = word("net") {
        let net = if n.is_empty() {
            None
        } else {
            Some(
                board
                    .nets()
                    .iter()
                    .find(|x| x.name == n)
                    .or_else(|| board.nets().iter().find(|x| x.name.eq_ignore_ascii_case(n)))
                    .map(|x| x.id)
                    .ok_or_else(|| {
                        ToolError::new("not_found", format!("{doc} has no net {n:?}"))
                            .hint("get_board with part nets lists them; \"\" = No Net")
                    })?,
            )
        };
        props.push(("net", PourProp::Net(net)));
    }
    if let Some(l) = word("layer") {
        props.push(("layer", PourProp::Layer(copper_layer(board, l)?)));
    }
    if let Some(v) = flag("auto_naming") {
        props.push(("auto_naming", PourProp::AutoNaming(v)));
    }
    if let Some(t) = word("name") {
        let t = t.trim().to_string();
        if polys.len() != 1 {
            return Err(invalid(
                "name: the Name field belongs to ONE polygon pour – give one id".into(),
            ));
        }
        if flag("auto_naming").unwrap_or(polys[0].auto_name) {
            return Err(invalid(format!(
                "name: Auto Naming of pour {} is on – its name follows the net and the layer",
                polys[0].name
            ))
            .hint("pass auto_naming false in the same call"));
        }
        if !tr_ui::pour_edit::name_ok(&t) {
            return Err(invalid(
                "name: a pour name is not empty and holds no `|`".into(),
            ));
        }
        props.push(("name", PourProp::Name(t)));
    }
    let fill_arg =
        word("fill_mode").and_then(|w| FILL_MODES.iter().find(|(n, _)| *n == w).map(|(_, k)| *k));
    if let Some(k) = fill_arg {
        props.push(("fill_mode", PourProp::FillMode(k)));
    }
    // the fill mode every pour has after this call's fill_mode
    let kinds: Vec<FillKind> = polys
        .iter()
        .map(|p| fill_arg.unwrap_or_else(|| FillKind::of(&p.settings.fill)))
        .collect();
    let all = |k: FillKind| kinds.iter().all(|x| *x == k);
    if let Some(v) = positive("track_width")? {
        if !(all(FillKind::Hatched) || all(FillKind::OutlineOnly)) {
            return Err(invalid(
                "track_width: the form has Track Width only while every selected pour is hatched, or every one outline only – a solid pour has no tracks".into(),
            )
            .hint("pass fill_mode hatched or outline_only in the same call"));
        }
        props.push(("track_width", PourProp::TrackWidth(v)));
    }
    let hatch_arg =
        word("hatch_mode").and_then(|w| HATCH_MODES.iter().find(|(n, _)| *n == w).map(|(_, k)| *k));
    let grid_arg = positive("grid_size")?;
    if (grid_arg.is_some() || hatch_arg.is_some()) && !all(FillKind::Hatched) {
        return Err(invalid(format!(
            "{}: Grid Size and Hatch Mode belong to hatched pours only",
            if grid_arg.is_some() {
                "grid_size"
            } else {
                "hatch_mode"
            }
        ))
        .hint("pass fill_mode hatched in the same call"));
    }
    if let Some(v) = grid_arg {
        props.push(("grid_size", PourProp::GridSize(v)));
    }
    if let Some(v) = hatch_arg {
        props.push(("hatch_mode", PourProp::HatchMode(v)));
    }
    if let Some(v) =
        word("pour_over").and_then(|w| POUR_OVERS.iter().find(|(n, _)| *n == w).map(|(_, k)| *k))
    {
        props.push(("pour_over", PourProp::PourOver(v)));
    }
    if let Some(v) = flag("remove_dead_copper") {
        props.push(("remove_dead_copper", PourProp::RemoveDeadCopper(v)));
    }
    if let Some(v) = args.get("remove_islands_less_than").and_then(Value::as_f64) {
        if !(v.is_finite() && v >= 0.0) {
            return Err(invalid(
                "remove_islands_less_than is an area in mm², 0 or more".into(),
            ));
        }
        props.push((
            "remove_islands_less_than",
            PourProp::RemoveIslands(tr_ui::pour_edit::island_area(v)),
        ));
    }
    if let Some(v) = flag("necks_obey_rules") {
        props.push(("necks_obey_rules", PourProp::NecksObeyRules(v)));
    }
    if let Some(v) = length_mm(args, "remove_necks_less_than") {
        if v < 0 {
            return Err(invalid(
                "remove_necks_less_than is a width, 0 (off) or more".into(),
            ));
        }
        // the form shows the rule's width instead of the field while Obey Rules is on for every selected pour
        if polys
            .iter()
            .all(|p| flag("necks_obey_rules").unwrap_or(p.settings.neck_from_rule))
        {
            return Err(invalid(
                "remove_necks_less_than: Obey Rules is on – the width is the Min Width of the Width rule of the pour's net".into(),
            )
            .hint("pass necks_obey_rules false in the same call to type a width"));
        }
        props.push(("remove_necks_less_than", PourProp::RemoveNecks(v)));
    }
    if let Some(v) = positive("arc_approximation")? {
        props.push(("arc_approximation", PourProp::ArcApproximation(v)));
    }
    if let Some(v) = flag("locked") {
        props.push(("locked", PourProp::Locked(v)));
    }
    if let Some(v) = flag("ignore_online_drc") {
        props.push(("ignore_online_drc", PourProp::IgnoreOnlineDrc(v)));
    }
    if let Some(v) = flag("shelved") {
        props.push(("shelved", PourProp::Shelved(v)));
    }
    if props.is_empty() {
        return Err(invalid(
            "Give at least one field to set (net, layer, fill_mode, pour_over, …)".into(),
        ));
    }
    // the form works on the selection: the tool selects the pours first, as the user would
    if let Some(p) = app.project.as_mut() {
        select_on_board(
            p,
            &doc,
            ids.iter().copied().map(tr_model::ObjectId::from).collect(),
        );
    }
    let lb = loaded(app, &doc)?;
    let mut steps: Vec<Value> = Vec::new();
    let mut unchanged: Vec<&str> = Vec::new();
    for (field, prop) in &props {
        // a choice every pour already holds makes no step (the form's own behaviour)
        let b = lb.board();
        if ids
            .iter()
            .filter_map(|i| b.polygon(*i))
            .all(|g| prop.holds(g))
        {
            unchanged.push(field);
            continue;
        }
        tr_ui::pour_edit::set_prop(lb, auto, &ids, prop);
        steps.push(json!({"field": field, "undo": prop.label()}));
    }
    let b = lb.board();
    let polygons: Vec<Value> = ids
        .iter()
        .filter_map(|i| b.polygon(*i))
        .map(|g| polygon_json(b, g))
        .collect();
    let modified_pours: Vec<u64> = lb.modified_pours.iter().map(|i| i.0).collect();
    let undo = lb.ed.undo_label().map(str::to_string);
    let names: Vec<String> = ids
        .iter()
        .filter_map(|i| b.polygon(*i))
        .map(|g| g.name.clone())
        .collect();
    let mut text = if steps.is_empty() {
        format!(
            "{doc}: polygon pour {} already has these values – nothing changed",
            names.join(", ")
        )
    } else {
        format!(
            "{doc}: polygon pour {}: {} field(s) set, one undo step each ({}){}",
            names.join(", "),
            steps.len(),
            steps
                .iter()
                .filter_map(|s| s["undo"].as_str())
                .collect::<Vec<_>>()
                .join(", "),
            if unchanged.is_empty() {
                String::new()
            } else {
                format!("; unchanged: {}", unchanged.join(", "))
            }
        )
    };
    if !steps.is_empty() {
        if auto {
            text.push_str(&format!(
                " – poured again: {}",
                polygons
                    .iter()
                    .map(|g| format!(
                        "{} {} region(s) {} mm²",
                        g["name"].as_str().unwrap_or_default(),
                        g["copper_regions"],
                        g["copper_area_mm2"]
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        } else if !modified_pours.is_empty() {
            text.push_str(" – automatic repour is switched off: the copper is the old one until repour (which: modified)");
        }
    }
    let modified: Vec<&str> = if steps.is_empty() { vec![] } else { vec![&doc] };
    ok(
        text,
        json!({"document": doc, "polygons": polygons, "steps": steps, "unchanged": unchanged,
            "modified_pours": modified_pours, "undo": undo, "modified": modified}),
    )
}

/// get_board part connections: the connection lines the board canvas draws – what is left to route – with the
/// nets whose lines are hidden marked. The window's own state (`BoardConnections`), brought up to date.
fn board_connections(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    want_kind(p, &doc, DocKind::Pcb)?;
    if let Err(e) = p.load_board(&doc) {
        return Err(failed(e.clone()));
    }
    let names: std::collections::BTreeMap<tr_model::NetId, String> = loaded(app, &doc)?
        .board()
        .nets()
        .iter()
        .map(|n| (n.id, n.name.clone()))
        .collect();
    let bc = app
        .connections_now(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let items: Vec<Value> = bc
        .lines()
        .iter()
        .flat_map(|(net, lines)| {
            let (name, hidden) = (names.get(net).cloned(), !bc.visible(*net));
            lines.iter().map(move |l| {
                let mut v = json!({"net": name, "from": pt_mm(l.a), "to": pt_mm(l.b),
                    "length_mm": round(to_mm(l.len().round() as tr_model::Coord), 4)});
                if hidden {
                    v["hidden"] = json!(true);
                }
                v
            })
        })
        .collect();
    let hidden_nets: Vec<&String> = bc
        .hidden_nets()
        .iter()
        .filter_map(|n| names.get(n))
        .collect();
    let (to_route, hidden) = (bc.total(), bc.hidden_count());
    let count = tr_ui::connections::count_text(bc);
    let (total, shown) = paged(items, args);
    ok(
        format!(
            "{doc}: {count} ({} returned){}",
            shown.len(),
            if hidden_nets.is_empty() {
                String::new()
            } else {
                format!(
                    " – {} net(s) hide their connection lines",
                    hidden_nets.len()
                )
            }
        ),
        json!({"document": doc, "part": "connections", "total": total, "items": shown,
            "to_route": to_route, "hidden": hidden, "hidden_nets": hidden_nets}),
    )
}

/// A net of the board by its name (exact, else any case).
fn named_net(board: &tr_model::Board, doc: &str, name: &str) -> Result<tr_model::NetId, ToolError> {
    let n = name.trim();
    board
        .nets()
        .iter()
        .find(|x| x.name == n)
        .or_else(|| board.nets().iter().find(|x| x.name.eq_ignore_ascii_case(n)))
        .map(|x| x.id)
        .ok_or_else(|| {
            ToolError::new("not_found", format!("{doc} has no net {name:?}"))
                .hint("get_board with part nets lists them")
        })
}

/// The connection counts of the status bar after a change of the Hide Connections switches.
fn connection_counts(app: &mut TracetiumApp, doc: &str) -> (usize, usize, String) {
    app.connections_now(doc)
        .map_or((0, 0, String::new()), |bc| {
            (
                bc.total(),
                bc.hidden_count(),
                tr_ui::connections::count_text(bc),
            )
        })
}

/// Right-click › Net Actions › Edit Net…: the window's three fields set and OK pressed – one undo step.
fn set_net(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    if app.edit_net.is_some() {
        return Err(ToolError::new(
            "busy",
            "The application is waiting for the user: the Edit Net window",
        )
        .hint(
            "ask the user to finish or close it in the Tracetium window, then call the tool again",
        ));
    }
    let flag = |k: &str| args.get(k).and_then(Value::as_bool);
    let (hide, loops) = (flag("hide_connections"), flag("remove_loops"));
    // color: #RRGGBB, or "default" = no colour of its own
    let color: Option<Option<u32>> = match args.get("color").and_then(Value::as_str) {
        None => None,
        Some(t) if t.trim().eq_ignore_ascii_case("default") => Some(None),
        Some(t) => match tr_ui::connections::parse_hex(t.trim()) {
            Some([r, g, b]) => Some(Some(tr_ui::editnet::to_refeda(egui::Color32::from_rgb(
                r, g, b,
            )))),
            None => {
                return Err(ToolError::new(
                    "invalid",
                    format!("color {t:?} is not #RRGGBB and not \"default\""),
                )
                .hint("for example #FF8000"))
            }
        },
    };
    if hide.is_none() && loops.is_none() && color.is_none() {
        return Err(ToolError::new(
            "invalid",
            "Name at least one of hide_connections, remove_loops, color",
        ));
    }
    let net = named_net(
        loaded(app, &doc)?.board(),
        &doc,
        args["net"].as_str().unwrap_or_default(),
    )?;
    if !app.open_edit_net(&doc, net) {
        return Err(failed("the Edit Net window did not open for this net"));
    }
    if let Some(w) = app.edit_net.as_mut() {
        if let Some(v) = hide {
            w.hide_connections = v;
        }
        if let Some(v) = loops {
            w.remove_loops = v;
        }
        if let Some(c) = color {
            w.color = c;
        }
    }
    let changed = app.edit_net_ok();
    // the window never stays open after a tool call
    app.edit_net = None;
    let (to_route, hidden, count) = connection_counts(app, &doc);
    let lb = loaded(app, &doc)?;
    let n = lb
        .board()
        .net(net)
        .ok_or_else(|| failed("the net is gone"))?;
    let state = json!({"name": n.name, "hide_connections": n.hide_connections, "remove_loops": !n.keep_loops,
        "color": tr_ui::editnet::color_text(n.color)});
    let undo = if changed {
        lb.ed.undo_label().map(str::to_string)
    } else {
        None
    };
    let modified: Vec<&str> = if changed { vec![&doc] } else { vec![] };
    ok(
        if changed {
            format!(
                "{doc}: net {}: Hide Connections {}, Remove Loops {}, Connection Color {} (undo: Edit Net) – {count}",
                n.name,
                if n.hide_connections { "on" } else { "off" },
                if n.keep_loops { "off" } else { "on" },
                tr_ui::editnet::color_text(n.color)
            )
        } else {
            format!(
                "{doc}: net {} already has these values – nothing changed",
                n.name
            )
        },
        json!({"document": doc, "net": state, "changed": changed, "to_route": to_route, "hidden": hidden,
            "undo": undo, "modified": modified}),
    )
}

/// View › Connections › Show All / Hide All, and Net Actions / Component Actions › Show Nets / Hide Nets for the
/// nets or components named: the nets' Hide Connections switches as one undo step.
fn set_connections(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let show = args["show"].as_bool().unwrap_or(true);
    let list = |k: &str| -> Option<Vec<&str>> {
        args.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
    };
    let (nets, comps) = (list("nets"), list("components"));
    if nets.is_some() && comps.is_some() {
        return Err(ToolError::new(
            "invalid",
            "Give nets or components, not both – they are two commands of the window (two undo steps)",
        ));
    }
    let board = loaded(app, &doc)?.board();
    let mut ids: Vec<tr_model::NetId> = Vec::new();
    if let Some(names) = &nets {
        for n in names {
            ids.push(named_net(board, &doc, n)?);
        }
    }
    if let Some(des) = &comps {
        for d in des {
            let Some(c) = board.component_by_designator(d.trim()) else {
                return Err(
                    ToolError::new("not_found", format!("{doc} has no component {d:?}"))
                        .hint("get_board with part components lists them"),
                );
            };
            ids.extend(tr_ui::connections::component_nets(board, c.id));
        }
    }
    let changed = match (&nets, &comps) {
        (None, None) => app.connections_all(&doc, show),
        (_, c) => {
            if ids.is_empty() {
                return Err(ToolError::new(
                    "invalid",
                    if c.is_some() {
                        "The components named have no pad on a net"
                    } else {
                        "nets is empty – leave it out for every net"
                    },
                ));
            }
            app.connections_nets(&doc, &ids, show, c.is_some())
        }
    };
    let (to_route, hidden, count) = connection_counts(app, &doc);
    let lb = loaded(app, &doc)?;
    let hidden_nets: Vec<&str> = lb
        .board()
        .nets()
        .iter()
        .filter(|n| n.hide_connections)
        .map(|n| n.name.as_str())
        .collect();
    let undo = if changed > 0 {
        lb.ed.undo_label().map(str::to_string)
    } else {
        None
    };
    let word = if show { "shown" } else { "hidden" };
    let modified: Vec<&str> = if changed > 0 { vec![&doc] } else { vec![] };
    ok(
        if changed > 0 {
            format!(
                "{doc}: connection lines of {changed} net(s) {word} (undo: {}) – {count}",
                undo.as_deref().unwrap_or_default()
            )
        } else {
            format!("{doc}: these connection lines are already {word} – nothing changed ({count})")
        },
        json!({"document": doc, "show": show, "changed": changed, "to_route": to_route, "hidden": hidden,
            "hidden_nets": hidden_nets, "undo": undo, "modified": modified}),
    )
}

/// Edit › Move › Bring To Front / Send To Back / Bring To Front Of / Send To Back Of on polygon pours: the pour
/// order of a layer (which pour wins where two overlap) as one undo step.
fn set_pour_order(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let auto = !app.board_defaults.no_auto_repour;
    let board = loaded(app, &doc)?.board();
    let ids = polygon_ids(board, &doc, &id_list(args))?;
    if ids.is_empty() {
        return Err(ToolError::new(
            "invalid",
            "Name at least one polygon pour in ids",
        ));
    }
    let to = args["to"].as_str().unwrap_or_default();
    let target = args.get("target").and_then(Value::as_u64);
    let (new, label) = match to {
        "front" | "back" => {
            if target.is_some() {
                return Err(ToolError::new(
                    "invalid",
                    format!("target belongs to front_of / back_of – {to} takes ids only"),
                ));
            }
            let front = to == "front";
            (
                tr_ui::pour_edit::reorder(board, &ids, front),
                if front {
                    "Bring To Front"
                } else {
                    "Send To Back"
                },
            )
        }
        _ => {
            let front = to == "front_of";
            let label = if front {
                "Bring To Front Of"
            } else {
                "Send To Back Of"
            };
            let (&[id], Some(t)) = (ids.as_slice(), target) else {
                return Err(ToolError::new(
                    "invalid",
                    format!("{to} takes ONE polygon pour in ids and the other pour in target"),
                ));
            };
            let t = polygon_ids(board, &doc, &[t])?[0];
            (
                tr_ui::pour_edit::reorder_relative(board, id, t, front)
                    .map_err(|why| ToolError::new("invalid", format!("{label}: {why}")))?,
                label,
            )
        }
    };
    let changed = !new.is_empty();
    if changed {
        app.pour_order_command(&doc, new, label);
    }
    let lb = loaded(app, &doc)?;
    let b = lb.board();
    // the order of every layer the call touched, first poured first
    let mut layers: Vec<tr_model::Layer> = ids
        .iter()
        .filter_map(|i| b.polygon(*i).map(|g| g.layer))
        .collect();
    layers.sort();
    layers.dedup();
    let order: Vec<Value> = layers.iter().map(|l| layer_order_json(b, *l)).collect();
    let modified_pours: Vec<u64> = lb.modified_pours.iter().map(|i| i.0).collect();
    let undo = if changed {
        lb.ed.undo_label().map(str::to_string)
    } else {
        None
    };
    let mut text = if changed {
        format!("{doc}: {label} – the pour order of the layer changed (undo: {label})")
    } else {
        format!("{doc}: {label}: the order already is so – nothing changed")
    };
    if changed && !auto && !modified_pours.is_empty() {
        text.push_str(" – automatic repour is switched off: the copper is the old one until repour (which: modified)");
    } else if changed {
        text.push_str("; the pours whose place changed were poured again");
    }
    let modified: Vec<&str> = if changed { vec![&doc] } else { vec![] };
    ok(
        text,
        json!({"document": doc, "changed": changed, "order": order, "modified_pours": modified_pours,
            "undo": undo, "modified": modified}),
    )
}

/// Reports › Measure Distance between two given points: the three lengths of the result window, the Messages
/// line and the overlay on the board (until cleared) – nothing of the document changes.
fn measure_distance(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    // it brings the board to the front: not while the user is in the middle of something
    not_busy(app)?;
    let doc = board_for_edit(app, args)?;
    let clear = args.get("clear").and_then(Value::as_bool) == Some(true);
    let ends = match (args.get("from"), args.get("to")) {
        (Some(a), Some(b)) => Some((board_point(a), board_point(b))),
        (None, None) => None,
        _ => {
            return Err(ToolError::new(
                "invalid",
                "from and to belong together – give both points",
            ))
        }
    };
    if ends.is_none() && !clear {
        return Err(ToolError::new(
            "invalid",
            "Give from and to (a measurement), clear: true (remove the overlays), or both",
        ));
    }
    if let Some((a, b)) = ends {
        if a == b {
            return Err(ToolError::new("invalid", "from and to are the same point"));
        }
    }
    let cleared = if clear { app.measure_clear(&doc) } else { 0 };
    let mut data = json!({"document": doc, "cleared": cleared});
    let mut text = if clear {
        format!("{doc}: {cleared} measurement overlay(s) cleared")
    } else {
        String::new()
    };
    if let Some((a, b)) = ends {
        let (m, drawn) = app.measure_between(&doc, a, b);
        if !text.is_empty() {
            text.push_str("; ");
        }
        text.push_str(&format!("{doc}: {}", m.lines().join(", ")));
        text.push_str(if drawn {
            " – drawn on the board until cleared (clear: true, or Shift+C in the window)"
        } else {
            " – not drawn: the window has not shown a frame yet"
        });
        let both =
            |v: tr_model::Coord| json!({"mm": round(to_mm(v), 4), "mil": round(to_mil(v), 3)});
        data["from"] = pt_mm(a);
        data["to"] = pt_mm(b);
        data["distance"] = both(m.direct());
        data["x_distance"] = both(m.dx());
        data["y_distance"] = both(m.dy());
        data["lines"] = json!(m.lines());
        data["drawn"] = json!(drawn);
    }
    data["overlays"] = json!(app.measure_overlays(&doc).len());
    ok(text, data)
}

/// Place › Polygon Pour: a solid pour with the outline `points` on a copper layer, poured at once.
fn place_polygon_pour(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let layer = copper_layer(&ed.board, args["layer"].as_str().unwrap_or_default())?;
    let c = outline_arg(args, "Place Polygon Pour")?;
    // the window takes the net of the copper under the first corner; the tool also takes a net by name
    let first = c.vertices.first().map(|v| v.p).unwrap_or_default();
    let first = args["points"].get(0).map(board_point).unwrap_or(first);
    let net = board_net(&ed.board, args, first, Some(layer))?;
    let id = tr_ui::place::polygon_pour(ed, layer, &c, net);
    let g = ed
        .board
        .polygon(id)
        .ok_or_else(|| failed("the polygon pour was not placed"))?;
    let object = polygon_json(&ed.board, g);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: polygon pour {} placed on {}{}, id {}: {} copper region(s), {} mm² (undo: {undo})",
            g.name,
            ed.board.stackup().layer_name(layer),
            ed.board
                .net_name(g.net)
                .map(|n| format!(", net {n}"))
                .unwrap_or_else(|| ", no net".into()),
            id.0,
            object["copper_regions"],
            object["copper_area_mm2"]
        ),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

fn region_json(b: &tr_model::Board, g: &tr_model::Region) -> Value {
    let kind = match g.kind {
        tr_model::RegionKind::Copper => "copper",
        tr_model::RegionKind::PolygonCutout => "polygon_pour_cutout",
        tr_model::RegionKind::BoardCutout => "board_cutout",
        tr_model::RegionKind::Cavity => "cavity",
    };
    let bb = tr_ui::pour_edit::outline_box(&g.shape.outer);
    json!({"id": g.id.0, "kind": kind, "layer": b.stackup().layer_name(g.layer), "net": b.net_name(g.net),
        "outline": g.shape.outer.vertices.iter().map(|v| pt_mm(v.p)).collect::<Vec<_>>(),
        // Q-109: a region keeps true arcs – the edge leaving vertex `from` is an arc about `center`
        "arc_edges": g.shape.outer.vertices.iter().enumerate()
            .filter_map(|(i, v)| v.arc.map(|a| json!({"from": i, "center": pt_mm(a.center), "ccw": a.ccw})))
            .collect::<Vec<_>>(),
        "bbox": {"min": pt_mm(bb.min), "max": pt_mm(bb.max)},
        "area_mm2": round(g.shape.outer.signed_area().abs() / (tr_model::units::UNITS_PER_MM as f64).powi(2), 3),
        "holes": g.shape.holes.len(), "component": g.component.map(|c| c.0), "pad": g.pad.map(|c| c.0),
        "locked": g.flags.locked})
}

/// Place › Polygon Pour Cutout (kind polygon_pour) / Design › Board Shape › Define Board Cutout (kind board): a
/// closed outline through `points` becomes a cutout region.
fn place_cutout(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let (kind, what) = match args["kind"].as_str().unwrap_or_default() {
        "board" => (tr_model::RegionKind::BoardCutout, "Define Board Cutout"),
        _ => (tr_model::RegionKind::PolygonCutout, "Polygon Pour Cutout"),
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    // the window cuts on its current layer; a tool call names the layer (a board cutout has none: it goes through
    // the whole board)
    let layer =
        match (kind, args.get("layer").and_then(Value::as_str)) {
            (tr_model::RegionKind::BoardCutout, Some(_)) => {
                return Err(ToolError::new(
                    "invalid",
                    "A board cutout goes through every layer – leave `layer` out",
                ))
            }
            (tr_model::RegionKind::BoardCutout, None) => tr_model::Layer::MultiLayer,
            (_, Some(name)) => copper_layer(&ed.board, name)?,
            (_, None) => return Err(ToolError::new(
                "invalid",
                "A polygon pour cutout cuts the pours of its own copper layer – name it in `layer`",
            )),
        };
    let c = outline_arg(args, what)?;
    let id = tr_ui::place::cutout(ed, layer, &c, kind)
        .map_err(|why| ToolError::new("invalid", format!("{what}: {why}")))?;
    let g = ed
        .board
        .region(id)
        .ok_or_else(|| failed("the cutout was not placed"))?;
    let object = region_json(&ed.board, g);
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: {} placed{}, id {}, {} mm² (undo: {undo})",
            if kind == tr_model::RegionKind::BoardCutout {
                "board cutout"
            } else {
                "polygon pour cutout"
            },
            if kind == tr_model::RegionKind::BoardCutout {
                " through every layer".to_string()
            } else {
                format!(" on {}", ed.board.stackup().layer_name(layer))
            },
            id.0,
            object["area_mm2"]
        ),
        json!({"document": doc, "id": id.0, "object": object, "undo": undo, "modified": [doc]}),
    )
}

/// Tools › Polygon Pours › Repour All / Selected / Modified / Violating Polygons.
fn repour(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::pour_edit::PourCmd;
    let doc = board_for_edit(app, args)?;
    let ids = id_list(args);
    let which = args.get("which").and_then(Value::as_str);
    let cmd = match (which, ids.is_empty()) {
        (None | Some("selected"), false) => PourCmd::RepourSelected,
        (Some(w), false) => {
            return Err(ToolError::new(
                "invalid",
                format!("ids goes with which = selected (or without which), not with {w}"),
            ))
        }
        (Some("selected"), true) => {
            return Err(ToolError::new(
                "invalid",
                "which = selected needs ids (the polygon ids of get_board part polygons)",
            ))
        }
        (None | Some("all"), true) => PourCmd::RepourAll,
        (Some("modified"), true) => PourCmd::RepourModified,
        (Some(_), true) => PourCmd::RepourViolating,
    };
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let Some(Ok(lb)) = p.boards.get(&doc) else {
        return Err(failed("board not loaded"));
    };
    if cmd == PourCmd::RepourSelected {
        // the command works on the selection: the tool selects the pours first, as the user would
        let mut sel: Vec<tr_model::ObjectId> = Vec::new();
        for id in &ids {
            match lb.board().polygon(tr_model::PolygonId(*id)) {
                Some(g) => sel.push(tr_model::ObjectId::from(g.id)),
                None => {
                    return Err(ToolError::new(
                        "not_found",
                        format!("{doc} has no polygon pour with id {id}"),
                    )
                    .hint("get_board with part polygons lists them"))
                }
            }
        }
        p.board_dim_selection.remove(&doc);
        p.board_selection.insert(doc.clone(), sel);
    }
    if let Some(why) = app.pour_cmd_refused(&doc, cmd) {
        return Err(ToolError::new("invalid", format!("{}: {why}", cmd.label())));
    }
    let rev = |app: &mut TracetiumApp| {
        app.project
            .as_mut()
            .and_then(|p| p.board_editor(&doc))
            .map(|ed| ed.revision)
    };
    let before = rev(app);
    app.pour_cmd(&doc, cmd);
    let changed = rev(app) != before;
    let line = app.messages.last().cloned().unwrap_or_default();
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let polygons: Vec<Value> = ed
        .board
        .polygons()
        .iter()
        .filter(|g| ids.is_empty() || ids.contains(&g.id.0))
        .map(|g| {
            json!({"id": g.id.0, "name": g.name, "poured": g.fill.is_some(), "shelved": g.shelved,
                "copper_regions": g.fill.as_ref().map_or(0, Vec::len),
                "copper_area_mm2": round(tr_ui::pour_edit::fill_area_mm2(g), 3)})
        })
        .collect();
    let undo = if changed {
        json!(ed.undo_label().unwrap_or_default())
    } else {
        Value::Null
    };
    ok(
        line.clone(),
        json!({"document": doc, "command": cmd.label(), "message": line, "polygons": polygons, "undo": undo,
            "modified": if changed { json!([doc]) } else { json!([]) }}),
    )
}

// ------------------------------------------------------------------- polygon commands (Q-053 phases 4–6)

/// The pours (as get_board lists them) and the region ids of a board before a polygon command – so the answer can
/// say what the step made.
struct PourState {
    pours: Vec<(u64, Value)>,
    regions: Vec<u64>,
}

fn pour_state(b: &tr_model::Board) -> PourState {
    PourState {
        pours: b
            .polygons()
            .iter()
            .map(|g| (g.id.0, polygon_json(b, g)))
            .collect(),
        regions: b.regions().iter().map(|g| g.id.0).collect(),
    }
}

/// What a step made of the pours: `polygons` = the pours that are new or changed (outline, copper), `removed` = the
/// ids of pours that no longer exist, `regions` = the regions the step added.
fn pour_changes(b: &tr_model::Board, before: &PourState) -> (Vec<Value>, Vec<u64>, Vec<Value>) {
    let polygons: Vec<Value> = b
        .polygons()
        .iter()
        .map(|g| (g.id.0, polygon_json(b, g)))
        .filter(|now| !before.pours.contains(now))
        .map(|(_, j)| j)
        .collect();
    let removed: Vec<u64> = before
        .pours
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| b.polygon(tr_model::PolygonId(*id)).is_none())
        .collect();
    let regions: Vec<Value> = b
        .regions()
        .iter()
        .filter(|g| !before.regions.contains(&g.id.0))
        .map(|g| region_json(b, g))
        .collect();
    (polygons, removed, regions)
}

/// The polygon pours `ids` name, in the given order; an id that is no pour of the board is the error `not_found`.
fn polygon_ids(
    board: &tr_model::Board,
    doc: &str,
    ids: &[u64],
) -> Result<Vec<tr_model::PolygonId>, ToolError> {
    ids.iter()
        .map(|id| {
            board
                .polygon(tr_model::PolygonId(*id))
                .map(|g| g.id)
                .ok_or_else(|| {
                    ToolError::new(
                        "not_found",
                        format!("{doc} has no polygon pour with id {id}"),
                    )
                    .hint("get_board with part polygons lists them")
                })
        })
        .collect()
}

/// A command of the window that works on the board's selection: the tool selects the objects first, as the user
/// would.
fn select_on_board(p: &mut OpenProject, doc: &str, sel: Vec<tr_model::ObjectId>) {
    p.board_dim_selection.remove(doc);
    p.board_selection.insert(doc.to_string(), sel);
}

fn loaded<'a>(
    app: &'a mut TracetiumApp,
    doc: &str,
) -> Result<&'a mut tr_ui::project::LoadedBoard, ToolError> {
    match app
        .project
        .as_mut()
        .ok_or_else(no_project)?
        .boards
        .get_mut(doc)
    {
        Some(Ok(lb)) => Ok(lb),
        _ => Err(failed("board not loaded")),
    }
}

/// The answer of a polygon command the window ran as one undo step (`before` = the state before it, `rev` = the
/// editor's revision before it, `said` = the number of Messages lines before it): the Messages line the command
/// wrote, what it made of the pours, the undo label. A command that changed nothing is the error `invalid` with
/// the sentence the window gives.
fn pour_command_answer(
    app: &mut TracetiumApp,
    doc: &str,
    before: &PourState,
    rev: u64,
    said: usize,
    extra: Value,
) -> ToolResult {
    let line = if app.messages.len() > said {
        app.messages.last().cloned().unwrap_or_default()
    } else {
        String::new()
    };
    let lb = loaded(app, doc)?;
    if lb.ed.revision == rev {
        return Err(ToolError::new(
            "invalid",
            if line.is_empty() {
                "Nothing changed".to_string()
            } else {
                line
            },
        ));
    }
    let b = lb.board();
    let (polygons, removed, regions) = pour_changes(b, before);
    let modified_pours: Vec<u64> = lb.modified_pours.iter().map(|i| i.0).collect();
    let undo = lb.ed.undo_label().unwrap_or_default().to_string();
    let mut data = json!({"document": doc, "message": line, "polygons": polygons, "removed": removed,
        "regions": regions, "modified_pours": modified_pours, "undo": undo, "modified": [doc]});
    if let (Some(m), Some(x)) = (data.as_object_mut(), extra.as_object()) {
        for (k, v) in x {
            m.insert(k.clone(), v.clone());
        }
    }
    ok(format!("{doc}: {line} (undo: {undo})"), data)
}

/// Tools › Convert › Create Polygon / Region / Cutout / Board Cutout from Selected Primitives and Design › Board
/// Shape › Define Board Shape from Selected Objects: the centre lines of the tracks and arcs `ids` become the
/// outline of the object.
fn convert_selection(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::convert::{run, ConvertKind, Outcome};
    let doc = board_for_edit(app, args)?;
    let kind = match args["kind"].as_str().unwrap_or_default() {
        "polygon_pour" => ConvertKind::Polygon,
        "region" => ConvertKind::Region,
        "cutout" => ConvertKind::Cutout,
        "board_cutout" => ConvertKind::BoardCutout,
        _ => ConvertKind::BoardShape,
    };
    let label = kind.label();
    if kind == ConvertKind::BoardShape {
        if let Some(why) = app.board_shape_refused(&doc) {
            return Err(ToolError::new("not_available", why));
        }
    }
    let auto = !app.board_defaults.no_auto_repour;
    let outer = args["outer_edges"].as_bool().unwrap_or(false);
    let said = app.messages.len();
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let Some(Ok(lb)) = p.boards.get(&doc) else {
        return Err(failed("board not loaded"));
    };
    let sel = board_ids(lb.board(), &id_list(args))?;
    // the window makes the object on its current layer; a tool call names the layer (the two board objects have
    // none)
    let through = matches!(kind, ConvertKind::BoardCutout | ConvertKind::BoardShape);
    let layer = match (through, args.get("layer").and_then(Value::as_str)) {
        (true, Some(_)) => {
            return Err(ToolError::new(
                "invalid",
                format!("{label}: the object belongs to the whole board – leave `layer` out"),
            ))
        }
        (true, None) => tr_model::Layer::MultiLayer,
        (false, Some(name)) => copper_layer(lb.board(), name)?,
        (false, None) => {
            return Err(ToolError::new(
                "invalid",
                format!("{label}: the object is made on a copper layer – name it in `layer`"),
            ))
        }
    };
    select_on_board(p, &doc, sel.clone());
    let Some(Ok(lb)) = p.boards.get_mut(&doc) else {
        return Err(failed("board not loaded"));
    };
    let before = pour_state(lb.board());
    let rev = lb.ed.revision;
    match run(lb, kind, &sel, layer, auto, outer) {
        Outcome::Done(m) => app.messages.push(m),
        Outcome::Open { text, .. } => {
            return Err(ToolError::new("invalid", format!("{label}: {text}")).hint(
                "nothing was changed; close the outline (place_track between the open ends), or pass outer_edges \
                 true to build the object from the outer boundary of the selected copper (straight edges only)",
            ))
        }
        Outcome::Refused(why) => {
            return Err(ToolError::new("invalid", format!("{label}: {why}")))
        }
    }
    let extra = if kind == ConvertKind::BoardShape {
        let b = loaded(app, &doc)?.board();
        let outside: Vec<u64> = tr_ui::pour_edit::objects_outside(b, b.outline())
            .iter()
            .map(|o| o.0)
            .collect();
        json!({"kind": args["kind"], "outline": outline_json(b.outline()), "outside": outside})
    } else {
        json!({"kind": args["kind"]})
    };
    pour_command_answer(app, &doc, &before, rev, said, extra)
}

/// Place › Slice Polygon Pour: the line path `points`, `width` wide, cuts the pours of `layer` it crosses apart.
fn slice_polygon_pour(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::polyops;
    let doc = board_for_edit(app, args)?;
    let auto = !app.board_defaults.no_auto_repour;
    let width = length_mm(args, "width").unwrap_or_else(|| app.slice_width());
    let said = app.messages.len();
    let lb = loaded(app, &doc)?;
    let layer = copper_layer(lb.board(), args["layer"].as_str().unwrap_or_default())?;
    let mut path: Vec<Point> = Vec::new();
    for (i, v) in args["points"].as_array().into_iter().flatten().enumerate() {
        let pt = board_point(v);
        if path.last() == Some(&pt) {
            return Err(ToolError::new(
                "invalid",
                format!("points[{i}] repeats the point before it"),
            ));
        }
        path.push(pt);
    }
    if width <= 0 {
        return Err(ToolError::new(
            "invalid",
            "Slice Polygon Pour: the width is smaller than the file can hold",
        ));
    }
    let hits = polyops::slice_hits(lb.board(), layer, &path, width);
    if hits.is_empty() {
        // the window's own sentence
        return Err(ToolError::new(
            "invalid",
            format!(
                "Slice Polygon Pour: the line cuts no polygon pour of {} apart (it must start and end outside the pour) – nothing changed",
                lb.board().stackup().layer_name(layer)
            ),
        ));
    }
    let question = polyops::slice_question(&hits);
    let pours: Vec<Value> = hits
        .iter()
        .map(|h| json!({"id": h.id.0, "name": h.name, "pieces": h.pieces.len()}))
        .collect();
    if args["dry_run"].as_bool().unwrap_or(false) {
        return ok(
            format!("{doc}: {question} – dry run, nothing changed"),
            json!({"document": doc, "dry_run": true, "question": question, "pours": pours, "width": mm(width),
                "modified": []}),
        );
    }
    let before = pour_state(lb.board());
    let rev = lb.ed.revision;
    if let Some(m) = polyops::slice_apply(lb, layer, &path, width, auto) {
        app.messages.push(m);
    }
    pour_command_answer(
        app,
        &doc,
        &before,
        rev,
        said,
        json!({"dry_run": false, "question": question, "pours": pours, "width": mm(width)}),
    )
}

/// Polygon Actions › Combine Selected Polygons: the pours `ids` (selection order = the given order).
fn combine_polygons(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let said = app.messages.len();
    let lb = loaded(app, &doc)?;
    let ids = polygon_ids(lb.board(), &doc, &id_list(args))?;
    if ids.len() < 2 {
        return Err(ToolError::new(
            "invalid",
            "Combine Selected Polygons: name at least two different polygon pours in ids",
        ));
    }
    let before = pour_state(lb.board());
    let rev = lb.ed.revision;
    if let Some(p) = app.project.as_mut() {
        select_on_board(
            p,
            &doc,
            ids.into_iter().map(tr_model::ObjectId::from).collect(),
        );
    }
    app.combine_polygons(&doc);
    pour_command_answer(app, &doc, &before, rev, said, json!({}))
}

/// One click of Polygon Actions › Subtract Polygons From Selected: the pour `subtract` is taken out of `from`.
fn subtract_polygon(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let said = app.messages.len();
    let (from, sub) = (
        args["from"].as_u64().unwrap_or_default(),
        args["subtract"].as_u64().unwrap_or_default(),
    );
    if from == sub {
        return Err(ToolError::new(
            "invalid",
            "Subtract Polygons From Selected: `from` and `subtract` are the same polygon pour",
        ));
    }
    let lb = loaded(app, &doc)?;
    let ids = polygon_ids(lb.board(), &doc, &[from, sub])?;
    let before = pour_state(lb.board());
    let rev = lb.ed.revision;
    if let Some(p) = app.project.as_mut() {
        // the command starts from the selected pour
        select_on_board(p, &doc, vec![tr_model::ObjectId::from(ids[0])]);
    }
    app.subtract_polygon(&doc, ids[0], ids[1]);
    pour_command_answer(app, &doc, &before, rev, said, json!({}))
}

/// Polygon Actions › Explode Selected Polygons To Free Primitives: the poured copper of the pours `ids` becomes
/// free regions, the pours are removed.
fn explode_polygons(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let said = app.messages.len();
    let lb = loaded(app, &doc)?;
    let ids = polygon_ids(lb.board(), &doc, &id_list(args))?;
    let before = pour_state(lb.board());
    let rev = lb.ed.revision;
    if let Some(p) = app.project.as_mut() {
        select_on_board(
            p,
            &doc,
            ids.into_iter().map(tr_model::ObjectId::from).collect(),
        );
    }
    app.explode_polygons(&doc);
    pour_command_answer(app, &doc, &before, rev, said, json!({}))
}

/// Design › Board Shape › Move Board Shape, put down: the outline with its cutouts, turned and mirrored as the keys
/// of the floating shape do, with the lower-left corner of the outline's box on `to`.
fn move_board_shape(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::moveshape::Turn;
    let doc = board_for_edit(app, args)?;
    if let Some(why) = app.board_shape_refused(&doc) {
        return Err(ToolError::new("not_available", why));
    }
    let mut turn = Turn::default();
    // Space once per quarter turn, then X or Y
    for _ in 0..(args["rotate"].as_i64().unwrap_or(0).rem_euclid(360) / 90) {
        turn = turn.ccw();
    }
    turn = match args["mirror"].as_str() {
        Some("x") => turn.mirror_x(),
        Some("y") => turn.mirror_y(),
        _ => turn,
    };
    let at = board_point(&args["to"]);
    let said = app.messages.len();
    let lb = loaded(app, &doc)?;
    let before = pour_state(lb.board());
    let rev = lb.ed.revision;
    let cutouts = lb.board().board_cutouts().count();
    app.move_board_shape_here(&doc, turn, at);
    let b = loaded(app, &doc)?.board();
    let outside: Vec<u64> = tr_ui::pour_edit::objects_outside(b, b.outline())
        .iter()
        .map(|o| o.0)
        .collect();
    let extra = json!({"outline": outline_json(b.outline()), "board_cutouts": cutouts, "outside": outside,
        "turn": turn.label()});
    pour_command_answer(app, &doc, &before, rev, said, extra)
}

/// A short name of a change list as it is: two lists with the same rows in the same order have the same one. A
/// later call that enables or disables rows by number names the list it means with it.
fn eco_fingerprint(list: &tr_conn::sync::ChangeList) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for c in &list.changes {
        let row = format!("{}|{}|{}\n", c.id, c.kind.group().title(), c.kind.object());
        for b in row.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// The rows of the Engineering Change Order window as data (the window's columns).
fn eco_rows(w: &tr_ui::eco::EcoDialog) -> Vec<Value> {
    let state = |r: &Option<Result<(), String>>| match r {
        None => Value::Null,
        Some(Ok(())) => json!("passed"),
        Some(Err(_)) => json!("failed"),
    };
    w.list
        .changes
        .iter()
        .map(|c| {
            json!({"id": c.id, "group": c.kind.group().title(), "action": c.kind.action(),
                "object": c.kind.object(), "enabled": c.enabled, "will_run": w.list.active(c.id),
                "needs": w.list.blocked_by(c.id), "check": state(&c.check), "done": state(&c.done),
                "message": w.message(c)})
        })
        .collect()
}

/// Design › Update PCB Document: the comparison of the schematics with a board, the Engineering Change Order
/// window's Validate Changes and (unless `dry_run`) Execute Changes – through the window's own state and methods;
/// the window does not stay open.
fn update_pcb(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let dry = args
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ids = |key: &str| -> Vec<u32> {
        args.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_u64)
                    .filter_map(|n| u32::try_from(n).ok())
                    .collect()
            })
            .unwrap_or_default()
    };
    let (enable, disable) = (ids("enable"), ids("disable"));
    let choice = !enable.is_empty() || !disable.is_empty();
    let named = args.get("list").and_then(Value::as_str);
    if choice && named.is_none() {
        return Err(ToolError::new(
            "invalid",
            "enable / disable name rows of one change list: give its `list` value too",
        )
        .hint("call update_pcb with dry_run true first; its answer has the rows and `list`"));
    }
    let first_message = app.messages.len();
    // the window's Close after an Execute opens the board tab (which emits the once-per-session editor beta warning
    // when the board was not opened yet) – exclude that row from the ECO warnings collected below (S3-3)
    let beta_row = format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING);
    let found = app.open_eco(&doc);
    let said = |app: &TracetiumApp| -> String {
        app.messages[first_message.min(app.messages.len())..]
            .last()
            .map(|m| m.trim_start_matches("[Error] ").to_string())
            .unwrap_or_default()
    };
    let Some(n) = found else {
        let why = said(app);
        return Err(failed(if why.is_empty() {
            format!("Update PCB Document {doc}: the comparison could not be made")
        } else {
            why
        }));
    };
    if n == 0 {
        let line = said(app);
        return ok(
            line.clone(),
            json!({"document": doc, "dry_run": dry, "differences": 0, "message": line, "list": Value::Null,
                "total": 0, "changes": [], "groups": [], "executed": false, "done": 0, "placed": [],
                "undo": Value::Null, "modified": []}),
        );
    }
    // from here the window's state exists: every way out closes it again
    let refuse = |app: &mut TracetiumApp, e: ToolError| -> ToolResult {
        app.eco_close();
        Err(e)
    };
    let (list_name, known): (String, Vec<u32>) = match app.eco.as_ref() {
        Some(w) => (
            eco_fingerprint(&w.list),
            w.list.changes.iter().map(|c| c.id).collect(),
        ),
        None => return Err(failed("the change list is gone")),
    };
    if let Some(l) = named {
        if l != list_name {
            return refuse(
                app,
                ToolError::new(
                    "invalid",
                    format!(
                        "The schematic or the board changed: the change list is {list_name} now, not {l} – nothing was done"
                    ),
                )
                .hint("call update_pcb with dry_run true again and choose the rows from its answer"),
            );
        }
    }
    if let Some(bad) = enable.iter().chain(&disable).find(|i| !known.contains(i)) {
        return refuse(
            app,
            ToolError::new(
                "not_found",
                format!("The change list has no row {bad} (rows 1 … {n})"),
            ),
        );
    }
    if let Some(w) = app.eco.as_mut() {
        w.set_enabled(&enable, true);
        w.set_enabled(&disable, false);
    }
    app.eco_validate();
    let failing: Vec<String> = app
        .eco
        .as_ref()
        .map(|w| {
            w.list
                .changes
                .iter()
                .filter(|c| matches!(c.check, Some(Err(_))))
                .map(|c| {
                    format!(
                        "#{} {} {}: {}",
                        c.id,
                        c.kind.group().title(),
                        c.kind.object(),
                        w.message(c)
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if !dry && !failing.is_empty() {
        let shown: Vec<&str> = failing.iter().take(10).map(String::as_str).collect();
        let more = failing.len().saturating_sub(shown.len());
        return refuse(
            app,
            ToolError::new(
                "invalid",
                format!(
                    "Validate Changes: {} of {n} changes failed – nothing was executed. {}{}",
                    failing.len(),
                    shown.join("; "),
                    if more > 0 {
                        format!("; and {more} more")
                    } else {
                        String::new()
                    }
                ),
            )
            .hint(
                "fix the schematic or the libraries, or call again with `list` and those rows in `disable` \
                 (dry_run true lists every row with its message)",
            ),
        );
    }
    let mut done = 0;
    let mut on_board_before: Option<std::collections::HashSet<u64>> = None;
    if !dry {
        on_board_before = app
            .project
            .as_mut()
            .and_then(|p| p.board_editor(&doc))
            .map(|ed| ed.board.components().iter().map(|c| c.id.0).collect());
        done = app.eco_execute();
    }
    let Some(w) = app.eco.as_ref() else {
        return Err(failed("the change list is gone"));
    };
    let rows = eco_rows(w);
    let groups: Vec<Value> = w
        .list
        .groups()
        .iter()
        .map(|(g, rows)| json!({"group": g.title(), "changes": rows.len()}))
        .collect();
    let (run, waiting, off) = w.counts();
    let info = w.info.clone().unwrap_or_default();
    let notes = w.notes.clone();
    let mass = w.list.mass_removal.map(|(design, removals)| {
        json!({"design_components": design, "proposed_removals": removals,
            "note": "the removals are disabled: the schematic holds far fewer parts than the board – enable them only when that is meant"})
    });
    let warnings: Vec<String> = app.messages[first_message.min(app.messages.len())..]
        .iter()
        .filter(|m| (m.starts_with("[Warning]") || m.starts_with("[Error]")) && **m != beta_row)
        .cloned()
        .collect();
    let line = if dry {
        format!(
            "Update PCB Document {doc} (dry run, nothing changed): {n} changes – {run} would be executed, \
             {waiting} wait for a disabled change, {off} disabled; {info}"
        )
    } else {
        said(app)
            .lines()
            .next()
            .map(str::to_string)
            .filter(|_| done > 0)
            .unwrap_or_else(|| format!("Update PCB Document {doc}: {info}"))
    };
    // the window's Close: after an Execute the board comes to the front, zoomed to everything on it
    app.eco_close();
    let p = app.project.as_mut().ok_or_else(no_project)?;
    // the placed parts are the window's selection after an Execute – but a transfer that adds nothing leaves the
    // selection as it was, so only components that were not on the board before count
    let placed_ids: Vec<tr_model::ObjectId> = match (&on_board_before, done > 0) {
        (Some(before), true) => p
            .board_selection
            .get(&doc)
            .map(|sel| {
                sel.iter()
                    .copied()
                    .filter(|id| !before.contains(&id.0))
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let placed: Vec<Value> = placed_ids
        .iter()
        .filter_map(|id| ed.board.component(tr_model::ComponentId(id.0)))
        .map(|c| {
            json!({"id": c.id.0, "designator": c.designator, "footprint": c.footprint, "at": pt_mm(c.position)})
        })
        .collect();
    let undo = if done > 0 {
        json!(ed.undo_label().unwrap_or_default())
    } else {
        Value::Null
    };
    let (total, shown) = paged(rows, args);
    ok(
        line.clone(),
        json!({"document": doc, "dry_run": dry, "differences": n, "message": line, "list": list_name,
            "total": total, "changes": shown, "groups": groups,
            "would_run": run, "waiting": waiting, "disabled": off, "failed_checks": failing.len(),
            "mass_removal": mass, "executed": !dry, "done": done, "placed": placed, "notes": notes,
            "warnings": warnings, "undo": undo,
            "modified": if done > 0 { json!([doc]) } else { json!([]) }}),
    )
}

/// The G menu / Set Global Snap Grid… of a board: the step of the Global Board Snap Grid (one undo step).
fn set_grid(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let metric = args.get("unit").and_then(Value::as_str) != Some("mil");
    let unit = if metric {
        tr_model::units::UNITS_PER_MM
    } else {
        tr_model::units::UNITS_PER_MIL
    };
    let fr = file_grid;
    let mut steps: [Option<tr_model::Coord>; 2] = [None, None];
    for (i, k) in ["step", "step_x", "step_y"].into_iter().enumerate() {
        let Some(v) = args.get(k).and_then(Value::as_f64) else {
            continue;
        };
        let c = fr((v * unit as f64).round() as tr_model::Coord);
        // the Snap Grid window's own limits
        if c <= 0 || c > 1000 * tr_model::units::UNITS_PER_MIL {
            return Err(ToolError::new(
                "invalid",
                format!("{k}: a snap step is above 0 and at most 1000 mil (25.4 mm)"),
            ));
        }
        match i {
            0 => steps = [Some(c), Some(c)],
            1 => steps[0] = Some(c),
            _ => steps[1] = Some(c),
        }
    }
    if steps == [None, None] {
        return Err(ToolError::new(
            "invalid",
            "give step (both axes) or step_x / step_y",
        ));
    }
    let depth = |app: &mut TracetiumApp| {
        app.project
            .as_mut()
            .and_then(|p| p.board_editor(&doc))
            .map(|ed| ed.revision)
    };
    let before = depth(app);
    app.grid_menu_cmd(
        &doc,
        tr_ui::grids::GridMenuCmd::Step(steps[0], steps[1], metric),
        None,
    );
    let changed = depth(app) != before;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let grid = snap_grid_json(&ed.board.grids_or_default());
    if !changed {
        return Err(ToolError::new(
            "invalid",
            format!(
                "The snap grid of {doc} already is {} – nothing changed",
                grid["text"].as_str().unwrap_or_default()
            ),
        ));
    }
    let undo = ed.undo_label().unwrap_or_default().to_string();
    ok(
        format!(
            "{doc}: snap grid {} (undo: {undo})",
            grid["text"].as_str().unwrap_or_default()
        ),
        json!({"document": doc, "snap_grid": grid, "undo": undo, "modified": [doc]}),
    )
}

fn annotate(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::annotate::ConfirmKind;
    if app.project.is_none() {
        return Err(no_project());
    }
    let docs = app.schematic_docs();
    if docs.is_empty() {
        return Err(ToolError::new(
            "not_found",
            "The open project has no schematic document",
        ));
    }
    let mode = args["mode"].as_str().unwrap_or("quiet");
    if mode != "update" {
        if let Some(k) = ANNOTATE_OPTIONS.iter().find(|k| args.get(**k).is_some()) {
            return Err(ToolError::new(
                "invalid",
                format!("`{k}` goes with mode update (the Annotate window), not with mode {mode}"),
            ));
        }
    }
    let before = annotate_list(app, &docs);
    let said = app.messages.len();
    let (changed, extra) = match mode {
        "reset" => (app.annotate_run(ConfirmKind::Reset), json!({})),
        "reset_duplicates" => (app.annotate_run(ConfirmKind::ResetDuplicates), json!({})),
        "force" => (app.annotate_run(ConfirmKind::Force), json!({})),
        "update" => annotate_update(app, args, &docs)?,
        _ => (app.annotate_quietly(), json!({})),
    };
    let after = annotate_list(app, &docs);
    let mut modified: Vec<String> = Vec::new();
    let designators: Vec<Value> = before
        .iter()
        .filter_map(|(sheet, id, from)| {
            let (_, _, to) = after.iter().find(|(s, i, _)| s == sheet && i == id)?;
            if to == from {
                return None;
            }
            let doc = docs.get(*sheet)?.clone();
            if !modified.contains(&doc) {
                modified.push(doc.clone());
            }
            Some(json!({"document": doc, "id": id, "from": from, "to": to}))
        })
        .collect();
    let summary = if app.messages.len() > said {
        app.messages.last().cloned().unwrap_or_default()
    } else {
        extra["info"]
            .as_str()
            .unwrap_or("Annotate Schematics: nothing to change")
            .to_string()
    };
    let mut data = json!({"changed": changed, "designators": designators, "modified": modified});
    if let (Some(m), Some(x)) = (data.as_object_mut(), extra.as_object()) {
        for (k, v) in x {
            m.insert(k.clone(), v.clone());
        }
    }
    ok(summary, data)
}

/// The arguments of `annotate` that belong to mode update only.
const ANNOTATE_OPTIONS: [&str; 9] = [
    "order",
    "location",
    "packages",
    "replace_sub_parts",
    "sheets",
    "first",
    "dry_run",
    "offset",
    "limit",
];

/// Every part of the schematics as the Annotate window lists it: (sheet index, component id, designator with the
/// sub-part letter of a multi-part part).
fn annotate_list(app: &mut TracetiumApp, docs: &[String]) -> Vec<(usize, u32, String)> {
    app.annotate_parts(docs, tr_edit::annotate::LocationOf::Designator)
        .iter()
        .map(|a| {
            (
                a.sheet,
                a.component.0,
                annotate_text(a, &a.designator, a.part),
            )
        })
        .collect()
}

fn annotate_text(a: &tr_edit::annotate::AnnotPart, designator: &str, part: i32) -> String {
    let suffix = if a.parts > 1 {
        tr_model::sch::part_suffix(part)
    } else {
        String::new()
    };
    format!("{designator}{suffix}")
}

fn annotate_settings_json(s: &tr_edit::annotate::Settings) -> Value {
    use tr_edit::annotate::{LocationOf, Order, Packages, Scope};
    json!({
        "order": match s.order {
            Order::UpThenAcross => "up_then_across",
            Order::DownThenAcross => "down_then_across",
            Order::AcrossThenUp => "across_then_up",
            Order::AcrossThenDown => "across_then_down",
        },
        "location": match s.location {
            LocationOf::Designator => "designator",
            LocationOf::Part => "part",
        },
        "packages": match s.packages {
            Packages::None => "none",
            Packages::PerSheet => "per_sheet",
            Packages::WholeProject => "whole_project",
        },
        "replace_sub_parts": s.replace_sub_parts,
        "sheets": s.sheets.iter().map(|r| json!({"document": r.doc, "include": r.include,
            "scope": match r.scope {
                Scope::All => "all",
                Scope::IgnoreSelected => "ignore_selected",
                Scope::OnlySelected => "only_selected",
            },
            "order": r.order, "start_index": r.start_index, "suffix": r.suffix})).collect::<Vec<_>>(),
    })
}

/// Mode update of `annotate` = Tools › Annotation › Annotate Schematics…: the window's own model (never drawn) gets
/// the configuration the arguments name, the buttons Reset All / Reset Duplicates (`first`) and Update Changes List
/// are pressed, and – unless dry_run – Accept Changes (Create ECO), Execute Changes and Close. Returns the number of
/// designators written and the extra fields of the answer.
fn annotate_update(
    app: &mut TracetiumApp,
    args: &Value,
    docs: &[String],
) -> Result<(usize, Value), ToolError> {
    use tr_edit::annotate::{LocationOf, Order, Packages, Scope};
    app.open_annotate();
    // taken out of the app while the tool fills it in: an early error leaves no window behind
    let Some(mut w) = app.annotate.take() else {
        return Err(failed("the Annotate window did not open"));
    };
    if let Some(o) = args.get("order").and_then(Value::as_str) {
        w.settings.order = match o {
            "down_then_across" => Order::DownThenAcross,
            "across_then_up" => Order::AcrossThenUp,
            "across_then_down" => Order::AcrossThenDown,
            _ => Order::UpThenAcross,
        };
    }
    let mut relocate = false;
    if let Some(l) = args.get("location").and_then(Value::as_str) {
        let l = if l == "part" {
            LocationOf::Part
        } else {
            LocationOf::Designator
        };
        relocate = l != w.settings.location;
        w.settings.location = l;
    }
    if let Some(k) = args.get("packages").and_then(Value::as_str) {
        w.settings.packages = match k {
            "none" => Packages::None,
            "whole_project" => Packages::WholeProject,
            _ => Packages::PerSheet,
        };
    }
    if let Some(r) = args.get("replace_sub_parts").and_then(Value::as_bool) {
        w.settings.replace_sub_parts = r;
    }
    for row in args["sheets"].as_array().into_iter().flatten() {
        let name = row["document"].as_str().unwrap_or_default();
        let p = app.project.as_ref().ok_or_else(no_project)?;
        let doc = resolve_doc(p, name)?;
        let Some(s) = w.settings.sheets.iter_mut().find(|s| s.doc == doc) else {
            return Err(ToolError::new(
                "wrong_document_kind",
                format!("{doc} is not a schematic sheet of the project"),
            ));
        };
        if let Some(v) = row.get("include").and_then(Value::as_bool) {
            s.include = v;
        }
        if let Some(v) = row.get("scope").and_then(Value::as_str) {
            s.scope = match v {
                "ignore_selected" => Scope::IgnoreSelected,
                "only_selected" => Scope::OnlySelected,
                _ => Scope::All,
            };
        }
        if let Some(v) = row.get("order").and_then(Value::as_u64) {
            s.order = v as u32;
        }
        if let Some(v) = row.get("start_index").and_then(Value::as_u64) {
            s.start_index = (v > 0).then_some(v as u32);
        }
        if let Some(v) = row.get("suffix").and_then(Value::as_str) {
            s.suffix = v.to_string();
        }
    }
    if relocate {
        app.annotate_relocate(&mut w);
    }
    match args.get("first").and_then(Value::as_str) {
        Some("reset_all") => w.reset_all(),
        Some("reset_duplicates") => w.reset_duplicates(),
        _ => {}
    }
    w.update_changes();
    let rows: Vec<Value> = (0..w.parts.len())
        .filter(|&i| w.proposed[i] != w.original[i])
        .map(|i| {
            let a = &w.parts[i];
            json!({"document": docs.get(a.sheet), "id": a.component.0,
                "designator": annotate_text(a, &w.original[i].designator, w.original[i].part),
                "proposed": annotate_text(a, &w.proposed[i].designator, w.proposed[i].part)})
        })
        .collect();
    let pending = rows.len();
    let (total, proposed) = paged(rows, args);
    let dry = args["dry_run"].as_bool().unwrap_or(false);
    let mut extra = json!({"dry_run": dry, "pending": pending, "total": total, "proposed": proposed,
        "info": format!("{} – {pending} part(s) will change", w.info.clone().unwrap_or_default()),
        "configuration": annotate_settings_json(&w.settings), "failed": []});
    if dry {
        // the model is dropped: nothing written, the stored configuration stays as it was
        return Ok((0, extra));
    }
    app.annotate = Some(w);
    // Accept Changes (Create ECO) is offered only when something is pending; otherwise the window is closed
    app.annotate_close(pending > 0);
    let mut changed = 0;
    if app.annotate_eco.is_some() {
        changed = app.annotate_eco_execute();
        // Close of the change order
        if let Some(eco) = app.annotate_eco.take() {
            let failed: Vec<Value> = eco
                .rows
                .iter()
                .filter_map(|r| match &r.done {
                    Some(Err(why)) => {
                        let a = &eco.parts[r.part];
                        Some(json!({"document": eco.docs.get(a.sheet), "id": a.component.0, "reason": why}))
                    }
                    _ => None,
                })
                .collect();
            extra["failed"] = Value::Array(failed);
        }
    }
    Ok((changed, extra))
}

/// The word of a net identifier scope in the tools (QUEUE Q-390).
fn net_scope_word(s: tr_conn::Scope) -> &'static str {
    match s {
        tr_conn::Scope::Automatic => "automatic",
        tr_conn::Scope::Flat => "flat",
        tr_conn::Scope::Hierarchical => "hierarchical",
        tr_conn::Scope::Global => "global",
        tr_conn::Scope::StrictHierarchical => "strict_hierarchical",
    }
}

/// The settings of Project › Project Options… as the tools show them.
fn project_options_json(s: &tr_ui::projopts::Settings) -> Value {
    let sheets: Vec<Value> = s
        .sheets
        .iter()
        .map(|r| json!({"document": r.doc, "component_classes": r.component_classes}))
        .collect();
    let kept_sheets: Vec<Value> = s
        .sheets
        .iter()
        .map(|r| json!({"document": r.doc, "rooms": r.rooms, "net_classes_scope": r.net_scope, "structure_class": r.structure}))
        .collect();
    let suffixes: Vec<Value> = s
        .suffixes
        .iter()
        .map(|(p, n)| json!({"positive": p, "negative": n}))
        .collect();
    json!({
        "class_generation": {"net_classes_for_buses": s.net_bus,
            "net_classes_for_components": s.net_component,
            "user_defined_component_classes": s.comp_manual, "user_defined_net_classes": s.net_manual,
            "sheets": sheets},
        "kept_only": {"separate_net_classes_for_bus_sections": s.net_bus_sections,
            "net_classes_for_named_signal_harnesses": s.net_harness,
            "rooms_for_component_classes": s.comp_manual_rooms, "sheets": kept_sheets},
        "net_identifier_scope": tr_conn::Scope::of_stored(&s.identifier_scope).map(net_scope_word),
        "stored_hierarchy_mode": s.identifier_scope,
        "ports_name_nets": s.port_names,
        "sheet_entries_name_nets": s.entry_names,
        "power_port_names_take_priority": s.power_names_first,
        "higher_level_names_take_priority": s.higher_level_first,
        "differential_pair_suffixes": suffixes,
        "built_in_differential_pair_suffixes": {"positive": "_P", "negative": "_N"},
        "connection_matrix": matrix_json(s),
        "error_reporting": erc_json(s),
        "parameters": s.parameters.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>(),
        "multi_channel": {"designator_format": s.channel_format,
            "preview": tr_ui::projopts::channel_preview(&s.channel_format),
            "offered_presets": tr_ui::projopts::CHANNEL_PRESETS.iter()
                .filter(|p| tr_ui::projopts::channel_format_problem(p).is_none()).collect::<Vec<_>>(),
            "keywords": tr_ui::projopts::CHANNEL_KEYWORDS,
            "kept_only": {"room_naming_style": s.channel_style, "level_separator": s.channel_separator}},
    })
}

/// The Error Reporting tab (QUEUE Q-171): each checked violation type with its group and report mode.
fn erc_json(s: &tr_ui::projopts::Settings) -> Value {
    let v: Vec<Value> = tr_conn::erc::ERC_TYPES
        .iter()
        .map(|t| {
            json!({"type": t.name, "group": t.group,
                "level": tr_ui::projopts::erc_level_name(s.erc_level(t.kind)),
                "default": tr_ui::projopts::erc_level_name(t.default),
                "level_per_finding_from_connection_matrix": t.matrix})
        })
        .collect();
    Value::Array(v)
}

/// An Error Reporting violation type named by a tool argument (case ignored).
fn erc_type_arg(v: &Value) -> Result<u32, ToolError> {
    let t = v.as_str().unwrap_or_default();
    tr_conn::erc::ERC_TYPES
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(t.trim()))
        .map(|e| e.kind)
        .ok_or_else(|| {
            let names: Vec<&str> = tr_conn::erc::ERC_TYPES.iter().map(|e| e.name).collect();
            ToolError::new(
                "not_found",
                format!("The Error Reporting tab has no violation type {t:?}"),
            )
            .hint(format!(
                "types this version checks: {}; nothing was written",
                names.join(", ")
            ))
        })
}

/// An Error Reporting level (`No Report`, `Warning`, `Error`, `Fatal Error`; case ignored).
fn erc_level_arg(v: &Value) -> Result<u8, ToolError> {
    let t = v.as_str().unwrap_or_default();
    tr_ui::projopts::ERC_LEVELS
        .iter()
        .position(|n| n.eq_ignore_ascii_case(t.trim()))
        .map(|i| i as u8)
        .ok_or_else(|| {
            ToolError::new(
                "invalid",
                format!("The Error Reporting tab has no report mode {t:?}"),
            )
            .hint("report modes: No Report, Warning, Error, Fatal Error; nothing was written")
        })
}

/// The Connection Matrix tab (QUEUE Q-171): the 17 types in row order, each row's levels as words, or `rows: null`
/// when the project has no matrix (the connection check does not run).
fn matrix_json(s: &tr_ui::projopts::Settings) -> Value {
    use tr_ui::projopts::{matrix_level_name, MATRIX_NAMES};
    let rows: Option<Vec<Value>> = s.matrix.as_ref().map(|_| {
        (0..17)
            .map(|a| {
                let cells: Vec<&str> = (0..17)
                    .map(|b| matrix_level_name(s.matrix_cell(a, b)))
                    .collect();
                json!({"type": MATRIX_NAMES[a], "levels": cells})
            })
            .collect()
    });
    json!({"types": MATRIX_NAMES, "rows": rows})
}

/// A matrix level named by a tool argument (`No Report`, `Warning`, `Error`, `Fatal Error`; case ignored).
fn matrix_level_arg(v: &Value) -> Result<u8, ToolError> {
    let t = v.as_str().unwrap_or_default();
    tr_ui::projopts::MATRIX_LEVELS
        .iter()
        .find(|(_, n)| n.eq_ignore_ascii_case(t.trim()))
        .map(|(l, _)| *l)
        .ok_or_else(|| {
            ToolError::new(
                "invalid",
                format!("The connection matrix has no level {t:?}"),
            )
            .hint("levels: No Report, Warning, Error, Fatal Error; nothing was written")
        })
}

/// A matrix type named by a tool argument (one of `connection_matrix.types`; case ignored).
fn matrix_type_arg(v: &Value) -> Result<usize, ToolError> {
    let t = v.as_str().unwrap_or_default();
    tr_ui::projopts::MATRIX_NAMES
        .iter()
        .position(|n| n.eq_ignore_ascii_case(t.trim()))
        .ok_or_else(|| {
            ToolError::new(
                "not_found",
                format!("The connection matrix has no type {t:?}"),
            )
            .hint(format!(
                "types: {}; nothing was written",
                tr_ui::projopts::MATRIX_NAMES.join(", ")
            ))
        })
}

/// The Project Options window opened by its own command and taken out of the application (it does not stay
/// open); the window's own refusal when it cannot open.
fn project_options_window(
    app: &mut TracetiumApp,
) -> Result<tr_ui::projopts::ProjectOptionsDialog, ToolError> {
    if app.project.is_none() {
        return Err(no_project());
    }
    if let Err(why) = app.project_options_available() {
        return Err(failed(why));
    }
    app.open_project_options();
    app.project_options
        .take()
        .ok_or_else(|| failed("The Project Options window did not open"))
}

fn get_project_options(app: &mut TracetiumApp) -> ToolResult {
    not_busy(app)?;
    let w = project_options_window(app)?;
    let s = &w.now;
    let on = s.sheets.iter().filter(|r| r.component_classes).count();
    let mut data = project_options_json(s);
    data["project"] = json!(w.project);
    ok(
        format!(
            "{}: net classes for buses {}, component classes from ClassName {}, net classes from directives {}, \
             {on} of {} sheets give a component class, {} custom differential pair suffix pairs",
            w.project,
            on_off(s.net_bus),
            on_off(s.comp_manual),
            on_off(s.net_manual),
            s.sheets.len(),
            s.suffixes.len()
        ),
        data,
    )
}

fn on_off(v: bool) -> &'static str {
    if v {
        "on"
    } else {
        "off"
    }
}

fn set_project_options(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    // the sheets named by the call, resolved before the window opens
    let mut rows: Vec<(String, bool)> = Vec::new();
    {
        let p = app.project.as_ref().ok_or_else(no_project)?;
        for r in args["sheets"].as_array().into_iter().flatten() {
            let doc = doc_arg(p, r)?;
            want_kind(p, &doc, DocKind::Schematic)?;
            rows.push((doc, r["component_classes"].as_bool().unwrap_or(false)));
        }
    }
    // Set To Installation Defaults of the named tabs first; the boxes the call names then win (QUEUE Q-171)
    let mut tabs = Vec::new();
    for t in args["set_to_installation_defaults"]
        .as_array()
        .into_iter()
        .flatten()
    {
        use tr_ui::projopts::Tab;
        let tab = match t.as_str().unwrap_or_default() {
            "class_generation" => Tab::ClassGeneration,
            "comparator" => Tab::Comparator,
            "eco_generation" => Tab::EcoGeneration,
            "options" => Tab::Options,
            "error_reporting" => Tab::ErrorReporting,
            "multi_channel" => Tab::MultiChannel,
            other => return Err(ToolError::new(
                "invalid",
                format!("Project Options has no tab {other:?} with Set To Installation Defaults"),
            )
            .hint(
                "tabs: class_generation, comparator, eco_generation, options, error_reporting, multi_channel; nothing was written",
            )),
        };
        tabs.push(tab);
    }
    // Connection Matrix (QUEUE Q-171): All … first, then the named cells – checked before the window opens
    let all = match args.get("connection_matrix_all") {
        Some(v) if !v.is_null() => Some(matrix_level_arg(v)?),
        _ => None,
    };
    let mut cells = Vec::new();
    for c in args["connection_matrix_cells"]
        .as_array()
        .into_iter()
        .flatten()
    {
        cells.push((
            matrix_type_arg(&c["row"])?,
            matrix_type_arg(&c["column"])?,
            matrix_level_arg(&c["level"])?,
        ));
    }
    // Error Reporting (QUEUE Q-171): All … first, then the named types
    let erc_all = match args.get("error_reporting_all") {
        Some(v) if !v.is_null() => Some(erc_level_arg(v)?),
        _ => None,
    };
    let mut erc = Vec::new();
    for e in args["error_reporting"].as_array().into_iter().flatten() {
        erc.push((erc_type_arg(&e["type"])?, erc_level_arg(&e["level"])?));
    }
    let mut w = project_options_window(app)?;
    for tab in tabs {
        w.now.set_tab_defaults(tab);
    }
    // Options › Net Identifier Scope (QUEUE Q-390); the words are checked by the input schema
    if let Some(word) = args.get("net_identifier_scope").and_then(Value::as_str) {
        let Some(scope) = tr_conn::Scope::ALL
            .into_iter()
            .find(|s| net_scope_word(*s) == word)
        else {
            return Err(ToolError::new(
                "invalid",
                format!(
                    "net_identifier_scope {word:?} is not automatic, flat, hierarchical, global or strict_hierarchical"
                ),
            )
            .hint("nothing was written"));
        };
        if tr_conn::Scope::of_stored(&w.now.identifier_scope) != Some(scope) {
            w.now.identifier_scope = scope.stored().to_string();
        }
    }
    for (key, slot) in [
        ("ports_name_nets", &mut w.now.port_names),
        ("sheet_entries_name_nets", &mut w.now.entry_names),
        (
            "power_port_names_take_priority",
            &mut w.now.power_names_first,
        ),
        (
            "higher_level_names_take_priority",
            &mut w.now.higher_level_first,
        ),
    ] {
        if let Some(on) = args.get(key).and_then(Value::as_bool) {
            *slot = on;
        }
    }
    // Multi-Channel (QUEUE Q-171): the designator format, refused with the window's reason
    if let Some(f) = args
        .get("channel_designator_format")
        .and_then(Value::as_str)
    {
        if let Some(e) = tr_ui::projopts::channel_format_problem(f) {
            return Err(
                ToolError::new("invalid", format!("Project Options › Multi-Channel: {e}"))
                    .hint("nothing was written"),
            );
        }
        w.now.channel_format = f.trim().to_string();
    }
    // Parameters (QUEUE Q-171): removals first, then set (a new name is added, a known one gets the value)
    for n in args["remove_parameters"].as_array().into_iter().flatten() {
        let n = n.as_str().unwrap_or_default();
        let Some(i) = w
            .now
            .parameters
            .iter()
            .position(|(o, _)| o.eq_ignore_ascii_case(n.trim()))
        else {
            let names: Vec<&str> = w.now.parameters.iter().map(|p| p.0.as_str()).collect();
            return Err(
                ToolError::new("not_found", format!("The project has no parameter {n:?}")).hint(
                    format!(
                        "parameters: {}; nothing was written",
                        if names.is_empty() {
                            "none".to_string()
                        } else {
                            names.join(", ")
                        }
                    ),
                ),
            );
        };
        w.now.parameters.remove(i);
    }
    let lines: String = args["set_parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            format!(
                "{}\t{}\n",
                p["name"].as_str().unwrap_or_default(),
                p["value"].as_str().unwrap_or_default()
            )
        })
        .collect();
    if !lines.is_empty() {
        let bad = args["set_parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| {
                let (n, v) = (
                    p["name"].as_str().unwrap_or_default(),
                    p["value"].as_str().unwrap_or_default(),
                );
                n.contains(['\t', '\r', '\n']) || v.contains(['\t', '\r', '\n'])
            });
        if let Some(p) = bad {
            return Err(ToolError::new(
                "invalid",
                format!("A parameter name or value is one line without tabs: {p}"),
            )
            .hint("nothing was written"));
        }
        w.now.paste_parameters(&lines).map_err(|e| {
            ToolError::new("invalid", format!("Project Options › Parameters: {e}"))
                .hint("nothing was written")
        })?;
    }
    if let Some(v) = erc_all {
        let all: Vec<u32> = w.now.erc.keys().copied().collect();
        w.now.set_erc_levels(&all, v);
    }
    for (k, v) in erc {
        w.now.set_erc_levels(&[k], v);
    }
    if let Some(v) = all {
        w.now.set_matrix_all(v);
    }
    for (a, b, v) in cells {
        w.now.set_matrix_cell(a, b, v);
    }
    for (key, flag) in [
        ("net_classes_for_buses", &mut w.now.net_bus),
        ("net_classes_for_components", &mut w.now.net_component),
        ("user_defined_component_classes", &mut w.now.comp_manual),
        ("user_defined_net_classes", &mut w.now.net_manual),
    ] {
        if let Some(v) = args.get(key).and_then(Value::as_bool) {
            *flag = v;
        }
    }
    for (doc, v) in &rows {
        match w.now.sheets.iter_mut().find(|r| &r.doc == doc) {
            Some(r) => r.component_classes = *v,
            None => {
                return Err(ToolError::new(
                    "not_found",
                    format!("The Class Generation grid has no sheet {doc}"),
                ))
            }
        }
    }
    let pair = |v: &Value| {
        (
            v["positive"].as_str().unwrap_or_default().to_string(),
            v["negative"].as_str().unwrap_or_default().to_string(),
        )
    };
    // Remove of a row of the suffix grid, then the two fields + Add – with the window's own refusals
    for v in args["remove_suffixes"].as_array().into_iter().flatten() {
        let (p, n) = pair(v);
        let norm = |t: &str| tr_ui::projopts::normalize_suffix(t).unwrap_or_else(|_| t.to_string());
        let (p, n) = (norm(&p), norm(&n));
        let Some(i) = w
            .now
            .suffixes
            .iter()
            .position(|(a, b)| a.eq_ignore_ascii_case(&p) && b.eq_ignore_ascii_case(&n))
        else {
            let list: Vec<String> = w
                .now
                .suffixes
                .iter()
                .map(|(a, b)| format!("{a} / {b}"))
                .collect();
            return Err(ToolError::new(
                "not_found",
                format!("The project has no differential pair suffix pair {p} / {n}"),
            )
            .hint(format!(
                "custom pairs: {} (the built-in _P / _N cannot be removed)",
                if list.is_empty() {
                    "none".to_string()
                } else {
                    list.join(", ")
                }
            )));
        };
        w.now.suffixes.remove(i);
    }
    for v in args["add_suffixes"].as_array().into_iter().flatten() {
        (w.positive, w.negative) = pair(v);
        if !w.add_suffix() {
            return Err(ToolError::new(
                "invalid",
                format!(
                    "Project Options: {}",
                    w.error.clone().unwrap_or_else(|| "the suffix pair was not added".to_string())
                ),
            )
            .hint("a suffix starts with _ (added when missing) and holds no blank and no second _; nothing was written"));
        }
    }
    let changes = w.now.changes(&w.original);
    let before = project_options_json(&w.original);
    if changes.is_empty() {
        let mut data = project_options_json(&w.now);
        data["project"] = json!(w.project);
        data["changed"] = json!([]);
        data["before"] = before;
        return ok(
            format!(
                "{}: nothing to change – the project file was not written",
                w.project
            ),
            data,
        );
    }
    let lines = app.messages.len();
    let done = app.project_options_apply(&w);
    if done == 0 {
        // the window's own sentence (the project file was not written – why)
        let why = app
            .messages
            .get(lines..)
            .and_then(|m| m.last())
            .cloned()
            .unwrap_or_else(|| "Project Options: the project file was not written".to_string());
        return Err(failed(why));
    }
    // read again through the window's own open: what the file now holds
    let after = project_options_window(app)?;
    let mut data = project_options_json(&after.now);
    data["project"] = json!(after.project);
    data["changed"] = json!(changes);
    data["before"] = before;
    ok(
        format!(
            "{}: stored in the project file – {} (not an undo step: set the old values to go back)",
            after.project,
            changes.join("; ")
        ),
        data,
    )
}

/// Tools › Annotation › Number Schematic Sheets: the Sheet Numbering For Project window's model, its buttons and
/// its OK – never drawn, never left open. Without an argument that changes something the answer is the window's
/// rows as they are.
fn number_sheets(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::sheetnum::NumScheme;
    let p = app.project.as_ref().ok_or_else(no_project)?;
    // the documents of `set`, resolved before anything is opened
    let mut cells: Vec<(String, &Value)> = Vec::new();
    for c in args["set"].as_array().into_iter().flatten() {
        let doc = doc_arg(p, c)?;
        want_kind(p, &doc, DocKind::Schematic)?;
        cells.push((doc, c));
    }
    app.open_sheet_numbering();
    let Some(mut w) = app.sheet_numbering.take() else {
        return Err(ToolError::new(
            "not_found",
            "The open project has no schematic document",
        ));
    };
    let scheme = |v: &Value| match v.as_str() {
        Some("depth_first") => Some(NumScheme::DepthFirst),
        Some("breadth_first") => Some(NumScheme::BreadthFirst),
        _ => None,
    };
    if let Some(sc) = scheme(&args["sheet_numbers"]) {
        w.auto_sheet_number(sc);
    }
    if let Some(sc) = scheme(&args["document_numbers"]) {
        w.auto_document_number(sc);
    }
    if args["update_sheet_count"].as_bool() == Some(true) {
        w.update_sheet_count();
    }
    for (doc, c) in &cells {
        let Some(r) = w.rows.iter_mut().find(|r| &r.doc == doc) else {
            continue;
        };
        for (key, cell, lock) in [
            ("sheet_number", &mut r.sheet_number, &r.locks[0]),
            ("document_number", &mut r.document_number, &r.locks[1]),
            ("sheet_total", &mut r.sheet_total, &r.locks[2]),
        ] {
            if let Some(t) = c.get(key).and_then(Value::as_str) {
                if let Some(why) = lock.as_ref().filter(|_| t.trim() != cell.as_str()) {
                    return Err(ToolError::new("invalid", format!("{doc}: {why}")).hint(
                        "only the user can unlock it, in the Sheet Numbering For Project window",
                    ));
                }
                *cell = t.trim().to_string();
            }
        }
    }
    let automatic = w.auto;
    let asked = w.pending() > 0;
    let rows = |w: &tr_ui::sheetnum::SheetNumDialog, changed: &[String]| -> Vec<Value> {
        w.rows
            .iter()
            .map(|r| {
                json!({"document": r.doc, "sheet_number": r.sheet_number, "document_number": r.document_number,
                    "sheet_total": r.sheet_total, "changed": changed.contains(&r.doc)})
            })
            .collect()
    };
    if !asked {
        let sheets = rows(&w, &[]);
        return ok(
            format!(
                "{} schematic sheets; nothing changed{}{}",
                sheets.len(),
                w.kept_text()
                    .map(|k| format!(" (locked: {k})"))
                    .unwrap_or_default(),
                if automatic {
                    " (the project option Automatic Sheet Numbering is on)"
                } else {
                    ""
                }
            ),
            json!({"sheets": sheets, "changed": 0, "automatic": automatic, "modified": []}),
        );
    }
    let was: Vec<(String, (String, String, String))> = w
        .rows
        .iter()
        .map(|r| (r.doc.clone(), r.original.clone()))
        .collect();
    let n = app.sheet_numbering_apply(w);
    let message = app.messages.last().cloned().unwrap_or_default();
    // what the sheets hold now – the window's own read
    app.open_sheet_numbering();
    let Some(after) = app.sheet_numbering.take() else {
        return Err(failed("the sheet numbers cannot be read back"));
    };
    let modified: Vec<String> = after
        .rows
        .iter()
        .filter(|r| was.iter().any(|(doc, o)| doc == &r.doc && *o != r.original))
        .map(|r| r.doc.clone())
        .collect();
    let sheets = rows(&after, &modified);
    ok(
        format!(
            "{message}{}",
            if automatic {
                " – the project option Automatic Sheet Numbering is on: OK numbers the sheets in project order, whatever was asked"
            } else {
                ""
            }
        ),
        json!({"sheets": sheets, "changed": n, "automatic": automatic, "message": message,
            "undo": if n > 0 { json!("Number Schematic Sheets") } else { Value::Null }, "modified": modified}),
    )
}

// ------------------------------------------------------------------------------------- checks and outputs

/// One violation as the tools answer it (run_drc and get_violations share the shape).
fn violation_json(v: &tr_check::Violation, lb: Option<&tr_ui::project::LoadedBoard>) -> Value {
    let layer = v
        .layer
        .and_then(|l| lb.map(|lb| lb.board().stackup().layer_name(l)));
    json!({"message": v.message, "rule": v.rule_name, "rule_type": v.type_name(),
        "kind": format!("{:?}", v.detail), "severity": format!("{:?}", v.severity),
        "layer": layer, "nets": v.nets, "at": pt_mm(v.at),
        "objects": v.objects.iter().map(|o| o.0).collect::<Vec<_>>(),
        "object_text": v.object_text,
        "actual_mm": v.actual.map(mm), "required_mm": v.required.map(mm)})
}

/// The per-type rows of a check result: catalogue name, the short name, state, rules and count.
fn drc_summary_json(res: &tr_check::BatchResult) -> Vec<Value> {
    res.summary
        .iter()
        .map(|t| {
            json!({"rule_type": format!("{:?}", t.ty), "name": t.ty.display_name(),
            "state": format!("{:?}", t.state), "rules": t.rule_names, "violations": t.count})
        })
        .collect()
}

fn run_drc(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = board_doc(p, args)?;
    app.design_rule_check(&doc);
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let Some(last) = p.drc.get(&doc) else {
        // the board did not load: the command's own line says why
        return Err(failed(app.messages.first().cloned().unwrap_or_else(|| {
            format!("{doc}: the design rule check did not run")
        })));
    };
    let res = &last.result;
    let lb = p.boards.get(&doc).and_then(|b| b.as_ref().ok());
    let listed: Vec<Value> = res
        .violations
        .iter()
        .take(100)
        .map(|v| violation_json(v, lb))
        .collect();
    let report = last
        .report
        .as_ref()
        .map(|r| rel_text(r.strip_prefix(&p.dir).unwrap_or(r)));
    ok(
        format!(
            "{doc}: design rule check found {} violations ({} listed here{}){}",
            res.total,
            listed.len(),
            if res.violations.len() > listed.len() {
                format!(
                    "; get_violations reads all {} the check listed",
                    res.violations.len()
                )
            } else {
                String::new()
            },
            if res.warnings.is_empty() {
                String::new()
            } else {
                format!("; {} notes on what was not evaluated", res.warnings.len())
            }
        ),
        json!({"document": doc, "violations": res.total, "listed_total": res.violations.len(),
            "by_rule_type": drc_summary_json(res),
            "not_evaluated": res.warnings, "listed": listed, "report": report,
            "summary": app.messages.first()}),
    )
}

/// The maker profiles a DFM check can run with (Tools › DFM Check… lists the same): bundled and the user's files.
fn dfm_profile_json(p: &tr_check::dfm::Profile) -> Value {
    let limits: Vec<Value> = tr_check::dfm::DfmCheck::ALL
        .iter()
        .map(|c| match p.limits.texts(*c) {
            Some((min, rec, unverified)) => json!({"check": c.name(), "key": c.key(), "checked": true,
                "minimum": min, "recommended": if rec.is_empty() { Value::Null } else { json!(rec) },
                "unverified": unverified}),
            None => json!({"check": c.name(), "key": c.key(), "checked": false}),
        })
        .collect();
    json!({"id": p.id, "name": p.name, "process": p.process, "title": p.title(),
        "copper_layers": p.copper_layers, "thickness_mm": p.thickness_mm, "verified": p.verified,
        "capability_page": p.capability_page,
        "unverified": p.unverified(), "trust": p.trust_text(), "user": p.user, "note": p.note,
        "limits": limits})
}

fn list_dfm_profiles(app: &mut TracetiumApp) -> ToolResult {
    let (profiles, problems) = app.dfm_profiles();
    let list: Vec<Value> = profiles.iter().map(dfm_profile_json).collect();
    ok(
        format!(
            "{} maker profiles{}",
            list.len(),
            if problems.is_empty() {
                String::new()
            } else {
                format!("; {} profile file(s) could not be used", problems.len())
            }
        ),
        json!({"profiles": list, "not_used": problems}),
    )
}

/// One DFM finding as the tool answers it: the violation shape of run_drc plus the check.
fn dfm_finding_json(
    f: &tr_check::dfm::DfmFinding,
    lb: Option<&tr_ui::project::LoadedBoard>,
) -> Value {
    let mut v = violation_json(&f.violation, lb);
    v["check"] = json!(f.check.name());
    v
}

/// Tools › DFM Check… › Run DFM Check with the named profile: the same run on the same snapshot, the result kept
/// as the window keeps it (Messages rows, markers on the board). `files_folder` (Q-151) = check the fabrication
/// files of that folder instead of the board (the result still belongs to the board).
fn dfm_check(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = dfm_check_start(app, args)?;
    app.dfm_wait();
    dfm_check_finish(app, &doc)
}

/// First half of `dfm_check`: start the run (the pump answers later from [`dfm_check_finish`]). Returns the board.
pub(crate) fn dfm_check_start(app: &mut TracetiumApp, args: &Value) -> Result<String, ToolError> {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = board_doc(p, args)?;
    let id = args["profile"].as_str().unwrap_or_default().to_string();
    let started = match args["files_folder"].as_str() {
        Some(f) => {
            if !std::path::Path::new(f).is_dir() {
                return Err(ToolError::new("not_found", format!("{f}: no such folder"))
                    .hint("files_folder = a folder with Gerber, drill and job files, e.g. the board's Gerber output folder"));
            }
            app.dfm_start_files(&doc, f, &id)
        }
        None => app.dfm_start(&doc, &id),
    };
    if let Err(e) = started {
        let ids: Vec<String> = app.dfm_profiles().0.into_iter().map(|p| p.id).collect();
        return Err(ToolError::new("not_found", e).hint(format!(
            "list_dfm_profiles lists the profiles: {}",
            ids.join(", ")
        )));
    }
    // the previous result of this board must not be taken for the new one
    if let Some(p) = app.project.as_mut() {
        p.dfm.remove(&doc);
    }
    Ok(doc)
}

/// Second half of `dfm_check`: the finished run of board `doc` as the tool answers it.
pub(crate) fn dfm_check_finish(app: &mut TracetiumApp, doc: &str) -> ToolResult {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let Some(last) = p.dfm.get(doc) else {
        return Err(failed(
            app.messages
                .first()
                .cloned()
                .unwrap_or_else(|| format!("{doc}: the DFM check did not finish")),
        ));
    };
    let res = &last.result;
    // objects of files read back are not the board's: no ids to select
    let lb = if last.files.is_some() {
        None
    } else {
        p.boards.get(doc).and_then(|b| b.as_ref().ok())
    };
    let findings: Vec<Value> = res
        .findings
        .iter()
        .map(|f| {
            let mut v = dfm_finding_json(f, lb);
            if last.files.is_some() {
                v["objects"] = json!([]);
            }
            v
        })
        .collect();
    let summary: Vec<Value> = res
        .summary
        .iter()
        .map(|s| {
            json!({"check": s.check.name(), "key": s.check.key(),
                "checked": s.state == tr_check::dfm::CheckState::Checked,
                "not_in_files": s.state == tr_check::dfm::CheckState::NotInFiles,
                "minimum": s.limit.0, "recommended": s.limit.1,
                "errors": s.errors, "warnings": s.warnings})
        })
        .collect();
    let copper: Vec<Value> = res
        .copper
        .iter()
        .map(|(i, pct)| json!({"layer": format!("L{}", i + 1), "percent": (pct * 10.0).round() / 10.0}))
        .collect();
    let files: Option<Value> = last.files.as_ref().map(|f| {
        json!({"folder": f.folder, "files": f.files.iter().map(|u| json!({"name": u.name, "read_as": u.what})).collect::<Vec<_>>()})
    });
    ok(
        format!(
            "{doc}: DFM check{} against {} found {} errors and {} warnings{}",
            last.files
                .as_ref()
                .map(|f| format!(" of the fabrication files in {}", f.folder))
                .unwrap_or_default(),
            last.profile.title(),
            res.errors(),
            res.warnings(),
            if res.notes.is_empty() {
                String::new()
            } else {
                format!("; {} notes on how far to trust it", res.notes.len())
            }
        ),
        json!({"document": doc, "profile": dfm_profile_json(&last.profile),
            "errors": res.errors(), "warnings": res.warnings(),
            "checks": summary, "notes": res.notes, "findings": findings,
            "copper": copper, "files": files,
            "report": last.report.as_ref().map(|r| r.display().to_string()),
            "summary": app.messages.first()}),
    )
}

/// A rule type named by an argument: the catalogue's display name (`Silk To Solder Mask Clearance`) or its short
/// name (`SilkToSolderMaskClearance`), any case, spaces and dashes ignored.
fn rule_type_arg(name: &str) -> Result<tr_model::RuleType, ToolError> {
    let norm = |t: &str| {
        t.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let want = norm(name);
    tr_model::RULE_TYPES
        .iter()
        .find(|i| norm(i.name) == want || norm(&format!("{:?}", i.ty)) == want)
        .map(|i| i.ty.clone())
        .ok_or_else(|| {
            ToolError::new("not_found", format!("No rule type named {name}"))
                .hint("get_drc_options lists the rule types")
        })
}

/// The kept result of the last finished design rule check of a board – what the violation markers and the Messages
/// rows of that run show. Nothing is run.
fn get_violations(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = board_doc(p, args)?;
    let Some(last) = p.drc.get(&doc) else {
        return Err(ToolError::new(
            "not_found",
            format!("{doc} has no design rule check result"),
        )
        .hint("run_drc runs the check and keeps its result"));
    };
    let res = &last.result;
    let lb = p.boards.get(&doc).and_then(|b| b.as_ref().ok());
    let ty = match args.get("rule_type").and_then(Value::as_str) {
        Some(n) => Some(rule_type_arg(n)?),
        None => None,
    };
    let rows: Vec<&tr_check::Violation> = res
        .violations
        .iter()
        .filter(|v| ty.as_ref().is_none_or(|t| v.rule_type.as_ref() == Some(t)))
        .collect();
    let (offset, limit) = page(args);
    let matched = rows.len();
    let shown: Vec<Value> = rows
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|v| violation_json(v, lb))
        .collect();
    let report = last
        .report
        .as_ref()
        .map(|r| rel_text(r.strip_prefix(&p.dir).unwrap_or(r)));
    ok(
        format!(
            "{doc}: the last design rule check found {} violations and listed {}; {matched} match, {} returned from {offset}",
            res.total,
            res.violations.len(),
            shown.len()
        ),
        json!({"document": doc, "violations": res.total, "listed_total": res.violations.len(),
            "matched": matched, "offset": offset, "listed": shown,
            "by_rule_type": drc_summary_json(res), "not_evaluated": res.warnings, "report": report}),
    )
}

/// Short name of a report option (the argument name of set_drc_options).
fn drc_flag_name(f: tr_model::DrcFlag) -> &'static str {
    use tr_model::DrcFlag as F;
    match f {
        F::CreateReportFile => "create_report_file",
        F::CreateViolations => "create_violations",
        F::SubNetDetails => "sub_net_details",
        F::VerifyShortingCopper => "verify_shorting_copper",
        F::ReportDrilledSmtPads => "report_drilled_smt_pads",
        F::ReportZeroHoleMultilayerPads => "report_zero_hole_multilayer_pads",
        F::InternalPlaneWarnings => "internal_plane_warnings",
        F::ReportBrokenPlanes => "report_broken_planes",
        F::ReportDeadCopper => "report_dead_copper",
        F::ReportStarvedThermals => "report_starved_thermals",
    }
}

/// The two pages of the Design Rule Checker window for the options `o` of a board.
fn drc_options_json(
    doc: &str,
    o: &tr_model::DrcOptions,
    used: &std::collections::BTreeSet<tr_model::RuleType>,
) -> Value {
    use tr_model::DrcList as L;
    use tr_ui::drc_dialog::{flag_acts, tick_state};
    let flags: Vec<Value> = tr_model::DrcFlag::ALL
        .iter()
        .map(|f| {
            json!({"name": drc_flag_name(*f), "label": f.label(), "on": o.flag(*f), "acts": flag_acts(*f)})
        })
        .collect();
    let types: Vec<Value> = tr_model::RULE_TYPES
        .iter()
        .map(|i| {
            let mut m = serde_json::Map::new();
            m.insert("rule_type".into(), json!(format!("{:?}", i.ty)));
            m.insert("name".into(), json!(i.name));
            m.insert("category".into(), json!(format!("{:?}", i.category)));
            m.insert("used_on".into(), json!(used.contains(&i.ty)));
            for (list, key) in [(L::Batch, "batch"), (L::Online, "online")] {
                m.insert(key.into(), json!(o.ticked(list, &i.ty)));
                if let Err(why) = tick_state(o, list, &i.ty) {
                    m.insert(format!("{key}_locked"), json!(why));
                }
            }
            Value::Object(m)
        })
        .collect();
    json!({"document": doc, "in_file": o.in_file(), "stop_after": o.stop_after(),
        "report_options": flags, "rule_types": types})
}

/// Tools › Design Rule Check…: the options the window shows for a board (nothing is opened or changed).
fn get_drc_options(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let doc = board_doc(p, args)?;
    let lb = match p.load_board(&doc) {
        Ok(lb) => lb,
        Err(e) => return Err(failed(e.clone())),
    };
    let b = lb.board();
    let used = b
        .rules()
        .iter()
        .filter(|r| r.enabled && !r.is_derived())
        .map(|r| r.rule_type())
        .collect();
    let o = b.drc_options();
    let batch = o.types(tr_model::DrcList::Batch).len();
    let online = o.types(tr_model::DrcList::Online).len();
    ok(
        format!(
            "{doc}: {batch} rule types ticked for the batch check, {online} for the online check; the check lists up to {} violations{}",
            o.stop_after(),
            if o.in_file() {
                ""
            } else {
                " – the board file has no options record: these are the defaults and they cannot be changed"
            }
        ),
        drc_options_json(&doc, o, &used),
    )
}

/// The Design Rule Checker window's working copy changed as the arguments say, then its OK button: one undo step.
fn set_drc_options(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_model::DrcList as L;
    let doc = board_for_edit(app, args)?;
    // the window's own working copy (options + Used On); the window is never drawn
    app.open_drc_dialog(&doc);
    let Some(mut w) = app.drc_dialog.take() else {
        return Err(failed(app.messages.first().cloned().unwrap_or_else(|| {
            format!("{doc}: the Design Rule Checker window did not open")
        })));
    };
    if !w.options.in_file() {
        return Err(ToolError::new(
            "invalid",
            format!("{doc}: the board file has no Design Rule Checker options record – the options cannot be stored in this file"),
        ));
    }
    let names = |key: &str| -> Vec<String> {
        args.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    for (key, list, on) in [
        ("batch_on", L::Batch, true),
        ("batch_off", L::Batch, false),
        ("online_on", L::Online, true),
        ("online_off", L::Online, false),
    ] {
        for n in names(key) {
            let ty = rule_type_arg(&n)?;
            if let Err(why) = tr_ui::drc_dialog::tick_state(&w.options, list, &ty) {
                return Err(ToolError::new(
                    "invalid",
                    format!(
                        "{key}: the tick of {} cannot be changed – {why}; nothing was changed",
                        ty.display_name()
                    ),
                )
                .hint("get_drc_options marks such rows with batch_locked / online_locked"));
            }
            w.options.set_ticked(list, &ty, on);
        }
    }
    for f in tr_model::DrcFlag::ALL {
        if let Some(on) = args.get(drc_flag_name(f)).and_then(Value::as_bool) {
            w.options.set_flag(f, on);
        }
    }
    if let Some(n) = args.get("stop_after").and_then(Value::as_u64) {
        w.options.set_stop_after(n as usize);
    }
    // OK of the window
    if !app.set_drc_options(&doc, w.options.clone()) {
        return Err(ToolError::new(
            "invalid",
            format!(
                "{doc}: the Design Rule Checker options already are as asked – nothing changed"
            ),
        ));
    }
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p
        .board_editor(&doc)
        .ok_or_else(|| failed("board not loaded"))?;
    let undo = ed.undo_label().unwrap_or_default().to_string();
    let o = ed.board.drc_options().clone();
    let mut answer = drc_options_json(&doc, &o, &w.used);
    answer["undo"] = json!(undo);
    answer["modified"] = json!([doc]);
    ok(
        format!(
            "{doc}: Design Rule Checker options changed – {} rule types ticked for the batch check, {} for the online check (undo: {undo}); no check ran – call run_drc",
            o.types(L::Batch).len(),
            o.types(L::Online).len()
        ),
        answer,
    )
}

fn generate_outputs(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_ui::OutputKind as K;
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let dir = p.dir.clone();
    let kind = args["kind"].as_str().unwrap_or_default();
    let before = app.messages.len();
    // Smart PDF replaces the Messages panel with its own lines
    let mut whole_panel = false;
    let files: Vec<std::path::PathBuf> = if kind == "netlist" {
        app.export_netlist().into_iter().collect()
    } else if kind == "smart_pdf" {
        // File › Smart PDF…: every sheet and board of the project in one file (drawn with the window's fonts)
        let was = app.messages.clone();
        let pdf = app.smart_pdf_now();
        whole_panel = true;
        if pdf.is_none() && app.messages == was {
            return Err(ToolError::new(
                "not_available",
                "Smart PDF needs the application window (its fonts and drawing) – this session has none",
            ));
        }
        pdf.into_iter().collect()
    } else {
        let k = match kind {
            "gerber" => K::Gerber,
            "pick_place" => K::PickPlace,
            "bom" => K::Bom,
            "odb" => K::Odb,
            "ipc2581" => K::Ipc2581,
            "test_point" => K::TestPoint,
            "drill_drawing" => K::DrillDrawing,
            "board_pdf" => K::DocPdf,
            "dxf" => K::Dxf,
            _ => K::Step,
        };
        let doc = board_doc(p, args)?;
        app.generate_outputs(&doc, k)
    };
    let from = if whole_panel {
        0
    } else {
        before.min(app.messages.len())
    };
    let said = app.messages[from..].join(" | ");
    if files.is_empty() {
        return Err(failed(if said.is_empty() {
            format!("No {kind} output was written")
        } else {
            said
        }));
    }
    // the menu commands write below the project folder; anything else would be a defect worth saying aloud
    let root = dir.canonicalize().unwrap_or(dir.clone());
    let mut out = Vec::new();
    for f in &files {
        let full = f.canonicalize().unwrap_or(f.clone());
        let Ok(rel) = full.strip_prefix(&root) else {
            return Err(ToolError::new(
                "outside_project",
                format!("{} was written outside the project folder", f.display()),
            ));
        };
        let bytes = std::fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
        out.push(json!({"path": rel_text(rel), "bytes": bytes}));
    }
    ok(
        format!(
            "{kind}: {} files written into {}",
            out.len(),
            out[0]["path"]
                .as_str()
                .and_then(|p| std::path::Path::new(p).parent())
                .map(|d| d.display().to_string())
                .unwrap_or_default()
        ),
        json!({"kind": kind, "files": out, "messages": said}),
    )
}

// ------------------------------------------------------------------------------------- picture

/// A picture the window owes the client: answered when the frame arrives (see [`crate::pump::Pump`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageJob {
    pub doc: String,
    pub board: bool,
    /// World rectangle to zoom onto (None = the whole document).
    pub region: Option<tr_model::Rect>,
    pub width: u32,
    /// Frames since the request.
    pub frames: u32,
}

/// First half of `get_image`: bring the document to the front and reset its view; the window then needs frames.
pub fn image_prepare(app: &mut TracetiumApp, args: &Value) -> Result<ImageJob, ToolError> {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let doc = doc_arg(p, args)?;
    let kind = p.kind(&doc);
    if !matches!(kind, DocKind::Schematic | DocKind::Pcb) {
        return Err(ToolError::new(
            "wrong_document_kind",
            format!(
                "{doc} is a {} document – pictures are of sheets and boards",
                kind_str(kind)
            ),
        ));
    }
    let board = kind == DocKind::Pcb;
    let region = match args.get("region") {
        None => None,
        Some(r) => {
            let f = |k: &str| r[k].as_f64().unwrap_or_default();
            let pt = |x: f64, y: f64| {
                if board {
                    Point::mm(x, y)
                } else {
                    Point::mil(x, y)
                }
            };
            let rect = tr_model::Rect::new(pt(f("x1"), f("y1")), pt(f("x2"), f("y2")));
            if rect.width() <= 0 || rect.height() <= 0 {
                return Err(ToolError::new(
                    "invalid",
                    "region needs two different corners (x1 ≠ x2 and y1 ≠ y2)",
                ));
            }
            Some(rect)
        }
    };
    app.open_document(&doc);
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let loaded = if board {
        matches!(p.boards.get(&doc), Some(Ok(_)))
    } else {
        matches!(p.sheets.get(&doc), Some(Ok(_)))
    };
    if !loaded {
        return Err(failed(
            app.messages
                .last()
                .cloned()
                .unwrap_or_else(|| format!("{doc} did not load")),
        ));
    }
    // no stored view = the document is fitted when it is drawn next (the same as its first showing)
    p.views.remove(&doc);
    let width = args
        .get("width_px")
        .and_then(Value::as_u64)
        .unwrap_or(1200)
        .clamp(
            u64::from(crate::image::MIN_WIDTH),
            u64::from(crate::image::MAX_WIDTH),
        ) as u32;
    Ok(ImageJob {
        doc,
        board,
        region,
        width,
        frames: 0,
    })
}

/// Zoom the document's view onto the job's region (once the view exists – one frame after the request).
pub fn image_zoom(app: &mut TracetiumApp, job: &ImageJob) {
    let (Some(r), Some(p)) = (job.region, app.project.as_mut()) else {
        return;
    };
    if let Some(v) = p.views.get_mut(&job.doc) {
        v.fit(r, 0.02);
    }
}

/// Second half of `get_image`: cut the document's canvas out of the window's frame.
pub fn image_finish(
    app: &TracetiumApp,
    job: &ImageJob,
    frame: &egui::ColorImage,
    ppp: f32,
) -> Result<(ToolOk, Vec<u8>), ToolError> {
    let view = app
        .project
        .as_ref()
        .and_then(|p| p.views.get(&job.doc))
        .ok_or_else(|| {
            ToolError::new(
                "not_available",
                format!("{} is not drawn in the window right now", job.doc),
            )
        })?;
    // Q-378: a sheet the window shows narrower than asked is drawn again off-screen at the asked width (same area)
    let sheet = app
        .project
        .as_ref()
        .and_then(|p| p.sheets.get(&job.doc))
        .and_then(|s| s.as_ref().ok())
        .filter(|_| !job.board);
    let pic = match sheet {
        Some(ed) if (view.screen.width() * ppp).round() < job.width as f32 => {
            let mut renderer = crate::tiles::TileRenderer::new();
            let (png, height, _) = app
                .with_images_of(&job.doc, || {
                    renderer.sheet_picture(&ed.sheet, view, job.width)
                })
                .map_err(|e| ToolError::new("not_available", e))?;
            crate::image::Picture {
                png,
                width: job.width,
                height,
                px_per_point: job.width as f32 / view.screen.width(),
            }
        }
        _ => crate::image::cut(frame, view.screen, ppp, job.width)
            .map_err(|e| ToolError::new("not_available", e))?,
    };
    let (a, b) = (
        view.to_world(view.screen.left_bottom()),
        view.to_world(view.screen.right_top()),
    );
    let (unit, conv): (&str, fn(tr_model::Coord) -> f64) = if job.board {
        ("mm", to_mm)
    } else {
        ("mil", to_mil)
    };
    let per_unit = if job.board {
        tr_model::units::UNITS_PER_MM
    } else {
        tr_model::units::UNITS_PER_MIL
    } as f64;
    let px_per_unit = view.scale * per_unit * f64::from(pic.px_per_point);
    let shown = json!({"x1": round(conv(a.x), 3), "y1": round(conv(a.y), 3),
        "x2": round(conv(b.x), 3), "y2": round(conv(b.y), 3)});
    Ok((
        ToolOk {
            text: format!(
                "{}: picture {} x {} px showing x {} … {}, y {} … {} {unit} (y grows upwards; {} px per {unit})",
                job.doc,
                pic.width,
                pic.height,
                shown["x1"],
                shown["x2"],
                shown["y1"],
                shown["y2"],
                round(px_per_unit, 4)
            ),
            data: json!({"document": job.doc, "width_px": pic.width, "height_px": pic.height, "shown": shown,
                "units": unit, "px_per_unit": round(px_per_unit, 6)}),
        },
        pic.png,
    ))
}

/// A path inside the project folder as the tools return it: the same text on every system, '/' between the parts (a
/// client joins it to the project folder; Windows accepts '/'). A path outside the folder stays as the system writes it.
fn rel_text(p: &std::path::Path) -> String {
    if p.is_absolute() {
        return p.display().to_string();
    }
    p.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
