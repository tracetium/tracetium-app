//! The `set_parameter` tool (Properties › Parameters of a part), moved out of session.rs (code_guidelines G23).

use super::*;

/// Properties › Parameters of a part: add a parameter, change its value / Visible box, or remove it.
pub(super) fn set_parameter(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let remove = args.get("remove").and_then(Value::as_bool).unwrap_or(false);
    let value = args.get("value").and_then(Value::as_str);
    let visible = args.get("visible").and_then(Value::as_bool);
    let name = tr_ui::place::clip_text(args["name"].as_str().unwrap_or_default())
        .ok_or_else(|| ToolError::new("invalid", "name is empty or contains |"))?;
    if name.eq_ignore_ascii_case("designator") {
        return Err(
            ToolError::new("invalid", "The designator is not a parameter")
                .hint("set_text with the part's id changes the designator"),
        );
    }
    if remove && (value.is_some() || visible.is_some()) {
        return Err(ToolError::new(
            "invalid",
            "remove comes alone: no value and no visible with it",
        ));
    }
    if value.is_some_and(|v| v.contains(['|', '\r', '\n'])) {
        return Err(ToolError::new(
            "invalid",
            "value contains | or a line break",
        ));
    }
    let comment = name.eq_ignore_ascii_case("Comment");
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
                "Object {} is a {} – parameters are set on a part (kind Component)",
                part.0,
                sch_kind(o.kind)
            ),
        )
        .hint("get_sheet with kinds [\"Component\"] or list_parts gives the ids of the parts"));
    }
    let existing = ed
        .sheet
        .children(part)
        .find(|c| c.kind == SchKind::Parameter && c.name.eq_ignore_ascii_case(&name))
        .map(|c| (c.id, c.name.clone(), c.text.clone(), !c.hidden));
    let fields = |sheet: &Sheet| -> String {
        sheet
            .children(part)
            .filter(|c| c.kind == SchKind::Parameter)
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (action, id, before): (&str, tr_model::sch::SchId, Value);
    let label: String;
    match existing {
        Some((pid, _, _, _)) if remove => {
            if comment {
                return Err(ToolError::new(
                    "invalid",
                    "The Comment of a part is not removed (Properties has no delete button for it)",
                )
                .hint("set value \"\" to empty it"));
            }
            if !tr_ui::place::remove_parameter(ed, pid) {
                return Err(failed("the parameter was not removed"));
            }
            (action, id, before) = ("removed", pid, Value::Null);
            label = "Remove Parameter".to_string();
        }
        Some((pid, _, old, was_visible)) => {
            if let Some(p) = ed.sheet.get(pid).filter(|p| p.value_locked()) {
                if value.is_some() {
                    return Err(ToolError::new("invalid", tr_ui::place::locked_reason(p)));
                }
            }
            let Some(l) = tr_ui::place::change_parameter(ed, pid, value, visible) else {
                return Err(ToolError::new(
                    "invalid",
                    format!(
                        "The parameter {name} already is {old:?}, {} – nothing changed",
                        if was_visible { "visible" } else { "hidden" }
                    ),
                ));
            };
            (action, id) = ("changed", pid);
            before = json!({"value": old, "visible": was_visible});
            label = l;
        }
        None if remove => {
            return Err(ToolError::new(
                "not_found",
                format!("The part {} has no parameter {name:?}", part.0),
            )
            .hint(format!("parameters: {}", fields(&ed.sheet))));
        }
        None => {
            let pid = tr_ui::place::add_parameter(
                ed,
                part,
                &name,
                value.unwrap_or_default(),
                visible.unwrap_or(false),
            )
            .ok_or_else(|| failed("the parameter was not added"))?;
            (action, id, before) = ("added", pid, Value::Null);
            label = "Add Parameter".to_string();
        }
    }
    let designator = ed
        .sheet
        .children(part)
        .find(|c| c.kind == SchKind::Designator)
        .map(|d| d.text.clone())
        .unwrap_or_default();
    let now = ed
        .sheet
        .get(id)
        .filter(|_| action != "removed")
        .map(|c| (c.name.clone(), c.text.clone(), !c.hidden));
    let parameters = part_parameters(&ed.sheet, part);
    let mut text = match &now {
        Some((n, v, vis)) => format!(
            "{doc}: {designator} parameter {n} = {v:?} ({}) {action} (undo: {label})",
            if *vis { "visible" } else { "hidden" }
        ),
        None => format!("{doc}: {designator} parameter {name} removed (undo: {label})"),
    };
    let mut data = json!({"document": doc, "part": part.0, "designator": designator, "action": action,
        "id": id.0, "name": now.as_ref().map_or(name.clone(), |n| n.0.clone()),
        "value": now.as_ref().map(|n| n.1.clone()), "visible": now.as_ref().map(|n| n.2),
        "before": before, "parameters": parameters, "undo": label, "modified": [doc]});
    if name.eq_ignore_ascii_case("ClassName") {
        // what the compiled design makes of it: the component classes that now name this part
        let classes: Vec<String> = p
            .compiled_netlist()
            .0
            .classes
            .component_classes
            .iter()
            .filter(|c| c.members.contains(&designator))
            .map(|c| c.name.clone())
            .collect();
        text.push_str(&format!(
            "; component classes of {designator} in the design: {}",
            if classes.is_empty() {
                "none".to_string()
            } else {
                classes.join(", ")
            }
        ));
        data["component_classes"] = json!(classes);
    }
    ok(text, data)
}
