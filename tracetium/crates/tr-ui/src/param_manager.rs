//! Tools › Parameter Manager… (QUEUE Q-410): one table of every part of the project's schematic sheets, a column per
//! parameter name. A cell is edited in place, a column is added, renamed or removed for all parts at once.
//!
//! The changes wait in the window (like in the Annotate window and the Polygon Pour Manager) until OK or Apply; then
//! every changed sheet gets ONE undo step "Parameter Manager", also a sheet that has no tab. Opening the window or
//! closing it without a change edits nothing. A parameter a part does not have is an empty cell; it comes into being
//! only when a value is typed there (or given to the whole new column).
//!
//! The rules are those of Properties › Parameters ([`crate::params_grid`]): names are compared without regard to
//! capital letters and may not be empty, a new parameter is hidden on the sheet, a locked one is read-only here (the
//! lock itself is only read). A column command leaves locked parameters as they are and says how many. The Comment is
//! a column whose name is fixed. A sheet placed several times (channels) is one document with one set of parameters,
//! so its parts are listed once. Parts of a package on the sheets (`U1A`, `U1B`) keep their own parameters and rows.
//! The Footprint of the parts is a column of its own beside the Comment: the name of the PCB model a part goes to the
//! board with, as Properties › Footprint shows it. It is neither renamed nor removed and never left empty; a parameter
//! that happens to have the name keeps its own column, "Footprint (parameter)".
//! In a KiCad project the footprint is one of the parts' fields, and only the values of existing fields can be edited:
//! the sheet writer saves nothing else of them.

mod table;

use crate::project::OpenProject;
use crate::{place, text_reason, TextLimits};
use std::collections::{BTreeMap, HashMap};
use tr_model::sch::{DocKind, SchId, SchKind, SchObject, Sheet};
use tr_model::units::Rect;

/// Undo label of the step each changed sheet gets.
pub const LABEL: &str = "Parameter Manager";
/// Why the menu item is disabled.
pub const NO_SHEET: &str = "Open a project with a schematic sheet first.";
/// Why a KiCad project only gets its values edited: the sheet writer keeps the set of fields and their names.
const KICAD_FIELDS: &str =
    "In a KiCad sheet only the values of existing fields can be saved yet, not new, renamed or removed fields.";
/// The parameter whose name the program itself uses: its column is neither renamed nor removed.
const COMMENT: &str = "Comment";
/// The column of the parts' PCB models.
const FOOTPRINT: &str = "Footprint";

/// One parameter of a part as the sheet holds it.
#[derive(Debug, Clone, PartialEq)]
struct Param {
    id: SchId,
    name: String,
    text: String,
    locked: bool,
}

/// One part.
#[derive(Debug, Clone)]
pub struct Row {
    /// Index into [`ParamManager::docs`].
    doc: usize,
    part: SchId,
    /// The designator as drawn (`U1A`).
    pub designator: String,
    /// The part's library reference.
    pub lib_ref: String,
    /// Column index → the part's parameters of that name (more than one only in a sheet that repeats a name).
    cells: BTreeMap<usize, Vec<Param>>,
}

/// One parameter name. Columns keep their index as long as the window is open.
#[derive(Debug, Clone)]
pub struct Column {
    /// The name as the sheets have it; None = added in the window and on no sheet yet.
    in_sheets: Option<String>,
    /// The name the column has in the window.
    pub name: String,
    /// Remove Column: OK / Apply removes the parameter from every part.
    pub removed: bool,
    /// No sheet has the name any more (an undo elsewhere): not shown.
    gone: bool,
    /// The parts' PCB models instead of a parameter.
    footprint: bool,
    width: f32,
}

impl Column {
    fn new(name: &str, in_sheets: bool) -> Column {
        Column {
            in_sheets: in_sheets.then(|| name.to_string()),
            name: name.to_string(),
            removed: false,
            gone: false,
            footprint: false,
            width: table::PARAM_WIDTH,
        }
    }
    fn renamed(&self) -> bool {
        self.in_sheets.as_ref().is_some_and(|n| *n != self.name)
    }
    /// Is `name` the name of this column – in the window or still on the sheets?
    fn is(&self, name: &str) -> bool {
        !self.gone
            && (self.name.eq_ignore_ascii_case(name)
                || self
                    .in_sheets
                    .as_ref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name)))
    }
    /// The column is neither renamed nor removed.
    fn fixed(&self) -> bool {
        self.footprint || self.is_comment()
    }
    fn is_comment(&self) -> bool {
        self.in_sheets
            .as_ref()
            .is_some_and(|n| n.eq_ignore_ascii_case(COMMENT))
    }
}

/// What a cell shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell<'a> {
    /// The value in the window; None = the part does not have the parameter.
    pub text: Option<&'a str>,
    /// The value waits for OK / Apply.
    pub changed: bool,
    /// Why the cell cannot be edited.
    pub read_only: Option<&'static str>,
    /// Parameters of this name on the part.
    pub count: usize,
}

/// What a click on a column head sorts by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Designator,
    LibRef,
    Sheet,
    Param(usize),
}

/// The cell that is being typed in.
#[derive(Debug, Clone)]
struct Editing {
    row: usize,
    col: usize,
    text: String,
    /// Give the field the keyboard and scroll it into view (once).
    start: bool,
}

/// The form under the filter: Add Column… / Rename Column….
#[derive(Debug, Clone)]
struct ColumnForm {
    /// Column to rename; None = a new one.
    rename: Option<usize>,
    name: String,
    /// Add: the value every part gets (empty = none, the cells are filled one by one).
    value: String,
    start: bool,
}

/// Result of [`ParamManager::apply`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Parameters added, changed, renamed or removed.
    pub parameters: usize,
    /// Parts that got another footprint.
    pub footprints: usize,
    /// Changed sheets.
    pub sheets: Vec<String>,
    /// Locked parameters a column command left as they are.
    pub locked: usize,
}

/// The open Parameter Manager.
#[derive(Debug, Clone, Default)]
pub struct ParamManager {
    docs: Vec<String>,
    /// A KiCad project ([`KICAD_FIELDS`]).
    kicad: bool,
    /// The sheets the rows were read from with their revision (None = the sheet could not be read).
    read: Vec<(usize, Option<u64>)>,
    errors: Vec<String>,
    rows: Vec<Row>,
    columns: Vec<Column>,
    /// (document, part, column) → the value typed in the window.
    values: BTreeMap<(usize, SchId, usize), String>,
    filter: String,
    sort: (SortBy, bool),
    /// Shown rows in their order; None = to be made again.
    view: Option<Vec<usize>>,
    editing: Option<Editing>,
    form: Option<ColumnForm>,
    /// Widths of the columns Designator, Library Reference and Sheet.
    head_widths: [f32; 3],
    /// Closed with changes waiting: ask.
    ask_discard: bool,
    /// What the last command did.
    info: String,
    /// The value typed last cannot be stored: why. The next typing ends it.
    refused: Option<String>,
    /// The window stayed open once to show `refused`; the next OK / × closes it.
    refusal_shown: bool,
}

pub(crate) fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn is_parameter(o: &SchObject) -> bool {
    o.kind == SchKind::Parameter && !o.deleted
}

impl ParamManager {
    /// The table of `p`'s schematic sheets (loads the ones that are not loaded yet, changes none).
    pub fn new(p: &mut OpenProject) -> ParamManager {
        let mut m = ParamManager {
            kicad: p.is_kicad(),
            head_widths: table::HEAD_WIDTHS,
            ..Default::default()
        };
        if !m.kicad {
            m.columns.push(Column {
                footprint: true,
                ..Column::new(FOOTPRINT, true)
            });
        }
        m.refresh(p);
        m
    }

    /// Read the sheets again when one was edited (or added, removed) since the last time. The changes waiting in the
    /// window stay, except those of parts that are gone.
    pub fn refresh(&mut self, p: &mut OpenProject) {
        let docs: Vec<String> = p
            .project
            .documents
            .iter()
            .filter(|d| d.kind == DocKind::Schematic)
            .map(|d| d.path.clone())
            .collect();
        let mut read: Vec<(usize, Option<u64>)> = Vec::new();
        let mut errors = Vec::new();
        for d in docs {
            let i = match self.docs.iter().position(|x| *x == d) {
                Some(i) => i,
                None => {
                    self.docs.push(d.clone());
                    self.docs.len() - 1
                }
            };
            if read.iter().any(|(k, _)| *k == i) {
                continue; // the project lists the document twice
            }
            if let Err(e) = p.load(&d) {
                errors.push(e);
            }
            read.push((i, p.editor(&d).map(|e| e.revision)));
        }
        if read == self.read {
            return;
        }
        self.read = read;
        self.errors = errors;
        self.rows.clear();
        self.view = None;
        let mut index: HashMap<String, usize> = HashMap::new();
        for (i, c) in self
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.footprint)
        {
            let n = c.in_sheets.as_ref().unwrap_or(&c.name);
            index.insert(n.to_ascii_lowercase(), i);
        }
        for (d, _) in self.read.clone() {
            if let Some(ed) = p.editor(&self.docs[d]) {
                self.read_sheet(d, &ed.sheet, &mut index);
            }
        }
        self.settle();
    }

    /// Add the parts of a sheet to the rows, their parameter names to the columns.
    fn read_sheet(&mut self, doc: usize, sheet: &Sheet, index: &mut HashMap<String, usize>) {
        let first = self.rows.len();
        let mut row_of: HashMap<SchId, usize> = HashMap::new();
        for c in sheet.of_kind(SchKind::Component) {
            row_of.insert(c.id, self.rows.len());
            self.rows.push(Row {
                doc,
                part: c.id,
                designator: String::new(),
                lib_ref: c.name.clone(),
                cells: BTreeMap::new(),
            });
        }
        for o in sheet.live() {
            let Some(row) = o.owner.and_then(|w| row_of.get(&w)).copied() else {
                continue;
            };
            if o.kind == SchKind::Designator {
                self.rows[row].designator = sheet.designator_shown(o).into_owned();
            }
            if !is_parameter(o) {
                continue;
            }
            let col = *index.entry(o.name.to_ascii_lowercase()).or_insert_with(|| {
                self.columns.push(Column::new(&o.name, true));
                self.columns.len() - 1
            });
            self.rows[row].cells.entry(col).or_default().push(Param {
                id: o.id,
                name: o.name.clone(),
                text: o.text.clone(),
                locked: o.lock_closed(),
            });
        }
        let footprint = self.columns.iter().position(|c| c.footprint);
        for r in &mut self.rows[first..] {
            let model = place::current_footprint(sheet, r.part);
            if let (Some(col), Some((id, text))) = (footprint, model) {
                let name = FOOTPRINT.to_string();
                let locked = false;
                r.cells.insert(
                    col,
                    vec![Param {
                        id,
                        name,
                        text,
                        locked,
                    }],
                );
            }
            if r.designator.is_empty() {
                r.designator = "(no designator)".into();
            }
        }
    }

    /// Bring the columns and the waiting changes in line with the rows just read.
    fn settle(&mut self) {
        let mut used = vec![false; self.columns.len()];
        for r in &self.rows {
            for k in r.cells.keys() {
                used[*k] = true;
            }
        }
        let mut lost = 0;
        for (c, used) in self.columns.iter_mut().zip(used) {
            if c.footprint {
                // stays, also while no part has one
            } else if used {
                // a name added in the window that a sheet has now
                c.in_sheets.get_or_insert_with(|| c.name.clone());
                c.gone = false;
            } else if let Some(n) = c.in_sheets.take() {
                // back to a column of the window when values wait for it
                lost += usize::from(c.removed || n != c.name);
                (c.name, c.removed) = (n, false);
                c.gone = true;
            }
        }
        // a renamed column whose new name appeared on a sheet meanwhile
        for i in 0..self.columns.len() {
            let c = &self.columns[i];
            let taken = |(k, o): (usize, &Column)| k != i && o.is(&c.name);
            if c.renamed() && self.columns.iter().enumerate().any(taken) {
                let c = &mut self.columns[i];
                c.name = c.in_sheets.clone().unwrap_or_default();
                lost += 1;
            }
        }
        let rows: HashMap<(usize, SchId), usize> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.doc, r.part), i))
            .collect();
        for ((doc, part, col), text) in std::mem::take(&mut self.values) {
            match rows.get(&(doc, part)) {
                Some(row) => {
                    self.columns[col].gone = false;
                    // read-only by now (locked in Properties)
                    lost += usize::from(!self.set_value(*row, col, &text));
                }
                None => lost += 1,
            }
        }
        // the row numbers changed
        self.editing = None;
        if lost > 0 {
            self.info = format!(
                "The sheets were edited meanwhile: {} no longer possible",
                plural(lost, "change")
            );
        }
        if let (SortBy::Param(c), _) = self.sort {
            if self.columns[c].gone {
                self.sort = Default::default();
            }
        }
    }

    /// The parts, in sheet order.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The shown columns with their index: the Footprint, the Comment, then the others by name, the ones added in the
    /// window last.
    pub fn columns(&self) -> Vec<(usize, &Column)> {
        let mut v: Vec<(usize, &Column)> = self
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.gone)
            .collect();
        v.sort_by_key(|(i, c)| match &c.in_sheets {
            Some(_) if c.footprint => (0, String::new(), *i),
            Some(_) if c.is_comment() => (1, String::new(), *i),
            Some(n) => (2, n.to_lowercase(), *i),
            None => (3, String::new(), *i),
        });
        v
    }

    /// Index of the shown column `name`.
    pub fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.is(name))
    }

    /// The head of a column. A parameter named like the column of the footprints says that it is one.
    fn title(&self, col: usize) -> String {
        let c = &self.columns[col];
        let double = !c.footprint && !self.kicad && c.name.eq_ignore_ascii_case(FOOTPRINT);
        if double {
            format!("{} (parameter)", c.name)
        } else {
            c.name.clone()
        }
    }

    /// The document of a row.
    pub fn row_doc(&self, row: usize) -> &str {
        &self.docs[self.rows[row].doc]
    }

    /// What the cell shows.
    pub fn cell(&self, row: usize, col: usize) -> Cell<'_> {
        let r = &self.rows[row];
        let params = r.cells.get(&col).map(Vec::as_slice).unwrap_or_default();
        let typed = self.values.get(&(r.doc, r.part, col));
        let first = params.first();
        Cell {
            text: typed.or(first.map(|p| &p.text)).map(String::as_str),
            changed: typed.is_some(),
            read_only: if self.columns[col].removed {
                Some("The column is being removed – Restore Column in its menu keeps it")
            } else if first.is_some_and(|p| p.locked) {
                Some("Locked – unlock the parameter in Properties to edit the value")
            } else if first.is_none() && self.columns[col].is_comment() {
                Some("This part has no Comment")
            } else if first.is_none() && self.kicad {
                Some(KICAD_FIELDS)
            } else {
                None
            },
            count: params.len(),
        }
    }

    /// Type `text` into a cell. A part without the parameter gets it unless `text` is empty; the value the sheet has
    /// ends the change. False when the cell is read-only.
    pub fn set_value(&mut self, row: usize, col: usize, text: &str) -> bool {
        if self.cell(row, col).read_only.is_some() {
            return false;
        }
        let r = &self.rows[row];
        let was = r.cells.get(&col).and_then(|p| p.first()).map(|p| &p.text);
        let key = (r.doc, r.part, col);
        if was.map_or("", String::as_str) == text {
            self.values.remove(&key);
        } else {
            self.values.insert(key, text.to_string());
        }
        true
    }

    /// `name` when the column `col` (None = a new one) can have it, else why not.
    pub fn column_name(&self, col: Option<usize>, name: &str) -> Result<String, String> {
        if self.kicad {
            return Err(KICAD_FIELDS.into());
        }
        let n = text_reason(name.trim(), TextLimits::NOT_EMPTY.on_sheet())?;
        if n.eq_ignore_ascii_case(COMMENT) {
            return Err("Comment is the part's own comment – choose another name".into());
        }
        let other = self
            .columns
            .iter()
            .enumerate()
            .find(|(i, c)| Some(*i) != col && c.is(&n));
        match other {
            Some((_, c)) if c.removed => Err(format!(
                "the column {} is being removed – restore it or apply first",
                c.name
            )),
            Some((_, c)) if c.renamed() => Err(format!(
                "{} is taken by the column renamed to {} – apply first",
                n, c.name
            )),
            Some((_, c)) => Err(format!("there is a column {} already", c.name)),
            None => Ok(n),
        }
    }

    /// `Ok` when a sheet of the project can hold `text` as a value of the column `col`, else the refusal.
    fn storable(&self, col: &str, text: &str) -> Result<(), String> {
        if self.kicad {
            return Ok(());
        }
        text_reason(text, TextLimits::VALUE)
            .map(|_| ())
            .map_err(|why| format!("{col} \"{text}\" refused – {why}"))
    }

    /// `text` as the cell can take it, else the refusal. A footprint is a name: not empty (a part that has none may
    /// stay without), no spaces around it.
    fn cell_text(&self, row: usize, col: usize, text: &str) -> Result<String, String> {
        if !self.columns[col].footprint {
            let ok = self.storable(&self.columns[col].name, text);
            return ok.map(|_| text.to_string());
        }
        let limits = TextLimits {
            empty: !self.rows[row].cells.contains_key(&col),
            ..TextLimits::NAME
        };
        text_reason(text.trim(), limits)
            .map_err(|why| format!("{FOOTPRINT} \"{text}\" refused – {why}"))
    }

    /// Add Column: a parameter `name`, with a `value` on every part. An empty value leaves the cells empty.
    pub fn add_column(&mut self, name: &str, value: &str) -> Result<usize, String> {
        let name = self.column_name(None, name)?;
        self.storable(&name, value)?;
        self.columns.push(Column::new(&name, false));
        let col = self.columns.len() - 1;
        for row in 0..self.rows.len() {
            self.set_value(row, col, value);
        }
        Ok(col)
    }

    /// Rename Column: the parameter gets another name on every part that has it.
    pub fn rename_column(&mut self, col: usize, name: &str) -> Result<(), String> {
        if self.columns[col].fixed() {
            return Err("the name of the Comment is fixed".into());
        }
        self.columns[col].name = self.column_name(Some(col), name)?;
        Ok(())
    }

    /// Remove Column / Restore Column. A column that is on no sheet goes at once.
    pub fn remove_column(&mut self, col: usize, remove: bool) {
        if self.columns[col].fixed() || self.kicad {
            return;
        }
        if remove {
            self.values.retain(|(_, _, c), _| *c != col);
        }
        if self.columns[col].in_sheets.is_some() {
            self.columns[col].removed = remove;
        } else {
            self.columns[col].gone = true;
            if self.sort.0 == SortBy::Param(col) {
                self.sort = Default::default();
            }
        }
        self.view = None;
    }

    /// Changes waiting for OK / Apply: typed values, renamed columns, removed columns.
    pub fn waiting(&self) -> (usize, usize, usize) {
        let live = || self.columns.iter().filter(|c| !c.gone);
        (
            self.values.len(),
            live().filter(|c| c.renamed() && !c.removed).count(),
            live().filter(|c| c.removed).count(),
        )
    }

    /// Does anything wait for OK / Apply?
    pub fn pending(&self) -> bool {
        self.waiting() != (0, 0, 0)
    }

    /// Write the waiting changes into the sheets, one undo step per changed sheet, and read the table again.
    pub fn apply(&mut self, p: &mut OpenProject) -> Applied {
        self.refresh(p);
        let mut out = Applied::default();
        for (d, _) in self.read.clone() {
            let Some(ed) = p.editor(&self.docs[d]) else {
                continue;
            };
            let (mut changed, mut added) = (Vec::new(), Vec::new());
            for r in self.rows.iter().filter(|r| r.doc == d) {
                self.row_changes(r, &ed.sheet, &mut changed, &mut added, &mut out.locked);
            }
            out.parameters += changed.len() + added.len();
            for r in self.rows.iter().filter(|r| r.doc == d) {
                let next = (ed.sheet.objects.len() + added.len()) as u32;
                if let Some((model, new)) = self.new_footprint(r, &ed.sheet, next) {
                    out.footprints += usize::from(model.is_some() || !new.is_empty());
                    changed.extend(model);
                    added.extend(new);
                }
            }
            if changed.is_empty() && added.is_empty() {
                continue;
            }
            out.sheets.push(crate::tab_name(&self.docs[d]).to_string());
            ed.change_and_add(changed, added, LABEL);
        }
        self.values.clear();
        for c in &mut self.columns {
            if c.in_sheets.is_some() {
                // the sheets say what is there now
                (c.in_sheets, c.removed) = (Some(c.name.clone()), false);
            }
        }
        self.read.clear();
        self.refresh(p);
        out
    }

    /// What gives the part the footprint typed for it ([`place::footprint_change`]); None = none was typed.
    fn new_footprint(
        &self,
        r: &Row,
        sheet: &Sheet,
        next: u32,
    ) -> Option<(Option<SchObject>, Vec<SchObject>)> {
        let col = self.columns.iter().position(|c| c.footprint)?;
        let name = self.values.get(&(r.doc, r.part, col))?;
        Some(place::footprint_change(sheet, r.part, name, next))
    }

    /// The changed and the new parameters of one part.
    fn row_changes(
        &self,
        r: &Row,
        sheet: &Sheet,
        changed: &mut Vec<SchObject>,
        added: &mut Vec<SchObject>,
        locked: &mut usize,
    ) {
        for (col, c) in self
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.gone && !c.footprint)
        {
            let params = r.cells.get(&col).map(Vec::as_slice).unwrap_or_default();
            let typed = self.values.get(&(r.doc, r.part, col));
            for (k, prm) in params.iter().enumerate() {
                let rename = c.renamed() && prm.name != c.name;
                if prm.locked {
                    *locked += usize::from(c.removed || rename);
                    continue;
                }
                let Some(o) = sheet.get(prm.id) else {
                    continue;
                };
                let mut n = o.clone();
                if c.removed {
                    n.deleted = true;
                } else {
                    if rename {
                        place::set_parameter_name(&mut n, &c.name);
                    }
                    if let (0, Some(t)) = (k, typed) {
                        n.text = t.clone();
                    }
                }
                if n != *o {
                    changed.push(n);
                }
            }
            if let (true, Some(t), Some(part)) = (params.is_empty(), typed, sheet.get(r.part)) {
                added.push(place::new_parameter(part, &c.name, t, false));
            }
        }
    }

    /// The shown rows: those the filter leaves, sorted.
    fn view(&mut self) -> Vec<usize> {
        if let Some(v) = &self.view {
            return v.clone();
        }
        let want = self.filter.trim().to_lowercase();
        let hit = |t: &str| t.to_lowercase().contains(&want);
        let columns: Vec<usize> = self.columns().iter().map(|(i, _)| *i).collect();
        let mut v: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                want.is_empty()
                    || hit(&self.rows[i].designator)
                    || hit(&self.rows[i].lib_ref)
                    || hit(crate::tab_name(self.row_doc(i)))
                    || columns
                        .iter()
                        .any(|c| self.cell(i, *c).text.is_some_and(hit))
            })
            .collect();
        let key = |i: usize| match self.sort.0 {
            SortBy::Designator => "",
            SortBy::LibRef => self.rows[i].lib_ref.as_str(),
            SortBy::Sheet => crate::tab_name(self.row_doc(i)),
            SortBy::Param(c) => self.cell(i, c).text.unwrap_or_default(),
        };
        let natural = |a: &str, b: &str| tr_conn::natural(&a.to_lowercase(), &b.to_lowercase());
        v.sort_by(|&a, &b| {
            let o = natural(key(a), key(b))
                .then_with(|| natural(&self.rows[a].designator, &self.rows[b].designator));
            if self.sort.1 {
                o.reverse()
            } else {
                o
            }
        });
        self.view = Some(v.clone());
        v
    }

    /// Take over what is typed in the open cell.
    fn commit(&mut self) {
        let Some(e) = self.editing.take() else {
            return;
        };
        self.refused = None;
        self.refusal_shown = false;
        match self.cell_text(e.row, e.col, &e.text) {
            Ok(t) => {
                self.set_value(e.row, e.col, &t);
            }
            Err(why) => self.refused = Some(why),
        }
    }

    /// [`Self::commit`] before the window closes: false once when the value typed last was refused (pressing the
    /// button already left the cell), so the window stays and shows why.
    fn commit_to_close(&mut self) -> bool {
        self.commit();
        let stay = self.refused.is_some() && !self.refusal_shown;
        self.refusal_shown |= stay;
        !stay
    }

    /// Esc while a cell or a menu is open.
    fn leave_inner(&mut self, ctx: &egui::Context) {
        self.editing = None;
        egui::Popup::close_all(ctx);
    }

    /// Start typing in a cell (a read-only one is left alone).
    fn edit(&mut self, row: usize, col: usize) {
        self.commit();
        let c = self.cell(row, col);
        if c.read_only.is_none() {
            self.editing = Some(Editing {
                row,
                col,
                text: c.text.unwrap_or_default().to_string(),
                start: true,
            });
        }
    }

    /// What waits for OK / Apply: `2 values, 1 renamed column`.
    fn waiting_list(&self) -> String {
        let (v, r, x) = self.waiting();
        let parts: Vec<String> = [(v, "value"), (r, "renamed column"), (x, "column to remove")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, what)| match what {
                "column to remove" if n > 1 => format!("{n} columns to remove"),
                _ => plural(n, what),
            })
            .collect();
        parts.join(", ")
    }

    /// The line under the table: what waits, else what the last command did.
    fn waiting_text(&self) -> String {
        if let Some(why) = &self.refused {
            why.clone()
        } else if self.pending() {
            format!("Waiting for OK or Apply: {}", self.waiting_list())
        } else {
            self.info.clone()
        }
    }
}

/// What the window's buttons ask for.
#[derive(Default)]
struct Ask {
    apply: bool,
    close: bool,
    /// Show this row's part on its sheet.
    show: Option<usize>,
    /// Bring the first sheet to the front (a project without parts).
    open_sheet: bool,
}

impl crate::TracetiumApp {
    /// The Tools menu item.
    pub(crate) fn param_manager_menu(&mut self, ui: &mut egui::Ui) {
        let on = !self.schematic_docs().is_empty();
        let b = ui
            .add_enabled(on, egui::Button::new("Parameter Manager…"))
            .on_hover_text(
                "Every part of the project with its footprint and parameters in one table.",
            )
            .on_disabled_hover_text(NO_SHEET);
        if b.clicked() {
            self.open_param_manager();
            ui.close();
        }
    }

    /// Tools › Parameter Manager…: open the window (open already: it stays as it is).
    pub fn open_param_manager(&mut self) {
        if self.schematic_docs().is_empty() {
            self.messages.push(format!("Parameter Manager: {NO_SHEET}"));
            return;
        }
        let Some(p) = self.project.as_mut() else {
            return;
        };
        if self.param_manager.is_none() {
            self.param_manager = Some(ParamManager::new(p));
        }
    }

    /// OK / Apply: write the waiting changes; the result goes to Messages.
    pub fn apply_param_manager(&mut self) -> Applied {
        let (Some(m), Some(p)) = (self.param_manager.as_mut(), self.project.as_mut()) else {
            return Applied::default();
        };
        m.commit();
        let done = m.apply(p);
        let mut line = if done.sheets.is_empty() {
            "nothing to change".to_string()
        } else {
            let what: Vec<String> = [
                (done.parameters, "parameter"),
                (done.footprints, "footprint"),
            ]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, one)| plural(n, one))
            .collect();
            format!(
                "{} changed on {} ({})",
                what.join(" and "),
                plural(done.sheets.len(), "sheet"),
                done.sheets.join(", ")
            )
        };
        if done.locked > 0 {
            line += &format!(
                "; {} left as they are",
                plural(done.locked, "locked parameter")
            );
        }
        m.info = format!("Applied: {line}");
        self.messages.push(format!("Parameter Manager: {line}"));
        done
    }

    /// The project leaves: its Parameter Manager closes with it – another project may have sheets of the same name.
    /// Changes that waited for OK / Apply are said in Messages.
    pub(crate) fn drop_param_manager(&mut self) {
        let Some(mut m) = self.param_manager.take() else {
            return;
        };
        m.commit();
        if m.pending() {
            self.messages.push(format!(
                "Parameter Manager closed with its project, not applied: {}",
                m.waiting_list()
            ));
        }
    }

    /// The Parameter Manager window.
    pub(crate) fn param_manager_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut m) = self.param_manager.take() else {
            return;
        };
        // the project has no schematic sheet any more
        if self.schematic_docs().is_empty() {
            return;
        }
        let Some(p) = self.project.as_mut() else {
            return;
        };
        m.refresh(p);
        // Esc leaves the open cell or closes the open menu before it closes the window
        let inner = m.editing.is_some() || egui::Popup::is_any_open(ui.ctx());
        let mut ask = Ask::default();
        let mut open = true;
        let dlg = crate::dialog_window(ui.ctx(), "Parameter Manager")
            .open(&mut open)
            .collapsible(false)
            .default_width(900.0)
            .default_height(480.0)
            .default_pos(egui::pos2(140.0, 100.0))
            .show(ui.ctx(), |ui| m.window_ui(ui, &mut ask));
        let mut esc = true;
        crate::esc_closes(ui.ctx(), &dlg, &mut esc);
        if !esc && inner {
            m.leave_inner(ui.ctx());
        } else if !open || !esc {
            if !m.commit_to_close() {
                // stays open with the refusal
            } else if m.pending() {
                m.refused = None;
                m.ask_discard = true;
            } else {
                ask.close = true;
            }
        }
        let show = ask.show.map(|row| {
            let r = &m.rows[row];
            (m.docs[r.doc].clone(), r.part)
        });
        let first = m.read.first().map(|(d, _)| m.docs[*d].clone());
        self.param_manager = Some(m);
        if ask.apply {
            self.apply_param_manager();
        }
        if ask.close {
            self.param_manager = None;
        }
        if let Some((doc, part)) = show {
            self.show_part(doc, part);
        }
        if let (true, Some(d)) = (ask.open_sheet, first) {
            self.open_document(&d);
        }
    }

    /// Show a part on its sheet, selected.
    pub(crate) fn show_part(&mut self, doc: String, part: SchId) {
        let sheet = self.project.as_mut().and_then(|p| p.editor(&doc));
        let bbox: Option<Rect> = sheet.map(|e| tr_render::pick::object_box(&e.sheet, part));
        if let Some(bbox) = bbox {
            self.show_target(crate::messages::Target::Sheet {
                doc,
                objects: vec![part],
                bbox,
            });
        }
    }
}
