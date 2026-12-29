//! Tools › Annotation (QUEUE Q-070, P-schematic-0012 … 0019): the Annotate window, Reset Schematic Designators, Reset
//! Duplicate Schematic Designators, Annotate Schematics Quietly and Force Annotate All Schematics.
//!
//! The Annotate window works on a copy of the project's parts ([`AnnotateDialog`]): the left side is the configuration
//! (Order of Processing with its preview, Process Location of, Complete Existing Packages, the Schematic Sheets To
//! Annotate grid), the right side the Proposed Change List with a designator lock and a sub-part lock per part.
//! Update Changes List / Reset All / Reset Duplicates only change the Proposed column; Accept Changes writes the
//! changed designators, sub-parts and locks into the sheets – one undo step per sheet ("Annotate Schematics") – and
//! keeps the configuration for Annotate Quietly and the reset commands. The configuration is stored in the project
//! file when the window closes (Q-073, [`settings_to_project`]). Accept Changes (Create ECO) opens the Engineering
//! Change Order window of the annotation ([`AnnotateEco`], Q-073): one "Annotate Component" row per changed part with
//! its Enable box; Validate Changes checks that every enabled part is still as the Annotate window saw it; Execute
//! Changes validates and writes the rows that passed (one undo step per sheet).
//! The numbering itself is `tr_edit::annotate`.

use std::collections::BTreeSet;
use tr_edit::annotate::{
    self as an, AnnotPart, Change, LocationOf, MatchParam, Order, Packages, PartLock, Scope,
};
use tr_model::sch::part_suffix;

/// The annotation settings stored in a PrjPcb text (Q-073), over `base` (a key the file lacks keeps `base`'s value):
/// `[Annotate]` `SortOrder` (index of the Order of Processing list – the mapping beyond the corpus value 3 is
/// UNVERIFIED), `SortLocation` (0 = Designator, 1 = Part – UNVERIFIED), `ReplaceSubparts` (0 = replace, 1 = keep –
/// polarity UNVERIFIED; the corpus only has 0), `MatchParameterN` / `MatchStrictlyN` (the enabled matching
/// parameters); per `[DocumentN]` of a schematic `AnnotationEnabled`, `AnnotateOrder` (0-based), `AnnotateStartValue`
/// with `AnnotationIndexControlEnabled`, `AnnotateSuffix`, `AnnotateScope` (only `All` is known). Complete Existing
/// Packages has no known key (session only).
pub fn settings_from_project(text: &str, docs: &[String], base: &an::Settings) -> an::Settings {
    let mut s = base.clone();
    let k = tr_io_refeda::project::section_keys(text, "Annotate");
    let get = |name: &str| {
        k.iter()
            .find(|(a, _)| a.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    };
    if let Some(o) = get("SortOrder")
        .and_then(|v| v.parse::<usize>().ok())
        .and_then(|i| Order::ALL.get(i))
    {
        s.order = *o;
    }
    match get("SortLocation") {
        Some("0") => s.location = LocationOf::Designator,
        Some("1") => s.location = LocationOf::Part,
        _ => {}
    }
    match get("ReplaceSubparts") {
        Some("0") => s.replace_sub_parts = true,
        Some("1") => s.replace_sub_parts = false,
        _ => {}
    }
    let mut m = Vec::new();
    for n in 1.. {
        let Some(name) = get(&format!("MatchParameter{n}")) else {
            break;
        };
        let strict = get(&format!("MatchStrictly{n}")) == Some("1");
        m.push(MatchParam {
            name: name.to_string(),
            strict,
        });
    }
    if get("MatchParameter1").is_some() || k.iter().any(|(a, _)| a.starts_with("MatchStrictly")) {
        s.matching = m;
    }
    let mut rows = s.rows_for(docs);
    for r in rows.iter_mut() {
        let Some(sec) = tr_io_refeda::project::document_section(text, &r.doc) else {
            continue;
        };
        let d = tr_io_refeda::project::section_keys(text, &sec);
        let g = |name: &str| {
            d.iter()
                .find(|(a, _)| a.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.trim().to_string())
        };
        if let Some(v) = g("AnnotationEnabled") {
            r.include = v == "1";
        }
        if let Some(n) = g("AnnotateOrder")
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|n| *n >= 0)
        {
            r.order = n as u32 + 1;
        }
        let start = g("AnnotateStartValue")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1)
            .max(1);
        if let Some(v) = g("AnnotationIndexControlEnabled") {
            r.start_index = (v == "1").then_some(start);
        }
        if let Some(v) = g("AnnotateSuffix") {
            r.suffix = v;
        }
        if g("AnnotateScope").as_deref() == Some("All") {
            r.scope = Scope::All;
        }
    }
    s.sheets = rows;
    s
}

/// `text` with the annotation settings written into it (keys of [`settings_from_project`]); a sheet row whose document
/// is not in the project is skipped, a scope other than All leaves `AnnotateScope` as it is (its stored name is
/// unknown).
pub fn settings_to_project(text: &str, s: &an::Settings) -> String {
    use tr_io_refeda::project::{document_section, edit_section, section_keys};
    let order = Order::ALL.iter().position(|o| *o == s.order).unwrap_or(0);
    let mut set: Vec<(String, String)> = vec![
        ("SortOrder".into(), order.to_string()),
        (
            "SortLocation".into(),
            if s.location == LocationOf::Part {
                "1"
            } else {
                "0"
            }
            .into(),
        ),
        (
            "ReplaceSubparts".into(),
            if s.replace_sub_parts { "0" } else { "1" }.into(),
        ),
    ];
    for (i, m) in s.matching.iter().enumerate() {
        set.push((format!("MatchParameter{}", i + 1), m.name.clone()));
        set.push((
            format!("MatchStrictly{}", i + 1),
            if m.strict { "1" } else { "0" }.into(),
        ));
    }
    let is_match = |k: &str| {
        let low = k.to_ascii_lowercase();
        low.starts_with("matchparameter") || low.starts_with("matchstrictly")
    };
    let mut t = edit_section(text, "Annotate", &is_match, &set);
    for r in &s.sheets {
        let Some(sec) = document_section(&t, &r.doc) else {
            continue;
        };
        let old = section_keys(&t, &sec);
        let stored_start = old
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("AnnotateStartValue"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| "1".into());
        let mut d: Vec<(String, String)> = vec![
            (
                "AnnotationEnabled".into(),
                if r.include { "1" } else { "0" }.into(),
            ),
            (
                "AnnotateStartValue".into(),
                r.start_index.map(|n| n.to_string()).unwrap_or(stored_start),
            ),
            (
                "AnnotationIndexControlEnabled".into(),
                if r.start_index.is_some() { "1" } else { "0" }.into(),
            ),
            ("AnnotateSuffix".into(), r.suffix.clone()),
        ];
        if r.scope == Scope::All {
            d.push(("AnnotateScope".into(), "All".into()));
        }
        d.push(("AnnotateOrder".into(), (r.order.max(1) - 1).to_string()));
        t = edit_section(&t, &sec, &|_| false, &d);
    }
    t
}

/// Every name the Matching Options list offers: the enabled ones in their order, then Library Reference and the
/// parameters of the project's parts (alphabetical).
pub fn matching_names(settings: &an::Settings, parts: &[AnnotPart]) -> Vec<String> {
    let mut out: Vec<String> = settings.matching.iter().map(|m| m.name.clone()).collect();
    let mut rest: BTreeSet<String> = parts
        .iter()
        .flat_map(|p| p.params.iter().map(|(n, _)| n.clone()))
        .collect();
    rest.insert(an::LIBRARY_REFERENCE.to_string());
    for n in rest {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&n)) {
            out.push(n);
        }
    }
    out
}

/// A command of the Matching Options list's context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchCmd {
    EnableSelected,
    DisableSelected,
    EnableAll,
    DisableAll,
    StrictOnSelected,
    StrictOffSelected,
    StrictOnAll,
    StrictOffAll,
}

/// Apply a Matching Options command to `matching` (`names` = the whole list, `sel` = the selected names). A parameter
/// made strict is enabled too.
pub fn match_cmd(
    matching: &mut Vec<MatchParam>,
    names: &[String],
    sel: &BTreeSet<String>,
    cmd: MatchCmd,
) {
    let picked: Vec<&String> = match cmd {
        MatchCmd::EnableAll
        | MatchCmd::DisableAll
        | MatchCmd::StrictOnAll
        | MatchCmd::StrictOffAll => names.iter().collect(),
        _ => names.iter().filter(|n| sel.contains(*n)).collect(),
    };
    for n in picked {
        let at = matching.iter().position(|m| m.name.eq_ignore_ascii_case(n));
        match (cmd, at) {
            (MatchCmd::EnableSelected | MatchCmd::EnableAll, None) => matching.push(MatchParam {
                name: n.clone(),
                strict: false,
            }),
            (MatchCmd::DisableSelected | MatchCmd::DisableAll, Some(i)) => {
                matching.remove(i);
            }
            (MatchCmd::StrictOnSelected | MatchCmd::StrictOnAll, None) => {
                matching.push(MatchParam {
                    name: n.clone(),
                    strict: true,
                })
            }
            (MatchCmd::StrictOnSelected | MatchCmd::StrictOnAll, Some(i)) => {
                matching[i].strict = true
            }
            (MatchCmd::StrictOffSelected | MatchCmd::StrictOffAll, Some(i)) => {
                matching[i].strict = false
            }
            _ => {}
        }
    }
}

/// A selection command of the Proposed Change List (context menu › Selection, Ctrl/Shift click).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListCmd {
    SelectAll,
    SelectAllWithQuestion,
    DeselectAll,
    Invert,
    LockSelected,
    UnlockSelected,
    LockAll,
    UnlockAll,
    PartLockSelected,
    PartUnlockSelected,
    PartLockAll,
    PartUnlockAll,
}

/// Sort of the Proposed Change List (the lock column headers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSort {
    /// Sheet order, then the order of processing.
    Processing,
    /// Changeable parts first.
    ChangeableFirst,
    /// Locked parts first.
    LockedFirst,
}

/// State of the open Annotate window.
#[derive(Debug, Clone)]
pub struct AnnotateDialog {
    pub settings: an::Settings,
    /// Schematic documents of the project (project order); `settings.sheets` has one row per document, same order.
    pub docs: Vec<String>,
    pub parts: Vec<AnnotPart>,
    /// Designators / sub-parts as they are in the sheets.
    pub original: Vec<Change>,
    /// The Proposed column.
    pub proposed: Vec<Change>,
    /// The state before the last Update / Reset (for "changes since the previous state").
    pub previous: Vec<Change>,
    pub sort: ListSort,
    /// Result line of the last Update / Reset.
    pub info: Option<String>,
    /// Selected rows of the Proposed Change List (part indices) and the Shift anchor (Q-073).
    pub sel: BTreeSet<usize>,
    pub anchor: Option<usize>,
    /// Selected names of the Matching Options list.
    pub match_sel: BTreeSet<String>,
}

impl AnnotateDialog {
    /// Number of parts whose Proposed value differs from the sheets (designator, sub-part or a lock).
    pub fn pending(&self, original_locks: &[(bool, bool)]) -> usize {
        (0..self.parts.len())
            .filter(|&i| {
                self.proposed[i] != self.original[i]
                    || (self.parts[i].designator_locked, self.parts[i].part_locked)
                        != original_locks[i]
            })
            .count()
    }
    fn differ(a: &[Change], b: &[Change]) -> usize {
        a.iter().zip(b).filter(|(x, y)| x != y).count()
    }
    /// The Proposed column changed (Update / Reset): keep the previous state and write the result line.
    fn proposed_now(&mut self, what: &str, new: Vec<Change>) {
        self.previous = std::mem::replace(&mut self.proposed, new);
        self.info = Some(format!(
            "{what}: {} changes since the previous state, {} since the original state",
            Self::differ(&self.proposed, &self.previous),
            Self::differ(&self.proposed, &self.original)
        ));
    }
    pub fn update_changes(&mut self) {
        let new = an::propose(
            &self.parts,
            &self.proposed,
            &self.settings,
            &self.settings.sheets,
        );
        self.proposed_now("Update Changes List", new);
    }
    pub fn reset_all(&mut self) {
        let new = an::reset(&self.parts, &self.proposed, &self.settings.sheets);
        self.proposed_now("Reset All", new);
    }
    pub fn reset_duplicates(&mut self) {
        let new = an::reset_duplicates(
            &self.parts,
            &self.proposed,
            &self.settings,
            &self.settings.sheets,
        );
        self.proposed_now("Reset Duplicates", new);
    }
    /// A click on row `i` of the Proposed Change List: plain = only it, Ctrl = toggle it, Shift = the range from the
    /// anchor in the shown order (Q-073).
    pub fn click_row(&mut self, i: usize, ctrl: bool, shift: bool) {
        let rows = self.rows();
        match (shift, self.anchor) {
            (true, Some(a)) => {
                let (pa, pi) = (
                    rows.iter().position(|r| *r == a).unwrap_or(0),
                    rows.iter().position(|r| *r == i).unwrap_or(0),
                );
                let (lo, hi) = (pa.min(pi), pa.max(pi));
                if !ctrl {
                    self.sel.clear();
                }
                self.sel.extend(rows[lo..=hi].iter().copied());
            }
            _ if ctrl => {
                if !self.sel.remove(&i) {
                    self.sel.insert(i);
                }
                self.anchor = Some(i);
            }
            _ => {
                self.sel = BTreeSet::from([i]);
                self.anchor = Some(i);
            }
        }
    }
    /// Run a context-menu command of the Proposed Change List.
    pub fn list_cmd(&mut self, cmd: ListCmd) {
        let n = self.parts.len();
        let sel = self.sel.clone();
        let multi = |p: &AnnotPart| p.parts > 1;
        match cmd {
            ListCmd::SelectAll => self.sel = (0..n).collect(),
            ListCmd::SelectAllWithQuestion => {
                self.sel = (0..n)
                    .filter(|&i| an::unannotated(&self.original[i].designator))
                    .collect()
            }
            ListCmd::DeselectAll => self.sel.clear(),
            ListCmd::Invert => self.sel = (0..n).filter(|i| !sel.contains(i)).collect(),
            ListCmd::LockSelected | ListCmd::UnlockSelected => {
                for i in sel {
                    self.parts[i].designator_locked = cmd == ListCmd::LockSelected;
                }
            }
            ListCmd::LockAll | ListCmd::UnlockAll => self
                .parts
                .iter_mut()
                .for_each(|p| p.designator_locked = cmd == ListCmd::LockAll),
            ListCmd::PartLockSelected | ListCmd::PartUnlockSelected => {
                for i in sel {
                    if multi(&self.parts[i]) {
                        self.parts[i].part_locked = cmd == ListCmd::PartLockSelected;
                    }
                }
            }
            ListCmd::PartLockAll | ListCmd::PartUnlockAll => self
                .parts
                .iter_mut()
                .filter(|p| multi(p))
                .for_each(|p| p.part_locked = cmd == ListCmd::PartLockAll),
        }
    }
    /// Rows of the Proposed Change List in the chosen sort.
    pub fn rows(&self) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..self.parts.len()).collect();
        let order = self.settings.order;
        let sheets = &self.settings.sheets;
        let key = |i: usize| {
            let p = &self.parts[i];
            let so = sheets.get(p.sheet).map(|s| s.order).unwrap_or(u32::MAX);
            let q = |v: i64| (v as f64 / tr_model::units::mil(10.0) as f64).round() as i64;
            let (x, y) = (q(p.at.x), q(p.at.y));
            let pos = match order {
                Order::UpThenAcross => (x, y),
                Order::DownThenAcross => (x, -y),
                Order::AcrossThenUp => (y, x),
                Order::AcrossThenDown => (-y, x),
            };
            (so, p.sheet, pos, p.component)
        };
        idx.sort_by_key(|&i| key(i));
        match self.sort {
            ListSort::Processing => {}
            ListSort::ChangeableFirst => idx.sort_by_key(|&i| self.parts[i].designator_locked),
            ListSort::LockedFirst => idx.sort_by_key(|&i| !self.parts[i].designator_locked),
        }
        idx
    }
    fn summary(&self) -> String {
        let included = self.settings.sheets.iter().filter(|s| s.include).count();
        let open = self
            .proposed
            .iter()
            .filter(|c| an::unannotated(&c.designator))
            .count();
        let packing = match self.settings.packages {
            Packages::None => "multi-part parts are not packed".to_string(),
            Packages::PerSheet => "multi-part parts are packed per sheet".to_string(),
            Packages::WholeProject => {
                "multi-part parts are packed across the whole project".to_string()
            }
        };
        let matching = if self.settings.matching.is_empty() {
            "no matching parameters".to_string()
        } else {
            let names: Vec<String> = self
                .settings
                .matching
                .iter()
                .map(|m| {
                    if m.strict {
                        format!("{} (strictly)", m.name)
                    } else {
                        m.name.clone()
                    }
                })
                .collect();
            format!("matching {}", names.join(", "))
        };
        let subs = if self.settings.replace_sub_parts {
            ""
        } else {
            "; sub-parts are kept"
        };
        format!(
            "{included} of {} schematic sheets will be annotated; {} parts, {open} not annotated; {packing} \
             ({matching}){subs}.",
            self.settings.sheets.len(),
            self.parts.len()
        )
    }
}

/// One row of the annotation's Engineering Change Order (an "Annotate Component" modification).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotEcoRow {
    /// Index into [`AnnotateEco::parts`].
    pub part: usize,
    pub enabled: bool,
    pub check: Option<Result<(), String>>,
    pub done: Option<Result<(), String>>,
}

/// The Engineering Change Order window of Accept Changes (Q-073, P-schematic-0017).
#[derive(Debug, Clone)]
pub struct AnnotateEco {
    pub docs: Vec<String>,
    pub parts: Vec<AnnotPart>,
    /// What the Annotate window saw in the sheets (designator, sub-part, locks) – Validate compares with it.
    pub original: Vec<(Change, (bool, bool))>,
    pub proposed: Vec<Change>,
    pub rows: Vec<AnnotEcoRow>,
    pub executed: bool,
    pub info: Option<String>,
}

/// The Sub columns: the plain part number whatever the suffix style (measured, Q-305); empty for a one-part symbol.
fn sub_text(parts: i32, part: i32) -> String {
    if parts > 1 {
        part.to_string()
    } else {
        String::new()
    }
}

impl AnnotateEco {
    /// The rows: every part whose designator, sub-part or a lock changes.
    pub fn new(
        docs: Vec<String>,
        parts: Vec<AnnotPart>,
        original: Vec<(Change, (bool, bool))>,
        proposed: Vec<Change>,
    ) -> AnnotateEco {
        let rows = (0..parts.len())
            .filter(|&i| {
                proposed[i] != original[i].0
                    || (parts[i].designator_locked, parts[i].part_locked) != original[i].1
            })
            .map(|part| AnnotEcoRow {
                part,
                enabled: true,
                check: None,
                done: None,
            })
            .collect();
        AnnotateEco {
            docs,
            parts,
            original,
            proposed,
            rows,
            executed: false,
            info: None,
        }
    }
    /// The Affected Object column: `R? -> R1`, sub-parts shown for multi-part parts, lock changes named.
    pub fn object(&self, r: &AnnotEcoRow) -> String {
        let p = &self.parts[r.part];
        let show = |c: &Change| {
            if p.parts > 1 {
                format!("{}{}", c.designator, part_suffix(c.part))
            } else {
                c.designator.clone()
            }
        };
        let (o, (dl, pl)) = &self.original[r.part];
        let n = &self.proposed[r.part];
        let mut t = if o != n {
            format!("{} -> {}", show(o), show(n))
        } else {
            show(n)
        };
        let lock = |was: bool, now: bool, what: &str| match (was, now) {
            (false, true) => format!(", lock {what}"),
            (true, false) => format!(", unlock {what}"),
            _ => String::new(),
        };
        t.push_str(&lock(*dl, p.designator_locked, "designator"));
        t.push_str(&lock(*pl, p.part_locked, "sub-part"));
        t
    }
    /// (rows, enabled, checked ok, executed ok).
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        let en = self.rows.iter().filter(|r| r.enabled).count();
        let ok = self
            .rows
            .iter()
            .filter(|r| matches!(r.check, Some(Ok(()))))
            .count();
        let done = self
            .rows
            .iter()
            .filter(|r| matches!(r.done, Some(Ok(()))))
            .count();
        (self.rows.len(), en, ok, done)
    }
}

/// A command of Tools › Annotation waiting for its confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmKind {
    Reset,
    ResetDuplicates,
    Force,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotateConfirm {
    pub kind: ConfirmKind,
    /// Designators the command resets.
    pub count: usize,
}

/// Small picture of the order of processing: a 3 × 3 grid of parts and the path through them.
fn order_preview(ui: &mut egui::Ui, order: Order) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(110.0, 80.0), egui::Sense::hover());
    let p = ui.painter_at(r);
    let vis = ui.visuals();
    p.rect_stroke(
        r,
        2.0,
        vis.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let at = |c: usize, row: usize| {
        // row 0 = bottom
        egui::pos2(
            r.left() + 22.0 + c as f32 * 33.0,
            r.bottom() - 16.0 - row as f32 * 24.0,
        )
    };
    let mut path = Vec::new();
    for a in 0..3 {
        for b in 0..3 {
            let (c, row) = match order {
                Order::UpThenAcross => (a, b),
                Order::DownThenAcross => (a, 2 - b),
                Order::AcrossThenUp => (b, a),
                Order::AcrossThenDown => (b, 2 - a),
            };
            path.push(at(c, row));
        }
    }
    let stroke = egui::Stroke::new(1.5, vis.selection.bg_fill);
    for w in path.windows(2) {
        p.line_segment([w[0], w[1]], stroke);
    }
    for (n, q) in path.iter().enumerate() {
        p.circle_filled(*q, 7.0, vis.widgets.inactive.bg_fill);
        p.text(
            *q,
            egui::Align2::CENTER_CENTER,
            (n + 1).to_string(),
            egui::FontId::proportional(9.0),
            vis.text_color(),
        );
    }
}

enum Choice {
    None,
    Close,
    Accept,
}

/// What the last button did, on one line that is there from the start: the buttons below it stay where they are when
/// the first text comes (a second click on the same place must not hit another button).
fn info_line(ui: &mut egui::Ui, text: Option<&str>) {
    match text {
        Some(t) => {
            ui.add(egui::Label::new(t).truncate()).on_hover_text(t);
        }
        None => {
            ui.label(" ");
        }
    }
}

impl crate::TracetiumApp {
    /// Schematic documents of the open project, in project order.
    pub fn schematic_docs(&self) -> Vec<String> {
        self.project
            .as_ref()
            .map(|p| {
                p.project
                    .documents
                    .iter()
                    .filter(|d| d.kind == tr_model::sch::DocKind::Schematic)
                    .map(|d| d.path.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The parts of every schematic document (loads the sheets); `docs[i]` is sheet index `i` of the parts.
    pub fn annotate_parts(&mut self, docs: &[String], loc: LocationOf) -> Vec<AnnotPart> {
        let Some(p) = self.project.as_mut() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, d) in docs.iter().enumerate() {
            let sel = p.selection.get(d).cloned().unwrap_or_default();
            match p.load(d) {
                Ok(sh) => out.extend(an::collect(sh, i, loc, &sel)),
                Err(e) => self.messages.push(format!("[Error] Annotate: {e}")),
            }
        }
        out
    }

    /// Tools › Annotation › Annotate Schematics….
    pub fn open_annotate(&mut self) {
        let docs = self.schematic_docs();
        if docs.is_empty() {
            return;
        }
        let mut settings = self.annotate_settings.clone();
        settings.sheets = settings.rows_for(&docs);
        // the configuration stored in the project file wins over the session's (Q-073)
        if let Some(text) = self.annotate_project_text() {
            settings = settings_from_project(&text, &docs, &settings);
        }
        let parts = self.annotate_parts(&docs, settings.location);
        let original = an::current(&parts);
        self.raise_window("Annotate");
        self.annotate = Some(AnnotateDialog {
            settings,
            docs,
            parts,
            proposed: original.clone(),
            previous: original.clone(),
            original,
            sort: ListSort::Processing,
            info: None,
            sel: BTreeSet::new(),
            anchor: None,
            match_sel: BTreeSet::new(),
        });
    }

    /// The text of the open project's PrjPcb file (`None` for another project kind or when it cannot be read).
    pub(crate) fn annotate_project_text(&self) -> Option<String> {
        let f = &self.project.as_ref()?.file;
        let is_prj = f
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"));
        if !is_prj {
            return None;
        }
        let b = std::fs::read(f).ok()?;
        Some(
            String::from_utf8(b.clone()).unwrap_or_else(|_| b.iter().map(|&c| c as char).collect()),
        )
    }

    /// Store the Annotate configuration in the open PrjPcb file (Q-073); a Messages line says when it failed.
    fn annotate_store(&mut self, s: &an::Settings) {
        if self.annotate_project_text().is_none() {
            return;
        }
        let Some(f) = self.project.as_ref().map(|p| p.file.clone()) else {
            return;
        };
        let r = tr_io_refeda::project::rewrite_project_file(&f, |t| {
            let n = settings_to_project(t, s);
            Ok(n)
        });
        if let Err(e) = r {
            self.messages.push(format!(
                "[Warning] Annotate: the settings were not stored in the project – {e}"
            ));
        }
    }

    /// Write changes into the sheets (one undo step per sheet); returns `(parts changed, sheets changed)` and adds
    /// the Messages line.
    pub fn annotate_write(
        &mut self,
        what: &str,
        docs: &[String],
        parts: &[AnnotPart],
        new: &[Change],
    ) -> (usize, usize) {
        let mut changed = 0;
        let mut sheets = Vec::new();
        if let Some(p) = self.project.as_mut() {
            for (si, d) in docs.iter().enumerate() {
                let edits: Vec<an::PartEdit> = parts
                    .iter()
                    .zip(new)
                    .filter(|(pt, _)| pt.sheet == si)
                    .map(|(pt, c)| an::PartEdit {
                        component: pt.component,
                        designator_obj: pt.designator_obj,
                        designator: c.designator.clone(),
                        part: c.part,
                        designator_locked: pt.designator_locked,
                        part_locked: pt.part_locked,
                    })
                    .collect();
                if edits.is_empty() {
                    continue;
                }
                if let Some(ed) = p.editor(d) {
                    let n = an::apply(ed, &edits, "Annotate Schematics");
                    if n > 0 {
                        changed += n;
                        sheets.push(crate::tab_name(d).to_string());
                    }
                }
            }
        }
        self.messages.push(if changed == 0 {
            format!("{what}: nothing to change")
        } else {
            format!(
                "{what}: {changed} designators changed on {} sheets ({})",
                sheets.len(),
                sheets.join(", ")
            )
        });
        (changed, sheets.len())
    }

    /// Tools › Annotation › Annotate Schematics Quietly: number the unannotated parts with the last settings, no window.
    pub fn annotate_quietly(&mut self) -> usize {
        let docs = self.schematic_docs();
        let mut s = self.annotate_settings.clone();
        s.sheets = s.rows_for(&docs);
        let parts = self.annotate_parts(&docs, s.location);
        let new = an::propose(&parts, &an::current(&parts), &s, &s.sheets);
        self.annotate_write("Annotate Schematics Quietly", &docs, &parts, &new)
            .0
    }

    /// The designators a reset command would reset (for its confirmation).
    pub fn annotate_reset_count(&mut self, kind: ConfirmKind) -> usize {
        let docs = self.schematic_docs();
        let mut s = self.annotate_settings.clone();
        s.sheets = s.rows_for(&docs);
        let parts = self.annotate_parts(&docs, s.location);
        let cur = an::current(&parts);
        let new = match kind {
            ConfirmKind::ResetDuplicates => an::reset_duplicates(&parts, &cur, &s, &s.sheets),
            ConfirmKind::Reset | ConfirmKind::Force => an::reset(&parts, &cur, &s.sheets),
        };
        cur.iter().zip(&new).filter(|(a, b)| a != b).count()
    }

    /// Run a confirmed Tools › Annotation command: Reset / Reset Duplicates, or Force (= reset + quiet annotate, ONE
    /// undo step per sheet).
    pub fn annotate_run(&mut self, kind: ConfirmKind) -> usize {
        let docs = self.schematic_docs();
        let mut s = self.annotate_settings.clone();
        s.sheets = s.rows_for(&docs);
        let parts = self.annotate_parts(&docs, s.location);
        let cur = an::current(&parts);
        let (what, new) = match kind {
            ConfirmKind::Reset => (
                "Reset Schematic Designators",
                an::reset(&parts, &cur, &s.sheets),
            ),
            ConfirmKind::ResetDuplicates => (
                "Reset Duplicate Schematic Designators",
                an::reset_duplicates(&parts, &cur, &s, &s.sheets),
            ),
            ConfirmKind::Force => {
                let r = an::reset(&parts, &cur, &s.sheets);
                (
                    "Force Annotate All Schematics",
                    an::propose(&parts, &r, &s, &s.sheets),
                )
            }
        };
        self.annotate_write(what, &docs, &parts, &new).0
    }

    /// Ask before a reset / force command (the count of designators it resets).
    pub fn annotate_ask(&mut self, kind: ConfirmKind) {
        let count = self.annotate_reset_count(kind);
        self.annotate_confirm = Some(AnnotateConfirm { kind, count });
    }

    /// The Tools › Annotation sub-menu.
    pub(crate) fn annotation_menu(&mut self, ui: &mut egui::Ui) {
        let on = !self.schematic_docs().is_empty();
        let why = "The open project has no schematic document";
        ui.menu_button("Annotation", |ui| {
            if ui
                .add_enabled(on, egui::Button::new("Annotate Schematics…"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.open_annotate();
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(on, egui::Button::new("Reset Schematic Designators…"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.annotate_ask(ConfirmKind::Reset);
                ui.close();
            }
            if ui
                .add_enabled(on, egui::Button::new("Reset Duplicate Schematic Designators…"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.annotate_ask(ConfirmKind::ResetDuplicates);
                ui.close();
            }
            if ui
                .add_enabled(on, egui::Button::new("Annotate Schematics Quietly"))
                .on_disabled_hover_text(why)
                .on_hover_text("Numbers the parts ending in ? with the last Annotate settings, without the window")
                .clicked()
            {
                self.annotate_quietly();
                ui.close();
            }
            if ui
                .add_enabled(on, egui::Button::new("Force Annotate All Schematics…"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.annotate_ask(ConfirmKind::Force);
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(on, egui::Button::new("Back Annotate Schematics…"))
                .on_disabled_hover_text(why)
                .on_hover_text(
                    "Reads a WAS-IS file (old → new designators from the board) and proposes the changes in the \
                     Annotate window",
                )
                .clicked()
            {
                self.open_back_annotate();
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(on, egui::Button::new("Number Schematic Sheets…"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.open_sheet_numbering();
                ui.close();
            }
        });
    }

    /// The confirmation of Reset / Reset Duplicates / Force Annotate.
    pub(crate) fn annotate_confirm_window(&mut self, ui: &mut egui::Ui) {
        let Some(c) = self.annotate_confirm.clone() else {
            return;
        };
        let (title, text) = match c.kind {
            ConfirmKind::Reset => (
                "Reset Schematic Designators",
                format!("{} designators will be reset to their prefix and ?. Locked designators stay.", c.count),
            ),
            ConfirmKind::ResetDuplicates => (
                "Reset Duplicate Schematic Designators",
                format!(
                    "{} duplicate designators will be reset to their prefix and ? (the first of each keeps it).",
                    c.count
                ),
            ),
            ConfirmKind::Force => (
                "Force Annotate All Schematics",
                format!(
                    "{} designators will be reset and every part numbered again with the last Annotate settings.",
                    c.count
                ),
            ),
        };
        let mut open = true;
        let mut run = None;
        let dlg = crate::dialog_window(ui.ctx(), title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(text);
                ui.label("Continue?");
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        run = Some(true);
                    }
                    if ui.button("No").clicked() {
                        run = Some(false);
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    run = Some(true);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || run.is_some() {
            self.annotate_confirm = None;
        }
        if run == Some(true) {
            self.annotate_run(c.kind);
        }
    }

    /// The Annotate window.
    pub(crate) fn annotate_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.annotate.take() else {
            return;
        };
        if self.project.is_none() {
            return;
        }
        let mut open = true;
        let mut choice = Choice::None;
        let mut relocate = false;
        let original_locks: Vec<(bool, bool)> = self.annotate_original_locks(&w);
        let dlg = crate::dialog_window(ui.ctx(), "Annotate")
            .open(&mut open)
            .collapsible(false)
            .default_width(980.0)
            .default_height(560.0)
            .default_pos(egui::pos2(120.0, 90.0))
            .show(ui.ctx(), |ui| {
                ui.columns(2, |cols| {
                    let ui = &mut cols[0];
                    ui.strong("Schematic Annotation Configuration");
                    ui.label("Order of Processing");
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            for o in Order::ALL {
                                if ui.selectable_label(w.settings.order == o, o.name()).clicked() {
                                    w.settings.order = o;
                                }
                            }
                        });
                        order_preview(ui, w.settings.order);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Process Location of");
                        for (l, name) in [(LocationOf::Designator, "Designator"), (LocationOf::Part, "Part")] {
                            if ui.radio(w.settings.location == l, name).clicked() && w.settings.location != l {
                                w.settings.location = l;
                                relocate = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Complete Existing Packages");
                        for (k, name) in [
                            (Packages::None, "None"),
                            (Packages::PerSheet, "Per Sheet"),
                            (Packages::WholeProject, "Whole Project"),
                        ] {
                            if ui.radio(w.settings.packages == k, name).clicked() {
                                w.settings.packages = k;
                            }
                        }
                    });
                    ui.checkbox(&mut w.settings.replace_sub_parts, "Replace Sub-Parts").on_hover_text(
                        "Off: a part keeps its sub-part (A, B …) and only gets a designator",
                    );
                    ui.label("Matching Options – parts share a package when these parameters are equal");
                    let names = matching_names(&w.settings, &w.parts);
                    let mut mcmd: Option<MatchCmd> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("annotate_matching")
                        .max_height(120.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("annotate_match").num_columns(3).striped(true).show(ui, |ui| {
                                ui.strong("Component Parameter");
                                ui.strong("Enabled");
                                ui.strong("Strictly");
                                ui.end_row();
                                for n in &names {
                                    let at = w.settings.matching.iter().position(|m| m.name.eq_ignore_ascii_case(n));
                                    let selected = w.match_sel.contains(n);
                                    let r = ui.selectable_label(selected, n.as_str());
                                    if r.clicked() {
                                        let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                                        if ctrl {
                                            if !w.match_sel.remove(n) {
                                                w.match_sel.insert(n.clone());
                                            }
                                        } else {
                                            w.match_sel = BTreeSet::from([n.clone()]);
                                        }
                                    }
                                    r.context_menu(|ui| {
                                        for (label, c) in [
                                            ("Enable Selected", MatchCmd::EnableSelected),
                                            ("Disable Selected", MatchCmd::DisableSelected),
                                            ("Enable All", MatchCmd::EnableAll),
                                            ("Disable All", MatchCmd::DisableAll),
                                            ("Enable Strict Matching On Selected", MatchCmd::StrictOnSelected),
                                            ("Disable Strict Matching On Selected", MatchCmd::StrictOffSelected),
                                            ("Enable Strict Matching On All", MatchCmd::StrictOnAll),
                                            ("Disable Strict Matching On All", MatchCmd::StrictOffAll),
                                        ] {
                                            if ui.button(label).clicked() {
                                                mcmd = Some(c);
                                                ui.close();
                                            }
                                        }
                                        ui.separator();
                                        if ui.button("Select All").clicked() {
                                            w.match_sel = names.iter().cloned().collect();
                                            ui.close();
                                        }
                                        if ui.button("Deselect All").clicked() {
                                            w.match_sel.clear();
                                            ui.close();
                                        }
                                        if ui.button("Invert Selection").clicked() {
                                            w.match_sel =
                                                names.iter().filter(|x| !w.match_sel.contains(*x)).cloned().collect();
                                            ui.close();
                                        }
                                    });
                                    let mut on = at.is_some();
                                    if ui
                                        .add(egui::Checkbox::without_text(&mut on))
                                        .on_hover_text(format!("Match {n}"))
                                        .changed()
                                    {
                                        match at {
                                            Some(i) if !on => {
                                                w.settings.matching.remove(i);
                                            }
                                            None if on => w.settings.matching.push(MatchParam {
                                                name: n.clone(),
                                                strict: false,
                                            }),
                                            _ => {}
                                        }
                                    }
                                    let at = w.settings.matching.iter().position(|m| m.name.eq_ignore_ascii_case(n));
                                    let mut strict = at.is_some_and(|i| w.settings.matching[i].strict);
                                    ui.add_enabled_ui(at.is_some(), |ui| {
                                        if ui
                                            .add(egui::Checkbox::without_text(&mut strict))
                                            .on_hover_text(format!(
                                                "{n} strictly: a part without this parameter is not packed"
                                            ))
                                            .changed()
                                        {
                                            if let Some(i) = at {
                                                w.settings.matching[i].strict = strict;
                                            }
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                        });
                    if let Some(c) = mcmd {
                        match_cmd(&mut w.settings.matching, &names, &w.match_sel.clone(), c);
                    }
                    ui.separator();
                    ui.label("Schematic Sheets To Annotate");
                    egui::Grid::new("annotate_sheets")
                        .striped(true)
                        .num_columns(5)
                        .show(ui, |ui| {
                            for h in ["Schematic Sheet", "Annotation Scope", "Order", "Start Index", "Add Suffix"] {
                                ui.strong(h);
                            }
                            ui.end_row();
                            for (i, s) in w.settings.sheets.iter_mut().enumerate() {
                                ui.checkbox(&mut s.include, crate::tab_name(&s.doc));
                                egui::ComboBox::from_id_salt(("annotate_scope", i))
                                    .selected_text(s.scope.name())
                                    .show_ui(ui, |ui| {
                                        for sc in Scope::ALL {
                                            ui.selectable_value(&mut s.scope, sc, sc.name());
                                        }
                                    });
                                ui.add(egui::DragValue::new(&mut s.order).range(1..=999));
                                ui.horizontal(|ui| {
                                    let mut on = s.start_index.is_some();
                                    if ui.checkbox(&mut on, "").changed() {
                                        s.start_index = on.then_some(1);
                                    }
                                    if let Some(v) = s.start_index.as_mut() {
                                        ui.add(egui::DragValue::new(v).range(1..=999_999));
                                    }
                                });
                                ui.add(
                                    egui::TextEdit::singleline(&mut s.suffix)
                                        .id(egui::Id::new(("annotate_suffix", i)))
                                        .desired_width(60.0),
                                );
                                ui.end_row();
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui.button("All On").clicked() {
                            w.settings.sheets.iter_mut().for_each(|s| s.include = true);
                        }
                        if ui.button("All Off").clicked() {
                            w.settings.sheets.iter_mut().for_each(|s| s.include = false);
                        }
                    });
                    ui.separator();
                    ui.label(w.summary());
                    let ui = &mut cols[1];
                    ui.strong("Proposed Change List");
                    let rows = w.rows();
                    let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                    let mut lock_all: Option<bool> = None;
                    let mut part_lock_all: Option<bool> = None;
                    let mut sort = w.sort;
                    let mut click: Option<(usize, bool, bool)> = None;
                    let mut lcmd: Option<ListCmd> = None;
                    egui::Grid::new("annotate_head").num_columns(7).show(ui, |ui| {
                        ui.add_sized([70.0, row_h], egui::Label::new("Current").sense(egui::Sense::click()))
                            .on_hover_text("Right-click: lock / unlock every designator")
                            .context_menu(|ui| {
                                if ui.button("Lock All Designators").clicked() {
                                    lock_all = Some(true);
                                    ui.close();
                                }
                                if ui.button("Unlock All Designators").clicked() {
                                    lock_all = Some(false);
                                    ui.close();
                                }
                            });
                        if ui
                            .add_sized([40.0, row_h], egui::Button::new("Lock"))
                            .on_hover_text("Sort: changeable first / locked first")
                            .clicked()
                        {
                            sort = match sort {
                                ListSort::ChangeableFirst => ListSort::LockedFirst,
                                _ => ListSort::ChangeableFirst,
                            };
                        }
                        ui.add_sized([30.0, row_h], egui::Label::new("Sub"));
                        ui.add_sized([60.0, row_h], egui::Label::new("Sub Lock").sense(egui::Sense::click()))
                            .on_hover_text("Right-click: lock / unlock every sub-part")
                            .context_menu(|ui| {
                                if ui.button("Lock All Part IDs").clicked() {
                                    part_lock_all = Some(true);
                                    ui.close();
                                }
                                if ui.button("Unlock All Part IDs").clicked() {
                                    part_lock_all = Some(false);
                                    ui.close();
                                }
                            });
                        ui.add_sized([80.0, row_h], egui::Label::new("Proposed"));
                        ui.add_sized([30.0, row_h], egui::Label::new("Sub"));
                        ui.label("Location of Part");
                        ui.end_row();
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("annotate_list")
                        .max_height(380.0)
                        .auto_shrink([false, true])
                        .show_rows(ui, row_h, rows.len(), |ui, range| {
                            egui::Grid::new("annotate_rows").num_columns(7).striped(true).show(ui, |ui| {
                                for &i in &rows[range] {
                                    let parts = w.parts[i].parts;
                                    let o = w.original[i].clone();
                                    let n = w.proposed[i].clone();
                                    let r = ui.add_sized(
                                        [70.0, row_h],
                                        egui::Button::selectable(w.sel.contains(&i), o.designator.clone()),
                                    );
                                    if r.clicked() {
                                        let m = ui.input(|x| x.modifiers);
                                        click = Some((i, m.ctrl || m.command, m.shift));
                                    }
                                    r.context_menu(|ui| {
                                        if !w.sel.contains(&i) {
                                            w.sel = BTreeSet::from([i]);
                                            w.anchor = Some(i);
                                        }
                                        ui.menu_button("Designator", |ui| {
                                            for (label, c) in [
                                                ("Lock Selected", ListCmd::LockSelected),
                                                ("Unlock Selected", ListCmd::UnlockSelected),
                                                ("Lock All", ListCmd::LockAll),
                                                ("Unlock All", ListCmd::UnlockAll),
                                            ] {
                                                if ui.button(label).clicked() {
                                                    lcmd = Some(c);
                                                    ui.close();
                                                }
                                            }
                                        });
                                        ui.menu_button("Part ID", |ui| {
                                            for (label, c) in [
                                                ("Lock Selected", ListCmd::PartLockSelected),
                                                ("Unlock Selected", ListCmd::PartUnlockSelected),
                                                ("Lock All", ListCmd::PartLockAll),
                                                ("Unlock All", ListCmd::PartUnlockAll),
                                            ] {
                                                if ui.button(label).clicked() {
                                                    lcmd = Some(c);
                                                    ui.close();
                                                }
                                            }
                                        });
                                        ui.menu_button("Selection", |ui| {
                                            for (label, c) in [
                                                ("Select All", ListCmd::SelectAll),
                                                ("Select All With '?'", ListCmd::SelectAllWithQuestion),
                                                ("Deselect All", ListCmd::DeselectAll),
                                                ("Invert Selection", ListCmd::Invert),
                                            ] {
                                                if ui.button(label).clicked() {
                                                    lcmd = Some(c);
                                                    ui.close();
                                                }
                                            }
                                        });
                                    });
                                    ui.add_sized(
                                        [40.0, row_h],
                                        egui::Checkbox::without_text(&mut w.parts[i].designator_locked),
                                    );
                                    ui.add_sized(
                                        [30.0, row_h],
                                        egui::Label::new(sub_text(parts, o.part)),
                                    );
                                    ui.add_enabled_ui(parts > 1, |ui| {
                                        ui.add_sized(
                                            [60.0, row_h],
                                            egui::Checkbox::without_text(&mut w.parts[i].part_locked),
                                        );
                                    });
                                    let changed = n != o;
                                    let txt = egui::RichText::new(n.designator.clone());
                                    ui.add_sized(
                                        [80.0, row_h],
                                        egui::Label::new(if changed { txt.strong() } else { txt }),
                                    );
                                    ui.add_sized(
                                        [30.0, row_h],
                                        egui::Label::new(sub_text(parts, n.part)),
                                    );
                                    ui.label(crate::tab_name(&w.docs[w.parts[i].sheet]));
                                    ui.end_row();
                                }
                            });
                        });
                    w.sort = sort;
                    if let Some((i, ctrl, shift)) = click {
                        w.click_row(i, ctrl, shift);
                    }
                    if let Some(c) = lcmd {
                        w.list_cmd(c);
                    }
                    ui.label(format!("{} rows selected", w.sel.len()));
                    if let Some(on) = lock_all {
                        w.parts.iter_mut().for_each(|p| p.designator_locked = on);
                    }
                    if let Some(on) = part_lock_all {
                        w.parts.iter_mut().filter(|p| p.parts > 1).for_each(|p| p.part_locked = on);
                    }
                    info_line(ui, w.info.as_deref());
                    let pending = w.pending(&original_locks);
                    ui.label(format!("{pending} parts will change"));
                    ui.horizontal(|ui| {
                        if ui.button("Update Changes List").clicked() {
                            w.update_changes();
                        }
                        if ui.button("Reset All").clicked() {
                            w.reset_all();
                        }
                        if ui.button("Reset Duplicates").clicked() {
                            w.reset_duplicates();
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(pending > 0, egui::Button::new("Accept Changes (Create ECO)"))
                            .on_hover_text("Open the Engineering Change Order of the Proposed column")
                            .clicked()
                        {
                            choice = Choice::Accept;
                        }
                        if ui.button("Close").clicked() {
                            choice = Choice::Close;
                        }
                    });
                });
                // Enter = the default button: Update Changes List (UX baseline)
                if !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    w.update_changes();
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if relocate {
            self.annotate_relocate(&mut w);
        }
        // the configuration is kept for Annotate Quietly / the reset commands whatever button closed the window, and
        // stored in the project file once the window closes (Q-073)
        self.annotate_settings = w.settings.clone();
        self.annotate = Some(w);
        match (open, choice) {
            (_, Choice::Accept) => self.annotate_close(true),
            (false, _) | (_, Choice::Close) => self.annotate_close(false),
            (true, Choice::None) => {}
        }
    }

    /// The Location of Designator / Part choice changed: the parts of the open Annotate window get their places
    /// again (the order of processing follows them).
    pub fn annotate_relocate(&mut self, w: &mut AnnotateDialog) {
        let fresh = self.annotate_parts(&w.docs, w.settings.location);
        if fresh.len() == w.parts.len() {
            for (p, f) in w.parts.iter_mut().zip(fresh) {
                p.at = f.at;
            }
        }
    }

    /// The Annotate window closes (its Close button, Esc, or `accept` = Accept Changes (Create ECO)): the
    /// configuration is kept for Annotate Quietly / the reset commands and stored in the project file (Q-073); with
    /// `accept` the change order of the Proposed column takes over (`annotate_eco`). The window's buttons and the
    /// MCP tool call this.
    pub fn annotate_close(&mut self, accept: bool) {
        let Some(w) = self.annotate.take() else {
            return;
        };
        self.annotate_settings = w.settings.clone();
        let s = w.settings.clone();
        self.annotate_store(&s);
        if accept {
            // Accept Changes (Create ECO): the change order window takes over (Q-073)
            let original: Vec<(Change, (bool, bool))> = w
                .original
                .iter()
                .cloned()
                .zip(self.annotate_original_locks(&w))
                .collect();
            self.annotate_eco = Some(AnnotateEco::new(
                w.docs.clone(),
                w.parts.clone(),
                original,
                w.proposed.clone(),
            ));
        }
    }

    /// Validate the enabled rows of the annotation's change order: the part must still be on its sheet with the
    /// designator, sub-part and locks the Annotate window saw. Returns the number of rows that passed.
    pub fn annotate_eco_validate(&mut self) -> usize {
        let Some(mut w) = self.annotate_eco.take() else {
            return 0;
        };
        let mut ok = 0;
        for r in w.rows.iter_mut() {
            if !r.enabled {
                r.check = None;
                continue;
            }
            let p = &w.parts[r.part];
            let (o, locks) = &w.original[r.part];
            let doc = &w.docs[p.sheet];
            let now = self
                .project
                .as_ref()
                .and_then(|pr| pr.sheets.get(doc))
                .and_then(|x| x.as_ref().ok())
                .and_then(|ed| {
                    let c = ed.sheet.get(p.component)?;
                    let d = ed.sheet.get(p.designator_obj)?;
                    Some((
                        d.text.clone(),
                        c.current_part.max(1),
                        (PartLock::Designator.is_on(c), PartLock::Part.is_on(c)),
                    ))
                });
            r.check = Some(match now {
                None => Err(format!("the part is no longer on {}", crate::tab_name(doc))),
                Some((d, part, l)) if d == o.designator && part == o.part && l == *locks => Ok(()),
                Some(_) => Err(
                    "the part was changed after the Annotate window read it – annotate again"
                        .to_string(),
                ),
            });
            if matches!(r.check, Some(Ok(()))) {
                ok += 1;
            }
        }
        let (_, en, _, _) = w.counts();
        w.info = Some(format!(
            "Validate Changes: {ok} of {en} enabled changes can be executed"
        ));
        self.annotate_eco = Some(w);
        ok
    }

    /// Execute the annotation's change order: validate, then write the rows that passed (one undo step per sheet).
    pub fn annotate_eco_execute(&mut self) -> usize {
        self.annotate_eco_validate();
        let Some(mut w) = self.annotate_eco.take() else {
            return 0;
        };
        let pass: Vec<usize> = w
            .rows
            .iter()
            .filter(|r| r.enabled && matches!(r.check, Some(Ok(()))))
            .map(|r| r.part)
            .collect();
        let parts: Vec<AnnotPart> = pass.iter().map(|&i| w.parts[i].clone()).collect();
        let new: Vec<Change> = pass.iter().map(|&i| w.proposed[i].clone()).collect();
        let docs = w.docs.clone();
        let (changed, _) = self.annotate_write("Annotate Schematics", &docs, &parts, &new);
        for r in w.rows.iter_mut() {
            r.done = if pass.contains(&r.part) {
                Some(Ok(()))
            } else if r.enabled {
                Some(Err(r
                    .check
                    .clone()
                    .and_then(|c| c.err())
                    .unwrap_or_default()))
            } else {
                None
            };
        }
        w.executed = true;
        w.info = Some(format!(
            "Execute Changes: {} of {} changes done",
            pass.len(),
            w.rows.len()
        ));
        self.annotate_eco = Some(w);
        changed
    }

    /// The Engineering Change Order window of Accept Changes (Q-073).
    pub(crate) fn annotate_eco_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.annotate_eco.take() else {
            return;
        };
        if self.project.is_none() {
            return;
        }
        let mut open = true;
        let mut validate = false;
        let mut execute = false;
        let mut close = false;
        let dlg = crate::dialog_window(ui.ctx(), "Engineering Change Order")
            .open(&mut open)
            .collapsible(false)
            .default_width(760.0)
            .default_height(480.0)
            .default_pos(egui::pos2(150.0, 110.0))
            .show(ui.ctx(), |ui| {
                ui.strong("Modifications");
                let executed = w.executed;
                // the summary line, the info line and the buttons keep their place below the rows
                let gap = ui.spacing().item_spacing.y;
                let line = ui.text_style_height(&egui::TextStyle::Body) + gap;
                let footer = 2.0 * line + ui.spacing().interact_size.y + 2.0 * gap;
                let rows = (ui.available_height() - footer).max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("annot_eco_rows")
                    .max_height(rows)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("annot_eco_grid")
                            .striped(true)
                            .num_columns(6)
                            .show(ui, |ui| {
                                for h in [
                                    "Enable",
                                    "Action",
                                    "Affected Object",
                                    "Affected Document",
                                    "Check",
                                    "Done",
                                ] {
                                    ui.strong(h);
                                }
                                ui.end_row();
                                let objects: Vec<String> =
                                    w.rows.iter().map(|r| w.object(r)).collect();
                                let docs: Vec<String> = w
                                    .rows
                                    .iter()
                                    .map(|r| {
                                        crate::tab_name(&w.docs[w.parts[r.part].sheet]).to_string()
                                    })
                                    .collect();
                                for (k, r) in w.rows.iter_mut().enumerate() {
                                    ui.add_enabled_ui(!executed, |ui| {
                                        ui.add(egui::Checkbox::without_text(&mut r.enabled))
                                            .on_hover_text(format!("Enable {}", objects[k]));
                                    });
                                    ui.label("Annotate Component");
                                    ui.label(&objects[k]);
                                    ui.label(&docs[k]);
                                    let res =
                                        |ui: &mut egui::Ui, x: &Option<Result<(), String>>| match x
                                        {
                                            Some(Ok(())) => {
                                                ui.colored_label(
                                                    crate::theme::palette(ui.ctx()).ok,
                                                    "✔",
                                                );
                                            }
                                            Some(Err(e)) => {
                                                ui.colored_label(ui.visuals().error_fg_color, "✖")
                                                    .on_hover_text(e);
                                            }
                                            None => {
                                                ui.label("");
                                            }
                                        };
                                    res(ui, &r.check);
                                    res(ui, &r.done);
                                    ui.end_row();
                                }
                            });
                    });
                let (n, en, _, _) = w.counts();
                ui.label(format!("{n} changes, {en} enabled"));
                info_line(ui, w.info.as_deref());
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!executed, egui::Button::new("Validate Changes"))
                        .clicked()
                    {
                        validate = true;
                    }
                    if ui
                        .add_enabled(!executed && en > 0, egui::Button::new("Execute Changes"))
                        .clicked()
                    {
                        execute = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || close {
            return;
        }
        self.annotate_eco = Some(w);
        if validate {
            self.annotate_eco_validate();
        }
        if execute {
            self.annotate_eco_execute();
        }
    }

    /// The lock flags of the dialog's parts as they are in the sheets.
    pub(crate) fn annotate_original_locks(&self, w: &AnnotateDialog) -> Vec<(bool, bool)> {
        let p = self.project.as_ref();
        w.parts
            .iter()
            .map(|pt| {
                p.and_then(|p| p.sheets.get(&w.docs[pt.sheet]))
                    .and_then(|r| r.as_ref().ok())
                    .and_then(|ed| ed.sheet.get(pt.component))
                    .map(|c| (PartLock::Designator.is_on(c), PartLock::Part.is_on(c)))
                    .unwrap_or((false, false))
            })
            .collect()
    }
}
