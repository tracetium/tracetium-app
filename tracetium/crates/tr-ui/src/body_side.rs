//! Tools › Component Placement › 3D Bodies to Component Side… (Q-493): 3D bodies that the board file puts on the other
//! side of the board than their component go to the side of the component, as ONE undo step.
//!
//! RefEDA draws such a body on the wrong side and does not repair it (measured); boards saved by an earlier version of
//! Tracetium have it on the bottom side. A body may stand there on purpose, so the window lists the components and
//! the user decides. Only the side in the file changes: this program always draws a body on the side of its component.

use tr_model::{Board, BoardBuilder, ComponentId, Point};

pub const MENU: &str = "3D Bodies to Component Side…";
const TITLE: &str = "3D Bodies to Component Side";

/// State of the open window.
#[derive(Debug, Clone, Default)]
pub struct BodySide {
    /// The board document.
    pub doc: String,
    pub rows: Vec<Row>,
}

/// A component of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: ComponentId,
    /// Its designator and side as shown.
    pub name: String,
    pub at: Point,
    /// Its bodies are to change.
    pub on: bool,
}

/// The components with a body on the other side, by designator, all ticked.
fn found(board: &Board) -> Vec<Row> {
    let ids: std::collections::BTreeSet<_> = (board.bodies().iter())
        .filter(|x| x.on_other_side())
        .filter_map(|x| x.component)
        .collect();
    let mut rows: Vec<_> = (ids.into_iter())
        .filter_map(|id| board.component(id))
        .map(|c| {
            let side = match c.side {
                tr_model::Side::Top => "top",
                tr_model::Side::Bottom => "bottom",
            };
            Row {
                id: c.id,
                name: format!("{} ({side} side)", c.designator),
                at: c.position,
                on: true,
            }
        })
        .collect();
    rows.sort_by(|a, b| tr_conn::natural(&a.name, &b.name));
    rows
}

/// The rows of the board as it is now with the ticks of the rows shown before. Saving reads the board again and
/// gives its components new ids, so a component is known by its designator and place, or by a designator that only one
/// has. A component not shown before is not ticked: nobody has seen it.
fn refreshed(board: &Board, shown: &[Row]) -> Vec<Row> {
    let mut rows = found(board);
    let single = |rows: &[Row], name: &str| rows.iter().filter(|r| r.name == name).count() == 1;
    let on: Vec<bool> = (rows.iter())
        .map(|r| {
            let same = (shown.iter()).find(|s| s.name == r.name && s.at == r.at);
            let named = || {
                let only = single(&rows, &r.name) && single(shown, &r.name);
                shown.iter().find(|s| only && s.name == r.name)
            };
            same.or_else(named).is_some_and(|s| s.on)
        })
        .collect();
    for (r, on) in rows.iter_mut().zip(on) {
        r.on = on;
    }
    rows
}

/// Puts the bodies of the components `ids` on the side of their component; returns how many bodies changed.
fn put_right(b: &mut BoardBuilder, ids: &[ComponentId]) -> usize {
    let wrong: Vec<_> = (b.board().bodies().iter())
        .filter(|x| x.on_other_side() && x.component.is_some_and(|c| ids.contains(&c)))
        .map(|x| x.id)
        .collect();
    for id in &wrong {
        if let Some(x) = b.body_mut(*id) {
            x.projection = Some(x.side);
        }
    }
    wrong.len()
}

/// "1 component", "2 components".
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl crate::TracetiumApp {
    /// The board in front and what the command would change, or why it is not possible now.
    fn body_side_rows(&self) -> Result<BodySide, &'static str> {
        const NO_BOARD: &str = "Open a board first";
        let p = self.project.as_ref().ok_or(NO_BOARD)?;
        let doc = (self.active_board.as_ref())
            .filter(|b| self.active_doc.as_ref() == Some(*b))
            .ok_or(NO_BOARD)?;
        let Some(Ok(lb)) = p.boards.get(doc) else {
            return Err(NO_BOARD);
        };
        let rows = found(&lb.ed.board);
        if rows.is_empty() {
            return Err("Every 3D body is on the side of its component");
        }
        let doc = doc.clone();
        Ok(BodySide { doc, rows })
    }

    /// Tools › Component Placement › 3D Bodies to Component Side…: the menu entry.
    pub(crate) fn body_side_menu_item(&mut self, ui: &mut egui::Ui) {
        let rows = self.body_side_rows();
        let r = ui
            .add_enabled(rows.is_ok(), egui::Button::new(MENU))
            .on_hover_text(
                "Lists the components whose 3D body the board file puts on the other side of the board, and changes the ones you leave ticked",
            )
            .on_disabled_hover_text(rows.as_ref().err().copied().unwrap_or_default());
        if r.clicked() {
            self.body_side = rows.ok();
            ui.close();
        }
    }

    /// The window, while it is open.
    pub(crate) fn body_side_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.body_side.take() else {
            return;
        };
        // the board may have changed or been read again since the last frame
        let board = self.project.as_ref().and_then(|p| p.boards.get(&w.doc));
        let Some(Ok(lb)) = board else {
            return;
        };
        w.rows = refreshed(&lb.ed.board, &w.rows);
        if w.rows.is_empty() {
            return;
        }
        let (mut open, mut cancel, mut change) = (true, false, false);
        let dlg = crate::dialog_window(ui.ctx(), TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.set_max_width(460.0);
                let n = count(w.rows.len(), "component has a 3D body", "components have 3D bodies");
                ui.label(format!(
                    "{n} that {} puts on the other side of the board. Other tools show and check them there.",
                    w.doc
                ));
                ui.label("Boards saved by an earlier version have this fault. Untick a component whose body stands there on purpose.");
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for r in &mut w.rows {
                        ui.checkbox(&mut r.on, r.name.as_str());
                    }
                });
                ui.horizontal(|ui| {
                    let any = w.rows.iter().any(|r| r.on);
                    change = ui
                        .add_enabled(any, egui::Button::new("Change Side"))
                        .on_disabled_hover_text("Tick a component first")
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if change {
            let ids: Vec<_> = w.rows.iter().filter(|r| r.on).map(|r| r.id).collect();
            self.bodies_to_component_side(&w.doc, &ids);
        } else if open && !cancel {
            self.body_side = Some(w);
        }
    }

    /// Changes the bodies of the components `ids` on the board `doc` as one undo step and says so in Messages.
    pub fn bodies_to_component_side(&mut self, doc: &str, ids: &[ComponentId]) {
        let p = self.project.as_mut();
        let Some(Ok(lb)) = p.and_then(|p| p.boards.get_mut(doc)) else {
            return;
        };
        let still = (lb.ed.board.bodies().iter())
            .any(|x| x.on_other_side() && x.component.is_some_and(|c| ids.contains(&c)));
        let n = if still {
            lb.ed.edit_with(TITLE, |b| put_right(b, ids))
        } else {
            0
        };
        self.messages.push(match n {
            0 => format!("{TITLE}: nothing to change on {doc}"),
            n => format!(
                "{TITLE}: {} changed on {doc} – save the board to write it to the file",
                count(n, "3D body", "3D bodies")
            ),
        });
    }
}
