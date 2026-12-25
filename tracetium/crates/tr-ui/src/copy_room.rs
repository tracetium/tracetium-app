//! Design › Copy Room Layout… (QUEUE Q-510): the layout of one channel of a design is copied onto its other channels.
//!
//! The window lists for every target which parts are paired with a part of the source, which have no counterpart and
//! which are locked, before anything changes. Copy arranges the targets, their tracks, vias and texts as ONE undo step.
//! What belongs together and what changes is decided in [`plan`]. Pours are not poured: the ones near a change are
//! listed as modified (Tools › Polygon Pours › Repour Modified).
//!
//! UNVERIFIED: how the reference tool chooses the place of a target, and what it does with routing that is there.

pub mod plan;
mod present;

use crate::project::footprint_key;
use crate::TracetiumApp;
use plan::{Channel, Options, Plan, Row, Status, Target};
use std::collections::BTreeSet;
use tr_model::{Board, ObjectId};

/// Title of the window and label of the command.
pub const TITLE: &str = "Copy Room Layout";

const NO_BOARD: &str = "Open a board first.";
const NO_CHANNELS: &str =
    "The board has no two channels: parts placed from the same sheet through different \
                           sheet symbols, with their links to the schematic.";

/// UNVERIFIED in the reference tool; ours cannot write it, in both file formats.
const NO_TEXTS: &str =
    "A designator or comment that is moved on its own cannot be saved yet. They keep their place \
                        at their component.";

/// The open window.
pub struct Window {
    pub doc: String,
    options: Options,
    /// The channels and the copy, with the options and the revision of the board they are for.
    known: Option<(Options, u64, Vec<Channel>, Plan)>,
}

fn parts(n: usize) -> String {
    format!("{n} part{}", if n == 1 { "" } else { "s" })
}

/// What happens to the parts of a target, in one line.
fn summary(t: &Target) -> String {
    let mut out = vec![format!("{} arranged", parts(t.arranged()))];
    let other = t.count(Status::OtherFootprint);
    let mut add = |n: usize, what: &str| {
        if n > 0 {
            out.push(format!("{n} {what}"));
        }
    };
    add(other, "with another footprint");
    add(t.count(Status::Locked), "locked");
    add(t.count(Status::Alone), "without a counterpart");
    add(t.count(Status::Twice), "on the board twice");
    out.join(", ")
}

/// What happens to the routing of a target; None = nothing.
fn routing(t: &Target) -> Option<String> {
    let line = match (t.added(), t.removed()) {
        (0, 0) => return None,
        (n, 0) => format!("Tracks and vias: {n} copied"),
        (n, gone) => format!("Tracks and vias: {n} copied, {gone} present ones removed"),
    };
    Some(line)
}

fn word(r: &Row) -> &'static str {
    match r.status {
        Status::Anchor if r.other_footprint => "Stays in place, other footprint",
        Status::Paired => "Paired",
        Status::Anchor => "Stays in place",
        Status::OtherFootprint => "Other footprint",
        Status::Locked => "Locked",
        Status::Alone => "No counterpart",
        Status::Twice => "On the board twice",
    }
}

impl Window {
    fn new(doc: &str, b: &Board, selection: &[ObjectId]) -> Option<Window> {
        let channels = plan::channels(b);
        let picked = |c: &&Channel| {
            let id = |id: &ObjectId| c.holds(tr_model::ComponentId(id.0));
            selection.iter().any(id)
        };
        // of channels in channels, the innermost that was selected
        let source = (channels.iter().filter(picked)).max_by_key(|c| c.path.len());
        let source = source.or(channels.first())?;
        let mut w = Window {
            doc: doc.to_string(),
            options: Options {
                source: source.path.clone(),
                targets: BTreeSet::new(),
                anchor: None,
                routing: true,
                texts: false,
                clear: true,
            },
            known: None,
        };
        w.all_targets(&channels);
        Some(w)
    }

    fn all_targets(&mut self, channels: &[Channel]) {
        let source = channels.iter().find(|c| c.path == self.options.source);
        let Some(source) = source else { return };
        let siblings = channels.iter().filter(|c| c.is_sibling(source));
        // the ones at the same depth: a channel inside another one is copied with it
        let siblings = siblings.filter(|c| c.path.len() == source.path.len());
        self.options.targets = siblings.map(|c| c.path.clone()).collect();
        self.options.anchor = None;
    }

    /// Brings the list up to date.
    fn update(&mut self, b: &Board, revision: u64) {
        let old = self.known.as_ref();
        if old.is_none_or(|k| k.0 != self.options || k.1 != revision) {
            let plan = plan::plan(b, &self.options);
            self.known = Some((self.options.clone(), revision, plan::channels(b), plan));
        }
    }

    fn form(&mut self, ui: &mut egui::Ui, b: &Board, channels: &[Channel]) {
        let name = |c: Option<&Channel>| c.map(|c| c.name.clone()).unwrap_or_default();
        let source = channels.iter().find(|c| c.path == self.options.source);
        let before = self.options.source.clone();
        egui::Grid::new("copy_room_form")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Copy from");
                egui::ComboBox::from_id_salt("copy_room_source")
                    .selected_text(name(source))
                    .show_ui(ui, |ui| {
                        for c in channels {
                            ui.selectable_value(&mut self.options.source, c.path.clone(), &c.name);
                        }
                    });
                ui.end_row();
                let Some(source) = source else { return };
                ui.label("Copy to");
                let list = egui::ScrollArea::vertical().max_height(140.0);
                list.id_salt("copy_room_targets").show(ui, |ui| {
                    for c in channels.iter().filter(|c| c.is_sibling(source)) {
                        let mut on = self.options.targets.contains(&c.path);
                        if ui.checkbox(&mut on, &c.name).changed() {
                            match on {
                                true => self.options.targets.insert(c.path.clone()),
                                false => self.options.targets.remove(&c.path),
                            };
                        }
                    }
                });
                ui.end_row();
                ui.label("Stays in place");
                self.anchor_field(ui, b, source);
                ui.end_row();
                ui.label("Copy");
                ui.vertical(|ui| {
                    let o = &mut self.options;
                    ui.add_enabled(
                        false,
                        egui::Checkbox::new(&mut o.texts, "Places of designators and comments"),
                    )
                    .on_disabled_hover_text(NO_TEXTS);
                    ui.checkbox(&mut o.routing, "Tracks, arcs and vias");
                    ui.add_enabled(
                        o.routing,
                        egui::Checkbox::new(&mut o.clear, "Remove the present ones of the targets"),
                    )
                    .on_hover_text("Locked ones stay.");
                });
                ui.end_row();
            });
        if self.options.source != before {
            self.all_targets(channels);
        }
    }

    fn anchor_field(&mut self, ui: &mut egui::Ui, b: &Board, source: &Channel) {
        const AUTO: &str = "Automatic";
        let anchor = self.options.anchor.as_ref();
        let shown = source.parts(b).find(|(p, _)| Some(*p) == anchor);
        egui::ComboBox::from_id_salt("copy_room_anchor")
            .selected_text(shown.map_or(AUTO, |(_, name)| name))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.options.anchor, None, AUTO);
                for (path, name) in source.parts(b) {
                    ui.selectable_value(&mut self.options.anchor, Some(path.clone()), name);
                }
            })
            .response
            .on_hover_text(
                "The counterpart of this part keeps its place and angle in every target, the others are arranged \
                 around it. Automatic: a locked part, else the one with the most pads.",
            );
    }
}

/// The parts of the targets.
fn list(ui: &mut egui::Ui, p: &Plan) {
    egui::ScrollArea::vertical()
        .max_height(260.0)
        .show(ui, |ui| {
            for t in &p.targets {
                ui.strong(&t.name);
                ui.label(summary(t));
                if let Some(line) = routing(t) {
                    ui.label(line);
                }
                if !t.no_net.is_empty() {
                    let nets = t.no_net.join(", ");
                    ui.label(format!("Not copied, no net in the target: {nets}"));
                }
                let id = ("copy_room_rows", &t.name);
                egui::CollapsingHeader::new("Parts")
                    .id_salt(id)
                    .show(ui, |ui| {
                        egui::Grid::new(id).num_columns(3).show(ui, |ui| {
                            for r in &t.rows {
                                let dash = |s: &str| if s.is_empty() { "–" } else { s }.to_string();
                                ui.label(dash(&r.source));
                                ui.label(dash(&r.target));
                                ui.label(word(r));
                                ui.end_row();
                            }
                        });
                    });
                ui.add_space(6.0);
            }
        });
}

impl TracetiumApp {
    /// The board in front, or why the command does not work here.
    fn copy_room_front(&self) -> Result<(String, &Board), &'static str> {
        let doc = self.active_doc.as_ref().ok_or(NO_BOARD)?;
        let p = self.project.as_ref().ok_or(NO_BOARD)?;
        match p.boards.get(doc) {
            Some(Ok(lb)) if footprint_key(doc).is_none() => Ok((doc.clone(), lb.board())),
            _ => Err(NO_BOARD),
        }
    }

    /// The item in the Design menu.
    pub(crate) fn copy_room_menu_item(&mut self, ui: &mut egui::Ui) {
        let front = self.copy_room_front();
        let refused = front.and_then(|(_, b)| {
            let some = !plan::channels(b).is_empty();
            some.then_some(()).ok_or(NO_CHANNELS)
        });
        let refused = refused.err();
        let item = ui
            .add_enabled(refused.is_none(), egui::Button::new(format!("{TITLE}…")))
            .on_hover_text("Arrange the other channels of the design like one that is done.")
            .on_disabled_hover_text(refused.unwrap_or_default());
        if item.clicked() {
            self.open_copy_room();
            ui.close();
        }
    }

    /// Opens the window for the board in front.
    pub(crate) fn open_copy_room(&mut self) {
        let window = self.copy_room_front().map(|(doc, b)| {
            let selected = self.project.as_ref().map(|p| p.board_selection.get(&doc));
            let selected = selected.flatten().cloned().unwrap_or_default();
            Window::new(&doc, b, &selected)
        });
        match window {
            Ok(Some(w)) => self.copy_room = Some(w),
            Ok(None) => self.messages.push(format!("{TITLE}: {NO_CHANNELS}")),
            Err(why) => self.messages.push(format!("{TITLE}: {why}")),
        }
    }

    pub(crate) fn copy_room_window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(mut w) = self.copy_room.take() else {
            return;
        };
        let boards = self.project.as_ref().map(|p| p.boards.get(&w.doc));
        let Some(Some(Ok(lb))) = boards else { return };
        let b = lb.board();
        w.update(b, lb.ed.revision);
        let Some(known) = w.known.take() else {
            return;
        };
        let (channels, plan) = (&known.2, &known.3);
        let (mut open, mut go, mut close) = (true, false, false);
        let dlg = crate::dialog_window(&ctx, TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(&ctx, |ui| {
                ui.set_max_width(420.0);
                w.form(ui, b, channels);
                ui.separator();
                list(ui, plan);
                ui.horizontal(|ui| {
                    let n = plan.targets.len();
                    let label = match n {
                        1 => "Copy to 1 Channel".to_string(),
                        n => format!("Copy to {n} Channels"),
                    };
                    go = ui
                        .add_enabled(n > 0, egui::Button::new(label))
                        .on_hover_text("One undo step.")
                        .on_disabled_hover_text("Tick a channel to copy to.")
                        .clicked();
                    close = ui.button("Close").clicked();
                });
            });
        crate::esc_closes(&ctx, &dlg, &mut open);
        if go {
            self.copy_room_now(&w.doc, plan);
        } else if open && !close {
            w.known = Some(known);
            self.copy_room = Some(w);
        }
    }

    fn copy_room_now(&mut self, doc: &str, p: &Plan) {
        let project = self.project.as_mut();
        let Some(Some(Ok(lb))) = project.map(|x| x.boards.get_mut(doc)) else {
            return;
        };
        if lb.ed.dragging() {
            return;
        }
        let before = lb.board().clone();
        let depth = lb.ed.undo_depth();
        let assoc = crate::assoc_before(&before);
        lb.ed.edit_with(TITLE, |b| plan::apply(b, p));
        crate::follow_associative_dims(&mut lb.ed, assoc.as_ref(), depth);
        let pours = plan::pours_nearby(&before, lb.board(), p);
        let n = pours.len();
        lb.modified_pours.extend(pours);
        for t in &p.targets {
            let mut line = format!("{TITLE}: {}: {}", t.name, summary(t));
            if let Some(r) = routing(t) {
                line = format!("{line}. {r}");
            }
            self.messages.push(line);
        }
        if n > 0 {
            let pours = if n == 1 {
                "1 pour is"
            } else {
                &format!("{n} pours are")
            };
            let line = format!("{TITLE}: {pours} marked as modified. Repour Modified pours again.");
            self.messages.push(line);
        }
    }
}
