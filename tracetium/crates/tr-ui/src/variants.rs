//! Project › Variants › Manage Variants… (QUEUE Q-494): one table of the project's parts with a column per assembly
//! variant. A part is fitted, not fitted or has other parameter values; variants are added, copied, renamed and
//! removed.
//!
//! The window edits the text of the project file in memory ([`tr_io_refeda::project_variants`]) and writes it when OK
//! or Apply is pressed, in one step that "Undo Last Apply" takes back. A project file that something else changed
//! meanwhile is never overwritten. The outputs, the Order PCB package and the 3D view read the variants from the file,
//! so they follow a change once it is applied.
//!
//! Shown but not edited: alternate parts (what a new one needs in the file is not known) and rows of parts that the
//! schematic does not have any more – those are listed and can be removed.

mod window;

use crate::project::OpenProject;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tr_io_refeda::project::{self as prj, ProjectVariant};
use tr_io_refeda::project_variants::{self as edit, VariantPart};

/// Title of the window.
pub const TITLE: &str = "Project Variants";
/// Why the menu item is disabled.
const NO_SHEET: &str = "Open a project with a schematic sheet first.";
const KICAD: &str = "The variants of a KiCad project cannot be read or written yet.";
const LEFT_OUT: &str =
    "The part is not fitted in this variant. Its values are kept for when it is fitted again.";
/// Why a part with an alternate part cannot be edited.
const ALTERNATE: &str =
    "An alternate part was chosen for this variant. It is kept as it is; it cannot be changed here yet.";
const CHANGED: &str =
    "the project file was changed by something else since this window read it, so nothing was written";
const COMMENT: &str = "Comment";

/// One part of the schematic (or of a variant only, see [`Part::missing`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    pub designator: String,
    pub comment: String,
    uid_path: String,
    /// The parameters of the schematic, without the Comment.
    params: Vec<(String, String)>,
    /// Named by a variant, but not in the schematic.
    pub missing: bool,
}

/// How a variant fits a part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    Fitted,
    NotFitted,
    Alternate(String),
}

/// The state of the project file: time and size.
type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(file: &Path) -> Stamp {
    let m = std::fs::metadata(file).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The form for a variant's name.
#[derive(Debug, Clone, PartialEq)]
enum Form {
    Add,
    Copy(usize),
    Rename(usize),
}

/// One applied change of the project file, which can be taken back (and made again).
#[derive(Debug, Clone)]
pub struct Applied {
    file: PathBuf,
    /// The bytes and the current variant before and after; swapped by each undo.
    from: (Vec<u8>, Option<String>),
    to: (Vec<u8>, Option<String>),
    undone: bool,
}

/// The open window.
#[derive(Debug, Clone, Default)]
pub struct VariantsWindow {
    file: PathBuf,
    /// The project text as it was read, and with the changes of the window.
    base: String,
    text: String,
    stamp: Stamp,
    /// The project file on disk is not the one that was read.
    stale: bool,
    variants: Vec<ProjectVariant>,
    /// The name each variant has in the file (None = new in the window).
    origin: Vec<Option<String>>,
    parts: Vec<Part>,
    /// Sheets that could not be read: a part may be missing because of them.
    errors: Vec<String>,
    /// Edit state of the sheets the parts were compiled from.
    sheets: SheetState,
    pub filter: String,
    pub only_differences: bool,
    /// The selected cell: designator and variant.
    selected: Option<(String, usize)>,
    /// The variant Copy / Rename / Remove work on: that of the selected cell or the clicked column head, also with no
    /// part in the schematic.
    column: Option<usize>,
    /// The parameter value that is being typed.
    typing: Option<(String, String)>,
    form: Option<(Form, String, bool)>,
    info: String,
    problem: Option<String>,
    ask_discard: bool,
}

/// The sheets of the project with their edit state, and the file with the designators of the board.
type SheetState = (Vec<(String, u64)>, Stamp);

fn sheet_state(p: &OpenProject) -> SheetState {
    let mut v: Vec<(String, u64)> = p
        .sheets
        .iter()
        .filter_map(|(d, s)| Some((d.clone(), s.as_ref().ok()?.revision)))
        .collect();
    v.sort();
    (v, stamp(&crate::syncopts::annotation_file_of(&p.file)))
}

impl VariantsWindow {
    fn new(p: &mut OpenProject) -> Result<VariantsWindow, String> {
        let mut w = VariantsWindow {
            file: p.file.clone(),
            ..Default::default()
        };
        w.read()?;
        w.compile(p);
        Ok(w)
    }

    /// Read the project file; changes of the window are dropped.
    fn read(&mut self) -> Result<(), String> {
        self.stamp = stamp(&self.file);
        let bytes =
            std::fs::read(&self.file).map_err(|e| format!("{}: {e}", self.file.display()))?;
        self.base = prj::project_text(bytes);
        self.text = self.base.clone();
        self.stale = false;
        self.origin.clear();
        self.parsed();
        self.origin = self.variants.iter().map(|v| Some(v.name.clone())).collect();
        self.form = None;
        self.typing = None;
        Ok(())
    }

    /// Bring the lists in step with the text.
    fn parsed(&mut self) {
        self.variants = prj::parse_variants(&self.text);
        self.parts.retain(|p| !p.missing);
        self.add_missing();
        let there = |(d, v): &(String, usize)| {
            *v < self.variants.len() && self.parts.iter().any(|p| p.designator == *d)
        };
        if !self.selected.as_ref().is_some_and(there) {
            self.selected = None;
            self.typing = None;
        }
        if self.column.is_some_and(|v| v >= self.variants.len()) {
            self.column = None;
        }
    }

    /// The parts of the compiled schematic, a part of several gates and a part of a repeated sheet as the board has
    /// them: one row per designator.
    fn compile(&mut self, p: &mut OpenProject) {
        let (nl, errors) = p.compiled_as_on_board();
        self.errors = errors;
        self.sheets = sheet_state(p);
        let mut seen = HashSet::new();
        self.parts = nl
            .components
            .iter()
            .filter(|c| !c.designator.is_empty() && !c.designator.ends_with('?'))
            .filter(|c| seen.insert(c.designator.clone()))
            .map(|c| Part {
                designator: c.designator.clone(),
                comment: c.comment.clone(),
                uid_path: last_gate(c).to_string(),
                params: c
                    .parameters
                    .iter()
                    .filter(|(n, _)| !n.eq_ignore_ascii_case(COMMENT))
                    .cloned()
                    .collect(),
                missing: false,
            })
            .collect();
        self.parsed();
    }

    /// Rows for the parts that only the variants name.
    fn add_missing(&mut self) {
        let known: HashSet<&str> = self.parts.iter().map(|p| p.designator.as_str()).collect();
        let mut gone: BTreeSet<&String> = BTreeSet::new();
        for v in &self.variants {
            gone.extend(&v.not_fitted);
            gone.extend(v.alternate.keys());
            gone.extend(v.params.keys());
        }
        let gone: Vec<Part> = gone
            .into_iter()
            .filter(|d| !known.contains(d.as_str()))
            .map(|d| Part {
                designator: d.clone(),
                missing: true,
                ..Default::default()
            })
            .collect();
        self.parts.extend(gone);
        self.parts
            .sort_by(|a, b| tr_conn::natural(&a.designator, &b.designator));
    }

    /// Read again what changed outside the window.
    fn refresh(&mut self, p: &mut OpenProject) {
        if stamp(&self.file) != self.stamp {
            if self.pending() {
                self.stale = true;
            } else if let Err(e) = self.read() {
                self.problem = Some(e);
            }
        }
        if sheet_state(p) != self.sheets {
            self.compile(p);
        }
    }

    pub fn variants(&self) -> &[ProjectVariant] {
        &self.variants
    }
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
    /// Does anything wait for OK / Apply?
    pub fn pending(&self) -> bool {
        self.text != self.base
    }

    /// The parts the variants name and the schematic does not have. Empty while a sheet cannot be read.
    pub fn missing(&self) -> Vec<&str> {
        if !self.errors.is_empty() {
            return Vec::new();
        }
        let gone = self.parts.iter().filter(|p| p.missing);
        gone.map(|p| p.designator.as_str()).collect()
    }

    /// How variant `v` fits a part.
    pub fn fit(&self, v: usize, designator: &str) -> Fit {
        let Some(v) = self.variants.get(v) else {
            return Fit::Fitted;
        };
        if v.not_fitted.contains(designator) {
            return Fit::NotFitted;
        }
        match v.alternate.get(designator) {
            Some(a) => Fit::Alternate(a.clone()),
            None => Fit::Fitted,
        }
    }

    /// The parameter values variant `v` gives a part.
    pub fn values(&self, v: usize, designator: &str) -> Option<&BTreeMap<String, String>> {
        self.variants.get(v)?.params.get(designator)
    }

    /// What the cell of a part and a variant says.
    fn cell(&self, v: usize, designator: &str) -> String {
        let n = self.values(v, designator).map_or(0, BTreeMap::len);
        let values = match n {
            0 => String::new(),
            1 => ", 1 value".into(),
            n => format!(", {n} values"),
        };
        match self.fit(v, designator) {
            Fit::Fitted => format!("Fitted{values}"),
            Fit::NotFitted => format!("Not Fitted{values}"),
            Fit::Alternate(a) if a.is_empty() => "Alternate".into(),
            Fit::Alternate(a) => format!("Alternate: {a}"),
        }
    }

    /// Does a variant differ from the schematic in this part?
    fn differs(&self, designator: &str) -> bool {
        (0..self.variants.len())
            .any(|v| self.fit(v, designator) != Fit::Fitted || self.values(v, designator).is_some())
    }

    /// The rows the filter and "Only differences" leave.
    pub fn shown(&self) -> Vec<usize> {
        let want = self.filter.trim().to_lowercase();
        let hit = |t: &str| t.to_lowercase().contains(&want);
        (0..self.parts.len())
            .filter(|&i| {
                let p = &self.parts[i];
                (want.is_empty() || hit(&p.designator) || hit(&p.comment))
                    && (!self.only_differences || self.differs(&p.designator))
            })
            .collect()
    }

    /// Take over a changed text or say why there is none.
    fn change(&mut self, new: Result<String, String>) -> bool {
        match new {
            Ok(t) => {
                self.problem = None;
                if t != self.text {
                    self.text = t;
                    self.info.clear();
                    self.parsed();
                }
                true
            }
            Err(e) => {
                self.problem = Some(e);
                false
            }
        }
    }

    pub fn add(&mut self, name: &str) -> bool {
        let done = self.change(edit::add_variant(&self.text, name, &new_id()));
        if done {
            self.origin.push(None);
            self.column = Some(self.variants.len().saturating_sub(1));
        }
        done
    }
    pub fn copy(&mut self, v: usize, name: &str) -> bool {
        let done = self.change(edit::copy_variant(&self.text, v, name, &new_id()));
        if done {
            // the copy stands in front of its source: the cells behind it move one variant on
            self.origin.insert(v, None);
            if let Some((_, s)) = self.selected.as_mut().filter(|(_, s)| *s >= v) {
                *s += 1;
            }
            self.column = Some(v);
        }
        done
    }
    pub fn rename(&mut self, v: usize, name: &str) -> bool {
        self.change(edit::rename_variant(&self.text, v, name))
    }
    pub fn remove(&mut self, v: usize) -> bool {
        let done = self.change(edit::remove_variant(&self.text, v));
        if done {
            self.origin.remove(v);
            self.selected = None;
            self.column = None;
            self.typing = None;
        }
        done
    }

    fn variant_part(&self, designator: &str) -> Option<VariantPart> {
        let p = self.parts.iter().find(|p| p.designator == designator)?;
        Some(VariantPart {
            designator: p.designator.clone(),
            uid_path: p.uid_path.clone(),
        })
    }

    /// Fit a part or leave it out in variant `v`.
    pub fn set_fitted(&mut self, v: usize, designator: &str, fitted: bool) -> bool {
        let Some(part) = self.variant_part(designator) else {
            return false;
        };
        self.change(edit::set_fitted(&self.text, v, &part, fitted))
    }

    /// The value the schematic gives a parameter of a part.
    fn schematic_value(&self, designator: &str, name: &str) -> Option<&str> {
        let p = self.parts.iter().find(|p| p.designator == designator)?;
        if name.eq_ignore_ascii_case(COMMENT) {
            return (!p.missing).then_some(p.comment.as_str());
        }
        p.params
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Give a parameter of a part a value in variant `v`; the value of the schematic takes the variation away.
    pub fn set_value(&mut self, v: usize, designator: &str, name: &str, value: &str) -> bool {
        let same = self.schematic_value(designator, name).map(str::trim) == Some(value.trim());
        self.give_value(v, designator, name, (!same).then_some(value))
    }

    /// The same, None = the value of the schematic.
    fn give_value(&mut self, v: usize, designator: &str, name: &str, value: Option<&str>) -> bool {
        let Some(part) = self.variant_part(designator) else {
            return false;
        };
        self.change(edit::set_parameter(&self.text, v, &part, name, value))
    }

    /// Take every row of the parts that the schematic does not have out of the variants.
    pub fn forget_missing(&mut self) {
        let gone: Vec<String> = self.missing().into_iter().map(str::to_string).collect();
        let mut t = self.text.clone();
        for v in 0..self.variants.len() {
            for d in &gone {
                match edit::forget_part(&t, v, d) {
                    Ok(n) => t = n,
                    Err(e) => {
                        self.problem = Some(e);
                        return;
                    }
                }
            }
        }
        self.change(Ok(t));
    }

    /// Take over the parameter value that is being typed. False = the value was refused: it stays in its field with
    /// the reason, and nothing that would lose it (another cell, OK, Apply, closing) goes on.
    pub fn commit(&mut self) -> bool {
        let (Some((name, value)), Some((des, v))) = (self.typing.take(), self.selected.clone())
        else {
            return true;
        };
        let shown = self
            .values(v, &des)
            .and_then(|m| m.get(&name))
            .map(String::as_str)
            .or_else(|| self.schematic_value(&des, &name));
        if shown == Some(value.as_str()) || self.set_value(v, &des, &name, &value) {
            return true;
        }
        self.typing = Some((name, value));
        false
    }

    /// The variant Copy / Rename / Remove work on.
    pub fn current_variant(&self) -> Option<usize> {
        let one = (self.variants.len() == 1).then_some(0);
        self.column.or(one)
    }

    /// Click on the head of a variant column.
    pub fn choose_variant(&mut self, v: usize) -> bool {
        if v >= self.variants.len() || !self.commit() {
            return false;
        }
        if self.selected.as_ref().is_some_and(|(_, s)| *s != v) {
            self.selected = None;
        }
        self.column = Some(v);
        true
    }

    /// Click on a cell: the part in that variant.
    pub fn select(&mut self, designator: &str, v: usize) -> bool {
        if !self.commit() {
            return false;
        }
        self.selected = Some((designator.to_string(), v));
        self.column = Some(v);
        true
    }

    /// Type a value into the field of a parameter of the selected cell (the field keeps it until it is taken over).
    pub fn type_value(&mut self, name: &str, value: &str) {
        self.typing = Some((name.to_string(), value.to_string()));
    }

    /// The value that waits in its field, refused or not taken over yet.
    pub fn typed(&self) -> Option<(&str, &str)> {
        self.typing.as_ref().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    /// Why the last change was not done.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The link a variant row names a part by: that of its highest gate on the sheets. Measured with two gates: the second
/// one, wherever it stands in the file; the reference tool drops a row with the link of the first one.
fn last_gate(c: &tr_conn::CompiledComponent) -> &str {
    let gates = c.uid_paths.iter().zip(&c.back.parts);
    let last = gates.max_by_key(|(_, p)| p.current);
    last.map_or(&c.uid_path, |(u, _)| u)
}

/// A new unique id of a variant.
fn new_id() -> String {
    tr_io_kicad::sch_write::new_uuid()
}

/// `R1, R2, R3 and 4 more`.
fn list(names: &[&str]) -> String {
    let shown = names.len().min(8);
    let mut s = names[..shown].join(", ");
    if names.len() > shown {
        s += &format!(" and {} more", names.len() - shown);
    }
    s
}

/// The parts the current variant leaves out, for the 3D view.
#[derive(Debug, Clone, Default)]
pub struct LeftOut {
    key: Option<(String, Stamp)>,
    pub parts: Arc<BTreeSet<String>>,
}

impl OpenProject {
    /// Read the parts variant `name` leaves out when the name or the project file changed.
    fn refresh_left_out(&mut self, name: Option<&str>) {
        let key = name.map(|n| (n.to_string(), stamp(&self.file)));
        if key == self.left_out.key {
            return;
        }
        let parts = name
            .and_then(|n| self.variants().into_iter().find(|v| v.name == n))
            .map(|v| v.not_fitted)
            .unwrap_or_default();
        if *self.left_out.parts != parts {
            self.left_out.parts = Arc::new(parts);
        }
        self.left_out.key = key;
    }
}

/// The board without the 3D bodies of the parts in `left_out`; None = nothing to leave out.
pub fn board_without_bodies(
    board: &tr_model::Board,
    left_out: &BTreeSet<String>,
) -> Option<tr_model::Board> {
    let variant = tr_out::assembly::Variant {
        not_fitted: left_out.clone(),
    };
    let parts = variant.not_fitted_ids(board);
    let bodies: Vec<_> = board
        .bodies()
        .iter()
        .filter(|b| b.component.is_some_and(|c| parts.contains(&c)))
        .map(|b| b.id)
        .collect();
    if bodies.is_empty() {
        return None;
    }
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    for id in bodies {
        b.remove(id);
    }
    Some(b.build())
}

impl crate::TracetiumApp {
    /// Why the variants of the project cannot be managed.
    pub(crate) fn variants_blocked(&self) -> Option<&'static str> {
        match &self.project {
            Some(p) if p.is_kicad() => Some(KICAD),
            _ if self.schematic_docs().is_empty() => Some(NO_SHEET),
            _ => None,
        }
    }

    /// The last item of Project › Variants.
    pub(crate) fn variants_menu(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        let blocked = self.variants_blocked();
        let b = ui
            .add_enabled(blocked.is_none(), egui::Button::new("Manage Variants…"))
            .on_hover_text("Which parts each variant of the project fits, and with what values.")
            .on_disabled_hover_text(blocked.unwrap_or_default());
        if b.clicked() {
            self.open_variants();
            ui.close();
        }
    }

    /// Project › Variants › Manage Variants…: open the window (open already: it stays as it is).
    pub fn open_variants(&mut self) {
        if let Some(why) = self.variants_blocked() {
            self.messages.push(format!("{TITLE}: {why}"));
            return;
        }
        let Some(p) = self.project.as_mut() else {
            return;
        };
        if self.variants_window.is_some() {
            return;
        }
        match VariantsWindow::new(p) {
            Ok(w) => {
                let gone = w.missing();
                if !gone.is_empty() {
                    self.messages.push(format!(
                        "[Warning] {TITLE}: not in the schematic, but named by a variant: {}",
                        list(&gone)
                    ));
                }
                self.variants_window = Some(w);
            }
            Err(e) => self.messages.push(format!("[Error] {TITLE}: {e}")),
        }
    }

    /// OK / Apply: write the variants into the project file. True = written, or there was nothing to write.
    pub fn apply_variants(&mut self) -> bool {
        let Some(mut w) = self.variants_window.take() else {
            return false;
        };
        if !w.commit() {
            let e = w.problem.clone().unwrap_or_default();
            self.messages.push(format!(
                "[Error] {TITLE}: a value was refused, nothing written: {e}"
            ));
            self.variants_window = Some(w);
            return false;
        }
        let done = !w.pending() || self.write_variants(&mut w);
        self.variants_window = Some(w);
        done
    }

    fn write_variants(&mut self, w: &mut VariantsWindow) -> bool {
        let current = self.variant.clone();
        let res = std::fs::read(&w.file)
            .map_err(|e| e.to_string())
            .and_then(|before| {
                prj::rewrite_project_file(&w.file, |t| match t == w.base {
                    true => Ok(w.text.clone()),
                    false => Err(CHANGED.into()),
                })?;
                let after = std::fs::read(&w.file).map_err(|e| e.to_string())?;
                Ok((before, after))
            });
        let (before, after) = match res {
            Ok(r) => r,
            Err(e) => {
                self.messages.push(format!("[Error] {TITLE}: {e}"));
                w.problem = Some(e);
                return false;
            }
        };
        // the current variant keeps its place under its new name, a removed one is current no more
        let place = |n: &String| w.origin.iter().position(|o| o.as_ref() == Some(n));
        self.variant = current
            .as_ref()
            .and_then(place)
            .map(|i| w.variants[i].name.clone());
        let gone: Vec<String> = prj::parse_variants(&w.base)
            .into_iter()
            .map(|v| v.name)
            .filter(|n| !w.variants.iter().any(|v| v.name == *n))
            .collect();
        self.messages.push(format!(
            "{TITLE}: {} stored in {}",
            crate::param_manager::plural(w.variants.len(), "variant"),
            self.project_file_name()
        ));
        if current.is_some() && self.variant.is_none() {
            self.messages
                .push("The current variant was removed: [No Variations] is current now".into());
        }
        self.warn_outjobs(&gone);
        self.variants_undo = Some(Applied {
            file: w.file.clone(),
            from: (after, self.variant.clone()),
            to: (before, current),
            undone: false,
        });
        self.variants_changed();
        if let Err(e) = w.read() {
            w.problem = Some(e);
        }
        w.info = "Applied.".into();
        true
    }

    /// OutJobs that ask for a variant the project does not have any more.
    fn warn_outjobs(&mut self, gone: &[String]) {
        let Some(p) = self.project.as_ref().filter(|_| !gone.is_empty()) else {
            return;
        };
        let docs = p.project.documents.iter();
        for d in docs.filter(|d| d.kind == tr_model::sch::DocKind::OutJob) {
            let Ok(job) = tr_io_refeda::outjob::read_outjob(&p.resolve(&d.path)) else {
                continue;
            };
            let used: BTreeSet<String> = job
                .outputs
                .iter()
                .filter_map(|o| job.variant_of(o))
                .filter(|v| gone.contains(v))
                .collect();
            for v in used {
                self.messages.push(format!(
                    "[Warning] {}: outputs are set to the variant \"{v}\", which the project does not have any more",
                    crate::tab_name(&d.path)
                ));
            }
        }
    }

    /// The project file has other variants now: what was built from the old ones is built again.
    fn variants_changed(&mut self) {
        if let Some(w) = self.order_pcb.as_mut() {
            w.forget_package();
        }
    }

    /// Undo Last Apply / Redo: put the bytes of the project file back.
    pub fn undo_variants(&mut self) -> bool {
        let Some(mut u) = self.variants_undo.take() else {
            return false;
        };
        let res = match std::fs::read(&u.file) {
            Ok(b) if b == u.from.0 => prj::replace_project_bytes(&u.file, &u.to.0),
            Ok(_) => Err(CHANGED.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let done = res.is_ok();
        match res {
            Ok(()) => {
                self.variant = u.to.1.clone();
                std::mem::swap(&mut u.from, &mut u.to);
                u.undone = !u.undone;
                let what = if u.undone { "undone" } else { "made again" };
                self.messages
                    .push(format!("{TITLE}: the last change was {what}"));
                self.variants_changed();
                if let Some(w) = self.variants_window.as_mut() {
                    if let Err(e) = w.read() {
                        w.problem = Some(e);
                    }
                    w.info = format!("The last change was {what}.");
                }
            }
            Err(e) => {
                self.messages.push(format!("[Error] {TITLE}: {e}"));
                if let Some(w) = self.variants_window.as_mut() {
                    w.problem = Some(e);
                }
            }
        }
        self.variants_undo = Some(u);
        done
    }

    /// The parts the 3D views leave out follow the current variant.
    pub(crate) fn refresh_left_out(&mut self) {
        let name = self.variant.as_deref();
        if let Some(p) = self.project.as_mut() {
            if p.view3d.values().any(|v| v.on) {
                p.refresh_left_out(name);
            }
        }
    }

    /// The current variant, when the project does not have it (any more): an output of it would fit every part.
    pub(crate) fn unknown_variant(&self) -> Option<String> {
        let name = self.variant.as_ref()?;
        let there = self.project.as_ref()?.variants();
        let known = there.iter().any(|v| v.name == *name);
        (!known).then(|| {
            format!("[Error] the project has no variant \"{name}\", so no file was written")
        })
    }
}
