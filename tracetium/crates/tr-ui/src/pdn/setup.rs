//! The power analysis setups of the open project: one document per board ([`PowerNetwork`]), its undo steps, its
//! `.TrPdn` file beside the project. The panel and the MCP tools change it through the same functions
//! ([`TracetiumApp::power_setup`], [`TracetiumApp::edit_power_setup`], [`TracetiumApp::set_power_setup`]), so there is
//! one place and one undo list. The undo steps are the setup's own: a board edit is not undone with them.
//!
//! Nothing here writes a design file, and opening a setup writes nothing at all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tr_conn::Netlist;
use tr_model::our_id::{IdSource, OsIds};
use tr_pdn_tree::propose::{self, Proposals};
use tr_pdn_tree::settings::PowerNetwork;
use tr_pdn_tree::settings_file::EXTENSION;

use tr_model::sch::DocKind;

use crate::project::OpenProject;
use crate::TracetiumApp;

/// What is known about the design a setup belongs to: the same for the panel and the tools.
#[derive(Debug, Default)]
pub struct Basis {
    /// The compiled schematics, or the board's own nets and components when the project has no sheet.
    pub netlist: Arc<Netlist>,
    pub proposals: Proposals,
    /// Sheets that could not be read: their nets and components are missing here.
    pub errors: Vec<String>,
    /// Names of the board's nets.
    pub board_nets: BTreeSet<String>,
    /// Names of the board's nets with a via or a plated pad hole.
    pub plated_nets: BTreeSet<String>,
    /// Copper layers from the top: (name, thickness in nm; 0 = not given).
    pub layers: Vec<(String, i64)>,
    /// Why the layer stack cannot be used.
    pub stack_fault: Option<String>,
    /// Revisions of the documents it was made from.
    stamp: Vec<(String, u64)>,
}

/// One setup.
pub struct Setup {
    pub net: PowerNetwork,
    /// The file it was read from or saved to; `None`: never saved.
    pub path: Option<PathBuf>,
    /// Steps: (what, document before, revision before).
    undo: Vec<(String, PowerNetwork, u64)>,
    redo: Vec<(String, PowerNetwork, u64)>,
    rev: u64,
    next_rev: u64,
    saved_rev: u64,
}

impl Setup {
    fn new(net: PowerNetwork, path: Option<PathBuf>) -> Setup {
        Setup {
            net,
            path,
            undo: Vec::new(),
            redo: Vec::new(),
            rev: 0,
            next_rev: 1,
            saved_rev: 0,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.rev != self.saved_rev
    }

    /// Text of the step Undo takes back.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.0.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.0.as_str())
    }

    /// Takes over a changed document as one step; an equal one is no step.
    fn put(&mut self, what: &str, new: PowerNetwork) -> bool {
        if new == self.net {
            return false;
        }
        let before = std::mem::replace(&mut self.net, new);
        self.undo.push((what.to_string(), before, self.rev));
        self.redo.clear();
        self.rev = self.next_rev;
        self.next_rev += 1;
        true
    }

    fn step(&mut self, back: bool) -> bool {
        let (from, to) = match back {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        let Some((what, net, rev)) = from.pop() else {
            return false;
        };
        let now = std::mem::replace(&mut self.net, net);
        to.push((what, now, self.rev));
        self.rev = rev;
        true
    }
}

struct Compiled {
    stamp: Vec<(String, u64)>,
    netlist: Arc<Netlist>,
    errors: Vec<String>,
}

/// The setups of the open project.
#[derive(Default)]
pub struct Setups {
    /// By board document. `Err`: the file of the board cannot be read; it is never written over.
    by_board: BTreeMap<String, Result<Setup, String>>,
    /// Boards whose file was looked for.
    looked: BTreeSet<String>,
    /// Files Messages has named because no board of the project can use them.
    named: BTreeSet<PathBuf>,
    basis: BTreeMap<String, Arc<Basis>>,
    /// The compiled sheets with their revisions: a change of the board does not compile them again.
    compiled: Option<Compiled>,
}

impl Setups {
    /// The setup of a board, when there is one.
    pub fn get(&self, board: &str) -> Option<&Setup> {
        self.by_board.get(board)?.as_ref().ok()
    }

    /// Why the board's setup file cannot be used.
    pub fn broken(&self, board: &str) -> Option<&str> {
        self.by_board.get(board)?.as_ref().err().map(String::as_str)
    }

    /// The boards whose setup has unsaved changes.
    pub fn dirty(&self) -> Vec<String> {
        self.by_board
            .iter()
            .filter(|(_, s)| s.as_ref().is_ok_and(Setup::is_dirty))
            .map(|(b, _)| b.clone())
            .collect()
    }
}

/// True for a path with the extension of a setup file.
pub fn is_setup_path(p: &str) -> bool {
    Path::new(p.trim())
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(EXTENSION))
}

/// The setup files in a folder, in name order.
pub fn setup_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_setup_path(&p.to_string_lossy()))
        .collect();
    out.sort();
    out
}

/// A document path as the project writes it, comparable: one kind of separator, one case.
fn same_doc(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.replace('\\', "/").to_lowercase();
    plain(a) == plain(b)
}

fn read(path: &Path) -> Result<PowerNetwork, String> {
    let bytes = std::fs::read(path).map_err(|e| crate::open_input::readable_io_error(&e, path))?;
    PowerNetwork::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Puts the text in the place of the file in one step. Only a file of our own is used on the way.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let new = || {
        let temp = tr_io_refeda::temp::Temp::beside(path, EXTENSION)?;
        std::fs::write(temp.path(), text)?;
        temp.replace(path)
    };
    new().map_err(|e: std::io::Error| format!("{} not saved: {e}", path.display()))
}

/// The board document of the project a setup names.
pub fn board_of(p: &OpenProject, net: &PowerNetwork) -> Option<String> {
    let wanted = net.board.as_deref()?;
    boards(p).into_iter().find(|b| same_doc(b, wanted))
}

/// The board documents of a project.
pub fn boards(p: &OpenProject) -> Vec<String> {
    let docs = p.project.documents.iter();
    docs.filter(|d| d.kind == DocKind::Pcb)
        .map(|d| d.path.clone())
        .collect()
}

impl TracetiumApp {
    /// Forgets every setup, with what is known about the design. Called where a project opens or closes: a setup is
    /// never carried over, not even to the same project opened again.
    pub(crate) fn drop_power_setups(&mut self) {
        self.pdn.setups = Setups::default();
        self.pdn.runs.clear();
        if self.pdn.panel.step == super::view::Step::Results {
            self.pdn.panel.step = Default::default();
        }
        // a question about one of them has nothing left to save
        if matches!(self.pdn.question, Some(super::app::Question::Save(_))) {
            self.pdn.question = None;
        }
    }

    /// The setup of a board: the one being edited, else the board's file beside the project. `Ok(None)`: the board
    /// has none. Reading creates nothing and marks nothing as changed.
    pub fn power_setup(&mut self, board: &str) -> Result<Option<&PowerNetwork>, String> {
        self.load_power_setup(board);
        match self.pdn.setups.by_board.get(board) {
            None => Ok(None),
            Some(Ok(s)) => Ok(Some(&s.net)),
            Some(Err(e)) => Err(e.clone()),
        }
    }

    fn load_power_setup(&mut self, board: &str) {
        let Some(p) = self.project.as_ref() else {
            return;
        };
        let setups = &mut self.pdn.setups;
        if setups.by_board.contains_key(board) || !setups.looked.insert(board.to_string()) {
            return;
        }
        let own_name = p.dir.join(file_name(board));
        let mut found: Option<(PathBuf, PowerNetwork)> = None;
        // files that are passed over are named once, so nobody takes the board for one without a setup
        let mut said: Vec<(PathBuf, String)> = Vec::new();
        for path in setup_files(&p.dir) {
            match read(&path) {
                Ok(net) if board_of(p, &net).as_deref() == Some(board) => {
                    // the file with the board's name goes before others
                    if found.is_none() || path == own_name {
                        found = Some((path, net));
                    }
                }
                Err(e) if path == own_name => {
                    setups.by_board.insert(board.to_string(), Err(e));
                    return;
                }
                Err(e) => said.push((path, e)),
                Ok(net) if board_of(p, &net).is_none() => {
                    let what = match &net.board {
                        Some(b) => format!("its board {b} is not in the project"),
                        None => "it names no board".to_string(),
                    };
                    let text = format!("{}: not used, {what}", path.display());
                    said.push((path, text));
                }
                Ok(_) => {} // the setup of another board
            }
        }
        for (path, text) in said {
            if setups.named.insert(path) {
                self.messages.push(text);
            }
        }
        if let Some((path, net)) = found {
            let setup = Setup::new(net, Some(path));
            setups.by_board.insert(board.to_string(), Ok(setup));
        }
    }

    /// Changes the setup of a board as one undo step named `what`; a board without a setup gets one with the same
    /// step. `Ok(false)`: nothing was different, so there is no step. With an error, or when the changed document
    /// breaks a rule of the format, nothing changes.
    pub fn edit_power_setup(
        &mut self,
        board: &str,
        what: &str,
        change: impl FnOnce(&mut PowerNetwork, &Basis, &mut dyn IdSource) -> Result<(), String>,
    ) -> Result<bool, String> {
        let basis = self.power_basis(board)?;
        let known = self.power_setup(board)?.cloned();
        let created = known.is_none();
        let before = known.unwrap_or_else(|| self.blank_power_setup(board));
        let mut new = before.clone();
        change(&mut new, &basis, &mut OsIds)?;
        // the setup of this board stays the setup of this board
        new.board = Some(board.to_string());
        new.validate().map_err(|e| e.to_string())?;
        if created && new == before {
            return Ok(false);
        }
        let slot = self.pdn.setups.by_board.entry(board.to_string());
        match slot.or_insert_with(|| Ok(Setup::new(before, None))) {
            Ok(s) => Ok(s.put(what, new)),
            Err(e) => Err(e.clone()),
        }
    }

    /// Replaces the whole document as one undo step ([`Self::edit_power_setup`]).
    pub fn set_power_setup(
        &mut self,
        board: &str,
        new: PowerNetwork,
        what: &str,
    ) -> Result<bool, String> {
        self.edit_power_setup(board, what, |net, _, _| {
            *net = new;
            Ok(())
        })
    }

    /// An empty document for a board, not kept anywhere.
    pub(crate) fn blank_power_setup(&mut self, board: &str) -> PowerNetwork {
        let mut net = PowerNetwork::new(&mut OsIds);
        net.board = Some(board.to_string());
        net
    }

    /// Takes back (or repeats) the last step of the board's setup. False when there is none.
    pub fn undo_power_setup(&mut self, board: &str, back: bool) -> bool {
        match self.pdn.setups.by_board.get_mut(board) {
            Some(Ok(s)) => s.step(back),
            _ => false,
        }
    }

    /// The compiled design and the proposed nets for a board. Made anew when a sheet or the board has changed.
    pub fn power_basis(&mut self, board: &str) -> Result<Arc<Basis>, String> {
        let p = self.project.as_mut().ok_or("Open a project first")?;
        if let Err(e) = p.load_board(board) {
            return Err(e.clone());
        }
        let known = self.pdn.setups.basis.get(board);
        if let Some(b) = known.filter(|b| b.stamp == stamp(p, Some(board))) {
            return Ok(b.clone());
        }
        let basis = Arc::new(make_basis(p, board, &mut self.pdn.setups.compiled)?);
        let all = &mut self.pdn.setups.basis;
        all.insert(board.to_string(), basis.clone());
        Ok(basis)
    }

    /// Saves the setup of a board into its own file. A failure goes to Messages.
    pub fn save_power_setup(&mut self, board: &str) -> bool {
        let Some(p) = self.project.as_ref() else {
            return false;
        };
        let Some(Ok(s)) = self.pdn.setups.by_board.get_mut(board) else {
            return false;
        };
        let path = s.path.clone().unwrap_or_else(|| free_path(&p.dir, board));
        let written = s
            .net
            .to_text()
            .map_err(|e| format!("{} not saved: {e}", path.display()))
            .and_then(|text| write(&path, &text));
        match written {
            Ok(()) => {
                s.saved_rev = s.rev;
                s.path = Some(path.clone());
                self.messages.push(format!("Saved {}", path.display()));
                self.record_recent_path(&path, None);
                true
            }
            Err(e) => {
                self.messages.push(e);
                false
            }
        }
    }

    /// Takes a read file as the setup of `board`; a setup with unsaved changes stays.
    pub(crate) fn adopt_power_setup(
        &mut self,
        board: &str,
        net: PowerNetwork,
        path: PathBuf,
    ) -> Result<(), String> {
        let setups = &mut self.pdn.setups;
        if let Some(s) = setups.get(board) {
            if s.path.as_ref() == Some(&path) {
                return Ok(());
            }
            if s.is_dirty() {
                return Err(format!(
                    "The power analysis setup of {board} has unsaved changes: save it first"
                ));
            }
        }
        setups.looked.insert(board.to_string());
        let mut setup = Setup::new(net, Some(path));
        if !setup
            .net
            .board
            .as_deref()
            .is_some_and(|b| same_doc(b, board))
        {
            let mut moved = setup.net.clone();
            moved.board = Some(board.to_string());
            setup.put("Choose Board", moved);
        }
        setups.by_board.insert(board.to_string(), Ok(setup));
        Ok(())
    }

    /// The file name of a board's setup, also before the first save.
    pub fn power_setup_name(&mut self, board: &str) -> String {
        self.load_power_setup(board);
        let dir = self.project.as_ref().map(|p| p.dir.clone());
        let known = self.pdn.setups.get(board).and_then(|s| s.path.clone());
        let path = known.or_else(|| dir.map(|d| free_path(&d, board)));
        path.as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| file_name(board), |n| n.to_string_lossy().to_string())
    }

    /// Boards whose setup has changes that are not saved. They are no project documents, so
    /// [`TracetiumApp::dirty_documents`] does not list them.
    pub fn unsaved_power_setups(&self) -> Vec<String> {
        self.pdn.setups.dirty()
    }

    /// Reads a setup file.
    pub(crate) fn read_power_setup(path: &Path) -> Result<PowerNetwork, String> {
        read(path)
    }
}

/// `<board>.TrPdn`.
fn file_name(board: &str) -> String {
    let stem = Path::new(crate::tab_name(board))
        .file_stem()
        .map_or_else(|| "Board".into(), |s| s.to_string_lossy().to_string());
    format!("{stem}.{EXTENSION}")
}

/// A file for a new setup that no other setup uses.
fn free_path(dir: &Path, board: &str) -> PathBuf {
    let first = dir.join(file_name(board));
    let stem = file_name(board);
    let stem = stem.trim_end_matches(EXTENSION).trim_end_matches('.');
    std::iter::once(first)
        .chain((2..).map(|i| dir.join(format!("{stem} ({i}).{EXTENSION}"))))
        .find(|p| !p.exists())
        .unwrap_or_default()
}

/// A length of the board in nm. A damaged file can hold any number: what does not fit becomes the largest one.
fn nanometres(length: i64) -> i64 {
    let nm = i128::from(length) * 1_000_000 / i128::from(tr_model::units::UNITS_PER_MM);
    i64::try_from(nm).unwrap_or(if nm < 0 { i64::MIN } else { i64::MAX })
}

/// Size and time of the project file: its options (net scope, names of channels) decide what the sheets compile to.
fn file_stamp(p: &OpenProject) -> [(String, u64); 2] {
    let about = std::fs::metadata(&p.file).ok();
    let time = about.as_ref().and_then(|m| m.modified().ok());
    let since = time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    [
        ("file size".into(), about.map_or(0, |m| m.len())),
        (
            "file time".into(),
            since.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)),
        ),
    ]
}

/// Revisions of everything a [`Basis`] is made from.
fn stamp(p: &OpenProject, board: Option<&str>) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == DocKind::Schematic)
        .map(|d| {
            let rev = match p.sheets.get(&d.path) {
                Some(Ok(s)) => s.revision,
                _ => u64::MAX,
            };
            (d.path.clone(), rev)
        })
        .collect();
    if let Some((board, Some(Ok(b)))) = board.map(|b| (b, p.boards.get(b))) {
        out.push((board.to_string(), b.ed.revision));
    }
    out.extend(file_stamp(p));
    out
}

fn make_basis(
    p: &mut OpenProject,
    board: &str,
    compiled: &mut Option<Compiled>,
) -> Result<Basis, String> {
    let sheets_now = stamp(p, None);
    let known = compiled.as_ref().filter(|c| c.stamp == sheets_now);
    let (mut netlist, errors) = match known {
        Some(c) => (c.netlist.clone(), c.errors.clone()),
        None => {
            let (netlist, errors) = p.compiled_netlist();
            let c = compiled.insert(Compiled {
                stamp: stamp(p, None),
                netlist: Arc::new(netlist),
                errors,
            });
            (c.netlist.clone(), c.errors.clone())
        }
    };
    let stamp = stamp(p, Some(board));
    let Some(Ok(lb)) = p.boards.get(board) else {
        return Err(format!("{board} is not loaded"));
    };
    let b = lb.board();
    let sheets: Vec<tr_conn::SheetIn> = p
        .project
        .documents
        .iter()
        .filter_map(|d| match p.sheets.get(&d.path) {
            Some(Ok(s)) if d.kind == DocKind::Schematic => Some(tr_conn::SheetIn {
                doc: &d.path,
                sheet: &s.sheet,
            }),
            _ => None,
        })
        .collect();
    if sheets.is_empty() {
        netlist = Arc::new(netlist_of_board(b));
    }
    let classes: Vec<(String, Vec<String>)> = b
        .net_classes()
        .iter()
        .map(|c| {
            let nets = c.nets.iter();
            let names = nets.filter_map(|n| b.net_name(Some(*n)));
            (c.name.clone(), names.map(str::to_string).collect())
        })
        .collect();
    let design = propose::Design {
        netlist: &netlist,
        sheets: &sheets,
        net_classes: &classes,
    };
    let proposals = propose::propose(design, &propose::Options::default());
    let vias = b.vias().iter().map(|v| v.net);
    let plated = |p: &&tr_model::Pad| p.hole.as_ref().is_some_and(|h| h.plated);
    let holes = b.pads().iter().filter(plated).map(|p| p.net);
    let layers = b.stackup().entries.iter().filter_map(|e| match e {
        tr_model::StackEntry::Copper {
            name, thickness, ..
        } => Some((name.clone(), nanometres(*thickness))),
        _ => None,
    });
    Ok(Basis {
        plated_nets: vias
            .chain(holes)
            .filter_map(|n| b.net_name(n))
            .map(str::to_string)
            .collect(),
        layers: layers.collect(),
        stack_fault: tr_pdn_extract::copper_layers(b)
            .err()
            .map(|e| e.to_string()),
        proposals,
        errors,
        board_nets: b.nets().iter().map(|n| n.name.clone()).collect(),
        stamp,
        netlist,
    })
}

/// Nets, components and pads of a board as a netlist: for a board without schematics. It has no electrical types and
/// no symbols, so only net classes, series parts, pin counts and names can propose anything.
fn netlist_of_board(b: &tr_model::Board) -> Netlist {
    let mut nets: BTreeMap<tr_model::NetId, tr_conn::Net> = b
        .nets()
        .iter()
        .map(|n| {
            let net = tr_conn::Net {
                name: n.name.clone(),
                named: true,
                pins: Vec::new(),
                identifiers: Vec::new(),
                no_erc: false,
            };
            (n.id, net)
        })
        .collect();
    let mut components = Vec::new();
    for c in b.components().iter().filter(|c| !c.designator.is_empty()) {
        let mut pins: Vec<(String, Option<String>)> = Vec::new();
        for pad in b.pads_of(c.id).filter(|p| !p.name.is_empty()) {
            let net = b.net_name(pad.net).map(str::to_string);
            // several pads of one name are one pin
            if pins.iter().any(|(name, n)| *name == pad.name && *n == net) {
                continue;
            }
            if let Some(n) = pad.net.and_then(|id| nets.get_mut(&id)) {
                n.pins.push(tr_conn::PinRef {
                    designator: c.designator.clone(),
                    pin: pad.name.clone(),
                    name: String::new(),
                    sheet: String::new(),
                    electrical: None,
                    object: None,
                });
            }
            pins.push((pad.name.clone(), net));
        }
        components.push(tr_conn::CompiledComponent {
            designator: c.designator.clone(),
            source_designator: c.designator.clone(),
            comment: c.comment.clone(),
            footprint: c.footprint.clone(),
            kind: c.kind,
            pins,
            ..Default::default()
        });
    }
    components.sort_by(|a, b| tr_conn::natural(&a.designator, &b.designator));
    Netlist {
        nets: nets.into_values().collect(),
        components,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::nanometres;

    #[test]
    fn a_thickness_of_any_size_is_converted() {
        assert_eq!(nanometres(tr_model::units::UNITS_PER_MM), 1_000_000);
        assert_eq!(nanometres(i64::MAX / 500_000), i64::MAX / 50_000_000);
        assert_eq!(nanometres(i64::MIN), i64::MIN / 100);
    }
}
