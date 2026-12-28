//! The tools of a multi-board assembly (`.TrMbd`, QUEUE Q-215 phase 4): `assembly_summary` and `assembly_check`.
//! Both only read: the assembly open in the window as its tab holds it, or a file from the disk for this one call.
//! Messages, the tab's `Last check` line, the undo history and every file stay as they are.

use crate::session::{failed, norm, ok, paged, ToolError, ToolResult};
use serde_json::{json, Value};
use tr_ui::assembly_doc::AssemblyDoc;
use tr_ui::TracetiumApp;

/// The assembly a tool reads: the one open in the window, as it is in its tab, or one read from its file for this
/// call only (nothing opens, nothing is kept).
enum AssemblyView<'a> {
    Open(&'a AssemblyDoc),
    File(Box<AssemblyDoc>),
}

impl AssemblyView<'_> {
    fn doc(&self) -> &AssemblyDoc {
        match self {
            AssemblyView::Open(d) => d,
            AssemblyView::File(d) => d,
        }
    }
    fn is_open(&self) -> bool {
        matches!(self, AssemblyView::Open(_))
    }
}

/// The assembly named by the argument `assembly`: an open one by its path (separators / case aside) or by its
/// file name, else a `.TrMbd` file on the disk. Without the argument: the assembly tab that has the keys, else the
/// only open assembly.
fn assembly_arg<'a>(app: &'a TracetiumApp, args: &Value) -> Result<AssemblyView<'a>, ToolError> {
    let listed = || {
        if app.assembly_docs.is_empty() {
            "no assembly is open in the window; give assembly = the path of a .TrMbd file"
                .to_string()
        } else {
            let open: Vec<&str> = app.assembly_docs.keys().map(String::as_str).collect();
            format!("open assemblies: {}", open.join(", "))
        }
    };
    let name = args
        .get("assembly")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let Some(name) = name else {
        if let Some(d) = app
            .focused_assembly()
            .and_then(|k| app.assembly_docs.get(&k))
        {
            return Ok(AssemblyView::Open(d));
        }
        let mut open = app.assembly_docs.values();
        return match (open.next(), open.next()) {
            (Some(d), None) => Ok(AssemblyView::Open(d)),
            (None, _) => Err(ToolError::new(
                "not_found",
                "No multi-board assembly is open in the window",
            )
            .hint(listed())),
            _ => Err(ToolError::new(
                "invalid",
                "Several assemblies are open – name one with assembly",
            )
            .hint(listed())),
        };
    };
    let want = norm(name);
    if let Some((_, d)) = app.assembly_docs.iter().find(|(k, _)| norm(k) == want) {
        return Ok(AssemblyView::Open(d));
    }
    let named: Vec<&AssemblyDoc> = app
        .assembly_docs
        .values()
        .filter(|d| d.file_name().eq_ignore_ascii_case(name))
        .collect();
    match named.as_slice() {
        [d] => return Ok(AssemblyView::Open(d)),
        [] => {}
        _ => {
            return Err(ToolError::new(
                "invalid",
                format!("Several open assemblies are named {name} – give the path"),
            )
            .hint(listed()))
        }
    }
    let path = std::path::Path::new(name);
    if !tr_ui::assembly_doc::is_assembly_path(name) || !path.is_file() {
        return Err(ToolError::new(
            "not_found",
            format!("No assembly {name:?}: none of that name is open and it is not a .TrMbd file on the disk"),
        )
        .hint(listed()));
    }
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(d) = app.assembly_docs.get(abs.to_string_lossy().as_ref()) {
        return Ok(AssemblyView::Open(d));
    }
    AssemblyDoc::open(&abs)
        .map(|d| AssemblyView::File(Box::new(d)))
        .map_err(failed)
}

pub(crate) fn assembly_summary(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let view = assembly_arg(app, args)?;
    let d = view.doc();
    let asm = d.assembly();
    let boards: Vec<Value> = d
        .rows()
        .into_iter()
        .filter_map(|id| asm.board(id))
        .map(|b| {
            json!({
                "id": b.id().to_string(),
                "designator": b.designator,
                "project": b.project,
                "board": b.board,
                "side_up": b.side_up.as_str(),
                "origin_mm": b.transform.origin.map(tr_model::units::to_mm),
                "rotation": b.transform.rotation.map(|row| {
                    row.map(|v| v as f64 / tr_model::assembly::ROTATION_ONE as f64)
                }),
                "rotation_deg": b.transform.angles(),
                "status": d.status(b.id()).text(),
                "read": d.board_read(b.id()).is_ok(),
            })
        })
        .collect();
    let connectors: Vec<Value> = d
        .connector_rows()
        .into_iter()
        .filter_map(|id| asm.connector(id))
        .map(|c| {
            json!({
                "id": c.id().to_string(),
                "name": d.ed.end_name(c.id()),
                "board": asm.board(c.board()).map(|b| b.designator.clone()),
                "designator": c.designator,
                "source_key": c.source_key,
                "pins": c.pins(),
                "status": d.connector_status(c.id()).text(),
            })
        })
        .collect();
    let connections: Vec<Value> = d
        .connection_rows()
        .into_iter()
        .filter_map(|id| asm.connection(id))
        .map(|n| {
            json!({
                "id": n.id().to_string(),
                "name": d.ed.connection_name(n),
                "kind": n.kind().as_str(),
                "a": d.ed.end_name(n.a()),
                "b": n.b().map(|b| d.ed.end_name(b)),
                "pin_map": n.pin_map().iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
            })
        })
        .collect();
    let not_read = boards.iter().filter(|b| b["read"] == false).count();
    let text = format!(
        "Assembly {}: {} boards{}, {} connectors, {} connections{}",
        d.file_name(),
        boards.len(),
        if not_read == 0 {
            String::new()
        } else {
            format!(" ({not_read} not read)")
        },
        connectors.len(),
        connections.len(),
        if view.is_open() {
            ""
        } else {
            " – read from the file, not open in the window"
        },
    );
    ok(
        text,
        json!({
            "assembly": d.path.display().to_string(),
            "name": asm.name,
            "open": view.is_open(),
            "modified": d.is_dirty(),
            "harness_libraries": asm.harness_libraries(),
            "boards": boards,
            "connectors": connectors,
            "connections": connections,
        }),
    )
}

/// The row of the assembly a finding points at, by ID and by the name the tables show.
fn finding_target_json(d: &AssemblyDoc, target: &tr_model::assembly_check::Target) -> Value {
    use tr_model::assembly_check::Target;
    let asm = d.assembly();
    let connection_name =
        |id: &tr_model::our_id::OurId| asm.connection(*id).map(|n| d.ed.connection_name(n));
    match target {
        Target::Board(id) => json!({"board": id.to_string(),
            "name": asm.board(*id).map(|b| b.designator.clone())}),
        Target::Connector(id) => json!({"connector": id.to_string(), "name": d.ed.end_name(*id)}),
        Target::Connection(id) => {
            json!({"connection": id.to_string(), "name": connection_name(id)})
        }
        Target::Pair { connection, a, b } => json!({"connection": connection.to_string(),
            "name": connection_name(connection), "pair": [a, b]}),
        Target::SystemNet(name) => json!({"system_net": name}),
        Target::Harness(id) => json!({"harness": id.to_string(),
            "name": asm.harness(*id).map(|h| h.designator.clone())}),
        Target::Wire { harness, wire } => json!({"harness": harness.to_string(),
            "name": asm.harness(*harness).map(|h| h.designator.clone()), "wire": wire.to_string()}),
    }
}

pub(crate) fn assembly_check(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    use tr_model::assembly_check::Severity;
    let view = assembly_arg(app, args)?;
    let d = view.doc();
    let report = d.report();
    let count = |s: Severity| report.findings.iter().filter(|f| f.severity == s).count();
    let (errors, warnings, infos) = (
        count(Severity::Error),
        count(Severity::Warning),
        count(Severity::Info),
    );
    let findings: Vec<Value> = report
        .findings
        .iter()
        .map(|f| {
            json!({
                "kind": f.kind.key(),
                "severity": f.severity.text(),
                "text": f.text,
                "target": finding_target_json(d, &f.target),
            })
        })
        .collect();
    let (total, shown) = paged(findings, args);
    let system_nets: Vec<Value> = report
        .system_nets
        .iter()
        .map(|n| json!({"name": n.name, "members": n.members}))
        .collect();
    let summary = d.check_headline(&report);
    let text = format!(
        "{summary}{}",
        if view.is_open() {
            " (the assembly as it is in its tab, its boards as read last)"
        } else {
            " (read from the file, not open in the window)"
        }
    );
    ok(
        text,
        json!({
            "assembly": d.path.display().to_string(),
            "open": view.is_open(),
            "summary": summary,
            "errors": errors,
            "warnings": warnings,
            "infos": infos,
            "total": total,
            "findings": shown,
            "system_nets": system_nets,
        }),
    )
}
