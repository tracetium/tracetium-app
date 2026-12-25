//! Assembly › Put on Connected Board: the selected board of an assembly goes where its connectors plug into the
//! connectors of the board it is connected to (the geometry: [`tr_model::assembly_mate`]).
//!
//! * The command, its item in the right-click menu of the 3D view, and in Properties › Placement one button for each
//!   board the selected one is connected to (`Put on MB1`). The menus take the board with the most joined pins.
//! * One undo step `Put MB2 on MB1`. The other board stays where it is.
//! * The outcome is one line under the buttons and in Messages: which connectors are on each other and the distance
//!   between the boards, which is the height of the taller connector – a guess the user can correct in Z – or why
//!   the board was not moved (a cable, a mirrored pin map, a board that is not read).

use crate::assembly_doc::AssemblyDoc;
use tr_model::assembly_mate;
use tr_model::our_id::OurId;
use tr_model::units::to_mm;

/// What the last Put on … of a tab said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub board: OurId,
    pub text: String,
    pub refused: bool,
    /// The revision the text is about: gone with the next edit or undo.
    revision: u64,
}

/// A length in mm with at most two decimals, without trailing zeros.
fn mm_text(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl AssemblyDoc {
    /// The boards the selected one can be put on: (board entry, designator), the most joined pins first.
    pub fn mate_targets(&self) -> Vec<(OurId, String)> {
        let asm = self.assembly();
        self.selected
            .map(|id| assembly_mate::mates_of(asm, id))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| Some((id, asm.board(id)?.designator.clone())))
            .collect()
    }

    /// Puts the selected board on `other` – `None` = the one with the most joined pins – as one undo step. The line
    /// for Messages; `Err` = the board was not moved, and why.
    pub fn put_on(&mut self, other: Option<OurId>) -> Result<String, String> {
        let Some(moved) = self.selected else {
            return Err("Select a board first".to_string());
        };
        let name = |d: &AssemblyDoc, id: OurId| {
            d.assembly()
                .board(id)
                .map(|b| b.designator.clone())
                .unwrap_or_default()
        };
        let m = name(self, moved);
        let done = other
            .or_else(|| self.mate_targets().first().map(|t| t.0))
            .ok_or_else(|| format!("{m} is not connected to another board"))
            .and_then(|other| {
                let o = name(self, other);
                let to = assembly_mate::mate(self.assembly(), self.readings(), moved, other)?;
                self.placement_refused = None;
                self.ed
                    .put_board_on(moved, &o, to.transform)
                    .map_err(|e| e.message)?;
                let on: Vec<String> = to
                    .connectors
                    .iter()
                    .map(|(a, b)| {
                        format!("{} on {}", self.ed.end_name(*a), self.ed.end_name(*b))
                    })
                    .collect();
                let missed: String = to
                    .missed
                    .iter()
                    .map(|ends| (ends, "do not lie over each other"))
                    .chain(to.gone.iter().map(|ends| {
                        let why = "were not looked at, a connector is not on its board – Reload Boards";
                        (ends, why)
                    }))
                    .map(|((a, b), why)| {
                        format!(" {} and {} {why}.", self.ed.end_name(*a), self.ed.end_name(*b))
                    })
                    .collect();
                let gap = mm_text(to_mm(to.gap));
                Ok(format!(
                    "{m} is on {o}: {}.{missed} The boards are {gap} mm apart – {}. Correct it in Placement, Z",
                    on.join(", "),
                    if to.gap_known {
                        "the height of the taller connector"
                    } else {
                        "a guess, the boards give no height of the connectors"
                    }
                ))
            })
            .map_err(|why| format!("{m} was not moved: {why}"));
        self.mate_note = Some(Note {
            board: moved,
            text: done.clone().unwrap_or_else(|e| e),
            refused: done.is_err(),
            revision: self.ed.revision(),
        });
        done
    }

    /// The outcome of the last Put on … while nothing changed since and its board is selected.
    pub fn mate_note(&self) -> Option<&Note> {
        self.mate_note
            .as_ref()
            .filter(|n| n.revision == self.ed.revision() && self.selected == Some(n.board))
    }
}

/// The buttons `Put on <board>` of Properties › Placement and the line under them. Returns the board clicked.
pub(crate) fn buttons(ui: &mut egui::Ui, doc: &AssemblyDoc) -> Option<OurId> {
    let targets = doc.mate_targets();
    if targets.is_empty() {
        return None;
    }
    let mut clicked = None;
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (id, name) in targets {
            if ui
                .button(format!("Put on {name}"))
                .on_hover_text(format!(
                    "Move and turn this board so that its connectors plug into the ones of {name} (one undo step)"
                ))
                .clicked()
            {
                clicked = Some(id);
            }
        }
    });
    if let Some(n) = doc.mate_note() {
        if n.refused {
            ui.colored_label(ui.visuals().error_fg_color, &n.text);
        } else {
            ui.label(&n.text);
        }
    }
    clicked
}

impl crate::TracetiumApp {
    /// Assembly › Put on Connected Board on the selected board of assembly `key`.
    pub fn assembly_put_on(&mut self, key: &str) {
        let Some(doc) = self.assembly_docs.get_mut(key) else {
            return;
        };
        let line = match doc.put_on(None) {
            Ok(line) => line,
            Err(why) => format!("[Warning] {why}"),
        };
        self.messages.push(line);
    }
}
