//! Project › Component Links… (board editor; QUEUE Q-050, P-sch-pcb-0117, P-sch-pcb-0118): which board component
//! belongs to which schematic component. The window lists the components of both sides that are NOT matched by
//! their link and the matched pairs; pairs are made by hand (`>`), taken apart (`<`, `<<`) or added for every
//! unmatched component whose designator / comment / footprint is the same on both sides (Add Pairs Matched By).
//! Perform Update writes the links on the board – ONE undo step "Component Links" – and reports what was modified
//! and removed. Only the board is edited: the sheet part already carries its unique id.
//!
//! The comparison of Design › Update PCB Document pairs unlinked components by designator on its own; this window
//! is where the user sees the pairs and corrects them (a board that was imported, pasted or placed by hand).

use std::collections::BTreeMap;
use tr_conn::compare::{self, LinkEdits, LinkState, MatchBy};
use tr_conn::sync::Probe;
use tr_model::ComponentId;

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// State of the open Edit Component Links window.
pub struct LinksWindow {
    pub board: String,
    pub design: std::sync::Arc<tr_conn::Netlist>,
    pub state: LinkState,
    pub by: MatchBy,
    pub filter_design: String,
    pub filter_board: String,
    /// Selected rows: unmatched schematic component, unmatched board component, matched pair (by its schematic
    /// component).
    pub sel_design: Option<usize>,
    pub sel_board: Option<ComponentId>,
    pub sel_matched: Option<usize>,
    /// Result line of the last command.
    pub status: Option<String>,
    /// Perform Update waits for the answer to "n existing links will be removed. Continue?".
    pub confirm: Option<usize>,
    /// The lines of the summary window of the last Perform Update.
    pub summary: Option<Vec<String>>,
    pub revision: u64,
    pub sheet_revs: BTreeMap<String, u64>,
}

/// What a click in the window asks for.
enum Act {
    Pair,
    Unpair,
    UnpairAll,
    AddPairs,
    Update,
    ProbeDesign(usize),
    ProbeBoard(ComponentId),
    Close,
}

impl LinksWindow {
    /// Row text of a schematic component: designator, comment, footprint, sheet.
    pub fn design_row(&self, i: usize) -> String {
        match self.design.components.get(i) {
            Some(c) => format!(
                "{}  ·  {}  ·  {}  ·  {}",
                c.designator,
                c.comment,
                c.footprint,
                file_name(&c.doc)
            ),
            None => String::new(),
        }
    }
}

/// Row text of a board component: designator, comment, footprint.
pub fn board_row(b: &tr_model::Board, c: ComponentId) -> String {
    match b.component(c) {
        Some(c) => format!(
            "{}  ·  {}  ·  {}",
            c.designator,
            c.comment.trim(),
            c.footprint
        ),
        None => String::new(),
    }
}

impl crate::TracetiumApp {
    fn links_board(&self, doc: &str) -> Option<&tr_model::Board> {
        self.project
            .as_ref()
            .and_then(|p| p.boards.get(doc))
            .and_then(|r| r.as_ref().ok())
            .map(|lb| lb.board())
    }

    /// Project › Component Links…: for the active board; on a sheet a sentence says to make the board active.
    pub fn component_links_command(&mut self) {
        if self.project.is_none() {
            return;
        }
        let board = self
            .active_board
            .clone()
            .filter(|b| self.active_doc.as_ref() == Some(b));
        match board {
            Some(b) => {
                self.open_component_links(&b);
            }
            None => {
                let text = "Component Links: make the board active first";
                self.messages.push(format!("[Error] {text}"));
                self.toast = Some(crate::toast::Toast::new(
                    text,
                    crate::toast::ToastKind::Error,
                ));
            }
        }
    }

    /// Open the Edit Component Links window for `board`. False: the schematics could not be compiled (Messages).
    pub fn open_component_links(&mut self, board: &str) -> bool {
        let Some((design, _, _, revision)) = self.compare_with_board(board, "Component Links")
        else {
            return false;
        };
        let Some(b) = self.links_board(board) else {
            return false;
        };
        let state = compare::link_state(&design, b);
        self.toast = None;
        self.complinks = Some(LinksWindow {
            board: board.to_string(),
            design: std::sync::Arc::new(design),
            state,
            by: MatchBy::default(),
            filter_design: String::new(),
            filter_board: String::new(),
            sel_design: None,
            sel_board: None,
            sel_matched: None,
            status: None,
            confirm: None,
            summary: None,
            revision,
            sheet_revs: self.sheet_revisions(),
        });
        true
    }

    fn links_stale(&self, w: &LinksWindow) -> bool {
        let b = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(&w.board))
            .and_then(|r| r.as_ref().ok())
            .is_none_or(|lb| lb.ed.revision != w.revision);
        b || self.sheet_revisions() != w.sheet_revs
    }

    /// `>`: match the selected unmatched schematic component with the selected unmatched board component.
    pub fn links_pair(&mut self) -> bool {
        let Some(mut w) = self.complinks.take() else {
            return false;
        };
        let ok = match (w.sel_design, w.sel_board, self.links_board(&w.board)) {
            (Some(d), Some(c), Some(b)) => w.state.pair(&w.design, b, d, c),
            _ => false,
        };
        if ok {
            w.sel_matched = w.sel_design.take();
            w.sel_board = None;
            w.status = Some("1 pair matched".into());
        } else {
            w.status = Some(
                "Select one schematic component and one board component of the unmatched lists"
                    .into(),
            );
        }
        self.complinks = Some(w);
        ok
    }

    /// `<` (`all` false: the selected pair) / `<<` (`all` true): take matched pairs apart.
    pub fn links_unpair(&mut self, all: bool) -> bool {
        let Some(mut w) = self.complinks.take() else {
            return false;
        };
        let mut ok = false;
        if let Some(b) = self.links_board(&w.board) {
            if all {
                let n = w.state.matched.len();
                w.state.unpair_all(&w.design, b);
                w.status = Some(format!("{n} pair(s) unmatched"));
                ok = n > 0;
            } else if let Some(d) = w.sel_matched {
                ok = w.state.unpair(&w.design, b, d);
                w.status = Some(if ok {
                    "1 pair unmatched".to_string()
                } else {
                    "Select a pair of the matched list".to_string()
                });
            } else {
                w.status = Some("Select a pair of the matched list".into());
            }
        }
        if ok {
            w.sel_matched = None;
        }
        self.complinks = Some(w);
        ok
    }

    /// Add Pairs: every unmatched component whose ticked properties are the same on both sides and unique.
    /// Returns (pairs added, components left because several fit).
    pub fn links_add_pairs(&mut self) -> (usize, usize) {
        let Some(mut w) = self.complinks.take() else {
            return (0, 0);
        };
        let r = match self.links_board(&w.board) {
            Some(b) => w.state.add_pairs(&w.design, b, w.by),
            None => (0, 0),
        };
        w.status = Some(if !(w.by.designator || w.by.comment || w.by.footprint) {
            "Add Pairs: tick at least one of Designator, Comment, Footprint".to_string()
        } else if r.1 > 0 {
            format!("{} pairs added, {} ambiguous", r.0, r.1)
        } else {
            format!("{} pairs added", r.0)
        });
        self.complinks = Some(w);
        r
    }

    /// The link edits Perform Update would make now.
    pub fn links_pending(&self) -> LinkEdits {
        match self.complinks.as_ref() {
            Some(w) => match self.links_board(&w.board) {
                Some(b) => compare::link_edits(&w.state, &w.design, b),
                None => LinkEdits::default(),
            },
            None => LinkEdits::default(),
        }
    }

    /// Perform Update: write the links on the board as ONE undo step "Component Links". A link that would be removed
    /// is asked about first (`confirmed` = the answer was Continue). Returns (links modified, links removed) when the
    /// board was changed.
    pub fn links_perform_update(&mut self, confirmed: bool) -> Option<(usize, usize)> {
        let edits = self.links_pending();
        let mut w = self.complinks.take()?;
        if self.links_stale(&w) {
            self.complinks = Some(w);
            return None;
        }
        if edits.is_empty() {
            w.status = Some(
                "Perform Update: nothing to write – the board carries every matched link".into(),
            );
            self.complinks = Some(w);
            return None;
        }
        if !edits.removed.is_empty() && !confirmed {
            w.confirm = Some(edits.removed.len());
            self.complinks = Some(w);
            return None;
        }
        w.confirm = None;
        let name = file_name(&w.board).to_string();
        let mut done = false;
        if let Some(ed) = self.project.as_mut().and_then(|p| p.board_editor(&w.board)) {
            ed.edit_with("Component Links", |b| compare::apply_link_edits(b, &edits));
            w.revision = ed.revision;
            done = true;
        }
        if !done {
            self.complinks = Some(w);
            return None;
        }
        let (m, r) = (edits.modified.len(), edits.removed.len());
        let head = format!("Link Modified: {m} · Link Removed: {r}");
        let mut lines = vec![head.clone()];
        for (_, des, uid) in &edits.modified {
            lines.push(format!("Link Modified: {des} → {uid}"));
        }
        for (_, des) in &edits.removed {
            lines.push(format!("Link Removed: {des}"));
        }
        self.messages
            .push(format!("Component Links {name}: {head}"));
        self.messages
            .extend(lines.iter().skip(1).map(|l| format!("  {l}")));
        if let Some(b) = self.links_board(&w.board) {
            w.state = compare::link_state(&w.design, b);
        }
        w.status = Some(head);
        w.summary = Some(lines);
        self.complinks = Some(w);
        Some((m, r))
    }

    fn links_probe(&mut self, board: &str, probe: Option<Probe>) -> bool {
        match probe.and_then(|p| self.probe_target(board, p)) {
            Some(t) => self.show_target(t),
            None => false,
        }
    }

    /// The Edit Component Links window with its confirmation and summary windows.
    pub(crate) fn complinks_window(&mut self, ui: &mut egui::Ui) {
        if self.project.is_none() {
            self.complinks = None;
            return;
        }
        let Some(mut w) = self.complinks.take() else {
            return;
        };
        let Some(board) = self.links_board(&w.board).cloned() else {
            return;
        };
        let stale = self.links_stale(&w);
        let pending = compare::link_edits(&w.state, &w.design, &board);
        let mut open = true;
        let mut act: Option<Act> = None;
        let title = format!("Edit Component Links – {}", file_name(&w.board));
        let dlg = crate::dialog_window(ui.ctx(), title)
            .id(egui::Id::new("complinks_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(1010.0)
            .default_pos(egui::pos2(110.0, 96.0))
            .show(ui.ctx(), |ui| {
                let red = ui.visuals().error_fg_color;
                if stale {
                    ui.colored_label(
                        red,
                        "A document changed since these lists were made – close the window and open Component Links again.",
                    );
                }
                let list_h = 280.0;
                let fits = |text: &str, filter: &str| {
                    filter.trim().is_empty()
                        || text.to_lowercase().contains(&filter.trim().to_lowercase())
                };
                ui.horizontal_top(|ui| {
                    // --- unmatched: schematic ---------------------------------------------------------------
                    ui.allocate_ui_with_layout(
                        egui::vec2(300.0, list_h + 60.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.strong(format!(
                                "Un-Matched Components – schematic ({})",
                                w.state.unmatched_design.len()
                            ));
                            ui.add(
                                egui::TextEdit::singleline(&mut w.filter_design)
                                    .id(egui::Id::new("complinks_filter_design"))
                                    .hint_text("Filter")
                                    .desired_width(280.0),
                            );
                            egui::ScrollArea::vertical()
                                .id_salt("complinks_design")
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for i in w.state.unmatched_design.clone() {
                                        let text = w.design_row(i);
                                        if !fits(&text, &w.filter_design) {
                                            continue;
                                        }
                                        let r = ui
                                            .add(
                                                egui::Button::selectable(
                                                    w.sel_design == Some(i),
                                                    text,
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text("Double-click: show the part on its sheet");
                                        if r.double_clicked() {
                                            act = Some(Act::ProbeDesign(i));
                                        } else if r.clicked() {
                                            w.sel_design = Some(i);
                                        }
                                    }
                                });
                        },
                    );
                    // --- unmatched: board -------------------------------------------------------------------
                    ui.allocate_ui_with_layout(
                        egui::vec2(260.0, list_h + 60.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.strong(format!(
                                "Un-Matched Components – board ({})",
                                w.state.unmatched_board.len()
                            ));
                            ui.add(
                                egui::TextEdit::singleline(&mut w.filter_board)
                                    .id(egui::Id::new("complinks_filter_board"))
                                    .hint_text("Filter")
                                    .desired_width(240.0),
                            );
                            egui::ScrollArea::vertical()
                                .id_salt("complinks_board")
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for c in w.state.unmatched_board.clone() {
                                        let text = board_row(&board, c);
                                        if !fits(&text, &w.filter_board) {
                                            continue;
                                        }
                                        let r = ui
                                            .add(
                                                egui::Button::selectable(
                                                    w.sel_board == Some(c),
                                                    text,
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text("Double-click: show the component on the board");
                                        if r.double_clicked() {
                                            act = Some(Act::ProbeBoard(c));
                                        } else if r.clicked() {
                                            w.sel_board = Some(c);
                                        }
                                    }
                                    if !w.state.not_linkable.is_empty() {
                                        egui::CollapsingHeader::new(format!(
                                            "Not linkable (no pads) ({})",
                                            w.state.not_linkable.len()
                                        ))
                                        .id_salt("complinks_not_linkable")
                                        .default_open(false)
                                        .show(ui, |ui| {
                                            for c in &w.state.not_linkable {
                                                ui.weak(board_row(&board, *c));
                                            }
                                        });
                                    }
                                });
                        },
                    );
                    // --- the buttons between the lists ------------------------------------------------------
                    ui.allocate_ui_with_layout(
                        egui::vec2(44.0, list_h + 60.0),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.add_space(70.0);
                            if ui
                                .add_enabled(
                                    w.sel_design.is_some() && w.sel_board.is_some(),
                                    egui::Button::new(">"),
                                )
                                .on_hover_text("Match the selected schematic component with the selected board component")
                                .on_disabled_hover_text("Select one component in each unmatched list")
                                .clicked()
                            {
                                act = Some(Act::Pair);
                            }
                            if ui
                                .add_enabled(w.sel_matched.is_some(), egui::Button::new("<"))
                                .on_hover_text("Unmatch the selected pair")
                                .on_disabled_hover_text("Select a matched pair")
                                .clicked()
                            {
                                act = Some(Act::Unpair);
                            }
                            if ui
                                .add_enabled(!w.state.matched.is_empty(), egui::Button::new("<<"))
                                .on_hover_text("Unmatch all pairs")
                                .clicked()
                            {
                                act = Some(Act::UnpairAll);
                            }
                        },
                    );
                    // --- matched ----------------------------------------------------------------------------
                    ui.allocate_ui_with_layout(
                        egui::vec2(340.0, list_h + 60.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.strong(format!(
                                "Matched Components ({})",
                                w.state.matched.len()
                            ));
                            ui.weak("schematic ↔ board · footprint");
                            egui::ScrollArea::vertical()
                                .id_salt("complinks_matched")
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for (d, c) in w.state.matched.clone() {
                                        let (Some(dc), Some(bc)) =
                                            (w.design.components.get(d), board.component(c))
                                        else {
                                            continue;
                                        };
                                        let new = w.state.pending(&w.design, &board, d, c);
                                        let text = format!(
                                            "{} ↔ {}  ·  {}{}",
                                            dc.designator,
                                            bc.designator,
                                            bc.footprint,
                                            if new { "  (not written yet)" } else { "" }
                                        );
                                        let r = ui
                                            .add(
                                                egui::Button::selectable(
                                                    w.sel_matched == Some(d),
                                                    text,
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text("Double-click: show the component on the board");
                                        if r.double_clicked() {
                                            act = Some(Act::ProbeBoard(c));
                                        } else if r.clicked() {
                                            w.sel_matched = Some(d);
                                        }
                                    }
                                });
                        },
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Add Pairs Matched By");
                    ui.checkbox(&mut w.by.designator, "Designator");
                    ui.checkbox(&mut w.by.comment, "Comment");
                    ui.checkbox(&mut w.by.footprint, "Footprint");
                    if ui
                        .button("Add Pairs")
                        .on_hover_text("Pair every unmatched component whose ticked properties are the same on both sides and unique")
                        .clicked()
                    {
                        act = Some(Act::AddPairs);
                    }
                });
                ui.label(format!(
                    "Perform Update will write {} link(s) and remove {}",
                    pending.modified.len(),
                    pending.removed.len()
                ));
                if let Some(s) = &w.status {
                    ui.label(s);
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !stale && !pending.is_empty(),
                            egui::Button::new("Perform Update"),
                        )
                        .on_hover_text("Write the links on the board – one undo step")
                        .on_disabled_hover_text(if stale {
                            "A document changed since these lists were made"
                        } else {
                            "Nothing to write – the board carries every matched link"
                        })
                        .clicked()
                    {
                        act = Some(Act::Update);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            act = Some(Act::Close);
                        }
                    });
                });
            });
        // Enter = the default button (QUEUE Q-104, UX baseline): Perform Update when something is pending, else
        // Close – not while a filter field is typed in or a small window is open
        if w.confirm.is_none()
            && w.summary.is_none()
            && act.is_none()
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            act = Some(if !stale && !pending.is_empty() {
                Act::Update
            } else {
                Act::Close
            });
        }
        // "n existing links will be removed. Continue?"
        let mut answer: Option<bool> = None;
        let small = w.confirm.is_some() || w.summary.is_some();
        if let Some(n) = w.confirm {
            let mut copen = true;
            let c = crate::dialog_window(ui.ctx(), "Component Links")
                .id(egui::Id::new("complinks_confirm"))
                .open(&mut copen)
                .collapsible(false)
                .resizable(false)
                .default_pos(egui::pos2(420.0, 260.0))
                .show(ui.ctx(), |ui| {
                    ui.label(format!("{n} existing link(s) will be removed. Continue?"));
                    ui.horizontal(|ui| {
                        if ui.button("Continue").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            crate::esc_closes(ui.ctx(), &c, &mut copen);
            if !copen && answer.is_none() {
                answer = Some(false);
            }
        } else if let Some(lines) = w.summary.clone() {
            let mut sopen = true;
            let mut ok = false;
            let s = crate::dialog_window(ui.ctx(), "Component Links – Update")
                .id(egui::Id::new("complinks_summary"))
                .open(&mut sopen)
                .collapsible(false)
                .resizable(false)
                .default_pos(egui::pos2(420.0, 240.0))
                .show(ui.ctx(), |ui| {
                    for (i, l) in lines.iter().enumerate() {
                        if i == 0 {
                            ui.strong(l);
                        } else {
                            ui.label(l);
                        }
                    }
                    if ui.button("OK").clicked() {
                        ok = true;
                    }
                    if !ui.ctx().egui_wants_keyboard_input()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        ok = true;
                    }
                });
            crate::esc_closes(ui.ctx(), &s, &mut sopen);
            if ok || !sopen {
                w.summary = None;
            }
        }
        if !small {
            crate::esc_closes(ui.ctx(), &dlg, &mut open);
        }
        if answer == Some(false) {
            w.confirm = None;
            w.status = Some("Perform Update: cancelled – nothing was written".into());
        }
        let close = !open || matches!(act, Some(Act::Close));
        let board_doc = w.board.clone();
        let probe = match &act {
            Some(Act::ProbeDesign(i)) => w.design.components.get(*i).and_then(|c| {
                let objects: Vec<tr_model::sch::SchId> = c
                    .objects
                    .iter()
                    .filter(|(d, _)| *d == c.doc)
                    .map(|(_, o)| *o)
                    .collect();
                (!objects.is_empty()).then(|| Probe::Sheet(c.doc.clone(), objects))
            }),
            Some(Act::ProbeBoard(c)) => Some(Probe::BoardComponent(*c)),
            _ => None,
        };
        self.complinks = Some(w);
        match act {
            Some(Act::Pair) => {
                self.links_pair();
            }
            Some(Act::Unpair) => {
                self.links_unpair(false);
            }
            Some(Act::UnpairAll) => {
                self.links_unpair(true);
            }
            Some(Act::AddPairs) => {
                self.links_add_pairs();
            }
            Some(Act::Update) => {
                self.links_perform_update(false);
            }
            Some(Act::ProbeDesign(_) | Act::ProbeBoard(_)) => {
                self.links_probe(&board_doc, probe);
            }
            Some(Act::Close) | None => {}
        }
        if answer == Some(true) {
            self.links_perform_update(true);
        }
        if close {
            self.complinks = None;
        }
    }
}
