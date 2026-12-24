//! `place_off_sheet_connector` (QUEUE Q-400): Place › Off Sheet Connector.

use super::*;

/// One connector as one undo step.
pub(super) fn place_off_sheet_connector(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let doc = sheet_for_edit(app, args)?;
    let Some(name) = tr_ui::place::clip_text(args["name"].as_str().unwrap_or_default()) else {
        return Err(ToolError::new("invalid", "name is empty or contains |"));
    };
    let styles = tr_render::off_sheet::STYLES;
    let style = match args.get("style").filter(|v| !v.is_null()) {
        None => styles[0].0,
        Some(v) => v
            .as_str()
            .and_then(|s| styles.iter().find(|(_, n)| n.eq_ignore_ascii_case(s)))
            .map(|(st, _)| *st)
            .ok_or_else(|| {
                ToolError::new("invalid", format!("style {v} is not known")).hint("Left or Right")
            })?,
    };
    let orientation = (args.get("orientation").and_then(Value::as_u64).unwrap_or(0) / 90 % 4) as u8;
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let ed = p.editor(&doc).ok_or_else(|| failed("sheet not loaded"))?;
    let at = sheet_point(&ed.sheet, &args["at"], "at")?;
    let id = tr_ui::place::off_sheet_connector(ed, at, &name, style, orientation);
    placed(app, &doc, id, &format!("Off Sheet Connector {name}"))
}
