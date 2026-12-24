//! Edit › Origin (QUEUE Q-395): the relative origin of the board, the point all shown and exported coordinates count
//! from. Set takes the next click on the board, Reset goes back to the absolute origin. Nothing on the board moves.

use crate::{project, Tool, TracetiumApp};
use tr_edit::BoardEditor;
use tr_model::units::file_len;
use tr_model::{Board, Point};

/// `p` as the user reads it: counted from the relative origin.
pub(crate) fn shown(board: &Board, p: Point) -> Point {
    p - board.origin()
}

fn mm_text(p: Point) -> String {
    format!(
        "({}, {})",
        tr_model::grid::format_length(p.x, true),
        tr_model::grid::format_length(p.y, true)
    )
}

/// Move the origin to `at` (one undo step); the line for Messages, `None` when it is there already.
pub(crate) fn set_origin(ed: &mut BoardEditor, at: Point, label: &str) -> Option<String> {
    let at = Point::new(file_len(at.x), file_len(at.y));
    if ed.board.origin() == at {
        return None;
    }
    ed.edit_with(label, |b| {
        b.origin(at);
    });
    Some(if at == Point::ORIGIN {
        format!("{label}: coordinates count from the absolute origin again")
    } else {
        format!(
            "{label}: coordinates count from this point, {} from the absolute origin",
            mm_text(at)
        )
    })
}

impl TracetiumApp {
    /// Why Edit › Origin is not available for the document in front.
    fn origin_blocked(&self) -> Option<&'static str> {
        let doc = match (&self.active_doc, &self.active_board) {
            (Some(d), Some(b)) if d == b => d,
            _ => return Some("Open a board document – the origin belongs to a board."),
        };
        if project::footprint_key(doc).is_some() {
            return Some("A footprint has its reference point as the origin.");
        }
        crate::kicad::is_kicad_document(doc)
            .then_some("The origin of a KiCad board is not read or saved by this version.")
    }

    /// Edit › Origin › Set / Reset.
    pub(crate) fn origin_menu(&mut self, ui: &mut egui::Ui) {
        let blocked = self.origin_blocked();
        ui.add_enabled_ui(blocked.is_none(), |ui| {
            let menu = ui.menu_button("Origin", |ui| {
                if ui
                    .button("Set")
                    .on_hover_text(
                        "Click a point on the board: coordinates count from it. Nothing moves.",
                    )
                    .clicked()
                {
                    self.tool = Some(Tool::BoardOrigin);
                    ui.close();
                }
                let editor = self
                    .active_doc
                    .as_ref()
                    .and_then(|d| self.project.as_mut()?.board_editor(d));
                let moved = editor
                    .as_ref()
                    .is_some_and(|ed| ed.board.origin() != Point::ORIGIN);
                if ui
                    .add_enabled(moved, egui::Button::new("Reset"))
                    .on_hover_text("Count coordinates from the absolute origin again.")
                    .on_disabled_hover_text("The origin is at the absolute origin.")
                    .clicked()
                {
                    let line = editor.and_then(|ed| set_origin(ed, Point::ORIGIN, "Reset Origin"));
                    self.messages.extend(line);
                    ui.close();
                }
            });
            if let Some(why) = blocked {
                menu.response.on_disabled_hover_text(why);
            }
        });
    }
}
