//! Schematic annotation (P-schematic-0012 … 0019): give every unannotated part (`R?`, `U?`) a designator.
//!
//! The engine works on a flat list of [`AnnotPart`]s collected from all sheets of a project ([`collect`]), so it is the
//! same for the Annotate dialog (proposed change list), Annotate Quietly, Reset and Force Annotate:
//! - [`propose`] numbers the parts whose designator ends in `?` (only those – annotated, locked, excluded sheets and
//!   parts outside the sheet's scope keep theirs). Numbers already used anywhere in the project are never given out
//!   again. Parts are processed sheet by sheet (sheet `order`) and on a sheet in the chosen [`Order`] of their location
//!   ([`LocationOf`]: the designator text or the part's centre).
//! - Multi-part parts are packed into packages ([`Packages`] ≠ `None`): a part joins the lowest-numbered package of the
//!   same prefix and the same values of the Matching Options parameters ([`MatchParam`], default Comment + Library
//!   Reference; on the same sheet for `PerSheet`) that still has a free sub-part
//!   (the part's own sub-part when it is locked), otherwise it opens a new package as sub-part A (or its locked one).
//! - [`reset`] / [`reset_duplicates`] give designators back their prefix + `?` (locked ones stay).
//! - [`apply`] writes a list of changes into the sheets: per sheet ONE undo step.
//!
//! Not modelled (UNVERIFIED against RefEDA): the exact banding RefEDA uses when two parts are nearly
//! in the same row / column (here: the coordinate rounded to 10 mil).
//!
//! Licence: MIT OR Apache-2.0.

use crate::SheetEditor;
use std::collections::{BTreeMap, BTreeSet};
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::{mil, Coord, Point};

/// Order of processing (Annotate dialog, with a preview graphic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Order {
    /// Columns left to right, each column bottom to top.
    #[default]
    UpThenAcross,
    /// Columns left to right, each column top to bottom.
    DownThenAcross,
    /// Rows bottom to top, each row left to right.
    AcrossThenUp,
    /// Rows top to bottom, each row left to right.
    AcrossThenDown,
}

impl Order {
    pub const ALL: [Order; 4] = [
        Order::UpThenAcross,
        Order::DownThenAcross,
        Order::AcrossThenUp,
        Order::AcrossThenDown,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Order::UpThenAcross => "Up Then Across",
            Order::DownThenAcross => "Down Then Across",
            Order::AcrossThenUp => "Across Then Up",
            Order::AcrossThenDown => "Across Then Down",
        }
    }
    /// Sort key of a location (Y up): smaller = processed first.
    fn key(self, p: Point) -> (i64, i64) {
        // parts nearly in the same row / column count as in it: the coordinate rounded to 10 mil (UNVERIFIED banding)
        let q = |v: Coord| (v as f64 / mil(10.0) as f64).round() as i64;
        let (x, y) = (q(p.x), q(p.y));
        match self {
            Order::UpThenAcross => (x, y),
            Order::DownThenAcross => (x, -y),
            Order::AcrossThenUp => (y, x),
            Order::AcrossThenDown => (-y, x),
        }
    }
}

/// Which location of a part decides its place in the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum LocationOf {
    #[default]
    Designator,
    Part,
}

/// Complete Existing Packages (multi-part parts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Packages {
    /// No packing: every unannotated part gets its own designator and keeps its sub-part.
    None,
    #[default]
    PerSheet,
    WholeProject,
}

/// Annotation Scope of one sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Scope {
    #[default]
    All,
    IgnoreSelected,
    OnlySelected,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::All, Scope::IgnoreSelected, Scope::OnlySelected];
    pub fn name(self) -> &'static str {
        match self {
            Scope::All => "All",
            Scope::IgnoreSelected => "Ignore Selected Parts",
            Scope::OnlySelected => "Only Selected Parts",
        }
    }
}

/// Per-sheet settings (Schematic Sheets To Annotate grid).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SheetSettings {
    /// Document path as in the project.
    pub doc: String,
    pub include: bool,
    pub scope: Scope,
    /// Processing order of the sheet (1-based, smaller first).
    pub order: u32,
    /// Designator Index Control: numbering on this sheet starts at this index.
    pub start_index: Option<u32>,
    /// Text added after the number of every designator given on this sheet.
    pub suffix: String,
}

impl SheetSettings {
    pub fn new(doc: &str, order: u32) -> SheetSettings {
        SheetSettings {
            doc: doc.to_string(),
            include: true,
            scope: Scope::All,
            order,
            start_index: None,
            suffix: String::new(),
        }
    }
}

/// One parameter of the Matching Options list (P-schematic-0013): parts share a package only when their values
/// of every listed parameter are equal. `strict`: a part lacking the parameter is never packed; without it parts that
/// lack the parameter count as equal (they pack together). "Library Reference" is the part's library reference.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchParam {
    pub name: String,
    pub strict: bool,
}

/// The pseudo parameter of the matching list that stands for the part's library reference.
pub const LIBRARY_REFERENCE: &str = "Library Reference";

/// The default Matching Options: Comment and Library Reference, both strict (the reference documentation names these
/// two; every project of the corpus stores exactly them with `MatchStrictly=1`).
pub fn default_matching() -> Vec<MatchParam> {
    vec![
        MatchParam {
            name: "Comment".into(),
            strict: true,
        },
        MatchParam {
            name: LIBRARY_REFERENCE.into(),
            strict: true,
        },
    ]
}

/// Settings of the whole annotation (kept between runs: Annotate Quietly uses the last ones; stored in the project's
/// `[Annotate]` / `[DocumentN]` sections – tr-ui annotate.rs).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub order: Order,
    pub location: LocationOf,
    pub packages: Packages,
    /// Matching Options: the enabled parameters in list order.
    pub matching: Vec<MatchParam>,
    /// Replace Sub-Parts (P-schematic-0012): `false` = an unannotated part keeps its sub-part (as if its sub-part
    /// lock were set) – only its designator is given.
    pub replace_sub_parts: bool,
    /// Per-sheet rows by document (sheets not listed take the defaults in project order).
    pub sheets: Vec<SheetSettings>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            order: Order::default(),
            location: LocationOf::default(),
            packages: Packages::default(),
            matching: default_matching(),
            replace_sub_parts: true,
            sheets: Vec::new(),
        }
    }
}

impl Settings {
    /// The per-sheet rows for the project's schematic documents (in project order): stored rows are kept, new
    /// documents get the defaults, rows of documents no longer in the project are dropped.
    pub fn rows_for(&self, docs: &[String]) -> Vec<SheetSettings> {
        docs.iter()
            .enumerate()
            .map(|(i, d)| {
                self.sheets
                    .iter()
                    .find(|s| s.doc == *d)
                    .cloned()
                    .unwrap_or_else(|| SheetSettings::new(d, i as u32 + 1))
            })
            .collect()
    }
}

/// One placed part (component record) of a sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct AnnotPart {
    /// Index of the sheet in the list given to [`collect_all`] (= index into the per-sheet settings).
    pub sheet: usize,
    pub component: SchId,
    pub designator_obj: SchId,
    /// Designator text as stored (without the sub-part letter).
    pub designator: String,
    /// Sub-part (1-based) and number of sub-parts.
    pub part: i32,
    pub parts: i32,
    /// Location used for the order (designator text or part centre).
    pub at: Point,
    pub lib_ref: String,
    pub comment: String,
    /// Every parameter of the part (name, value) – the Matching Options compare these.
    pub params: Vec<(String, String)>,
    pub designator_locked: bool,
    pub part_locked: bool,
    /// Selected on its sheet (Annotation Scope).
    pub selected: bool,
}

/// A designator and sub-part a part should get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub designator: String,
    pub part: i32,
}

/// `(prefix, number, suffix)` of a designator: `R12` → (`R`, 12, ``), `U3_A` → (`U`, 3, `_A`), `R?` → (`R`, None, `?`).
pub fn split(d: &str) -> (&str, Option<u32>, &str) {
    let start = d.find(|c: char| c.is_ascii_digit()).unwrap_or(d.len());
    let end = d[start..]
        .find(|c: char| !c.is_ascii_digit())
        .map(|e| start + e)
        .unwrap_or(d.len());
    let num = d[start..end].parse().ok();
    (&d[..start], num, &d[end..])
}

/// Unannotated = the designator ends in `?` (or has no number at all).
pub fn unannotated(d: &str) -> bool {
    let d = d.trim();
    d.ends_with('?') || split(d).1.is_none()
}

/// The prefix of a designator (`R12` → `R`, `R?` → `R`, `` → `U`).
pub fn prefix(d: &str) -> String {
    let p = split(d.trim()).0.trim_end_matches('?');
    if p.is_empty() {
        "U".to_string()
    } else {
        p.to_string()
    }
}

/// Collect the parts of one sheet (`sheet` = its index in the caller's list; `selected` = the sheet's selection).
pub fn collect(
    sheet: &Sheet,
    sheet_idx: usize,
    loc: LocationOf,
    selected: &[SchId],
) -> Vec<AnnotPart> {
    let mut out = Vec::new();
    for c in sheet.of_kind(SchKind::Component) {
        let Some(d) = sheet.children(c.id).find(|o| o.kind == SchKind::Designator) else {
            continue;
        };
        let params: Vec<(String, String)> = sheet
            .children(c.id)
            .filter(|o| o.kind == SchKind::Parameter)
            .map(|o| (o.name.clone(), o.text.clone()))
            .collect();
        let comment = params
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("Comment"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let at = match loc {
            LocationOf::Designator => d.location,
            LocationOf::Part => part_centre(sheet, c.id).unwrap_or(c.location),
        };
        out.push(AnnotPart {
            sheet: sheet_idx,
            component: c.id,
            designator_obj: d.id,
            designator: d.text.clone(),
            part: c.current_part.max(1),
            // PartCount is stored as parts + 1
            parts: (c.part_count - 1).max(1),
            at,
            lib_ref: c.props.get("LibReference").unwrap_or_default().to_string(),
            comment,
            params,
            designator_locked: PartLock::Designator.is_on(c),
            part_locked: PartLock::Part.is_on(c),
            selected: selected.contains(&c.id),
        });
    }
    out
}

/// Centre of the visible graphics and pins of a component (current part), parameters and designator left out.
fn part_centre(sheet: &Sheet, comp: SchId) -> Option<Point> {
    let mut lo = (Coord::MAX, Coord::MAX);
    let mut hi = (Coord::MIN, Coord::MIN);
    let mut add = |p: Point| {
        lo = (lo.0.min(p.x), lo.1.min(p.y));
        hi = (hi.0.max(p.x), hi.1.max(p.y));
    };
    for o in sheet.children(comp) {
        if matches!(o.kind, SchKind::Parameter | SchKind::Designator)
            || !sheet.child_visible(o)
            || o.kind.is_non_graphical()
        {
            continue;
        }
        add(o.anchor());
        if o.kind == SchKind::Pin {
            add(o.pin_end());
        }
        if let Some(c) = o.corner {
            add(c);
        }
        for p in &o.points {
            add(*p);
        }
    }
    (lo.0 <= hi.0).then(|| Point::new((lo.0 + hi.0) / 2, (lo.1 + hi.1) / 2))
}

/// Is the part one that this run may change (sheet included, in scope, designator not locked)?
fn in_scope(p: &AnnotPart, sheets: &[SheetSettings]) -> bool {
    let Some(s) = sheets.get(p.sheet) else {
        return false;
    };
    s.include
        && !p.designator_locked
        && match s.scope {
            Scope::All => true,
            Scope::IgnoreSelected => !p.selected,
            Scope::OnlySelected => p.selected,
        }
}

/// Processing order of the parts: sheet order, then the location order, then file order.
fn processing_order(parts: &[AnnotPart], sheets: &[SheetSettings], order: Order) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..parts.len()).collect();
    idx.sort_by_key(|&i| {
        let p = &parts[i];
        let so = sheets.get(p.sheet).map(|s| s.order).unwrap_or(u32::MAX);
        (so, p.sheet, order.key(p.at), p.component)
    });
    idx
}

/// The value of a matching parameter of a part (`None` = the part has no such parameter).
fn match_value(p: &AnnotPart, name: &str) -> Option<String> {
    if name.eq_ignore_ascii_case(LIBRARY_REFERENCE) {
        return (!p.lib_ref.is_empty()).then(|| p.lib_ref.clone());
    }
    p.params
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

/// The package key of a part: its values of the matching parameters; `None` = never packed (a strict parameter is
/// missing).
fn match_key(p: &AnnotPart, matching: &[MatchParam]) -> Option<Vec<Option<String>>> {
    matching
        .iter()
        .map(|m| match match_value(p, &m.name) {
            None if m.strict => Err(()),
            v => Ok(v),
        })
        .collect::<Result<Vec<_>, ()>>()
        .ok()
}

#[derive(Debug, Clone)]
struct Package {
    prefix: String,
    suffix: String,
    number: u32,
    lib_ref: String,
    /// Matching key of the package's parts (`None` = nothing joins it).
    key: Option<Vec<Option<String>>>,
    sheet: usize,
    parts: i32,
    used: BTreeSet<i32>,
}

/// Number the unannotated parts. `current` = the designator / sub-part every part has now (the dialog's Proposed
/// column, so Reset All followed by Update works); returns the new value for every part (same index).
pub fn propose(
    parts: &[AnnotPart],
    current: &[Change],
    s: &Settings,
    sheets: &[SheetSettings],
) -> Vec<Change> {
    let mut out: Vec<Change> = current.to_vec();
    // numbers in use per (prefix, suffix) – every annotated designator of the project, whatever its sheet
    let mut used: BTreeMap<(String, String), BTreeSet<u32>> = BTreeMap::new();
    let mut packages: Vec<Package> = Vec::new();
    let mut todo = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let c = &current[i];
        if unannotated(&c.designator) && in_scope(p, sheets) {
            todo.push(i);
            continue;
        }
        let (pre, num, suf) = split(c.designator.trim());
        if let Some(n) = num {
            used.entry((pre.to_string(), suf.to_string()))
                .or_default()
                .insert(n);
            if p.parts > 1 {
                let k = packages.iter_mut().find(|k| {
                    k.prefix == pre && k.suffix == suf && k.number == n && k.lib_ref == p.lib_ref
                });
                match k {
                    Some(k) => {
                        k.used.insert(c.part);
                    }
                    None => packages.push(Package {
                        prefix: pre.to_string(),
                        suffix: suf.to_string(),
                        number: n,
                        lib_ref: p.lib_ref.clone(),
                        key: match_key(p, &s.matching),
                        sheet: p.sheet,
                        parts: p.parts,
                        used: BTreeSet::from([c.part]),
                    }),
                }
            }
        }
    }
    let order = processing_order(parts, sheets, s.order);
    let rank: BTreeMap<usize, usize> = order.iter().enumerate().map(|(r, &i)| (i, r)).collect();
    todo.sort_by_key(|i| rank[i]);
    for i in todo {
        let p = &parts[i];
        let st = &sheets[p.sheet];
        let pre = prefix(&current[i].designator);
        let suf = st.suffix.clone();
        // Replace Sub-Parts off: the part keeps its sub-part, as with its sub-part lock
        let keep_part = p.part_locked || !s.replace_sub_parts;
        let key = match_key(p, &s.matching);
        let want_part = |k: &Package| -> Option<i32> {
            if keep_part {
                (!k.used.contains(&current[i].part)).then_some(current[i].part)
            } else {
                (1..=k.parts).find(|n| !k.used.contains(n))
            }
        };
        if p.parts > 1 && s.packages != Packages::None && key.is_some() {
            let mut best: Option<(u32, usize, i32)> = None;
            for (ki, k) in packages.iter().enumerate() {
                if k.prefix != pre
                    || k.suffix != suf
                    || k.key.is_none()
                    || k.key != key
                    || k.parts != p.parts
                    || (s.packages == Packages::PerSheet && k.sheet != p.sheet)
                {
                    continue;
                }
                if let Some(n) = want_part(k) {
                    if best.is_none_or(|b| k.number < b.0) {
                        best = Some((k.number, ki, n));
                    }
                }
            }
            if let Some((num, ki, n)) = best {
                packages[ki].used.insert(n);
                out[i] = Change {
                    designator: format!("{pre}{num}{suf}"),
                    part: n,
                };
                continue;
            }
        }
        let set = used.entry((pre.clone(), suf.clone())).or_default();
        let mut num = st.start_index.unwrap_or(1).max(1);
        while set.contains(&num) {
            num += 1;
        }
        set.insert(num);
        let part = if p.parts > 1 && s.packages != Packages::None && !keep_part {
            1
        } else {
            current[i].part
        };
        if p.parts > 1 {
            packages.push(Package {
                prefix: pre.clone(),
                suffix: suf.clone(),
                number: num,
                lib_ref: p.lib_ref.clone(),
                key,
                sheet: p.sheet,
                parts: p.parts,
                used: BTreeSet::from([part]),
            });
        }
        out[i] = Change {
            designator: format!("{pre}{num}{suf}"),
            part,
        };
    }
    out
}

/// Reset All: every annotated designator in scope (sheet included, scope, not locked) becomes prefix + `?`; the
/// sub-part stays.
pub fn reset(parts: &[AnnotPart], current: &[Change], sheets: &[SheetSettings]) -> Vec<Change> {
    parts
        .iter()
        .zip(current)
        .map(|(p, c)| {
            if in_scope(p, sheets) && !unannotated(&c.designator) {
                Change {
                    designator: format!("{}?", prefix(&c.designator)),
                    part: c.part,
                }
            } else {
                c.clone()
            }
        })
        .collect()
}

/// Reset Duplicates: of the parts sharing a designator and sub-part, the first in processing order keeps it, the
/// others in scope become prefix + `?`.
pub fn reset_duplicates(
    parts: &[AnnotPart],
    current: &[Change],
    s: &Settings,
    sheets: &[SheetSettings],
) -> Vec<Change> {
    let mut out = current.to_vec();
    let mut seen: BTreeSet<(String, i32)> = BTreeSet::new();
    // locked / out-of-scope holders claim their designator first
    let order = processing_order(parts, sheets, s.order);
    for &i in &order {
        if !in_scope(&parts[i], sheets) && !unannotated(&current[i].designator) {
            seen.insert((current[i].designator.trim().to_string(), current[i].part));
        }
    }
    for &i in &order {
        let c = &current[i];
        if !in_scope(&parts[i], sheets) || unannotated(&c.designator) {
            continue;
        }
        let key = (c.designator.trim().to_string(), c.part);
        if !seen.insert(key) {
            out[i] = Change {
                designator: format!("{}?", prefix(&c.designator)),
                part: c.part,
            };
        }
    }
    out
}

/// The current designator / sub-part of every part.
pub fn current(parts: &[AnnotPart]) -> Vec<Change> {
    parts
        .iter()
        .map(|p| Change {
            designator: p.designator.clone(),
            part: p.part,
        })
        .collect()
}

/// What to write into one part: new designator / sub-part and the lock flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartEdit {
    pub component: SchId,
    pub designator_obj: SchId,
    pub designator: String,
    pub part: i32,
    pub designator_locked: bool,
    pub part_locked: bool,
}

/// Write the edits of ONE sheet as one undo step (`label`); returns how many parts changed.
pub fn apply(ed: &mut SheetEditor, edits: &[PartEdit], label: &str) -> usize {
    let mut ids = Vec::new();
    let mut changed = 0;
    for e in edits {
        let (Some(c), Some(d)) = (ed.sheet.get(e.component), ed.sheet.get(e.designator_obj)) else {
            continue;
        };
        let differs = d.text != e.designator
            || c.current_part != e.part
            || PartLock::Designator.is_on(c) != e.designator_locked
            || PartLock::Part.is_on(c) != e.part_locked;
        if differs {
            changed += 1;
            ids.push(e.component);
            ids.push(e.designator_obj);
        }
    }
    if ids.is_empty() {
        return 0;
    }
    let by_comp: BTreeMap<SchId, &PartEdit> = edits.iter().map(|e| (e.component, e)).collect();
    let by_des: BTreeMap<SchId, &PartEdit> = edits.iter().map(|e| (e.designator_obj, e)).collect();
    ed.modify_many(&ids, label, |o| {
        if let Some(e) = by_des.get(&o.id) {
            if o.text != e.designator {
                o.text = e.designator.clone();
                o.props.set("Text", e.designator.clone());
            }
        }
        if let Some(e) = by_comp.get(&o.id) {
            o.current_part = e.part;
            set_lock(&mut o.props, PartLock::Designator, e.designator_locked);
            set_lock(&mut o.props, PartLock::Part, e.part_locked);
        }
    });
    changed
}

/// The two annotation locks of a component record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartLock {
    /// Annotate and Update Schematics keep the designator.
    Designator,
    /// Annotate keeps the sub-part.
    Part,
}

impl PartLock {
    fn key(self) -> &'static str {
        match self {
            PartLock::Designator => "DesignatorLocked",
            PartLock::Part => "PartIDLocked",
        }
    }

    /// Is this lock of component `c` on? A record with a locked designator and no key for the sub-part has both
    /// locked (measured).
    pub fn is_on(self, c: &tr_model::sch::SchObject) -> bool {
        self.is_set(&c.props)
    }

    fn is_set(self, p: &tr_model::sch::Props) -> bool {
        match self {
            PartLock::Part if p.get(self.key()).is_none() => PartLock::Designator.is_set(p),
            _ => p.flag(self.key()),
        }
    }
}

/// Lock or unlock the components `ids` as one undo step; a component that already has the state is not touched.
pub fn set_part_lock(ed: &mut SheetEditor, ids: &[SchId], lock: PartLock, on: bool) {
    let label = match (lock, on) {
        (PartLock::Designator, true) => "Lock Designator",
        (PartLock::Designator, false) => "Unlock Designator",
        (PartLock::Part, true) => "Lock Part",
        (PartLock::Part, false) => "Unlock Part",
    };
    ed.modify_many(ids, label, |o| {
        if o.kind == SchKind::Component {
            set_lock(&mut o.props, lock, on);
        }
    });
}

/// Set / clear a lock of a component record: `DesignatorLocked`, `PartIDLocked`, after `Color`, before `DesignItemId`.
/// Off is `F` for the sub-part and no key for the designator, as original files have it. The designator's lock always
/// comes and goes with an explicit key for the sub-part, else it would lock the sub-part too ([`PartLock::is_on`]). The
/// designator's own record is left alone: only the keys of the component decide (all measured). A second key of
/// the same name, which Annotate once added behind a `PartIDLocked=F`, goes when that lock changes.
fn set_lock(p: &mut tr_model::sch::Props, lock: PartLock, on: bool) {
    if lock.is_set(p) == on {
        return;
    }
    let (designator, part) = (PartLock::Designator.key(), PartLock::Part.key());
    let pos = |p: &tr_model::sch::Props, k: &str| {
        p.0.iter()
            .position(|(have, _)| have.eq_ignore_ascii_case(k))
    };
    let part_on = match lock {
        PartLock::Part => on,
        PartLock::Designator => PartLock::Part.is_set(p),
    };
    if lock == PartLock::Part || pos(p, part).is_none() {
        let at = pos(p, part)
            .or_else(|| pos(p, designator).map(|i| i + 1))
            .or_else(|| pos(p, "DesignItemId"))
            .unwrap_or(p.0.len());
        p.remove(part);
        let value = if part_on { "T" } else { "F" };
        p.0.insert(at, (part.to_string(), value.to_string()));
    }
    if lock == PartLock::Designator {
        p.remove(designator);
        if on {
            let at = pos(p, part).unwrap_or(p.0.len());
            p.0.insert(at, (designator.to_string(), "T".to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::SchObject;

    /// A component with a designator (and Comment) at `(x, y)` mil.
    fn comp(
        sheet: &mut Sheet,
        x: f64,
        y: f64,
        des: &str,
        lib: &str,
        parts: i32,
        part: i32,
    ) -> SchId {
        let id = SchId(sheet.objects.len() as u32);
        let mut c = SchObject::new(id, SchKind::Component);
        c.location = Point::new(mil(x), mil(y));
        c.part_count = parts + 1;
        c.current_part = part;
        c.props.set("LibReference", lib);
        sheet.objects.push(c);
        let mut d = SchObject::new(SchId(sheet.objects.len() as u32), SchKind::Designator);
        d.owner = Some(id);
        d.location = Point::new(mil(x + 20.0), mil(y + 10.0));
        d.text = des.to_string();
        sheet.objects.push(d);
        let mut m = SchObject::new(SchId(sheet.objects.len() as u32), SchKind::Parameter);
        m.owner = Some(id);
        m.name = "Comment".into();
        m.text = lib.to_string();
        sheet.objects.push(m);
        id
    }

    fn sheet() -> Sheet {
        Sheet {
            file_name: "A.SchDoc".into(),
            width: mil(11000.0),
            height: mil(8500.0),
            fonts: Vec::new(),
            snap_grid: mil(10.0),
            visible_grid: mil(10.0),
            area_color: 0,
            border: false,
            objects: vec![SchObject::new(SchId(0), SchKind::Sheet)],
            header: Default::default(),
            raw_header: None,
            additional: Vec::new(),
        }
    }

    fn names(c: &[Change]) -> Vec<String> {
        c.iter()
            .map(|c| {
                if c.part > 1 || c.designator.starts_with('U') {
                    format!("{}{}", c.designator, tr_model::sch::part_suffix(c.part))
                } else {
                    c.designator.clone()
                }
            })
            .collect()
    }

    /// 2 × 2 grid of R?: every order gives its own numbering.
    #[test]
    fn the_four_orders() {
        let mut sh = sheet();
        // a = bottom left, b = top left, c = bottom right, d = top right
        for (x, y) in [
            (100.0, 100.0),
            (100.0, 500.0),
            (500.0, 100.0),
            (500.0, 500.0),
        ] {
            comp(&mut sh, x, y, "R?", "RES", 1, 1);
        }
        let parts = collect(&sh, 0, LocationOf::Part, &[]);
        let rows = vec![SheetSettings::new("A.SchDoc", 1)];
        let cur = current(&parts);
        for (o, want) in [
            (Order::UpThenAcross, ["R1", "R2", "R3", "R4"]),
            (Order::DownThenAcross, ["R2", "R1", "R4", "R3"]),
            (Order::AcrossThenUp, ["R1", "R3", "R2", "R4"]),
            (Order::AcrossThenDown, ["R3", "R1", "R4", "R2"]),
        ] {
            let s = Settings {
                order: o,
                ..Default::default()
            };
            assert_eq!(names(&propose(&parts, &cur, &s, &rows)), want, "{o:?}");
        }
    }

    /// A part whose symbol is drawn with a curve or a polygon counts from where it lies: such a line has no location.
    #[test]
    fn a_part_drawn_with_points_is_taken_from_its_own_place() {
        let mut sh = sheet();
        for (x, kind) in [(2000.0, SchKind::Rectangle), (4000.0, SchKind::Polyline)] {
            let owner = comp(&mut sh, x, 5000.0, "R?", "RES", 1, 1);
            let mut o = SchObject::new(SchId(sh.objects.len() as u32), kind);
            o.owner = Some(owner);
            let (a, b) = (
                Point::new(mil(x), mil(5000.0)),
                Point::new(mil(x + 100.0), mil(5100.0)),
            );
            if kind == SchKind::Rectangle {
                (o.location, o.corner) = (a, Some(b));
            } else {
                o.points = vec![a, b];
            }
            let want = Point::new(mil(x + 50.0), mil(5050.0));
            sh.objects.push(o);
            assert_eq!(part_centre(&sh, owner), Some(want), "{kind:?}");
        }
    }

    /// KB-0022: R1 kept, the R? get the free numbers in order, C? its own counter, the U? parts of a two-part part
    /// share one designator; locked designators and excluded sheets are not touched.
    #[test]
    fn existing_kept_packages_filled_locks_honoured() {
        let mut a = sheet();
        comp(&mut a, 100.0, 500.0, "R1", "RES", 1, 1);
        comp(&mut a, 200.0, 500.0, "R?", "RES", 1, 1);
        comp(&mut a, 300.0, 500.0, "R?", "RES", 1, 1);
        comp(&mut a, 400.0, 500.0, "C?", "CAP", 1, 1);
        comp(&mut a, 100.0, 300.0, "U?", "DUAL", 2, 1);
        comp(&mut a, 200.0, 300.0, "U?", "DUAL", 2, 1);
        let lk = comp(&mut a, 300.0, 300.0, "R?", "RES", 1, 1);
        a.objects[lk.0 as usize].props.set("DesignatorLocked", "T");
        let mut b = sheet();
        comp(&mut b, 100.0, 100.0, "R?", "RES", 1, 1);
        let mut parts = collect(&a, 0, LocationOf::Designator, &[]);
        parts.extend(collect(&b, 1, LocationOf::Designator, &[]));
        let mut rows = vec![SheetSettings::new("A", 1), SheetSettings::new("B", 2)];
        let s = Settings {
            order: Order::AcrossThenDown,
            ..Default::default()
        };
        let got = propose(&parts, &current(&parts), &s, &rows);
        assert_eq!(
            names(&got),
            ["R1", "R2", "R3", "C1", "U1A", "U1B", "R?", "R4"]
        );
        rows[1].include = false;
        let got = propose(&parts, &current(&parts), &s, &rows);
        assert_eq!(got[7].designator, "R?", "excluded sheet untouched");
        // start index + suffix on sheet B
        rows[1].include = true;
        rows[1].start_index = Some(100);
        rows[1].suffix = "_B".into();
        let got = propose(&parts, &current(&parts), &s, &rows);
        assert_eq!(got[7].designator, "R100_B");
    }

    /// Packing: an existing U1 with part A gets the free part B; a locked part keeps its sub-part; Per Sheet does not
    /// pack across sheets, Whole Project does; None gives every part its own designator.
    #[test]
    fn packages() {
        let mut a = sheet();
        comp(&mut a, 100.0, 500.0, "U1", "DUAL", 2, 1);
        comp(&mut a, 200.0, 500.0, "U?", "DUAL", 2, 1);
        let lk = comp(&mut a, 300.0, 500.0, "U?", "DUAL", 2, 2);
        a.objects[lk.0 as usize].props.set("PartIDLocked", "T");
        let mut b = sheet();
        comp(&mut b, 100.0, 100.0, "U?", "DUAL", 2, 1);
        let mut parts = collect(&a, 0, LocationOf::Designator, &[]);
        parts.extend(collect(&b, 1, LocationOf::Designator, &[]));
        let rows = vec![SheetSettings::new("A", 1), SheetSettings::new("B", 2)];
        let mut s = Settings {
            order: Order::AcrossThenDown,
            packages: Packages::PerSheet,
            ..Default::default()
        };
        let got = propose(&parts, &current(&parts), &s, &rows);
        // U? at 200 joins U1 as B; locked B at 300 cannot join U1 (B taken) → U2 part B; sheet B → U3 A
        assert_eq!(names(&got), ["U1A", "U1B", "U2B", "U3A"]);
        s.packages = Packages::WholeProject;
        let got = propose(&parts, &current(&parts), &s, &rows);
        assert_eq!(names(&got), ["U1A", "U1B", "U2B", "U2A"]);
        s.packages = Packages::None;
        let got = propose(&parts, &current(&parts), &s, &rows);
        assert_eq!(names(&got), ["U1A", "U2A", "U3B", "U4A"]);
    }

    /// P-schematic-0013: the Matching Options decide who shares a package – a parameter with different values
    /// splits, a part lacking a strict parameter is never packed, lacking a non-strict one packs with the others that
    /// lack it; no matching parameter = any two parts of the same prefix and part count pack.
    #[test]
    fn matching_parameters_and_strictly() {
        let mut a = sheet();
        let u1 = comp(&mut a, 100.0, 500.0, "U?", "DUAL", 2, 1);
        let u2 = comp(&mut a, 200.0, 500.0, "U?", "DUAL", 2, 1);
        let u3 = comp(&mut a, 300.0, 500.0, "U?", "DUAL", 2, 1);
        let u4 = comp(&mut a, 400.0, 500.0, "U?", "DUAL", 2, 1);
        // a Value parameter on the first two only, different on the third → u1+u2 share, u3 / u4 differ
        let add = |sh: &mut Sheet, owner: SchId, v: &str| {
            let mut m = SchObject::new(SchId(sh.objects.len() as u32), SchKind::Parameter);
            m.owner = Some(owner);
            m.name = "Value".into();
            m.text = v.into();
            sh.objects.push(m);
        };
        add(&mut a, u1, "1k");
        add(&mut a, u2, "1k");
        add(&mut a, u3, "2k");
        let _ = u4;
        let parts = collect(&a, 0, LocationOf::Designator, &[]);
        let rows = vec![SheetSettings::new("A", 1)];
        let cur = current(&parts);
        let mut s = Settings {
            order: Order::AcrossThenDown,
            ..Default::default()
        };
        assert_eq!(s.matching, default_matching());
        // default (Comment + Library Reference): all four pack in pairs
        assert_eq!(
            names(&propose(&parts, &cur, &s, &rows)),
            ["U1A", "U1B", "U2A", "U2B"]
        );
        s.matching.push(MatchParam {
            name: "Value".into(),
            strict: false,
        });
        // Value 1k / 1k pack; 2k alone; u4 has no Value – not strict: it would pack with another part lacking it
        assert_eq!(
            names(&propose(&parts, &cur, &s, &rows)),
            ["U1A", "U1B", "U2A", "U3A"]
        );
        s.matching.last_mut().unwrap().strict = true;
        // strictly: u4 (no Value) is never packed – still its own package
        let got = propose(&parts, &cur, &s, &rows);
        assert_eq!(names(&got), ["U1A", "U1B", "U2A", "U3A"]);
        // two parts both lacking Value: packed without Strictly, apart with it
        let mut b = sheet();
        comp(&mut b, 100.0, 500.0, "U?", "DUAL", 2, 1);
        comp(&mut b, 200.0, 500.0, "U?", "DUAL", 2, 1);
        let pb = collect(&b, 0, LocationOf::Designator, &[]);
        let cb = current(&pb);
        assert_eq!(names(&propose(&pb, &cb, &s, &rows)), ["U1A", "U2A"]);
        s.matching.last_mut().unwrap().strict = false;
        assert_eq!(names(&propose(&pb, &cb, &s, &rows)), ["U1A", "U1B"]);
        // no matching parameters at all: parts of different libraries pack too
        let mut c = sheet();
        comp(&mut c, 100.0, 500.0, "U?", "DUAL", 2, 1);
        comp(&mut c, 200.0, 500.0, "U?", "OTHER", 2, 1);
        let pc = collect(&c, 0, LocationOf::Designator, &[]);
        let cc = current(&pc);
        assert_eq!(
            names(&propose(
                &pc,
                &cc,
                &Settings {
                    order: Order::AcrossThenDown,
                    ..Default::default()
                },
                &rows
            )),
            ["U1A", "U2A"]
        );
        let none = Settings {
            order: Order::AcrossThenDown,
            matching: Vec::new(),
            ..Default::default()
        };
        assert_eq!(names(&propose(&pc, &cc, &none, &rows)), ["U1A", "U1B"]);
    }

    /// P-schematic-0012: Replace Sub-Parts off – every unannotated part keeps its sub-part, as if locked.
    #[test]
    fn replace_sub_parts_off_keeps_sub_parts() {
        let mut a = sheet();
        comp(&mut a, 100.0, 500.0, "U?", "DUAL", 2, 1);
        comp(&mut a, 200.0, 500.0, "U?", "DUAL", 2, 1);
        comp(&mut a, 300.0, 500.0, "U?", "DUAL", 2, 2);
        let parts = collect(&a, 0, LocationOf::Designator, &[]);
        let rows = vec![SheetSettings::new("A", 1)];
        let cur = current(&parts);
        let mut s = Settings {
            order: Order::AcrossThenDown,
            ..Default::default()
        };
        assert_eq!(
            names(&propose(&parts, &cur, &s, &rows)),
            ["U1A", "U1B", "U2A"]
        );
        s.replace_sub_parts = false;
        // A, A, B: the second A cannot join U1 (A taken) → U2A; the B joins U1
        assert_eq!(
            names(&propose(&parts, &cur, &s, &rows)),
            ["U1A", "U2A", "U1B"]
        );
    }

    /// Reset All keeps locked designators; Reset Duplicates keeps the first of each duplicate (KB-0461).
    #[test]
    fn resets() {
        let mut a = sheet();
        comp(&mut a, 100.0, 500.0, "R7", "RES", 1, 1);
        comp(&mut a, 200.0, 500.0, "R7", "RES", 1, 1);
        let lk = comp(&mut a, 300.0, 500.0, "R3", "RES", 1, 1);
        a.objects[lk.0 as usize].props.set("DesignatorLocked", "T");
        comp(&mut a, 400.0, 500.0, "R3", "RES", 1, 1);
        let parts = collect(&a, 0, LocationOf::Designator, &[]);
        let rows = vec![SheetSettings::new("A", 1)];
        let s = Settings {
            order: Order::AcrossThenDown,
            ..Default::default()
        };
        let cur = current(&parts);
        assert_eq!(names(&reset(&parts, &cur, &rows)), ["R?", "R?", "R3", "R?"]);
        let d = reset_duplicates(&parts, &cur, &s, &rows);
        assert_eq!(names(&d), ["R7", "R?", "R3", "R?"]);
        // after the duplicate reset an update gives the next free numbers
        assert_eq!(
            names(&propose(&parts, &d, &s, &rows)),
            ["R7", "R1", "R3", "R2"]
        );
    }

    /// Only Selected Parts / Ignore Selected Parts.
    #[test]
    fn scope_by_selection() {
        let mut a = sheet();
        let r1 = comp(&mut a, 100.0, 500.0, "R?", "RES", 1, 1);
        comp(&mut a, 200.0, 500.0, "R?", "RES", 1, 1);
        let parts = collect(&a, 0, LocationOf::Designator, &[r1]);
        let mut rows = vec![SheetSettings::new("A", 1)];
        let s = Settings {
            order: Order::AcrossThenDown,
            ..Default::default()
        };
        rows[0].scope = Scope::OnlySelected;
        assert_eq!(
            names(&propose(&parts, &current(&parts), &s, &rows)),
            ["R1", "R?"]
        );
        rows[0].scope = Scope::IgnoreSelected;
        assert_eq!(
            names(&propose(&parts, &current(&parts), &s, &rows)),
            ["R?", "R1"]
        );
    }

    /// apply writes text, sub-part and lock flags as one undo step; undo restores.
    #[test]
    fn apply_is_one_undo_step() {
        let mut a = sheet();
        let u = comp(&mut a, 100.0, 500.0, "U?", "DUAL", 2, 1);
        a.objects[u.0 as usize].props.set("Color", "128");
        a.objects[u.0 as usize].props.set("DesignItemId", "DUAL");
        let parts = collect(&a, 0, LocationOf::Designator, &[]);
        let mut ed = SheetEditor::new(a);
        let e = PartEdit {
            component: parts[0].component,
            designator_obj: parts[0].designator_obj,
            designator: "U5".into(),
            part: 2,
            designator_locked: true,
            part_locked: true,
        };
        assert_eq!(apply(&mut ed, std::slice::from_ref(&e), "Annotate"), 1);
        let c = ed.sheet.get(u).unwrap();
        assert_eq!(c.current_part, 2);
        let keys: Vec<&str> = c.props.0.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "LibReference",
                "Color",
                "DesignatorLocked",
                "PartIDLocked",
                "DesignItemId"
            ]
        );
        assert_eq!(ed.sheet.get(parts[0].designator_obj).unwrap().text, "U5");
        assert_eq!(ed.undo_label(), Some("Annotate"));
        assert_eq!(
            apply(&mut ed, &[e], "Annotate"),
            0,
            "nothing left to change"
        );
        assert!(ed.undo());
        assert!(!ed.can_undo());
        assert_eq!(ed.sheet.get(parts[0].designator_obj).unwrap().text, "U?");
        assert!(!ed.sheet.get(u).unwrap().props.flag("DesignatorLocked"));
    }

    /// One lock at a time, from any order; the keys stand where original files have them.
    #[test]
    fn part_locks_are_one_step_and_keep_the_key_order() {
        let mut a = sheet();
        let u = comp(&mut a, 100.0, 500.0, "U1", "DUAL", 2, 1);
        let v = comp(&mut a, 900.0, 500.0, "U2", "DUAL", 2, 1);
        for id in [u, v] {
            a.objects[id.0 as usize].props.set("Color", "128");
            a.objects[id.0 as usize].props.set("DesignItemId", "DUAL");
        }
        let mut ed = SheetEditor::new(a);
        let before = ed.sheet.objects.clone();
        set_part_lock(&mut ed, &[u, v], PartLock::Part, true);
        assert_eq!(ed.undo_label(), Some("Lock Part"));
        set_part_lock(&mut ed, &[u], PartLock::Designator, true);
        let keys = |ed: &SheetEditor, id| -> Vec<String> {
            let c = ed.sheet.get(id).unwrap();
            c.props.0.iter().map(|(k, _)| k.clone()).collect()
        };
        assert_eq!(
            keys(&ed, u)[1..],
            ["Color", "DesignatorLocked", "PartIDLocked", "DesignItemId"]
        );
        assert_eq!(keys(&ed, v)[1..], ["Color", "PartIDLocked", "DesignItemId"]);
        let steps = ed.undo_depth();
        set_part_lock(&mut ed, &[u], PartLock::Designator, true);
        assert_eq!(ed.undo_depth(), steps, "already locked: nothing to undo");
        // both parts in one step, although only one of them has the lock of the designator
        set_part_lock(&mut ed, &[u, v], PartLock::Designator, true);
        assert_eq!(ed.undo_depth(), steps + 1);
        for _ in 0..3 {
            assert!(ed.undo());
        }
        assert!(!ed.can_undo());
        assert_eq!(ed.sheet.objects, before);
        set_part_lock(&mut ed, &[u], PartLock::Part, false);
        assert!(!ed.can_undo(), "not locked: nothing to do");
    }

    /// Original files carry `PartIDLocked=F` on every unlocked part: locking changes that key, it adds no second one.
    #[test]
    fn a_lock_key_that_is_off_is_changed_in_place() {
        let mut a = sheet();
        let u = comp(&mut a, 100.0, 500.0, "U1", "DUAL", 2, 1);
        for (k, v) in [("PartIDLocked", "F"), ("DesignItemId", "DUAL")] {
            a.objects[u.0 as usize].props.set(k, v);
        }
        let mut ed = SheetEditor::new(a);
        let keys = |ed: &SheetEditor| -> Vec<String> {
            let c = ed.sheet.get(u).unwrap();
            c.props.0[1..]
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect()
        };
        let off = keys(&ed);
        assert_eq!(off, ["PartIDLocked=F", "DesignItemId=DUAL"]);
        set_part_lock(&mut ed, &[u], PartLock::Part, true);
        assert_eq!(keys(&ed), ["PartIDLocked=T", "DesignItemId=DUAL"]);
        assert!(PartLock::Part.is_on(ed.sheet.get(u).unwrap()));
        set_part_lock(&mut ed, &[u], PartLock::Designator, true);
        assert_eq!(
            keys(&ed),
            ["DesignatorLocked=T", "PartIDLocked=T", "DesignItemId=DUAL"]
        );
        set_part_lock(&mut ed, &[u], PartLock::Part, false);
        set_part_lock(&mut ed, &[u], PartLock::Designator, false);
        assert_eq!(keys(&ed), off);
        // a file with the second key Annotate once added: the next change of the lock leaves one
        ed.modify(u, "Test", |c| {
            c.props.0.push(("PartIDLocked".into(), "T".into()));
        });
        set_part_lock(&mut ed, &[u], PartLock::Part, true);
        assert_eq!(keys(&ed), ["PartIDLocked=T", "DesignItemId=DUAL"]);
        set_part_lock(&mut ed, &[u], PartLock::Part, false);
        assert_eq!(keys(&ed), off);
    }

    /// Measured: a locked designator without a key for the sub-part locks the sub-part as well. So the lock of the
    /// designator alone writes `PartIDLocked=F`, and a file without that key reads as both locked.
    #[test]
    fn the_lock_of_the_designator_alone_leaves_the_sub_part_open() {
        let mut a = sheet();
        let u = comp(&mut a, 100.0, 500.0, "U1", "DUAL", 2, 1);
        let v = comp(&mut a, 900.0, 500.0, "U2", "DUAL", 2, 1);
        let w = comp(&mut a, 1700.0, 500.0, "U3", "DUAL", 2, 1);
        for id in [v, w] {
            a.objects[id.0 as usize].props.set("DesignatorLocked", "T");
        }
        for id in [u, v, w] {
            a.objects[id.0 as usize].props.set("DesignItemId", "DUAL");
        }
        let mut ed = SheetEditor::new(a);
        let keys = |ed: &SheetEditor, id: SchId| -> Vec<String> {
            let c = ed.sheet.get(id).unwrap();
            c.props.0[1..]
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect()
        };
        let on = |ed: &SheetEditor, id: SchId| {
            let c = ed.sheet.get(id).unwrap();
            (PartLock::Designator.is_on(c), PartLock::Part.is_on(c))
        };
        assert_eq!((on(&ed, u), on(&ed, v)), ((false, false), (true, true)));
        let parts = collect(&ed.sheet, 0, LocationOf::Designator, &[]);
        assert!(parts[1].part_locked, "Annotate reads the same");
        set_part_lock(&mut ed, &[u], PartLock::Designator, true);
        assert_eq!(on(&ed, u), (true, false));
        assert_eq!(
            keys(&ed, u),
            ["DesignatorLocked=T", "PartIDLocked=F", "DesignItemId=DUAL"]
        );
        // unlocking the designator keeps the sub-part as it was, unlocking the sub-part keeps the designator
        set_part_lock(&mut ed, &[v], PartLock::Designator, false);
        assert_eq!(on(&ed, v), (false, true));
        assert_eq!(keys(&ed, v), ["PartIDLocked=T", "DesignItemId=DUAL"]);
        set_part_lock(&mut ed, &[w], PartLock::Part, false);
        assert_eq!(on(&ed, w), (true, false));
        assert_eq!(
            keys(&ed, w),
            ["DesignatorLocked=T", "PartIDLocked=F", "DesignItemId=DUAL"]
        );
    }

    #[test]
    fn split_and_prefix() {
        assert_eq!(split("R12"), ("R", Some(12), ""));
        assert_eq!(split("U3_A"), ("U", Some(3), "_A"));
        assert_eq!(split("R?"), ("R?", None, ""));
        assert_eq!(prefix("R?"), "R");
        assert_eq!(prefix("C10"), "C");
        assert!(unannotated("R?") && unannotated("TP") && !unannotated("R1"));
    }
}
