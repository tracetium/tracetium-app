//! Comparator / ECO Generation project options at work, the net Match windows, the annotation file of board-level
//! designators, variant rows that follow a designator and Project › Show Physical Differences (QUEUE Q-104).
//!
//! * Every comparison (Update PCB Document, Update Schematics, Show Differences) reads the project file's
//!   `[Difference Levels]`, `[Modification Levels]`, `[Comparison Options]` and `[Design]` pin-swap keys
//!   (`tr_conn::sync::SyncOptions::from_prjpcb`).
//! * Net matching with Show Manual Matching Dialog = For unmatched objects: when design nets and board nets are
//!   left unmatched, "Match Manually?" asks; Yes opens "Match Nets" (unmatched reference / target lists, `>` `<`
//!   `<<`, Matched Pairs, Continue / Cancel). Continue runs the command again with the pairs matched first.
//! * Board-level designators of components of repeated sheets live in `<project>.tr-annotation` next to the
//!   project file – our own format (`tr_conn::parse_board_designators`), NOT the reference tool's `.Annotation`
//!   file, whose format is unknown (no such file in the corpus). Compiling applies it.
//! * KB-0145: a designator taken back from the board renames the `Variation<n>` / `ParamDesignator<n>` rows of the
//!   project's variants that belong to the component (by unique id path, else by the old designator).
//! * Show Physical Differences: the active sheet / board as it is in the editor against its saved file (or another
//!   file of the same kind) – `tr_edit::versions` – shown in the Differences panel; a click shows the place.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tr_conn::sync::{ChangeKind, ChangeList, SyncOptions};
use tr_edit::versions::{Change, Difference, ObjRef};

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The command a Match Nets window belongs to (run again by Continue).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchPurpose {
    UpdatePcb(String),
    ShowDifferences(String),
}

/// "Match Manually?" (`asking`) and then the Match Nets window.
#[derive(Debug, Clone)]
pub struct NetMatch {
    pub purpose: MatchPurpose,
    pub asking: bool,
    /// Unmatched reference objects (design nets) and unmatched target objects (board nets).
    pub design: Vec<String>,
    pub board: Vec<String>,
    /// Matched pairs (design, board).
    pub pairs: Vec<(String, String)>,
    pub pick_design: Option<usize>,
    pub pick_board: Option<usize>,
    pub pick_pair: Option<usize>,
}

impl NetMatch {
    /// `>`: match the selected design net with the selected board net.
    pub fn match_selected(&mut self) -> bool {
        let (Some(d), Some(b)) = (self.pick_design, self.pick_board) else {
            return false;
        };
        if d >= self.design.len() || b >= self.board.len() {
            return false;
        }
        let pair = (self.design.remove(d), self.board.remove(b));
        self.pairs.push(pair);
        self.pick_design = None;
        self.pick_board = None;
        true
    }
    /// `<`: unmatch the selected pair.
    pub fn unmatch_selected(&mut self) -> bool {
        let Some(i) = self.pick_pair.filter(|i| *i < self.pairs.len()) else {
            return false;
        };
        let (d, b) = self.pairs.remove(i);
        self.design.push(d);
        self.board.push(b);
        self.design.sort();
        self.board.sort();
        self.pick_pair = None;
        true
    }
    /// `<<`: unmatch every pair.
    pub fn unmatch_all(&mut self) {
        while !self.pairs.is_empty() {
            self.pick_pair = Some(0);
            self.unmatch_selected();
        }
    }
}

/// Design nets the list adds and board nets that no design net takes (by members or by name) – what the Match
/// Nets window offers. Empty on one side = nothing to match by hand.
pub fn unmatched_nets(
    list: &ChangeList,
    board: &tr_model::Board,
    design: &tr_conn::Netlist,
) -> (Vec<String>, Vec<String>) {
    let design_nets: BTreeSet<&str> = design
        .components
        .iter()
        .flat_map(|c| c.pins.iter().filter_map(|(_, n)| n.as_deref()))
        .collect();
    let mut added: Vec<String> = Vec::new();
    let mut renamed: BTreeSet<&str> = BTreeSet::new();
    for c in &list.changes {
        match &c.kind {
            ChangeKind::AddNet { name } => added.push(name.clone()),
            ChangeKind::ChangeNetName { from, .. } => {
                renamed.insert(from.as_str());
            }
            _ => {}
        }
    }
    let mut left: Vec<String> = board
        .nets()
        .iter()
        // paired: renamed, or a design net of its name exists and is not added (it took this board net)
        .filter(|n| {
            !renamed.contains(n.name.as_str())
                && (!design_nets.contains(n.name.as_str()) || added.contains(&n.name))
        })
        .filter(|n| board.pads().iter().any(|p| p.net == Some(n.id)))
        .map(|n| n.name.clone())
        .collect();
    added.sort();
    left.sort();
    (added, left)
}

/// Project text with the variant rows of a component renamed `old` → `new`: `Variation<n>` rows whose `UniqueId` is
/// one of `uid_paths` or whose `Designator` is `old`, and `ParamDesignator<n>` = `old`.
/// Returns the new text and the number of rows changed; the other lines stay byte for byte.
pub fn rename_variant_rows(
    text: &str,
    uid_paths: &[String],
    old: &str,
    new: &str,
) -> (String, usize) {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut n = 0;
    let mut inside = false;
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            inside = sec
                .strip_prefix("ProjectVariant")
                .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()));
            out.push(raw.to_string());
            continue;
        }
        if inside {
            if let Some((k, v)) = line.split_once('=') {
                let num = |p: &str| {
                    k.strip_prefix(p)
                        .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
                };
                if num("Variation") {
                    let fields: Vec<(&str, &str)> = v
                        .split('|')
                        .map(|f| f.split_once('=').unwrap_or((f, "")))
                        .collect();
                    let get = |name: &str| {
                        fields
                            .iter()
                            .find(|(a, _)| a.eq_ignore_ascii_case(name))
                            .map(|(_, b)| *b)
                    };
                    // by unique id path; else by the old designator (unique in the design – a row whose id path is
                    // out of date still names the component by it)
                    let mine = get("UniqueId")
                        .filter(|u| !u.is_empty())
                        .is_some_and(|u| uid_paths.iter().any(|p| p.eq_ignore_ascii_case(u)))
                        || get("Designator") == Some(old);
                    if mine && get("Designator") != Some(new) {
                        let joined: Vec<String> = fields
                            .iter()
                            .map(|(a, b)| {
                                if a.eq_ignore_ascii_case("Designator") {
                                    format!("{a}={new}")
                                } else if b.is_empty() && !v.contains(&format!("{a}=")) {
                                    a.to_string()
                                } else {
                                    format!("{a}={b}")
                                }
                            })
                            .collect();
                        out.push(format!("{k}={}", joined.join("|")));
                        n += 1;
                        continue;
                    }
                } else if num("ParamDesignator") && v == old {
                    out.push(format!("{k}={new}"));
                    n += 1;
                    continue;
                }
            }
        }
        out.push(raw.to_string());
    }
    let mut s = out.join(eol);
    if text.ends_with('\n') {
        s.push_str(eol);
    }
    (s, n)
}

/// The physical comparison the Differences panel shows.
#[derive(Debug, Clone)]
pub struct PhysicalData {
    /// The document as it is in the editor.
    pub doc: String,
    /// What was typed for the second version (empty: the saved file).
    pub other: String,
    /// Name of the second version ("<file> (saved)" or another file's name).
    pub second: String,
    /// The versions whose files could not be read as a whole, one line each.
    pub incomplete: Vec<String>,
    /// The second version is the old one, the document in the editor the new one.
    pub items: Vec<Difference>,
    pub collapsed: BTreeSet<Change>,
    pub selected: Option<usize>,
    /// Editor revision the comparison was made at.
    pub revision: u64,
}

/// Project › Show Physical Differences…: which second version.
#[derive(Debug, Clone)]
pub struct PhysChoose {
    pub doc: String,
    /// Empty = the document's saved file; else a typed path (relative = to the project folder).
    pub other: String,
    pub error: Option<String>,
}

impl crate::TracetiumApp {
    /// Text of the project file ("" when it cannot be read).
    pub(crate) fn project_file_text(&self) -> String {
        self.project
            .as_ref()
            .and_then(|p| std::fs::read(&p.file).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    }

    /// The comparison options of the open project, with the net pairs of a Match Nets window when one was just
    /// continued; the flag says whether such pairs (possibly none – "No" of Match Manually?) were given.
    pub(crate) fn sync_options(&mut self) -> (SyncOptions, bool) {
        let mut o = SyncOptions::from_prjpcb(&self.project_file_text());
        match self.manual_net_pairs.take() {
            Some(p) => {
                o.net_pairs = p;
                (o, true)
            }
            None => (o, false),
        }
    }

    /// `<project folder>/<project stem>.tr-annotation`.
    pub fn annotation_file(&self) -> Option<PathBuf> {
        let p = self.project.as_ref()?;
        let stem = p.file.file_stem()?.to_string_lossy().to_string();
        Some(p.dir.join(format!("{stem}.tr-annotation")))
    }

    /// The board-level designators of the annotation file (empty without one).
    pub fn board_designators(&self) -> BTreeMap<String, String> {
        self.annotation_file()
            .and_then(|f| std::fs::read(f).ok())
            .map(|b| tr_conn::parse_board_designators(&String::from_utf8_lossy(&b)))
            .unwrap_or_default()
    }

    /// Store board-level designators (uid path → designator) in the annotation file. Returns the number stored.
    pub fn store_board_designators(&mut self, set: &[(String, String)]) -> Result<usize, String> {
        let Some(f) = self.annotation_file() else {
            return Err("no project is open".into());
        };
        let mut map = self.board_designators();
        for (u, d) in set {
            map.insert(u.clone(), d.clone());
        }
        std::fs::write(&f, tr_conn::board_designators_text(&map))
            .map_err(|e| format!("{}: {e}", f.display()))?;
        Ok(set.len())
    }

    /// KB-0145: the variant rows of a component follow its new designator (project file rewritten when needed).
    pub(crate) fn variants_follow(&mut self, uid_paths: &[String], old: &str, new: &str) -> usize {
        let Some(file) = self.project.as_ref().map(|p| p.file.clone()) else {
            return 0;
        };
        let mut changed = 0;
        let r = tr_io_refeda::project::rewrite_project_file(&file, |t| {
            let (s, n) = rename_variant_rows(t, uid_paths, old, new);
            changed = n;
            Ok(s)
        });
        match r {
            Ok(()) if changed > 0 => {
                self.messages.push(format!(
                    "Variants: {changed} row(s) follow {old} -> {new} in {}",
                    self.project_file_name()
                ));
                changed
            }
            Ok(()) => 0,
            Err(e) => {
                self.messages.push(format!(
                    "[Error] Variants: the project file was not written – {e}"
                ));
                0
            }
        }
    }

    /// Ask "Match Manually?" when the options say so and nets are left on both sides. True = the window opened
    /// (the command waits for it).
    pub(crate) fn ask_net_match(
        &mut self,
        purpose: MatchPurpose,
        opts: &SyncOptions,
        manual: bool,
        list: &ChangeList,
        board: &tr_model::Board,
        design: &tr_conn::Netlist,
    ) -> bool {
        if manual || !opts.show_net_match() {
            return false;
        }
        let (d, b) = unmatched_nets(list, board, design);
        if d.is_empty() || b.is_empty() {
            return false;
        }
        self.toast = None;
        self.net_match = Some(NetMatch {
            purpose,
            asking: true,
            design: d,
            board: b,
            pairs: Vec::new(),
            pick_design: None,
            pick_board: None,
            pick_pair: None,
        });
        true
    }

    /// Continue (`Some(pairs)`) or No (`Some(empty)`) of the net match windows: the command runs again.
    pub fn net_match_continue(&mut self, pairs: Vec<(String, String)>) {
        let Some(w) = self.net_match.take() else {
            return;
        };
        if !pairs.is_empty() {
            let list: Vec<String> = pairs.iter().map(|(d, b)| format!("{d} = {b}")).collect();
            self.messages.push(format!(
                "Match Nets: {} pair(s) matched by hand – {}",
                pairs.len(),
                list.join(", ")
            ));
        }
        self.manual_net_pairs = Some(pairs);
        match w.purpose {
            MatchPurpose::UpdatePcb(b) => {
                self.open_eco(&b);
            }
            MatchPurpose::ShowDifferences(b) => {
                self.open_differences(&b);
            }
        }
        self.manual_net_pairs = None;
    }

    /// The Match Manually? and Match Nets windows.
    pub(crate) fn net_match_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.net_match.take() else {
            return;
        };
        let mut open = true;
        let mut done: Option<Option<Vec<(String, String)>>> = None;
        let typing = ui.ctx().egui_wants_keyboard_input();
        let enter = !typing && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if w.asking {
            let dlg = crate::prompt_window(ui.ctx(), "Match Manually?")
                .id(egui::Id::new("net_match_ask"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_pos(egui::pos2(300.0, 200.0))
                .show(ui.ctx(), |ui| {
                    ui.label(format!(
                        "{} design net(s) and {} board net(s) could not be matched by their members or names.",
                        w.design.len(),
                        w.board.len()
                    ));
                    ui.label("Match them manually? No = the design nets are added and the board nets lose their pins.");
                    ui.horizontal(|ui| {
                        if ui.button("Yes").clicked() || enter {
                            w.asking = false;
                        }
                        if ui.button("No").clicked() {
                            done = Some(Some(Vec::new()));
                        }
                    });
                });
            crate::esc_closes(ui.ctx(), &dlg, &mut open);
        } else {
            let dlg = crate::dialog_window(ui.ctx(), "Match Nets")
                .id(egui::Id::new("net_match"))
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(720.0)
                .default_pos(egui::pos2(200.0, 140.0))
                .show(ui.ctx(), |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.strong("Unmatched Reference Objects (schematic)");
                            egui::ScrollArea::vertical()
                                .id_salt("nm_design")
                                .max_height(220.0)
                                .show(ui, |ui| {
                                    for (i, n) in w.design.iter().enumerate() {
                                        if ui.selectable_label(w.pick_design == Some(i), n).clicked() {
                                            w.pick_design = Some(i);
                                        }
                                    }
                                });
                        });
                        ui.vertical(|ui| {
                            ui.strong("Unmatched Target Objects (board)");
                            egui::ScrollArea::vertical()
                                .id_salt("nm_board")
                                .max_height(220.0)
                                .show(ui, |ui| {
                                    for (i, n) in w.board.iter().enumerate() {
                                        if ui.selectable_label(w.pick_board == Some(i), n).clicked() {
                                            w.pick_board = Some(i);
                                        }
                                    }
                                });
                        });
                        ui.vertical(|ui| {
                            ui.add_space(20.0);
                            if ui
                                .add_enabled(w.pick_design.is_some() && w.pick_board.is_some(), egui::Button::new(">"))
                                .on_hover_text("Match the selected nets")
                                .clicked()
                            {
                                w.match_selected();
                            }
                            if ui
                                .add_enabled(w.pick_pair.is_some(), egui::Button::new("<"))
                                .on_hover_text("Unmatch the selected pair")
                                .clicked()
                            {
                                w.unmatch_selected();
                            }
                            if ui
                                .add_enabled(!w.pairs.is_empty(), egui::Button::new("<<"))
                                .on_hover_text("Unmatch every pair")
                                .clicked()
                            {
                                w.unmatch_all();
                            }
                        });
                        ui.vertical(|ui| {
                            ui.strong("Matched Pairs");
                            for (i, (d, b)) in w.pairs.iter().enumerate() {
                                if ui
                                    .selectable_label(w.pick_pair == Some(i), format!("{d} = {b}"))
                                    .clicked()
                                {
                                    w.pick_pair = Some(i);
                                }
                            }
                        });
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .button("Continue")
                            .on_hover_text("Compare again with these pairs: a matched pair is renamed instead of added and removed")
                            .clicked()
                            || enter
                        {
                            done = Some(Some(w.pairs.clone()));
                        }
                        if ui.button("Cancel").clicked() {
                            done = Some(None);
                        }
                    });
                });
            crate::esc_closes(ui.ctx(), &dlg, &mut open);
        }
        match done {
            Some(Some(pairs)) => {
                self.net_match = Some(w);
                self.net_match_continue(pairs);
            }
            Some(None) => {
                self.messages
                    .push("Match Nets: cancelled – nothing compared".to_string());
            }
            None if open => self.net_match = Some(w),
            None => {}
        }
    }

    /// Project › Show Physical Differences…: a sheet or board active → choose the second version; else the logical
    /// comparison of the project in the Differences panel.
    pub fn show_physical_differences_command(&mut self) {
        let Some(doc) = self.active_doc.clone() else {
            self.physical_logical();
            return;
        };
        let lower = doc.to_ascii_lowercase();
        if lower.ends_with(".schdoc") || lower.ends_with(".pcbdoc") {
            self.physical_choose = Some(PhysChoose {
                doc,
                other: String::new(),
                error: None,
            });
        } else {
            self.physical_logical();
        }
    }

    /// Show Physical Differences on the project: Show Differences straight into the panel.
    fn physical_logical(&mut self) {
        let boards = self.pcb_docs();
        let Some(b) = self.eco_default_board().or_else(|| boards.first().cloned()) else {
            self.messages.push(
                "[Error] Show Physical Differences: the project has no PCB document".to_string(),
            );
            return;
        };
        if self.open_differences(&b).is_some_and(|n| n > 0) {
            self.differences_explore();
        }
    }

    /// Compare the active document with its second version and fill the Differences panel. Returns the number of
    /// physical differences (`Err`: why not).
    pub fn physical_compare(&mut self, doc: &str, other: &str) -> Result<usize, String> {
        let p = self.project.as_mut().ok_or("no project is open")?;
        let path = if other.trim().is_empty() {
            p.resolve(doc)
        } else {
            crate::adddoc::existing_input(&p.dir, other).ok_or("type the path of the other file")?
        };
        let second = if other.trim().is_empty() {
            format!("{} (saved)", file_name(doc))
        } else {
            path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        let lower = doc.to_ascii_lowercase();
        let gaps: Vec<String>;
        let (items, revision) = if lower.ends_with(".pcbdoc") {
            if !path
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".pcbdoc")
            {
                return Err(format!("{} is no PCB document", path.display()));
            }
            let (b2, stats) = tr_io_refeda::pcbdoc::read_pcbdoc(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            gaps = stats.skipped.into_iter().chain(stats.notes).collect();
            let lb = p.load_board(doc).as_ref().map_err(|e| e.clone())?;
            (tr_edit::versions::boards(&b2, lb.board()), lb.ed.revision)
        } else {
            if !path
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".schdoc")
            {
                return Err(format!("{} is no schematic document", path.display()));
            }
            let (s2, notes) = std::fs::read(&path)
                .map_err(|e| crate::open_input::readable_io_error(&e, &path))
                .and_then(|bytes| {
                    tr_io_refeda::schdoc::read_schdoc_bytes_reported(&second, &bytes)
                        .map_err(|e| format!("{}: {e}", path.display()))
                })?;
            gaps = notes;
            p.load(doc)?;
            let ed = p.editor(doc).ok_or("the sheet is not open for editing")?;
            // the sheet as its file would hold it: the values a record carries are set when it is written
            let (stored, ids) = crate::compare_versions::stored_sheet(&ed.sheet)?;
            let mut items = tr_edit::versions::sheets(&s2, &stored);
            for d in &mut items {
                if let Some(ObjRef::Sheet(id)) = &mut d.new {
                    *id = *ids
                        .get(id.0 as usize)
                        .ok_or("the sheet changed while it was compared")?;
                }
            }
            (items, ed.revision)
        };
        let n = items.len();
        let gaps: Vec<_> = gaps.into_iter().map(Into::into).collect();
        let own = crate::compare_versions::gaps_of(&p.resolve(doc));
        let incomplete: Vec<String> = [
            crate::compare_versions::said_gaps(&second, &gaps),
            crate::compare_versions::said_gaps(file_name(doc), &own),
        ]
        .into_iter()
        .flatten()
        .collect();
        self.messages.push(format!(
            "Show Physical Differences: {} and {second} – {n} difference(s)",
            file_name(doc)
        ));
        let warn = |g: &String| format!("[Warning] Show Physical Differences: {g}");
        self.messages.extend(incomplete.iter().map(warn));
        self.physical_panel = Some(PhysicalData {
            incomplete,
            doc: doc.to_string(),
            other: other.to_string(),
            second,
            items,
            collapsed: BTreeSet::new(),
            selected: None,
            revision,
        });
        self.differences_panel = None;
        self.show_panel(crate::Tab::Differences);
        Ok(n)
    }

    /// Click on a physical difference: its place in the open document (the object selected when the editor has it).
    pub fn physical_probe(&mut self, i: usize) -> bool {
        let Some(pd) = self.physical_panel.as_mut() else {
            return false;
        };
        pd.selected = Some(i);
        let Some(d) = pd.items.get(i).cloned() else {
            return false;
        };
        let doc = pd.doc.clone();
        let board = doc.to_ascii_lowercase().ends_with(".pcbdoc");
        let Some(at) = d.at else {
            // a setting of the document: nothing to zoom to
            self.open_document(&doc);
            return true;
        };
        let half = 2_540_000;
        let bbox = tr_model::Rect {
            min: tr_model::Point::new(at.x - half, at.y - half),
            max: tr_model::Point::new(at.x + half, at.y + half),
        };
        // an object only the second version has: its place in the open document
        let target = if board {
            crate::messages::Target::Board {
                doc,
                at,
                bbox,
                layer: None,
                objects: match d.new {
                    Some(ObjRef::Board(id)) => vec![id],
                    _ => Vec::new(),
                },
            }
        } else {
            let (objects, bbox) = match d.new {
                Some(ObjRef::Sheet(id)) => (vec![id], tr_model::Rect::EMPTY),
                _ => (Vec::new(), bbox),
            };
            crate::messages::Target::Sheet { doc, objects, bbox }
        };
        self.show_target(target)
    }

    /// The Choose Versions window of Show Physical Differences.
    pub(crate) fn physical_choose_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut c) = self.physical_choose.take() else {
            return;
        };
        let mut open = true;
        let mut go: Option<bool> = None;
        let typing = ui.ctx().egui_wants_keyboard_input();
        let dlg = crate::dialog_window(ui.ctx(), "Show Physical Differences")
            .id(egui::Id::new("physical_choose"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(260.0, 160.0))
            .show(ui.ctx(), |ui| {
                ui.label(format!("{} as it is in the editor, compared with:", file_name(&c.doc)));
                ui.horizontal(|ui| {
                    ui.label("Other file (empty = its saved file):");
                    ui.add(egui::TextEdit::singleline(&mut c.other).desired_width(320.0))
                        .on_hover_text("A file of the same kind – an absolute path, or relative to the project folder");
                });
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
            Some(true) => {
                let (doc, other) = (c.doc.clone(), c.other.clone());
                if let Err(e) = self.physical_compare(&doc, &other) {
                    self.messages
                        .push(format!("[Error] Show Physical Differences: {e}"));
                    c.error = Some(e);
                    self.physical_choose = Some(c);
                }
            }
            Some(false) => {}
            None if open => self.physical_choose = Some(c),
            None => {}
        }
    }
}

/// The physical comparison in the Differences panel. Returns what was clicked.
pub(crate) fn physical_panel_ui(ui: &mut egui::Ui, pd: &mut PhysicalData) -> Option<crate::Action> {
    let mut click = None;
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!(
            "Physical differences between {} and {} ({})",
            file_name(&pd.doc),
            pd.second,
            pd.items.len()
        ));
        if ui
            .button("Show in a Picture…")
            .on_hover_text(
                "Compare Versions: both versions drawn over each other with the differences marked",
            )
            .clicked()
        {
            click = Some(crate::Action::CompareVersions(
                pd.doc.clone(),
                pd.other.clone(),
            ));
        }
    });
    for gap in &pd.incomplete {
        ui.colored_label(ui.visuals().warn_fg_color, gap);
    }
    if pd.items.is_empty() {
        ui.weak(if pd.incomplete.is_empty() {
            "No differences found in what is compared."
        } else {
            "No differences in what could be read."
        });
    }
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt("physical_panel")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for k in [Change::Added, Change::Removed, Change::Changed] {
                let rows: Vec<usize> = (0..pd.items.len())
                    .filter(|i| pd.items[*i].change == k)
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                let title = match k {
                    Change::Added => {
                        format!("Extra Objects ({}) ({})", file_name(&pd.doc), rows.len())
                    }
                    Change::Removed => {
                        format!("Extra Objects ({}) ({})", pd.second, rows.len())
                    }
                    Change::Changed => format!("Changed Objects ({})", rows.len()),
                };
                let folded = pd.collapsed.contains(&k);
                if ui
                    .selectable_label(
                        false,
                        egui::RichText::new(format!("{} {title}", if folded { "⏵" } else { "⏷" }))
                            .strong(),
                    )
                    .clicked()
                {
                    if folded {
                        pd.collapsed.remove(&k);
                    } else {
                        pd.collapsed.insert(k);
                    }
                }
                if folded {
                    continue;
                }
                for i in rows {
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        if ui
                            .add(
                                egui::Button::selectable(
                                    pd.selected == Some(i),
                                    pd.items[i].summary(),
                                )
                                .truncate(),
                            )
                            .on_hover_text("Click: show the place in the open document")
                            .clicked()
                        {
                            click = Some(crate::Action::PhysicalProbe(i));
                        }
                    });
                }
            }
        });
    click
}

/// `Path` helper for tests: the annotation file next to a project file.
pub fn annotation_file_of(project: &Path) -> PathBuf {
    let stem = project
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    project.with_file_name(format!("{stem}.tr-annotation"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_rows_follow_by_unique_id_and_by_designator() {
        let t = "[Design]\r\n[ProjectVariant1]\r\nDescription=Lite\r\nVariation1=Designator=R1|UniqueId=\\AB\\CD|Kind=1|AlternatePart=\r\nVariation2=Designator=R1|UniqueId=\\XX\\YY|Kind=1|AlternatePart=\r\nVariation3=Designator=R2|Kind=1|AlternatePart=\r\nParamDesignator1=R2\r\n[Other]\r\nParamDesignator1=R2\r\n";
        let (s, n) = rename_variant_rows(t, &["\\AB\\CD".to_string()], "R5", "R7");
        assert_eq!(n, 1);
        assert!(
            s.contains("Variation1=Designator=R7|UniqueId=\\AB\\CD|Kind=1|AlternatePart=\r\n"),
            "{s}"
        );
        assert!(s.contains("Variation2=Designator=R1|"));
        let (s2, n2) = rename_variant_rows(&s, &[], "R2", "R9");
        assert_eq!(n2, 2, "{s2}");
        assert!(s2.contains("Variation3=Designator=R9|Kind=1|AlternatePart=\r\n"));
        assert!(
            s2.contains("[ProjectVariant1]") && s2.ends_with("[Other]\r\nParamDesignator1=R2\r\n")
        );
    }

    #[test]
    fn match_window_pairs_and_unpairs() {
        let mut w = NetMatch {
            purpose: MatchPurpose::UpdatePcb("B.PcbDoc".into()),
            asking: false,
            design: vec!["A".into(), "B".into()],
            board: vec!["X".into()],
            pairs: Vec::new(),
            pick_design: Some(1),
            pick_board: Some(0),
            pick_pair: None,
        };
        assert!(w.match_selected());
        assert_eq!(w.pairs, vec![("B".to_string(), "X".to_string())]);
        assert!(!w.match_selected());
        w.unmatch_all();
        assert!(w.pairs.is_empty() && w.design == ["A", "B"] && w.board == ["X"]);
    }
}
