//! The tool `move_objects`: objects of a sheet or a board by an offset, in its own module (code_guidelines G23).

use super::*;

pub(super) fn move_objects(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let (doc, kind) = doc_for_edit(app, args)?;
    let ids = id_list(args);
    let (dx, dy) = (
        args["dx"].as_f64().unwrap_or_default(),
        args["dy"].as_f64().unwrap_or_default(),
    );
    let auto = !app.board_defaults.no_auto_repour;
    let mut followed = pour_follow::Followed::default();
    let p = app.project.as_mut().ok_or_else(no_project)?;
    let (left, unit, undo) = if kind == DocKind::Schematic {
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
            Vec::new(),
            "mil",
            ed.undo_label().unwrap_or_default().to_string(),
        )
    } else {
        let Some(Ok(lb)) = p.boards.get_mut(&doc) else {
            return Err(failed("board not loaded"));
        };
        let bids = board_ids(lb.board(), &ids)?;
        let locked = lb.ed.locked_objects(&bids);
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
        // a pad of a component stays in its footprint unless the component moves too, a free 3D body always
        let left: Vec<u64> = lb.ed.left_behind(&bids).iter().map(|id| id.0).collect();
        if left.len() == bids.len() {
            return Err(ToolError::new(
                "invalid",
                "nothing moved – a pad of a component moves only with its component, a free 3D body cannot be moved yet",
            )
            .hint("move the component: get_board, part \"components\", lists their ids"));
        }
        followed = pour_follow::move_on_board(lb, auto, &bids, delta);
        let undo = lb.ed.undo_label().unwrap_or_default().to_string();
        (left, "mm", undo)
    };
    let moved: Vec<u64> = ids.iter().copied().filter(|i| !left.contains(i)).collect();
    let mut text = format!(
        "{doc}: moved {} object(s) by ({dx}, {dy}) {unit} (undo: {undo})",
        moved.len()
    );
    if !left.is_empty() {
        text.push_str(&format!(
            "; not moved: {} object(s) – pads of components move only with the component, free 3D bodies not yet",
            left.len()
        ));
    }
    let mut r = ok(
        text,
        json!({"document": doc, "moved": moved, "not_moved": left, "by": [dx, dy], "units": unit, "undo": undo, "modified": [doc]}),
    )?;
    followed.add_to(&mut r);
    Ok(r)
}
