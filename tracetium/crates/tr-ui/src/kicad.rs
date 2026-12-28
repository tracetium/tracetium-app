//! Native KiCad projects in the application window (QUEUE Q-094): the thin entry points between the window and
//! `tr-io-kicad`. Reading, the file format and (later) writing live in that crate; the editors are the same ones
//! every other document uses.
//!
//! State of this build: a KiCad project opens; its schematic sheets show with their netlist and are SAVED by
//! File › Save ([`OpenProject::save_kicad_sheet`]: the file's own text patched, see `tr_io_kicad::sch_write`); its
//! board shows in the board editor and is saved the same way ([`OpenProject::save_kicad_board`]). File › Save Copy
//! As, the auto-save copies and Recover write that same patched text ([`OpenProject::kicad_text`],
//! [`OpenProject::save_kicad_copy`], [`OpenProject::kicad_restore`]). Every other path that writes a document or a
//! project file (Save As, Add New / Existing) asks [`OpenProject::kicad_refusal`] /
//! [`OpenProject::kicad_save_as_refusal`] first – a KiCad file is never overwritten in another format.
use crate::project::OpenProject;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tr_model::sch::{DocKind, Project, ProjectDoc};

mod addnew;

/// What the window keeps of an open KiCad project besides the model sheets.
pub struct KicadProject {
    /// The root sheet file (`None`: a project with a board only).
    pub root: Option<PathBuf>,
    /// Every sheet file of the design with its lossless tree, links and placements.
    pub design: Vec<tr_io_kicad::project::DesignSheet>,
    /// The board files opened so far (document path → lossless tree, links, layer table).
    pub boards: std::collections::HashMap<String, tr_io_kicad::pcb_read::BoardFile>,
    /// The rows of the project's own library tables (`sym-lib-table`, `fp-lib-table` beside the project file):
    /// symbol libraries first. Read only – shown in the Projects panel.
    pub libraries: Vec<tr_io_kicad::libtable::LibRow>,
    /// A library table that is there but could not be read: file name + reason.
    pub table_errors: Vec<(String, String)>,
    /// Files of the project that are no documents here (custom design rules, drawing-sheet files): kept untouched.
    pub others: Vec<String>,
    /// What the project file's net classes and board constraints gave the board that was read last (R-kicad §8):
    /// the count line of [`tr_io_kicad::rules::Applied`], or why the project file could not be used.
    pub rules: Option<Result<tr_io_kicad::rules::Applied, String>>,
    /// The project file's text those rules were made from (`None`: no project file, or it could not be read).
    /// Edited rule values are written back into this very text ([`OpenProject::save_kicad_board`]).
    pub rules_text: Option<String>,
    /// Per document: when its lock file was looked for last, and the notice to show (see [`held_elsewhere`]).
    pub lock_seen: std::collections::HashMap<String, (std::time::Instant, Option<String>)>,
    /// Per sheet file that is placed more than once: the names of its placements (`/Load/`, `/Load2/`), made when
    /// first asked for and forgotten at every save (a sheet symbol may have been renamed).
    pub placement_names: std::collections::HashMap<String, Vec<String>>,
    /// The symbol libraries read so far for Place › Part (a library is read when its row is picked in the window):
    /// File › Save embeds a symbol placed from one of them into the sheet file.
    pub symbol_libs: Vec<tr_io_kicad::sch_place::Library>,
    /// A sheet or board that opened without its project file: the design's sheet paths are not known.
    pub alone: bool,
    /// Q-354 D2: a sheet Add New made and that is not on disk yet → (root sheet doc, uuid of its sheet symbol there).
    pub new_links: std::collections::HashMap<String, (String, String)>,
}

/// The first row of the Library column of Place › Part on a KiCad sheet: the symbols the sheet file embeds.
pub const SHEET_SYMBOLS: &str = "Symbols of this sheet";

/// Place › Part… on a KiCad sheet (R-kicad §7, QUEUE Q-120): two columns – the libraries (the sheet's own symbols
/// first, then every symbol library of the project's `sym-lib-table` that is found and not switched off) and the
/// symbols of the picked library.
pub struct PartPicker {
    pub doc: String,
    pub libs: Vec<String>,
    pub lib: usize,
    pub entries: Vec<tr_io_kicad::sch_place::Entry>,
    pub filter: String,
    pub pick: Option<usize>,
    /// Why the picked library or symbol cannot be used (shown in the window).
    pub note: Option<String>,
}

/// `Some(who)` while the other program has `path` open: its lock file `~<name>.lck` lies beside the file
/// (R-kicad §7.4; observed with release 7.0.11). The lock file is only read here.
pub fn held_elsewhere(path: &Path) -> Option<String> {
    tr_io_kicad::lockfile::holder(path).map(|h| h.who())
}

/// The sentence a save gives while the other program has the file open. Two programs saving one file in turns
/// lose each other's work, so the save waits; a lock file left behind by a program that was ended by force has
/// to be removed by the user – this program never deletes it.
fn held_refusal(doc: &str, path: &Path, who: &str) -> String {
    format!(
        "Not saved – {doc} is open in KiCad ({who}); close it there and save again. If KiCad is not running any more, remove its lock file {} beside the document. The file on disk is unchanged",
        tr_io_kicad::lockfile::lock_name(path)
    )
}

/// The sentence every refused write shows.
pub const NOT_YET: &str =
    "saving KiCad files comes in a later build – the file on disk is unchanged";

/// Read a board file (`doc` = its name in the project).
pub fn read_board(path: &Path, doc: &str) -> Result<tr_io_kicad::pcb_read::BoardFile, String> {
    let bytes = std::fs::read(path).map_err(|e| crate::open_input::readable_io_error(&e, path))?;
    tr_io_kicad::pcb_read::read_pcb_bytes(doc, bytes)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Q-123: switch on Hide Connections of the nets the project's local settings file (`.kicad_prl` beside `project`)
/// lists at `board.hidden_nets`. A missing or unreadable file hides nothing. Returns how many nets were hidden.
pub fn apply_hidden_nets(project: &Path, board: &mut tr_model::Board) -> usize {
    let Some(names) = std::fs::read_to_string(tr_io_kicad::prl::prl_path(project))
        .ok()
        .and_then(|t| tr_io_kicad::prl::hidden_nets(&t).ok())
    else {
        return 0;
    };
    let ids: Vec<tr_model::NetId> = names
        .iter()
        .filter_map(|n| board.net_by_name(n).map(|x| x.id))
        .collect();
    if ids.is_empty() {
        return 0;
    }
    let taken = std::mem::replace(board, tr_model::Board::builder(2, 0).build());
    let mut b = tr_model::BoardBuilder::from_board(taken);
    for id in &ids {
        if let Some(n) = b.net_mut(*id) {
            n.hide_connections = true;
        }
    }
    *board = b.build();
    ids.len()
}

/// R-Q-123 (review S2-1): the session-only switches of the nets of `from` (connection colour, Remove Loops off; also
/// Hide Connections when `hide` – the local settings file could not take it) put onto the nets of the same name of
/// `board` – a KiCad board file carries none of them, so a board read again after a save would lose them.
pub fn carry_session_switches(from: &tr_model::Board, board: &mut tr_model::Board, hide: bool) {
    let same = |a: &tr_model::Net, b: &tr_model::Net| {
        a.color == b.color
            && a.keep_loops == b.keep_loops
            && (!hide || a.hide_connections == b.hide_connections)
    };
    let todo: Vec<(tr_model::NetId, Option<u32>, bool, bool)> = board
        .nets()
        .iter()
        .filter_map(|n| {
            let o = from.net_by_name(&n.name)?;
            (!same(n, o)).then_some((n.id, o.color, o.keep_loops, o.hide_connections))
        })
        .collect();
    if todo.is_empty() {
        return;
    }
    let taken = std::mem::replace(board, tr_model::Board::builder(2, 0).build());
    let mut b = tr_model::BoardBuilder::from_board(taken);
    for (id, color, keep_loops, hidden) in todo {
        if let Some(n) = b.net_mut(id) {
            n.color = color;
            n.keep_loops = keep_loops;
            if hide {
                n.hide_connections = hidden;
            }
        }
    }
    *board = b.build();
}

/// Q-123: bring `board.hidden_nets` of the project's local settings file in line with the nets of `board` whose
/// Hide Connections is on (only when the set differs; no file and nothing hidden = nothing written). Names the file
/// lists that the board has no net for stay. `Ok(Some(n))` = written with n names, `Ok(None)` = nothing to write.
pub fn save_hidden_nets(project: &Path, board: &tr_model::Board) -> Result<Option<usize>, String> {
    let path = tr_io_kicad::prl::prl_path(project);
    let text = std::fs::read_to_string(&path).ok();
    let old = match text.as_deref() {
        Some(t) => {
            tr_io_kicad::prl::hidden_nets(t).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => Vec::new(),
    };
    let hidden: std::collections::BTreeSet<&str> = board
        .nets()
        .iter()
        .filter(|n| n.hide_connections)
        .map(|n| n.name.as_str())
        .collect();
    // names of nets this board does not have are someone else's: kept
    let foreign: Vec<&str> = old
        .iter()
        .map(String::as_str)
        .filter(|n| board.net_by_name(n).is_none())
        .collect();
    let want: std::collections::BTreeSet<&str> = hidden.iter().copied().chain(foreign).collect();
    let was: std::collections::BTreeSet<&str> = old.iter().map(String::as_str).collect();
    if want == was {
        return Ok(None);
    }
    let names: Vec<String> = want.iter().map(|s| s.to_string()).collect();
    let out = tr_io_kicad::prl::patch_hidden_nets(text.as_deref(), &names)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    write_atomic(&path, out.as_bytes())?;
    Ok(Some(names.len()))
}

/// What [`add_project_rules`] read: the project file's text (when it could be read) and what it gave the board.
pub struct RulesRead {
    pub text: Option<String>,
    pub result: Result<tr_io_kicad::rules::Applied, String>,
}

impl KicadProject {
    /// The project's name as the sheet files store it with a symbol's placements: the root sheet's file stem.
    pub fn project_name(&self) -> String {
        self.root
            .as_ref()
            .and_then(|r| r.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The stored sheet path of every placement of the sheet file `index` (`/<root sheet uuid><chain>`): what the
    /// first symbol of a sheet is written with. Empty for a sheet that opened without its project.
    pub fn sheet_paths(&self, index: usize) -> Vec<String> {
        if self.alone {
            return Vec::new();
        }
        let root = tr_io_kicad::project::root_uuid(&self.design);
        self.design
            .get(index)
            .map(|s| s.chains.iter().map(|c| format!("/{root}{c}")).collect())
            .unwrap_or_default()
    }

    /// The symbol libraries Place › Part offers: rows of the project's own table that are found, are files of the
    /// S-expression kind and are not switched off.
    pub fn part_libraries(&self) -> Vec<String> {
        use tr_io_kicad::libtable::{LibKind, Place};
        self.libraries
            .iter()
            .filter(|r| {
                r.kind == LibKind::Symbols
                    && !r.disabled
                    && matches!(&r.place, Place::Path { path, exists: true } if path.is_file())
            })
            .map(|r| r.name.clone())
            .collect()
    }

    /// Read the symbol library `nick` of the project's table (once) and give its place in [`Self::symbol_libs`].
    pub fn symbol_library(&mut self, nick: &str) -> Result<usize, String> {
        use tr_io_kicad::libtable::{LibKind, Place};
        if let Some(k) = self.symbol_libs.iter().position(|l| l.nick == nick) {
            return Ok(k);
        }
        let Some(row) = self
            .libraries
            .iter()
            .find(|r| r.kind == LibKind::Symbols && r.name == nick)
        else {
            return Err(format!(
                "the project's sym-lib-table has no library \"{nick}\""
            ));
        };
        let Place::Path { path, exists: true } = &row.place else {
            return Err(format!("library {nick}: {}", row.place_text()));
        };
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let lib = tr_io_kicad::sch_place::Library::read(nick, bytes)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        self.symbol_libs.push(lib);
        Ok(self.symbol_libs.len() - 1)
    }

    /// Keep what the last reading of the project file's rules gave.
    pub fn keep_rules(&mut self, r: RulesRead) {
        self.rules_text = r.text;
        self.rules = Some(r.result);
    }
}

/// Give a board that was just read the net classes and design rules of its project file (`project`: the open
/// project's file; anything but a `.kicad_pro` – a board that opened alone – has none). The board file itself holds
/// neither, so every reading of the board is followed by this. `None` = no project file.
pub fn add_project_rules(
    project: &Path,
    file: &mut tr_io_kicad::pcb_read::BoardFile,
) -> Option<RulesRead> {
    if kicad_ext(&project.to_string_lossy()) != Some("kicad_pro") {
        return None;
    }
    let none = |e: String| {
        format!(
            "{}: {e} – the board has no design rules here",
            project.display()
        )
    };
    let text = match std::fs::read_to_string(project) {
        Ok(t) => t,
        Err(e) => {
            return Some(RulesRead {
                text: None,
                result: Err(none(crate::open_input::readable_io_error(&e, project))),
            })
        }
    };
    let result = tr_io_kicad::rules::read_project_rules(&text)
        .map(|r| {
            let (board, done) = tr_io_kicad::rules::apply(file.board.clone(), &r);
            file.board = board;
            done
        })
        .map_err(none);
    Some(RulesRead {
        text: result.is_ok().then_some(text),
        result,
    })
}

/// The values of the project file that the rules of `now` change against the board `file` as it was read (or
/// saved) last; `Err` = an edit of the rules the project file has no place for (`tr_io_kicad::rules_write::plan`).
fn rule_changes(
    rules_text: Option<&str>,
    file: &tr_io_kicad::pcb_read::BoardFile,
    now: &tr_model::Board,
) -> Result<Vec<tr_io_kicad::rules_write::KeyChange>, String> {
    let r = match rules_text {
        Some(t) => tr_io_kicad::rules::read_project_rules(t)?,
        None => Default::default(),
    };
    tr_io_kicad::rules_write::plan(&r, &file.board, now).map_err(|why| match rules_text {
        Some(_) => why,
        None => {
            format!("this board has no readable KiCad project file to keep design rules in ({why})")
        }
    })
}

/// The changed values as one text: `net class pwr track_width 0.5 → 0.7 mm; …`.
pub fn rule_change_labels(changes: &[tr_io_kicad::rules_write::KeyChange]) -> String {
    changes
        .iter()
        .map(|c| c.label())
        .collect::<Vec<_>>()
        .join("; ")
}

/// The line the rules window shows for a board whose rule values can be written into the project file.
pub const RULES_WRITABLE: &str =
    "the values can be changed here: File › Save writes them into the project file";

/// The name `path` has until it is complete; another one for every write.
fn unfinished(path: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.{n}.tracetium-tmp", std::process::id()));
    PathBuf::from(tmp)
}

/// Replace a file's content: temporary file in the same folder, then rename over the target. A file that has the
/// temporary name already is not touched.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let (tmp, mut file) = loop {
        let tmp = unfinished(path);
        match std::fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("Not saved – {}: {e}", tmp.display())),
        }
    };
    let written = file.write_all(bytes);
    drop(file);
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Not saved – {}: {e}", tmp.display())
    })?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Not saved – {}: {e}", path.display())
    })
}

/// File extension (lower case, without the dot) when `path` names a KiCad project, sheet or board file.
pub fn kicad_ext(path: &str) -> Option<&'static str> {
    let l = path.to_ascii_lowercase();
    ["kicad_pro", "kicad_sch", "kicad_pcb"]
        .into_iter()
        .find(|e| l.ends_with(&format!(".{e}")))
}

/// Is this a path [`open`] takes?
pub fn is_kicad_file(path: &Path) -> bool {
    kicad_ext(&path.to_string_lossy()).is_some()
}

/// `<stem>.kicad_pro` beside a sheet or board file, when it exists.
pub fn project_beside(file: &Path) -> Option<PathBuf> {
    let p = file.with_extension("kicad_pro");
    p.is_file().then_some(p)
}

/// Read a KiCad project: `file` is a `.kicad_pro`, or a `.kicad_sch` / `.kicad_pcb` that opens alone (no project
/// file beside it).
/// Documents: every sheet file reached from the root sheet (paths relative to the project folder, `/`), then the
/// board `<stem>.kicad_pcb` when it exists.
pub fn open(file: &Path) -> Result<(Project, KicadProject), String> {
    let name = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = kicad_ext(&file.to_string_lossy()).unwrap_or_default();
    if !file.is_file() {
        return Err(format!("Not found: {}", file.display()));
    }
    // a board without a project file opens alone
    let root = if ext == "kicad_pro" {
        file.with_extension("kicad_sch")
    } else {
        file.to_path_buf()
    };
    let board = file.with_extension("kicad_pcb");
    let mut documents = Vec::new();
    let mut design = Vec::new();
    let has_root = root.is_file() && ext != "kicad_pcb";
    if has_root {
        design = tr_io_kicad::project::read_design(&root)?;
        documents.extend(design.iter().map(|s| ProjectDoc {
            path: s.doc.clone(),
            kind: DocKind::Schematic,
        }));
    }
    if ext != "kicad_sch" && board.is_file() {
        documents.push(ProjectDoc {
            path: format!("{name}.kicad_pcb"),
            kind: DocKind::Pcb,
        });
    }
    if documents.is_empty() {
        return Err(format!(
            "{}: no root sheet {name}.kicad_sch and no board {name}.kicad_pcb beside the project file",
            file.display()
        ));
    }
    // the project's own library tables and side files (only a project file brings them; a sheet or board that
    // opens alone has none)
    let (tables, others) = match file.parent() {
        Some(dir) if ext == "kicad_pro" => (
            tr_io_kicad::libtable::read_project_tables(dir),
            tr_io_kicad::libtable::other_files(dir, &name),
        ),
        _ => Default::default(),
    };
    Ok((
        Project { name, documents },
        KicadProject {
            root: has_root.then_some(root),
            design,
            boards: Default::default(),
            libraries: tables.rows,
            table_errors: tables.errors,
            others,
            rules: None,
            rules_text: None,
            lock_seen: Default::default(),
            placement_names: Default::default(),
            symbol_libs: Vec::new(),
            alone: ext != "kicad_pro",
            new_links: Default::default(),
        },
    ))
}

/// The caption of a library row in the Projects panel: `parts (symbols)`; a library that is not there or whose
/// place is unknown here says so in the caption, a row the table switches off as well.
pub fn library_caption(r: &tr_io_kicad::libtable::LibRow) -> String {
    use tr_io_kicad::libtable::Place;
    let mut c = r.caption();
    match &r.place {
        Place::Path { exists: true, .. } => {}
        Place::Path { exists: false, .. } => c.push_str(" – not found"),
        Place::Unset(_) => c.push_str(" – KiCad installation"),
    }
    if r.disabled {
        c.push_str(" – disabled");
    }
    c
}

/// Projects panel of a KiCad project: the groups "Libraries" (rows of the project's own `sym-lib-table` /
/// `fp-lib-table`) and "Other" (custom design rules, drawing-sheet files). Nothing here opens or changes a file.
pub fn projects_groups(ui: &mut egui::Ui, k: &KicadProject) {
    if !k.libraries.is_empty() || !k.table_errors.is_empty() {
        egui::CollapsingHeader::new("Libraries")
            .default_open(true)
            .show(ui, |ui| {
                for r in &k.libraries {
                    let caption = library_caption(r);
                    let text = if r.found() && !r.disabled {
                        egui::RichText::new(&caption)
                    } else {
                        egui::RichText::new(&caption).weak()
                    };
                    let mut hover = r.place_text();
                    if !r.descr.is_empty() {
                        hover = format!("{} – {hover}", r.descr);
                    }
                    ui.label(text).on_hover_text(hover);
                }
                for (name, e) in &k.table_errors {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, format!("{name}: {e}"));
                }
            });
    }
    if !k.others.is_empty() {
        egui::CollapsingHeader::new("Other")
            .default_open(true)
            .show(ui, |ui| {
                for n in &k.others {
                    ui.label(n).on_hover_text(
                        "A file of the KiCad project that is not shown here; it is kept untouched.",
                    );
                }
            });
    }
}

/// [`KicadProject::footprint_text`] over the rows of a library table.
pub fn footprint_text_in(
    rows: &[tr_io_kicad::libtable::LibRow],
    nickname: &str,
    name: &str,
) -> Result<String, String> {
    use tr_io_kicad::libtable::{LibKind, Place};
    let Some(row) = rows
        .iter()
        .find(|r| r.kind == LibKind::Footprints && r.name == nickname)
    else {
        return Err(format!(
            "library {nickname} is not in the project's fp-lib-table"
        ));
    };
    match &row.place {
        Place::Path { path, exists: true } => {
            let file = tr_io_kicad::pcb_lib::file_of(path, name);
            std::fs::read_to_string(&file).map_err(|_| format!("{} not found", file.display()))
        }
        _ => Err(format!("library {nickname}: {}", row.place_text())),
    }
}

impl KicadProject {
    /// The text of footprint `name` of the footprint library the project's `fp-lib-table` calls `nickname`
    /// (`<folder>/<name>.kicad_mod`). `Err` = where it was looked for, for a message.
    pub fn footprint_text(&self, nickname: &str, name: &str) -> Result<String, String> {
        footprint_text_in(&self.libraries, nickname, name)
    }

    /// The connectivity rules of a KiCad design (R-kicad §4b – each measured against the other program's netlist).
    pub fn conn_options(&self) -> tr_conn::Options {
        tr_conn::Options {
            scope: tr_conn::Scope::Hierarchical,
            end_points_only: true,
            units_by_designator: true,
            positional_buses: true,
            sheet_files_by_name: true,
            instance_units: tr_io_kicad::project::instance_units(&self.design),
            bus_aliases: tr_io_kicad::project::bus_aliases(&self.design),
            instance_designators: tr_io_kicad::project::instance_designators(&self.design),
            // the board side of a KiCad project: net names as that program's netlist gives them, nets of one pin
            // kept, the footprint from the symbol's field (Q-120 part 5)
            kicad_names: Some(
                self.design
                    .first()
                    .and_then(|s| s.file.as_ref().ok())
                    .map_or(0, |f| f.version),
            ),
            single_pin_nets: true,
            footprint_field: true,
            ..Default::default()
        }
    }

    /// The model sheet of a document (a copy – the editor owns it from then on).
    pub fn sheet(&self, doc: &str) -> Result<tr_model::sch::Sheet, String> {
        match self.design.iter().find(|s| s.doc == doc) {
            Some(s) => match &s.file {
                Ok(f) => Ok(f.sheet.clone()),
                Err(e) => Err(e.clone()),
            },
            None => Err(format!("{doc} is not a sheet of this project")),
        }
    }

    /// `KiCad project · format 20230121` for the status line (the root sheet's version token).
    pub fn format_label(&self) -> String {
        match self.design.first().map(|s| &s.file) {
            Some(Ok(f)) => format!("KiCad project · format {}", f.version),
            _ => "KiCad project".to_string(),
        }
    }
}

/// The sentence for an edit the KiCad writer cannot express yet (at most three reasons are named).
fn cannot_write(doc: &str, why: &[String]) -> String {
    let more = if why.len() > 3 {
        format!(" (+ {} more)", why.len() - 3)
    } else {
        String::new()
    };
    format!(
        "Not saved – {doc}: {}{more} – cannot be written to a KiCad file yet; the file on disk is unchanged",
        why.iter().take(3).cloned().collect::<Vec<_>>().join("; ")
    )
}

/// Is `doc` a sheet or board file of the KiCad formats (the two kinds this program writes)?
pub fn is_kicad_document(doc: &str) -> bool {
    matches!(kicad_ext(doc), Some("kicad_sch" | "kicad_pcb"))
}

impl OpenProject {
    /// The text File › Save would write for an open sheet or board of a KiCad project right now: the file's own
    /// text with the edits patched in (same format version, untouched objects byte for byte) and its format
    /// version. Nothing is written. An edit the writer cannot express yet gives the sentence of File › Save.
    pub fn kicad_text(&self, doc: &str) -> Result<(String, u32), String> {
        let Some(k) = self.kicad.as_ref() else {
            return Err(format!("{doc} is not part of a KiCad project"));
        };
        if let Some(Ok(lb)) = self.boards.get(doc) {
            let Some(file) = k.boards.get(doc) else {
                return Err(format!("{doc} was not read from a KiCad file"));
            };
            return tr_io_kicad::pcb_write::patch_with(file, &lb.ed.board, &|l, f| {
                k.footprint_text(l, f).ok()
            })
            .map(|p| (p.text, file.version))
            .map_err(|why| cannot_write(doc, &why));
        }
        let Some(Ok(ed)) = self.sheets.get(doc) else {
            return Err(format!("{doc} is not open"));
        };
        let Some(ds) = k.design.iter().find(|s| s.doc == doc) else {
            return Err(format!("{doc} is not a sheet of this project"));
        };
        let file = ds.file.as_ref().map_err(|e| e.clone())?;
        let index = k.design.iter().position(|s| s.doc == doc).unwrap_or(0);
        let (name, paths) = (k.project_name(), k.sheet_paths(index));
        let placing = tr_io_kicad::sch_place::Placing {
            project: &name,
            paths: &paths,
            libraries: &k.symbol_libs,
        };
        tr_io_kicad::sch_write::patch_with(file, &ed.sheet, &placing)
            .map(|p| (p.text, file.version))
            .map_err(|why| cannot_write(doc, &why))
    }

    /// Place › Part on the KiCad sheet `doc`: the symbols of the library `lib` ([`SHEET_SYMBOLS`] = the symbols the
    /// sheet file embeds; else a symbol library of the project's table, read on first use).
    pub fn kicad_part_entries(
        &mut self,
        doc: &str,
        lib: &str,
    ) -> Result<Vec<tr_io_kicad::sch_place::Entry>, String> {
        let Some(k) = self.kicad.as_mut() else {
            return Err(format!("{doc} is not part of a KiCad project"));
        };
        if lib != SHEET_SYMBOLS {
            let at = k.symbol_library(lib)?;
            return Ok(k.symbol_libs[at].entries());
        }
        let Some(ds) = k.design.iter().find(|s| s.doc == doc) else {
            return Err(format!("{doc} is not a sheet of this project"));
        };
        let file = ds.file.as_ref().map_err(|e| e.clone())?;
        Ok(tr_io_kicad::sch_place::sheet_entries(file))
    }

    /// Place › Part on the KiCad sheet `doc`: the symbol `lib_id` as the objects that go on the cursor – read from
    /// the sheet file's own text with that symbol added (`tr_io_kicad::sch_place`), so File › Save writes exactly
    /// what is drawn. `Err` = the sentence why this symbol cannot be placed on this sheet.
    pub fn kicad_part_clip(
        &mut self,
        doc: &str,
        lib_id: &str,
    ) -> Result<Vec<tr_model::sch::SchObject>, String> {
        let Some(k) = self.kicad.as_mut() else {
            return Err(format!("{doc} is not part of a KiCad project"));
        };
        let Some(index) = k.design.iter().position(|s| s.doc == doc) else {
            return Err(format!("{doc} is not a sheet of this project"));
        };
        let (name, paths) = (k.project_name(), k.sheet_paths(index));
        let file = k.design[index].file.as_ref().map_err(|e| e.clone())?;
        let placing = tr_io_kicad::sch_place::Placing {
            project: &name,
            paths: &paths,
            libraries: &k.symbol_libs,
        };
        tr_io_kicad::sch_place::template(file, lib_id, &placing).map(|t| t.clip())
    }

    /// File › Save Copy As for a sheet or board of a KiCad project: the text File › Save would write goes into a
    /// NEW file of the same kind (an existing file is never replaced); the project, the open document and its
    /// own file stay as they are. The copy is read back and compared before the command reports success.
    pub fn save_kicad_copy(&self, doc: &str, target: &Path) -> Result<String, String> {
        let (text, version) = self.kicad_text(doc)?;
        crate::saveas::create_new(target, text.as_bytes())?;
        let back = std::fs::read(target);
        if back.as_ref().map_or(true, |b| b != text.as_bytes()) {
            let _ = std::fs::remove_file(target);
            return Err(format!(
                "Not saved – {}: the copy read back differs from what was written",
                target.display()
            ));
        }
        Ok(format!(
            "Saved a copy of {doc} as {} (KiCad format {version} kept; the project still uses {doc})",
            target.display()
        ))
    }

    /// Why File › Save As is not offered for `doc` of a KiCad project (`None`: not a KiCad document). The format
    /// has no project list of documents: the root sheet and the board are found by the project's name, a child
    /// sheet by the file name its sheet symbol stores – a renamed copy would leave the project.
    pub fn kicad_save_as_refusal(&self, doc: &str) -> Option<String> {
        if !(self.is_kicad() && is_kicad_document(doc)) {
            return None;
        }
        let root = self
            .kicad
            .as_ref()
            .and_then(|k| k.design.first())
            .is_some_and(|s| s.doc == doc);
        let why = if kicad_ext(doc) == Some("kicad_pcb") {
            "a KiCad project finds its board by the project's name"
        } else if root {
            "a KiCad project finds its root sheet by the project's name"
        } else {
            "a KiCad sheet is found by the file name stored in its sheet symbol"
        };
        Some(format!(
            "Save As – {doc}: {why}, so the document cannot continue under another name here; use File › Save Copy As for a copy. Nothing was written"
        ))
    }

    /// Recover Documents › Restore for a KiCad document: the auto-saved copy (the patched text of the moment it
    /// was written) replaces the document's file; the file it replaces is kept as `backup`. Refused – nothing
    /// written – while the other program holds the document, or when the copy does not read as a file of its kind.
    pub fn kicad_restore(&mut self, doc: &str, copy: &Path, backup: &Path) -> Result<(), String> {
        let path = self.resolve(doc);
        if let Some(who) = held_elsewhere(&path) {
            return Err(format!(
                "open in KiCad ({who}); close it there first (lock file {})",
                tr_io_kicad::lockfile::lock_name(&path)
            ));
        }
        let bytes = std::fs::read(copy).map_err(|e| format!("{}: {e}", copy.display()))?;
        let board = kicad_ext(doc) == Some("kicad_pcb");
        let sheet = if board {
            tr_io_kicad::pcb_read::read_pcb_bytes(doc, bytes.clone())
                .map_err(|e| format!("the copy {} is not a readable board: {e}", copy.display()))?;
            None
        } else {
            Some(
                tr_io_kicad::sch_read::read_sch_bytes(doc, bytes.clone()).map_err(|e| {
                    format!("the copy {} is not a readable sheet: {e}", copy.display())
                })?,
            )
        };
        if path.is_file() {
            std::fs::copy(&path, backup).map_err(|e| format!("{}: {e}", backup.display()))?;
        }
        write_atomic(&path, &bytes).map_err(|e| e.replace("Not saved – ", ""))?;
        // the open document is read again from the restored file on its next access
        if let Some(k) = self.kicad.as_mut() {
            k.boards.remove(doc);
            if let (Some(f), Some(i)) = (sheet, k.design.iter().position(|s| s.doc == doc)) {
                let chain = tr_io_kicad::project::shown_chain(&k.design, i)
                    .or_else(|| k.design[i].chains.first().cloned());
                k.design[i].file = Ok(f);
                if let Some(chain) = chain {
                    tr_io_kicad::project::show_placement(&mut k.design, i, &chain);
                }
            }
            k.placement_names.clear();
        }
        self.sheets.remove(doc);
        self.boards.remove(doc);
        self.selection.remove(doc);
        self.board_selection.remove(doc);
        Ok(())
    }

    /// File › Save for a sheet of a KiCad project: the file's own text is patched (`tr_io_kicad::sch_write`) –
    /// same format version, untouched objects byte for byte. A change the writer cannot express yet, or a file
    /// that changed on disk since it was read, stops the save: nothing is written and the sentence says why.
    pub fn save_kicad_sheet(&mut self, doc: &str) -> Result<String, String> {
        let path = self.resolve(doc);
        let Some(k) = self.kicad.as_mut() else {
            return Err(format!("{doc} is not part of a KiCad project"));
        };
        if let Some(who) = held_elsewhere(&path) {
            return Err(held_refusal(doc, &path, &who));
        }
        let Some(Ok(ed)) = self.sheets.get_mut(doc) else {
            return Err(format!("{doc} is not open as a schematic"));
        };
        let Some(index) = k.design.iter().position(|s| s.doc == doc) else {
            return Err(format!("{doc} is not a sheet of this project"));
        };
        // the placement the sheet shows (a file used several times): the saved file is shown the same way
        let chain = tr_io_kicad::project::shown_chain(&k.design, index);
        let (name, paths) = (k.project_name(), k.sheet_paths(index));
        let placing = tr_io_kicad::sch_place::Placing {
            project: &name,
            paths: &paths,
            libraries: &k.symbol_libs,
        };
        let ds = &mut k.design[index];
        let file = ds.file.as_ref().map_err(|e| e.clone())?;
        let patched = tr_io_kicad::sch_write::patch_with(file, &ed.sheet, &placing)
            .map_err(|why| cannot_write(doc, &why))?;
        // the other program may have saved the file meanwhile: never write over a version that was not read
        let on_disk =
            std::fs::read(&path).map_err(|e| format!("Not saved – {}: {e}", path.display()))?;
        if on_disk != file.doc.write().as_bytes() {
            return Err(format!(
                "Not saved – {} changed on disk since it was opened (saved by another program?); close and open the project to load that version",
                path.display()
            ));
        }
        write_atomic(&path, patched.text.as_bytes())?;
        let fresh = tr_io_kicad::sch_read::read_sch_bytes(doc, patched.text.clone().into_bytes())
            .map_err(|e| format!("re-read after save – {}: {e}", path.display()))?;
        let structural = patched.structural();
        let version = fresh.version;
        k.placement_names.clear();
        if structural {
            // lists were added / removed: object ids follow the file again, the undo history starts again
            ds.file = Ok(fresh);
            if let Some(chain) = &chain {
                tr_io_kicad::project::show_placement(&mut k.design, index, chain);
            }
            if let Ok(f) = &k.design[index].file {
                *ed = tr_edit::SheetEditor::new(f.sheet.clone());
            }
            if let Some(sel) = self.selection.get_mut(doc) {
                sel.clear();
            }
        } else {
            let mut fresh = fresh;
            fresh.sheet = ed.sheet.clone();
            fresh.shown = file.shown.clone();
            ds.file = Ok(fresh);
            ed.mark_saved();
        }
        let notes: String = patched.notes.iter().map(|n| format!("; {n}")).collect();
        Ok(format!(
            "Saved {} (KiCad format {version} kept: {} changed, {} added, {} removed{}{notes})",
            path.display(),
            patched.changed,
            patched.added,
            patched.deleted,
            if structural {
                "; undo history starts again after adding / deleting"
            } else {
                ""
            }
        ))
    }

    /// File › Save for the board of a KiCad project: the twin of [`Self::save_kicad_sheet`]
    /// (`tr_io_kicad::pcb_write`). Zone fills stay as the file stores them; an edited or new zone is written
    /// unfilled and the message says how many must be filled again in the other program.
    pub fn save_kicad_board(&mut self, doc: &str) -> Result<String, String> {
        let path = self.resolve(doc);
        let Some(k) = self.kicad.as_mut() else {
            return Err(format!("{doc} is not part of a KiCad project"));
        };
        if let Some(who) = held_elsewhere(&path) {
            return Err(held_refusal(doc, &path, &who));
        }
        let Some(Ok(lb)) = self.boards.get_mut(doc) else {
            return Err(format!("{doc} is not open as a board"));
        };
        let Some(file) = k.boards.get(doc) else {
            return Err(format!("{doc} was not read from a KiCad file"));
        };
        // the rules are a view of the project file's values: changed values go there, anything else is refused
        let changes = rule_changes(k.rules_text.as_deref(), file, &lb.ed.board).map_err(|why| {
            format!("Not saved – design rules: {why}. Undo that edit (or change it in Design › Rules…) and save again; the files on disk are unchanged")
        })?;
        // Q-123: KiCad keeps no net colour in the board file – an edited one stays for this session only, said so
        let colours_kept = lb.ed.board.nets().iter().any(|n| {
            file.board
                .net_by_name(&n.name)
                .map_or(n.color.is_some(), |o| o.color != n.color)
        });
        let patched = tr_io_kicad::pcb_write::patch_with(file, &lb.ed.board, &|l, f| {
            k.footprint_text(l, f).ok()
        })
        .map_err(|why| cannot_write(doc, &why))?;
        let on_disk =
            std::fs::read(&path).map_err(|e| format!("Not saved – {}: {e}", path.display()))?;
        if on_disk != file.doc.write().as_bytes() {
            return Err(format!(
                "Not saved – {} changed on disk since it was opened (saved by another program?); close and open the project to load that version",
                path.display()
            ));
        }
        let project_text = if changes.is_empty() {
            None
        } else {
            let was = k.rules_text.as_deref().unwrap_or_default();
            let now = std::fs::read_to_string(&self.file)
                .map_err(|e| format!("Not saved – {}: {e}", self.file.display()))?;
            if now != was {
                return Err(format!(
                    "Not saved – {} changed on disk since the board was opened (saved by another program?) and the design rules were edited here; close and open the project to load that version. The files on disk are unchanged",
                    self.file.display()
                ));
            }
            Some(
                tr_io_kicad::rules_write::patch(was, &changes).map_err(|why| {
                    format!(
                        "Not saved – {}: {why}. The files on disk are unchanged",
                        self.file.display()
                    )
                })?,
            )
        };
        if let Some(t) = &project_text {
            write_atomic(&self.file, t.as_bytes())?;
        }
        write_atomic(&path, patched.text.as_bytes())?;
        // Q-123: hidden connection lines go to the project's local settings file
        let hidden_saved = save_hidden_nets(&self.file, &lb.ed.board);
        let hide_kept = hidden_saved.is_err();
        let hidden_note = match hidden_saved {
            Ok(Some(n)) => format!(
                "; {}: {n} net{} with hidden connection lines",
                tr_io_kicad::prl::prl_path(&self.file)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
                if n == 1 { "" } else { "s" }
            ),
            Ok(None) => String::new(),
            Err(e) => format!("; hidden connection lines NOT saved – {e}"),
        };
        let colour_note = if colours_kept {
            "; net colours are not written to KiCad files (they stay for this session)"
        } else {
            ""
        };
        let mut fresh =
            tr_io_kicad::pcb_read::read_pcb_bytes(doc, patched.text.clone().into_bytes())
                .map_err(|e| format!("re-read after save – {}: {e}", path.display()))?;
        if let Some(r) = add_project_rules(&self.file, &mut fresh) {
            k.keep_rules(r);
        }
        apply_hidden_nets(&self.file, &mut fresh.board);
        // lists were added / removed: object ids follow the file again; rule values were written: every rule that
        // shows such a value is read again from the project file. Either way the undo history starts again
        let structural = patched.structural() || project_text.is_some();
        let version = fresh.version;
        if structural {
            let rev = lb.ed.revision + 1;
            // R-Q-123 (review S2-1): the session's net colours / Remove Loops (and hidden lines the local settings
            // file did not take) stay, as the save message says; the stored file view keeps the file's values
            let mut session = fresh.board.clone();
            carry_session_switches(&lb.ed.board, &mut session, hide_kept);
            lb.ed = tr_edit::BoardEditor::new(session);
            lb.ed.revision = rev;
            if let Some(sel) = self.board_selection.get_mut(doc) {
                sel.clear();
            }
        } else {
            // the stored file view = the session's board with the file's own net switches (R-Q-123: a later save
            // still sees the session-only colours as not in the file and says so)
            let file_view = std::mem::replace(&mut fresh.board, lb.ed.board.clone());
            carry_session_switches(&file_view, &mut fresh.board, false);
            lb.ed.mark_saved();
        }
        k.boards.insert(doc.to_string(), fresh);
        let rules_note = if project_text.is_some() {
            format!(
                "; project file {}: {} value{} changed ({})",
                self.file.file_name().unwrap_or_default().to_string_lossy(),
                changes.len(),
                if changes.len() == 1 { "" } else { "s" },
                rule_change_labels(&changes)
            )
        } else {
            String::new()
        };
        // Q-120 part 4: a zone whose shape or settings changed is written without its stored fill – said here
        let fill_note = if patched.notes.is_empty() {
            "zone fills as stored".to_string()
        } else {
            patched.notes.join("; ")
        };
        Ok(format!(
            "Saved {} (KiCad format {version} kept: {} changed, {} added, {} removed{}; {fill_note}){rules_note}{hidden_note}{colour_note}",
            path.display(),
            patched.changed,
            patched.added,
            patched.deleted,
            if structural {
                if patched.structural() {
                    "; undo history starts again after adding / deleting"
                } else {
                    "; undo history starts again after writing design rules"
                }
            } else {
                ""
            }
        ))
    }

    /// What applying the rules of `candidate` to board `doc` would write into the project file at the next save
    /// (Design › Rules… asks before it applies): `Err` = an edit the project file has no place for.
    pub fn kicad_rule_changes(
        &self,
        doc: &str,
        candidate: &tr_model::Board,
    ) -> Result<Vec<tr_io_kicad::rules_write::KeyChange>, String> {
        let k = self
            .kicad
            .as_ref()
            .ok_or_else(|| format!("{doc} is not part of a KiCad project"))?;
        let file = k
            .boards
            .get(doc)
            .ok_or_else(|| format!("{doc} was not read from a KiCad file"))?;
        rule_changes(k.rules_text.as_deref(), file, candidate)
    }

    /// A sheet file that the design uses more than once (several sheet symbols name it, or a parent of it is used
    /// more than once): the names of its placements in the order of the design and the index of the one whose
    /// annotation the sheet shows. `None` for every other document.
    pub fn kicad_placements(&mut self, doc: &str) -> Option<(Vec<String>, usize)> {
        let k = self.kicad.as_mut()?;
        let index = k.design.iter().position(|s| s.doc == doc)?;
        let ds = &k.design[index];
        if ds.chains.len() < 2 || ds.file.is_err() {
            return None;
        }
        let shown = tr_io_kicad::project::shown_chain(&k.design, index)
            .and_then(|c| ds.chains.iter().position(|x| *x == c))
            .unwrap_or(0);
        if !k.placement_names.contains_key(doc) {
            let names = ds
                .chains
                .iter()
                .map(|c| tr_io_kicad::project::chain_label(&k.design, c))
                .collect();
            k.placement_names.insert(doc.to_string(), names);
        }
        Some((k.placement_names.get(doc)?.clone(), shown))
    }

    /// Show another placement of a sheet file that is used more than once: the references (and units) on the
    /// sheet become those of that placement, and a reference edited from then on is saved for that placement
    /// only. Unsaved changes are saved or undone first – the texts of two placements are never mixed in one undo
    /// history. Returns the line for the Messages panel.
    pub fn kicad_show_placement(&mut self, doc: &str, placement: usize) -> Result<String, String> {
        let (names, shown) = self.kicad_placements(doc).ok_or_else(|| {
            format!("{doc} is used once in this design – there is no other placement to show")
        })?;
        let name = names
            .get(placement)
            .ok_or_else(|| format!("{doc} has {} placements", names.len()))?
            .clone();
        if placement == shown {
            return Ok(format!("{doc} already shows its placement {name}"));
        }
        if let Some(Ok(ed)) = self.sheets.get(doc) {
            if ed.is_dirty() {
                return Err(format!(
                    "{doc} has unsaved changes – save it (File › Save) or undo them, then show the placement {name}. Nothing was changed"
                ));
            }
        }
        let k = self.kicad.as_mut().ok_or("not a KiCad project")?;
        let index = k
            .design
            .iter()
            .position(|s| s.doc == doc)
            .ok_or("not a sheet")?;
        let chain = k.design[index].chains[placement].clone();
        if !tr_io_kicad::project::show_placement(&mut k.design, index, &chain) {
            return Err(format!("{doc}: the placement {name} could not be shown"));
        }
        if let (Some(Ok(ed)), Ok(f)) = (self.sheets.get_mut(doc), &k.design[index].file) {
            let rev = ed.revision + 1;
            *ed = tr_edit::SheetEditor::new(f.sheet.clone());
            ed.revision = rev;
        }
        if let Some(sel) = self.selection.get_mut(doc) {
            sel.clear();
        }
        Ok(format!(
            "{doc} shows its placement {name} ({} of {}): the references on the sheet are this placement's, and a reference changed here is saved for this placement only",
            placement + 1,
            names.len()
        ))
    }

    /// The line a KiCad document shows above its drawing while the other program has it open (its lock file is
    /// beside it): who holds it and what that means here. The folder is looked at once a second at most.
    pub fn kicad_lock_notice(&mut self, doc: &str) -> Option<String> {
        kicad_ext(doc)?;
        let path = self.resolve(doc);
        let k = self.kicad.as_mut()?;
        let now = std::time::Instant::now();
        if let Some((at, notice)) = k.lock_seen.get(doc) {
            if now.duration_since(*at) < std::time::Duration::from_secs(1) {
                return notice.clone();
            }
        }
        let notice = held_elsewhere(&path).map(|who| {
            format!(
                "Open in KiCad ({who}) – changes made here cannot be saved until it is closed there (lock file {})",
                tr_io_kicad::lockfile::lock_name(&path)
            )
        });
        k.lock_seen.insert(doc.to_string(), (now, notice.clone()));
        notice
    }

    /// Is the open project a KiCad project?
    pub fn is_kicad(&self) -> bool {
        self.kicad.is_some()
    }

    /// Why `doc` (or, with `None`, the project file) cannot be written: `Some(sentence)` for everything that is or
    /// belongs to a KiCad project. Every write path returns this before it touches the disk.
    pub fn kicad_refusal(&self, doc: Option<&str>) -> Option<String> {
        let by_name = doc.is_some_and(|d| kicad_ext(d).is_some());
        if !(self.is_kicad() || by_name || is_kicad_file(&self.file)) {
            return None;
        }
        let what = doc
            .map(str::to_string)
            .unwrap_or_else(|| self.file.display().to_string());
        Some(format!("Not saved – {what}: {NOT_YET}"))
    }

    /// The project entry of the Projects panel: `<name>.PrjPcb`, or the KiCad project's own file name.
    pub fn file_label(&self) -> String {
        match &self.kicad {
            Some(_) => self
                .file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            None => format!("{}.PrjPcb", self.project.name),
        }
    }

    /// The connectivity options of the open project (project file settings; the KiCad rules for a KiCad project).
    pub fn conn_options(&self) -> tr_conn::Options {
        match &self.kicad {
            Some(k) => k.conn_options(),
            None => tr_conn::Options::from_prjpcb(&String::from_utf8_lossy(
                &std::fs::read(&self.file).unwrap_or_default(),
            )),
        }
    }
}

impl crate::TracetiumApp {
    /// Place › Part… while a KiCad sheet is the active document: opens the two-column window. `false` = the active
    /// document is no KiCad sheet (the caller opens the library window of the other formats).
    pub(crate) fn open_kicad_part(&mut self) -> bool {
        let Some(doc) = self.active_sheet.clone() else {
            return false;
        };
        if kicad_ext(&doc) != Some("kicad_sch") {
            return false;
        }
        let Some(p) = self.project.as_mut() else {
            return false;
        };
        let Some(k) = p.kicad.as_ref() else {
            return false;
        };
        let mut libs = vec![SHEET_SYMBOLS.to_string()];
        libs.extend(k.part_libraries());
        let (entries, note) = match p.kicad_part_entries(&doc, SHEET_SYMBOLS) {
            Ok(e) => (e, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        self.kicad_part = Some(PartPicker {
            doc,
            libs,
            lib: 0,
            entries,
            filter: String::new(),
            pick: None,
            note,
        });
        true
    }

    /// The window of [`PartPicker`]: OK, Enter or a double click puts the picked symbol on the cursor (the Part
    /// tool: Space turns, X / Y mirror, Tab opens its properties, a click places it); Esc or × closes.
    pub(crate) fn kicad_part_dialog(&mut self, ui: &mut egui::Ui) {
        let Some(mut pk) = self.kicad_part.take() else {
            return;
        };
        let mut open = true;
        let mut new_lib: Option<usize> = None;
        let mut place: Option<usize> = None;
        let dlg = crate::dialog_window(ui.ctx(), "Place Part")
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .show(ui.ctx(), |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(190.0);
                        ui.strong("Library");
                        egui::ScrollArea::vertical()
                            .id_salt("kicad_part_libs")
                            .max_height(300.0)
                            .show(ui, |ui| {
                                for (i, name) in pk.libs.iter().enumerate() {
                                    if ui.selectable_label(pk.lib == i, name.as_str()).clicked()
                                        && pk.lib != i
                                    {
                                        new_lib = Some(i);
                                    }
                                }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.strong("Symbol");
                        ui.horizontal(|ui| {
                            ui.label("Filter");
                            ui.text_edit_singleline(&mut pk.filter);
                        });
                        let f = pk.filter.to_ascii_lowercase();
                        let shown = |e: &tr_io_kicad::sch_place::Entry| {
                            f.is_empty()
                                || e.name.to_ascii_lowercase().contains(&f)
                                || e.description.to_ascii_lowercase().contains(&f)
                        };
                        // a filter that leaves one symbol picks it (Enter then places it)
                        let mut only = pk.entries.iter().enumerate().filter(|(_, e)| shown(e));
                        if let (Some((i, _)), None) = (only.next(), only.next()) {
                            if !f.is_empty() {
                                pk.pick = Some(i);
                            }
                        }
                        egui::ScrollArea::vertical()
                            .id_salt("kicad_part_symbols")
                            .max_height(270.0)
                            .show(ui, |ui| {
                                for (i, e) in pk.entries.iter().enumerate() {
                                    if !shown(e) {
                                        continue;
                                    }
                                    let label = if pk.lib == 0 {
                                        e.lib_id.as_str()
                                    } else {
                                        e.name.as_str()
                                    };
                                    let mut r = ui.selectable_label(pk.pick == Some(i), label);
                                    if !e.description.is_empty() {
                                        r = r.on_hover_text(e.description.as_str());
                                    }
                                    if r.clicked() {
                                        pk.pick = Some(i);
                                    }
                                    if r.double_clicked() {
                                        place = Some(i);
                                    }
                                }
                                if pk.entries.is_empty() && pk.note.is_none() {
                                    ui.weak("no symbols");
                                }
                            });
                    });
                });
                if let Some(n) = &pk.note {
                    ui.colored_label(ui.visuals().warn_fg_color, n.as_str());
                }
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui
                    .add_enabled(pk.pick.is_some(), egui::Button::new("OK"))
                    .clicked()
                    || enter)
                    && place.is_none()
                {
                    place = pk.pick;
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if let (Some(i), Some(p)) = (new_lib, self.project.as_mut()) {
            pk.lib = i;
            pk.pick = None;
            match p.kicad_part_entries(&pk.doc, &pk.libs[i]) {
                Ok(e) => {
                    pk.entries = e;
                    pk.note = None;
                }
                Err(e) => {
                    pk.entries.clear();
                    pk.note = Some(e);
                }
            }
        }
        if let (Some(i), Some(p)) = (place, self.project.as_mut()) {
            if let Some(e) = pk.entries.get(i).cloned() {
                match p.kicad_part_clip(&pk.doc, &e.lib_id) {
                    Ok(clip) if !clip.is_empty() => {
                        self.tool = Some(crate::Tool::Part(e.name.clone(), clip));
                        open = false;
                    }
                    Ok(_) => pk.note = Some(format!("{}: the symbol draws nothing", e.lib_id)),
                    Err(why) => {
                        self.messages
                            .push(format!("Place Part – {}: {why}", e.lib_id));
                        pk.note = Some(why);
                    }
                }
            }
        }
        if open {
            self.kicad_part = Some(pk);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_input::{resolve, Resolved};

    /// A copy of the synthetic two-sheet project (tr-io-kicad fixtures) with a project file and a board file.
    /// A fixture file as text with LF line ends, whatever the checkout made of them.
    pub(super) fn lf(file: &Path) -> String {
        std::fs::read_to_string(file).unwrap().replace("\r\n", "\n")
    }

    pub(super) fn project(name: &str, crlf: bool) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tr-kicad-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/demo7");
        for f in ["demo.kicad_sch", "load.kicad_sch"] {
            // (a Windows checkout may hold the fixtures with CR LF: the tests start from LF everywhere)
            let mut t = lf(&src.join(f));
            if crlf {
                t = t.replace('\n', "\r\n");
            }
            std::fs::write(d.join(f), t).unwrap();
        }
        std::fs::write(
            d.join("demo.kicad_pro"),
            "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
        )
        .unwrap();
        std::fs::write(
            d.join("demo.kicad_pcb"),
            lf(&src.join("../board7/board.kicad_pcb")),
        )
        .unwrap();
        d
    }

    pub(super) fn snapshot(d: &Path) -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| {
                (
                    p.file_name().unwrap().to_string_lossy().into_owned(),
                    std::fs::read(&p).unwrap_or_default(),
                )
            })
            .collect();
        v.sort();
        v
    }

    pub(super) fn net_sets(p: &mut OpenProject) -> Vec<String> {
        let docs: Vec<String> = p
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Schematic)
            .map(|d| d.path.clone())
            .collect();
        for d in &docs {
            p.load(d).unwrap();
        }
        let opts = p.conn_options();
        let ins: Vec<tr_conn::SheetIn> = docs
            .iter()
            .map(|d| tr_conn::SheetIn {
                doc: d,
                sheet: &p.sheets[d].as_ref().unwrap().sheet,
            })
            .collect();
        let mut v: Vec<String> = tr_conn::compile(&ins, &opts)
            .nets
            .iter()
            .map(|n| {
                let mut pins: Vec<String> = n
                    .pins
                    .iter()
                    .map(|x| format!("{}.{}", x.designator, x.pin))
                    .filter(|x| !x.starts_with('#'))
                    .collect();
                pins.sort();
                pins.join(" ")
            })
            .filter(|s| s.contains(' '))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn project_file_opens_with_sheets_board_and_the_reference_netlist() {
        for crlf in [false, true] {
            let d = project(if crlf { "open-crlf" } else { "open" }, crlf);
            let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            assert!(p.is_kicad());
            assert_eq!(p.project.name, "demo");
            let docs: Vec<(&str, DocKind)> = p
                .project
                .documents
                .iter()
                .map(|x| (x.path.as_str(), x.kind))
                .collect();
            assert_eq!(
                docs,
                [
                    ("demo.kicad_sch", DocKind::Schematic),
                    ("load.kicad_sch", DocKind::Schematic),
                    ("demo.kicad_pcb", DocKind::Pcb)
                ]
            );
            // nets as the other program's netlist export gives them (tr-io-kicad fixtures/SOURCE.md)
            assert_eq!(
                net_sets(&mut p),
                ["R1.2 R2.1 R3.1 R4.1", "R2.2 R3.2 R4.2"],
                "crlf={crlf}"
            );
            let (top, kids) = p.hierarchy();
            assert_eq!(top, ["demo.kicad_sch"]);
            assert_eq!(kids["demo.kicad_sch"], ["load.kicad_sch"]);
            assert_eq!(
                p.kicad.as_ref().unwrap().format_label(),
                "KiCad project · format 20230121"
            );
            // the board opens from its own file
            let lb = p.load_board("demo.kicad_pcb").as_ref().ok().unwrap();
            assert_eq!(lb.board().components().len(), 4);
            assert_eq!(lb.board().copper_count(), 2);
            assert!(p
                .kicad
                .as_ref()
                .unwrap()
                .boards
                .contains_key("demo.kicad_pcb"));
        }
    }

    #[test]
    fn inputs_resolve_to_the_project() {
        let d = project("resolve", false);
        let pro = d.join("demo.kicad_pro");
        assert_eq!(
            resolve(pro.to_str().unwrap()).unwrap(),
            Resolved::Project {
                file: pro.clone(),
                doc: None
            }
        );
        assert_eq!(
            resolve(d.join("load.kicad_sch").to_str().unwrap()).unwrap(),
            Resolved::Project {
                file: d.join("load.kicad_sch"),
                doc: Some("load.kicad_sch".into())
            },
            "a sheet without a project file of its name opens alone"
        );
        assert_eq!(
            resolve(d.join("demo.kicad_sch").to_str().unwrap()).unwrap(),
            Resolved::Project {
                file: pro.clone(),
                doc: Some("demo.kicad_sch".into())
            }
        );
        assert_eq!(
            resolve(d.join("demo.kicad_pcb").to_str().unwrap()).unwrap(),
            Resolved::Project {
                file: pro.clone(),
                doc: Some("demo.kicad_pcb".into())
            }
        );
        assert_eq!(
            resolve(d.to_str().unwrap()).unwrap(),
            Resolved::Project {
                file: pro,
                doc: None
            }
        );
        // a sheet alone: a one-document project
        let p = OpenProject::open(&d.join("load.kicad_sch")).unwrap();
        assert_eq!(p.project.documents.len(), 1);
        assert_eq!(p.project.documents[0].path, "load.kicad_sch");
    }

    /// Q-094 phase 4: a project file brings the rows of its two library tables (found, not found, a place only the
    /// other program's installation knows) and its side files; a sheet opened alone brings none; opening writes
    /// nothing; both line-end forms read the same.
    #[test]
    fn library_tables_and_side_files_come_with_the_project_file() {
        for crlf in [false, true] {
            let d = project(if crlf { "libs-crlf" } else { "libs" }, crlf);
            let nl = if crlf { "\r\n" } else { "\n" };
            let put = |name: &str, lines: &[&str]| {
                let t: String = lines.iter().map(|l| format!("{l}{nl}")).collect();
                std::fs::write(d.join(name), t).unwrap();
            };
            put(
                "sym-lib-table",
                &[
                    "(sym_lib_table",
                    "  (lib (name \"parts\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"\"))",
                    "  (lib (name \"gone\")(type \"KiCad\")(uri \"${KIPRJMOD}/gone.kicad_sym\")(options \"\")(descr \"\"))",
                    ")",
                ],
            );
            put(
                "fp-lib-table",
                &[
                    "(fp_lib_table",
                    "  (lib (name \"std\")(type \"KiCad\")(uri \"${TR_TEST_NOT_SET_DIR}/R.pretty\")(options \"\")(descr \"\"))",
                    ")",
                ],
            );
            put(
                "parts.kicad_sym",
                &["(kicad_symbol_lib (version 20220914))"],
            );
            put("demo.kicad_dru", &["(version 1)"]);
            put("frame.kicad_wks", &["(kicad_wks (version 20220228))"]);
            let before = snapshot(&d);
            let p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            let k = p.kicad.as_ref().unwrap();
            assert_eq!(
                k.libraries.iter().map(library_caption).collect::<Vec<_>>(),
                [
                    "parts (symbols)",
                    "gone (symbols) – not found",
                    "std (footprints) – KiCad installation"
                ]
            );
            assert!(k.table_errors.is_empty(), "{:?}", k.table_errors);
            assert_eq!(k.others, ["demo.kicad_dru", "frame.kicad_wks"]);
            // the documents are the sheets and the board only: a table row is no document
            assert_eq!(p.project.documents.len(), 3);
            // a sheet of the same folder opened through its project file: same rows; a copy alone: none
            std::fs::copy(d.join("load.kicad_sch"), d.join("alone.kicad_sch")).unwrap();
            let q = OpenProject::open(&d.join("alone.kicad_sch")).unwrap();
            let kq = q.kicad.as_ref().unwrap();
            assert!(kq.libraries.is_empty() && kq.others.is_empty());
            std::fs::remove_file(d.join("alone.kicad_sch")).unwrap();
            assert_eq!(snapshot(&d), before, "opening wrote into the folder");
            // a table that cannot be read is named, the project still opens
            put("sym-lib-table", &["(sym_lib_table (lib"]);
            let p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            let k = p.kicad.as_ref().unwrap();
            assert_eq!(k.table_errors.len(), 1);
            assert_eq!(k.table_errors[0].0, "sym-lib-table");
            assert_eq!(k.libraries.len(), 1);
        }
    }

    /// Q-094 phase 4, lock files: while the other program's lock file lies beside a sheet or board, the document
    /// says so and File › Save is refused with a sentence – nothing is written and the lock file is not touched.
    /// Without the lock file the same edit saves.
    #[test]
    fn a_document_open_in_the_other_program_is_not_saved_over() {
        let d = project("held", false);
        let lock_sch = d.join("~load.kicad_sch.lck");
        let lock_pcb = d.join("~demo.kicad_pcb.lck");
        std::fs::write(&lock_sch, r#"{"hostname":"otherpc","username":"alice"}"#).unwrap();
        std::fs::write(&lock_pcb, "").unwrap();
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("load.kicad_sch").unwrap();
        assert!(p.load_board("demo.kicad_pcb").is_ok());
        let n = p.kicad_lock_notice("load.kicad_sch").unwrap();
        assert!(
            n.starts_with("Open in KiCad (user alice on otherpc)")
                && n.contains("~load.kicad_sch.lck"),
            "{n}"
        );
        let n = p.kicad_lock_notice("demo.kicad_pcb").unwrap();
        assert!(n.starts_with("Open in KiCad (another session)"), "{n}");
        assert_eq!(p.kicad_lock_notice("demo.kicad_sch"), None);
        assert_eq!(p.kicad_lock_notice("Top.SchDoc"), None);
        // an edit on each, then Save: refused, folder untouched
        {
            let ed = p.editor("load.kicad_sch").unwrap();
            let id = ed
                .sheet
                .of_kind(tr_model::sch::SchKind::Wire)
                .next()
                .unwrap()
                .id;
            ed.move_by(&[id], tr_model::units::Point::new(254_000_000, 0), "Move");
        }
        let before = snapshot(&d);
        let e = p.save("load.kicad_sch").err().unwrap();
        assert!(
            e.starts_with("Not saved – load.kicad_sch is open in KiCad (user alice on otherpc)")
                && e.contains("~load.kicad_sch.lck")
                && e.ends_with("The file on disk is unchanged"),
            "{e}"
        );
        let e = p.save_board("demo.kicad_pcb").err().unwrap();
        assert!(
            e.starts_with("Not saved – demo.kicad_pcb is open in KiCad (another session)"),
            "{e}"
        );
        assert_eq!(snapshot(&d), before, "a refused save wrote into the folder");
        // the other program closed the sheet: the same edit saves
        std::fs::remove_file(&lock_sch).unwrap();
        let line = p.save("load.kicad_sch").unwrap();
        assert!(line.contains("KiCad format 20230121 kept"), "{line}");
        assert!(
            lock_pcb.is_file(),
            "the board's lock file is not ours to remove"
        );
        // the notice follows the folder (looked at once a second at most)
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert_eq!(p.kicad_lock_notice("load.kicad_sch"), None);
    }

    #[test]
    fn older_and_foreign_files_give_a_sentence() {
        let d = project("old", false);
        std::fs::write(d.join("old.kicad_sch"), "(kicad_sch (version 20200101))").unwrap();
        let e = OpenProject::open(&d.join("old.kicad_sch")).err().unwrap();
        assert!(e.contains("older than KiCad 6"), "{e}");
        // a board without a project file opens alone; one written by an older release says so when it is shown
        std::fs::write(d.join("b.kicad_pcb"), "(kicad_pcb (version 20171130))").unwrap();
        let mut p = OpenProject::open(&d.join("b.kicad_pcb")).unwrap();
        assert_eq!(p.project.documents.len(), 1);
        let e = p.load_board("b.kicad_pcb").as_ref().err().cloned().unwrap();
        assert!(e.contains("KiCad 5 or older"), "{e}");
        std::fs::write(d.join("empty.kicad_pro"), "{}").unwrap();
        let e = OpenProject::open(&d.join("empty.kicad_pro")).err().unwrap();
        assert!(e.contains("no root sheet empty.kicad_sch"), "{e}");
    }

    /// Q-094 safety: no write path may put another format over a KiCad file. Every path that cannot write the
    /// format yet (everything but File › Save and Save Copy As of a sheet or board) is called on an edited project
    /// and must refuse with the sentence; afterwards every file of the folder has its bytes of before and no file
    /// was added.
    #[test]
    fn every_write_path_refuses_and_leaves_the_folder_untouched() {
        let d = project("refuse", false);
        let before = snapshot(&d);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("demo.kicad_sch").unwrap();
        p.load("load.kicad_sch").unwrap();
        let _ = p.load_board("demo.kicad_pcb");
        // an edit, so that the document is modified like after a user's change
        {
            let ed = p.editor("demo.kicad_sch").unwrap();
            let id = ed
                .sheet
                .of_kind(tr_model::sch::SchKind::Wire)
                .next()
                .unwrap()
                .id;
            ed.move_by(
                &[id],
                tr_model::units::Point {
                    x: tr_model::units::from_refeda(1_000_000),
                    y: 0,
                },
                "Move",
            );
        }
        assert!(p.is_dirty("demo.kicad_sch"));
        let refused = |r: Result<String, String>, what: &str| {
            let e = r.expect_err(what);
            assert!(e.contains("later build"), "{what}: {e}");
        };
        refused(p.save_new("demo.kicad_sch"), "save_new");
        // a copy in another format, or over a file that is there, is refused by name
        let e = p
            .save_copy_as("demo.kicad_sch", &d.join("copy.SchDoc"))
            .unwrap_err();
        assert_eq!(e, "The file name must end in .kicad_sch");
        let e = p
            .save_copy_as("demo.kicad_pcb", &d.join("copy.kicad_sch"))
            .unwrap_err();
        assert_eq!(e, "The file name must end in .kicad_pcb");
        let e = p
            .save_copy_as("demo.kicad_sch", &d.join("load.kicad_sch"))
            .unwrap_err();
        assert!(e.contains("an existing file is never overwritten"), "{e}");
        // Save As: the document cannot leave its name in this format – a sentence per kind, nothing written
        for (doc, target, why) in [
            (
                "demo.kicad_sch",
                "other.kicad_sch",
                "finds its root sheet by the project's name",
            ),
            (
                "load.kicad_sch",
                "other.kicad_sch",
                "file name stored in its sheet symbol",
            ),
            (
                "demo.kicad_pcb",
                "other.kicad_pcb",
                "finds its board by the project's name",
            ),
            (
                "demo.kicad_sch",
                "other.SchDoc",
                "finds its root sheet by the project's name",
            ),
        ] {
            let e = p.save_as(doc, &d.join(target)).unwrap_err();
            assert!(
                e.starts_with(&format!("Save As – {doc}: "))
                    && e.contains(why)
                    && e.contains("File › Save Copy As")
                    && e.ends_with("Nothing was written"),
                "{e}"
            );
        }
        // the project has its board: a second one is refused by name (Q-354 D3)
        let e = p.add_new(crate::adddoc::NewDocKind::Pcb).unwrap_err();
        assert!(e.contains("already has its board demo.kicad_pcb"), "{e}");
        for lib in [
            crate::adddoc::NewDocKind::SchLib,
            crate::adddoc::NewDocKind::PcbLib,
        ] {
            let e = p.add_new(lib).unwrap_err();
            assert!(e.contains("KiCad libraries live in library tables"), "{e}");
        }
        refused(p.add_existing(&d.join("load.kicad_sch")), "add existing");
        assert!(p.is_dirty("demo.kicad_sch"), "the edit is still in memory");
        assert_eq!(p.project.documents.len(), 3);
        let after = snapshot(&d);
        assert_eq!(
            before.len(),
            after.len(),
            "no file added: {:?}",
            after.iter().map(|x| &x.0).collect::<Vec<_>>()
        );
        assert!(before == after, "a file changed on disk");
    }

    /// Give the part whose value is `was` the value `now` (one undo step; the document becomes modified).
    pub(super) fn set_value(p: &mut OpenProject, doc: &str, was: &str, now: &str) {
        use tr_model::sch::SchKind;
        let ed = p.editor(doc).unwrap();
        let id = ed
            .sheet
            .objects
            .iter()
            .find(|o| o.kind == SchKind::Parameter && o.name == "Comment" && o.text == was)
            .unwrap()
            .id;
        ed.modify(id, "Value", |o| o.text = now.into());
    }

    /// Q-094, File › Save Copy As: the copy of an edited sheet is the text File › Save would write (the edit = one
    /// changed line, the rest byte for byte), the copy of an unedited board is the board file byte for byte; the
    /// documents' own files, the project and the modified state stay as they are; the copy opens alone with the
    /// edit; a second copy under the same name is refused.
    #[test]
    fn a_copy_is_the_patched_text_and_leaves_the_project_alone() {
        for crlf in [false, true] {
            let d = project(if crlf { "copy-crlf" } else { "copy" }, crlf);
            let before = snapshot(&d);
            let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            p.load("load.kicad_sch").unwrap();
            assert!(p.load_board("demo.kicad_pcb").is_ok());
            set_value(&mut p, "load.kicad_sch", "4k7", "5k6");
            let m = p
                .save_copy_as("load.kicad_sch", &d.join("copy.kicad_sch"))
                .unwrap();
            assert!(
                m.starts_with("Saved a copy of load.kicad_sch as ")
                    && m.ends_with(
                        "(KiCad format 20230121 kept; the project still uses load.kicad_sch)"
                    ),
                "{m}"
            );
            let m = p
                .save_copy_as("demo.kicad_pcb", &d.join("copy.kicad_pcb"))
                .unwrap();
            assert!(m.contains("KiCad format "), "{m}");
            assert!(
                p.is_dirty("load.kicad_sch"),
                "the document is still modified"
            );
            assert_eq!(p.project.documents.len(), 3);
            let after = snapshot(&d);
            assert_eq!(after.len(), before.len() + 2);
            for (name, bytes) in &before {
                let now = &after.iter().find(|x| &x.0 == name).unwrap().1;
                assert!(now == bytes, "{name} changed");
            }
            let get = |n: &str| after.iter().find(|x| x.0 == n).unwrap().1.clone();
            assert!(
                get("copy.kicad_pcb") == get("demo.kicad_pcb"),
                "an unedited board is copied byte for byte"
            );
            assert_eq!(
                changed_lines(&get("load.kicad_sch"), &get("copy.kicad_sch")).len(),
                1,
                "a new value = one changed line"
            );
            assert_eq!(
                get("copy.kicad_sch").windows(2).any(|w| w == b"\r\n"),
                crlf,
                "line ends kept"
            );
            // the copy opens alone and holds the moved wire
            let mut q = OpenProject::open(&d.join("copy.kicad_sch")).unwrap();
            q.load("copy.kicad_sch").unwrap();
            let s = &q.sheets["copy.kicad_sch"].as_ref().unwrap().sheet;
            assert!(
                s.objects
                    .iter()
                    .any(|o| o.name == "Comment" && o.text == "5k6"),
                "the copy holds the edit"
            );
            // the name is taken now
            let e = p
                .save_copy_as("load.kicad_sch", &d.join("copy.kicad_sch"))
                .unwrap_err();
            assert!(e.contains("already exists"), "{e}");
            // File › Save afterwards writes the same text into the document's own file
            p.save("load.kicad_sch").unwrap();
            assert!(std::fs::read(d.join("load.kicad_sch")).unwrap() == get("copy.kicad_sch"));
        }
    }

    /// Q-094, Recover › Restore of a KiCad sheet: the copy replaces the file (the replaced bytes kept as the
    /// backup) and the open document is read again; while the other program holds the sheet, or when the copy
    /// is not a readable sheet, nothing is written.
    #[test]
    fn a_restored_copy_replaces_the_file_only_when_it_reads_and_is_free() {
        let d = project("restore", false);
        let original = std::fs::read(d.join("load.kicad_sch")).unwrap();
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("load.kicad_sch").unwrap();
        set_value(&mut p, "load.kicad_sch", "4k7", "5k6");
        let (text, version) = p.kicad_text("load.kicad_sch").unwrap();
        assert_eq!(version, 20230121);
        let rec = d.join("rec");
        std::fs::create_dir_all(&rec).unwrap();
        let (copy, backup, bad) = (rec.join("c"), rec.join("c.before-restore"), rec.join("bad"));
        std::fs::write(&copy, &text).unwrap();
        std::fs::write(&bad, &text[..text.len() / 2]).unwrap();
        // a cut copy: refused
        let e = p
            .kicad_restore("load.kicad_sch", &bad, &backup)
            .unwrap_err();
        assert!(e.contains("is not a readable sheet"), "{e}");
        // held by the other program: refused
        let lock = d.join("~load.kicad_sch.lck");
        std::fs::write(&lock, r#"{"hostname":"otherpc","username":"alice"}"#).unwrap();
        let e = p
            .kicad_restore("load.kicad_sch", &copy, &backup)
            .unwrap_err();
        assert!(
            e.starts_with("open in KiCad (user alice on otherpc)"),
            "{e}"
        );
        assert!(std::fs::read(d.join("load.kicad_sch")).unwrap() == original);
        assert!(!backup.exists());
        std::fs::remove_file(&lock).unwrap();
        // free: restored, backup = the replaced bytes, the document reloads from the file with the edit, clean
        p.kicad_restore("load.kicad_sch", &copy, &backup).unwrap();
        assert!(std::fs::read(d.join("load.kicad_sch")).unwrap() == text.as_bytes());
        assert!(std::fs::read(&backup).unwrap() == original);
        assert!(!p.sheets.contains_key("load.kicad_sch"));
        p.load("load.kicad_sch").unwrap();
        assert!(!p.is_dirty("load.kicad_sch"));
        let s = &p.sheets["load.kicad_sch"].as_ref().unwrap().sheet;
        assert!(s
            .objects
            .iter()
            .any(|o| o.name == "Comment" && o.text == "5k6"));
        // and the next edit saves on top of the restored file
        set_value(&mut p, "load.kicad_sch", "5k6", "4k7");
        p.save("load.kicad_sch").unwrap();
        assert!(std::fs::read(d.join("load.kicad_sch")).unwrap() == original);
    }

    pub(super) fn changed_lines(a: &[u8], b: &[u8]) -> Vec<(String, String)> {
        let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
        assert_eq!(a.lines().count(), b.lines().count(), "line count");
        a.lines()
            .zip(b.lines())
            .filter(|(x, y)| x != y)
            .map(|(x, y)| (x.trim().to_string(), y.trim().to_string()))
            .collect()
    }

    /// File › Save of a KiCad sheet: a moved wire and a new value are two changed lines of the file, everything
    /// else keeps its bytes; the project opens again with the edit.
    #[test]
    fn a_moved_wire_and_a_new_value_are_two_changed_lines() {
        use tr_model::sch::SchKind;
        let d = project("save", false);
        let before = snapshot(&d);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("demo.kicad_sch").unwrap();
        let grid = tr_io_kicad::sch_read::GRID;
        let (wire, was) = {
            let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
            let w = s.of_kind(SchKind::Wire).last().unwrap();
            (w.id, w.points.clone())
        };
        let value = {
            let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
            s.objects
                .iter()
                .find(|o| o.kind == SchKind::Parameter && o.name == "Comment" && o.text == "1k")
                .unwrap()
                .id
        };
        {
            let ed = p.editor("demo.kicad_sch").unwrap();
            ed.move_by(&[wire], tr_model::units::Point::new(grid, 0), "Move");
            ed.modify(value, "Value", |o| o.text = "2k2".into());
        }
        let m = p.save("demo.kicad_sch").unwrap();
        assert!(
            m.contains("KiCad format 20230121 kept: 2 changed, 0 added, 0 removed"),
            "{m}"
        );
        assert!(!p.is_dirty("demo.kicad_sch"));
        let after = snapshot(&d);
        assert_eq!(before.len(), after.len(), "no file left behind");
        for ((name, x), (_, y)) in before.iter().zip(&after) {
            if name != "demo.kicad_sch" {
                assert!(x == y, "{name} changed");
                continue;
            }
            let lines = changed_lines(x, y);
            assert_eq!(lines.len(), 2, "{lines:?}");
            assert!(
                lines
                    .iter()
                    .any(|(a, b)| a.starts_with("(wire (pts") && b.starts_with("(wire (pts")),
                "{lines:?}"
            );
            assert!(
                lines
                    .iter()
                    .any(|(a, b)| a.starts_with("(property \"Value\" \"1k\"")
                        && b.starts_with("(property \"Value\" \"2k2\"")),
                "{lines:?}"
            );
        }
        // a second save with nothing new writes the same bytes
        let m = p.save("demo.kicad_sch").unwrap();
        assert!(m.contains("0 changed"), "{m}");
        assert!(after == snapshot(&d));
        // opened again: the wire is one grid step further right, the value is the new one
        let mut q = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        let s = q.load("demo.kicad_sch").unwrap();
        let moved: Vec<_> = was
            .iter()
            .map(|w| tr_model::units::Point::new(w.x + grid, w.y))
            .collect();
        assert!(s.of_kind(SchKind::Wire).any(|w| w.points == moved));
        assert!(s
            .objects
            .iter()
            .any(|o| o.kind == SchKind::Parameter && o.text == "2k2"));
        assert_eq!(net_sets(&mut q).len(), 2);
    }

    /// A symbol copied and pasted on a KiCad sheet is saved: one more `(symbol …)` list, a copy of a list the file
    /// holds, and the project reads it back with the new part.
    #[test]
    fn a_pasted_symbol_is_saved() {
        use tr_model::sch::SchKind;
        let d = project("paste-symbol", false);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("demo.kicad_sch").unwrap();
        let (part, count) = {
            let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
            (
                s.of_kind(SchKind::Component).next().unwrap().id,
                s.of_kind(SchKind::Component).count(),
            )
        };
        let before = std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap();
        {
            let ed = p.editor("demo.kicad_sch").unwrap();
            let mut clip = ed.copy(&[part]);
            // as the sheet editor pastes: new ids of the reference format on the copies
            tr_io_refeda::schdoc::fresh_unique_ids(&mut clip);
            ed.paste(
                &clip,
                tr_model::units::Point::new(40 * tr_io_kicad::sch_read::GRID, 0),
                "Paste",
            );
        }
        let said = p.save("demo.kicad_sch").unwrap();
        assert!(said.contains("0 changed, 1 added, 0 removed"), "{said}");
        let after = std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap();
        assert_eq!(
            after.matches("(symbol (lib_id \"syn:R\")").count(),
            before.matches("(symbol (lib_id \"syn:R\")").count() + 1
        );
        let mut lines = after.lines();
        for l in before.lines() {
            assert!(lines.any(|x| x == l), "lost line {l}");
        }
        assert!(!p.is_dirty("demo.kicad_sch"));
        let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
        assert_eq!(s.of_kind(SchKind::Component).count(), count + 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Place › Part on a KiCad sheet: a symbol of a library of the project's table (a derived one), a symbol the
    /// sheet embeds and a power symbol of the library are put on the sheet as the window does and saved – three
    /// more symbol lists, the two library symbols the sheet did not hold embedded once, every line of the file kept.
    #[test]
    fn a_part_placed_from_a_library_is_saved() {
        use tr_model::sch::SchKind;
        use tr_model::units::Point;
        let d = project("place-part", false);
        let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/place7");
        std::fs::write(d.join("parts.kicad_sym"), lf(&fx.join("parts.kicad_sym"))).unwrap();
        std::fs::write(
            d.join("sym-lib-table"),
            "(sym_lib_table\n  (version 7)\n  (lib (name \"parts\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"Parts of the sample\"))\n  (lib (name \"off\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"\")(disabled))\n  (lib (name \"gone\")(type \"KiCad\")(uri \"${KIPRJMOD}/gone.kicad_sym\")(options \"\")(descr \"\"))\n)\n",
        )
        .unwrap();
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("demo.kicad_sch").unwrap();
        let doc = "demo.kicad_sch";
        // the window's two columns: the found, enabled symbol libraries; the sheet's own symbols
        assert_eq!(p.kicad.as_ref().unwrap().part_libraries(), ["parts"]);
        let own = p.kicad_part_entries(doc, SHEET_SYMBOLS).unwrap();
        assert_eq!(
            own.iter().map(|e| e.lib_id.as_str()).collect::<Vec<_>>(),
            ["syn:R", "syn:GND"]
        );
        let lib = p.kicad_part_entries(doc, "parts").unwrap();
        assert_eq!(
            lib.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["LED", "LED_RED", "DUAL", "VBUS"]
        );
        assert!(p.kicad_part_entries(doc, "gone").is_err());
        let before = std::fs::read_to_string(d.join(doc)).unwrap();
        let grid = tr_io_kicad::sch_read::GRID;
        for (k, lib_id) in ["parts:LED_RED", "syn:R", "parts:VBUS"]
            .into_iter()
            .enumerate()
        {
            let clip = p.kicad_part_clip(doc, lib_id).unwrap();
            let ed = p.editor(doc).unwrap();
            crate::place::part(
                ed,
                lib_id,
                &clip,
                Point::new((100 + 10 * k as i64) * grid, 109 * grid),
            );
        }
        // a symbol of a library that was never read cannot be on the cursor
        assert!(p.kicad_part_clip(doc, "gone:X").is_err());
        let said = p.save(doc).unwrap();
        assert!(said.contains("0 changed, 5 added, 0 removed"), "{said}");
        let after = std::fs::read_to_string(d.join(doc)).unwrap();
        if let Ok(to) = std::env::var("TR_KICAD_DUMP") {
            std::fs::write(Path::new(&to).join("placed_demo.kicad_sch"), &after).unwrap();
        }
        let mut lines = after.lines();
        for l in before.lines() {
            assert!(lines.any(|x| x == l), "lost line {l}");
        }
        for (what, n) in [
            ("(symbol \"parts:LED_RED\"", 1),
            ("(symbol \"LED_RED_1_1\"", 1),
            ("(symbol \"parts:VBUS\"", 1),
            ("extends", 0),
            (
                "(symbol (lib_id \"parts:LED_RED\") (at 127 72.39 0) (unit 1)",
                1,
            ),
            ("(symbol (lib_id \"syn:R\") (at 139.7 72.39 0) (unit 1)", 1),
            (
                "(symbol (lib_id \"parts:VBUS\") (at 152.4 72.39 0) (unit 1)",
                1,
            ),
            ("(reference \"D?\") (unit 1)", 1),
            ("(reference \"R?\") (unit 1)", 1),
            ("(reference \"#PWR02\") (unit 1)", 1),
            ("(property \"Footprint\" \"syn:LED_0603\"", 2),
        ] {
            assert_eq!(after.matches(what).count(), n, "{what}");
        }
        assert!(!p.is_dirty(doc));
        let s = &p.sheets[doc].as_ref().unwrap().sheet;
        assert_eq!(s.of_kind(SchKind::Component).count(), 5);
        // saved again without an edit: the same bytes; and a second part of the embedded library symbol adds one list
        let clip = p.kicad_part_clip(doc, "parts:LED_RED").unwrap();
        crate::place::part(
            p.editor(doc).unwrap(),
            "LED_RED",
            &clip,
            Point::new(130 * grid, 109 * grid),
        );
        let said = p.save(doc).unwrap();
        assert!(said.contains("0 changed, 1 added, 0 removed"), "{said}");
        // the library file was only read
        assert_eq!(
            std::fs::read_to_string(d.join("parts.kicad_sym")).unwrap(),
            lf(&fx.join("parts.kicad_sym"))
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// What the writer cannot express is refused as a whole, and a file changed by another program is not
    /// written over.
    #[test]
    fn an_unsupported_edit_or_a_foreign_change_stops_the_save() {
        use tr_model::sch::SchKind;
        let d = project("refuse-edit", false);
        let before = snapshot(&d);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("demo.kicad_sch").unwrap();
        let (part, at) = {
            let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
            let c = s.of_kind(SchKind::Component).next().unwrap();
            (c.id, c.location)
        };
        // a port as the editor's own Place › Port makes it (two ends): no list of the other format holds it
        {
            let ed = p.editor("demo.kicad_sch").unwrap();
            let mut port = tr_model::sch::SchObject::new(tr_model::sch::SchId(0), SchKind::Port);
            port.location = at;
            port.text = "OUT".into();
            ed.paste(
                &[port],
                tr_model::units::Point::new(4 * tr_io_kicad::sch_read::GRID, 0),
                "Paste",
            );
        }
        let _ = part;
        let e = p.save("demo.kicad_sch").unwrap_err();
        assert!(
            e.contains("is not saved yet") && e.contains("the file on disk is unchanged"),
            "{e}"
        );
        assert!(p.is_dirty("demo.kicad_sch"));
        assert!(before == snapshot(&d));
        // undo the paste, move a junction instead – but the file was saved by someone else meanwhile
        assert!(p.editor("demo.kicad_sch").unwrap().undo());
        let j = p.sheets["demo.kicad_sch"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(SchKind::Junction)
            .next()
            .unwrap()
            .id;
        p.editor("demo.kicad_sch").unwrap().move_by(
            &[j],
            tr_model::units::Point::new(tr_io_kicad::sch_read::GRID, 0),
            "Move",
        );
        let mut text = std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap();
        text.push('\n');
        std::fs::write(d.join("demo.kicad_sch"), &text).unwrap();
        let e = p.save("demo.kicad_sch").unwrap_err();
        assert!(e.contains("changed on disk since it was opened"), "{e}");
        assert_eq!(
            std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap(),
            text
        );
    }

    /// Space, X and Y on a selected symbol (the editor's rotate / mirror) are saved as the symbol's angle and mirror
    /// list; the project opened again shows the pins where the editor left them.
    #[test]
    fn a_turned_and_mirrored_symbol_is_saved() {
        use tr_model::sch::SchKind;
        let d = project("turn", false);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        p.load("demo.kicad_sch").unwrap();
        let (part, at) = {
            let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
            let c = s.of_kind(SchKind::Component).next().unwrap();
            (c.id, c.location)
        };
        {
            let ed = p.editor("demo.kicad_sch").unwrap();
            ed.rotate90(&[part], at, "Rotate");
            ed.mirror(&[part], at, true, "Mirror X");
        }
        let pins = |s: &tr_model::sch::Sheet| {
            let mut v: Vec<_> = s
                .children(part)
                .filter(|o| o.kind == SchKind::Pin)
                .map(|o| (o.text.clone(), o.location, o.orientation))
                .collect();
            v.sort();
            v
        };
        let want = pins(&p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet);
        let m = p.save("demo.kicad_sch").unwrap();
        assert!(m.contains("KiCad format 20230121 kept"), "{m}");
        assert!(!p.is_dirty("demo.kicad_sch"));
        let text = std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap();
        assert!(
            // a resistor looks the same turned and mirrored as turned the other way: the plain angle is written
            text.contains(r#"(symbol (lib_id "syn:R") (at 101.6 54.61 270) (unit 1)"#),
            "the first symbol of the saved sheet"
        );
        // a second save writes the same bytes; a second turn is saved from where the first one ended
        let m = p.save("demo.kicad_sch").unwrap();
        assert!(m.contains("0 changed"), "{m}");
        assert_eq!(
            std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap(),
            text
        );
        let mut q = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        let s = q.load("demo.kicad_sch").unwrap();
        assert_eq!(pins(s), want);
        p.editor("demo.kicad_sch")
            .unwrap()
            .rotate90(&[part], at, "Rotate");
        p.save("demo.kicad_sch").unwrap();
        let text = std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap();
        assert!(text.contains(r#"(symbol (lib_id "syn:R") (at 101.6 54.61 0) (unit 1)"#));
    }

    /// New objects and deletions: a new wire, its automatic junction and a label come out in the file's own dialect, a deleted
    /// no-connect leaves it; the sheet continues from the file (ids follow the file again).
    #[test]
    fn new_and_deleted_objects_are_saved() {
        use tr_model::sch::{SchKind, SchObject};
        for (folder, dialect_new) in [("demo7", false), ("demo10", true)] {
            let d = project(&format!("add-{folder}"), false);
            if dialect_new {
                let src = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../tr-io-kicad/tests/fixtures/demo10");
                for f in ["demo.kicad_sch", "load.kicad_sch"] {
                    std::fs::write(d.join(f), lf(&src.join(f))).unwrap();
                }
            }
            let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            p.load("demo.kicad_sch").unwrap();
            let grid = tr_io_kicad::sch_read::GRID;
            let (at, nc, count) = {
                let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
                (
                    s.of_kind(SchKind::Wire).next().unwrap().points[0],
                    s.of_kind(SchKind::NoErc).next().unwrap().id,
                    s.live().count(),
                )
            };
            {
                let ed = p.editor("demo.kicad_sch").unwrap();
                let mut w = SchObject::new(tr_model::sch::SchId(0), SchKind::Wire);
                let far = tr_model::units::Point::new(at.x - 4 * grid, at.y);
                w.location = at;
                w.points = vec![at, far];
                ed.add(w, "Place Wire");
                // the editor itself puts the junction where the new wire meets the two that end there
                let mut l = SchObject::new(tr_model::sch::SchId(0), SchKind::NetLabel);
                l.location = far;
                l.text = "NEW1".into();
                l.name = "NEW1".into();
                ed.add(l, "Place Net Label");
                ed.delete(&[nc], "Delete");
            }
            let m = p.save("demo.kicad_sch").unwrap();
            assert!(
                m.contains("0 changed, 3 added, 1 removed; undo history starts again"),
                "{folder}: {m}"
            );
            let text = std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap();
            assert!(text.contains("(label \"NEW1\""), "{folder}");
            assert!(!text.contains("(no_connect"), "{folder}");
            assert_eq!(
                text.contains("\n\t(junction\n\t\t(at "),
                dialect_new,
                "{folder}: dialect of the new list"
            );
            // the editor continues from the file: same live objects + wire + junction + label − no-connect
            let s = &p.sheets["demo.kicad_sch"].as_ref().unwrap().sheet;
            assert_eq!(s.live().count(), count + 2, "{folder}");
            assert!(!p.is_dirty("demo.kicad_sch"));
            // and saves again without a change
            let again = p.save("demo.kicad_sch").unwrap();
            assert!(again.contains("0 changed, 0 added, 0 removed"), "{again}");
            assert_eq!(
                std::fs::read_to_string(d.join("demo.kicad_sch")).unwrap(),
                text
            );
        }
    }

    /// Q-123: Hide Connections of a KiCad board lives in the project's local settings file (`board.hidden_nets`):
    /// read at opening, written at File › Save (the board file is unchanged by it), other keys of that file kept;
    /// an edited net colour is not written and the message says so.
    #[test]
    fn hidden_connection_lines_of_a_kicad_board_go_to_the_local_settings_file() {
        let d = project("hidden-nets", false);
        let prl = d.join("demo.kicad_prl");
        std::fs::write(
            &prl,
            "{\n  \"board\": {\n    \"active_layer\": 0,\n    \"hidden_nets\": [\n      \"VIN\",\n      \"OTHER\"\n    ]\n  },\n  \"meta\": {\n    \"filename\": \"demo.kicad_prl\",\n    \"version\": 3\n  }\n}\n",
        )
        .unwrap();
        let board_before = std::fs::read(d.join("demo.kicad_pcb")).unwrap();
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(p.load_board("demo.kicad_pcb").is_ok());
        let hidden = |p: &OpenProject| -> Vec<String> {
            let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
            let mut v: Vec<String> = b
                .nets()
                .iter()
                .filter(|n| n.hide_connections)
                .map(|n| n.name.clone())
                .collect();
            v.sort();
            v
        };
        assert_eq!(hidden(&p), ["VIN"], "read from the local settings file");
        // hide GND, show VIN, colour /VOUT
        {
            let ed = p.board_editor("demo.kicad_pcb").unwrap();
            let gnd = ed.board.net_by_name("GND").unwrap().id;
            let vin = ed.board.net_by_name("VIN").unwrap().id;
            let vout = ed.board.net_by_name("/VOUT").unwrap().id;
            ed.edit_with("Hide Connections", |b| {
                b.net_mut(gnd).unwrap().hide_connections = true;
                b.net_mut(vin).unwrap().hide_connections = false;
                b.net_mut(vout).unwrap().color = Some(0x0000ff);
            });
        }
        let m = p.save("demo.kicad_pcb").unwrap();
        assert!(
            m.contains("demo.kicad_prl: 2 nets with hidden connection lines"),
            "{m}"
        );
        assert!(
            m.contains("net colours are not written to KiCad files"),
            "{m}"
        );
        assert_eq!(
            std::fs::read(d.join("demo.kicad_pcb")).unwrap(),
            board_before,
            "board file unchanged"
        );
        let t = std::fs::read_to_string(&prl).unwrap();
        // only the list changed; the net the board does not have stays
        assert_eq!(
            t,
            "{\n  \"board\": {\n    \"active_layer\": 0,\n    \"hidden_nets\": [\"GND\", \"OTHER\"]\n  },\n  \"meta\": {\n    \"filename\": \"demo.kicad_prl\",\n    \"version\": 3\n  }\n}\n"
        );
        assert_eq!(
            hidden(&p),
            ["GND"],
            "the board continues with what was saved"
        );
        // opened again
        let mut q = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(q.load_board("demo.kicad_pcb").is_ok());
        assert_eq!(hidden(&q), ["GND"]);
        // nothing hidden and no file: nothing written
        let _ = std::fs::remove_file(&prl);
        {
            let ed = q.board_editor("demo.kicad_pcb").unwrap();
            let gnd = ed.board.net_by_name("GND").unwrap().id;
            ed.edit_with("Show Connections", |b| {
                b.net_mut(gnd).unwrap().hide_connections = false;
            });
        }
        let m = q.save("demo.kicad_pcb").unwrap();
        assert!(!m.contains("hidden connection lines"), "{m}");
        assert!(!prl.exists());
        // a broken local settings file: the board is saved, the switch is not, and the message says so
        std::fs::write(&prl, "not json").unwrap();
        {
            let ed = q.board_editor("demo.kicad_pcb").unwrap();
            let gnd = ed.board.net_by_name("GND").unwrap().id;
            ed.edit_with("Hide Connections", |b| {
                b.net_mut(gnd).unwrap().hide_connections = true;
            });
        }
        let m = q.save("demo.kicad_pcb").unwrap();
        assert!(m.contains("hidden connection lines NOT saved"), "{m}");
        assert_eq!(std::fs::read_to_string(&prl).unwrap(), "not json");
    }

    /// R-Q-123 (review S2-1): a net colour and Remove Loops off set in the session survive a STRUCTURAL save of a
    /// KiCad board (a via deleted – the board is read again from the file, which keeps neither), as the message says;
    /// the next save (no change) still says the colours are not in the file; reopened, they are gone.
    #[test]
    fn session_net_colours_survive_a_structural_kicad_board_save() {
        let d = project("session-colours", false);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(p.load_board("demo.kicad_pcb").is_ok());
        {
            let ed = p.board_editor("demo.kicad_pcb").unwrap();
            let vout = ed.board.net_by_name("/VOUT").unwrap().id;
            let gnd = ed.board.net_by_name("GND").unwrap().id;
            ed.edit_with("Edit Net", |b| {
                b.net_mut(vout).unwrap().color = Some(0x0000ff);
                b.net_mut(gnd).unwrap().keep_loops = true;
            });
            let via = tr_model::ObjectId::from(ed.board.vias().iter().next().unwrap().id);
            assert_eq!(ed.delete(&[via], "Delete"), 1);
        }
        let m = p.save("demo.kicad_pcb").unwrap();
        assert!(m.contains("undo history starts again"), "structural: {m}");
        assert!(
            m.contains("net colours are not written to KiCad files"),
            "{m}"
        );
        let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
        assert_eq!(
            b.net_by_name("/VOUT").unwrap().color,
            Some(0x0000ff),
            "colour kept"
        );
        assert!(
            b.net_by_name("GND").unwrap().keep_loops,
            "Remove Loops off kept"
        );
        let again = p.save("demo.kicad_pcb").unwrap();
        assert!(
            again.contains("net colours are not written to KiCad files"),
            "{again}"
        );
        let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
        assert_eq!(b.net_by_name("/VOUT").unwrap().color, Some(0x0000ff));
        let mut q = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(q.load_board("demo.kicad_pcb").is_ok());
        let b = q.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
        assert_eq!(
            b.net_by_name("/VOUT").unwrap().color,
            None,
            "not in the file"
        );
    }

    /// Flip Selection over the whole board: parts and free objects are saved on their new side.
    #[test]
    fn a_flipped_selection_is_saved_on_the_other_side() {
        let d = project("flip-selection", false);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(p.load_board("demo.kicad_pcb").is_ok());
        let lb = p.boards.get_mut("demo.kicad_pcb").unwrap().as_mut().ok();
        let lb = lb.unwrap();
        let b = lb.board();
        let mut ids: Vec<tr_model::ObjectId> = b.components().iter().map(|x| x.id.into()).collect();
        // the edges of a rectangle are one graphic of the file: they are not saved one by one
        let copper = |x: &&tr_model::Track| matches!(x.layer, tr_model::Layer::Copper(_));
        let tracks = b.tracks().iter().filter(copper);
        ids.extend(tracks.map(|x| tr_model::ObjectId::from(x.id)));
        ids.extend(b.arcs().iter().map(|x| tr_model::ObjectId::from(x.id)));
        ids.extend(b.vias().iter().map(|x| tr_model::ObjectId::from(x.id)));
        ids.extend(b.texts().iter().map(|x| tr_model::ObjectId::from(x.id)));
        let count = crate::flip_selection::flippable(b, &ids).len();
        assert!(count > b.components().len());
        tr_model::units::set_file_unit(tr_model::units::FILE_UNIT_KICAD);
        let done = crate::flip_selection::flip(lb, true, &ids).unwrap();
        assert_eq!(done.count, count);
        let want = lb.board().clone();
        p.save("demo.kicad_pcb").unwrap();
        let mut q = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(q.load_board("demo.kicad_pcb").is_ok());
        let back = q.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
        for (a, b) in want.components().iter().zip(back.components().iter()) {
            assert_eq!(
                (a.position, a.side),
                (b.position, b.side),
                "{}",
                a.designator
            );
        }
        let tracks = |b: &tr_model::Board| -> Vec<_> {
            let free = b.tracks().iter().filter(|x| x.component.is_none());
            free.map(|x| (x.layer, x.start, x.end)).collect()
        };
        assert_eq!(tracks(&want), tracks(back));
        let vias =
            |b: &tr_model::Board| -> Vec<_> { b.vias().iter().map(|x| x.position).collect() };
        assert_eq!(vias(&want), vias(back));
    }

    /// File › Save of a KiCad board: a moved footprint is one changed line (its children are relative to it), a
    /// moved via another; a new track and a deleted via are written and the board continues from the file.
    #[test]
    fn a_moved_footprint_and_via_are_two_changed_lines_of_the_board() {
        let d = project("save-board", false);
        let before = snapshot(&d);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(p.load_board("demo.kicad_pcb").is_ok());
        let mm = tr_model::units::mm;
        let (r1, via) = {
            let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
            (
                tr_model::ObjectId::from(b.component_by_designator("R1").unwrap().id),
                tr_model::ObjectId::from(b.vias().iter().next().unwrap().id),
            )
        };
        {
            let ed = p.board_editor("demo.kicad_pcb").unwrap();
            ed.move_by(
                &[r1],
                tr_model::units::Point::new(mm(2.0), mm(-1.0)),
                "Move",
            );
            ed.move_by(&[via], tr_model::units::Point::new(0, mm(-2.0)), "Move");
        }
        assert!(p.is_dirty("demo.kicad_pcb"));
        let m = p.save("demo.kicad_pcb").unwrap();
        assert!(
            m.contains("KiCad format 20221018 kept: 2 changed, 0 added, 0 removed"),
            "{m}"
        );
        assert!(!p.is_dirty("demo.kicad_pcb"));
        let after = snapshot(&d);
        for ((name, x), (_, y)) in before.iter().zip(&after) {
            if name != "demo.kicad_pcb" {
                assert!(x == y, "{name} changed");
                continue;
            }
            let lines = changed_lines(x, y);
            assert_eq!(
                lines,
                [
                    ("(at 110 60 90)".to_string(), "(at 112 61 90)".to_string()),
                    (
                        "(via (at 118 64) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 3) (tstamp 30000000-0000-4000-8000-000000000056))".to_string(),
                        "(via (at 118 66) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 3) (tstamp 30000000-0000-4000-8000-000000000056))".to_string()
                    )
                ]
            );
        }
        // a new track on VIN and the via deleted
        let (net, layer) = {
            let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
            (
                b.net_by_name("VIN").map(|n| n.id),
                tr_model::Layer::Copper(0),
            )
        };
        {
            let ed = p.board_editor("demo.kicad_pcb").unwrap();
            let a = tr_model::units::Point::new(mm(102.54), mm(-57.46));
            ed.add_tracks(
                &[(
                    layer,
                    a,
                    tr_model::units::Point::new(mm(102.54), mm(-53.0)),
                    mm(0.3),
                    net,
                )],
                "Route",
            );
            assert_eq!(ed.delete(&[via], "Delete"), 1);
        }
        let m = p.save("demo.kicad_pcb").unwrap();
        assert!(
            m.contains("0 changed, 1 added, 1 removed; undo history starts again"),
            "{m}"
        );
        let text = std::fs::read_to_string(d.join("demo.kicad_pcb")).unwrap();
        assert!(text.contains("(segment (start 102.54 57.46) (end 102.54 53) (width 0.3) (layer \"F.Cu\") (net 2) (tstamp "), "{text}");
        assert!(!text.contains("(via "));
        let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
        assert_eq!((b.vias().len(), b.components().len()), (0, 4));
        // a footprint flipped to the other side is saved as a footprint of that side
        let r2 = tr_model::ObjectId::from(b.component_by_designator("R2").unwrap().id);
        assert!(p
            .board_editor("demo.kicad_pcb")
            .unwrap()
            .flip_by(&[r2], "Flip"));
        let m = p.save("demo.kicad_pcb").unwrap();
        assert!(m.contains("1 changed, 0 added, 0 removed"), "{m}");
        let flipped = std::fs::read_to_string(d.join("demo.kicad_pcb")).unwrap();
        assert_eq!(
            flipped
                .matches("(footprint \"syn:R_0603\" (layer \"F.Cu\")")
                .count(),
            2
        );
        assert!(
            flipped.contains("(fp_text reference \"R2\" (at 0 -1.43) (layer \"F.SilkS\")"),
            "{flipped}"
        );
        assert_eq!(flipped.matches("(justify mirror)").count(), 0);
        let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
        assert_eq!(
            b.component_by_designator("R2").unwrap().side,
            tr_model::Side::Top
        );
        // a footprint whose mirrored form is not known is refused by name, the file on disk as it is
        std::fs::write(
            d.join("demo.kicad_pcb"),
            flipped.replace(
                "(size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\")\n      (net 2",
                "(size 1.7 1.7) (drill 1 (offset 0.2 0)) (layers \"*.Cu\" \"*.Mask\")\n      (net 2",
            ),
        )
        .unwrap();
        let text = std::fs::read_to_string(d.join("demo.kicad_pcb")).unwrap();
        assert_ne!(text, flipped);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(p.load_board("demo.kicad_pcb").is_ok());
        let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
        let j1 = tr_model::ObjectId::from(b.component_by_designator("J1").unwrap().id);
        assert!(p
            .board_editor("demo.kicad_pcb")
            .unwrap()
            .flip_by(&[j1], "Flip"));
        let e = p.save("demo.kicad_pcb").unwrap_err();
        assert!(
            e.contains("other side of the board")
                && e.contains("pad 1 has its hole off the middle")
                && e.contains("the file on disk is unchanged"),
            "{e}"
        );
        assert_eq!(
            std::fs::read_to_string(d.join("demo.kicad_pcb")).unwrap(),
            text
        );
    }

    /// A rule value changed in the editor is written by File › Save into the project file as one value span; an
    /// edit the project file has no place for stops the save; so does a project file that changed on disk.
    #[test]
    fn an_edited_rule_value_is_one_value_span_of_the_project_file() {
        let d = project("save-rules", false);
        let src =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/board7");
        std::fs::write(
            d.join("demo.kicad_pro"),
            lf(&src.join("saved_by_app.kicad_pro")),
        )
        .unwrap();
        let before = snapshot(&d);
        let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
        assert!(p.load_board("demo.kicad_pcb").is_ok());
        let rule = |p: &OpenProject, name: &str| {
            let b = p.boards["demo.kicad_pcb"].as_ref().ok().unwrap().board();
            let r = b.rules().iter().find(|r| r.name == name).unwrap();
            (r.id, r.param("GAP").map(str::to_string))
        };
        let set = |p: &mut OpenProject, name: &str, key: &str, value: &str| {
            let id = rule(p, name).0;
            p.board_editor("demo.kicad_pcb")
                .unwrap()
                .edit_with("Edit Design Rules", |b| {
                    b.set_rule_param(id, key, value);
                });
        };
        assert_eq!(rule(&p, "Clearance_pwr").1.as_deref(), Some("0.7mm"));
        set(&mut p, "Clearance_Default", "GAP", "0.25mm");
        assert!(p.is_dirty("demo.kicad_pcb"));
        let m = p.save("demo.kicad_pcb").unwrap();
        assert!(
            m.contains("0 changed, 0 added, 0 removed; undo history starts again after writing design rules; zone fills as stored); project file demo.kicad_pro: 1 value changed (net class Default clearance 0.2 → 0.25 mm)"),
            "{m}"
        );
        assert!(!p.is_dirty("demo.kicad_pcb"));
        let after = snapshot(&d);
        assert_eq!(before.len(), after.len());
        for ((name, x), (_, y)) in before.iter().zip(&after) {
            if name != "demo.kicad_pro" {
                assert!(x == y, "{name} changed");
                continue;
            }
            assert_eq!(
                changed_lines(x, y),
                [(
                    "\"clearance\": 0.2,".to_string(),
                    "\"clearance\": 0.25,".to_string()
                )]
            );
        }
        // the rules were read again from the written file: copper without a net follows the default class
        assert_eq!(rule(&p, "Clearance_Default").1.as_deref(), Some("0.25mm"));
        assert_eq!(rule(&p, "Clearance_no_net").1.as_deref(), Some("0.25mm"));
        // a save without rule edits leaves the project file alone
        let m = p.save("demo.kicad_pcb").unwrap();
        assert!(!m.contains("project file"), "{m}");
        assert_eq!(snapshot(&d), after);
        // an edit the project file has no place for: the save stops, both files stay
        set(&mut p, "Clearance_pwr", "ENABLED", "FALSE");
        let e = p.save("demo.kicad_pcb").unwrap_err();
        assert!(
            e.starts_with("Not saved – design rules: rule \"Clearance_pwr\": the Enabled switch cannot be changed")
                && e.contains("the files on disk are unchanged"),
            "{e}"
        );
        assert_eq!(snapshot(&d), after);
        assert!(p.board_editor("demo.kicad_pcb").unwrap().undo());
        // the project file was saved by another program meanwhile and a rule was edited here: the save stops
        set(&mut p, "Clearance_pwr", "GAP", "0.5mm");
        let other = String::from_utf8(
            after
                .iter()
                .find(|(n, _)| n == "demo.kicad_pro")
                .unwrap()
                .1
                .clone(),
        )
        .unwrap()
        .replace("\"min_clearance\": 0.1,", "\"min_clearance\": 0.12,");
        std::fs::write(d.join("demo.kicad_pro"), &other).unwrap();
        let e = p.save("demo.kicad_pcb").unwrap_err();
        assert!(
            e.contains("demo.kicad_pro changed on disk since the board was opened"),
            "{e}"
        );
        assert_eq!(
            std::fs::read_to_string(d.join("demo.kicad_pro")).unwrap(),
            other
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A KiCad file is not taken into another project either (its extension alone decides).
    /// Q-094 phase 7, a sheet file placed twice (fixtures `inst7` / `inst10`: `load.kicad_sch` under the sheet
    /// symbols Load and Load2): the sheet shows the first placement (R4); the second one is shown on demand (R5);
    /// a reference edited there is ONE changed line of the file – that placement's `(reference …)` – and the
    /// netlist names the new reference in that placement only; a sheet with unsaved changes does not switch; a
    /// save that adds a list (undo history starts again) keeps showing the placement.
    #[test]
    fn a_repeated_sheet_shows_and_saves_one_placement() {
        use tr_model::sch::{SchKind, SchObject};
        for folder in ["inst7", "inst10"] {
            let d = project(&format!("placements-{folder}"), false);
            let src = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tr-io-kicad/tests/fixtures")
                .join(folder);
            for f in ["demo.kicad_sch", "load.kicad_sch"] {
                std::fs::write(d.join(f), lf(&src.join(f))).unwrap();
            }
            let before = snapshot(&d);
            let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            assert_eq!(p.kicad_placements("demo.kicad_sch"), None);
            assert_eq!(p.kicad_placements("demo.kicad_pcb"), None);
            assert_eq!(
                p.kicad_placements("load.kicad_sch"),
                Some((vec!["/Load/".to_string(), "/Load2/".to_string()], 0))
            );
            assert!(p
                .kicad_show_placement("demo.kicad_sch", 1)
                .unwrap_err()
                .contains("used once"));
            let nets = net_sets(&mut p);
            assert_eq!(
                nets,
                ["R1.2 R2.1 R3.1 R4.1 R5.1", "R2.2 R3.2 R4.2 R5.2"],
                "{folder}"
            );
            let designator = |p: &OpenProject| -> (tr_model::sch::SchId, String) {
                let s = &p.sheets["load.kicad_sch"].as_ref().unwrap().sheet;
                let o = s.of_kind(SchKind::Designator).next().unwrap();
                (o.id, o.text.clone())
            };
            assert_eq!(designator(&p).1, "R4");
            // the second placement
            let m = p.kicad_show_placement("load.kicad_sch", 1).unwrap();
            assert!(m.contains("placement /Load2/ (2 of 2)"), "{m}");
            assert_eq!(p.kicad_placements("load.kicad_sch").unwrap().1, 1);
            let (id, text) = designator(&p);
            assert_eq!(text, "R5");
            assert!(!p.is_dirty("load.kicad_sch"));
            assert_eq!(snapshot(&d), before, "looking writes nothing");
            // R5 → R9: unsaved changes keep the placement where it is
            p.editor("load.kicad_sch")
                .unwrap()
                .modify(id, "Designator", |o| o.text = "R9".into());
            let e = p.kicad_show_placement("load.kicad_sch", 0).unwrap_err();
            assert!(e.contains("unsaved changes") && e.contains("/Load/"), "{e}");
            assert_eq!(designator(&p).1, "R9");
            let m = p.save("load.kicad_sch").unwrap();
            assert!(m.contains("1 changed, 0 added, 0 removed"), "{m}");
            let after = snapshot(&d);
            for ((name, x), (_, y)) in before.iter().zip(&after) {
                if name != "load.kicad_sch" {
                    assert!(x == y, "{name} changed");
                    continue;
                }
                let lines = changed_lines(x, y);
                assert_eq!(lines.len(), 1, "{folder}: {lines:?}");
                assert!(
                    lines[0].0.contains("(reference \"R5\")")
                        && lines[0].1.contains("(reference \"R9\")"),
                    "{lines:?}"
                );
            }
            assert_eq!(p.kicad_placements("load.kicad_sch").unwrap().1, 1);
            assert_eq!(designator(&p).1, "R9");
            assert_eq!(
                net_sets(&mut p),
                ["R1.2 R2.1 R3.1 R4.1 R9.1", "R2.2 R3.2 R4.2 R9.2"],
                "{folder}"
            );
            // back to the first placement: its reference was never touched
            p.kicad_show_placement("load.kicad_sch", 0).unwrap();
            assert_eq!(designator(&p).1, "R4");
            // a save that adds a list reads the file again – the placement shown stays
            p.kicad_show_placement("load.kicad_sch", 1).unwrap();
            {
                let ed = p.editor("load.kicad_sch").unwrap();
                let at = ed.sheet.of_kind(SchKind::Wire).next().unwrap().points[0];
                let mut l = SchObject::new(tr_model::sch::SchId(0), SchKind::NetLabel);
                l.location = at;
                l.text = "EXTRA".into();
                l.name = "EXTRA".into();
                ed.add(l, "Place Net Label");
            }
            let m = p.save("load.kicad_sch").unwrap();
            assert!(m.contains("undo history starts again"), "{m}");
            assert_eq!(p.kicad_placements("load.kicad_sch").unwrap().1, 1);
            assert_eq!(designator(&p).1, "R9");
            // the project opened again: first placement shown, both references as saved
            let mut p = OpenProject::open(&d.join("demo.kicad_pro")).unwrap();
            p.load("load.kicad_sch").unwrap();
            assert_eq!(designator(&p).1, "R4");
            p.kicad_show_placement("load.kicad_sch", 1).unwrap();
            assert_eq!(designator(&p).1, "R9");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn a_kicad_file_is_not_added_to_another_project() {
        let d = project("foreign", false);
        std::fs::write(d.join("P.PrjPcb"), "[Design]\r\n").unwrap();
        let before = snapshot(&d);
        let mut p = OpenProject::open(&d.join("P.PrjPcb")).unwrap();
        assert!(!p.is_kicad());
        let e = p.add_existing(&d.join("demo.kicad_sch")).unwrap_err();
        assert!(e.contains("is a KiCad file"), "{e}");
        assert!(before == snapshot(&d));
    }

    /// Q-207 (rust.yml 44567886095: kicad_open / kicad_place / mcp_kicad on a relative sample folder): a project
    /// opened by a path RELATIVE to the working directory is the same project as by its absolute path – file and
    /// folder are absolute, the library of its table is found and offered by Place › Part.
    #[test]
    fn a_project_opened_by_a_relative_path_has_an_absolute_folder_and_its_libraries() {
        struct Gone(PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let abs = project("relative-open", false);
        let rel = PathBuf::from(format!("q207-open-rel-{}", std::process::id()));
        let _gone = Gone(rel.clone());
        std::fs::create_dir_all(&rel).unwrap();
        assert!(rel.is_relative());
        for f in [
            "demo.kicad_sch",
            "load.kicad_sch",
            "demo.kicad_pro",
            "demo.kicad_pcb",
        ] {
            std::fs::copy(abs.join(f), rel.join(f)).unwrap();
        }
        let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures/place7");
        std::fs::write(rel.join("parts.kicad_sym"), lf(&fx.join("parts.kicad_sym"))).unwrap();
        std::fs::write(
            rel.join("sym-lib-table"),
            "(sym_lib_table\n  (version 7)\n  (lib (name \"parts\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"\"))\n)\n",
        )
        .unwrap();
        let p = OpenProject::open(&rel.join("demo.kicad_pro")).unwrap();
        let here = std::path::absolute(&rel).unwrap();
        assert_eq!(p.file, here.join("demo.kicad_pro"));
        assert_eq!(p.dir, here);
        let k = p.kicad.as_ref().unwrap();
        assert_eq!(k.libraries.len(), 1);
        assert!(k.libraries[0].found(), "{:?}", k.libraries[0].place);
        assert_eq!(k.part_libraries(), ["parts"]);
        // an absolute path is taken exactly as given
        let q = OpenProject::open(&abs.join("demo.kicad_pro")).unwrap();
        assert_eq!(q.file, abs.join("demo.kicad_pro"));
        assert_eq!(q.dir, abs);
        let _ = std::fs::remove_dir_all(&abs);
    }
}
