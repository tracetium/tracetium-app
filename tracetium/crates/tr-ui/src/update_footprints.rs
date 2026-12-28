//! Tools › Update Footprints From Libraries…: the parts of the board in front whose footprint is not the one of its
//! library any more – a new 3D model, moved pads, another line –, listed by footprint. The user ticks what to take;
//! Update is ONE undo step. The comparison and the exchange are [`tr_conn::footprint_update`].
//!
//! OUR choices, not compared with the reference tool: a part keeps its place, side, turn, strings and nets; settings of
//! single pads on the board (masks, own clearance) go with the old footprint. Masks are compared, the clearance is not.
use crate::{tab_name, TracetiumApp};
use std::collections::BTreeMap;
use tr_conn::footprint_update::{self, Comparison, FootprintPart};
use tr_model::ComponentId;

/// Title of the window and undo label.
pub const LABEL: &str = "Update Footprints From Libraries";
const NO_BOARD: &str = "Open a board first.";
const KICAD: &str = "Not possible in a KiCad project yet.";

/// The parts of one footprint with the same differences.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub footprint: String,
    /// The library file the footprint was found in.
    pub library: String,
    pub designators: Vec<String>,
    components: Vec<ComponentId>,
    pub differences: Vec<FootprintPart>,
    pub blocked: Option<String>,
    pub ticked: bool,
}

/// The open window.
#[derive(Debug, Clone)]
pub struct FootprintUpdate {
    /// The board it was opened for.
    pub doc: String,
    /// The revision of the board the list was made for.
    revision: u64,
    pub groups: Vec<Group>,
    pub same: usize,
    pub missing: BTreeMap<String, Vec<String>>,
}

/// What a difference is called in the list.
pub fn title(p: FootprintPart) -> &'static str {
    match p {
        FootprintPart::Pads => "pads",
        FootprintPart::Masks => "pad masks",
        FootprintPart::Vias => "vias",
        FootprintPart::Drawing => "drawing",
        FootprintPart::Model => "3D model",
    }
}

fn groups(c: &Comparison) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for o in &c.outdated {
        let found = out.iter_mut().find(|g| {
            (&g.footprint, &g.library) == (&o.footprint, &o.library)
                && g.differences == o.differences
                && g.blocked == o.blocked
        });
        match found {
            Some(g) => {
                g.designators.push(o.designator.clone());
                g.components.push(o.component);
            }
            None => out.push(Group {
                footprint: o.footprint.clone(),
                library: o.library.clone(),
                designators: vec![o.designator.clone()],
                components: vec![o.component],
                differences: o.differences.clone(),
                blocked: o.blocked.clone(),
                ticked: o.blocked.is_none(),
            }),
        }
    }
    for g in &mut out {
        g.designators
            .sort_by(|a, b| tr_out::assembly::natural_cmp(a, b));
    }
    out.sort_by(|a, b| tr_out::assembly::natural_cmp(&a.footprint, &b.footprint));
    out
}

fn parts(n: usize) -> String {
    match n {
        1 => "1 part".into(),
        n => format!("{n} parts"),
    }
}

/// The first designators and how many more.
fn few(names: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut text = names[..names.len().min(SHOWN)].join(", ");
    if names.len() > SHOWN {
        text += &format!(" and {} more", names.len() - SHOWN);
    }
    text
}

impl TracetiumApp {
    /// Why the command cannot be used now.
    fn update_footprints_reason(&self) -> Option<&'static str> {
        let Some(p) = self.project.as_ref() else {
            return Some(NO_BOARD);
        };
        let board = self.active_board.as_ref();
        if !board.is_some_and(|d| d.to_ascii_lowercase().ends_with(".pcbdoc")) {
            return Some(if p.is_kicad() { KICAD } else { NO_BOARD });
        }
        None
    }

    /// The Tools menu item.
    pub(crate) fn update_footprints_menu(&mut self, ui: &mut egui::Ui) {
        let why = self.update_footprints_reason();
        let b = ui
            .add_enabled(why.is_none(), egui::Button::new(format!("{LABEL}…")))
            .on_hover_text(
                "Lists the parts of the board whose library footprint has changed, to take the new one.",
            )
            .on_disabled_hover_text(why.unwrap_or_default());
        if b.clicked() {
            if let Some(doc) = self.active_board.clone() {
                self.open_update_footprints(&doc);
            }
            ui.close();
        }
    }

    /// Tools › Update Footprints From Libraries…: compares the parts of the board `doc` and shows the list.
    pub fn open_update_footprints(&mut self, doc: &str) {
        self.footprint_update = self.compare_footprints(doc);
    }

    /// The parts of the board `doc` against their libraries; every one that can be exchanged is ticked. `None`: there
    /// is no such board.
    pub fn compare_footprints(&mut self, doc: &str) -> Option<FootprintUpdate> {
        let src = self.library_footprints(doc)?;
        let ed = self.project.as_mut()?.board_editor(doc)?;
        let c = footprint_update::compare(&ed.board, &src);
        Some(FootprintUpdate {
            doc: doc.to_string(),
            revision: ed.revision,
            groups: groups(&c),
            same: c.same,
            missing: c.missing,
        })
    }

    /// Update: the ticked groups get the footprints of their libraries, one undo step. The line for Messages, or why
    /// nothing was changed.
    pub fn apply_update_footprints(&mut self, w: &FootprintUpdate) -> Result<String, String> {
        let gone = || format!("{} is not open any more", w.doc);
        let src = self.library_footprints(&w.doc).ok_or_else(gone)?;
        if let Some(why) = &src.removal_refusal {
            return Err(format!("the board file cannot take it: {why}"));
        }
        let ids: Vec<ComponentId> = w
            .groups
            .iter()
            .filter(|g| g.ticked && g.blocked.is_none())
            .flat_map(|g| g.components.iter().copied())
            .collect();
        if ids.is_empty() {
            return Err("nothing is ticked".into());
        }
        let p = self.project.as_mut().ok_or_else(gone)?;
        let ed = p.board_editor(&w.doc).ok_or_else(gone)?;
        if ed.revision != w.revision {
            return Err(
                "the board has changed since the list was made – open the list again".into(),
            );
        }
        let new = ed.edit_with(LABEL, |b| {
            let new = footprint_update::update(b, &ids, &src);
            for id in &new {
                // a turned part lies between the units of the file, which the save refuses
                tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, *id);
            }
            new
        });
        // the old parts are gone: what was selected of them is not there any more
        p.board_selection.remove(&w.doc);
        p.board_dim_selection.remove(&w.doc);
        Ok(format!(
            "{LABEL}: {} updated in {}",
            parts(new.len()),
            tab_name(&w.doc)
        ))
    }

    /// The footprints of the project's libraries alone: a part of the board is no source here.
    fn library_footprints(&mut self, doc: &str) -> Option<crate::eco::EcoFootprints> {
        let mut src = self.eco_footprints(doc)?;
        src.forget_board();
        Some(src)
    }

    /// The window of Tools › Update Footprints From Libraries….
    pub(crate) fn update_footprints_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.footprint_update.take() else {
            return;
        };
        let (mut open, mut update, mut close) = (true, false, false);
        let dlg = crate::dialog_window(ui.ctx(), LABEL)
            .open(&mut open)
            .collapsible(false)
            .default_width(560.0)
            .default_pos(egui::pos2(300.0, 120.0))
            .show(ui.ctx(), |ui| {
                ui.label(format!(
                    "{}: {} as in the libraries",
                    tab_name(&w.doc),
                    parts(w.same)
                ));
                if w.groups.is_empty() {
                    ui.strong("No footprint has changed in the libraries.");
                }
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for g in &mut w.groups {
                            let what: Vec<&str> =
                                g.differences.iter().map(|d| title(*d)).collect();
                            let text = format!(
                                "{} ({}) – new {} – {}",
                                g.footprint,
                                g.library,
                                what.join(", "),
                                few(&g.designators)
                            );
                            ui.add_enabled(
                                g.blocked.is_none(),
                                egui::Checkbox::new(&mut g.ticked, text),
                            )
                            .on_hover_text(g.designators.join(", "))
                            .on_disabled_hover_text(g.blocked.as_deref().unwrap_or_default());
                            if let Some(why) = &g.blocked {
                                ui.weak(format!("Not possible: {why}."));
                            }
                        }
                        if !w.missing.is_empty() {
                            ui.separator();
                            ui.label("Not compared:");
                        }
                        for (why, names) in &w.missing {
                            ui.weak(format!("{} – {why}", few(names)));
                        }
                    });
                ui.weak(
                    "A part keeps its place, side, designator and nets. Masks and clearances set on single pads of the board are replaced by those of the library.",
                );
                ui.add_space(4.0);
                let n: usize = w
                    .groups
                    .iter()
                    .filter(|g| g.ticked)
                    .map(|g| g.designators.len())
                    .sum();
                ui.horizontal(|ui| {
                    let label = match n {
                        0 => "Update".to_string(),
                        n => format!("Update {}", parts(n)),
                    };
                    update = ui
                        .add_enabled(n > 0, egui::Button::new(label))
                        .on_hover_text("One undo step")
                        .on_disabled_hover_text("Nothing is ticked")
                        .clicked();
                    close = ui.button("Close").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if update {
            match self.apply_update_footprints(&w) {
                Ok(m) => self.messages.push(m),
                Err(e) => self.messages.push(format!("{LABEL}: not changed – {e}")),
            }
            return;
        }
        if open && !close {
            self.footprint_update = Some(w);
        }
    }
}
