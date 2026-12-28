//! The multi-board assembly document (QUEUE Q-215 phase 2, spec docs/features Q-215 §7b): one `.TrMbd` file of OUR
//! format opened as a document tab "<name>.TrMbd" – a document of its own beside (never inside) the open board
//! project, like the harness library tab.
//!
//! Phase 2 shows one table, Boards: Designator | Project | Board | Status. A board entry references a board project
//! (`.PrjPcb` / `.kicad_pro`, path relative to the folder of the `.TrMbd`, `/` separators) and one board document
//! of it. The board project is only READ (to list its board documents and to compute the status); nothing here ever
//! writes a board file. An entry whose project or board document is gone stays in the assembly and shows the reason
//! in red (§5.2); the status is computed at open, after Add and on Reload Boards – there is no file watcher.
//!
//! Editing goes through `tr_edit::assembly::AssemblyEditor`: every edit is one labelled transaction (Edit › Undo /
//! Redo show the label), IDs survive undo / redo, undoing back to the saved state makes the document clean again.
//! The designator cell is edited in place: a double click (or Enter / F2 on the selected row) opens it, Enter
//! commits, Esc cancels; an empty or used name is refused in the cell with the reason. Delete removes the selected
//! board entry (one transaction; its connectors and connections go with it and come back with Undo).
//!
//! Saving writes only the `.TrMbd` (canonical text of `tr_model::assembly_file`).
//!
//! Phase 3 (spec §7c.5) adds the connectors and the Direct connections. The board document of every board entry is
//! READ (the project readers; kept per board entry, read again on Reload Boards) for its components, their pins and
//! the pins' nets. Under Boards the tab shows Connectors (Connector | Pins | Status), Connections (Connection |
//! Kind | Pairs) and, for the selected Direct connection, its pin map (Pin A | Net A | Pin B | Net B – the Pin B
//! cell is a pick list of B's pins). Assembly › Import Connectors… offers the components a board marks as
//! connectors (or, when it marks none, the designators J / P / X / CN to tick); two selected connectors (Ctrl+click
//! adds the second) are joined by Connect Direct. A connector's Status says whether its component is still on the
//! board as stored: Reload Boards follows a designator that changed under the same source key (one transaction
//! "Update Connectors <board>", one Messages line per change); a connector that is gone stays, shown red.
//!
//! Phase 4 (spec §7d) adds the check and the system nets, both from `tr_model::assembly_check` over the boards as
//! read last ([`BoardRead`] is its `BoardFacts`). Check Assembly (the button of the tab, Assembly › Check Assembly)
//! runs on command only: the app writes one Messages row per finding, and the row's jump selects the board entry,
//! connector, connection, pin pair or system net the finding is about ([`AssemblyDoc::show_finding`]). The tab keeps
//! the numbers of the last check and says when the document changed since. The System Nets list (the tab's tick
//! box, View › System Nets) is a view of the model – it follows every edit and every reading of the boards.

use crate::assembly_canvas::ViewMode;
use crate::assembly_cmds::AsmCmd;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Q-295 (G27 D4): hover text of the greyed Assembly menu items (and View › System Nets) while no assembly is open.
pub const NONE_OPEN: &str = "Open or create an assembly first (File › New › Multi-board Assembly… or File › Open Multi-board Assembly…)";
/// Q-295 (G27 D4): hover text while several assemblies are open and none of their tabs is the active document.
pub const NONE_FOCUSED: &str = "Click the tab of the assembly first";

use tr_edit::assembly::AssemblyEditor;
use tr_model::assembly::{pin_order, Assembly, ConnectionKind, ConnectorRef};
use tr_model::assembly_check as check;
use tr_model::assembly_connector;
use tr_model::assembly_link::{self as link, BoardComponent};

pub use crate::assembly_import::{import_dialog, ImportDialog, ImportGroup, ImportRow};
use tr_model::our_id::{IdSource, OurId};
use tr_model::sch::DocKind;

/// Lower-case check of the file extension (`.TrMbd`).
pub fn is_assembly_path(p: &str) -> bool {
    let ext = tr_model::assembly_file::EXTENSION.to_ascii_lowercase();
    Path::new(p.trim())
        .extension()
        .is_some_and(|e| e.to_string_lossy().to_ascii_lowercase() == ext)
}

/// Whether a board entry's references resolve on disk (spec §7b.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardStatus {
    Ok,
    /// The board project file is not there (its stored relative path).
    ProjectMissing(String),
    /// The board project exists but could not be read (the reader's text).
    ProjectUnreadable(String),
    /// The board project does not list the board document (its stored name).
    BoardNotInProject(String),
}

impl BoardStatus {
    pub fn is_ok(&self) -> bool {
        *self == BoardStatus::Ok
    }

    /// The Status cell (and the Projects panel row) text.
    pub fn text(&self) -> String {
        match self {
            BoardStatus::Ok => "ok".into(),
            BoardStatus::ProjectMissing(p) => format!("board project missing: {p}"),
            BoardStatus::ProjectUnreadable(e) => format!("board project not readable: {e}"),
            BoardStatus::BoardNotInProject(d) => format!("board document not in the project: {d}"),
        }
    }
}

/// What an assembly needs from the board document of one board entry (the document is only read): the placed
/// components and the nets of their pins. The table, the check and the system nets read this ONE thing
/// (spec §7d.1).
pub type BoardRead = check::BoardFacts;

/// The net of a pin as the pin map table shows it (several nets on one pin number: all, `, ` between).
fn net_text(read: &BoardRead, designator: &str, pin: &str) -> String {
    read.nets(designator, pin).join(", ")
}

/// The file of the board document `board` (as the project lists it) of the board project `project_file`.
pub fn board_file(project_file: &Path, board: &str) -> PathBuf {
    // a document outside the project folder may be listed with its full path (Add Existing), as in `OpenProject::resolve`
    if Path::new(board).is_absolute() {
        return PathBuf::from(board);
    }
    let dir = project_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    board.split(['\\', '/']).fold(dir, |p, s| p.join(s))
}

/// The board project stored as `stored` in an assembly of the folder `dir`.
pub(crate) fn stored_path(dir: &Path, stored: &str) -> PathBuf {
    stored.split('/').fold(dir.to_path_buf(), |p, s| p.join(s))
}

/// Board entries in designator order (digit runs as numbers: MB2 before MB10).
pub(crate) fn board_rows(asm: &Assembly) -> Vec<OurId> {
    let mut v: Vec<_> = asm.boards().map(|b| (&b.designator, b.id())).collect();
    v.sort_by(|a, b| tr_model::assembly::pin_order(a.0, b.0));
    v.into_iter().map(|(_, id)| id).collect()
}

/// Reads the board document `board` (as the project lists it) of the board project `project_file` – only reads.
pub fn read_board(project_file: &Path, board: &str) -> Result<BoardRead, String> {
    let path = board_file(project_file, board);
    if crate::kicad::is_kicad_file(project_file) {
        crate::kicad::read_board(&path, board).map(|f| BoardRead::from_board(&f.board))
    } else {
        tr_io_refeda::pcbdoc::read_pcbdoc(&path)
            .map(|(b, _)| BoardRead::from_board(&b))
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Whether a connector reference still means a component of its board as read last (spec §7c.4: a status of the
/// open document, never stored in the file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectorStatus {
    Ok,
    /// The board document of its board entry could not be read: nothing is known.
    BoardNotRead,
    /// The component is there but differs from what the reference stores (the first note of the resolution);
    /// Reload Boards takes the change over.
    Changed(String),
    /// No component of the board matches the reference. It is kept.
    Unresolved,
}

impl ConnectorStatus {
    /// The Status cell text.
    pub fn text(&self) -> String {
        match self {
            ConnectorStatus::Ok => "ok".into(),
            ConnectorStatus::BoardNotRead => "board not read".into(),
            ConnectorStatus::Changed(note) => {
                format!("changed on the board ({note}) – Reload Boards updates it")
            }
            ConnectorStatus::Unresolved => "not on the board any more".into(),
        }
    }
}

/// One row of the pin map table of a Direct connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinRow {
    pub a: String,
    pub net_a: String,
    /// The pin of B paired with `a` (`None` = not connected).
    pub b: Option<String>,
    pub net_b: String,
    /// Connector A has the pin `a` (false: a pair names a pin the connector does not have).
    pub a_known: bool,
}

pub(crate) fn pins_text(n: usize) -> String {
    if n == 1 {
        "1 pin".into()
    } else {
        format!("{n} pins")
    }
}

/// The designator cell being edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameEdit {
    pub board: OurId,
    pub text: String,
    /// Why the typed name was refused (shown under the cell; the editor stays open).
    pub error: Option<String>,
    /// The text field still has to take the keyboard (first frame).
    focus: bool,
}

/// One open assembly.
pub struct AssemblyDoc {
    pub path: PathBuf,
    pub ed: AssemblyEditor,
    /// Selected board entry or mechanical part (Delete removes it; Enter / F2 edits its designator).
    pub selected: Option<OurId>,
    pub rename: Option<NameEdit>,
    /// Selected connector references, in the order they were clicked (Connect Direct joins two).
    pub sel_connectors: Vec<OurId>,
    /// Selected connection (its pin map is shown under the Connections table).
    pub sel_connection: Option<OurId>,
    /// Selected harness entry, and the wire of it a finding points at ([`crate::assembly_harness`]).
    pub sel_harness: Option<crate::assembly_harness::Selected>,
    /// Why a point of a cable was not taken, and the revision it was about ([`crate::assembly_route`]).
    pub(crate) route_refused: Option<(u64, String)>,
    /// The Add Harness File window of this tab.
    pub(crate) add_harness: Option<crate::assembly_harness::AddDialog>,
    /// What the tab knows about its mechanical parts ([`crate::assembly_parts`]).
    pub(crate) parts: crate::assembly_parts::State,
    /// The board entry whose removal waits for the answer of the prompt (it has connectors).
    pub confirm_remove: Option<OurId>,
    /// The pair of a pin map a check finding points at (connection, pin of A, pin of B) – shown marked in the pin
    /// map table until another row is selected.
    pub sel_pair: Option<(OurId, String, String)>,
    /// A text typed into Properties › Placement that was not taken (Q-215 ph5 b, [`crate::assembly_props`]).
    pub placement_refused: Option<crate::assembly_props::Refused>,
    /// What the last Put on … said ([`crate::assembly_mate`]).
    pub(crate) mate_note: Option<crate::assembly_mate::Note>,
    /// A board that is placed stops in front of the others (a choice of the window, not kept in the file).
    pub stop_at_collisions: bool,
    /// Why the last placement is not the one asked for.
    pub placement_note: Option<crate::assembly_props::Note>,
    /// The System Nets list is shown in the tab (View › System Nets).
    pub show_system_nets: bool,
    /// Selected system net (its name).
    pub sel_system_net: Option<String>,
    /// What the last Check Assembly found (`None` = not run since the document was opened).
    pub last_check: Option<CheckSummary>,
    /// What the tab shows: the tables, the block view, or both (Q-215 ph4b; default both).
    pub view_mode: crate::assembly_canvas::ViewMode,
    /// Pan / zoom and the running drag of the block view.
    pub canvas: crate::assembly_canvas::CanvasState,
    /// Camera and scenes of the 3D view (Q-215 ph5 c).
    pub view3d: crate::assembly_3d::Assembly3d,
    /// The running Export STEP of this assembly.
    pub export_job: Option<crate::assembly_job::ExportJob>,
    /// What the box Update on Save shows; the choice itself is the app's ([`crate::step_live`]).
    pub(crate) step_live: bool,
    /// The selected row still has to be scrolled into view (a Messages row took the user to it).
    pub(crate) reveal: bool,
    status: BTreeMap<OurId, BoardStatus>,
    /// What was read from the board document of each board entry (`Err` = why it was not read).
    pub(crate) read: BTreeMap<OurId, Result<BoardRead, String>>,
    /// Per harness entry: its harness file as read last ([`crate::assembly_harness`]).
    pub(crate) harness_read: check::Harnesses,
    /// The harness files as they are on the disk, as far as this tab knows ([`crate::assembly_harness_edit`]).
    pub(crate) harness_disk: BTreeMap<String, tr_model::harness::Harness>,
    /// Lines for Messages from places that draw nothing.
    pub(crate) said: Vec<String>,
    connector_status: BTreeMap<OurId, ConnectorStatus>,
    /// Counts the readings of the boards (with the editor's revision: the state a check result belongs to).
    pub(crate) read_generation: u64,
    /// Counts the times every board was read again (opening, Reload Boards): what was built from a board file
    /// before is old then.
    reloads: u64,
    /// The system nets of the state (revision, reading) they were computed for.
    system_nets: Option<((u64, u64), Vec<check::SystemNet>)>,
    /// The number of the checked content per editor revision (see [`AssemblyDoc::state`]).
    content: std::cell::RefCell<ContentStamp>,
}

/// Which content of the assembly an editor revision holds, as far as the check and the system nets look at it:
/// everything but the places of the blocks in the block view (`boards[].block`, view-only).
#[derive(Default)]
struct ContentStamp {
    /// The editor revision the number was worked out for.
    seen: Option<u64>,
    /// Goes up whenever the content differs from the content of the revision seen before.
    number: u64,
    /// The assembly of `number` with every block place taken out.
    content: Option<Assembly>,
}

/// The numbers of one Check Assembly run and the state of the document it looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckSummary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    /// The findings in the order of the report (the Messages rows of the check, the marks of the block view).
    pub findings: Vec<check::Finding>,
    /// Which findings mark which block and port of the block view.
    pub marks: check::Marks,
    /// (checked content, board reading) the check ran on.
    state: (u64, u64),
}

impl CheckSummary {
    /// `no findings`, `1 error`, `2 errors, 1 warning, 3 info`.
    pub fn text(&self) -> String {
        count_text(self.errors, self.warnings, self.infos)
    }
}

/// The numbers of a check in words: `no findings`, `1 error`, `2 errors, 1 warning, 3 info`.
pub fn count_text(errors: usize, warnings: usize, infos: usize) -> String {
    let n = |n: usize, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let parts: Vec<String> = [
        n(errors, "error", "errors"),
        n(warnings, "warning", "warnings"),
        n(infos, "info", "info"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        "no findings".into()
    } else {
        parts.join(", ")
    }
}

impl std::fmt::Debug for AssemblyDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssemblyDoc")
            .field("path", &self.path)
            .field("revision", &self.ed.revision())
            .finish_non_exhaustive()
    }
}

/// The board documents a board project lists (as the project lists them, `/` separators). Only reads the project
/// file. A project without a board document is refused with "<file> lists no board document".
pub fn boards_of_project(file: &Path) -> Result<Vec<String>, String> {
    let p = crate::project::OpenProject::open(file)?;
    let v: Vec<String> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == DocKind::Pcb)
        .map(|d| d.path.replace('\\', "/"))
        .collect();
    if v.is_empty() {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| file.display().to_string());
        return Err(format!("{name} lists no board document"));
    }
    Ok(v)
}

fn same_component(a: &Component, b: &Component) -> bool {
    if cfg!(windows) {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    } else {
        a == b
    }
}

/// `target` relative to the folder `base` with `/` separators (`..` where needed) – `None` when no relative path
/// exists (another drive on Windows) or a part is not valid UTF-8. Both are made absolute first.
pub fn relative_path(base: &Path, target: &Path) -> Option<String> {
    let base = std::path::absolute(base).ok()?;
    let target = std::path::absolute(target).ok()?;
    let b: Vec<Component> = base
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    let t: Vec<Component> = target
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect();
    let common = b
        .iter()
        .zip(&t)
        .take_while(|(x, y)| same_component(x, y))
        .count();
    // nothing shared, or only part of the root (`C:` without `\`): another drive / root
    let root_len = b
        .iter()
        .take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
        .count();
    if common == 0 || common < root_len {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for _ in common..b.len() {
        parts.push("..".into());
    }
    for c in &t[common..] {
        parts.push(c.as_os_str().to_str()?.to_string());
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

impl AssemblyDoc {
    /// A document over `asm` read from / to be written to `path` (unmodified).
    pub fn new(path: PathBuf, asm: Assembly) -> AssemblyDoc {
        AssemblyDoc::from_editor(path, AssemblyEditor::new(asm))
    }

    /// Same with another ID source (tests: reproducible IDs).
    pub fn with_ids(path: PathBuf, asm: Assembly, ids: Box<dyn IdSource>) -> AssemblyDoc {
        AssemblyDoc::from_editor(path, AssemblyEditor::with_ids(asm, ids))
    }

    fn from_editor(path: PathBuf, ed: AssemblyEditor) -> AssemblyDoc {
        let mut d = AssemblyDoc {
            path,
            ed,
            selected: None,
            rename: None,
            sel_connectors: Vec::new(),
            sel_connection: None,
            sel_harness: None,
            route_refused: None,
            add_harness: None,
            parts: Default::default(),
            confirm_remove: None,
            sel_pair: None,
            placement_refused: None,
            mate_note: None,
            stop_at_collisions: true,
            placement_note: None,
            show_system_nets: false,
            sel_system_net: None,
            last_check: None,
            view_mode: Default::default(),
            canvas: Default::default(),
            view3d: Default::default(),
            export_job: None,
            step_live: false,
            reveal: false,
            status: BTreeMap::new(),
            read: BTreeMap::new(),
            harness_read: BTreeMap::new(),
            harness_disk: BTreeMap::new(),
            said: Vec::new(),
            connector_status: BTreeMap::new(),
            read_generation: 0,
            reloads: 0,
            system_nets: None,
            content: Default::default(),
        };
        d.reload_boards();
        d
    }

    /// Reads the file. A reader error (incl. a newer `version`) is the reader's text with the file path – the caller
    /// shows it as ONE Messages line and opens nothing (§7b.4).
    pub fn open(path: &Path) -> Result<AssemblyDoc, String> {
        let bytes =
            std::fs::read(path).map_err(|e| crate::open_input::readable_io_error(&e, path))?;
        let asm = Assembly::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(AssemblyDoc::new(path.to_path_buf(), asm))
    }

    pub fn assembly(&self) -> &Assembly {
        self.ed.assembly()
    }

    /// File name without the extension (the assembly's name in the Create dialog).
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// The folder board project paths are relative to.
    pub fn dir(&self) -> PathBuf {
        self.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    pub fn is_dirty(&self) -> bool {
        self.ed.is_dirty() || self.typing_in_harness()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.ed.undo_label()
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.ed.redo_label()
    }

    /// Board entries in designator order.
    pub fn rows(&self) -> Vec<OurId> {
        board_rows(self.assembly())
    }

    /// The board entry with designator `d`.
    pub fn board_by_designator(&self, d: &str) -> Option<OurId> {
        self.assembly()
            .boards()
            .find(|b| b.designator == d)
            .map(|b| b.id())
    }

    pub fn status(&self, id: OurId) -> BoardStatus {
        self.status.get(&id).cloned().unwrap_or(BoardStatus::Ok)
    }

    /// Where the board project stored as `stored` (relative to the assembly folder, `/` between parts) is on disk:
    /// the assembly folder joined with every part as written (the Status columns read this file).
    pub fn project_path(&self, stored: &str) -> PathBuf {
        stored_path(&self.dir(), stored)
    }

    /// The hover text of a board's Project cell (QUEUE Q-298): the full path of the board project (lexically
    /// cleaned, no disk access), the text stored in the assembly, and the status when the board is not ok.
    pub fn project_hover(&self, id: OurId) -> String {
        let Some(b) = self.ed.assembly().board(id) else {
            return String::new();
        };
        let full = clean_path(&self.project_path(&b.project));
        let mut t = format!("{}\nstored in the assembly: {}", full.display(), b.project);
        let st = self.status(id);
        if !st.is_ok() {
            t.push('\n');
            t.push_str(&st.text());
        }
        t
    }

    /// Reads every referenced board project and board document again and recomputes the Status columns. Changes
    /// nothing in the assembly ([`Self::reload_and_resolve`] is the Reload Boards command).
    pub fn reload_boards(&mut self) {
        self.reloads += 1;
        self.refresh(true);
    }

    /// How many times every board was read again (opening the document counts).
    pub fn reloads(&self) -> u64 {
        self.reloads
    }

    /// Switches what the tab shows. `Both` keeps the view shown last on its right side.
    pub fn set_view_mode(&mut self, mode: ViewMode) {
        self.stop_connector_pick();
        match mode {
            ViewMode::View3d => self.view3d.last = true,
            ViewMode::BlockView => self.view3d.last = false,
            ViewMode::Tables | ViewMode::Both => {}
        }
        self.view_mode = mode;
    }

    /// The tab shows the block view (alone, or beside the tables).
    pub fn shows_block_view(&self) -> bool {
        match self.view_mode {
            ViewMode::BlockView => true,
            ViewMode::Both => !self.view3d.last,
            ViewMode::Tables | ViewMode::View3d => false,
        }
    }

    /// Recomputes the Status columns. The board projects are listed again; a board document is read again only
    /// with `reread` (or when it was not read yet).
    pub fn refresh(&mut self, reread: bool) {
        let mut listed: BTreeMap<String, Result<Vec<String>, String>> = BTreeMap::new();
        let mut fresh: BTreeMap<(String, String), Result<BoardRead, String>> = BTreeMap::new();
        let mut old = std::mem::take(&mut self.read);
        // a new reading (Reload Boards), or an entry whose reading is not the one it had: only then does a check
        // result stop describing the boards (an undo of a block move reads nothing and changes nothing here)
        let mut changed = reread;
        let mut status = BTreeMap::new();
        let mut read = BTreeMap::new();
        for b in self.ed.assembly().boards() {
            let file = self.project_path(&b.project);
            let s = if !file.is_file() {
                BoardStatus::ProjectMissing(b.project.clone())
            } else {
                match listed
                    .entry(b.project.clone())
                    .or_insert_with(|| boards_of_project(&file))
                {
                    Err(e) if !e.ends_with("lists no board document") => {
                        BoardStatus::ProjectUnreadable(e.clone())
                    }
                    Err(_) => BoardStatus::BoardNotInProject(b.board.clone()),
                    Ok(v) if v.iter().any(|d| d.eq_ignore_ascii_case(&b.board)) => BoardStatus::Ok,
                    Ok(_) => BoardStatus::BoardNotInProject(b.board.clone()),
                }
            };
            let before = old.remove(&b.id());
            let r = if !s.is_ok() {
                Err(s.text())
            } else if let (false, Some(Ok(_))) = (reread, &before) {
                // what was read stays until Reload Boards (an entry never changes its project or board)
                status.insert(b.id(), s);
                read.insert(b.id(), before.expect("matched above"));
                continue;
            } else {
                fresh
                    .entry((b.project.clone(), b.board.clone()))
                    .or_insert_with(|| read_board(&file, &b.board))
                    .clone()
            };
            changed |= before.as_ref() != Some(&r);
            status.insert(b.id(), s);
            read.insert(b.id(), r);
        }
        self.status = status;
        self.read = read;
        changed |= self.refresh_harnesses(reread);
        self.look_for_parts();
        if changed {
            self.read_generation += 1;
        }
        self.refresh_connectors();
    }

    /// The connector references of board entry `board`, in designator order.
    fn connectors_of(&self, board: OurId) -> Vec<&ConnectorRef> {
        let mut v: Vec<&ConnectorRef> = self
            .ed
            .assembly()
            .connectors()
            .filter(|c| c.board() == board)
            .collect();
        v.sort_by(|a, b| pin_order(&a.designator, &b.designator).then(a.id().cmp(&b.id())));
        v
    }

    /// Recomputes the connector Status column from the boards as read last (no file is touched) and forgets the
    /// selection of rows that are gone.
    fn refresh_connectors(&mut self) {
        let mut out = BTreeMap::new();
        for b in self.ed.assembly().boards() {
            let refs = self.connectors_of(b.id());
            match self.read.get(&b.id()) {
                Some(Ok(r)) => {
                    let resolved =
                        link::resolve(&b.designator, refs.iter().copied(), &r.components);
                    for (x, stored) in resolved.iter().zip(&refs) {
                        let st = if !x.is_resolved() {
                            ConnectorStatus::Unresolved
                        } else {
                            // compared in the stored (canonical) form, as the editor does
                            let mut scratch = (*stored).clone();
                            match scratch.set_state(&x.state) {
                                Ok(()) if scratch == **stored => ConnectorStatus::Ok,
                                // no note: the file has no source key yet, on the board nothing changed
                                _ => x
                                    .notes
                                    .first()
                                    .cloned()
                                    .map_or(ConnectorStatus::Ok, ConnectorStatus::Changed),
                            }
                        };
                        out.insert(x.connector, st);
                    }
                }
                _ => {
                    for c in refs {
                        out.insert(c.id(), ConnectorStatus::BoardNotRead);
                    }
                }
            }
        }
        self.connector_status = out;
        let asm = self.ed.assembly();
        let kept: Vec<OurId> = self
            .sel_connectors
            .iter()
            .copied()
            .filter(|id| asm.takes_plug(*id))
            .collect();
        let connection = self
            .sel_connection
            .filter(|id| asm.connection(*id).is_some());
        let confirm = self.confirm_remove.filter(|id| asm.board(*id).is_some());
        let pair = self
            .sel_pair
            .take()
            .filter(|(id, _, _)| connection == Some(*id));
        self.sel_connectors = kept;
        self.sel_connection = connection;
        self.confirm_remove = confirm;
        self.sel_pair = pair;
    }

    /// The state a check result or the system nets belong to: changes with every edit / undo / redo that changes
    /// what the check looks at, and with every reading of the boards. Moving a block of the block view changes
    /// neither (Q-215 ph4b step c): the place of a block is view-only, the last check stays current. The same
    /// holds for the placement of a board in space (ph5): the check does not look at it.
    fn state(&self) -> (u64, u64) {
        let revision = self.ed.revision();
        let mut stamp = self.content.borrow_mut();
        if stamp.seen != Some(revision) {
            let mut now = self.ed.assembly().clone();
            let ids: Vec<OurId> = now.boards().map(|b| b.id()).collect();
            for id in ids {
                if let Some(b) = now.board_mut(id) {
                    b.block = None;
                    // Q-215 ph5 (spec §7f.4): placing a board in space does not make the last check old either
                    b.transform = tr_model::assembly::Transform::IDENTITY;
                    b.side_up = tr_model::assembly::SideUp::Top;
                }
            }
            now.forget_routes();
            if stamp.content.as_ref() != Some(&now) {
                stamp.number += 1;
                stamp.content = Some(now);
            }
            stamp.seen = Some(revision);
        }
        (stamp.number, self.read_generation)
    }

    /// Assembly › Check Assembly (spec §5.6, §7d): checks the assembly against its boards as read last – reads no
    /// file, changes nothing in the assembly. Runs on command only; the numbers are kept for the tab's status line.
    pub fn check(&mut self) -> check::Report {
        let report = self.report();
        let count = |s: check::Severity| report.findings.iter().filter(|f| f.severity == s).count();
        self.last_check = Some(CheckSummary {
            errors: count(check::Severity::Error),
            warnings: count(check::Severity::Warning),
            infos: count(check::Severity::Info),
            findings: report.findings.clone(),
            marks: check::marks(self.ed.assembly(), &self.read, &self.harness_read, &report),
            state: self.state(),
        });
        self.system_nets = Some((self.state(), report.system_nets.clone()));
        report
    }

    /// What [`Self::check`] would find now, with nothing kept: the tab's `Last check` line and the Messages stay as
    /// they are (the read-only MCP tool `assembly_check`).
    pub fn report(&self) -> check::Report {
        check::check(self.ed.assembly(), &self.read, &self.harness_read)
    }

    /// The summary line of a check: `Check Assembly Sys.TrMbd: 3 errors, 4 info – 2 boards, 2 connections, 2 system
    /// nets` (the first Messages line of Check Assembly; the MCP tool `assembly_check` says the same).
    pub fn check_headline(&self, report: &check::Report) -> String {
        let count = |n: usize, one: &str, many: &str| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {many}")
            }
        };
        let of = |s: check::Severity| report.findings.iter().filter(|f| f.severity == s).count();
        let asm = self.assembly();
        format!(
            "Check Assembly {}: {} – {}, {}, {}",
            self.file_name(),
            count_text(
                of(check::Severity::Error),
                of(check::Severity::Warning),
                of(check::Severity::Info)
            ),
            count(asm.boards().count(), "board", "boards"),
            count(asm.connections().count(), "connection", "connections"),
            count(report.system_nets.len(), "system net", "system nets"),
        )
    }

    /// The last check result still describes the document (no edit and no reading of the boards since).
    pub fn check_is_current(&self) -> bool {
        self.last_check
            .as_ref()
            .is_some_and(|c| c.state == self.state())
    }

    /// The system nets (spec §5.7): board nets joined through the pin maps of the Direct connections, from the
    /// boards as read last. Computed again only after an edit or a reading of the boards.
    pub fn system_nets(&mut self) -> &[check::SystemNet] {
        let state = self.state();
        if self.system_nets.as_ref().map(|(s, _)| *s) != Some(state) {
            let nets = check::system_nets(self.ed.assembly(), &self.read, &self.harness_read);
            self.system_nets = Some((state, nets));
        }
        self.system_nets
            .as_ref()
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[])
    }

    /// What the selected system net runs through (the block view highlights these ports and lines). `None`: no
    /// system net is selected, or the selected one is gone.
    pub fn system_net_reach(&mut self) -> Option<(String, check::Reach)> {
        let name = self.sel_system_net.clone()?;
        let net = self.system_nets().iter().find(|n| n.name == name)?.clone();
        let reach =
            check::system_net_reach(self.ed.assembly(), &self.read, &self.harness_read, &net);
        Some((name, reach))
    }

    /// Selects system net `name` in the System Nets list (the list is shown). False when no system net has that
    /// name now.
    pub fn select_system_net(&mut self, name: &str) -> bool {
        if !self.system_nets().iter().any(|n| n.name == name) {
            return false;
        }
        self.clear_selection();
        self.show_system_nets = true;
        self.sel_system_net = Some(name.to_string());
        true
    }

    /// The cross-link of a check finding: selects the row the finding points at (a pair: its connection, with the
    /// pair marked in the pin map; a system net: its row, the list is shown). False when that row is not in the
    /// assembly any more – nothing changes then.
    pub fn show_finding(&mut self, target: &check::Target) -> bool {
        let asm = self.ed.assembly();
        match target {
            check::Target::Board(id) if asm.board(*id).is_some() => self.select_board(*id),
            check::Target::Connector(id) if asm.connector(*id).is_some() => {
                self.select_connector(*id, false)
            }
            check::Target::Connection(id) if asm.connection(*id).is_some() => {
                self.select_connection(*id)
            }
            check::Target::Pair { connection, a, b } if asm.connection(*connection).is_some() => {
                self.select_connection(*connection);
                self.sel_pair = Some((*connection, a.clone(), b.clone()));
            }
            check::Target::Harness(id) if asm.harness(*id).is_some() => self.select_harness(*id),
            check::Target::Wire { harness, wire } if asm.harness(*harness).is_some() => {
                // a wire taken out of the harness file since the check: its harness is shown
                let read = self.harness_read(*harness);
                if read.is_ok_and(|h| h.wires.iter().any(|w| w.id == *wire)) {
                    self.select_wire(*harness, *wire)
                } else {
                    self.select_harness(*harness)
                }
            }
            check::Target::SystemNet(name) => {
                if !self.select_system_net(name) {
                    return false;
                }
            }
            _ => return false,
        }
        self.reveal = true;
        true
    }

    /// Assembly › Reload Boards (spec §5.5): reads the boards again and stores what the resolution found – a
    /// connector whose designator changed under the same source key follows it, changed pins are taken over; one
    /// transaction "Update Connectors <board>" per board entry with a change. Returns the lines for Messages. A
    /// connector that is not on its board any more is kept as it is (Status says so); a board that could not be
    /// read changes nothing.
    pub fn reload_and_resolve(&mut self) -> Vec<String> {
        self.reload_boards();
        let mut notes = Vec::new();
        for id in self.rows() {
            let Some(name) = self.ed.assembly().board(id).map(|b| b.designator.clone()) else {
                continue;
            };
            let resolved = match self.read.get(&id) {
                Some(Ok(r)) => link::resolve(&name, self.connectors_of(id), &r.components),
                _ => continue,
            };
            for x in &resolved {
                notes.extend(x.notes.iter().cloned());
            }
            if let Err(e) = self.ed.apply_resolution(id, &resolved) {
                notes.push(format!("Update Connectors {name} refused: {e}"));
            }
        }
        self.refresh_connectors();
        notes
    }

    /// What was read from the board documents, by board entry.
    pub(crate) fn readings(&self) -> &BTreeMap<OurId, Result<BoardRead, String>> {
        &self.read
    }

    /// What was read from the board document of board entry `id` (`Err` = why not).
    pub fn board_read(&self, id: OurId) -> Result<&BoardRead, String> {
        match self.read.get(&id) {
            Some(Ok(r)) => Ok(r),
            Some(Err(e)) => Err(e.clone()),
            None => Err("board not read".into()),
        }
    }

    pub fn connector_status(&self, id: OurId) -> ConnectorStatus {
        self.connector_status
            .get(&id)
            .cloned()
            .unwrap_or(ConnectorStatus::BoardNotRead)
    }

    /// Connector references in table order: by board designator, then connector designator (digit runs as
    /// numbers).
    pub fn connector_rows(&self) -> Vec<OurId> {
        self.rows()
            .into_iter()
            .flat_map(|b| {
                self.connectors_of(b)
                    .into_iter()
                    .map(|c| c.id())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Connections in table order (by their name, digit runs as numbers).
    pub fn connection_rows(&self) -> Vec<OurId> {
        let mut v: Vec<(String, OurId)> = self
            .ed
            .assembly()
            .connections()
            .map(|n| (self.ed.connection_name(n), n.id()))
            .collect();
        v.sort_by(|a, b| pin_order(&a.0, &b.0).then(a.1.cmp(&b.1)));
        v.into_iter().map(|(_, id)| id).collect()
    }

    /// The connector reference shown as `name` (`MB1:J1`).
    pub fn connector_by_name(&self, name: &str) -> Option<OurId> {
        self.ed
            .assembly()
            .connectors()
            .map(|c| c.id())
            .find(|id| self.ed.end_name(*id) == name)
    }

    /// The connection shown as `name` (`MB1:J1 – MB2:J1`).
    pub fn connection_by_name(&self, name: &str) -> Option<OurId> {
        self.ed
            .assembly()
            .connections()
            .find(|n| self.ed.connection_name(n) == name)
            .map(|n| n.id())
    }

    /// Selects board entry `id` (the only selected row of the tab).
    pub fn select_board(&mut self, id: OurId) {
        self.clear_selection();
        self.selected = Some(id);
    }

    /// A click on a connector row: it becomes the only selected row; with `add` (Ctrl / Shift held) it is added
    /// to – or, when already selected, taken out of – the selected connectors.
    pub fn select_connector(&mut self, id: OurId, add: bool) {
        let before = std::mem::take(&mut self.sel_connectors);
        self.clear_selection();
        self.sel_connectors = before;
        if !add {
            self.sel_connectors = vec![id];
        } else if let Some(i) = self.sel_connectors.iter().position(|x| *x == id) {
            self.sel_connectors.remove(i);
        } else {
            self.sel_connectors.push(id);
        }
    }

    /// Selects connection `id` (its pin map is shown).
    pub fn select_connection(&mut self, id: OurId) {
        self.clear_selection();
        self.sel_connection = Some(id);
    }

    /// Nothing is selected (a click on empty space of the block view).
    pub fn clear_selection(&mut self) {
        self.leave_harness();
        self.stop_connector_pick();
        self.selected = None;
        self.sel_connectors.clear();
        self.sel_connection = None;
        self.sel_pair = None;
        self.sel_system_net = None;
    }

    /// Block view: the block of board entry `id` is put at `to` (top-left corner, snapped to the 2.54 mm grid) –
    /// one transaction "Move Block <designator>"; the place it already has changes nothing.
    pub fn move_block(&mut self, id: OurId, to: [tr_model::units::Coord; 2]) -> Result<(), String> {
        self.ed
            .move_block(id, to)
            .map_err(|e| format!("Move Block refused: {e}"))
    }

    /// Block view: an arrow key moves the block of board entry `id` by `by` grid steps (X right, Y down) – one
    /// transaction "Move Block <designator>" per key press.
    pub fn nudge_block(&mut self, id: OurId, by: [i8; 2]) -> Result<(), String> {
        use tr_model::assembly_view as av;
        let layout = av::layout(self.assembly());
        let Some(b) = layout.blocks.iter().find(|b| b.board == id) else {
            return Ok(());
        };
        let to = [
            b.at[0] + tr_model::units::Coord::from(by[0]) * av::GRID,
            b.at[1] + tr_model::units::Coord::from(by[1]) * av::GRID,
        ];
        self.move_block(id, to)
    }

    /// Block view: the port of connector `from` was dropped on the port of `onto`. Allowed
    /// (`assembly_view::port_drop`) = the ordinary Connect Direct, the new connection becomes the selected row
    /// (`Ok(Some)`); the same port = nothing (`Ok(None)`); refused = the sentence for the status bar.
    pub fn drop_port(&mut self, from: OurId, onto: OurId) -> Result<Option<OurId>, String> {
        use tr_model::assembly_view::{port_drop, PortDrop};
        match port_drop(self.assembly(), from, onto) {
            PortDrop::Nothing => Ok(None),
            PortDrop::Refused(why) => Err(why),
            PortDrop::Connect => {
                let id = self
                    .ed
                    .connect_direct(from, onto)
                    .map_err(|e| format!("Connect Direct refused: {e}"))?;
                self.refresh_connectors();
                self.select_connection(id);
                Ok(Some(id))
            }
        }
    }

    /// What Import Connectors offers now: per board entry the candidates of its board as read last.
    pub fn import_dialog(&self, key: &str) -> ImportDialog {
        let groups = self
            .rows()
            .into_iter()
            .filter_map(|id| {
                let b = self.ed.assembly().board(id)?;
                let mut g = ImportGroup {
                    board: id,
                    designator: b.designator.clone(),
                    rule: None,
                    error: None,
                    rows: Vec::new(),
                    others: Vec::new(),
                };
                match self.board_read(id) {
                    Ok(r) => {
                        let c = link::connector_candidates(&r.components);
                        let refs = self.connectors_of(id);
                        g.rule = Some(c.rule);
                        let offered =
                            |x: &BoardComponent| c.list.iter().any(|o| std::ptr::eq(*o, x));
                        let row = |component: &BoardComponent| {
                            let known = refs.iter().any(|x| {
                                link::is_referenced_by(
                                    component,
                                    &x.designator,
                                    x.source_key.as_deref(),
                                )
                            });
                            let reason = assembly_connector::reason(component);
                            ImportRow {
                                component: component.clone(),
                                // once a board has connectors here, the ones left out were left out on purpose
                                ticked: !known
                                    && offered(component)
                                    && (component.system_connector
                                        || refs.is_empty() && reason.likely()),
                                known,
                                reason,
                            }
                        };
                        let (rows, others): (Vec<_>, Vec<_>) =
                            r.components.iter().partition(|x| offered(x));
                        g.rows = rows.into_iter().map(row).collect();
                        let with_pins = others.into_iter().filter(|x| !x.pins.is_empty());
                        g.others = with_pins.map(row).collect();
                    }
                    Err(e) => g.error = Some(e),
                }
                Some(g)
            })
            .collect();
        ImportDialog {
            key: key.to_string(),
            groups,
            show_all: false,
            find: String::new(),
        }
    }

    /// Import Connectors: a connector reference for each component of `picks` (board entry, its components) the
    /// board entry does not reference yet – one transaction "Import Connectors <board> (<n>)" per board entry.
    /// Returns the number of references added (they become the selected connectors).
    pub fn import_connectors(
        &mut self,
        picks: &[(OurId, Vec<BoardComponent>)],
    ) -> Result<usize, String> {
        let mut added = Vec::new();
        let mut refused = None;
        for (board, components) in picks {
            match self.ed.import_connectors(*board, components) {
                Ok(ids) => added.extend(ids),
                Err(e) => {
                    refused = Some(format!("Import Connectors refused: {e}"));
                    break;
                }
            }
        }
        if !added.is_empty() {
            self.clear_selection();
            self.sel_connectors = added.clone();
        }
        self.refresh_connectors();
        match refused {
            Some(e) => Err(e),
            None => Ok(added.len()),
        }
    }

    /// The two connectors Connect Direct would join, or why it cannot.
    pub fn connect_pair(&self) -> Result<(OurId, OurId), String> {
        match self.sel_connectors.as_slice() {
            v @ [a, b] => match v.iter().find(|c| self.assembly().connector(**c).is_none()) {
                None => Ok((*a, *b)),
                Some(_) => {
                    Err("A cable goes to a mechanical part: use Connect with Harness".into())
                }
            },
            _ => Err("Select two connectors first (Ctrl+click adds the second)".into()),
        }
    }

    /// Assembly › Connect Direct: joins the two selected connectors with the default pin map (equal pin numbers)
    /// – one transaction "Connect <a> – <b>"; the new connection becomes the selected row.
    pub fn connect_selected(&mut self) -> Result<OurId, String> {
        let (a, b) = self.connect_pair()?;
        let id = self
            .ed
            .connect_direct(a, b)
            .map_err(|e| format!("Connect Direct refused: {e}"))?;
        self.refresh_connectors();
        self.select_connection(id);
        Ok(id)
    }

    /// Assembly › Disconnect: removes the selected connection – one transaction "Disconnect <a> – <b>".
    pub fn disconnect_selected(&mut self) -> Result<(), String> {
        let id = self
            .sel_connection
            .ok_or_else(|| "Select a connection first".to_string())?;
        self.ed
            .disconnect(id)
            .map_err(|e| format!("Disconnect refused: {e}"))?;
        self.refresh_connectors();
        Ok(())
    }

    /// Assembly › Remove Connector: removes the selected connector references with the connections using them –
    /// one transaction "Remove Connector <board>:<designator>" each. Returns how many were removed.
    pub fn remove_selected_connectors(&mut self) -> Result<usize, String> {
        let ids = self.sel_connectors.clone();
        if ids.is_empty() {
            return Err("Select a connector first".into());
        }
        let mut n = 0;
        let mut refused = None;
        for id in ids {
            let gone = if self.assembly().part_connector(id).is_some() {
                self.ed.remove_part_connector(id)
            } else {
                self.ed.remove_connector(id)
            };
            match gone {
                Ok(()) => n += 1,
                Err(e) => {
                    refused = Some(format!("Remove Connector refused: {e}"));
                    break;
                }
            }
        }
        self.refresh_connectors();
        match refused {
            Some(e) => Err(e),
            None => Ok(n),
        }
    }

    /// The rows of the pin map table of connection `id`: one per pin of connector A (and per pair that names a
    /// pin A does not have), a pin in several pairs once per pair; nets from the boards as read last.
    pub fn pin_rows(&self, id: OurId) -> Vec<PinRow> {
        let asm = self.ed.assembly();
        let Some(n) = asm.connection(id) else {
            return Vec::new();
        };
        let ca = asm.connector(n.a());
        let cb = n.b().and_then(|b| asm.connector(b));
        let net = |c: Option<&ConnectorRef>, pin: &str| -> String {
            c.and_then(|c| {
                self.read
                    .get(&c.board())
                    .and_then(|r| r.as_ref().ok())
                    .map(|r| net_text(r, &c.designator, pin))
            })
            .unwrap_or_default()
        };
        let own: Vec<String> = ca.map(|c| c.pins().to_vec()).unwrap_or_default();
        let mut pins: Vec<String> = own.clone();
        for (a, _) in n.pin_map() {
            if !pins.contains(a) {
                pins.push(a.clone());
            }
        }
        pins.sort_by(|a, b| pin_order(a, b));
        let mut rows = Vec::new();
        for a in pins {
            let a_known = own.contains(&a);
            let net_a = net(ca, &a);
            let paired: Vec<&String> = n
                .pin_map()
                .iter()
                .filter(|(x, _)| *x == a)
                .map(|(_, b)| b)
                .collect();
            if paired.is_empty() {
                rows.push(PinRow {
                    a: a.clone(),
                    net_a,
                    b: None,
                    net_b: String::new(),
                    a_known,
                });
                continue;
            }
            for b in paired {
                rows.push(PinRow {
                    a: a.clone(),
                    net_a: net_a.clone(),
                    b: Some(b.clone()),
                    net_b: net(cb, b),
                    a_known,
                });
            }
        }
        rows
    }

    /// The Pin B cell of a pin map row: the pair (`a`, `old_b`) of connection `id` becomes (`a`, `new_b`) – `None`
    /// = no pair on that side (so `old_b` `None` adds a pair, `new_b` `None` removes one). One transaction "Change
    /// Pin Map <a> – <b>"; the same map again is no transaction.
    pub fn set_pair(
        &mut self,
        id: OurId,
        a: &str,
        old_b: Option<&str>,
        new_b: Option<&str>,
    ) -> Result<(), String> {
        let n = self
            .ed
            .assembly()
            .connection(id)
            .ok_or_else(|| "The connection is not there any more".to_string())?;
        let mut pairs: Vec<(String, String)> = n
            .pin_map()
            .iter()
            .filter(|(x, y)| !(x == a && Some(y.as_str()) == old_b))
            .cloned()
            .collect();
        if let Some(b) = new_b {
            if !pairs.iter().any(|(x, y)| x == a && y == b) {
                pairs.push((a.to_string(), b.to_string()));
            }
        }
        let view: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(x, y)| (x.as_str(), y.as_str()))
            .collect();
        self.ed
            .set_pin_map(id, &view)
            .map_err(|e| format!("Change Pin Map refused: {e}"))
    }

    /// Remove Board from the tab (Delete, the menu): a board entry without connectors is removed at once (`true`);
    /// one with connectors asks first (`false` – the prompt of [`ui`] removes it or leaves it).
    pub fn request_remove_board(&mut self, id: OurId) -> Result<bool, String> {
        if self.connectors_of(id).is_empty() {
            self.remove_board(id)?;
            return Ok(true);
        }
        self.confirm_remove = Some(id);
        Ok(false)
    }

    /// The question of the Remove Board prompt for board entry `id`.
    pub fn remove_question(&self, id: OurId) -> String {
        let asm = self.ed.assembly();
        let name = asm
            .board(id)
            .map(|b| b.designator.clone())
            .unwrap_or_default();
        let refs = self.connectors_of(id);
        let connections = asm
            .connections()
            .filter(|n| {
                refs.iter()
                    .any(|c| n.a() == c.id() || n.b() == Some(c.id()))
            })
            .count();
        let count = |n: usize, one: &str, many: &str| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {many}")
            }
        };
        format!(
            "{name} has {} and {}. They are removed with it (Undo brings them back).",
            count(refs.len(), "connector", "connectors"),
            count(connections, "connection", "connections")
        ) + &self.unplugged_question(id)
    }

    /// Add Board Project…: references `board` of the board project `project_file` (`None` = its only board
    /// document) as a new entry `MB<n>` – one transaction "Add Board MB<n>". The same project may be added twice.
    pub fn add_board_project(
        &mut self,
        project_file: &Path,
        board: Option<&str>,
    ) -> Result<OurId, String> {
        let boards = boards_of_project(project_file)?;
        let name = project_file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let board = match board {
            Some(b) => {
                let b = b.replace('\\', "/");
                boards
                    .iter()
                    .find(|d| d.eq_ignore_ascii_case(&b))
                    .cloned()
                    .ok_or_else(|| format!("{name} does not list the board document {b}"))?
            }
            None if boards.len() == 1 => boards[0].clone(),
            None => {
                return Err(format!(
                    "{name} lists several board documents – pick one: {}",
                    boards.join(", ")
                ))
            }
        };
        let rel = relative_path(&self.dir(), project_file).ok_or_else(|| {
            format!(
                "{} cannot be referenced from {}: no relative path leads there (another drive?)",
                project_file.display(),
                self.dir().display()
            )
        })?;
        let id = self
            .ed
            .add_board(&rel, &board)
            .map_err(|e| format!("Add Board refused: {e}"))?;
        self.select_board(id);
        self.refresh(false);
        Ok(id)
    }

    /// Remove Board (Delete on the selected row): one transaction "Remove Board <designator>".
    pub fn remove_board(&mut self, id: OurId) -> Result<(), String> {
        self.ed
            .remove_board(id)
            .map_err(|e| format!("Remove Board refused: {e}"))?;
        if self.selected == Some(id) {
            self.selected = None;
        }
        self.refresh(false);
        Ok(())
    }

    /// Renames board entry `id` – one transaction "Rename <old> to <new>"; empty / used names are refused.
    pub fn rename_board(&mut self, id: OurId, new: &str) -> Result<(), String> {
        let new = new.trim();
        if new.is_empty() {
            return Err("Type a designator.".into());
        }
        if self
            .assembly()
            .boards()
            .any(|b| b.id() != id && b.designator == new)
        {
            return Err(format!("{new} is the designator of another board."));
        }
        self.ed.rename_board(id, new).map_err(|e| e.message.clone())
    }

    /// Opens the designator editor of `id`.
    pub fn begin_rename(&mut self, id: OurId) {
        if let Some(text) = self.assembly().board(id).map(|b| b.designator.clone()) {
            self.select_board(id);
            self.rename = Some(NameEdit {
                board: id,
                text,
                error: None,
                focus: true,
            });
        }
    }

    /// Enter in the designator editor: renames, closes the editor; a refused name keeps it open with the reason.
    pub fn commit_rename(&mut self) -> Result<(), String> {
        let Some(e) = self.rename.clone() else {
            return Ok(());
        };
        match self.rename_board(e.board, &e.text) {
            Ok(()) => {
                self.rename = None;
                Ok(())
            }
            Err(err) => {
                if let Some(r) = self.rename.as_mut() {
                    r.error = Some(err.clone());
                }
                Err(err)
            }
        }
    }

    pub fn cancel_rename(&mut self) {
        self.rename = None;
    }

    pub fn undo(&mut self) {
        self.rename = None;
        if self.ed.undo() {
            self.after_history();
        }
    }

    pub fn redo(&mut self) {
        self.rename = None;
        if self.ed.redo() {
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        if self
            .selected
            .is_some_and(|id| self.assembly().placed(id).is_none())
        {
            self.selected = None;
        }
        self.confirm_remove = None;
        self.refresh(false);
    }

    /// Writes the file (canonical text). A designator being edited is committed first; a refused name stops the save.
    pub fn save(&mut self) -> Result<(), String> {
        if self.rename.is_some() {
            self.commit_rename()?;
        }
        self.take_typed_cell()?;
        let text = self
            .assembly()
            .to_text()
            .map_err(|e| format!("{} not saved: {e}", self.path.display()))?;
        self.save_harness_files()?;
        std::fs::write(&self.path, text)
            .map_err(|e| crate::open_input::readable_io_error(&e, &self.path))?;
        self.ed.mark_saved();
        Ok(())
    }
}

/// What a frame of the document asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocReply {
    /// A message for the Messages panel.
    Message(String),
    /// The Check Assembly button of the tab (the app runs the check and writes Messages).
    Check,
    /// A command of the block view that the app carries out (its windows, its Messages lines).
    Menu(MenuCmd),
}

/// The commands of the block view's right-click menus and empty state that need the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCmd {
    /// Assembly › Add Board Project…
    AddBoard,
    /// Assembly › Import Connectors…
    ImportConnectors,
    /// Assembly › Reload Boards
    ReloadBoards,
    /// Assembly › Export STEP
    ExportStep,
    /// Assembly › Assembly BOM
    ExportBom,
    /// The box beside it: the file is written again after a save ([`crate::step_live`]).
    StepLive(bool),
    /// Assembly › Board Placement… / right-click a block › Placement…: the Properties panel comes to the front
    /// with the Placement section of the selected board entry (Q-215 ph5 b).
    Placement,
    /// Assembly › Put on Connected Board ([`crate::assembly_mate`]).
    PutOn,
    /// A click on a check mark: finding number n of the last check is shown in Messages (its row selected) and
    /// its row of the assembly is selected, as a double-click on that Messages row does.
    ShowFinding(usize),
    /// Open Board Project on a board entry: its project becomes the open one, with that board in front.
    OpenBoard(OurId),
    /// Add Mechanical Part › Browse… ([`crate::assembly_parts`]).
    BrowsePart,
}

/// Draws the document. `keys` = this document has the keyboard (its tab is the focused one).
pub fn ui(ui: &mut egui::Ui, doc: &mut AssemblyDoc, keys: bool) -> Vec<DocReply> {
    let mut out = Vec::new();
    // the designator editor's keys come first (Enter commits, Esc cancels – a refused name keeps the editor)
    if keys && doc.rename.is_some() {
        let (enter, esc) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if esc {
            doc.cancel_rename();
        } else if enter {
            let _ = doc.commit_rename();
        }
    }
    // keys 2 / 3 as on a board tab: block view / 3D view (never while the designator is typed)
    if keys && doc.rename.is_none() {
        if let Some(m) = crate::assembly_cmds::view_from_keys(ui) {
            doc.set_view_mode(m);
        }
    }
    ui.horizontal(|ui| {
        ui.strong(doc.assembly().name.clone());
        ui.label(format!("– multi-board assembly · {}", doc.path.display()));
    });
    // Q-215 ph4 (b): the check and the system nets are one click away in the tab (also Assembly › Check Assembly,
    // View › System Nets); the last result stays readable here
    ui.horizontal(|ui| {
        let boards = doc.assembly().boards().next().is_some();
        if ui
            .add_enabled(boards, egui::Button::new("Check Assembly"))
            .on_hover_text(
                "Check connectors, pin maps and joined nets against the boards as read last; findings go to Messages",
            )
            .on_disabled_hover_text("Add a board first")
            .clicked()
        {
            out.push(DocReply::Check);
        }
        for (export, menu) in [
            (AsmCmd::ExportStep, MenuCmd::ExportStep),
            (AsmCmd::ExportBom, MenuCmd::ExportBom),
        ] {
            if ui
                .add_enabled(export.enabled(doc), egui::Button::new(export.label()))
                .on_hover_text(export.hover())
                .on_disabled_hover_text(export.needs())
                .clicked()
            {
                out.push(DocReply::Menu(menu));
            }
            // beside the STEP export it belongs to
            let live = export == AsmCmd::ExportStep && doc.export_job.is_none();
            if live
                && ui
                    .add_enabled(export.enabled(doc), egui::Checkbox::new(&mut doc.step_live, "Update on Save"))
                    .on_hover_text(crate::step_live::HINT)
                    .on_disabled_hover_text(export.needs())
                    .changed()
            {
                out.push(DocReply::Menu(MenuCmd::StepLive(doc.step_live)));
            }
        }
        if let Some(job) = &doc.export_job {
            ui.spinner();
            ui.label(job.progress());
            if ui
                .button("Cancel Export")
                .on_hover_text("Stop the export; no file is written")
                .clicked()
            {
                job.cancel();
            }
        }
        if ui
            .checkbox(&mut doc.show_system_nets, "System Nets")
            .on_hover_text(
                "List the board nets that the connections and harnesses join into one system net; a selected system net is highlighted in the block view",
            )
            .changed()
            && doc.show_system_nets
            && matches!(doc.view_mode, ViewMode::BlockView | ViewMode::View3d)
        {
            // the list lives with the tables: they are shown when they were hidden
            doc.set_view_mode(ViewMode::Both);
        }
        ui.separator();
        ui.label("Show:");
        for m in ViewMode::ALL {
            if ui
                .selectable_label(doc.view_mode == m, m.label())
                .on_hover_text(m.hint())
                .clicked()
            {
                doc.set_view_mode(m);
            }
        }
        ui.separator();
        match &doc.last_check {
            None => {
                ui.weak("Not checked yet");
            }
            Some(c) => {
                let text = format!("Last check: {}", c.text());
                if c.errors > 0 {
                    ui.colored_label(ui.visuals().error_fg_color, text);
                } else if c.warnings > 0 {
                    ui.colored_label(ui.visuals().warn_fg_color, text);
                } else {
                    ui.label(text);
                }
                if !doc.check_is_current() {
                    ui.weak("– the assembly or its boards changed since; check again");
                }
            }
        }
    });
    ui.separator();
    let nets: Option<Vec<check::SystemNet>> =
        doc.show_system_nets.then(|| doc.system_nets().to_vec());
    let rows = doc.rows();
    let mut start_rename: Option<OurId> = None;
    let mut select: Option<OurId> = None;
    let mut commit = false;
    let mut acts: Vec<Act> = Vec::new();
    // Q-215 ph4b: tables, block view, or the tables left and the block view right
    let full = ui.available_rect_before_wrap();
    // the wires of a selected harness are wider than the pane of the tables: they take the whole width below
    let mut panes = full;
    let below = (doc.view_mode == ViewMode::Both && doc.sel_harness.is_some()).then(|| {
        let mut s = full;
        s.min.y = s.max.y - (full.height() * 0.4).clamp(120.0, 320.0);
        panes.max.y = s.top() - 6.0;
        s
    });
    let (left, right) = match doc.view_mode {
        ViewMode::Tables => (Some(panes), None),
        ViewMode::BlockView | ViewMode::View3d => (None, Some(panes)),
        ViewMode::Both => {
            let x = panes.left()
                + (panes.width() * 0.45)
                    .clamp(300.0, 640.0)
                    .min(panes.width() * 0.6);
            ui.painter().vline(
                x + 4.0,
                panes.y_range(),
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
            (
                Some(egui::Rect::from_min_max(
                    panes.min,
                    egui::pos2(x, panes.bottom()),
                )),
                Some(egui::Rect::from_min_max(
                    egui::pos2(x + 8.0, panes.top()),
                    panes.max,
                )),
            )
        }
    };
    let mut tables = |ui: &mut egui::Ui, doc: &mut AssemblyDoc| {
        ui.strong(format!("Boards ({})", rows.len()));
        if rows.is_empty() {
            ui.label("No boards yet – a board project is added with Add Board Project….");
        }
        // wide tables scroll sideways in the narrow pane; sentences and their buttons wrap at the pane's width
        let pane = ui.available_width();
        egui::ScrollArea::both()
            .id_salt("assembly_boards_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(pane);
                egui::Grid::new("assembly_boards")
                    .striped(true)
                    .num_columns(4)
                    .show(ui, |ui| {
                        for h in ["Designator", "Project", "Board", "Status"] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for id in &rows {
                            let Some(b) = doc.assembly().board(*id).cloned() else {
                                continue;
                            };
                            let editing = doc.rename.as_ref().is_some_and(|r| r.board == *id);
                            if editing {
                                let r = doc.rename.as_mut().expect("editing");
                                ui.vertical(|ui| {
                                    let te = egui::TextEdit::singleline(&mut r.text)
                                        .id_salt(("assembly_designator", *id))
                                        .desired_width(90.0);
                                    let resp = ui.add(te);
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::TextEdit,
                                            true,
                                            "Designator field",
                                        )
                                    });
                                    if r.focus {
                                        resp.request_focus();
                                        r.focus = false;
                                    }
                                    // the pointer elsewhere took the keyboard: the typed name is taken (as on Enter)
                                    if resp.lost_focus() && !keys {
                                        commit = true;
                                    }
                                    if let Some(e) = &r.error {
                                        ui.colored_label(ui.visuals().error_fg_color, e);
                                    }
                                });
                            } else {
                                let sel = doc.selected == Some(*id);
                                let resp = ui.selectable_label(sel, &b.designator);
                                if sel && doc.reveal {
                                    resp.scroll_to_me(Some(egui::Align::Center));
                                }
                                if resp.double_clicked() {
                                    start_rename = Some(*id);
                                } else if resp.clicked() || resp.secondary_clicked() {
                                    select = Some(*id);
                                }
                                // Q-215 ph5 (b): the row's own way to its placement in space
                                resp.context_menu(|ui| {
                                    if ui
                                        .button("Placement…")
                                        .on_hover_text(
                                            "Where this board is in the space of the assembly: X / Y / Z and                                              rotation, in Properties",
                                        )
                                        .clicked()
                                    {
                                        select = Some(*id);
                                        out.push(DocReply::Menu(MenuCmd::Placement));
                                        ui.close();
                                    }
                                    let c = crate::assembly_cmds::AsmCmd::OpenBoard;
                                    if ui.button(c.label()).on_hover_text(c.hover()).clicked() {
                                        out.push(DocReply::Menu(MenuCmd::OpenBoard(*id)));
                                        ui.close();
                                    }
                                });
                            }
                            // the project file name; the full path and the stored text in the hover (Q-298)
                            let st = doc.status(*id);
                            let name = project_file(&b.project);
                            let hover = doc.project_hover(*id);
                            if st.is_ok() {
                                let hover = format!("{hover}\nClick to open this project");
                                if ui.link(name).on_hover_text(hover).clicked() {
                                    out.push(DocReply::Menu(MenuCmd::OpenBoard(*id)));
                                }
                            } else {
                                ui.colored_label(ui.visuals().error_fg_color, name)
                                    .on_hover_text(hover);
                            }
                            ui.label(&b.board);
                            if st.is_ok() {
                                ui.label(st.text());
                            } else {
                                ui.colored_label(ui.visuals().error_fg_color, st.text());
                            }
                            ui.end_row();
                        }
                    });
                connector_tables(ui, doc, &mut acts);
                out.extend(crate::assembly_harness::tables(ui, doc));
                out.extend(crate::assembly_parts::table(ui, doc));
                if let Some(nets) = &nets {
                    system_nets_table(ui, doc, nets, &mut acts);
                }
            });
    };
    if let Some(r) = left {
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| tables(ui, doc));
    }
    if let Some(mut r) = right {
        // without the tables the pin map or the wires of the selected connection are shown under the view
        // in the 3D view a click on a cable must not change the size of the view under the pointer
        let detail = doc.sel_connection.is_some()
            || (doc.sel_harness.is_some() && doc.view_mode != ViewMode::View3d);
        let strip = (left.is_none() && detail).then(|| {
            let h = (r.height() * 0.35).clamp(90.0, 220.0);
            let s = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - h), r.max);
            r.max.y = s.top() - 6.0;
            s
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            if doc.shows_block_view() {
                out.extend(crate::assembly_canvas::show(ui, doc, keys));
            } else {
                out.extend(crate::assembly_3d::show(ui, doc));
            }
        });
        if let Some(s) = strip {
            ui.scope_builder(egui::UiBuilder::new().max_rect(s), |ui| {
                egui::ScrollArea::both()
                    .id_salt("assembly_pin_map_scroll")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        pin_map_table(ui, doc, &mut acts);
                        out.extend(crate::assembly_harness_edit::detail(ui, doc));
                    });
            });
        }
    }
    if let Some(s) = below {
        let line = ui.visuals().widgets.noninteractive.bg_stroke;
        ui.painter().hline(s.x_range(), s.top() - 3.0, line);
        ui.scope_builder(egui::UiBuilder::new().max_rect(s), |ui| {
            egui::ScrollArea::both()
                .id_salt("assembly_harness_scroll")
                .auto_shrink(false)
                .show(ui, |ui| {
                    out.extend(crate::assembly_harness_edit::detail(ui, doc));
                });
        });
    }
    ui.advance_cursor_after_rect(full);
    doc.reveal = false;
    if let Some(id) = select {
        doc.select_board(id);
    }
    if let Some(id) = start_rename {
        doc.begin_rename(id);
    }
    if commit {
        // a refused name stays in the editor with its reason
        let _ = doc.commit_rename();
    }
    for act in acts {
        match act {
            Act::Import => out.push(DocReply::Menu(MenuCmd::ImportConnectors)),
            Act::Connector(id, add) => doc.select_connector(id, add),
            Act::Connection(id) => doc.select_connection(id),
            Act::SystemNet(name) => {
                doc.select_system_net(&name);
            }
            Act::ConnectDirect => {
                if let Err(e) = doc.connect_selected() {
                    out.push(DocReply::Message(e));
                }
            }
            Act::Pair {
                connection,
                a,
                old,
                new,
            } => {
                if let Err(e) = doc.set_pair(connection, &a, old.as_deref(), new.as_deref()) {
                    out.push(DocReply::Message(e));
                }
            }
        }
    }
    doc.take_hidden_cell();
    out.extend(crate::assembly_harness::add_dialog(ui.ctx(), doc));
    out.extend(crate::assembly_parts::add_dialog(ui.ctx(), doc));
    out.extend(doc.said.drain(..).map(DocReply::Message));
    // Remove Board of a board entry with connectors asks once (spec §7b.7)
    if let Some(id) = doc.confirm_remove {
        let ctx = ui.ctx().clone();
        let question = doc.remove_question(id);
        let mut open = true;
        let (mut go, mut cancel) = (false, false);
        let dlg = crate::prompt_window(&ctx, "Remove Board")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(&ctx, |ui| {
                ui.label(question);
                ui.horizontal(|ui| {
                    go = ui.button("Remove").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(&ctx, &dlg, &mut open);
        if go {
            if let Err(e) = doc.remove_board(id) {
                out.push(DocReply::Message(e));
            }
            doc.confirm_remove = None;
        } else if cancel || !open {
            doc.confirm_remove = None;
        }
    }
    // not while a text field has the keyboard (Q-215 ph5 b: Enter / Delete typed into Properties › Placement
    // belong to that field, never to the selected row)
    if keys && doc.rename.is_none() && doc.confirm_remove.is_none() && !ui.ctx().text_edit_focused()
    {
        let (enter, del) = ui.input_mut(|i| {
            let e = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                | i.consume_key(egui::Modifiers::NONE, egui::Key::F2);
            let d = i.consume_key(egui::Modifiers::NONE, egui::Key::Delete);
            (e, d)
        });
        if doc.selected_part().is_some() {
            if enter {
                out.push(DocReply::Menu(MenuCmd::Placement));
            } else if del {
                out.extend(doc.remove_selected_part().err().map(DocReply::Message));
            }
        } else if let Some(id) = doc.selected {
            if enter {
                doc.begin_rename(id);
            } else if del {
                if let Err(e) = doc.request_remove_board(id) {
                    out.push(DocReply::Message(e));
                }
            }
        } else if del {
            // Delete on the selected harness, connection or connectors
            let r = if doc.sel_harness.is_some() {
                doc.delete_in_harness()
            } else if doc.sel_connection.is_some() {
                doc.disconnect_selected()
            } else if !doc.sel_connectors.is_empty() {
                doc.remove_selected_connectors().map(|_| ())
            } else {
                Ok(())
            };
            if let Err(e) = r {
                out.push(DocReply::Message(e));
            }
        }
    }
    out
}

/// What a click in the Connectors / Connections / pin map tables asks for.
enum Act {
    /// The + Import Connectors… button of the empty Connectors table.
    Import,
    /// A connector row (`true` = Ctrl / Shift held: add to / take out of the selection).
    Connector(OurId, bool),
    Connection(OurId),
    /// A row of the System Nets list.
    SystemNet(String),
    /// The Connect Direct button of the empty System Nets list.
    ConnectDirect,
    /// A Pin B cell: the pair (`a`, `old`) becomes (`a`, `new`).
    Pair {
        connection: OurId,
        a: String,
        old: Option<String>,
        new: Option<String>,
    },
}

/// The tables under Boards (spec §7c.5): Connectors, Connections and the pin map of the selected Direct connection.
fn connector_tables(ui: &mut egui::Ui, doc: &AssemblyDoc, acts: &mut Vec<Act>) {
    let asm = doc.assembly();
    ui.add_space(10.0);
    let rows = doc.plug_rows();
    ui.strong(format!("Connectors ({})", rows.len()));
    if rows.is_empty() {
        ui.label("No connectors yet – Assembly › Import Connectors… reads them from the boards.");
        let import = ui
            .add_enabled(
                asm.boards().next().is_some(),
                egui::Button::new("+ Import Connectors…"),
            )
            .on_hover_text("Choose the connectors of the boards; the likely ones are ticked")
            .on_disabled_hover_text("Add a board first");
        if import.clicked() {
            acts.push(Act::Import);
        }
    } else {
        egui::Grid::new("assembly_connectors")
            .striped(true)
            .num_columns(3)
            .show(ui, |ui| {
                for h in ["Connector", "Pins", "Status"] {
                    ui.strong(h);
                }
                ui.end_row();
                for id in &rows {
                    let sel = doc.sel_connectors.contains(id);
                    let r = ui.selectable_label(sel, doc.ed.end_name(*id));
                    if sel && doc.reveal {
                        r.scroll_to_me(Some(egui::Align::Center));
                    }
                    if r.clicked() {
                        let add = ui.input(|i| {
                            i.modifiers.command || i.modifiers.ctrl || i.modifiers.shift
                        });
                        acts.push(Act::Connector(*id, add));
                    }
                    ui.label(asm.plug_pins(*id).len().to_string());
                    if asm.part_connector(*id).is_some() {
                        ui.label("on a mechanical part");
                        ui.end_row();
                        continue;
                    }
                    let st = doc.connector_status(*id);
                    match st {
                        ConnectorStatus::Ok => ui.label(st.text()),
                        ConnectorStatus::BoardNotRead => ui.weak(st.text()),
                        ConnectorStatus::Changed(_) => {
                            ui.colored_label(ui.visuals().warn_fg_color, st.text())
                        }
                        ConnectorStatus::Unresolved => {
                            ui.colored_label(ui.visuals().error_fg_color, st.text())
                        }
                    };
                    ui.end_row();
                }
            });
    }
    ui.add_space(10.0);
    let rows = doc.connection_rows();
    ui.strong(format!("Connections ({})", rows.len()));
    if rows.is_empty() {
        ui.label(
            "No connections yet – drag one connector onto another in the block view, or select two connectors here (Ctrl+click \
             adds the second), then Assembly › Connect Direct.",
        );
        return;
    }
    egui::Grid::new("assembly_connections")
        .striped(true)
        .num_columns(3)
        .show(ui, |ui| {
            for h in ["Connection", "Kind", "Pairs"] {
                ui.strong(h);
            }
            ui.end_row();
            for id in &rows {
                let Some(n) = asm.connection(*id) else {
                    continue;
                };
                let sel = doc.sel_connection == Some(*id);
                let r = ui.selectable_label(sel, doc.ed.connection_name(n));
                if sel && doc.reveal && doc.sel_pair.is_none() {
                    r.scroll_to_me(Some(egui::Align::Center));
                }
                if r.clicked() {
                    acts.push(Act::Connection(*id));
                }
                ui.label(n.kind().as_str());
                ui.label(n.pin_map().len().to_string());
                ui.end_row();
            }
        });
    pin_map_table(ui, doc, acts);
}

/// The pin map of the selected connection (nothing when no connection is selected).
fn pin_map_table(ui: &mut egui::Ui, doc: &AssemblyDoc, acts: &mut Vec<Act>) {
    let asm = doc.assembly();
    let Some(n) = doc.sel_connection.and_then(|id| asm.connection(id)) else {
        return;
    };
    ui.add_space(10.0);
    let name = doc.ed.connection_name(n);
    ui.strong(format!("Pin map of {name}"));
    let Some(cb) = n
        .b()
        .filter(|_| n.kind() == ConnectionKind::Direct)
        .and_then(|b| asm.connector(b))
    else {
        ui.weak("A harness connection – its pins are mapped in the harness document.");
        return;
    };
    let a_name = doc.ed.end_name(n.a());
    egui::Grid::new("assembly_pin_map")
        .striped(true)
        .num_columns(4)
        .show(ui, |ui| {
            for h in ["Pin A", "Net A", "Pin B", "Net B"] {
                ui.strong(h);
            }
            ui.end_row();
            for (i, row) in doc.pin_rows(n.id()).into_iter().enumerate() {
                // the pair a check finding points at is marked (Messages row → this row)
                let found = doc.sel_pair.as_ref().is_some_and(|(id, a, b)| {
                    *id == n.id() && *a == row.a && row.b.as_ref() == Some(b)
                });
                if found {
                    let r = ui
                        .selectable_label(true, &row.a)
                        .on_hover_text("The pair the selected check finding is about");
                    if doc.reveal {
                        r.scroll_to_me(Some(egui::Align::Center));
                    }
                } else if row.a_known {
                    ui.label(&row.a);
                } else {
                    ui.colored_label(ui.visuals().error_fg_color, &row.a)
                        .on_hover_text(format!("{a_name} has no pin {}", row.a));
                }
                ui.label(&row.net_a);
                let shown = row.b.clone().unwrap_or_else(|| "–".into());
                // B's pins, and the stored pin when B does not have it (it stays visible)
                let mut choices: Vec<String> = cb.pins().to_vec();
                if let Some(b) = row.b.as_ref().filter(|b| !choices.contains(b)) {
                    choices.push(b.clone());
                }
                let combo = egui::ComboBox::from_id_salt(("assembly_pin_b", n.id(), i))
                    .selected_text(shown.as_str())
                    .width(72.0)
                    .show_ui(ui, |ui| {
                        let mut pick = |ui: &mut egui::Ui, b: Option<&String>, text: &str| {
                            let r = ui.selectable_label(row.b.as_ref() == b, text);
                            let acc = match b {
                                Some(b) => format!("pin {b} for {}", row.a),
                                None => format!("no pin for {}", row.a),
                            };
                            r.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &acc)
                            });
                            if r.clicked() && row.b.as_ref() != b {
                                acts.push(Act::Pair {
                                    connection: n.id(),
                                    a: row.a.clone(),
                                    old: row.b.clone(),
                                    new: b.cloned(),
                                });
                            }
                        };
                        pick(ui, None, "–");
                        for b in &choices {
                            pick(ui, Some(b), b);
                        }
                    });
                let acc = format!("Pin B of {}", row.a);
                // name = which pin the cell belongs to, value = the pin it is joined to (read by screen readers
                // and by the installed test `mbconnect`)
                combo.response.widget_info(|| {
                    let mut info =
                        egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, &acc);
                    info.current_text_value = Some(shown.clone());
                    info
                });
                ui.label(&row.net_b);
                ui.end_row();
            }
        });
}

/// The System Nets list (spec §5.7): one row per system net – its name (the alphabetically first member) and its
/// members `MB1:GND, MB2:0V`. A click selects the row.
fn system_nets_table(
    ui: &mut egui::Ui,
    doc: &AssemblyDoc,
    nets: &[check::SystemNet],
    acts: &mut Vec<Act>,
) {
    ui.add_space(10.0);
    ui.strong(format!("System Nets ({})", nets.len()));
    if nets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("No system nets yet – a connection or a harness between pins that have nets makes one.");
            if ui
                .add_enabled(
                    doc.connect_pair().is_ok(),
                    egui::Button::new("Connect Selected Connectors"),
                )
                .on_hover_text("Join the two selected connectors pin to pin (Assembly › Connect Direct)")
                .on_disabled_hover_text(
                    "Select two connectors in the Connectors table first (Ctrl+click adds the second)",
                )
                .clicked()
            {
                acts.push(Act::ConnectDirect);
            }
        });
        return;
    }
    egui::Grid::new("assembly_system_nets")
        .striped(true)
        .num_columns(3)
        .show(ui, |ui| {
            for h in ["System net", "Nets", "Members"] {
                ui.strong(h);
            }
            ui.end_row();
            for n in nets {
                let sel = doc.sel_system_net.as_deref() == Some(n.name.as_str());
                let r = ui.selectable_label(sel, &n.name);
                let acc = format!("System net {}", n.name);
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, &acc)
                });
                if sel && doc.reveal {
                    r.scroll_to_me(Some(egui::Align::Center));
                }
                if r.clicked() {
                    acts.push(Act::SystemNet(n.name.clone()));
                }
                ui.label(n.members.len().to_string());
                ui.label(n.members.join(", "));
                ui.end_row();
            }
        });
}

/// Whether the file name ends like a board project we read (`.PrjPcb` / `.kicad_pro`, any case).
pub fn is_board_project_path(p: &Path) -> bool {
    p.extension().is_some_and(|e| {
        let e = e.to_string_lossy().to_ascii_lowercase();
        e == "prjpcb" || e == "kicad_pro"
    })
}

/// Assembly › Add Board Project… (spec §7b.6, Q-297): a path field with Browse… (the system open dialog filtered to
/// board projects), the open and recent board projects (one click adds the row) and, as the fallback, the app's own
/// list of the folder the path points into (sub-folders and board project files; a click takes the row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddBoardDialog {
    /// The assembly the board is added to (key of its tab).
    pub key: String,
    pub path: String,
    /// Q-297: the open board project (`true`) and the recent ones that still exist, offered for one click.
    pub candidates: Vec<(PathBuf, bool)>,
    /// Q-297: Browse… was clicked – the app runs the system dialog after the window was drawn.
    pub browse: bool,
    /// Q-297: why Browse… is off (no system dialog here); `None` = it opens the system dialog.
    pub browse_off: Option<String>,
    /// The board documents of the project in `boards_of`, shown to pick from when it lists several.
    pub boards: Vec<String>,
    /// The typed path `boards` was read for (another path drops the list).
    boards_of: String,
    pub pick: Option<String>,
    pub error: Option<String>,
    focus: bool,
}

/// What Add Board asked for: the board project file and the board document picked (`None` = its only one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddChoice {
    pub project: PathBuf,
    pub board: Option<String>,
}

impl AddBoardDialog {
    /// The window for the assembly `key`, its list starting in `folder`.
    pub fn new(key: &str, folder: &Path) -> AddBoardDialog {
        let mut path = folder.to_string_lossy().to_string();
        if !path.is_empty() && !path.ends_with(['/', '\\']) {
            path.push(std::path::MAIN_SEPARATOR);
        }
        AddBoardDialog {
            key: key.to_string(),
            path,
            candidates: Vec::new(),
            browse: false,
            browse_off: None,
            boards: Vec::new(),
            boards_of: String::new(),
            pick: None,
            error: None,
            focus: true,
        }
    }

    /// Q-297: the board projects offered for one click – `open` first (marked open), then `recent` in its order;
    /// only board project files (.PrjPcb / .kicad_pro) that exist, each once.
    pub fn with_candidates(mut self, open: Option<&Path>, recent: &[PathBuf]) -> AddBoardDialog {
        let mut v: Vec<(PathBuf, bool)> = Vec::new();
        // the same file under another spelling (Recent Projects stores the canonical path) is listed once
        let mut seen: Vec<PathBuf> = Vec::new();
        let first = open.map(|p| (p, true));
        for (p, is_open) in first
            .into_iter()
            .chain(recent.iter().map(|p| (p.as_path(), false)))
        {
            if !is_board_project_path(p) || !p.is_file() {
                continue;
            }
            let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            if !seen.contains(&canon) {
                seen.push(canon);
                v.push((p.to_path_buf(), is_open));
            }
        }
        self.candidates = v;
        self
    }

    /// Q-297: a file chosen outside the path field (Browse…, a row of the open and recent projects) becomes the path.
    pub fn take_file(&mut self, file: &Path) {
        self.path = file.to_string_lossy().to_string();
        self.error = None;
    }

    /// The typed path (quotes and spaces around it ignored).
    pub fn typed(&self) -> Option<PathBuf> {
        crate::open_input::clean_input(&self.path).map(PathBuf::from)
    }

    /// The folder the list shows: the typed path when it is a folder, else the folder of the typed file.
    pub fn folder(&self) -> Option<PathBuf> {
        let p = self.typed()?;
        if p.is_dir() {
            return Some(p);
        }
        p.parent().filter(|d| d.is_dir()).map(Path::to_path_buf)
    }

    /// Sub-folders and board project files of [`Self::folder`], each sorted without regard to case (names with a
    /// leading dot left out).
    pub fn listing(&self) -> (Vec<String>, Vec<String>) {
        let Some(dir) = self.folder() else {
            return (Vec::new(), Vec::new());
        };
        let (mut folders, mut files) = (Vec::new(), Vec::new());
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let p = e.path();
                if p.is_dir() {
                    folders.push(name);
                } else if is_board_project_path(&p) {
                    files.push(name);
                }
            }
        }
        folders.sort_by_key(|n| n.to_lowercase());
        files.sort_by_key(|n| n.to_lowercase());
        (folders, files)
    }

    /// A click on a row of the list: the path becomes that folder (with a trailing separator) or that file.
    pub fn take(&mut self, name: &str, is_folder: bool) {
        if let Some(dir) = self.folder() {
            let mut p = dir.join(name).to_string_lossy().to_string();
            if is_folder {
                p.push(std::path::MAIN_SEPARATOR);
            }
            self.path = p;
            self.error = None;
        }
    }

    /// Up: the folder above the listed one (false at the top).
    pub fn up(&mut self) -> bool {
        let Some(dir) = self.folder() else {
            return false;
        };
        match dir.parent() {
            Some(p) if p != dir && !p.as_os_str().is_empty() => {
                let mut s = p.to_string_lossy().to_string();
                if !s.ends_with(['/', '\\']) {
                    s.push(std::path::MAIN_SEPARATOR);
                }
                self.path = s;
                self.error = None;
                true
            }
            _ => false,
        }
    }

    /// The pick list belongs to the path as typed now – another path drops it.
    fn sync_pick(&mut self) {
        if !self.boards.is_empty() && self.path.trim() != self.boards_of {
            self.boards.clear();
            self.pick = None;
        }
    }

    /// The Add Board button: the choice when the typed file is a readable board project with one board document
    /// (or one picked from several). Otherwise `None` – with the reason in `error`, or with the list of board
    /// documents to pick from. Reads the project file only.
    pub fn choice(&mut self) -> Option<AddChoice> {
        self.sync_pick();
        self.error = None;
        let Some(p) = self.typed() else {
            self.error = Some("Type the path of a .PrjPcb or .kicad_pro file.".into());
            return None;
        };
        if p.is_dir() {
            self.error = Some(format!(
                "{} is a folder – pick a board project in it.",
                p.display()
            ));
            return None;
        }
        if !is_board_project_path(&p) {
            self.error = Some(format!(
                "{} is not a board project (.PrjPcb / .kicad_pro).",
                p.display()
            ));
            return None;
        }
        if !p.is_file() {
            self.error = Some(format!("{} does not exist.", p.display()));
            return None;
        }
        let boards = match boards_of_project(&p) {
            Ok(b) => b,
            Err(e) => {
                self.error = Some(e);
                return None;
            }
        };
        if boards.len() == 1 {
            return Some(AddChoice {
                project: p,
                board: None,
            });
        }
        if let Some(b) = self.pick.clone().filter(|b| boards.contains(b)) {
            return Some(AddChoice {
                project: p,
                board: Some(b),
            });
        }
        let asked = !self.boards.is_empty();
        self.boards = boards;
        self.boards_of = self.path.trim().to_string();
        self.pick = None;
        if asked {
            self.error = Some("Pick the board document first.".into());
        }
        None
    }
}

/// Draws the Add Board Project window; `None` while nothing was chosen. `open` turns false on Cancel / × / Esc.
pub fn add_board_dialog(
    ctx: &egui::Context,
    d: &mut AddBoardDialog,
    open: &mut bool,
) -> Option<AddChoice> {
    let mut go = false;
    let mut cancel = false;
    d.sync_pick();
    let dlg = crate::dialog_window(ctx, "Add Board Project")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label("Board project file (.PrjPcb / .kicad_pro):");
            let r = ui
                .horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut d.path)
                            .id_salt("assembly_add_board_path")
                            .desired_width(380.0)
                            .hint_text("path to the board project file"),
                    );
                    // Q-297: the system open dialog, filtered to board projects (off with the reason when there is none)
                    let b = ui.add_enabled(d.browse_off.is_none(), egui::Button::new("Browse…"));
                    let b = match &d.browse_off {
                        None => {
                            b.on_hover_text("Choose the board project in the system file dialog")
                        }
                        Some(why) => b.on_disabled_hover_text(why.as_str()),
                    };
                    if b.clicked() {
                        d.browse = true;
                    }
                    r
                })
                .inner;
            r.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::TextEdit,
                    true,
                    "Board Project Path field",
                )
            });
            if d.focus {
                r.request_focus();
                d.focus = false;
            }
            go |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(why) = &d.browse_off {
                ui.weak(why.as_str());
            }
            // Q-297: the open and recent board projects – one click adds the row
            ui.add_space(4.0);
            ui.label("Open and recent board projects (a click adds it):");
            if d.candidates.is_empty() {
                ui.weak("(none yet – Browse…, or pick from the folder list below)");
            }
            let mut taken = None;
            for (p, is_open) in &d.candidates {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let shown = if *is_open {
                    format!("{name}  (open)")
                } else {
                    name.clone()
                };
                let r = ui.selectable_label(false, shown);
                let acc = format!("Recent project {name}");
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &acc));
                if r.on_hover_text(p.display().to_string()).clicked() {
                    taken = Some(p.clone());
                }
            }
            if let Some(p) = taken {
                d.take_file(&p);
                go = true;
            }
            ui.add_space(4.0);
            ui.label("Or pick from a folder:");
            let folder = d.folder();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(folder.is_some(), egui::Button::new("Up"))
                    .on_hover_text("The folder above this one")
                    .clicked()
                {
                    d.up();
                }
                match &folder {
                    Some(f) => ui.weak(format!("{} (a click takes the row):", f.display())),
                    None => ui.weak("The folder of the typed path does not exist."),
                };
            });
            let (folders, files) = d.listing();
            let typed = d.typed();
            egui::ScrollArea::vertical()
                .id_salt("assembly_add_board_list")
                .max_height(200.0)
                .show(ui, |ui| {
                    if folder.is_some() && folders.is_empty() && files.is_empty() {
                        ui.weak("(no sub-folders, no board projects)");
                    }
                    for name in folders {
                        if ui.selectable_label(false, format!("📁 {name}")).clicked() {
                            d.take(&name, true);
                        }
                    }
                    for name in files {
                        let sel = typed
                            .as_deref()
                            .and_then(Path::file_name)
                            .is_some_and(|n| n.to_string_lossy() == name.as_str())
                            && typed.as_deref().is_some_and(Path::is_file);
                        if ui.selectable_label(sel, &name).clicked() {
                            d.take(&name, false);
                        }
                    }
                });
            if !d.boards.is_empty() {
                ui.separator();
                ui.label("This project lists several board documents – pick one:");
                for b in d.boards.clone() {
                    let sel = d.pick.as_deref() == Some(b.as_str());
                    if ui.radio(sel, &b).clicked() {
                        d.pick = Some(b);
                        d.error = None;
                    }
                }
            }
            if let Some(e) = &d.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                go |= ui.button("Add Board").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
    crate::esc_closes(ctx, &dlg, open);
    if cancel {
        *open = false;
    }
    if !go || !*open {
        return None;
    }
    d.choice()
}

/// What a click in the Projects panel asks for: the assembly's tab to the front, and the board row to select.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectsClick {
    pub key: String,
    pub board: Option<OurId>,
}

/// The file name of a board project or board document as stored in the assembly (`../boards/Main.PrjPcb` →
/// `Main.PrjPcb`) – the one name form of the Boards table and the Projects panel (QUEUE Q-298).
pub fn project_file(stored: &str) -> &str {
    stored.rsplit('/').next().unwrap_or(stored)
}

/// `path` with `.` parts dropped and every `..` taking back the part before it, without asking the disk (a `..`
/// at the start or right after the root / drive stays as written). Only for showing a path.
pub fn clean_path(path: &Path) -> PathBuf {
    let mut out: Vec<Component> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => out.push(c),
            },
            _ => out.push(c),
        }
    }
    if out.is_empty() {
        return PathBuf::from(".");
    }
    out.iter().map(|c| c.as_os_str()).collect()
}

/// The text of a board row in the Projects panel: `MB1  Main.PrjPcb › Main.PcbDoc` (file names only – the row's
/// hover text has the full path and the status).
pub fn projects_row(designator: &str, project: &str, board: &str) -> String {
    format!(
        "{designator}  {} › {}",
        project_file(project),
        project_file(board)
    )
}

/// Q-294: File › Open Multi-board Assembly… – a path field with Browse… (the system dialog filtered to .TrMbd) for
/// when the system dialog was not used or is not available; Open / Cancel / Esc; errors stay in the window.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OpenDialog {
    pub path: String,
    pub error: Option<String>,
    /// Why Browse… is off (`None` = it opens the system dialog).
    pub browse_off: Option<String>,
    /// Browse… was clicked: the app runs the system dialog after the window is drawn.
    pub browse: bool,
}

impl OpenDialog {
    /// The typed path as an assembly file to open, else why not (shown in the window).
    pub fn file(&self) -> Result<PathBuf, String> {
        let p = crate::open_input::clean_input(&self.path).ok_or_else(|| {
            format!(
                "Type the path of a .{EXT} file.",
                EXT = tr_model::assembly_file::EXTENSION
            )
        })?;
        let p = PathBuf::from(p);
        let ext_ok = p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(tr_model::assembly_file::EXTENSION));
        if !ext_ok {
            return Err(format!(
                "{} is not a multi-board assembly (.{}) – choose a .{} file.",
                p.display(),
                tr_model::assembly_file::EXTENSION,
                tr_model::assembly_file::EXTENSION
            ));
        }
        if !p.is_file() {
            return Err(format!("{} does not exist.", p.display()));
        }
        Ok(p)
    }
}

/// Draws the Open Multi-board Assembly window; `Some(file)` when Open was pressed on a usable path (else the reason
/// goes to `d.error`). `open` turns false on Cancel / × / Esc.
pub fn open_dialog(ctx: &egui::Context, d: &mut OpenDialog, open: &mut bool) -> Option<PathBuf> {
    let mut go = false;
    let mut cancel = false;
    let dlg = crate::dialog_window(ctx, "Open Multi-board Assembly")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(format!(
                "Multi-board assembly file (.{}):",
                tr_model::assembly_file::EXTENSION
            ));
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut d.path)
                        .desired_width(420.0)
                        .hint_text("path to the .TrMbd file"),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::TextEdit,
                        true,
                        "Multi-board Assembly Path field",
                    )
                });
                go |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let b = ui.add_enabled(d.browse_off.is_none(), egui::Button::new("Browse…"));
                let b = match &d.browse_off {
                    Some(why) => b.on_disabled_hover_text(why.as_str()),
                    None => b.on_hover_text("Choose the .TrMbd file in the system file dialog"),
                };
                if b.clicked() {
                    d.browse = true;
                }
            });
            if let Some(why) = &d.browse_off {
                ui.weak(why.as_str());
            }
            if let Some(e) = &d.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                go |= ui
                    .add_enabled(!d.path.trim().is_empty(), egui::Button::new("Open"))
                    .on_disabled_hover_text("Type the path of a .TrMbd file or use Browse…")
                    .clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
    crate::esc_closes(ctx, &dlg, open);
    if cancel {
        *open = false;
    }
    if !go || !*open {
        return None;
    }
    match d.file() {
        Ok(p) => Some(p),
        Err(e) => {
            d.error = Some(e);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tr-asm-dlg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn prjpcb(dir: &Path, name: &str, boards: &[&str]) -> PathBuf {
        let mut t = String::from("[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\n");
        for (i, b) in boards.iter().enumerate() {
            t.push_str(&format!("[Document{}]\r\nDocumentPath={b}\r\n", i + 1));
        }
        let f = dir.join(format!("{name}.PrjPcb"));
        std::fs::write(&f, t).unwrap();
        f
    }

    #[test]
    fn add_board_window_lists_folders_and_board_projects_only() {
        let dir = temp("list");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        prjpcb(&dir, "b", &["b.PcbDoc"]);
        prjpcb(&dir, "A", &["A.PcbDoc"]);
        std::fs::write(dir.join("k.KICAD_PRO"), "{}").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let mut d = AddBoardDialog::new("k", &dir);
        assert!(d.path.ends_with(std::path::MAIN_SEPARATOR));
        assert_eq!(
            d.listing(),
            (
                vec!["sub".to_string()],
                vec![
                    "A.PrjPcb".to_string(),
                    "b.PrjPcb".to_string(),
                    "k.KICAD_PRO".to_string()
                ]
            )
        );
        // a typed file keeps the list of its folder
        d.take("A.PrjPcb", false);
        assert_eq!(d.typed(), Some(dir.join("A.PrjPcb")));
        assert_eq!(d.listing().1.len(), 3);
        d.take("sub", true);
        assert_eq!(d.folder(), Some(dir.join("sub")));
        assert_eq!(d.listing(), (vec![], vec![]));
        assert!(d.up());
        assert_eq!(d.folder().unwrap(), dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_board_window_refuses_with_the_reason_and_asks_which_board() {
        let dir = temp("choice");
        let one = prjpcb(&dir, "One", &["One.PcbDoc"]);
        let two = prjpcb(&dir, "Two", &["A.PcbDoc", "B.PcbDoc"]);
        let none = prjpcb(&dir, "None", &[]);
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let mut d = AddBoardDialog::new("k", &dir);
        assert_eq!(d.choice(), None);
        assert!(d.error.as_deref().unwrap().contains("is a folder"));
        d.path = "  ".into();
        assert_eq!(d.choice(), None);
        assert_eq!(
            d.error.as_deref(),
            Some("Type the path of a .PrjPcb or .kicad_pro file.")
        );
        d.path = dir.join("notes.txt").to_string_lossy().to_string();
        assert_eq!(d.choice(), None);
        assert!(d
            .error
            .as_deref()
            .unwrap()
            .contains("is not a board project"));
        d.path = dir.join("Gone.PrjPcb").to_string_lossy().to_string();
        assert_eq!(d.choice(), None);
        assert!(d.error.as_deref().unwrap().ends_with("does not exist."));
        d.path = none.to_string_lossy().to_string();
        assert_eq!(d.choice(), None);
        assert_eq!(
            d.error.as_deref(),
            Some("None.PrjPcb lists no board document")
        );
        // one board document: taken (quotes around the path are ignored)
        d.path = format!("\"{}\"", one.display());
        assert_eq!(
            d.choice(),
            Some(AddChoice {
                project: one.clone(),
                board: None
            })
        );
        // several: first the list, no error; Add without a pick says so; a pick is taken
        d.path = two.to_string_lossy().to_string();
        assert_eq!(d.choice(), None);
        assert_eq!(d.error, None);
        assert_eq!(
            d.boards,
            vec!["A.PcbDoc".to_string(), "B.PcbDoc".to_string()]
        );
        assert_eq!(d.choice(), None);
        assert_eq!(d.error.as_deref(), Some("Pick the board document first."));
        d.pick = Some("B.PcbDoc".into());
        assert_eq!(
            d.choice(),
            Some(AddChoice {
                project: two.clone(),
                board: Some("B.PcbDoc".into())
            })
        );
        // another path drops the list and the pick
        d.path = one.to_string_lossy().to_string();
        assert_eq!(
            d.choice(),
            Some(AddChoice {
                project: one,
                board: None
            })
        );
        assert!(d.boards.is_empty() && d.pick.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn projects_row_shows_file_names() {
        assert_eq!(
            projects_row("MB1", "../boards/Main.PrjPcb", "Main.PcbDoc"),
            "MB1  Main.PrjPcb › Main.PcbDoc"
        );
        assert_eq!(
            projects_row("PSU", "p.kicad_pro", "sub/p.kicad_pcb"),
            "PSU  p.kicad_pro › p.kicad_pcb"
        );
    }

    #[test]
    fn project_file_is_the_last_part() {
        assert_eq!(project_file("../../../boards/Main.PrjPcb"), "Main.PrjPcb");
        assert_eq!(project_file("Main.PrjPcb"), "Main.PrjPcb");
        assert_eq!(
            project_file("sub/my.board.v2.kicad_pro"),
            "my.board.v2.kicad_pro"
        );
        assert_eq!(project_file(""), "");
    }

    #[test]
    fn clean_path_folds_dot_dot_without_the_disk() {
        let p = |s: &str| PathBuf::from(s);
        // many `..`: each takes back one folder
        assert_eq!(
            clean_path(&p("a/b/c/asm/../../../../boards/Main.PrjPcb")),
            p("boards/Main.PrjPcb")
        );
        // same folder, `.` parts
        assert_eq!(
            clean_path(&p("a/asm/./Main.PrjPcb")),
            p("a/asm/Main.PrjPcb")
        );
        // dotted names are names, not `..`
        assert_eq!(clean_path(&p("a/..b/x.y.PrjPcb")), p("a/..b/x.y.PrjPcb"));
        // a leading `..` of a relative path stays; nothing left = `.`
        assert_eq!(clean_path(&p("../x/../y")), p("../y"));
        assert_eq!(clean_path(&p("")), p("."));
        assert_eq!(clean_path(&p("a/..")), p("."));
    }

    #[cfg(windows)]
    #[test]
    fn clean_path_keeps_the_drive() {
        assert_eq!(
            clean_path(Path::new(r"C:\Public\a\asm\..\..\boards\Main.PrjPcb")),
            PathBuf::from(r"C:\Public\boards\Main.PrjPcb")
        );
        // `..` above the drive root stays at the root
        assert_eq!(
            clean_path(Path::new(r"C:\a\..\..\b")),
            PathBuf::from(r"C:\b")
        );
    }

    #[cfg(unix)]
    #[test]
    fn clean_path_keeps_the_root() {
        assert_eq!(
            clean_path(Path::new("/home/u/asm/../../boards/M.PrjPcb")),
            PathBuf::from("/home/boards/M.PrjPcb")
        );
        assert_eq!(clean_path(Path::new("/../b")), PathBuf::from("/b"));
    }

    #[test]
    fn extension_check_ignores_case() {
        assert!(is_assembly_path("/a/Sys.TrMbd"));
        assert!(is_assembly_path(" /a/sys.trmbd "));
        assert!(!is_assembly_path("/a/Sys.PrjMbd"));
        assert!(!is_assembly_path("/a/Sys.TrHlib"));
    }

    #[test]
    fn relative_paths_use_slashes_and_dots() {
        let root = std::env::temp_dir().join("tr-asm-rel");
        let base = root.join("asm");
        assert_eq!(
            relative_path(&base, &root.join("boards").join("Main.PrjPcb")).as_deref(),
            Some("../boards/Main.PrjPcb")
        );
        assert_eq!(
            relative_path(&base, &base.join("sub").join("P.kicad_pro")).as_deref(),
            Some("sub/P.kicad_pro")
        );
        assert_eq!(relative_path(&base, &base), None, "a folder is no file");
    }

    #[cfg(windows)]
    #[test]
    fn another_drive_has_no_relative_path() {
        assert_eq!(
            relative_path(Path::new(r"C:\a\b"), Path::new(r"D:\x\P.PrjPcb")),
            None
        );
        assert_eq!(
            relative_path(Path::new(r"C:\a\b"), Path::new(r"c:\a\P.PrjPcb")).as_deref(),
            Some("../P.PrjPcb")
        );
    }

    #[test]
    fn status_texts() {
        assert_eq!(BoardStatus::Ok.text(), "ok");
        assert_eq!(
            BoardStatus::ProjectMissing("../b/M.PrjPcb".into()).text(),
            "board project missing: ../b/M.PrjPcb"
        );
        assert_eq!(
            BoardStatus::BoardNotInProject("M.PcbDoc".into()).text(),
            "board document not in the project: M.PcbDoc"
        );
    }
}
