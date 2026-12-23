//! Project › Show Differences… and the Differences panel (QUEUE Q-050, P-sch-pcb-0004, P-sch-pcb-0096,
//! P-sch-pcb-0111): the schematics of the project as they are in the editor are compiled and compared with a board
//! (`tr_conn::compare`). The window "Differences between `<top sheet>` and `<board>`" lists every difference
//! grouped by comparison type; each difference has a Decision – update the board, update the schematic or no
//! change. A direction that cannot be done is greyed with the reason. Create Engineering Change Order turns the
//! decisions into ONE change order (board rows and sheet rows) in the Engineering Change Order window; Report
//! Differences writes an HTML page; Explore Differences shows the same tree in the Differences panel, where a click
//! on an object shows it in its document.
//!
//! Nothing is compared by itself (D-049 spirit): the window and the panel show the comparison that was asked for and
//! say so when a compared document was edited since.

use std::collections::{BTreeMap, BTreeSet};
use tr_conn::compare::{self, Decision, DiffType, Differences};

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Which column / object of a difference is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Design,
    Board,
}

/// One line of the differences grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLine {
    Group(DiffType),
    Row(u32),
}

/// Project › Show Differences… of a project with several boards, or a Projects-panel right-click › Show
/// Differences… (QUEUE Q-104): Choose Documents to Compare.
pub struct ChooseBoard {
    pub boards: Vec<String>,
    pub pick: usize,
    /// Advanced Mode: any document against any document (QUEUE Q-104).
    pub advanced: bool,
    /// Documents of the Advanced Mode lists: "" = the project, then its PCB documents and netlists.
    pub docs: Vec<String>,
    pub left: usize,
    pub right: usize,
    /// A file outside the project typed for the left / right side (used when not empty).
    pub left_file: String,
    pub right_file: String,
    pub error: Option<String>,
}

impl ChooseBoard {
    pub fn new(boards: Vec<String>, pick: usize, docs: Vec<String>) -> ChooseBoard {
        ChooseBoard {
            boards,
            pick,
            advanced: false,
            right: docs.iter().position(|d| !d.is_empty()).unwrap_or(0),
            docs,
            left: 0,
            left_file: String::new(),
            right_file: String::new(),
            error: None,
        }
    }
}

/// Two documents compared in Advanced Mode (QUEUE Q-104): names of the columns and the boards of the project that
/// the probes of each column point into.
#[derive(Debug, Clone, Default)]
pub struct Advanced {
    pub left: String,
    pub right: String,
    pub left_board: Option<String>,
    pub right_board: Option<String>,
}

/// State of the open Differences window.
pub struct DiffWindow {
    /// Board document compared.
    pub board: String,
    /// File name of the top sheet (the schematic side's name).
    pub schematic: String,
    pub design: std::sync::Arc<tr_conn::Netlist>,
    /// Schematic documents in project order.
    pub sheet_order: Vec<String>,
    pub diffs: Differences,
    pub collapsed: BTreeSet<DiffType>,
    pub selected: BTreeSet<u32>,
    pub focus: Option<u32>,
    /// `BoardEditor::revision` / `SheetEditor::revision`s the comparison was made at.
    pub revision: u64,
    pub sheet_revs: BTreeMap<String, u64>,
    /// Result line of the last command.
    pub info: Option<String>,
    /// The difference whose ECO Decision window is open.
    pub deciding: Option<u32>,
    /// Advanced Mode: two documents that are not the project and its board (QUEUE Q-104).
    pub advanced: Option<Advanced>,
}

/// The comparison the Differences panel shows.
pub struct PanelData {
    pub board: String,
    pub schematic: String,
    pub diffs: Differences,
    pub collapsed: BTreeSet<DiffType>,
    /// Differences whose objects are folded away.
    pub folded: BTreeSet<u32>,
    /// The object row clicked last.
    pub selected: Option<(u32, Side)>,
    pub revision: u64,
    pub sheet_revs: BTreeMap<String, u64>,
    /// Advanced Mode comparison (QUEUE Q-104): column names and boards of the probes; never stale.
    pub advanced: Option<Advanced>,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The Decision cell's words.
pub fn decision_text(d: Decision, schematic: &str, board: &str) -> String {
    match d {
        Decision::NoChange => "No Updates".to_string(),
        Decision::UpdateBoard => format!("→ update {board}"),
        Decision::UpdateDesign => format!("← update {schematic}"),
    }
}

impl DiffWindow {
    pub fn board_name(&self) -> &str {
        match &self.advanced {
            Some(a) => &a.right,
            None => file_name(&self.board),
        }
    }

    /// Grid lines as shown: a line per comparison type that has differences, then its differences unless contracted.
    pub fn lines(&self) -> Vec<DiffLine> {
        let mut out = Vec::new();
        for (t, rows) in self.diffs.groups() {
            out.push(DiffLine::Group(t));
            if !self.collapsed.contains(&t) {
                out.extend(rows.iter().map(|d| DiffLine::Row(d.id)));
            }
        }
        out
    }

    fn of_type(&self, t: DiffType) -> Vec<u32> {
        self.diffs
            .items
            .iter()
            .filter(|d| d.ty == t)
            .map(|d| d.id)
            .collect()
    }

    fn all(&self) -> Vec<u32> {
        self.diffs.items.iter().map(|d| d.id).collect()
    }

    /// Click on a row: plain = select it alone, Ctrl = toggle, Shift = the range from the focused row.
    pub fn click(&mut self, id: u32, ctrl: bool, shift: bool) {
        if shift {
            let rows: Vec<u32> = self
                .lines()
                .into_iter()
                .filter_map(|l| match l {
                    DiffLine::Row(r) => Some(r),
                    DiffLine::Group(_) => None,
                })
                .collect();
            let a = self.focus.and_then(|f| rows.iter().position(|r| *r == f));
            let b = rows.iter().position(|r| *r == id);
            if let (Some(a), Some(b)) = (a, b) {
                if !ctrl {
                    self.selected.clear();
                }
                self.selected
                    .extend(rows[a.min(b)..=a.max(b)].iter().copied());
                return;
            }
        }
        if ctrl {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
        } else {
            self.selected.clear();
            self.selected.insert(id);
        }
        self.focus = Some(id);
    }

    /// Give `ids` a decision; differences that cannot take it keep theirs. The result line says how many.
    pub fn decide(&mut self, ids: &[u32], d: Decision) {
        let skipped = self.diffs.set_many(ids, d);
        let what = decision_text(d, &self.schematic, file_name(&self.board));
        self.info = Some(if skipped == 0 {
            format!("{} difference(s): {what}", ids.len())
        } else {
            format!(
                "{} difference(s): {what}; {skipped} skipped – that direction is not possible for them",
                ids.len() - skipped
            )
        });
    }

    /// Reverse the direction of `ids`; what cannot be reversed falls back to No Updates.
    pub fn reverse(&mut self, ids: &[u32]) {
        let fell = self.diffs.reverse(ids);
        self.info = Some(if fell == 0 {
            "Direction reversed".to_string()
        } else {
            format!("Direction reversed; {fell} cannot go the other way – set to No Updates")
        });
    }

    /// The Decision cell of a difference: (text, hover text).
    pub fn decision_cell(&self, id: u32) -> (String, String) {
        let Some(d) = self.diffs.get(id) else {
            return (String::new(), String::new());
        };
        if let Some(n) = self.diffs.needs(id) {
            let other = self.diffs.get(n).map(|o| o.label()).unwrap_or_default();
            return (
                format!("needs: {other}"),
                format!(
                    "This change of the board needs the difference \"{other}\" to go to the board too – until then it counts as No Updates"
                ),
            );
        }
        (
            decision_text(d.decision, &self.schematic, file_name(&self.board)),
            "Click (or Enter): choose which document is changed".to_string(),
        )
    }

    /// The differences as an HTML page: every difference with its decision.
    pub fn report_html(&self, project: &str) -> String {
        let board = file_name(&self.board);
        let mut h = String::new();
        h.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">");
        h.push_str(&format!(
            "<title>Differences Report - {}</title>",
            esc(board)
        ));
        h.push_str("<style>body{font-family:sans-serif;font-size:13px}table{border-collapse:collapse}td,th{border:1px solid #999;padding:2px 8px;text-align:left}th{background:#eee}tr.group td{background:#f4f4f4;font-weight:bold}</style></head><body>\n");
        h.push_str(&format!(
            "<h1>Differences Report</h1><p>Project: {}<br>Schematic: {}<br>Board: {}</p>\n",
            esc(project),
            esc(&self.schematic),
            esc(board)
        ));
        let (to_board, to_design, none) = self.diffs.counts();
        h.push_str(&format!(
            "<p>{} differences: {to_board} update the board, {to_design} update the schematic, {none} no updates.</p>\n",
            self.diffs.items.len()
        ));
        h.push_str(&format!(
            "<table><tr><th>#</th><th>{}</th><th>{}</th><th>Decision</th><th>Action</th><th>Affected Object</th><th>Affected Document</th></tr>\n",
            esc(&self.schematic),
            esc(board)
        ));
        for (t, rows) in self.diffs.groups() {
            h.push_str(&format!(
                "<tr class=\"group\"><td colspan=\"7\">{} ({})</td></tr>\n",
                t.title(),
                rows.len()
            ));
            for d in rows {
                let (action, object, doc) = self.diffs.action(d.id);
                let doc = match doc {
                    Some(true) => board.to_string(),
                    Some(false) => d
                        .to_design
                        .as_ref()
                        .map(|s| file_name(&s.doc).to_string())
                        .unwrap_or_default(),
                    None => String::new(),
                };
                h.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                    d.id,
                    esc(d.design.as_deref().unwrap_or("")),
                    esc(d.board.as_deref().unwrap_or("")),
                    esc(&self.decision_cell(d.id).0),
                    action,
                    esc(&object),
                    esc(&doc)
                ));
            }
        }
        h.push_str("</table></body></html>\n");
        h
    }
}

/// A compared document of project `p` changed since the comparison (an edit, an undo).
fn stale(
    p: &crate::project::OpenProject,
    board: &str,
    revision: u64,
    sheets: &BTreeMap<String, u64>,
) -> bool {
    let b = p
        .boards
        .get(board)
        .and_then(|r| r.as_ref().ok())
        .is_none_or(|lb| lb.ed.revision != revision);
    b || crate::eco::sheet_revisions_of(p) != *sheets
}

/// What a click in the Differences panel asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelAct {
    /// Show the object of this difference's column in its document.
    Probe(u32, Side),
    /// Project › Show Differences… for this board.
    CompareAgain(String),
}

/// What a click in the window asks for (applied after the window is drawn).
enum Act {
    CreateEco,
    Report,
    Explore,
    Probe(u32, Side),
    Close,
}

const COL_SIDE: f32 = 210.0;
const COL_DECISION: f32 = 170.0;
const COL_ACTION: f32 = 70.0;
const COL_OBJECT: f32 = 210.0;

fn cell<R>(ui: &mut egui::Ui, width: f32, height: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, height));
            ui.set_max_width(width);
            add(ui)
        },
    )
    .inner
}

/// The tree triangle of a group line; true when it was clicked.
fn triangle(ui: &mut egui::Ui, row_h: f32, folded: bool) -> bool {
    let (rect, tri) = ui.allocate_exact_size(egui::vec2(16.0, row_h), egui::Sense::click());
    egui::collapsing_header::paint_default_icon(
        ui,
        if folded { 0.0 } else { 1.0 },
        &tri.clone()
            .with_new_rect(rect.shrink2(egui::vec2(2.0, (row_h - 12.0) / 2.0))),
    );
    tri.on_hover_text(if folded { "Expand" } else { "Contract" })
        .clicked()
}

impl crate::TracetiumApp {
    /// File name of the top sheet of the project (the first top-level sheet; else the first schematic document).
    fn top_sheet_name(&mut self) -> String {
        let docs = self.schematic_docs();
        let tops = self
            .project
            .as_mut()
            .map(|p| p.hierarchy().0)
            .unwrap_or_default();
        tops.first()
            .or(docs.first())
            .map(|d| file_name(d).to_string())
            .unwrap_or_default()
    }

    /// Project › Show Differences…: with one board the comparison is made at once; with several the board is chosen
    /// first; without a board (or schematics) a sentence says what is missing.
    pub fn show_differences_command(&mut self) {
        if self.project.is_none() {
            return;
        }
        let boards = self.pcb_docs();
        // Q-104: a project with netlists offers Advanced Mode even with one board
        let problem = if boards.is_empty() {
            Some("add a PCB to the project first (Project › Add New to Project › PCB)")
        } else if self.schematic_docs().is_empty() {
            Some("the project has no schematic document")
        } else {
            None
        };
        if let Some(e) = problem {
            let text = format!("Show Differences: {e}");
            self.messages.push(format!("[Error] {text}"));
            self.toast = Some(crate::toast::Toast::new(
                text,
                crate::toast::ToastKind::Error,
            ));
            return;
        }
        if boards.len() == 1 {
            self.open_differences(&boards[0]);
            return;
        }
        let pick = self
            .eco_default_board()
            .and_then(|b| boards.iter().position(|x| *x == b))
            .unwrap_or(0);
        let docs = self.compare_docs();
        self.differences_choose = Some(ChooseBoard::new(boards, pick, docs));
    }

    /// Compare the schematics with `board` and open the Differences window – or say that there are no differences.
    /// Returns the number of differences (`None`: could not compare – the reason is in Messages).
    pub fn open_differences(&mut self, board: &str) -> Option<usize> {
        let (design, sheet_order, diffs, revision) =
            self.compare_with_board(board, "Show Differences")?;
        if diffs.is_empty() {
            let text = format!(
                "Show Differences: {} and {} have no differences",
                self.project_file_name(),
                file_name(board)
            );
            self.messages.push(format!(
                "{text} ({} components, {} nets compared)",
                diffs.compared.0, diffs.compared.1
            ));
            self.toast = Some(crate::toast::Toast::new(text, crate::toast::ToastKind::Ok));
            self.differences = None;
            self.differences_panel = None;
            return Some(0);
        }
        let n = diffs.items.len();
        self.open_differences_of(board, design, sheet_order, diffs, revision);
        Some(n)
    }

    /// Open the Differences window on a comparison that was made already.
    pub(crate) fn open_differences_of(
        &mut self,
        board: &str,
        design: tr_conn::Netlist,
        sheet_order: Vec<String>,
        diffs: Differences,
        revision: u64,
    ) {
        self.toast = None;
        // a new comparison: the panel no longer shows the old one
        self.differences_panel = None;
        let schematic = self.top_sheet_name();
        self.differences = Some(DiffWindow {
            board: board.to_string(),
            schematic,
            design: std::sync::Arc::new(design),
            sheet_order,
            diffs,
            collapsed: BTreeSet::new(),
            selected: BTreeSet::new(),
            focus: None,
            revision,
            sheet_revs: self.sheet_revisions(),
            info: None,
            deciding: None,
            advanced: None,
        });
    }

    /// A compared document changed since the comparison (an edit, an undo).
    fn comparison_stale(&self, board: &str, revision: u64, sheets: &BTreeMap<String, u64>) -> bool {
        self.project
            .as_ref()
            .is_none_or(|p| stale(p, board, revision, sheets))
    }

    /// Create Engineering Change Order: the decisions as one change order in the Engineering Change Order window
    /// (the Differences window closes). Returns the number of rows; 0 = every decision is No Updates.
    pub fn differences_create_eco(&mut self) -> usize {
        let Some(mut w) = self.differences.take() else {
            return 0;
        };
        if self.comparison_stale(&w.board, w.revision, &w.sheet_revs) {
            self.differences = Some(w);
            return 0;
        }
        let order = compare::order(&w.diffs);
        let n = order.board.changes.len() + order.sheet.len();
        if n == 0 {
            w.info =
                Some("Create Engineering Change Order: every decision is No Updates".to_string());
            self.differences = Some(w);
            return 0;
        }
        self.open_order(
            crate::eco::EcoMode::Mixed,
            &w.board,
            w.design.clone(),
            w.sheet_order.clone(),
            order,
            w.revision,
            0,
        );
        n
    }

    /// Report Differences…: `Project Outputs for <project>/Differences Report - <board>.html`.
    pub fn differences_report(&mut self) -> Option<std::path::PathBuf> {
        let w = self.differences.as_mut()?;
        let p = self.project.as_ref()?;
        let prj = p
            .file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let stem = std::path::Path::new(file_name(&w.board))
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = p.dir.join(format!("Project Outputs for {prj}"));
        let path = dir.join(format!("Differences Report - {stem}.html"));
        let html = w.report_html(&prj);
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, html)) {
            Ok(()) => {
                w.info = Some(format!("Report Differences: {}", path.display()));
                self.messages
                    .push(format!("Differences Report → {}", path.display()));
                self.toast = Some(crate::toast::files_written(
                    "Differences Report",
                    std::slice::from_ref(&path),
                ));
                Some(path)
            }
            Err(e) => {
                w.info = Some(format!("Report Differences: {}: {e}", path.display()));
                self.messages
                    .push(format!("[Error] {}: {e}", path.display()));
                None
            }
        }
    }

    /// Explore Differences: the window closes and the Differences panel shows the comparison (decisions dropped).
    pub fn differences_explore(&mut self) {
        let Some(w) = self.differences.take() else {
            return;
        };
        let mut diffs = w.diffs;
        for d in &mut diffs.items {
            d.decision = Decision::NoChange;
        }
        self.differences_panel = Some(PanelData {
            board: w.board,
            schematic: w.schematic,
            diffs,
            collapsed: BTreeSet::new(),
            folded: BTreeSet::new(),
            selected: None,
            revision: w.revision,
            sheet_revs: w.sheet_revs,
            advanced: w.advanced,
        });
        self.physical_panel = None;
        self.show_panel(crate::Tab::Differences);
    }

    /// After Execute Changes: the panel (when it shows a comparison of this board) gets the fresh comparison.
    pub(crate) fn differences_after_execute(
        &mut self,
        board: &str,
        _design: Option<tr_conn::Netlist>,
        again: Differences,
    ) {
        let revision = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(board))
            .and_then(|r| r.as_ref().ok())
            .map(|lb| lb.ed.revision);
        let sheet_revs = self.sheet_revisions();
        if let (Some(pd), Some(revision)) = (self.differences_panel.as_mut(), revision) {
            if pd.board == board {
                pd.diffs = again;
                pd.selected = None;
                pd.folded.clear();
                pd.revision = revision;
                pd.sheet_revs = sheet_revs;
            }
        }
    }

    /// Cross probe to the object of one column of a difference. False when there is nowhere to go.
    fn differences_probe_of(
        &mut self,
        board: &str,
        d: Option<&compare::Difference>,
        side: Side,
        advanced: Option<&Advanced>,
    ) -> bool {
        let probe = d.and_then(|d| match side {
            Side::Design => d.probe_design.clone(),
            Side::Board => d.probe_board.clone(),
        });
        // Advanced Mode: each column points into its own board of the project (none for a file)
        let board = match (advanced, side) {
            (Some(a), Side::Design) => a.left_board.clone(),
            (Some(a), Side::Board) => a.right_board.clone(),
            (None, _) => Some(board.to_string()),
        };
        let Some(board) = board
            .or_else(|| matches!(probe, Some(tr_conn::sync::Probe::Sheet(..))).then(String::new))
        else {
            return false;
        };
        match probe.and_then(|p| self.probe_target(&board, p)) {
            Some(t) => self.show_target(t),
            None => false,
        }
    }

    /// Cross Probe from the Differences window (double-click a column of a difference).
    pub fn differences_probe(&mut self, id: u32, side: Side) -> bool {
        let Some(w) = self.differences.as_ref() else {
            return false;
        };
        let (board, d, adv) = (
            w.board.clone(),
            w.diffs.get(id).cloned(),
            w.advanced.clone(),
        );
        // the side that has an object when the asked one has none (an extra component exists on one side only)
        let side = match (&d, side) {
            (Some(x), Side::Design) if x.probe_design.is_none() => Side::Board,
            (Some(x), Side::Board) if x.probe_board.is_none() => Side::Design,
            (_, s) => s,
        };
        self.differences_probe_of(&board, d.as_ref(), side, adv.as_ref())
    }

    /// Click on an object row of the Differences panel: the object is shown in its document.
    pub fn differences_panel_probe(&mut self, id: u32, side: Side) -> bool {
        let Some(pd) = self.differences_panel.as_mut() else {
            return false;
        };
        pd.selected = Some((id, side));
        let (board, d, adv) = (
            pd.board.clone(),
            pd.diffs.get(id).cloned(),
            pd.advanced.clone(),
        );
        self.differences_probe_of(&board, d.as_ref(), side, adv.as_ref())
    }

    /// The Choose Documents to Compare window and the Differences window.
    pub(crate) fn differences_window(&mut self, ui: &mut egui::Ui) {
        if self.project.is_none() {
            self.differences = None;
            self.differences_choose = None;
            self.differences_panel = None;
            return;
        }
        self.choose_board_window(ui);
        let Some(mut w) = self.differences.take() else {
            return;
        };
        let stale =
            w.advanced.is_none() && self.comparison_stale(&w.board, w.revision, &w.sheet_revs);
        let mut open = true;
        let mut act: Option<Act> = None;
        let board_name = w.board_name().to_string();
        let sch_name = w.schematic.clone();
        let title = format!("Differences between {sch_name} and {board_name}");
        let lines = w.lines();
        let (to_board, to_design, none) = w.diffs.counts();
        let dlg = crate::dialog_window(ui.ctx(), title)
            .id(egui::Id::new("differences_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(1000.0)
            .default_height(520.0)
            .min_width(680.0)
            .default_pos(egui::pos2(120.0, 100.0))
            .show(ui.ctx(), |ui| {
                let red = ui.visuals().error_fg_color;
                if stale {
                    ui.colored_label(
                        red,
                        "A document changed since this comparison – close the window and run Show Differences again.",
                    );
                }
                let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (wd, t) in [
                        (COL_SIDE + 18.0, sch_name.as_str()),
                        (COL_SIDE, board_name.as_str()),
                        (COL_DECISION, "Decision"),
                        (COL_ACTION, "Action"),
                        (COL_OBJECT, "Affected Object"),
                    ] {
                        cell(ui, wd, row_h, |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(t).strong()).truncate())
                        });
                    }
                    ui.strong("Affected Document");
                });
                ui.separator();
                let mut clicks: Vec<(u32, bool, bool)> = Vec::new();
                let mut fold: Option<DiffType> = None;
                let mut fold_all: Option<bool> = None;
                let mut invert = false;
                let mut decide: Option<(Vec<u32>, Decision)> = None;
                let mut reverse: Option<Vec<u32>> = None;
                let mut popup: Option<u32> = None;
                // the right-click menu of a row (`id`) or of a group line (`None`)
                let mut menu = |ui: &mut egui::Ui,
                                w: &DiffWindow,
                                id: Option<u32>,
                                ty: DiffType,
                                act: &mut Option<Act>| {
                    if ui
                        .add_enabled(!stale, egui::Button::new("Create Change Order"))
                        .clicked()
                    {
                        *act = Some(Act::CreateEco);
                        ui.close();
                    }
                    if ui.button("Generate Report").clicked() {
                        *act = Some(Act::Report);
                        ui.close();
                    }
                    ui.separator();
                    let all = w.all();
                    let kind = w.of_type(ty);
                    let sel: Vec<u32> = match id {
                        Some(id) if !w.selected.contains(&id) => vec![id],
                        _ => w.selected.iter().copied().collect(),
                    };
                    for (scope, ids) in [("All", &all), ("Same Kind", &kind), ("Selected", &sel)] {
                        let (a, b, c, d) = if scope == "All" {
                            (
                                format!("Update All in >> {board_name}"),
                                format!("Update All in << {sch_name}"),
                                "Reverse Direction For All".to_string(),
                                "Set No Action For All".to_string(),
                            )
                        } else {
                            (
                                format!("Update {scope} in >> {board_name}"),
                                format!("Update {scope} in << {sch_name}"),
                                format!("Reverse Direction For {scope}"),
                                format!("Set No Action For {scope}"),
                            )
                        };
                        let on = !ids.is_empty();
                        if ui.add_enabled(on, egui::Button::new(a)).clicked() {
                            decide = Some((ids.clone(), Decision::UpdateBoard));
                            ui.close();
                        }
                        if ui.add_enabled(on, egui::Button::new(b)).clicked() {
                            decide = Some((ids.clone(), Decision::UpdateDesign));
                            ui.close();
                        }
                        if ui.add_enabled(on, egui::Button::new(c)).clicked() {
                            reverse = Some(ids.clone());
                            ui.close();
                        }
                        if ui.add_enabled(on, egui::Button::new(d)).clicked() {
                            decide = Some((ids.clone(), Decision::NoChange));
                            ui.close();
                        }
                        ui.separator();
                    }
                    if ui.button("Invert Selection").clicked() {
                        invert = true;
                        ui.close();
                    }
                    if ui.button("Expand All").clicked() {
                        fold_all = Some(false);
                        ui.close();
                    }
                    if ui.button("Contract All").clicked() {
                        fold_all = Some(true);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(id.is_some(), egui::Button::new("Cross Probe"))
                        .clicked()
                    {
                        if let Some(id) = id {
                            *act = Some(Act::Probe(id, Side::Design));
                        }
                        ui.close();
                    }
                };
                let avail = ui.available_height() - 3.0 * row_h - 16.0;
                egui::ScrollArea::vertical()
                    .id_salt("differences_rows")
                    .max_height(avail.max(120.0))
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, lines.len(), |ui, range| {
                        for line in &lines[range] {
                            match *line {
                                DiffLine::Group(t) => {
                                    let n = w.of_type(t).len();
                                    let folded = w.collapsed.contains(&t);
                                    let r = ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if triangle(ui, row_h, folded) {
                                            fold = Some(t);
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(format!("{} ({n})", t.title()))
                                                    .strong(),
                                            )
                                            .selectable(false)
                                            .sense(egui::Sense::click()),
                                        )
                                    });
                                    r.inner.context_menu(|ui| menu(ui, &w, None, t, &mut act));
                                }
                                DiffLine::Row(id) => {
                                    let Some(d) = w.diffs.get(id).cloned() else {
                                        continue;
                                    };
                                    let selected = w.selected.contains(&id);
                                    let (action, object, doc) = w.diffs.action(id);
                                    let doc = match doc {
                                        Some(true) => board_name.clone(),
                                        Some(false) => d
                                            .to_design
                                            .as_ref()
                                            .map(|s| file_name(&s.doc).to_string())
                                            .unwrap_or_default(),
                                        None => String::new(),
                                    };
                                    let dim = action == "No Action";
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.add_space(18.0);
                                        for (side, text) in
                                            [(Side::Design, &d.design), (Side::Board, &d.board)]
                                        {
                                            let r = cell(ui, COL_SIDE, row_h, |ui| {
                                                ui.add(
                                                    egui::Button::selectable(
                                                        selected,
                                                        text.clone().unwrap_or_default(),
                                                    )
                                                    .truncate(),
                                                )
                                            })
                                            .on_hover_text(format!(
                                                "#{} {} – double-click: cross probe",
                                                d.id,
                                                d.label()
                                            ));
                                            if r.double_clicked() {
                                                act = Some(Act::Probe(id, side));
                                            } else if r.clicked() {
                                                let m = ui.input(|i| i.modifiers);
                                                clicks.push((id, m.command || m.ctrl, m.shift));
                                            }
                                            r.context_menu(|ui| menu(ui, &w, Some(id), d.ty, &mut act));
                                        }
                                        let (text, hover) = w.decision_cell(id);
                                        let dec = cell(ui, COL_DECISION, row_h, |ui| {
                                            ui.add(egui::Button::new(text).truncate())
                                        })
                                        .on_hover_text(hover);
                                        if dec.clicked() {
                                            popup = Some(id);
                                        }
                                        let txt = |s: String| {
                                            let t = egui::RichText::new(s);
                                            if dim {
                                                t.weak()
                                            } else {
                                                t
                                            }
                                        };
                                        cell(ui, COL_ACTION, row_h, |ui| {
                                            ui.add(
                                                egui::Label::new(txt(action.to_string()))
                                                    .truncate()
                                                    .selectable(false),
                                            )
                                        });
                                        cell(ui, COL_OBJECT, row_h, |ui| {
                                            ui.add(
                                                egui::Label::new(txt(object.clone()))
                                                    .truncate()
                                                    .selectable(false),
                                            )
                                        })
                                        .on_hover_text(object.clone());
                                        ui.add(
                                            egui::Label::new(txt(doc))
                                                .truncate()
                                                .selectable(false),
                                        );
                                    });
                                }
                            }
                        }
                    });
                for (id, ctrl, shift) in clicks {
                    w.click(id, ctrl, shift);
                }
                if let Some(t) = fold {
                    if !w.collapsed.remove(&t) {
                        w.collapsed.insert(t);
                    }
                }
                match fold_all {
                    Some(true) => w.collapsed = DiffType::ALL.into_iter().collect(),
                    Some(false) => w.collapsed.clear(),
                    None => {}
                }
                if invert {
                    let all: BTreeSet<u32> = w.all().into_iter().collect();
                    w.selected = all.difference(&w.selected).copied().collect();
                }
                if let Some((ids, d)) = decide {
                    w.decide(&ids, d);
                }
                if let Some(ids) = reverse {
                    w.reverse(&ids);
                }
                if let Some(id) = popup {
                    w.click(id, false, false);
                    w.deciding = Some(id);
                }
                ui.separator();
                ui.label(format!(
                    "{} differences: {to_board} update {board_name}, {to_design} update {sch_name}, {none} no updates",
                    w.diffs.items.len()
                ));
                if let Some(t) = &w.info {
                    ui.label(t);
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !stale && to_board + to_design > 0,
                            egui::Button::new("Create Engineering Change Order…"),
                        )
                        .on_hover_text("One change order from the decisions: the changes of the board and of the schematic")
                        .on_disabled_hover_text(if stale {
                            "A document changed since this comparison"
                        } else {
                            "Every decision is No Updates – choose a direction for at least one difference"
                        })
                        .clicked()
                    {
                        act = Some(Act::CreateEco);
                    }
                    if ui.button("Report Differences…").clicked() {
                        act = Some(Act::Report);
                    }
                    if ui
                        .button("Explore Differences")
                        .on_hover_text("Close this window and show the differences in the Differences panel – a click on an object there shows it in its document. The decisions made here are dropped.")
                        .clicked()
                    {
                        act = Some(Act::Explore);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            act = Some(Act::Close);
                        }
                    });
                });
                // Enter on the focused row opens its decision; without a focused row Enter is the default button
                // (Create Engineering Change Order when it can run, else Close – QUEUE Q-104, UX baseline)
                if w.deciding.is_none()
                    && !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    match w.focus {
                        Some(f) => w.deciding = Some(f),
                        None if !stale && to_board + to_design > 0 => act = Some(Act::CreateEco),
                        None => act = Some(Act::Close),
                    }
                }
            });
        // the ECO Decision window of one difference
        if let Some(id) = w.deciding {
            let mut pick: Option<Decision> = None;
            let mut popen = true;
            let label = w.diffs.get(id).map(|d| d.label()).unwrap_or_default();
            let cur = w.diffs.get(id).map(|d| d.decision);
            let p = crate::prompt_window(ui.ctx(), "ECO Decision")
                .id(egui::Id::new("differences_decision"))
                .open(&mut popen)
                .collapsible(false)
                .resizable(false)
                .default_pos(egui::pos2(420.0, 220.0))
                .show(ui.ctx(), |ui| {
                    ui.label(label);
                    ui.separator();
                    for d in [
                        Decision::UpdateBoard,
                        Decision::UpdateDesign,
                        Decision::NoChange,
                    ] {
                        let can = w.diffs.can(id, d);
                        let text = decision_text(d, &sch_name, &board_name);
                        let b = ui.add_enabled(
                            can.is_ok(),
                            egui::Button::selectable(cur == Some(d), text),
                        );
                        let b = match &can {
                            Err(e) => b.on_disabled_hover_text(e.clone()),
                            Ok(()) => b,
                        };
                        if b.clicked() {
                            pick = Some(d);
                        }
                        if let Err(e) = can {
                            ui.weak(format!("    {e}"));
                        }
                    }
                });
            crate::esc_closes(ui.ctx(), &p, &mut popen);
            if let Some(d) = pick {
                w.decide(&[id], d);
                w.deciding = None;
            } else if !popen {
                w.deciding = None;
            }
        } else {
            crate::esc_closes(ui.ctx(), &dlg, &mut open);
        }
        let close = !open || matches!(act, Some(Act::Close));
        self.differences = Some(w);
        match act {
            Some(Act::CreateEco) => {
                self.differences_create_eco();
            }
            Some(Act::Report) => {
                self.differences_report();
            }
            Some(Act::Explore) => self.differences_explore(),
            Some(Act::Probe(id, side)) => {
                self.differences_probe(id, side);
            }
            Some(Act::Close) | None => {}
        }
        if close {
            self.differences = None;
        }
    }

    /// Documents Advanced Mode offers: "" (the project), every PCB document and every netlist of the project.
    pub(crate) fn compare_docs(&self) -> Vec<String> {
        let mut v = vec![String::new()];
        v.extend(self.pcb_docs());
        if let Some(p) = self.project.as_ref() {
            v.extend(
                p.project
                    .documents
                    .iter()
                    .filter(|d| d.path.to_ascii_lowercase().ends_with(".net"))
                    .map(|d| d.path.clone()),
            );
        }
        v
    }

    /// Projects panel right-click › Show Differences… (QUEUE Q-104): on the project or a sheet = Project › Show
    /// Differences… with the Choose Documents to Compare window; on a board or a netlist = that window in Advanced
    /// Mode with the document on the left.
    pub fn show_differences_of(&mut self, doc: &str) {
        if self.project.is_none() {
            return;
        }
        let boards = self.pcb_docs();
        let docs = self.compare_docs();
        let pick = self
            .eco_default_board()
            .and_then(|b| boards.iter().position(|x| *x == b))
            .unwrap_or(0);
        let mut c = ChooseBoard::new(boards, pick, docs);
        if let Some(i) = c.docs.iter().position(|d| !d.is_empty() && d == doc) {
            c.advanced = true;
            c.left = i;
            c.right = 0;
        }
        self.differences_choose = Some(c);
    }

    /// A side of an Advanced Mode comparison: (column name, snapshot, board of the project it probes into).
    fn compare_side(
        &mut self,
        doc: &str,
        file: &str,
    ) -> Result<(String, compare::Snapshot, Option<String>), String> {
        if !file.trim().is_empty() {
            let dir = self
                .project
                .as_ref()
                .map(|p| p.dir.clone())
                .unwrap_or_default();
            let path =
                crate::adddoc::existing_input(&dir, file).ok_or("type the path of the file")?;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let lower = name.to_ascii_lowercase();
            let snap = if lower.ends_with(".pcbdoc") {
                let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                compare::Snapshot::of_board(&b)
            } else if lower.ends_with(".net") {
                let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                compare::Snapshot::of_protel(&String::from_utf8_lossy(&t))
            } else {
                return Err(format!(
                    "{name}: only PCB documents and Protel netlists (.NET) can be compared"
                ));
            };
            return Ok((name, snap, None));
        }
        if doc.is_empty() {
            let (design, _) = self.eco_design()?;
            return Ok((
                self.top_sheet_name(),
                compare::Snapshot::of_design(&design),
                None,
            ));
        }
        let name = file_name(doc).to_string();
        if doc.to_ascii_lowercase().ends_with(".net") {
            let path = self
                .project
                .as_ref()
                .ok_or("no project is open")?
                .resolve(doc);
            let t = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok((
                name,
                compare::Snapshot::of_protel(&String::from_utf8_lossy(&t)),
                None,
            ));
        }
        let p = self.project.as_mut().ok_or("no project is open")?;
        let lb = p.load_board(doc).as_ref().map_err(|e| e.clone())?;
        Ok((
            name,
            compare::Snapshot::of_board(lb.board()),
            Some(doc.to_string()),
        ))
    }

    /// OK of Choose Documents to Compare in Advanced Mode. The project against one of its boards is the ordinary
    /// comparison with decisions; any other pair is shown with every decision greyed. Returns the number of
    /// differences.
    pub fn compare_documents(
        &mut self,
        left: &str,
        left_file: &str,
        right: &str,
        right_file: &str,
    ) -> Result<usize, String> {
        let plain = left_file.trim().is_empty() && right_file.trim().is_empty();
        let is_board = |d: &str| {
            d.to_ascii_lowercase().ends_with(".pcbdoc")
                || d.to_ascii_lowercase().ends_with(".kicad_pcb")
        };
        if plain && left.is_empty() && is_board(right) {
            return self
                .open_differences(right)
                .ok_or_else(|| "see Messages".to_string());
        }
        if plain && right.is_empty() && is_board(left) {
            return self
                .open_differences(left)
                .ok_or_else(|| "see Messages".to_string());
        }
        if plain && left == right {
            return Err("choose two different documents".into());
        }
        let (ln, ls, lb) = self.compare_side(left, left_file)?;
        let (rn, rs, rb) = self.compare_side(right, right_file)?;
        let (opts, _) = self.sync_options();
        let diffs = compare::compare_snapshots(&ls, &rs, &opts);
        let n = diffs.items.len();
        if n == 0 {
            let text = format!("Show Differences: {ln} and {rn} have no differences");
            self.messages.push(format!(
                "{text} ({} components, {} nets compared)",
                diffs.compared.0, diffs.compared.1
            ));
            self.toast = Some(crate::toast::Toast::new(text, crate::toast::ToastKind::Ok));
            return Ok(0);
        }
        self.toast = None;
        self.differences_panel = None;
        self.differences = Some(DiffWindow {
            board: rb.clone().or(lb.clone()).unwrap_or_default(),
            schematic: ln.clone(),
            design: std::sync::Arc::new(tr_conn::Netlist::default()),
            sheet_order: Vec::new(),
            diffs,
            collapsed: BTreeSet::new(),
            selected: BTreeSet::new(),
            focus: None,
            revision: 0,
            sheet_revs: BTreeMap::new(),
            info: Some("Advanced Mode: the differences are shown, not changed".to_string()),
            deciding: None,
            advanced: Some(Advanced {
                left: ln,
                right: rn,
                left_board: lb,
                right_board: rb,
            }),
        });
        Ok(n)
    }

    /// Choose Documents to Compare: the project on the left, its boards on the right; Advanced Mode: any document of
    /// the project (or a file outside it) on either side.
    fn choose_board_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut c) = self.differences_choose.take() else {
            return;
        };
        let mut open = true;
        let mut go: Option<bool> = None;
        let prj = self.project_file_name();
        let typing = ui.ctx().egui_wants_keyboard_input();
        let dlg = crate::dialog_window(ui.ctx(), "Choose Documents to Compare")
            .id(egui::Id::new("differences_choose"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(260.0, 160.0))
            .show(ui.ctx(), |ui| {
                ui.checkbox(&mut c.advanced, "Advanced Mode")
                    .on_hover_text("Compare any two documents: the project, a PCB document, a netlist, or a file outside the project");
                ui.separator();
                if !c.advanced {
                    egui::Grid::new("differences_choose_grid")
                        .num_columns(2)
                        .spacing([24.0, 4.0])
                        .show(ui, |ui| {
                            ui.strong("Project");
                            ui.strong("PCB document");
                            ui.end_row();
                            for (i, b) in c.boards.iter().enumerate() {
                                if i == 0 {
                                    ui.label(prj.as_str());
                                } else {
                                    ui.label("");
                                }
                                if ui.selectable_label(c.pick == i, file_name(b)).clicked() {
                                    c.pick = i;
                                }
                                ui.end_row();
                            }
                        });
                } else {
                    let label = |d: &str| {
                        if d.is_empty() {
                            format!("{prj} (project)")
                        } else {
                            file_name(d).to_string()
                        }
                    };
                    ui.horizontal_top(|ui| {
                        for (title, pick, file, salt) in [
                            ("First document", &mut c.left, &mut c.left_file, "adv_left"),
                            ("Second document", &mut c.right, &mut c.right_file, "adv_right"),
                        ] {
                            ui.vertical(|ui| {
                                ui.push_id(salt, |ui| {
                                    ui.strong(title);
                                    for (i, d) in c.docs.iter().enumerate() {
                                        if ui
                                            .selectable_label(*pick == i && file.trim().is_empty(), label(d))
                                            .clicked()
                                        {
                                            *pick = i;
                                            file.clear();
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        ui.label(if salt == "adv_left" { "First file:" } else { "Second file:" })
                                            .on_hover_text("A file outside the project instead of the document chosen above");
                                        ui.add(egui::TextEdit::singleline(file).desired_width(220.0))
                                            .on_hover_text("PcbDoc or Protel netlist (.NET) – an absolute path or relative to the project folder");
                                    });
                                });
                            });
                            ui.add_space(16.0);
                        }
                    });
                }
                if let Some(e) = &c.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        go = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        go = Some(false);
                    }
                });
                if !typing && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = Some(true);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        match go {
            Some(true) if c.advanced => {
                let l = c.docs.get(c.left).cloned().unwrap_or_default();
                let r = c.docs.get(c.right).cloned().unwrap_or_default();
                let (lf, rf) = (c.left_file.clone(), c.right_file.clone());
                if let Err(e) = self.compare_documents(&l, &lf, &r, &rf) {
                    self.messages.push(format!("[Error] Show Differences: {e}"));
                    c.error = Some(e);
                    self.differences_choose = Some(c);
                }
            }
            Some(true) => {
                if let Some(b) = c.boards.get(c.pick).cloned() {
                    self.open_differences(&b);
                }
            }
            Some(false) => {}
            None if open => self.differences_choose = Some(c),
            None => {}
        }
    }
}

/// The Differences panel: the tree of the comparison that Explore Differences handed over.
pub(crate) fn panel_ui(
    ui: &mut egui::Ui,
    data: &mut Option<PanelData>,
    project: Option<&crate::project::OpenProject>,
) -> Option<PanelAct> {
    let Some(pd) = data.as_mut() else {
        ui.add_space(6.0);
        ui.weak("No comparison yet – Project › Show Differences…");
        return None;
    };
    let stale = pd.advanced.is_none()
        && project.is_none_or(|p| stale(p, &pd.board, pd.revision, &pd.sheet_revs));
    let board_name = match &pd.advanced {
        Some(a) => a.right.clone(),
        None => file_name(&pd.board).to_string(),
    };
    let mut probe: Option<(u32, Side)> = None;
    let mut again = false;
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!(
            "Differences between {} and {board_name} ({})",
            pd.schematic,
            pd.diffs.items.len()
        ));
    });
    if stale {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "stale – a compared document was edited since this comparison",
            );
            if ui
                .button("Compare again")
                .on_hover_text("Project › Show Differences… for this board")
                .clicked()
            {
                again = true;
            }
        });
    }
    if pd.diffs.is_empty() {
        ui.weak("No differences.");
    }
    ui.separator();
    let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
    egui::ScrollArea::vertical()
        .id_salt("differences_panel")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let groups: Vec<(DiffType, Vec<compare::Difference>)> = pd
                .diffs
                .groups()
                .into_iter()
                .map(|(t, v)| (t, v.into_iter().cloned().collect()))
                .collect();
            for (t, rows) in groups {
                let folded = pd.collapsed.contains(&t);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if triangle(ui, row_h, folded) {
                        if folded {
                            pd.collapsed.remove(&t);
                        } else {
                            pd.collapsed.insert(t);
                        }
                    }
                    ui.strong(format!("{} ({})", t.title(), rows.len()));
                });
                if folded {
                    continue;
                }
                for d in rows {
                    let dfold = pd.folded.contains(&d.id);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add_space(14.0);
                        if triangle(ui, row_h, dfold) {
                            if dfold {
                                pd.folded.remove(&d.id);
                            } else {
                                pd.folded.insert(d.id);
                            }
                        }
                        ui.add(egui::Label::new(d.label()).truncate());
                    });
                    if dfold {
                        continue;
                    }
                    for (side, text, has, name) in [
                        (
                            Side::Design,
                            &d.design,
                            d.probe_design.is_some(),
                            pd.schematic.as_str(),
                        ),
                        (
                            Side::Board,
                            &d.board,
                            d.probe_board.is_some(),
                            board_name.as_str(),
                        ),
                    ] {
                        let Some(text) = text else { continue };
                        ui.horizontal(|ui| {
                            ui.add_space(46.0);
                            let on = pd.selected == Some((d.id, side));
                            let r = ui
                                .add_enabled(
                                    has,
                                    egui::Button::selectable(on, format!("{name}: {text}"))
                                        .truncate(),
                                )
                                .on_hover_text("Click: show the object in its document")
                                .on_disabled_hover_text("No object to show for this entry");
                            if r.clicked() {
                                probe = Some((d.id, side));
                            }
                        });
                    }
                    for c in &d.children {
                        ui.horizontal(|ui| {
                            ui.add_space(46.0);
                            ui.weak(c);
                        });
                    }
                }
            }
        });
    if again {
        return Some(PanelAct::CompareAgain(pd.board.clone()));
    }
    probe.map(|(id, side)| PanelAct::Probe(id, side))
}
