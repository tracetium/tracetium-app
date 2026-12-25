//! Design › Update PCB Document / Import Changes (QUEUE Q-044, P-sch-pcb-0001, P-sch-pcb-0054): the schematics of the
//! project as they are in the editor are compiled and compared with a board (`tr_conn::sync`); the differences are the
//! rows of the Engineering Change Order window – one change per row with an Enable box, grouped by kind. Validate
//! Changes checks every row that would be executed against the board as it will be after the rows before it; Execute
//! Changes validates and then applies the rows that passed as ONE undo step ("Update PCB Document") of the board.
//! Nothing is saved by itself (D-049 spirit).
//!
//! Footprints ([`EcoFootprints`]): the project's PcbLib / IntLib documents (the library the schematic model names
//! first), the library file the model names in the project folder or beside the library Place › Part last took
//! parts from (an IntLib used there gives its own footprints), then a component of that footprint on the board
//! itself – a board whose libraries are gone still takes a second part of a footprint it holds.
//!
//! Better than the reference tool on purpose (KB "better" rows of the parity notes): a row that needs a disabled
//! row says so instead of failing; a row the board's file cannot store in this version fails Validate with the
//! reason instead of failing the later save; removals of most of the board open disabled under a red line; a change
//! that a fresh comparison would propose again after Execute is reported in Messages.
//!
//! Design › Update Schematics in `<project>` (board editor, QUEUE Q-050, P-sch-pcb-0002): the same window with rows
//! that change the SHEETS – designator, comment and footprint taken from the board (`tr_conn::compare`). A change
//! order may hold both kinds of rows (made from the decisions of the Differences window): board rows first, then
//! sheet rows. Sheet rows are executed as ONE undo step ("Update Schematics") per sheet.

use crate::reader_notes::Part;
use std::collections::{BTreeMap, BTreeSet};
use tr_conn::compare::{self, SchRow, SheetProp};
use tr_conn::sync::{
    self, Change, ChangeKind, ChangeList, Footprint, FootprintSource, Group, Placement, Probe,
};
use tr_io_refeda::pcblib::LibFootprint;
use tr_model::sch::DocKind;

/// Where an Engineering Change Order takes footprints from.
pub struct EcoFootprints {
    /// (library document as the project names it, its footprints) – project order.
    pub libs: Vec<(String, std::sync::Arc<Vec<LibFootprint>>)>,
    /// The board the changes go to (source of last resort).
    pub board: tr_model::Board,
    /// Folders a library named by a model is looked for in: the project folder, then the folder of the library
    /// Place › Part last took parts from.
    pub dirs: Vec<std::path::PathBuf>,
    /// Libraries named by a model and read from the project folder (file name in lower case → footprints).
    extra: std::cell::RefCell<BTreeMap<String, Option<std::sync::Arc<Vec<LibFootprint>>>>>,
    /// Footprints placed whose 3D bodies in the older record form were left out (footprint name → count; vias and
    /// the other bodies are placed since Q-096 phase 5).
    pub left_out: std::cell::RefCell<BTreeMap<String, usize>>,
    /// The project's: takes what could not be read of the libraries found outside its documents.
    pub reader_notes: crate::reader_notes::ReaderNotes,
    /// The board is a native KiCad board.
    pub kicad_board: bool,
    /// A KiCad board: its file as read, and the text of a footprint of the project's footprint libraries
    /// (nickname, name) or where it was looked for (Q-120 part 5).
    pub kicad: Option<KicadFootprints>,
    /// Why nothing can be removed from the board's file – the name of the stream in the way (QUEUE Q-096; asked
    /// once per window) – or `None`.
    pub removal_refusal: Option<String>,
}

/// See [`EcoFootprints::kicad`].
pub struct KicadFootprints {
    pub file: tr_io_kicad::pcb_read::BoardFile,
    /// The project's library table, asked once per footprint.
    pub ask: Box<AskFootprint>,
}

/// (library nickname, footprint name) → the text of the footprint's file, or where it was looked for.
pub type AskFootprint = dyn Fn(&str, &str) -> Result<String, String>;

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

impl EcoFootprints {
    pub fn new(
        libs: Vec<(String, std::sync::Arc<Vec<LibFootprint>>)>,
        board: tr_model::Board,
        dirs: Vec<std::path::PathBuf>,
    ) -> EcoFootprints {
        EcoFootprints {
            libs,
            board,
            dirs,
            extra: Default::default(),
            left_out: Default::default(),
            reader_notes: Default::default(),
            kicad_board: false,
            kicad: None,
            removal_refusal: None,
        }
    }

    /// From now on only libraries are searched, not the parts of the board.
    pub(crate) fn forget_board(&mut self) {
        self.board = tr_model::BoardBuilder::new(2, 0).build();
    }

    fn lib_footprint(&self, f: &LibFootprint, library: &str) -> Footprint {
        let p = f.placed(file_name(library));
        if p.left_out > 0 {
            self.left_out
                .borrow_mut()
                .insert(f.name.clone(), p.left_out);
        }
        Footprint {
            component: p.component,
            parts: p.parts,
            records: Some(p.records),
            own_texts: false,
        }
    }

    /// The library file `library` in one of the search folders, read once.
    fn named_file(&self, library: &str) -> Option<std::sync::Arc<Vec<LibFootprint>>> {
        let name = file_name(library);
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".pcblib") || lower.ends_with(".intlib")) {
            return None;
        }
        if let Some(r) = self.extra.borrow().get(&lower) {
            return r.clone();
        }
        let r = self
            .dirs
            .iter()
            .map(|d| d.join(name))
            .find(|p| p.is_file())
            .and_then(|path| {
                let r = self.reader_notes.footprints(&path);
                r.map_err(|e| self.reader_notes.add(&path, Part::Footprints, vec![e]))
                    .ok()
            })
            .map(std::sync::Arc::new);
        self.extra.borrow_mut().insert(lower, r.clone());
        r
    }
}

impl EcoFootprints {
    /// [`FootprintSource::find`]; `texts` = the designator and comment the footprint will carry (a KiCad library
    /// footprint is then read with them in place: the board reader places a text by its string).
    fn find_named(
        &self,
        name: &str,
        library: &str,
        texts: Option<(&str, &str)>,
    ) -> Result<Footprint, String> {
        if let Some(k) = &self.kicad {
            // (1) the footprint's file in the library the symbol names, turned into a footprint of this board
            let from_file = (k.ask)(library, name).and_then(|text| {
                let (b, c) = match texts {
                    Some((d, v)) => {
                        tr_io_kicad::pcb_lib::footprint_with_texts(&k.file, &text, library, d, v)?
                    }
                    None => tr_io_kicad::pcb_lib::footprint(&k.file, &text, library)?,
                };
                Footprint::from_board_with_texts(&b, c)
                    .ok_or_else(|| "it holds no footprint".into())
            });
            let why = match from_file {
                Ok(f) => return Ok(f),
                Err(w) => w,
            };
            // (2) a footprint of that library and name on the board
            if let Some(c) = self.board.components().iter().find(|c| {
                c.footprint == name
                    && c.library == library
                    && self.board.pads_of(c.id).next().is_some()
            }) {
                if let Some(f) = Footprint::from_board_with_texts(&self.board, c.id) {
                    return Ok(f);
                }
            }
            let what = if library.is_empty() {
                name.to_string()
            } else {
                format!("{library}:{name}")
            };
            return Err(if name.is_empty() {
                "the symbol names no footprint (its Footprint field is empty)".to_string()
            } else {
                format!(
                    "footprint {what} not found ({why}; no footprint of that name on the board)"
                )
            });
        }
        let same = |f: &&LibFootprint| f.name == name;
        let same_nocase = |f: &&LibFootprint| f.name.eq_ignore_ascii_case(name);
        let hint = file_name(library);
        // (1) the project's libraries – the one the model names first
        let mut order: Vec<&(String, std::sync::Arc<Vec<LibFootprint>>)> =
            self.libs.iter().collect();
        order.sort_by_key(|(doc, _)| {
            !(!hint.is_empty() && file_name(doc).eq_ignore_ascii_case(hint))
        });
        for exact in [true, false] {
            for (doc, fps) in &order {
                let hit = if exact {
                    fps.iter().find(same)
                } else {
                    fps.iter().find(same_nocase)
                };
                if let Some(f) = hit {
                    return Ok(self.lib_footprint(f, doc));
                }
            }
        }
        // (2) the library file the model names, in the project folder or beside the Place › Part library
        let mut looked: Vec<String> = self
            .libs
            .iter()
            .map(|(d, _)| file_name(d).to_string())
            .collect();
        if !hint.is_empty() && !looked.iter().any(|l| l.eq_ignore_ascii_case(hint)) {
            if let Some(fps) = self.named_file(hint) {
                if let Some(f) = fps
                    .iter()
                    .find(same)
                    .or_else(|| fps.iter().find(same_nocase))
                {
                    return Ok(self.lib_footprint(f, hint));
                }
                looked.push(hint.to_string());
            } else {
                looked.push(format!("{hint} (file not found)"));
            }
        }
        // (3) a component of this footprint on the board
        if let Some(c) = self
            .board
            .components()
            .iter()
            .find(|c| c.footprint == name && self.board.pads_of(c.id).next().is_some())
        {
            if let Some(f) = Footprint::from_board(&self.board, c.id) {
                return Ok(f);
            }
        }
        if !self.board.components().is_empty() {
            looked.push("the board".into());
        }
        Err(format!(
            "footprint {name} not found (looked in: {})",
            looked.join(", ")
        ))
    }
}

impl FootprintSource for EcoFootprints {
    fn find(&self, name: &str, library: &str) -> Result<Footprint, String> {
        self.find_named(name, library, None)
    }

    fn find_for(
        &self,
        name: &str,
        library: &str,
        designator: &str,
        comment: &str,
    ) -> Result<Footprint, String> {
        self.find_named(name, library, Some((designator, comment)))
    }

    /// What the board's file writer cannot store fails Validate, never the later save (spec Q-044 §6).
    /// Since PcbDoc writer v9 (QUEUE Q-096) a removed component, a removed net and a changed footprint are saved –
    /// except into a board file with a stream the removal pass does not know (by the name of that stream). The
    /// KiCad board writer takes out a footprint's list, rewrites pad and track nets and writes a footprint from
    /// its library file (Q-120 parts 4c and 5).
    fn can_save(&self, kind: &ChangeKind) -> Result<(), String> {
        // QUEUE Q-173: a KiCad board keeps its rules in the .kicad_dru – directive rules and rooms go to PcbDoc only
        if self.kicad_board
            && matches!(
                kind,
                ChangeKind::AddRule { .. } | ChangeKind::AddRoom { .. }
            )
        {
            return Err(
                "a KiCad board keeps its rules in its .kicad_dru file: not written by Update PCB"
                    .into(),
            );
        }
        let removal = matches!(
            kind,
            ChangeKind::RemoveComponent { .. }
                | ChangeKind::RemoveNet { .. }
                | ChangeKind::ChangeFootprint { .. }
        );
        match &self.removal_refusal {
            Some(why) if removal && !self.kicad_board => Err(why.clone()),
            _ => Ok(()),
        }
    }
}

/// One line of the change grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcoLine {
    Group(Group),
    Row(u32),
    /// A group of rows that change sheets.
    SheetGroup(SheetProp),
    SheetRow(u32),
}

/// Which command made the change order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcoMode {
    /// Design › Update PCB Document / Import Changes: board rows only.
    UpdatePcb,
    /// Design › Update Schematics: sheet rows only.
    UpdateSchematics,
    /// Create Engineering Change Order of the Differences window: both kinds.
    Mixed,
}

/// What the grid shows of a row, whichever document it changes.
#[derive(Debug, Clone)]
pub struct RowView {
    pub id: u32,
    pub action: &'static str,
    pub object: String,
    /// Affected Document (file name).
    pub doc: String,
    pub enabled: bool,
    /// Enabled, but a row it needs is disabled.
    pub blocked: bool,
    pub check: Option<Result<(), String>>,
    pub done: Option<Result<(), String>>,
    pub message: String,
    pub probe: bool,
}

/// State of the open Engineering Change Order window.
pub struct EcoDialog {
    /// Board document the changes go to.
    pub board: String,
    pub design: std::sync::Arc<tr_conn::Netlist>,
    pub list: ChangeList,
    pub placement: Placement,
    pub collapsed: BTreeSet<Group>,
    pub selected: BTreeSet<u32>,
    /// The focused row (Space toggles it and the selection; the anchor of a Shift+click).
    pub focus: Option<u32>,
    pub only_errors: bool,
    /// Execute Changes ran: the rows show their Done result and cannot run again.
    pub executed: bool,
    /// Contracted groups of sheet rows.
    pub sheet_collapsed: BTreeSet<SheetProp>,
    /// `BoardEditor::revision` the list was made for – a board edited behind the window makes it stale.
    pub revision: u64,
    /// Result line of the last Validate / Execute / Report.
    pub info: Option<String>,
    /// Notes shown above the grid (parts whose 3D bodies were left out, …).
    pub notes: Vec<String>,
    pub mode: EcoMode,
    /// Rows that change sheets (Q-050); their numbers continue the board rows'.
    pub sheet: Vec<SchRow>,
    /// `SheetEditor::revision` of every schematic document when the list was made (checked when there are sheet
    /// rows).
    pub sheet_revs: BTreeMap<String, u64>,
    /// Update Schematics: differences that cannot be changed in the schematic (shown in the first line).
    pub one_way: usize,
    /// Sheets the last Execute changed.
    pub sheets_changed: Vec<String>,
}

impl EcoDialog {
    /// The row has a failed check or a failed execution.
    fn failed(c: &Change) -> bool {
        matches!(c.check, Some(Err(_))) || matches!(c.done, Some(Err(_)))
    }

    /// Grid lines as shown: a line per group that has rows, then its rows unless the group is contracted. With Only
    /// Show Errors, rows without an error (and groups without such rows) are left out.
    pub fn lines(&self) -> Vec<EcoLine> {
        let mut out = Vec::new();
        for (g, rows) in self.list.groups() {
            let rows: Vec<&&Change> = rows
                .iter()
                .filter(|c| !self.only_errors || Self::failed(c))
                .collect();
            if rows.is_empty() {
                continue;
            }
            out.push(EcoLine::Group(g));
            if !self.collapsed.contains(&g) {
                out.extend(rows.iter().map(|c| EcoLine::Row(c.id)));
            }
        }
        for k in SheetProp::ALL {
            let rows: Vec<&SchRow> = self
                .sheet
                .iter()
                .filter(|r| r.change.kind == k)
                .filter(|r| !self.only_errors || Self::sheet_failed(r))
                .collect();
            if rows.is_empty() {
                continue;
            }
            out.push(EcoLine::SheetGroup(k));
            if !self.sheet_collapsed.contains(&k) {
                out.extend(rows.iter().map(|r| EcoLine::SheetRow(r.id)));
            }
        }
        out
    }

    fn sheet_failed(r: &SchRow) -> bool {
        matches!(r.check, Some(Err(_))) || matches!(r.done, Some(Err(_)))
    }

    /// Sheet rows of a group.
    fn sheet_group_rows(&self, k: SheetProp) -> Vec<u32> {
        self.sheet
            .iter()
            .filter(|r| r.change.kind == k)
            .map(|r| r.id)
            .collect()
    }

    /// Every row number, board rows first.
    pub fn all_rows(&self) -> Vec<u32> {
        self.list
            .changes
            .iter()
            .map(|c| c.id)
            .chain(self.sheet.iter().map(|r| r.id))
            .collect()
    }

    /// The rows of the same group as row `id`.
    fn same_kind(&self, id: u32) -> Vec<u32> {
        if let Some(c) = self.list.get(id) {
            return self.group_rows(c.kind.group());
        }
        match self.sheet.iter().find(|r| r.id == id) {
            Some(r) => self.sheet_group_rows(r.change.kind),
            None => Vec::new(),
        }
    }

    /// The grid's view of row `id` (a board row or a sheet row).
    pub fn view(&self, id: u32) -> Option<RowView> {
        if let Some(c) = self.list.get(id) {
            return Some(RowView {
                id,
                action: c.kind.action(),
                object: c.kind.object(),
                doc: file_name(&self.board).to_string(),
                enabled: c.enabled,
                blocked: c.enabled && self.list.blocked_by(id).is_some(),
                check: c.check.clone(),
                done: c.done.clone(),
                message: self.message(c),
                probe: c.probe.is_some(),
            });
        }
        let r = self.sheet.iter().find(|r| r.id == id)?;
        Some(RowView {
            id,
            action: "Modify",
            object: r.change.object(),
            doc: file_name(&r.change.doc).to_string(),
            enabled: r.enabled,
            blocked: false,
            check: r.check.clone(),
            done: r.done.clone(),
            message: match (&r.done, &r.check) {
                (Some(Err(e)), _) | (_, Some(Err(e))) => e.clone(),
                _ => String::new(),
            },
            probe: r.probe.is_some(),
        })
    }

    /// Rows of a group (all of them, shown or not).
    fn group_rows(&self, g: Group) -> Vec<u32> {
        self.list
            .changes
            .iter()
            .filter(|c| c.kind.group() == g)
            .map(|c| c.id)
            .collect()
    }

    pub fn set_enabled(&mut self, ids: &[u32], on: bool) {
        if self.executed {
            return;
        }
        for id in ids {
            self.list.set_enabled(*id, on);
        }
        let mut changed = false;
        for r in &mut self.sheet {
            if ids.contains(&r.id) && r.enabled != on {
                r.enabled = on;
                changed = true;
            }
        }
        if changed {
            // the sheet rows are checked together (a designator swap): a changed selection makes results stale
            for r in &mut self.sheet {
                r.check = None;
            }
        }
    }

    /// Click on a row: plain = select it alone, Ctrl = toggle it in the selection, Shift = the range from the
    /// focused row (in the order shown).
    pub fn click(&mut self, id: u32, ctrl: bool, shift: bool) {
        if shift {
            let rows: Vec<u32> = self
                .lines()
                .into_iter()
                .filter_map(|l| match l {
                    EcoLine::Row(r) | EcoLine::SheetRow(r) => Some(r),
                    EcoLine::Group(_) | EcoLine::SheetGroup(_) => None,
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

    /// Space: the focused row's Enable box is toggled and every selected row follows it.
    pub fn toggle_selected(&mut self) {
        let Some(f) = self.focus.or_else(|| self.selected.iter().next().copied()) else {
            return;
        };
        let Some(on) = self.view(f).map(|c| !c.enabled) else {
            return;
        };
        let mut ids: Vec<u32> = self.selected.iter().copied().collect();
        if !ids.contains(&f) {
            ids.push(f);
        }
        self.set_enabled(&ids, on);
    }

    /// (rows that will be executed, rows enabled but waiting for a disabled row, rows disabled).
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut n = (0, 0, 0);
        for c in &self.list.changes {
            if !c.enabled {
                n.2 += 1;
            } else if self.list.blocked_by(c.id).is_some() {
                n.1 += 1;
            } else {
                n.0 += 1;
            }
        }
        for r in &self.sheet {
            if r.enabled {
                n.0 += 1;
            } else {
                n.2 += 1;
            }
        }
        n
    }

    /// Number of rows of both kinds.
    pub fn len(&self) -> usize {
        self.list.changes.len() + self.sheet.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// (passed, failed) of the Check column / of the Done column.
    pub fn results(&self) -> ((usize, usize), (usize, usize)) {
        let count = |check: bool| {
            let (mut ok, mut bad) = (0, 0);
            let board = self
                .list
                .changes
                .iter()
                .map(|c| if check { &c.check } else { &c.done });
            let sheet = self
                .sheet
                .iter()
                .map(|r| if check { &r.check } else { &r.done });
            for r in board.chain(sheet) {
                match r {
                    Some(Ok(())) => ok += 1,
                    Some(Err(_)) => bad += 1,
                    None => {}
                }
            }
            (ok, bad)
        };
        (count(true), count(false))
    }

    /// The Message column of a row.
    pub fn message(&self, c: &Change) -> String {
        if let Some(Err(e)) = &c.done {
            return e.clone();
        }
        if let Some(Err(e)) = &c.check {
            return e.clone();
        }
        if c.enabled {
            if let Some(d) = self.list.blocked_by(c.id) {
                return format!("needs change #{d}");
            }
        }
        String::new()
    }

    /// The change order as an HTML page: every row with its state, whatever its result.
    pub fn report_html(&self, project: &str) -> String {
        let esc = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let board = file_name(&self.board);
        let mut h = String::new();
        h.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">");
        h.push_str(&format!(
            "<title>Change Order Report - {}</title>",
            esc(board)
        ));
        h.push_str("<style>body{font-family:sans-serif;font-size:13px}table{border-collapse:collapse}td,th{border:1px solid #999;padding:2px 8px;text-align:left}th{background:#eee}tr.group td{background:#f4f4f4;font-weight:bold}.ok{color:#080}.bad{color:#b00}</style></head><body>\n");
        h.push_str(&format!(
            "<h1>Change Order Report</h1><p>Project: {}<br>Board: {}</p>\n",
            esc(project),
            esc(board)
        ));
        let (run, waiting, off) = self.counts();
        let ((c_ok, c_bad), (d_ok, d_bad)) = self.results();
        h.push_str(&format!(
            "<p>{} changes: {run} enabled, {waiting} waiting for a disabled change, {off} disabled. Check: {c_ok} passed, {c_bad} failed. Done: {d_ok} done, {d_bad} failed.</p>\n",
            self.len()
        ));
        h.push_str("<table><tr><th>#</th><th>Enable</th><th>Action</th><th>Affected Object</th><th>Affected Document</th><th>Check</th><th>Done</th><th>Message</th></tr>\n");
        let mark = |r: &Option<Result<(), String>>| match r {
            Some(Ok(())) => "<td class=\"ok\">passed</td>",
            Some(Err(_)) => "<td class=\"bad\">failed</td>",
            None => "<td></td>",
        };
        for (g, rows) in self.list.groups() {
            h.push_str(&format!(
                "<tr class=\"group\"><td colspan=\"8\">{} ({})</td></tr>\n",
                g.title(),
                rows.len()
            ));
            for c in rows {
                h.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>{}{}<td>{}</td></tr>\n",
                    c.id,
                    if c.enabled { "yes" } else { "no" },
                    c.kind.action(),
                    esc(&c.kind.object()),
                    esc(board),
                    mark(&c.check),
                    mark(&c.done),
                    esc(&self.message(c))
                ));
            }
        }
        for k in SheetProp::ALL {
            let rows = self.sheet_group_rows(k);
            if rows.is_empty() {
                continue;
            }
            h.push_str(&format!(
                "<tr class=\"group\"><td colspan=\"8\">{} ({})</td></tr>\n",
                k.title(),
                rows.len()
            ));
            for v in rows.iter().filter_map(|id| self.view(*id)) {
                h.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>{}{}<td>{}</td></tr>\n",
                    v.id,
                    if v.enabled { "yes" } else { "no" },
                    v.action,
                    esc(&v.object),
                    esc(&v.doc),
                    mark(&v.check),
                    mark(&v.done),
                    esc(&v.message)
                ));
            }
        }
        h.push_str("</table></body></html>\n");
        h
    }
}

/// What a click in the window asks for (applied after the window is drawn).
enum Act {
    Validate,
    Execute,
    Report,
    Probe(u32),
    Close,
    /// Close and open the Differences window for the same board.
    Differences,
}

const COL_ENABLE: f32 = 26.0;
const COL_ACTION: f32 = 62.0;
const COL_OBJECT: f32 = 330.0;
const COL_DOC: f32 = 130.0;
const COL_MARK: f32 = 46.0;

/// A grid cell of a fixed width whose content starts at the left.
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

/// `SheetEditor::revision` of every loaded schematic document of the project.
pub(crate) fn sheet_revisions_of(p: &crate::project::OpenProject) -> BTreeMap<String, u64> {
    p.project
        .documents
        .iter()
        .filter(|d| d.kind == DocKind::Schematic)
        .filter_map(|d| match p.sheets.get(&d.path) {
            Some(Ok(ed)) => Some((d.path.clone(), ed.revision)),
            _ => None,
        })
        .collect()
}

/// A group line of the grid: tree triangle, tri-state Enable box with the title and count. Returns (the triangle was
/// clicked, the new state of the box when it was changed).
fn group_header(
    ui: &mut egui::Ui,
    row_h: f32,
    folded: bool,
    executed: bool,
    title: &str,
    on: usize,
    n: usize,
) -> (bool, Option<bool>) {
    let mut out = (false, None);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // the tree triangle (painted – the fonts carry no such glyph)
        let (rect, tri) = ui.allocate_exact_size(egui::vec2(16.0, row_h), egui::Sense::click());
        egui::collapsing_header::paint_default_icon(
            ui,
            if folded { 0.0 } else { 1.0 },
            &tri.clone()
                .with_new_rect(rect.shrink2(egui::vec2(2.0, (row_h - 12.0) / 2.0))),
        );
        if tri
            .on_hover_text(if folded { "Expand" } else { "Contract" })
            .clicked()
        {
            out.0 = true;
        }
        let mut all = on == n;
        let cb = ui.add_enabled(
            !executed,
            egui::Checkbox::new(
                &mut all,
                egui::RichText::new(format!("{title} ({n})")).strong(),
            )
            .indeterminate(on > 0 && on < n),
        );
        if cb.changed() {
            out.1 = Some(all);
        }
    });
    out
}

impl crate::TracetiumApp {
    /// PCB documents of the open project, in project order.
    pub fn pcb_docs(&self) -> Vec<String> {
        self.project
            .as_ref()
            .map(|p| {
                p.project
                    .documents
                    .iter()
                    .filter(|d| d.kind == DocKind::Pcb)
                    .map(|d| d.path.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The board Design › Update PCB Document means without a choice: the active board, else the project's only
    /// (first) PCB document.
    pub fn eco_default_board(&self) -> Option<String> {
        let docs = self.pcb_docs();
        self.active_board
            .clone()
            .filter(|b| docs.contains(b))
            .or_else(|| docs.first().cloned())
    }

    /// Compile the project's schematics as they are in the editor: (compiled design, schematic documents in
    /// project order). `Err` = the sentence for Messages.
    pub(crate) fn eco_design(&mut self) -> Result<(tr_conn::Netlist, Vec<String>), String> {
        let docs = self.schematic_docs();
        if docs.is_empty() {
            return Err("the project has no schematic document".into());
        }
        // Q-104: board-level designators of the project's annotation file
        let board_designators = self.board_designators();
        let p = self.project.as_mut().ok_or("no project is open")?;
        for d in &docs {
            p.load(d).map_err(|e| e.clone())?;
        }
        // the project file's options; a KiCad project: that program's connection rules and net names, and no
        // classes from the sheets (it keeps them in the project file, Q-054)
        let mut opts = p.conn_options();
        opts.board_designators = board_designators;
        let loaded: Vec<(&str, &tr_model::sch::Sheet)> = docs
            .iter()
            .filter_map(|d| match p.sheets.get(d) {
                Some(Ok(e)) => Some((d.as_str(), &e.sheet)),
                _ => None,
            })
            .collect();
        let ins: Vec<tr_conn::SheetIn> = loaded
            .iter()
            .map(|(d, s)| tr_conn::SheetIn { doc: d, sheet: s })
            .collect();
        let nl = tr_conn::compile(&ins, &opts);
        // what blocks a transfer: the netlist knows a part by its designator only
        if nl.unannotated > 0 {
            return Err(format!(
                "{} part(s) are not annotated – run Tools › Annotation › Annotate Schematics first",
                nl.unannotated
            ));
        }
        if !nl.duplicates.is_empty() {
            let mut names: Vec<&str> = nl.duplicates.iter().map(|(d, _)| d.as_str()).collect();
            names.sort();
            names.dedup();
            return Err(format!(
                "designator(s) used by more than one part: {} – see Project › Validate PCB Project",
                names.join(", ")
            ));
        }
        Ok((nl, docs))
    }

    /// The footprint sources for board `board` (loads the project's footprint libraries).
    pub(crate) fn eco_footprints(&mut self, board: &str) -> Option<EcoFootprints> {
        let p = self.project.as_mut()?;
        let lib_docs: Vec<String> = p
            .project
            .documents
            .iter()
            .map(|d| d.path.clone())
            .filter(|d| {
                let l = d.to_ascii_lowercase();
                l.ends_with(".pcblib") || l.ends_with(".intlib")
            })
            .collect();
        let mut libs = Vec::new();
        for d in lib_docs {
            if let Ok(fps) = p.load_fplib(&d) {
                libs.push((d.clone(), std::sync::Arc::new(fps.clone())));
            }
        }
        let b = match p.load_board(board) {
            Ok(lb) => lb.board().clone(),
            Err(_) => return None,
        };
        // the library Place › Part last took parts from: its folder is searched for the library a model names; an
        // IntLib there brings its own footprints
        let mut dirs = vec![p.dir.clone()];
        let part_lib = std::path::PathBuf::from(self.library_path.trim());
        if part_lib.is_file() {
            if let Some(d) = part_lib.parent() {
                if !dirs.iter().any(|x| x == d) {
                    dirs.push(d.to_path_buf());
                }
            }
            let name = part_lib
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.to_ascii_lowercase().ends_with(".intlib")
                && !libs
                    .iter()
                    .any(|(d, _)| file_name(d).eq_ignore_ascii_case(&name))
            {
                match p.reader_notes.footprints(&part_lib) {
                    Ok(fps) => libs.push((name, std::sync::Arc::new(fps))),
                    Err(e) => p.reader_notes.add(&part_lib, Part::Footprints, vec![e]),
                }
            }
        }
        let mut fp = EcoFootprints::new(libs, b, dirs);
        fp.reader_notes = p.reader_notes.clone();
        fp.kicad_board = p.is_kicad() && crate::kicad::kicad_ext(board) == Some("kicad_pcb");
        if fp.kicad_board {
            if let Some(k) = &p.kicad {
                if let Ok(file) = tr_io_kicad::pcb_read::read_pcb_bytes(
                    board,
                    k.boards
                        .get(board)
                        .map(|f| f.doc.write().into_bytes())
                        .unwrap_or_default(),
                ) {
                    let rows = k.libraries.clone();
                    fp.kicad = Some(KicadFootprints {
                        file,
                        ask: Box::new(move |l, f| crate::kicad::footprint_text_in(&rows, l, f)),
                    });
                }
            }
        }
        if !fp.kicad_board {
            fp.removal_refusal = std::fs::read(p.resolve(board))
                .ok()
                .and_then(|bytes| tr_io_refeda::pcbwrite::removal_refusal(&bytes));
        }
        Some(fp)
    }

    /// Design › Update PCB Document `<board>` (schematic editor) / Design › Import Changes From `<project>` (board
    /// editor): compare and open the Engineering Change Order window – or say that there are no differences.
    /// Returns the number of changes found (`None`: could not compare – the reason is in Messages).
    pub fn open_eco(&mut self, board: &str) -> Option<usize> {
        let name = file_name(board).to_string();
        let what = format!("Update PCB Document {name}");
        let (design, sheet_order) = match self.eco_design() {
            Ok(x) => x,
            Err(e) => {
                self.messages.push(format!("[Error] {what}: {e}"));
                self.toast = Some(crate::toast::Toast::new(
                    format!("{what}: {e}"),
                    crate::toast::ToastKind::Error,
                ));
                return None;
            }
        };
        let p = self.project.as_mut()?;
        let (b, revision) = match p.load_board(board) {
            Ok(lb) => (lb.board().clone(), lb.ed.revision),
            Err(e) => {
                let e = e.clone();
                self.messages.push(format!("[Error] {what}: {e}"));
                return None;
            }
        };
        let (opts, manual) = self.sync_options();
        let list = sync::diff(&design, &b, &opts);
        // Q-104: nets left on both sides – Match Manually? first (the command runs again from it)
        if self.ask_net_match(
            crate::syncopts::MatchPurpose::UpdatePcb(board.to_string()),
            &opts,
            manual,
            &list,
            &b,
            &design,
        ) {
            return Some(list.changes.len());
        }
        // Q-054: what the schematic says about classes and pairs but cannot be transferred (a directive that
        // touches no net, half a differential pair, a net in two classes) – said whether or not rows follow
        let warnings: Vec<String> = design
            .classes
            .warnings
            .iter()
            .map(|w| format!("[Warning] {what}: {w}"))
            .collect();
        self.messages.extend(warnings.iter().cloned());
        if list.is_empty() {
            self.messages.push(format!(
                "{what}: no differences ({} components, {} nets compared)",
                design.components.len(),
                b.nets().len()
            ));
            self.toast = Some(crate::toast::Toast::new(
                format!("{what}: no differences"),
                crate::toast::ToastKind::Ok,
            ));
            self.eco = None;
            return Some(0);
        }
        let n = list.changes.len();
        // a "no differences" toast of an earlier run would contradict the window
        self.toast = None;
        self.eco = Some(EcoDialog {
            board: board.to_string(),
            design: std::sync::Arc::new(design),
            list,
            placement: Placement {
                sheet_order,
                // a board file of the reference format keeps a parameter list per component (Q-054 phase 6)
                parameter_lists: board.to_ascii_lowercase().ends_with(".pcbdoc"),
                ..Default::default()
            },
            collapsed: BTreeSet::new(),
            selected: BTreeSet::new(),
            focus: None,
            only_errors: false,
            executed: false,
            revision,
            info: None,
            notes: warnings
                .iter()
                .map(|w| w.trim_start_matches("[Warning] ").to_string())
                .collect(),
            mode: EcoMode::UpdatePcb,
            sheet: Vec::new(),
            sheet_collapsed: BTreeSet::new(),
            sheet_revs: BTreeMap::new(),
            one_way: 0,
            sheets_changed: Vec::new(),
        });
        Some(n)
    }

    /// File name of the open project (`Demo.PrjPcb`).
    pub fn project_file_name(&self) -> String {
        self.project
            .as_ref()
            .and_then(|p| p.file.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// `SheetEditor::revision` of every loaded schematic document.
    pub(crate) fn sheet_revisions(&self) -> BTreeMap<String, u64> {
        self.project
            .as_ref()
            .map(sheet_revisions_of)
            .unwrap_or_default()
    }

    /// Schematic documents whose file cannot be written.
    fn read_only_sheets(&self) -> BTreeSet<String> {
        let docs = self.schematic_docs();
        let Some(p) = self.project.as_ref() else {
            return BTreeSet::new();
        };
        docs.into_iter()
            .filter(|d| std::fs::metadata(p.resolve(d)).is_ok_and(|m| m.permissions().readonly()))
            .collect()
    }

    /// Compile the schematics and compare them with `board` for a command named `what`: (design, schematic
    /// documents in project order, differences, board revision). `None`: could not compare – the reason is in
    /// Messages (and a toast).
    pub(crate) fn compare_with_board(
        &mut self,
        board: &str,
        what: &str,
    ) -> Option<(tr_conn::Netlist, Vec<String>, compare::Differences, u64)> {
        let (design, sheet_order) = match self.eco_design() {
            Ok(x) => x,
            Err(e) => {
                self.messages.push(format!("[Error] {what}: {e}"));
                self.toast = Some(crate::toast::Toast::new(
                    format!("{what}: {e}"),
                    crate::toast::ToastKind::Error,
                ));
                return None;
            }
        };
        let p = self.project.as_mut()?;
        let (b, revision) = match p.load_board(board) {
            Ok(lb) => (lb.board().clone(), lb.ed.revision),
            Err(e) => {
                let e = e.clone();
                self.messages.push(format!("[Error] {what}: {e}"));
                return None;
            }
        };
        let (opts, manual) = self.sync_options();
        let diffs = compare::compare(&design, &b, &opts);
        // Q-104: Show Differences with nets left on both sides asks Match Manually? first
        if what == "Show Differences"
            && self.ask_net_match(
                crate::syncopts::MatchPurpose::ShowDifferences(board.to_string()),
                &opts,
                manual,
                &diffs.forward,
                &b,
                &design,
            )
        {
            return None;
        }
        Some((design, sheet_order, diffs, revision))
    }

    /// Open the Engineering Change Order window with a change order made from decisions (`order` – board rows,
    /// sheet rows or both).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_order(
        &mut self,
        mode: EcoMode,
        board: &str,
        design: std::sync::Arc<tr_conn::Netlist>,
        sheet_order: Vec<String>,
        order: compare::MixedOrder,
        revision: u64,
        one_way: usize,
    ) {
        self.toast = None;
        self.eco = Some(EcoDialog {
            board: board.to_string(),
            design,
            list: order.board,
            placement: Placement {
                sheet_order,
                // a board file of the reference format keeps a parameter list per component (Q-054 phase 6)
                parameter_lists: board.to_ascii_lowercase().ends_with(".pcbdoc"),
                ..Default::default()
            },
            collapsed: BTreeSet::new(),
            selected: BTreeSet::new(),
            focus: None,
            only_errors: false,
            executed: false,
            revision,
            info: None,
            notes: Vec::new(),
            mode,
            sheet: order.sheet,
            sheet_collapsed: BTreeSet::new(),
            sheet_revs: self.sheet_revisions(),
            one_way,
            sheets_changed: Vec::new(),
        });
    }

    /// Design › Update Schematics in `<project>` (board editor, D, U – Q-050): the designator, comment and footprint
    /// differences of `board` as a change order for the SHEETS. Returns the number of sheet rows (`None`: could not
    /// compare). No differences → a sentence; only differences the schematic cannot take → the Differences window.
    pub fn open_update_schematics(&mut self, board: &str) -> Option<usize> {
        let what = format!("Update Schematics in {}", self.project_file_name());
        let (design, sheet_order, mut diffs, revision) = self.compare_with_board(board, &what)?;
        if diffs.is_empty() {
            self.messages.push(format!(
                "{what}: no differences ({} components, {} nets compared)",
                diffs.compared.0, diffs.compared.1
            ));
            self.toast = Some(crate::toast::Toast::new(
                format!("{what}: no differences"),
                crate::toast::ToastKind::Ok,
            ));
            self.eco = None;
            return Some(0);
        }
        let back: Vec<u32> = diffs
            .items
            .iter()
            .filter(|d| d.to_design.is_some())
            .map(|d| d.id)
            .collect();
        diffs.set_many(&back, compare::Decision::UpdateDesign);
        let order = compare::order(&diffs);
        let one_way = diffs.items.len() - back.len();
        let n = order.sheet.len();
        if n == 0 {
            // nothing the schematic can take: the differences themselves are what there is to show
            self.messages.push(format!(
                "{what}: {one_way} difference(s), none of them can be changed in the schematic – see the Differences window"
            ));
            self.eco = None;
            self.open_differences_of(board, design, sheet_order, diffs, revision);
            return Some(0);
        }
        self.open_order(
            EcoMode::UpdateSchematics,
            board,
            std::sync::Arc::new(design),
            sheet_order,
            order,
            revision,
            one_way,
        );
        Some(n)
    }

    /// The board (or, with sheet rows, a sheet) changed behind the window (an edit, an undo): the list no longer
    /// describes it.
    fn eco_stale(&self, w: &EcoDialog) -> bool {
        let board = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(&w.board))
            .and_then(|r| r.as_ref().ok())
            .is_none_or(|lb| lb.ed.revision != w.revision);
        board || (!w.sheet.is_empty() && self.sheet_revisions() != w.sheet_revs)
    }

    /// Validate Changes.
    pub fn eco_validate(&mut self) {
        let Some(mut w) = self.eco.take() else {
            return;
        };
        if w.executed || self.eco_stale(&w) {
            self.eco = Some(w);
            return;
        }
        let src = if w.list.is_empty() {
            None
        } else {
            self.eco_footprints(&w.board)
        };
        if let Some(src) = &src {
            let board = src.board.clone();
            sync::validate(&mut w.list, &w.design, &board, src, &w.placement);
        }
        if !w.sheet.is_empty() {
            compare::validate_design(&mut w.sheet, &w.design, &self.read_only_sheets());
        }
        if src.is_some() || !w.sheet.is_empty() {
            let ((ok, bad), _) = w.results();
            let (_, waiting, off) = w.counts();
            w.info = Some(format!(
                "Validate Changes: {ok} passed, {bad} failed{}{}",
                if waiting > 0 {
                    format!(", {waiting} waiting for a disabled change")
                } else {
                    String::new()
                },
                if off > 0 {
                    format!(", {off} disabled")
                } else {
                    String::new()
                }
            ));
        }
        self.eco = Some(w);
    }

    /// Execute Changes: validate, then apply the rows that passed – the board rows as ONE undo step of the board
    /// ("Update PCB Document"), the sheet rows as ONE undo step per sheet ("Update Schematics"). Returns the number
    /// of rows done.
    pub fn eco_execute(&mut self) -> usize {
        let Some(mut w) = self.eco.take() else {
            return 0;
        };
        if w.executed || self.eco_stale(&w) {
            self.eco = Some(w);
            return 0;
        }
        let name = file_name(&w.board).to_string();
        let mut done = 0;
        let mut added: Vec<tr_model::ObjectId> = Vec::new();
        let mut left_out: BTreeMap<String, usize> = BTreeMap::new();
        if !w.list.is_empty() {
            let Some(src) = self.eco_footprints(&w.board) else {
                self.eco = Some(w);
                return 0;
            };
            // a dry run first: an Execute that changes nothing leaves no undo step behind
            let mut dry = w.list.clone();
            let would = {
                let mut b = tr_model::BoardBuilder::from_board(src.board.clone());
                sync::execute(&mut dry, &w.design, &mut b, &src, &w.placement)
            };
            if would == 0 {
                w.list = dry;
            } else if let Some(p) = self.project.as_mut() {
                if let Some(ed) = p.board_editor(&w.board) {
                    let before: BTreeSet<tr_model::ComponentId> =
                        ed.board.components().iter().map(|c| c.id).collect();
                    done = ed.edit_with("Update PCB Document", |b| {
                        let done = sync::execute(&mut w.list, &w.design, b, &src, &w.placement);
                        if !src.kicad_board {
                            // a part exchanged under an angle lies between the units of the file
                            let all: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
                            for id in all.into_iter().filter(|id| !before.contains(id)) {
                                tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, id);
                            }
                        }
                        done
                    });
                    w.revision = ed.revision;
                    added = ed
                        .board
                        .components()
                        .iter()
                        .filter(|c| !before.contains(&c.id))
                        .map(|c| c.id.into())
                        .collect();
                }
                // the parts that were placed are selected: the next thing the user does is move them onto the board
                if !added.is_empty() {
                    p.board_selection.insert(w.board.clone(), added.clone());
                    p.board_dim_selection.remove(&w.board);
                }
            }
            left_out = src.left_out.borrow().clone();
        }
        let board_done = done;
        let sheet_done = self.eco_execute_sheets(&mut w);
        done += sheet_done;
        w.executed = true;
        let (_, (ok, bad)) = w.results();
        let ((_, check_bad), _) = w.results();
        w.info = Some(format!(
            "Execute Changes: {ok} done, {} failed",
            bad + check_bad
        ));
        // Messages: the summary, every failed row, what does not hold, what was left out
        let mut msgs = Vec::new();
        if !w.list.is_empty() {
            let board_ok = w
                .list
                .changes
                .iter()
                .filter(|c| matches!(c.done, Some(Ok(()))))
                .count();
            msgs.push(format!(
                "Update PCB Document {name}: {board_ok} of {} changes done{}",
                w.list.changes.len(),
                if added.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; {} component(s) placed right of the board outline (selected)",
                        added.len()
                    )
                }
            ));
        }
        if !w.sheet.is_empty() {
            let names: Vec<&str> = w.sheets_changed.iter().map(|d| file_name(d)).collect();
            msgs.push(format!(
                "Update Schematics in {}: {sheet_done} of {} changes done{}",
                self.project_file_name(),
                w.sheet.len(),
                match names.len() {
                    0 => String::new(),
                    1 => format!("; 1 sheet changed ({}) – one undo step", names[0]),
                    n => format!(
                        "; {n} sheets changed ({}) – undo is per sheet",
                        names.join(", ")
                    ),
                }
            ));
        }
        for c in &w.list.changes {
            if EcoDialog::failed(c) {
                msgs.push(format!(
                    "[Error] {} {}: {}",
                    c.kind.group().title(),
                    c.kind.object(),
                    w.message(c)
                ));
            }
        }
        for r in &w.sheet {
            if EcoDialog::sheet_failed(r) {
                let v = w.view(r.id).map(|v| v.message).unwrap_or_default();
                msgs.push(format!(
                    "[Error] {} {} ({}): {v}",
                    r.change.kind.title(),
                    r.change.object(),
                    file_name(&r.change.doc)
                ));
            }
        }
        if done > 0 {
            // a fresh comparison of the sheets and the board as they are now
            let design_now = match (sheet_done > 0, self.eco_design()) {
                (false, _) => None,
                (true, Ok((d, _))) => Some(d),
                (true, Err(e)) => {
                    msgs.push(format!(
                        "[Warning] after Update Schematics the project no longer compiles: {e}"
                    ));
                    None
                }
            };
            let again_opts = self.sync_options().0;
            let board_now = self
                .project
                .as_ref()
                .and_then(|p| p.boards.get(&w.board))
                .and_then(|r| r.as_ref().ok())
                .map(|lb| lb.board().clone());
            if let Some(b) = board_now {
                let design: &tr_conn::Netlist = design_now.as_ref().unwrap_or(&w.design);
                let again = compare::compare(design, &b, &again_opts);
                if board_done > 0 {
                    for row in sync::not_holding(&w.list, &again.forward) {
                        msgs.push(format!(
                            "[Warning] change does not hold: {row} – a new comparison proposes it again"
                        ));
                    }
                }
                if design_now.is_some() {
                    for r in w.sheet.iter().filter(|r| matches!(r.done, Some(Ok(())))) {
                        let ch = &r.change;
                        let still = again.items.iter().any(|x| {
                            x.to_design.as_ref().is_some_and(|t| {
                                t.kind == ch.kind
                                    && t.to == ch.to
                                    && (t.designator == ch.designator || t.designator == ch.to)
                            })
                        });
                        if still {
                            msgs.push(format!(
                                "[Warning] change does not hold: {} {} – a new comparison proposes it again",
                                ch.kind.title(),
                                ch.object()
                            ));
                        }
                    }
                }
                self.differences_after_execute(&w.board, design_now, again);
            }
        }
        for (fp, n) in left_out.iter() {
            let note = format!(
                "footprint {fp}: {n} 3D body object(s) of the library footprint were not placed (the library keeps them in an older record form that this version does not transfer to a board)"
            );
            msgs.push(format!("[Warning] {note}"));
            w.notes.push(note);
        }
        self.messages.extend(msgs);
        self.eco = Some(w);
        done
    }

    /// Execute the sheet rows of `w`: validate them, then apply the edits of the rows that passed as ONE step
    /// "Update Schematics" per sheet. A sheet that is not open gets its tab (in the background). Returns the number
    /// of rows done.
    fn eco_execute_sheets(&mut self, w: &mut EcoDialog) -> usize {
        if w.sheet.is_empty() {
            return 0;
        }
        compare::validate_design(&mut w.sheet, &w.design, &self.read_only_sheets());
        // Q-104: board-level designators go to the project's annotation file, not to a sheet
        let mut failed_rows: BTreeMap<u32, String> = BTreeMap::new();
        let mut done_rows: BTreeSet<u32> = BTreeSet::new();
        let board_level: Vec<(u32, String, String)> = w
            .sheet
            .iter()
            .filter(|r| {
                matches!(r.check, Some(Ok(()))) && r.change.kind == SheetProp::BoardDesignator
            })
            .map(|r| (r.id, r.change.uid_path.clone(), r.change.to.clone()))
            .collect();
        if !board_level.is_empty() {
            let set: Vec<(String, String)> = board_level
                .iter()
                .map(|(_, u, d)| (u.clone(), d.clone()))
                .collect();
            match self.store_board_designators(&set) {
                Ok(k) => {
                    let f = self
                        .annotation_file()
                        .map(|f| f.display().to_string())
                        .unwrap_or_default();
                    self.messages.push(format!(
                        "Update Schematics: {k} board-level designator(s) stored in {f} (not undone by Edit › Undo)"
                    ));
                    done_rows.extend(board_level.iter().map(|x| x.0));
                }
                Err(e) => {
                    for (id, _, _) in &board_level {
                        failed_rows.insert(*id, e.clone());
                    }
                }
            }
        }
        let mut by_doc: BTreeMap<String, Vec<compare::SheetEdit>> = BTreeMap::new();
        let mut row_docs: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
        for r in w.sheet.iter().filter(|r| matches!(r.check, Some(Ok(())))) {
            if r.change.kind == SheetProp::BoardDesignator {
                continue;
            }
            let docs = row_docs.entry(r.id).or_default();
            for e in compare::design_edits(r, &w.design) {
                docs.insert(e.doc.clone());
                by_doc.entry(e.doc.clone()).or_default().push(e);
            }
        }
        let Some(p) = self.project.as_mut() else {
            return 0;
        };
        let mut failed: BTreeMap<String, String> = BTreeMap::new();
        let mut changed: Vec<String> = Vec::new();
        for (doc, edits) in &by_doc {
            if let Err(e) = p.load(doc) {
                failed.insert(doc.clone(), e);
                continue;
            }
            let Some(ed) = p.editor(doc) else {
                failed.insert(doc.clone(), format!("{doc} is not open for editing"));
                continue;
            };
            let before = ed.revision;
            let ids: BTreeSet<tr_model::sch::SchId> = edits
                .iter()
                .filter(|e| e.key != compare::KEY_ADD_MODEL && e.key != compare::KEY_ADD_PARAMETER)
                .map(|e| e.id)
                .collect();
            let mut changed_objs: Vec<tr_model::sch::SchObject> = Vec::new();
            for id in ids {
                let Some(mut o) = ed.sheet.get(id).cloned() else {
                    continue;
                };
                for e in edits.iter().filter(|e| e.id == id) {
                    match (e.key, &e.value) {
                        ("Text", Some(v)) => {
                            o.text = v.clone();
                            o.props.set("Text", v.clone());
                        }
                        (compare::KEY_PIN_DESIGNATOR, Some(v)) => {
                            o.text = v.clone();
                            o.props.set("Designator", v.clone());
                        }
                        (compare::KEY_CURRENT_PART, Some(v)) => {
                            if let Ok(k) = v.parse::<i32>() {
                                o.current_part = k;
                                o.props.set("CurrentPartId", v.clone());
                            }
                        }
                        (compare::KEY_REMOVE, _) => o.deleted = true,
                        (k, Some(v)) => o.props.set(k, v.clone()),
                        (k, None) => o.props.remove(k),
                    }
                }
                changed_objs.push(o);
            }
            // KB-0371: a footprint model added to a part that has none (implementation list + implementation)
            let mut added: Vec<tr_model::sch::SchObject> = Vec::new();
            let base = ed.sheet.objects.len() as u32;
            for e in edits.iter().filter(|e| e.key == compare::KEY_ADD_MODEL) {
                let Some(v) = &e.value else { continue };
                let (name, lib) = v.split_once('\u{1}').unwrap_or((v.as_str(), ""));
                let list = ed
                    .sheet
                    .children(e.id)
                    .find(|o| o.kind == tr_model::sch::SchKind::ImplementationList)
                    .map(|o| o.id);
                let list = match list {
                    Some(l) => l,
                    None => {
                        let mut l = tr_model::sch::SchObject::new(
                            tr_model::sch::SchId(0),
                            tr_model::sch::SchKind::ImplementationList,
                        );
                        l.owner = Some(e.id);
                        l.props.set("RECORD", "44".to_string());
                        l.props.set("OwnerIndex", e.id.0.to_string());
                        let id = tr_model::sch::SchId(base + added.len() as u32);
                        added.push(l);
                        id
                    }
                };
                let mut m = tr_model::sch::SchObject::new(
                    tr_model::sch::SchId(0),
                    tr_model::sch::SchKind::Implementation,
                );
                m.owner = Some(list);
                m.props.set("RECORD", "45".to_string());
                m.props.set("OwnerIndex", list.0.to_string());
                m.props.set("ModelName", name.to_string());
                m.props.set("ModelType", "PCBLIB".to_string());
                m.props.set("DatafileCount", "1".to_string());
                m.props.set("ModelDatafileKind0", "PCBLib".to_string());
                if !lib.is_empty() {
                    m.props.set("ModelDatafileEntity0", lib.to_string());
                }
                m.props.set("IsCurrent", "T".to_string());
                m.props
                    .set("UniqueID", new_unique_id(base as u64 + added.len() as u64));
                added.push(m);
            }
            // Q-117: a parameter the board has and the part has not (hidden, at the part's location)
            for e in edits.iter().filter(|e| e.key == compare::KEY_ADD_PARAMETER) {
                let (Some(v), Some(part)) = (&e.value, ed.sheet.get(e.id)) else {
                    continue;
                };
                let (name, text) = v.split_once('\u{1}').unwrap_or((v.as_str(), ""));
                let mut p = tr_io_refeda::schdoc::new::parameter(e.id, part.location, name, text);
                p.hidden = true;
                added.push(p);
            }
            ed.change_and_add(changed_objs, added, "Update Schematics");
            if ed.revision != before {
                changed.push(doc.clone());
            }
        }
        let mut n = 0;
        for r in &mut w.sheet {
            if done_rows.contains(&r.id) {
                r.done = Some(Ok(()));
                n += 1;
                continue;
            }
            if let Some(e) = failed_rows.get(&r.id) {
                r.done = Some(Err(e.clone()));
                continue;
            }
            let Some(docs) = row_docs.get(&r.id) else {
                continue;
            };
            r.done = Some(match docs.iter().find_map(|d| failed.get(d)) {
                Some(e) => Err(e.clone()),
                None => {
                    n += 1;
                    Ok(())
                }
            });
        }
        // every changed sheet has a tab (so its unsaved state is visible); the active document stays in front
        let open = self.open_document_tabs();
        let front = self.active_doc.clone();
        let mut opened = false;
        for d in &changed {
            if !open.contains(d) {
                self.open_document(d);
                opened = true;
            }
        }
        if let (true, Some(f)) = (opened, front) {
            self.open_document(&f);
        }
        w.sheets_changed = changed;
        w.sheet_revs = self.sheet_revisions();
        // KB-0145: the project's variant rows follow every designator that was taken back
        let renames: Vec<(Vec<String>, String, String)> = w
            .sheet
            .iter()
            .filter(|r| {
                matches!(r.done, Some(Ok(())))
                    && matches!(
                        r.change.kind,
                        SheetProp::Designator | SheetProp::BoardDesignator
                    )
            })
            .filter_map(|r| {
                let c = w.design.components.get(r.change.component)?;
                Some((
                    c.uid_paths.clone(),
                    r.change.from.clone(),
                    r.change.to.clone(),
                ))
            })
            .collect();
        for (uids, from, to) in renames {
            self.variants_follow(&uids, &from, &to);
        }
        n
    }

    /// Report Changes…: `Project Outputs for <project>/Change Order Report - <board>.html`.
    pub fn eco_report(&mut self) -> Option<std::path::PathBuf> {
        let w = self.eco.as_mut()?;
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
        let path = dir.join(format!("Change Order Report - {stem}.html"));
        let html = w.report_html(&prj);
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, html)) {
            Ok(()) => {
                w.info = Some(format!("Report Changes: {}", path.display()));
                self.messages
                    .push(format!("Change Order Report → {}", path.display()));
                self.toast = Some(crate::toast::files_written(
                    "Change Order Report",
                    std::slice::from_ref(&path),
                ));
                Some(path)
            }
            Err(e) => {
                w.info = Some(format!("Report Changes: {}: {e}", path.display()));
                self.messages
                    .push(format!("[Error] {}: {e}", path.display()));
                None
            }
        }
    }

    /// Cross Probe (double-click a row): the schematic part of an added component, the board component or the
    /// copper of a net. Returns false when the row has nowhere to go.
    pub fn eco_probe(&mut self, id: u32) -> bool {
        let Some(w) = self.eco.as_ref() else {
            return false;
        };
        let probe = match w.list.get(id) {
            Some(c) => c.probe.clone(),
            None => w
                .sheet
                .iter()
                .find(|r| r.id == id)
                .and_then(|r| r.probe.clone()),
        };
        let board_doc = w.board.clone();
        match probe.and_then(|p| self.probe_target(&board_doc, p)) {
            Some(t) => self.show_target(t),
            None => false,
        }
    }

    /// Where a probe leads: the sheet objects, the board component or the copper of a board net (`None`: the
    /// object is gone or has no extent).
    pub(crate) fn probe_target(
        &self,
        board_doc: &str,
        probe: Probe,
    ) -> Option<crate::messages::Target> {
        let board_doc = board_doc.to_string();
        let target = match probe {
            Probe::Sheet(doc, objects) => crate::messages::Target::Sheet {
                doc,
                objects,
                bbox: tr_model::Rect::EMPTY,
            },
            Probe::BoardComponent(cid) => {
                let b = self
                    .project
                    .as_ref()
                    .and_then(|p| p.boards.get(&board_doc))
                    .and_then(|r| r.as_ref().ok())
                    .map(|lb| lb.board())?;
                let cm = b.component(cid)?;
                crate::messages::Target::Board {
                    doc: board_doc,
                    at: cm.position,
                    bbox: tr_render::board_pick::object_box(b, cid.into()),
                    layer: None,
                    objects: vec![cid.into()],
                }
            }
            Probe::BoardNet(n) => {
                let b = self
                    .project
                    .as_ref()
                    .and_then(|p| p.boards.get(&board_doc))
                    .and_then(|r| r.as_ref().ok())
                    .map(|lb| lb.board())?;
                let mut objects: Vec<tr_model::ObjectId> = Vec::new();
                objects.extend(
                    b.pads()
                        .iter()
                        .filter(|p| p.net == Some(n))
                        .map(|p| tr_model::ObjectId::from(p.id)),
                );
                objects.extend(
                    b.tracks()
                        .iter()
                        .filter(|t| t.net == Some(n) && t.component.is_none())
                        .map(|t| tr_model::ObjectId::from(t.id)),
                );
                objects.extend(
                    b.vias()
                        .iter()
                        .filter(|v| v.net == Some(n))
                        .map(|v| tr_model::ObjectId::from(v.id)),
                );
                let mut bbox = tr_model::Rect::EMPTY;
                for o in &objects {
                    bbox = bbox.union(tr_render::board_pick::object_box(b, *o));
                }
                if bbox.is_empty() {
                    return None;
                }
                crate::messages::Target::Board {
                    doc: board_doc,
                    at: bbox.center(),
                    bbox,
                    layer: None,
                    objects,
                }
            }
        };
        Some(target)
    }

    /// Close the Engineering Change Order window (Close, Esc, ×). After an Execute the board comes to the front,
    /// zoomed out to everything on it: the new parts wait beside the outline.
    pub fn eco_close(&mut self) {
        let Some(w) = self.eco.take() else {
            return;
        };
        // (a change order that changed sheets only leaves the documents as they are)
        if !w.executed || w.list.is_empty() {
            return;
        }
        let board = w.board;
        self.open_document(&board);
        let all = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(&board))
            .and_then(|r| r.as_ref().ok())
            .map(|lb| {
                let b = lb.board();
                let mut r = b.bbox();
                for c in b.components().iter() {
                    r = r.union(tr_render::board_pick::object_box(b, c.id.into()));
                }
                r
            })
            .filter(|r| !r.is_empty());
        if let (Some(ctx), Some(r)) = (&self.egui_ctx, all) {
            let m = tr_model::mm(2.0);
            ctx.memory_mut(|mem| {
                mem.data.insert_temp(
                    egui::Id::new(("zoom_request", board.as_str())),
                    [r.min.x - m, r.min.y - m, r.max.x + m, r.max.y + m],
                )
            });
        }
        self.active_doc = Some(board);
    }

    /// The Engineering Change Order window.
    pub(crate) fn eco_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.eco.take() else {
            return;
        };
        if self.project.is_none() {
            return;
        }
        let stale = !w.executed && self.eco_stale(&w);
        let mut open = true;
        let mut act: Option<Act> = None;
        let title = format!(
            "Engineering Change Order – {}",
            match w.mode {
                EcoMode::UpdatePcb => file_name(&w.board).to_string(),
                _ => self.project_file_name(),
            }
        );
        let lines = w.lines();
        let (run, waiting, off) = w.counts();
        let one_way = w.one_way;
        let dlg = crate::dialog_window(ui.ctx(), title)
            .id(egui::Id::new("eco_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(900.0)
            .default_height(520.0)
            .min_width(640.0)
            .default_pos(egui::pos2(140.0, 112.0))
            .show(ui.ctx(), |ui| {
                let vis = ui.visuals().clone();
                let red = vis.error_fg_color;
                if let Some((design, removals)) = w.list.mass_removal {
                    ui.colored_label(
                        red,
                        format!(
                            "The schematic produced {design} components; {removals} removals are proposed – enable them only if this is intended."
                        ),
                    );
                }
                if stale {
                    ui.colored_label(
                        red,
                        match w.mode {
                            EcoMode::UpdatePcb => "The board changed since this list was made – close the window and run Update PCB Document again.",
                            EcoMode::UpdateSchematics => "A document changed since this list was made – close the window and run Update Schematics again.",
                            EcoMode::Mixed => "A document changed since this list was made – close the window and run Show Differences again.",
                        },
                    );
                }
                if one_way > 0 {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{one_way} difference(s) cannot be changed in the schematic –"
                        ));
                        if ui
                            .button("Show Differences…")
                            .on_hover_text("Close this change order and show every difference with a decision per difference")
                            .clicked()
                        {
                            act = Some(Act::Differences);
                        }
                    });
                }
                for n in &w.notes {
                    ui.label(n);
                }
                let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
                // column titles
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (wd, t) in [
                        (COL_ENABLE + 18.0, "Enable"),
                        (COL_ACTION, "Action"),
                        (COL_OBJECT, "Affected Object"),
                        (COL_DOC, "Affected Document"),
                        (COL_MARK, "Check"),
                        (COL_MARK, "Done"),
                    ] {
                        cell(ui, wd, row_h, |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(t).strong()).truncate())
                        });
                    }
                    ui.strong("Message");
                });
                ui.separator();
                let mut clicks: Vec<(u32, bool, bool)> = Vec::new();
                let mut enable: Vec<(Vec<u32>, bool)> = Vec::new();
                let mut fold: Option<Group> = None;
                let mut sheet_fold: Option<SheetProp> = None;
                let mut fold_all: Option<bool> = None;
                let mut invert = false;
                // the footer below the rows: summary line, optional info line (one line, truncated – a long report
                // path must not push the buttons out of the window, Q-211), optional sheets line, button row
                let line_h = ui.text_style_height(&egui::TextStyle::Body);
                let gap = ui.spacing().item_spacing.y;
                let footer_lines = 1
                    + usize::from(w.info.is_some())
                    + usize::from(w.executed && !w.sheets_changed.is_empty());
                let footer = footer_lines as f32 * (line_h + gap)
                    + ui.spacing().interact_size.y.max(row_h)
                    + gap
                    + 16.0;
                let avail = ui.available_height() - footer;
                egui::ScrollArea::vertical()
                    .id_salt("eco_rows")
                    .max_height(avail.max(120.0))
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, lines.len(), |ui, range| {
                        for line in &lines[range] {
                            match *line {
                                EcoLine::Group(g) => {
                                    let ids = w.group_rows(g);
                                    let on = ids
                                        .iter()
                                        .filter(|i| w.list.get(**i).is_some_and(|c| c.enabled))
                                        .count();
                                    let folded = w.collapsed.contains(&g);
                                    let (f, e) = group_header(ui, row_h, folded, w.executed, g.title(), on, ids.len());
                                    if f {
                                        fold = Some(g);
                                    }
                                    if let Some(all) = e {
                                        enable.push((ids, all));
                                    }
                                }
                                EcoLine::SheetGroup(k) => {
                                    let ids = w.sheet_group_rows(k);
                                    let on = w
                                        .sheet
                                        .iter()
                                        .filter(|r| r.change.kind == k && r.enabled)
                                        .count();
                                    let folded = w.sheet_collapsed.contains(&k);
                                    let (f, e) = group_header(ui, row_h, folded, w.executed, k.title(), on, ids.len());
                                    if f {
                                        sheet_fold = Some(k);
                                    }
                                    if let Some(all) = e {
                                        enable.push((ids, all));
                                    }
                                }
                                EcoLine::Row(id) | EcoLine::SheetRow(id) => {
                                    let Some(c) = w.view(id) else {
                                        continue;
                                    };
                                    let selected = w.selected.contains(&id);
                                    let dim = !c.enabled || c.blocked;
                                    let r = ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.add_space(18.0);
                                        let mut on = c.enabled;
                                        let cb = ui.add_enabled(
                                            !w.executed,
                                            egui::Checkbox::without_text(&mut on),
                                        );
                                        if cb.changed() {
                                            enable.push((vec![id], on));
                                        }
                                        ui.add_space(COL_ENABLE - cb.rect.width() - 4.0);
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
                                                egui::Label::new(txt(c.action.to_string()))
                                                    .truncate()
                                                    .selectable(false),
                                            )
                                        });
                                        let obj = cell(ui, COL_OBJECT, row_h, |ui| {
                                            ui.add(
                                                egui::Button::selectable(
                                                    selected,
                                                    txt(c.object.clone()),
                                                )
                                                .truncate(),
                                            )
                                        })
                                            .on_hover_text(format!(
                                                "#{} {} – double-click: cross probe",
                                                c.id,
                                                c.object
                                            ));
                                        if obj.double_clicked() {
                                            act = Some(Act::Probe(id));
                                        } else if obj.clicked() {
                                            let m = ui.input(|i| i.modifiers);
                                            clicks.push((id, m.command || m.ctrl, m.shift));
                                        }
                                        obj.context_menu(|ui| {
                                            let none_run = w.executed || stale;
                                            if ui
                                                .add_enabled(!none_run, egui::Button::new("Validate Changes"))
                                                .clicked()
                                            {
                                                act = Some(Act::Validate);
                                                ui.close();
                                            }
                                            if ui
                                                .add_enabled(!none_run, egui::Button::new("Execute Changes"))
                                                .clicked()
                                            {
                                                act = Some(Act::Execute);
                                                ui.close();
                                            }
                                            if ui.button("Create Report").clicked() {
                                                act = Some(Act::Report);
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui
                                                .add_enabled(
                                                    c.probe,
                                                    egui::Button::new("Cross Probe"),
                                                )
                                                .clicked()
                                            {
                                                act = Some(Act::Probe(id));
                                                ui.close();
                                            }
                                            ui.separator();
                                            let all: Vec<u32> = w.all_rows();
                                            let sel: Vec<u32> = if w.selected.contains(&id) {
                                                w.selected.iter().copied().collect()
                                            } else {
                                                vec![id]
                                            };
                                            let kind = w.same_kind(id);
                                            for (label, ids, on) in [
                                                ("Enable All", &all, true),
                                                ("Disable All", &all, false),
                                                ("Enable Selected", &sel, true),
                                                ("Disable Selected", &sel, false),
                                                ("Enable All of Same Kind", &kind, true),
                                                ("Disable All of Same Kind", &kind, false),
                                            ] {
                                                if ui
                                                    .add_enabled(!w.executed, egui::Button::new(label))
                                                    .clicked()
                                                {
                                                    enable.push((ids.clone(), on));
                                                    ui.close();
                                                }
                                            }
                                            if ui.button("Invert Selection").clicked() {
                                                invert = true;
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui.button("Expand All").clicked() {
                                                fold_all = Some(false);
                                                ui.close();
                                            }
                                            if ui.button("Contract All").clicked() {
                                                fold_all = Some(true);
                                                ui.close();
                                            }
                                        });
                                        cell(ui, COL_DOC, row_h, |ui| {
                                            ui.add(
                                                egui::Label::new(txt(c.doc.clone()))
                                                    .truncate()
                                                    .selectable(false),
                                            )
                                        });
                                        for res in [&c.check, &c.done] {
                                            let (t, col) = match res {
                                                Some(Ok(())) => (
                                                    "✔",
                                                    crate::theme::palette(ui.ctx()).ok,
                                                ),
                                                Some(Err(_)) => ("✖", red),
                                                None => ("", vis.text_color()),
                                            };
                                            cell(ui, COL_MARK, row_h, |ui| {
                                                ui.add(
                                                    egui::Label::new(egui::RichText::new(t).color(col))
                                                        .selectable(false),
                                                )
                                            });
                                        }
                                        let msg = c.message.clone();
                                        if !msg.is_empty() {
                                            let failed = matches!(c.check, Some(Err(_)))
                                                || matches!(c.done, Some(Err(_)));
                                            let t = egui::RichText::new(msg.clone());
                                            ui.add(
                                                egui::Label::new(if failed { t.color(red) } else { t.weak() })
                                                    .truncate(),
                                            )
                                            .on_hover_text(msg);
                                        }
                                    });
                                    let _ = r;
                                }
                            }
                        }
                    });
                for (id, ctrl, shift) in clicks {
                    w.click(id, ctrl, shift);
                }
                for (ids, on) in enable {
                    w.set_enabled(&ids, on);
                }
                if let Some(g) = fold {
                    if !w.collapsed.remove(&g) {
                        w.collapsed.insert(g);
                    }
                }
                if let Some(k) = sheet_fold {
                    if !w.sheet_collapsed.remove(&k) {
                        w.sheet_collapsed.insert(k);
                    }
                }
                match fold_all {
                    Some(true) => {
                        w.collapsed = Group::ALL.into_iter().collect();
                        w.sheet_collapsed = SheetProp::ALL.into_iter().collect();
                    }
                    Some(false) => {
                        w.collapsed.clear();
                        w.sheet_collapsed.clear();
                    }
                    None => {}
                }
                if invert {
                    let all: BTreeSet<u32> = w.all_rows().into_iter().collect();
                    w.selected = all.difference(&w.selected).copied().collect();
                }
                ui.separator();
                ui.label(format!(
                    "{} changes: {run} will be executed, {waiting} wait for a disabled change, {off} disabled",
                    w.len()
                ));
                if let Some(t) = &w.info {
                    ui.add(egui::Label::new(t.as_str()).truncate())
                        .on_hover_text(t.as_str());
                }
                if w.executed && !w.sheets_changed.is_empty() {
                    ui.label(match w.sheets_changed.len() {
                        1 => "1 sheet changed – one undo step on that sheet".to_string(),
                        n => format!("{n} sheets changed – undo is per sheet"),
                    });
                }
                ui.horizontal(|ui| {
                    let can = !w.executed && !stale;
                    if ui
                        .add_enabled(can, egui::Button::new("Validate Changes"))
                        .on_hover_text("Check every enabled change against the documents as they will be after the changes before it")
                        .clicked()
                    {
                        act = Some(Act::Validate);
                    }
                    if ui
                        .add_enabled(can, egui::Button::new("Execute Changes"))
                        .on_hover_text("Validate, then apply the changes that passed – one undo step per changed document")
                        .clicked()
                    {
                        act = Some(Act::Execute);
                    }
                    if ui.button("Report Changes…").clicked() {
                        act = Some(Act::Report);
                    }
                    ui.checkbox(&mut w.only_errors, "Only Show Errors");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            act = Some(Act::Close);
                        }
                    });
                });
                // keys: Space toggles the Enable box of the focused / selected rows; Enter = the default button
                // (Validate Changes, then Execute Changes once every executed row has passed)
                if !ui.ctx().egui_wants_keyboard_input() {
                    if ui.input(|i| i.key_pressed(egui::Key::Space)) {
                        w.toggle_selected();
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !w.executed && !stale {
                        let ((ok, bad), _) = w.results();
                        act = Some(if ok > 0 && bad == 0 && ok == run {
                            Act::Execute
                        } else {
                            Act::Validate
                        });
                    }
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        let close = !open || matches!(act, Some(Act::Close | Act::Differences));
        let again = matches!(act, Some(Act::Differences)).then(|| w.board.clone());
        self.eco = Some(w);
        match act {
            Some(Act::Validate) => self.eco_validate(),
            Some(Act::Execute) => {
                self.eco_execute();
            }
            Some(Act::Report) => {
                self.eco_report();
            }
            Some(Act::Probe(id)) => {
                self.eco_probe(id);
            }
            Some(Act::Close | Act::Differences) | None => {}
        }
        if close {
            self.eco_close();
        }
        if let Some(board) = again {
            self.open_differences(&board);
        }
    }
}

/// A fresh `UniqueID` for a record the editor adds (8 capital letters, as the files carry them – QUEUE Q-104).
fn new_unique_id(salt: u64) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = (t ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A) | 1;
    (0..8)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (b'A' + (x % 26) as u8) as char
        })
        .collect()
}
