//! The tool `update_footprints` = Tools › Update Footprints From Libraries….
use crate::session::{board_for_edit, ok, ToolError, ToolResult};
use serde_json::{json, Value};
use tr_ui::update_footprints::{title, Group, LABEL};
use tr_ui::TracetiumApp;

fn group(g: &Group) -> Value {
    let differences: Vec<&str> = g.differences.iter().map(|d| title(*d)).collect();
    json!({"footprint": g.footprint, "library": g.library, "parts": g.designators, "differences": differences, "blocked": g.blocked})
}

/// Lists the parts whose library footprint has changed and, without `dry_run`, exchanges them as one undo step.
pub fn update_footprints(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = board_for_edit(app, args)?;
    let invalid = |m: String| ToolError::new("invalid", m);
    if !doc.to_ascii_lowercase().ends_with(".pcbdoc") {
        return Err(invalid(format!(
            "{doc}: only the parts of a .PcbDoc can be updated"
        )));
    }
    let gone = || invalid(format!("{doc} cannot be read"));
    let mut w = app.compare_footprints(&doc).ok_or_else(gone)?;
    let wanted: Vec<&str> = args["footprints"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if let Some(n) = wanted
        .iter()
        .find(|n| !w.groups.iter().any(|g| g.footprint == **n))
    {
        return Err(
            invalid(format!("no part of {doc} has a changed footprint {n}"))
                .hint("dry_run true lists the changed footprints"),
        );
    }
    if !wanted.is_empty() {
        for g in &mut w.groups {
            g.ticked &= wanted.contains(&g.footprint.as_str());
        }
    }
    let parts: usize = w
        .groups
        .iter()
        .filter(|g| g.ticked)
        .map(|g| g.designators.len())
        .sum();
    let dry = args["dry_run"].as_bool().unwrap_or(false) || parts == 0;
    let text = if dry {
        let s = if parts == 1 { "" } else { "s" };
        format!("{parts} part{s} of {doc} can take a changed library footprint")
    } else {
        let text = app.apply_update_footprints(&w).map_err(invalid)?;
        app.messages.push(text.clone());
        text
    };
    let missing: Vec<Value> = w
        .missing
        .iter()
        .map(|(why, parts)| json!({"parts": parts, "why": why}))
        .collect();
    ok(
        text,
        json!({"document": doc, "updated": if dry { 0 } else { parts }, "same": w.same,
            "changed": w.groups.iter().map(group).collect::<Vec<_>>(), "missing": missing,
            "undo": if dry { Value::Null } else { json!(LABEL) }}),
    )
}
