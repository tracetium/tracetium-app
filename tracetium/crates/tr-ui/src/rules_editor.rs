//! PCB Rules and Constraints Editor (Q-041 phase 6, spec §4.1): Design › Rules… (D, R).
//!
//! The window works on a copy of the board's rule records ([`RulesEditor`]): New Rule, Duplicate, Delete, the
//! priorities, the scopes (drop-downs or a custom query that is checked while it is typed) and the values of a rule
//! are pending edits – new rules are bold, changed ones bold with `*`, deleted ones struck through, invalid ones red
//! up to their category – until Apply or OK writes them to the board as ONE undo step ("Edit Design Rules").
//!
//! A rule is its file record (`Rule::raw`, key / value pairs in file order): the editor changes only the keys the
//! user touched, shows a field only for a key the record carries (`tr_model::rule_fields`) and lists every other
//! stored key as it is. A rule without a record (not from a board file) is listed but cannot be edited.
//! The pending rules are compiled against the board's objects (`tr_check::RuleSet::compile_rules`) for the Test
//! Queries line, the "never applied" note and the scope notes.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_check::{BoardFacts, RuleSet};
use tr_model::rule_fields::{self as rf, FieldKind};
use tr_model::rule_record::{bool_text, set_key};
use tr_model::{
    Board, Coord, DrcList, Rule, RuleCategory, RuleId, RuleType, RuleUse, SimpleScope, RULE_TYPES,
};

type Record = Vec<(String, String)>;

mod component_clearance;

fn get<'a>(raw: &'a [(String, String)], key: &str) -> Option<&'a str> {
    raw.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

/// Pending state of a rule (how the tree and the grid draw it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleState {
    Clean,
    New,
    Modified,
    Deleted,
}

/// One rule of the working copy.
#[derive(Debug, Clone)]
pub struct WorkRule {
    /// Stable inside the window (the board's ids do not exist for new rules).
    pub key: u32,
    /// The rule on the board; `None` = created in this window.
    pub id: Option<RuleId>,
    pub ty: RuleType,
    pub ordinal: Option<u16>,
    /// The record as it will be written.
    pub raw: Record,
    /// The record when the window was opened.
    pub original: Option<Record>,
    pub deleted: bool,
    /// A rule without a file record: listed, not editable (name, priority and scopes as the board holds them).
    pub fixed: Option<Box<Rule>>,
}

impl WorkRule {
    pub fn name(&self) -> &str {
        match &self.fixed {
            Some(r) => &r.name,
            None => get(&self.raw, "NAME").unwrap_or(""),
        }
    }
    pub fn enabled(&self) -> bool {
        match &self.fixed {
            Some(r) => r.enabled,
            None => !get(&self.raw, "ENABLED").is_some_and(|v| v.eq_ignore_ascii_case("FALSE")),
        }
    }
    pub fn priority(&self) -> u32 {
        match &self.fixed {
            Some(r) => r.priority,
            None => get(&self.raw, "PRIORITY")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(1),
        }
    }
    /// Scope text (`n` = 1 or 2).
    pub fn scope(&self, n: u8) -> String {
        let key = if n == 2 {
            "SCOPE2EXPRESSION"
        } else {
            "SCOPE1EXPRESSION"
        };
        match &self.fixed {
            Some(_) => "–".to_string(),
            None => get(&self.raw, key).unwrap_or("All").to_string(),
        }
    }
    pub fn comment(&self) -> &str {
        get(&self.raw, "COMMENT").unwrap_or("")
    }
    pub fn state(&self) -> RuleState {
        if self.deleted {
            RuleState::Deleted
        } else if self.original.is_none() && self.fixed.is_none() {
            RuleState::New
        } else if self.original.as_ref().is_some_and(|o| *o != self.raw) {
            RuleState::Modified
        } else {
            RuleState::Clean
        }
    }
    pub fn binary(&self) -> bool {
        self.ty.info().is_none_or(|i| i.binary)
    }
    /// Short text of the rule's values for the summary grid (window units). A rule type without editable value fields
    /// (Routing Layers, Length, Matched Lengths, Un-Connected Pin, …, and kinds the editor does not know) is described by
    /// [`crate::rule_value`] – the sentence MCP get_rules gives (R-Q-115: the cell was empty).
    pub fn attributes(&self, mil: bool, layer_keys: &[(String, u8)]) -> String {
        if self.fixed.is_some() {
            return "not from a board file record".into();
        }
        let mut parts: Vec<String> = Vec::new();
        if matches!(
            self.ty,
            RuleType::Clearance | RuleType::BoardOutlineClearance
        ) {
            parts.push(format!(
                "Clearance = {}",
                fmt_len(rf::clearance_generic(&self.raw), mil)
            ));
            let n = rf::clearance_cells(&self.raw).len();
            if n > 0 {
                parts.push(format!("{n} object pairs differ"));
            }
        }
        let pre = rf::prefixes(&self.ty);
        for f in rf::fields(&self.ty) {
            let key = match pre.first() {
                Some((p, _)) if get(&self.raw, f.key).is_none() => format!("{p}.{}", f.key),
                _ => f.key.to_string(),
            };
            let Some(v) = get(&self.raw, &key) else {
                continue;
            };
            let v = match f.kind {
                FieldKind::Length => fmt_len(tr_model::rule_record::parse_length(v), mil),
                FieldKind::Bool | FieldKind::Flag => {
                    if v.trim().eq_ignore_ascii_case("TRUE") {
                        "yes".into()
                    } else {
                        "no".into()
                    }
                }
                _ => v.to_string(),
            };
            parts.push(format!("{} = {v}", f.label));
            if parts.len() >= 4 {
                break;
            }
        }
        if parts.is_empty() {
            return crate::rule_value(&tr_model::rule_record::kind_of(&self.raw, layer_keys));
        }
        parts.join(" · ")
    }
}

/// What is selected in the tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Node {
    Root,
    Category(RuleCategory),
    Type(RuleType),
    Rule(u32),
}

/// What the compiled pending rules say about one rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleAnalysis {
    /// Objects scope 1 selects, objects it is not evaluated for; `None` = the scope does not parse.
    pub scope1: Option<(usize, usize)>,
    /// Binary rule types only.
    pub scope2: Option<(usize, usize)>,
    /// Unary rule types: objects this rule is the applied (highest matching) rule for.
    pub wins: Option<usize>,
    /// The higher rule that takes every object of this one.
    pub shadowed_by: Option<String>,
    /// Scope notes (unknown name with "did you mean", "not evaluated for n of m objects").
    pub notes: Vec<String>,
}

/// The pending rules compiled against the board's objects.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub objects: usize,
    pub rules: HashMap<u32, RuleAnalysis>,
    pub ms: f64,
}

/// The Edit Rule Priorities window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Priorities {
    pub ty: RuleType,
    pub selected: Option<u32>,
}

/// A question the window asks before it goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    /// Apply / OK with things the user should see first (invalid rules by name, a type left without a rule).
    Apply { close: bool, lines: Vec<String> },
    /// Cancel / Esc / × with pending edits.
    Discard,
}

/// One value of a rule's Constraints form ([`RulesEditor::form_fields`]).
#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    /// The key as the record spells it (with its object-kind or layer prefix), or [`CLEARANCE_FIELD`].
    pub key: String,
    /// The form's label.
    pub label: String,
    pub kind: FieldKind,
    /// The value as the record stores it.
    pub value: String,
}

/// [`FormField::key`] of the clearance form's Minimum Clearance (stored in several record keys at once).
pub const CLEARANCE_FIELD: &str = "CLEARANCE";

/// Spellings of a Clearance rule's net scope seen in files (a third documented one has no file sample).
pub const NET_SCOPES: &[&str] = &["DifferentNets", "AnyNet"];

/// State of the open rules editor.
#[derive(Debug, Clone)]
pub struct RulesEditor {
    pub doc: String,
    pub rules: Vec<WorkRule>,
    next_key: u32,
    pub selected: Node,
    /// Rows selected in the summary grid (Shift / Ctrl).
    pub grid: BTreeSet<u32>,
    grid_anchor: Option<u32>,
    pub search: String,
    /// Window units (Ctrl+Q); starts with the board's units.
    pub mil: bool,
    collapsed: BTreeSet<String>,
    pub priorities: Option<Priorities>,
    pub confirm: Option<Confirm>,
    /// Scopes the user switched to Custom Query although their text is a simple form.
    custom: BTreeSet<(u32, u8)>,
    /// Clearance form: the object-kind matrix is shown.
    pub advanced: bool,
    /// Selected cells of the matrix (row, column; row ≥ column).
    pub cells: BTreeSet<(usize, usize)>,
    cell_anchor: Option<(usize, usize)>,
    /// Value typed for the selected cells.
    pub cell_text: String,
    reveal_matrix: bool,
    // ---- what the drop-downs and notes need from the board (read when the window opens / re-reads)
    pub nets: Vec<String>,
    pub net_classes: Vec<String>,
    pub layers: Vec<String>,
    copper: u8,
    copper_names: Vec<String>,
    layer_keys: Vec<(String, u8)>,
    stackup: tr_model::Stackup,
    /// Rule types this version checks that the board's Design Rule Checker options do not tick for Batch.
    pub batch_off: BTreeSet<RuleType>,
    /// Signature of the board's rules the copy was read from (the board can change under the window: undo).
    base: u64,
    generation: u64,
    analysis: Option<(u64, Analysis)>,
    changed_at: f64,
    /// A message for the line above the buttons (what Apply did, why a command did nothing).
    pub status: String,
    /// Set for the board of a KiCad project, whose rules are a view of the project file's values: the line shown
    /// under the search row (where the rules came from). Apply / OK take only edits that file has a place for.
    pub kicad_line: Option<String>,
}

/// Length in the window's units: `0.254 mm` / `10 mil`.
pub fn fmt_len(c: Coord, mil: bool) -> String {
    let (v, unit, decimals) = if mil {
        (tr_model::units::to_mil(c), "mil", 3)
    } else {
        (tr_model::units::to_mm(c), "mm", 4)
    };
    let s = format!("{v:.decimals$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{} {unit}", if s == "-0" { "0" } else { s })
}

fn rules_signature(b: &Board) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for r in b.rules().iter().filter(|r| !r.is_derived()) {
        r.id.0.hash(&mut h);
        r.raw.hash(&mut h);
        r.name.hash(&mut h);
        r.priority.hash(&mut h);
        r.enabled.hash(&mut h);
    }
    h.finish()
}

fn type_order(ty: &RuleType) -> usize {
    RULE_TYPES
        .iter()
        .position(|i| &i.ty == ty)
        .unwrap_or(RULE_TYPES.len())
}

fn category_of(ty: &RuleType) -> Option<RuleCategory> {
    ty.info().map(|i| i.category)
}

impl RulesEditor {
    /// A working copy of the rules of `board`.
    pub fn open(doc: &str, board: &Board, mil: bool) -> RulesEditor {
        let mut e = RulesEditor {
            doc: doc.to_string(),
            rules: Vec::new(),
            next_key: 1,
            selected: Node::Root,
            grid: BTreeSet::new(),
            grid_anchor: None,
            search: String::new(),
            mil,
            collapsed: BTreeSet::new(),
            priorities: None,
            confirm: None,
            custom: BTreeSet::new(),
            advanced: false,
            cells: BTreeSet::new(),
            cell_anchor: None,
            cell_text: String::new(),
            reveal_matrix: false,
            nets: Vec::new(),
            net_classes: Vec::new(),
            layers: Vec::new(),
            copper: 0,
            copper_names: Vec::new(),
            layer_keys: Vec::new(),
            stackup: board.stackup().clone(),
            batch_off: BTreeSet::new(),
            base: 0,
            generation: 0,
            analysis: None,
            changed_at: 0.0,
            status: String::new(),
            kicad_line: None,
        };
        e.read(board);
        e
    }

    /// (Re)read the rules and the name lists from the board; pending edits are dropped. The selection is kept by
    /// rule name where the rule still exists.
    pub fn read(&mut self, board: &Board) {
        let selected_name = match &self.selected {
            Node::Rule(k) => self.rule(*k).map(|r| (r.ty.clone(), r.name().to_string())),
            _ => None,
        };
        self.rules.clear();
        self.custom.clear();
        self.grid.clear();
        self.grid_anchor = None;
        let mut list: Vec<&Rule> = board.rules().iter().filter(|r| !r.is_derived()).collect();
        list.sort_by_key(|r| (type_order(&r.rule_type()), r.priority, r.id));
        for r in list {
            let key = self.next_key;
            self.next_key += 1;
            let file = !r.raw.is_empty();
            self.rules.push(WorkRule {
                key,
                id: Some(r.id),
                ty: r.rule_type(),
                ordinal: r.ordinal,
                raw: r.raw.clone(),
                original: file.then(|| r.raw.clone()),
                deleted: false,
                fixed: (!file).then(|| Box::new(r.clone())),
            });
        }
        if let Some((ty, name)) = selected_name {
            self.selected = self
                .rules
                .iter()
                .find(|r| r.ty == ty && r.name() == name)
                .map_or(Node::Type(ty), |r| Node::Rule(r.key));
        }
        let mut nets: Vec<String> = board.nets().iter().map(|n| n.name.clone()).collect();
        nets.sort();
        self.nets = nets;
        let mut classes: Vec<String> = board.net_classes().iter().map(|c| c.name.clone()).collect();
        classes.sort();
        self.net_classes = classes;
        self.stackup = board.stackup().clone();
        self.copper = board.copper_count();
        self.copper_names = (0..self.copper)
            .map(|i| board.stackup().layer_name(tr_model::Layer::Copper(i)))
            .collect();
        let mut layers = self.copper_names.clone();
        layers.push(board.stackup().layer_name(tr_model::Layer::MultiLayer));
        self.layers = layers;
        self.layer_keys = board.rule_layer_keys().to_vec();
        let o = board.drc_options();
        self.batch_off = RULE_TYPES
            .iter()
            .filter(|i| {
                i.usage == RuleUse::Checked && o.ticked(DrcList::Batch, &i.ty) == Some(false)
            })
            .map(|i| i.ty.clone())
            .collect();
        self.base = rules_signature(board);
        self.touch();
    }

    fn touch(&mut self) {
        self.generation += 1;
    }

    /// The board's rules are no longer the ones this copy was read from (undo / redo under the open window).
    pub fn stale(&self, board: &Board) -> bool {
        rules_signature(board) != self.base
    }

    pub fn rule(&self, key: u32) -> Option<&WorkRule> {
        self.rules.iter().find(|r| r.key == key)
    }
    fn rule_mut(&mut self, key: u32) -> Option<&mut WorkRule> {
        self.rules.iter_mut().find(|r| r.key == key)
    }
    /// Key of the (not deleted) rule with this name.
    pub fn key_of(&self, name: &str) -> Option<u32> {
        self.rules
            .iter()
            .find(|r| !r.deleted && r.name() == name)
            .map(|r| r.key)
    }

    /// The rules of a type: live ones in priority order, then the ones pending deletion.
    pub fn of_type(&self, ty: &RuleType) -> Vec<&WorkRule> {
        let mut v: Vec<&WorkRule> = self.rules.iter().filter(|r| &r.ty == ty).collect();
        v.sort_by_key(|r| (r.deleted, r.priority(), r.key));
        v
    }

    /// Rule types that have rules, in catalogue order (unknown kinds last).
    pub fn types(&self) -> Vec<RuleType> {
        let mut v: Vec<RuleType> = self.rules.iter().map(|r| r.ty.clone()).collect();
        v.sort_by_key(|t| (type_order(t), t.display_name().to_string()));
        v.dedup();
        v
    }

    /// There is something to apply.
    pub fn pending(&self) -> bool {
        self.rules.iter().any(|r| r.state() != RuleState::Clean)
    }

    /// Give the live rules of `ty` the priorities 1…n in their current order.
    fn renumber(&mut self, ty: &RuleType) {
        let order: Vec<u32> = self
            .of_type(ty)
            .iter()
            .filter(|r| !r.deleted)
            .map(|r| r.key)
            .collect();
        self.set_order(&order);
    }

    /// Priorities 1…n for the given rules of one type (highest first).
    pub fn set_order(&mut self, order: &[u32]) {
        for (i, k) in order.iter().enumerate() {
            if let Some(r) = self.rule_mut(*k) {
                if r.fixed.is_none() {
                    set_key(&mut r.raw, "PRIORITY", &(i + 1).to_string());
                }
            }
        }
        self.touch();
    }

    /// Move a rule one step up (`up`) or down in its type's priority order. False = it is already at the end.
    pub fn move_priority(&mut self, key: u32, up: bool) -> bool {
        let Some(ty) = self.rule(key).map(|r| r.ty.clone()) else {
            return false;
        };
        let mut order: Vec<u32> = self
            .of_type(&ty)
            .iter()
            .filter(|r| !r.deleted)
            .map(|r| r.key)
            .collect();
        let Some(i) = order.iter().position(|k| *k == key) else {
            return false;
        };
        let j = if up {
            i.checked_sub(1)
        } else {
            (i + 1 < order.len()).then_some(i + 1)
        };
        let Some(j) = j else {
            return false;
        };
        order.swap(i, j);
        self.set_order(&order);
        true
    }

    fn free_name(&self, base: &str, first_plain: bool) -> String {
        let taken = |n: &str| {
            self.rules
                .iter()
                .any(|r| !r.deleted && r.name().eq_ignore_ascii_case(n))
        };
        if first_plain && !taken(base) {
            return base.to_string();
        }
        let mut k = 1;
        loop {
            let n = format!("{base}_{k}");
            if !taken(&n) {
                return n;
            }
            k += 1;
        }
    }

    /// Why New Rule is not possible for a type (`None` = it is).
    pub fn new_rule_blocked(&self, ty: &RuleType) -> Option<&'static str> {
        if !ty.verified() {
            return Some("the file keys of this rule type are not known in this version");
        }
        if !self
            .rules
            .iter()
            .any(|r| &r.ty == ty && !r.deleted && r.fixed.is_none())
            && builtin_template(ty).is_none()
        {
            return Some(
                "the board has no rule of this type to copy and no factory template of it is known (N-046)",
            );
        }
        None
    }

    /// New Rule: a copy of the type's lowest-priority rule with both scopes All, a free name (`<Kind>`, `<Kind>_1`
    /// …) and priority 1 – the other rules of the type shift down. Returns the new rule's key.
    pub fn new_rule(&mut self, ty: &RuleType) -> Result<u32, &'static str> {
        if let Some(why) = self.new_rule_blocked(ty) {
            return Err(why);
        }
        // a copy of the type's lowest-priority rule, else the built-in template (Q-112)
        // a copy gets both scopes All; the template keeps the factory's own scopes (e.g. Silk To Solder Mask: IsPad)
        let (ordinal, mut raw, copy) = match self
            .of_type(ty)
            .into_iter()
            .rfind(|r| !r.deleted && r.fixed.is_none())
        {
            Some(src) => (src.ordinal, src.raw.clone(), true),
            None => {
                let raw = builtin_template(ty).ok_or("no rule of this type to copy")?;
                (ty.info().map(|i| u16::from(i.ordinal)), raw, false)
            }
        };
        let base = ty.info().and_then(|i| i.kind).unwrap_or("Rule");
        let name = self.free_name(base, true);
        for (k, v) in [
            ("NAME", name.as_str()),
            ("UNIQUEID", ""),
            ("SCOPE1EXPRESSION", "All"),
            ("SCOPE2EXPRESSION", "All"),
            ("ENABLED", "TRUE"),
            ("COMMENT", ""),
            ("PRIORITY", "0"),
        ] {
            if !copy && k.starts_with("SCOPE") {
                continue;
            }
            if get(&raw, k).is_some() || k == "NAME" {
                set_key(&mut raw, k, v);
            }
        }
        let key = self.push_new(ty.clone(), ordinal, raw);
        self.renumber(ty);
        Ok(key)
    }

    fn push_new(&mut self, ty: RuleType, ordinal: Option<u16>, raw: Record) -> u32 {
        let key = self.next_key;
        self.next_key += 1;
        self.rules.push(WorkRule {
            key,
            id: None,
            ty,
            ordinal,
            raw,
            original: None,
            deleted: false,
            fixed: None,
        });
        self.touch();
        key
    }

    /// Duplicate Rule: an identical copy named `<name>_1` (`_2` …) with the priority just below the original.
    pub fn duplicate(&mut self, key: u32) -> Option<u32> {
        let src = self.rule(key)?;
        if src.deleted || src.fixed.is_some() {
            return None;
        }
        let (ty, ordinal, mut raw) = (src.ty.clone(), src.ordinal, src.raw.clone());
        let name = self.free_name(src.name(), false);
        set_key(&mut raw, "NAME", &name);
        if get(&raw, "UNIQUEID").is_some() {
            set_key(&mut raw, "UNIQUEID", "");
        }
        let mut order: Vec<u32> = self
            .of_type(&ty)
            .iter()
            .filter(|r| !r.deleted)
            .map(|r| r.key)
            .collect();
        let at = order
            .iter()
            .position(|k| *k == key)
            .map_or(order.len(), |i| i + 1);
        let new = self.push_new(ty, ordinal, raw);
        order.insert(at, new);
        self.set_order(&order);
        Some(new)
    }

    /// Delete Rule (pending): a rule of the board is struck through until Apply, a rule created in this window is
    /// gone at once. Returns how many rules were taken.
    pub fn delete(&mut self, keys: &[u32]) -> usize {
        let mut n = 0;
        let mut types: Vec<RuleType> = Vec::new();
        for k in keys {
            let Some(r) = self.rule_mut(*k) else {
                continue;
            };
            if r.deleted || r.fixed.is_some() {
                continue;
            }
            types.push(r.ty.clone());
            n += 1;
            if r.id.is_some() {
                r.deleted = true;
            } else {
                let key = r.key;
                self.rules.retain(|x| x.key != key);
            }
        }
        for t in types {
            self.renumber(&t);
        }
        if let Node::Rule(k) = self.selected {
            if self.rule(k).is_none() {
                self.selected = Node::Root;
            }
        }
        self.grid.retain(|k| self.rules.iter().any(|r| r.key == *k));
        self.touch();
        n
    }

    /// Take a pending deletion back: the rule returns at the end of its type's priority order.
    pub fn undelete(&mut self, key: u32) -> bool {
        let Some(r) = self.rule_mut(key) else {
            return false;
        };
        if !r.deleted {
            return false;
        }
        r.deleted = false;
        let ty = r.ty.clone();
        set_key(&mut r.raw, "PRIORITY", &u32::MAX.to_string());
        self.renumber(&ty);
        true
    }

    /// Set one record key of a rule (value as the file writes it). False = no such editable rule.
    pub fn set_param(&mut self, key: u32, k: &str, v: &str) -> bool {
        let Some(r) = self.rule_mut(key) else {
            return false;
        };
        if r.deleted || r.fixed.is_some() {
            return false;
        }
        if set_key(&mut r.raw, k, v) {
            self.touch();
        }
        true
    }

    /// Change a rule's record through `f`.
    pub fn edit(&mut self, key: u32, f: impl FnOnce(&mut Record) -> bool) -> bool {
        let Some(r) = self.rule_mut(key) else {
            return false;
        };
        if r.deleted || r.fixed.is_some() {
            return false;
        }
        let changed = f(&mut r.raw);
        if changed {
            self.touch();
        }
        changed
    }

    /// A length typed into field `record_key` of the Constraints form: written in the form the record holds.
    pub fn commit_length(&mut self, key: u32, record_key: &str, c: Coord) -> bool {
        let Some(old) = self
            .rule(key)
            .and_then(|r| get(&r.raw, record_key))
            .map(str::to_string)
        else {
            return false;
        };
        self.set_param(key, record_key, &rf::length_like(&old, c))
    }

    /// A number typed into field `record_key` of the Constraints form (decimals as the record writes them).
    pub fn commit_float(&mut self, key: u32, record_key: &str, v: f64) -> bool {
        let Some(old) = self
            .rule(key)
            .and_then(|r| get(&r.raw, record_key))
            .map(str::to_string)
        else {
            return false;
        };
        self.set_param(key, record_key, &rf::float_like(&old, v))
    }

    /// A check box of the Constraints form.
    pub fn commit_bool(&mut self, key: u32, record_key: &str, on: bool) -> bool {
        self.set_param(key, record_key, bool_text(on))
    }

    /// Minimum Clearance of the clearance form (Clearance, Board Outline Clearance). In a Clearance rule every pair of
    /// object kinds takes the value, also the pairs with a value of their own (measured in RefEDA); whether the pairs
    /// of a Board Outline Clearance do is not measured, they stay (UNVERIFIED).
    pub fn commit_clearance(&mut self, key: u32, gap: Coord) -> bool {
        let all = self.rule(key).is_some_and(|r| r.ty == RuleType::Clearance);
        self.edit(key, |raw| {
            let cleared = all && rf::clear_clearance_cells(raw);
            rf::set_clearance_generic(raw, gap) || cleared
        })
    }

    /// The values the Constraints form of a rule shows and lets the user change, in the form's order: the clearance
    /// form's Minimum Clearance (key [`CLEARANCE_FIELD`]) and net scope, the typed fields (per object kind where the
    /// record stores them so), the per-layer table of the layers this board has. Not-editable values
    /// ([`FieldKind::Text`]) are listed too. Empty for a rule without a file record.
    pub fn form_fields(&self, key: u32) -> Vec<FormField> {
        let Some(r) = self.rule(key).filter(|r| r.fixed.is_none()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if matches!(r.ty, RuleType::Clearance | RuleType::BoardOutlineClearance) {
            if r.ty == RuleType::Clearance {
                if let Some(ns) = get(&r.raw, "NETSCOPE") {
                    out.push(FormField {
                        key: "NETSCOPE".into(),
                        label: "Applies to".into(),
                        kind: FieldKind::Choice(NET_SCOPES),
                        value: ns.to_string(),
                    });
                }
            }
            out.push(FormField {
                key: CLEARANCE_FIELD.into(),
                label: "Minimum Clearance".into(),
                kind: FieldKind::Length,
                value: rf::length_like("", rf::clearance_generic(&r.raw)),
            });
        }
        let fields = rf::fields(&r.ty);
        let prefixes = rf::prefixes(&r.ty);
        let prefixed = prefixes.iter().any(|(p, _)| {
            fields
                .iter()
                .any(|f| get(&r.raw, &format!("{p}.{}", f.key)).is_some())
        });
        let mut push = |record_key: String, label: String, kind: FieldKind| {
            // a key-only box (Flag) is listed unticked while its key is absent
            let v = get(&r.raw, &record_key)
                .map(str::to_string)
                .or_else(|| (kind == FieldKind::Flag).then(|| "FALSE".to_string()));
            if let Some(v) = v {
                out.push(FormField {
                    key: record_key,
                    label,
                    kind,
                    value: v,
                });
            }
        };
        if prefixed {
            for (p, title) in prefixes {
                for f in fields {
                    push(
                        format!("{p}.{}", f.key),
                        format!("{title} {}", f.label),
                        f.kind,
                    );
                }
            }
        } else {
            for f in fields {
                push(f.key.to_string(), f.label.to_string(), f.kind);
            }
        }
        let cols = rf::layer_columns(&r.ty);
        for p in rf::layer_prefixes(&r.raw, cols) {
            let Some(name) = self.layer_label(&p) else {
                continue;
            };
            for (suffix, title) in cols {
                push(
                    format!("{p}_{suffix}"),
                    format!("{name} {title}"),
                    FieldKind::Length,
                );
            }
        }
        out
    }

    /// What makes a rule invalid (it is drawn red): an empty or doubled name, a scope that does not parse, a
    /// minimum above its maximum.
    pub fn errors(&self, key: u32) -> Vec<String> {
        let Some(r) = self.rule(key) else {
            return Vec::new();
        };
        if r.deleted || r.fixed.is_some() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let name = r.name();
        if name.trim().is_empty() {
            out.push("the rule has no name".to_string());
        } else if self
            .rules
            .iter()
            .any(|o| o.key != key && !o.deleted && o.name().eq_ignore_ascii_case(name))
        {
            out.push(format!("another rule is also named \"{name}\""));
        }
        for n in 1..=if r.binary() { 2u8 } else { 1 } {
            if let Err(e) = tr_model::query::parse(&r.scope(n)) {
                out.push(format!("Rule \"{name}\", scope {n}, {e}"));
            }
        }
        out.extend(rf::value_issues(&r.ty, &r.raw));
        out
    }

    /// A node is drawn red: an invalid rule, or a type / category / the root that holds one.
    pub fn invalid(&self, node: &Node) -> bool {
        let bad = |r: &WorkRule| !self.errors(r.key).is_empty();
        match node {
            Node::Root => self.rules.iter().any(bad),
            Node::Category(c) => self
                .rules
                .iter()
                .any(|r| category_of(&r.ty) == Some(*c) && bad(r)),
            Node::Type(t) => self.rules.iter().any(|r| &r.ty == t && bad(r)),
            Node::Rule(k) => !self.errors(*k).is_empty(),
        }
    }

    /// A rule matches the search field: every rule when it is empty, else a rule whose name, comment, scopes or
    /// stored values contain one of the words (words are alternatives).
    pub fn matches(&self, r: &WorkRule) -> bool {
        let words: Vec<String> = self
            .search
            .split_whitespace()
            .map(|w| w.to_lowercase())
            .collect();
        if words.is_empty() {
            return true;
        }
        let mut hay = format!(
            "{} {} {} {} {}",
            r.name(),
            r.comment(),
            r.scope(1),
            r.scope(2),
            r.ty.display_name()
        );
        for (k, v) in &r.raw {
            if !tr_model::rule_record::COMMON_KEYS
                .iter()
                .any(|c| c.eq_ignore_ascii_case(k))
            {
                hay.push(' ');
                hay.push_str(v);
            }
        }
        let hay = hay.to_lowercase();
        words.iter().any(|w| hay.contains(w))
    }

    /// The model rules of the working copy (not deleted), each under the id `key`.
    fn model_rules(&self) -> Vec<Rule> {
        self.rules
            .iter()
            .filter(|r| !r.deleted)
            .map(|r| {
                let id = RuleId(r.key as u64);
                match &r.fixed {
                    Some(f) => Rule {
                        id,
                        ..(**f).clone()
                    },
                    None => {
                        let v =
                            tr_model::rule_record::view(&r.raw, &self.stackup, &self.layer_keys);
                        Rule {
                            id,
                            name: v.name,
                            enabled: v.enabled,
                            priority: v.priority,
                            scope1: v.scope1,
                            scope2: v.scope2,
                            kind: v.kind,
                            comment: v.comment,
                            tenting: v.tenting,
                            unique_id: v.unique_id,
                            net_scope: v.net_scope,
                            raw: r.raw.clone(),
                            ordinal: r.ordinal,
                            derived_from: None,
                        }
                    }
                }
            })
            .collect()
    }

    /// The pending rules compiled against the objects of `board` (cached until the next edit).
    pub fn analysis(&mut self, board: &Board) -> &Analysis {
        let fresh = matches!(&self.analysis, Some((g, _)) if *g == self.generation);
        if !fresh {
            let t0 = std::time::Instant::now();
            let facts = BoardFacts::build(board);
            let rules = self.model_rules();
            let set = RuleSet::compile_rules(&facts, rules.iter());
            let n = set.objects();
            let mut out: HashMap<u32, RuleAnalysis> = HashMap::new();
            let name_of: HashMap<RuleId, &str> =
                rules.iter().map(|r| (r.id, r.name.as_str())).collect();
            for ty in set.types() {
                let unary = ty.info().is_some_and(|i| !i.binary);
                let mut wins: BTreeMap<RuleId, usize> = BTreeMap::new();
                if unary {
                    for i in 0..n {
                        if let Some(r) = set.rule_for(ty, i).rule {
                            *wins.entry(r.id).or_default() += 1;
                        }
                    }
                }
                for r in set.of_type(ty) {
                    let count = |s: &tr_check::ruleset::CompiledScope| {
                        s.expr.is_ok().then(|| (s.bits.count(), s.bits.unknown()))
                    };
                    out.insert(
                        r.id.0 as u32,
                        RuleAnalysis {
                            scope1: count(&r.scope1),
                            scope2: r.scope2.as_ref().and_then(count),
                            wins: (unary && r.enabled)
                                .then(|| wins.get(&r.id).copied().unwrap_or(0)),
                            shadowed_by: None,
                            notes: Vec::new(),
                        },
                    );
                }
            }
            for (low, high) in set.shadowed() {
                if let Some(a) = out.get_mut(&(low.0 as u32)) {
                    a.shadowed_by = name_of.get(&high).map(|s| s.to_string());
                }
            }
            for i in set.issues() {
                if i.kind == tr_check::ruleset::ScopeIssueKind::Syntax {
                    continue; // shown as an error of the rule
                }
                if let Some(a) = out.get_mut(&(i.rule.0 as u32)) {
                    a.notes.push(i.message.clone());
                }
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            self.analysis = Some((
                self.generation,
                Analysis {
                    objects: n,
                    rules: out,
                    ms,
                },
            ));
        }
        &self.analysis.as_ref().expect("just set").1
    }

    /// The Test Queries line of a rule: `scope 1: 214 objects · scope 2: all · rule wins for 198 objects`.
    pub fn test_queries(&mut self, board: &Board, key: u32) -> String {
        let binary = self.rule(key).is_some_and(|r| r.binary());
        let a = self.analysis(board);
        let n = a.objects;
        let Some(r) = a.rules.get(&key) else {
            return String::new();
        };
        let scope = |k: u8, s: Option<(usize, usize)>| match s {
            None => format!("scope {k}: does not parse"),
            Some((c, _)) if c == n => format!("scope {k}: all ({n} objects)"),
            Some((c, 0)) => format!("scope {k}: {c} objects"),
            Some((c, u)) => format!("scope {k}: {c} objects, not evaluated for {u}"),
        };
        let mut parts = vec![scope(1, r.scope1)];
        if binary {
            parts.push(scope(2, r.scope2));
        }
        if let Some(w) = r.wins {
            parts.push(format!("rule wins for {w} objects"));
        }
        parts.join(" · ")
    }

    /// What Apply would ask about first: invalid rules by name, and types that are left without any rule.
    pub fn apply_warnings(&self, objects: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for r in &self.rules {
            for e in self.errors(r.key) {
                lines.push(format!(
                    "{} \"{}\" is invalid: {e}",
                    r.ty.display_name(),
                    r.name()
                ));
            }
        }
        for ty in self.types() {
            let had = self.rules.iter().any(|r| r.ty == ty && r.id.is_some());
            let left = self.rules.iter().any(|r| r.ty == ty && !r.deleted);
            if had && !left {
                lines.push(format!(
                    "no {} rule will cover the board's {objects} objects",
                    ty.display_name()
                ));
            }
        }
        lines
    }

    /// Write the pending edits to the board (inside ONE undo step of the caller).
    pub fn apply(&self, b: &mut tr_model::BoardBuilder) {
        for r in &self.rules {
            if let (true, Some(id)) = (r.deleted, r.id) {
                b.remove_rule(id);
            }
        }
        let mut ids: HashMap<u32, RuleId> = HashMap::new();
        for r in self.rules.iter().filter(|r| !r.deleted) {
            match (r.id, r.state()) {
                (Some(id), RuleState::Modified) => {
                    b.set_rule_record(id, r.raw.clone());
                    ids.insert(r.key, id);
                }
                (Some(id), _) => {
                    ids.insert(r.key, id);
                }
                (None, _) => {
                    ids.insert(r.key, b.add_rule_record(r.ordinal, r.raw.clone()));
                }
            }
        }
        // the working order is the truth for the priorities (a removal above closed the numbers up its own way)
        for ty in self.types() {
            let order: Vec<RuleId> = self
                .of_type(&ty)
                .iter()
                .filter(|r| !r.deleted)
                .filter_map(|r| ids.get(&r.key).copied())
                .collect();
            b.set_rule_priorities(&order);
        }
        // what the primitives took from the mask rules when the board was read (via tenting, tented pads)
        b.refresh_rule_tenting();
    }

    /// Layer name of a per-layer key prefix on this board (`None` = a layer the board does not have).
    fn layer_label(&self, prefix: &str) -> Option<String> {
        rf::layer_of_prefix(prefix, self.copper)
            .and_then(|i| self.copper_names.get(i as usize).cloned())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------------------------------------------

/// What the user chose in the window this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    None,
    Apply,
    Ok,
    Cancel,
}

/// Commands collected while the widgets are drawn (applied after the frame's layout).
#[derive(Debug, Clone, PartialEq)]
enum Cmd {
    Select(Node),
    New(RuleType),
    Duplicate(Vec<u32>),
    Delete(Vec<u32>),
    Undelete(u32),
    Priorities(RuleType),
    Move(u32, bool),
    Order(Vec<u32>),
    Toggle(String),
}

const SCOPE_KINDS: [&str; 6] = [
    "All",
    "Net",
    "Net Class",
    "Layer",
    "Net and Layer",
    "Custom Query",
];

fn labeled(r: &egui::Response, ty: egui::WidgetType, label: &str) {
    let enabled = r.enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(ty, enabled, label));
}

/// Text of a tree / grid entry in its pending state.
fn decorated(
    ui: &egui::Ui,
    text: &str,
    state: RuleState,
    invalid: bool,
    enabled: bool,
) -> egui::RichText {
    let mut t = match state {
        RuleState::Clean => egui::RichText::new(text),
        RuleState::New => egui::RichText::new(text).strong(),
        RuleState::Modified => egui::RichText::new(format!("{text} *")).strong(),
        RuleState::Deleted => egui::RichText::new(text).strong().strikethrough(),
    };
    if invalid {
        t = t.color(ui.visuals().error_fg_color);
    } else if !enabled || state == RuleState::Deleted {
        t = t.weak();
    }
    t
}

/// A text field that keeps what is typed until it is left; Enter or leaving returns the text when it differs from
/// `value`. `ok` tells whether the typed text could be taken (else it is drawn red).
fn commit_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &str,
    width: f32,
    label: &str,
    ok: impl Fn(&str) -> bool,
) -> Option<String> {
    // a global id: a line that appears above the field (an error text) must not move the keyboard focus away
    let id = egui::Id::new(("rules_editor_field", salt));
    let mut buf = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let bad = buf != value && !ok(&buf);
    let mut edit = egui::TextEdit::singleline(&mut buf)
        .id(id.with("edit"))
        .desired_width(width);
    if bad {
        edit = edit.text_color(ui.visuals().error_fg_color);
    }
    let r = ui.add(edit);
    labeled(&r, egui::WidgetType::TextEdit, &format!("{label} field"));
    if r.has_focus() || r.changed() || buf != value {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if buf != value && ok(&buf) {
            return Some(buf);
        }
    }
    None
}

/// A length typed for a rule: not negative and not longer than a file can hold (a longer one would read back as 0).
fn rule_length(text: &str, unit: Coord) -> Option<Coord> {
    crate::parse_length(text, unit).filter(|v| (0..=tr_model::units::MAX_REFEDA).contains(v))
}

/// A length in the window's units; `Some` = a new value was entered.
fn length_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    value: Coord,
    mil: bool,
) -> Option<Coord> {
    length_or_na_field(ui, salt, label, Some(value), mil)
}

/// [`length_field`]; without a value it shows "N/A", and every length typed is a new one.
fn length_or_na_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    value: Option<Coord>,
    mil: bool,
) -> Option<Coord> {
    let unit = if mil {
        tr_model::units::UNITS_PER_MIL
    } else {
        tr_model::units::UNITS_PER_MM
    };
    let parse = move |s: &str| rule_length(s, unit);
    let shown = value.map_or_else(|| "N/A".to_string(), |v| fmt_len(v, mil));
    commit_field(ui, (salt, mil), &shown, 110.0, label, |s| {
        parse(s).is_some()
    })
    .and_then(|s| parse(&s))
    .filter(|v| Some(*v) != value)
}

/// A comparison with a boolean operand: almost always missing brackets (`Net = 'A' And Layer = 'B'`).
fn needs_brackets(e: &tr_model::query::Expr) -> bool {
    use tr_model::query::{BinOp as B, Expr as E};
    let boolean = |x: &E| matches!(x, E::Bin(B::And | B::Or | B::Xor, ..));
    match e {
        E::Bin(B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge | B::Like, a, b) => {
            boolean(a) || boolean(b) || needs_brackets(a) || needs_brackets(b)
        }
        E::Bin(_, a, b) => needs_brackets(a) || needs_brackets(b),
        E::Not(a) | E::Neg(a) => needs_brackets(a),
        E::Between(a, b, c) => needs_brackets(a) || needs_brackets(b) || needs_brackets(c),
        E::Call { args, .. } => args.iter().any(needs_brackets),
        _ => false,
    }
}

fn pick(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    current: &str,
    list: &[String],
) -> Option<String> {
    let mut out = None;
    let r = egui::ComboBox::from_id_salt(salt)
        .selected_text(current)
        .width(170.0)
        .show_ui(ui, |ui| {
            if !list.iter().any(|x| x == current) {
                let _ = ui.selectable_label(true, current);
            }
            for x in list {
                if ui.selectable_label(x == current, x.as_str()).clicked() && x != current {
                    out = Some(x.clone());
                }
            }
        });
    labeled(&r.response, egui::WidgetType::ComboBox, label);
    out
}

impl RulesEditor {
    fn scope_ui(&mut self, ui: &mut egui::Ui, key: u32, n: u8, binary: bool) {
        let Some(r) = self.rule(key) else {
            return;
        };
        let text = r.scope(n);
        let ty = r.ty.clone();
        let param = if n == 2 {
            "SCOPE2EXPRESSION"
        } else {
            "SCOPE1EXPRESSION"
        };
        ui.strong(match (binary, n) {
            (false, _) => "Where The Object Matches",
            (true, 1) => "Where The First Object Matches",
            (true, _) => "Where The Second Object Matches",
        });
        let simple = if self.custom.contains(&(key, n)) {
            None
        } else {
            SimpleScope::of(&text)
        };
        let kind = simple.as_ref().map_or("Custom Query", |s| s.label());
        let mut new_text: Option<String> = None;
        let mut to_custom = None;
        ui.horizontal(|ui| {
            let mut chosen = None;
            let r = egui::ComboBox::from_id_salt(("rule_scope_kind", key, n))
                .selected_text(kind)
                .width(130.0)
                .show_ui(ui, |ui| {
                    for k in SCOPE_KINDS {
                        let why = match k {
                            "Net" | "Net and Layer" if self.nets.is_empty() => {
                                Some("the board has no nets")
                            }
                            "Net Class" if self.net_classes.is_empty() => {
                                Some("the board has no net classes")
                            }
                            _ => None,
                        };
                        let b = ui
                            .add_enabled(why.is_none(), egui::Button::selectable(k == kind, k))
                            .on_disabled_hover_text(why.unwrap_or(""));
                        if b.clicked() && k != kind {
                            chosen = Some(k);
                        }
                    }
                });
            labeled(
                &r.response,
                egui::WidgetType::ComboBox,
                &format!("Scope {n} kind"),
            );
            let first = |l: &[String]| l.first().cloned().unwrap_or_default();
            // the net / layer a change of the kind keeps
            let (net0, layer0) = match &simple {
                Some(SimpleScope::Net(x)) => (x.clone(), first(&self.layers)),
                Some(SimpleScope::Layer(l)) => (first(&self.nets), l.clone()),
                Some(SimpleScope::NetAndLayer(x, l)) => (x.clone(), l.clone()),
                _ => (first(&self.nets), first(&self.layers)),
            };
            if let Some(k) = chosen {
                let s = match k {
                    "All" => Some(SimpleScope::All),
                    "Net" => Some(SimpleScope::Net(net0.clone())),
                    "Net Class" => Some(SimpleScope::NetClass(first(&self.net_classes))),
                    "Layer" => Some(SimpleScope::Layer(layer0.clone())),
                    "Net and Layer" => Some(SimpleScope::NetAndLayer(net0.clone(), layer0.clone())),
                    _ => None,
                };
                match s {
                    Some(s) => {
                        new_text = Some(s.to_query());
                        to_custom = Some(false);
                    }
                    None => to_custom = Some(true),
                }
            }
            match &simple {
                Some(SimpleScope::Net(x)) => {
                    if let Some(v) = pick(
                        ui,
                        ("scope_net", key, n),
                        &format!("Scope {n} net"),
                        x,
                        &self.nets,
                    ) {
                        new_text = Some(SimpleScope::Net(v).to_query());
                    }
                }
                Some(SimpleScope::NetClass(c)) => {
                    if let Some(v) = pick(
                        ui,
                        ("scope_class", key, n),
                        &format!("Scope {n} net class"),
                        c,
                        &self.net_classes,
                    ) {
                        new_text = Some(SimpleScope::NetClass(v).to_query());
                    }
                }
                Some(SimpleScope::Layer(l)) => {
                    if let Some(v) = pick(
                        ui,
                        ("scope_layer", key, n),
                        &format!("Scope {n} layer"),
                        l,
                        &self.layers,
                    ) {
                        new_text = Some(SimpleScope::Layer(v).to_query());
                    }
                }
                Some(SimpleScope::NetAndLayer(x, l)) => {
                    if let Some(v) = pick(
                        ui,
                        ("scope_net", key, n),
                        &format!("Scope {n} net"),
                        x,
                        &self.nets,
                    ) {
                        new_text = Some(SimpleScope::NetAndLayer(v, l.clone()).to_query());
                    }
                    if let Some(v) = pick(
                        ui,
                        ("scope_layer", key, n),
                        &format!("Scope {n} layer"),
                        l,
                        &self.layers,
                    ) {
                        new_text = Some(SimpleScope::NetAndLayer(x.clone(), v).to_query());
                    }
                }
                _ => {}
            }
        });
        let parsed = tr_model::query::parse(&text);
        if simple.is_some() {
            // the generated query is always shown
            ui.horizontal(|ui| {
                ui.weak("Query:");
                ui.label(egui::RichText::new(&text).monospace());
            });
        } else {
            let mut t = text.clone();
            // a fixed id: the error line that appears above while typing must not take the keyboard focus away
            let mut edit = egui::TextEdit::singleline(&mut t)
                .id(egui::Id::new(("rules_editor_scope", key, n)))
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY);
            if parsed.is_err() {
                edit = edit.text_color(ui.visuals().error_fg_color);
            }
            let r = ui.add(edit);
            labeled(&r, egui::WidgetType::TextEdit, &format!("Scope {n} query"));
            if r.changed() {
                new_text = Some(t);
            }
        }
        match &parsed {
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("Scope {n}, {e}"));
            }
            Ok(e)
                if ty == RuleType::Clearance
                    && e.names()
                        .iter()
                        .any(|(n, _)| matches!(*n, "ispolygon" | "ispoly")) =>
            {
                // KB-0339: the container word in a scope of primitives
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "IsPolygon / IsPoly selects the polygon object itself, not the copper it pours – in a Clearance \
                     rule use InPolygon (InPoly)",
                );
            }
            Ok(e) if needs_brackets(e) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "A comparison is compared with a condition here – add brackets around the comparisons, \
                     e.g. (Net = 'A') And (Layer = 'Top Layer')",
                );
            }
            Ok(_) => {}
        }
        match to_custom {
            Some(true) => {
                self.custom.insert((key, n));
            }
            Some(false) => {
                self.custom.remove(&(key, n));
            }
            None => {}
        }
        if let Some(t) = new_text {
            self.set_param(key, param, &t);
        }
    }

    /// One typed field of a record; `key_in_record` = the key as the record spells it (with its prefix).
    fn field_ui(
        &mut self,
        ui: &mut egui::Ui,
        key: u32,
        f: &rf::Field,
        record_key: &str,
        title: &str,
    ) {
        let Some(value) = self
            .rule(key)
            .and_then(|r| get(&r.raw, record_key))
            .map(str::to_string)
            .or_else(|| (f.kind == FieldKind::Flag && self.rule(key).is_some()).then(String::new))
        else {
            return;
        };
        // Component Clearance: "Vertical Clearance Mode" row; the vertical value only in Specified
        if f.key == "VERTICALGAP" && title.is_empty() && self.vertical_mode_row(ui, key) {
            return;
        }
        let label = if title.is_empty() {
            f.label.to_string()
        } else {
            format!("{title} {}", f.label)
        };
        match f.kind {
            FieldKind::Bool => {
                let mut on = value.trim().eq_ignore_ascii_case("TRUE");
                let r = ui.checkbox(&mut on, f.label);
                let (enabled, l) = (r.enabled(), label.clone());
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, &l)
                });
                if r.changed() {
                    self.commit_bool(key, record_key, on);
                }
                ui.end_row();
            }
            FieldKind::Flag => self.flag_row(ui, key, f.label, record_key, &value, &label),
            FieldKind::Length => {
                ui.label(f.label);
                let c = tr_model::rule_record::parse_length(&value);
                if let Some(v) =
                    length_field(ui, ("rule_len", key, record_key), &label, c, self.mil)
                {
                    self.commit_length(key, record_key, v);
                }
                ui.end_row();
            }
            FieldKind::Int => {
                ui.label(f.label);
                let ok = |s: &str| {
                    s.trim()
                        .parse::<i64>()
                        .is_ok_and(|v| (0..=1_000_000).contains(&v))
                };
                if let Some(s) = commit_field(
                    ui,
                    ("rule_int", key, record_key),
                    value.trim(),
                    110.0,
                    &label,
                    ok,
                ) {
                    self.set_param(key, record_key, s.trim());
                }
                ui.end_row();
            }
            FieldKind::Float => {
                ui.label(f.label);
                let parse = |s: &str| {
                    s.trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                };
                if let Some(s) = commit_field(
                    ui,
                    ("rule_num", key, record_key),
                    value.trim(),
                    110.0,
                    &label,
                    |s| parse(s).is_some(),
                ) {
                    if let Some(v) = parse(&s) {
                        self.commit_float(key, record_key, v);
                    }
                }
                ui.end_row();
            }
            FieldKind::Choice(list) => {
                ui.label(f.label);
                let list: Vec<String> = list.iter().map(|s| s.to_string()).collect();
                if let Some(v) = pick(ui, ("rule_choice", key, record_key), &label, &value, &list) {
                    self.set_param(key, record_key, &v);
                }
                ui.end_row();
            }
            FieldKind::Text => {
                ui.label(f.label);
                ui.horizontal(|ui| {
                    ui.label(if value.is_empty() {
                        "–"
                    } else {
                        value.as_str()
                    });
                    ui.weak("(not editable in this version)");
                });
                ui.end_row();
            }
        }
    }

    fn clearance_ui(&mut self, ui: &mut egui::Ui, key: u32) {
        let Some(r) = self.rule(key) else {
            return;
        };
        let (ty, raw) = (r.ty.clone(), r.raw.clone());
        let generic = rf::clearance_generic(&raw);
        let cells = rf::clearance_cells(&raw);
        let mil = self.mil;
        egui::Grid::new(("rule_clear", key))
            .num_columns(2)
            .show(ui, |ui| {
                if ty == RuleType::Clearance {
                    if let Some(ns) = get(&raw, "NETSCOPE") {
                        ui.label("Applies to");
                        let list: Vec<String> = NET_SCOPES.iter().map(|s| s.to_string()).collect();
                        if let Some(v) = pick(ui, ("rule_netscope", key), "Net scope", ns, &list) {
                            self.set_param(key, "NETSCOPE", &v);
                        }
                        ui.end_row();
                    }
                }
                ui.label("Minimum Clearance");
                // no single value while pairs differ: "N/A", and a value typed over it is every pair's
                let one = ty != RuleType::Clearance || cells.is_empty();
                let shown = one.then_some(generic);
                let field = "Minimum Clearance";
                if let Some(v) = length_or_na_field(ui, ("rule_gap", key), field, shown, mil) {
                    self.commit_clearance(key, v);
                }
                if !one {
                    ui.weak("A value typed here is set for every pair of object kinds.");
                }
                ui.end_row();
            });
        if get(&raw, "OBJECTCLEARANCES").is_none() {
            return;
        }
        if ty != RuleType::Clearance {
            // the pairs of another clearance type (board outline): the stored ones, one by one
            if !cells.is_empty() {
                ui.label("Stored object pairs (they replace the minimum clearance for that pair):");
                egui::Grid::new(("rule_pairs", key)).num_columns(2).show(ui, |ui| {
                    for (a, b, g) in &cells {
                        ui.label(format!("{a} – {b}"));
                        let label = format!("Clearance {a} {b}");
                        if let Some(v) = length_field(ui, ("rule_pair", key, a, b), &label, *g, mil) {
                            if v == generic {
                                self.status = format!(
                                    "{a} – {b}: a stored pair cannot be set to the minimum clearance here (it would \
                                     leave the file's pair list)"
                                );
                            } else {
                                self.edit(key, |raw| rf::set_clearance_cell(raw, a, b, v));
                            }
                        }
                        ui.end_row();
                    }
                });
            }
            return;
        }
        ui.horizontal(|ui| {
            if ui.selectable_label(!self.advanced, "Simple").clicked() {
                self.advanced = false;
            }
            if ui.selectable_label(self.advanced, "Advanced").clicked() {
                self.advanced = true;
                self.reveal_matrix = true;
            }
            if cells.is_empty() {
                ui.weak("every pair of object kinds uses the minimum clearance");
            } else {
                ui.weak(format!(
                    "{} object pairs differ from the minimum clearance",
                    cells.len()
                ));
            }
        });
        if !self.advanced {
            for (a, b, g) in &cells {
                ui.weak(format!("{a} – {b}: {}", fmt_len(*g, mil)));
            }
            return;
        }
        let kinds = rf::CLEARANCE_KIND_NAMES;
        let n = kinds.len();
        let mut click: Option<(usize, usize)> = None;
        let mut header: Option<usize> = None;
        let mods = ui.input(|i| i.modifiers);
        egui::Grid::new(("rule_matrix", key))
            .num_columns(n + 1)
            .striped(true)
            .show(ui, |ui| {
                ui.label("");
                for (c, name) in kinds.iter().enumerate() {
                    let r = ui.add(egui::Button::new(*name).frame(false));
                    labeled(&r, egui::WidgetType::Button, &format!("Column {name}"));
                    if r.on_hover_text("Click: every pair with this object kind")
                        .clicked()
                    {
                        header = Some(c);
                    }
                }
                ui.end_row();
                for row in 0..n {
                    let r = ui.add(egui::Button::new(kinds[row]).frame(false));
                    labeled(&r, egui::WidgetType::Button, &format!("Row {}", kinds[row]));
                    if r.on_hover_text("Click: every pair with this object kind")
                        .clicked()
                    {
                        header = Some(row);
                    }
                    for col in 0..=row {
                        let (a, b) = (rf::CLEARANCE_KINDS[col], rf::CLEARANCE_KINDS[row]);
                        let v = rf::clearance_cell(&raw, a, b);
                        let stored = v != generic;
                        let mut t = egui::RichText::new(
                            fmt_len(v, mil).replace(" mm", "").replace(" mil", ""),
                        );
                        if stored {
                            t = t.strong();
                        }
                        let sel = self.cells.contains(&(row, col));
                        let r = ui.selectable_label(sel, t);
                        let l = format!("Cell {} {}", kinds[row], kinds[col]);
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                sel,
                                &l,
                            )
                        });
                        if r.clicked() {
                            click = Some((row, col));
                        }
                    }
                    ui.end_row();
                }
            });
        if let Some(k) = header {
            let set: BTreeSet<(usize, usize)> = (0..n).map(|o| (k.max(o), k.min(o))).collect();
            if mods.command {
                self.cells.extend(set);
            } else {
                self.cells = set;
            }
            self.cell_anchor = None;
        }
        if let Some((row, col)) = click {
            if let (true, Some((ar, ac))) = (mods.shift, self.cell_anchor) {
                let (r0, r1) = (ar.min(row), ar.max(row));
                let (c0, c1) = (ac.min(col), ac.max(col));
                self.cells = (r0..=r1)
                    .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
                    .filter(|(r, c)| c <= r)
                    .collect();
            } else if mods.command {
                if !self.cells.remove(&(row, col)) {
                    self.cells.insert((row, col));
                }
                self.cell_anchor = Some((row, col));
            } else {
                self.cells = BTreeSet::from([(row, col)]);
                self.cell_anchor = Some((row, col));
            }
        }
        // Ctrl+A: every cell (while no text field has the keyboard)
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A))
        {
            self.cells = (0..n).flat_map(|r| (0..=r).map(move |c| (r, c))).collect();
        }
        ui.horizontal(|ui| {
            let count = self.cells.len();
            ui.label(format!("Clearance for the {count} selected cells"));
            let unit = if mil {
                tr_model::units::UNITS_PER_MIL
            } else {
                tr_model::units::UNITS_PER_MM
            };
            let r = ui.add_enabled(
                count > 0,
                egui::TextEdit::singleline(&mut self.cell_text)
                    .id(egui::Id::new("rules_editor_cells"))
                    .desired_width(90.0),
            );
            labeled(&r, egui::WidgetType::TextEdit, "Clearance for the selected cells");
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let value = rule_length(&self.cell_text, unit);
            let set = ui
                .add_enabled(count > 0 && value.is_some(), egui::Button::new("Set"))
                .on_hover_text("Enter in the field does the same; a value equal to the minimum clearance removes the pair's own value")
                .clicked();
            if (enter || set) && count > 0 {
                if let Some(v) = value {
                    let cells: Vec<(usize, usize)> = self.cells.iter().copied().collect();
                    self.edit(key, |raw| {
                        let mut changed = false;
                        for (row, col) in cells {
                            changed |= rf::set_clearance_cell(
                                raw,
                                rf::CLEARANCE_KINDS[col],
                                rf::CLEARANCE_KINDS[row],
                                v,
                            );
                        }
                        changed
                    });
                    self.cell_text.clear();
                }
            }
        });
        ui.weak("Bold = the pair has its own value in the file.");
        if self.reveal_matrix {
            // Advanced was just chosen: bring the matrix and its value field into view
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            self.reveal_matrix = false;
        }
    }

    fn constraints_ui(&mut self, ui: &mut egui::Ui, key: u32) {
        let Some(r) = self.rule(key) else {
            return;
        };
        let (ty, raw) = (r.ty.clone(), r.raw.clone());
        let mil = self.mil;
        ui.strong("Constraints");
        if !ty.verified() {
            ui.weak("The keys of this rule type are not known in this version – not editable.");
        }
        if matches!(ty, RuleType::Clearance | RuleType::BoardOutlineClearance) {
            self.clearance_ui(ui, key);
        }
        let fields = rf::fields(&ty);
        let prefixes = rf::prefixes(&ty);
        let prefixed = prefixes.iter().any(|(p, _)| {
            fields
                .iter()
                .any(|f| get(&raw, &format!("{p}.{}", f.key)).is_some())
        });
        if prefixed {
            for (p, title) in prefixes {
                if !fields
                    .iter()
                    .any(|f| get(&raw, &format!("{p}.{}", f.key)).is_some())
                {
                    continue;
                }
                ui.label(*title);
                egui::Grid::new(("rule_fields", key, p))
                    .num_columns(2)
                    .show(ui, |ui| {
                        for f in fields {
                            self.field_ui(ui, key, f, &format!("{p}.{}", f.key), title);
                        }
                    });
            }
        } else if !fields.is_empty() {
            egui::Grid::new(("rule_fields", key))
                .num_columns(2)
                .show(ui, |ui| {
                    for f in fields {
                        self.field_ui(ui, key, f, f.key, "");
                    }
                });
        }
        // per-layer table (Width, Differential Pairs Routing)
        let cols = rf::layer_columns(&ty);
        if !cols.is_empty() {
            let stored = rf::layer_prefixes(&raw, cols);
            let here: Vec<(String, String)> = stored
                .iter()
                .filter_map(|p| self.layer_label(p).map(|n| (p.clone(), n)))
                .collect();
            if !here.is_empty() {
                ui.label("Per layer");
                egui::Grid::new(("rule_layers", key))
                    .num_columns(cols.len() + 1)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.label("Layer");
                        for (_, title) in cols {
                            ui.label(*title);
                        }
                        ui.end_row();
                        for (p, name) in &here {
                            ui.label(name);
                            for (suffix, title) in cols {
                                let k = format!("{p}_{suffix}");
                                match get(&raw, &k) {
                                    Some(v) => {
                                        let c = tr_model::rule_record::parse_length(v);
                                        let label = format!("{name} {title}");
                                        if let Some(n) = length_field(
                                            ui,
                                            ("rule_layer", key, &k),
                                            &label,
                                            c,
                                            mil,
                                        ) {
                                            self.commit_length(key, &k, n);
                                        }
                                    }
                                    None => {
                                        ui.weak("–");
                                    }
                                }
                            }
                            ui.end_row();
                        }
                    });
            }
            if stored.len() > here.len() {
                ui.weak(format!(
                    "{} more layer entries are stored for layers this board does not have (kept as they are)",
                    stored.len() - here.len()
                ));
            }
        }
        // Routing Layers: one tick per copper layer of the board
        let mut layer_keys_shown: Vec<String> = Vec::new();
        if ty == RuleType::RoutingLayers {
            for (k, ix) in self.layer_keys.clone() {
                let Some(v) = get(&raw, &k) else {
                    continue;
                };
                let name = self
                    .copper_names
                    .get(ix as usize)
                    .cloned()
                    .unwrap_or_else(|| k.clone());
                let mut on = v.trim().eq_ignore_ascii_case("TRUE");
                if ui
                    .checkbox(&mut on, format!("Allow routing on {name}"))
                    .changed()
                {
                    self.set_param(key, &k, bool_text(on));
                }
                layer_keys_shown.push(k);
            }
        }
        let other: Vec<(String, String)> = rf::other_keys(&ty, &raw)
            .into_iter()
            .filter(|(k, _)| !layer_keys_shown.iter().any(|s| s.eq_ignore_ascii_case(k)))
            .cloned()
            .collect();
        if !other.is_empty() {
            let id = ui.make_persistent_id(("rule_other", key));
            egui::CollapsingHeader::new(format!(
                "{} other stored keys (kept as they are; not editable in this version)",
                other.len()
            ))
            .id_salt(id)
            .default_open(fields.is_empty() && other.len() <= 12)
            .show(ui, |ui| {
                egui::Grid::new(("rule_other_grid", key))
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for (k, v) in &other {
                            ui.label(egui::RichText::new(k).monospace());
                            ui.label(egui::RichText::new(v).monospace());
                            ui.end_row();
                        }
                    });
            });
        }
    }

    fn rule_ui(
        &mut self,
        ui: &mut egui::Ui,
        board: &Board,
        key: u32,
        ready: bool,
        cmds: &mut Vec<Cmd>,
    ) {
        let Some(r) = self.rule(key) else {
            return;
        };
        let (ty, state, binary) = (r.ty.clone(), r.state(), r.binary());
        let (name, comment, enabled, priority) = (
            r.name().to_string(),
            r.comment().to_string(),
            r.enabled(),
            r.priority(),
        );
        let uid = get(&r.raw, "UNIQUEID").unwrap_or("").to_string();
        let fixed = r.fixed.is_some();
        let has_comment = get(&r.raw, "COMMENT").is_some();
        let total = self.of_type(&ty).iter().filter(|r| !r.deleted).count();
        let cat = category_of(&ty).map_or("Other", |c| c.name());
        ui.horizontal(|ui| {
            ui.heading(decorated(ui, &name, state, false, true));
            ui.weak(format!("{} · {cat}", ty.display_name()));
        });
        if state == RuleState::Deleted {
            ui.horizontal(|ui| {
                ui.label("This rule is deleted when the edits are applied.");
                if ui.button("Undo Deletion").clicked() {
                    cmds.push(Cmd::Undelete(key));
                }
            });
            return;
        }
        if fixed {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "This rule did not come from a board file record – it is listed, but it cannot be edited or saved.",
            );
            return;
        }
        for e in self.errors(key) {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        egui::Grid::new(("rule_head", key))
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Name");
                let mut t = name.clone();
                let r = ui.add(
                    egui::TextEdit::singleline(&mut t)
                        .id(egui::Id::new(("rules_editor_name", key)))
                        .desired_width(260.0),
                );
                labeled(&r, egui::WidgetType::TextEdit, "Rule name");
                if r.changed() && !t.contains('|') {
                    self.set_param(key, "NAME", &t);
                }
                ui.end_row();
                if has_comment {
                    ui.label("Comment");
                    let mut t = comment.clone();
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut t)
                            .id(egui::Id::new(("rules_editor_comment", key)))
                            .desired_width(260.0),
                    );
                    labeled(&r, egui::WidgetType::TextEdit, "Rule comment");
                    if r.changed() && !t.contains('|') {
                        self.set_param(key, "COMMENT", &t);
                    }
                    ui.end_row();
                }
                ui.label("Unique ID");
                ui.label(if uid.is_empty() {
                    "assigned when the board is saved".to_string()
                } else {
                    uid.clone()
                });
                ui.end_row();
                ui.label("Priority");
                ui.horizontal(|ui| {
                    ui.label(format!("{priority} of {total}"));
                    if ui
                        .add_enabled(total > 1, egui::Button::new("Priorities…"))
                        .on_disabled_hover_text("the only rule of its type")
                        .clicked()
                    {
                        cmds.push(Cmd::Priorities(ty.clone()));
                    }
                });
                ui.end_row();
                ui.label("Enabled");
                let mut on = enabled;
                let r = ui.checkbox(&mut on, "");
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, "Rule enabled")
                });
                if r.changed() {
                    self.set_param(key, "ENABLED", bool_text(on));
                }
                ui.end_row();
            });
        ui.separator();
        self.scope_ui(ui, key, 1, binary);
        if binary {
            self.scope_ui(ui, key, 2, binary);
        }
        // Test Queries + what the compiled rules say
        if ready {
            let line = self.test_queries(board, key);
            let a = self
                .analysis(board)
                .rules
                .get(&key)
                .cloned()
                .unwrap_or_default();
            if !line.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Test Queries:");
                    ui.label(line);
                });
            }
            for n in &a.notes {
                ui.colored_label(ui.visuals().warn_fg_color, n);
            }
            if let Some(by) = &a.shadowed_by {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("never applied: shadowed by {by} (a higher rule takes every object of this one)"),
                );
            }
        } else {
            ui.weak("Test Queries: …");
        }
        match ty.info().map(|i| i.usage) {
            Some(RuleUse::Checked) if enabled && self.batch_off.contains(&ty) => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "enabled, but not checked by batch DRC (the rule type is not ticked in Tools › Design Rule Check…)",
                );
            }
            Some(RuleUse::NotYet) => {
                ui.weak(
                    "This rule type is read, edited and saved – it is not checked in this version.",
                );
            }
            _ => {}
        }
        ui.separator();
        self.constraints_ui(ui, key);
    }

    /// Summary grid of the rules under a node.
    fn summary_ui(&mut self, ui: &mut egui::Ui, node: &Node, cmds: &mut Vec<Cmd>) {
        let rows: Vec<u32> = {
            let mut v: Vec<&WorkRule> = self
                .rules
                .iter()
                .filter(|r| match node {
                    Node::Root => true,
                    Node::Category(c) => category_of(&r.ty) == Some(*c),
                    Node::Type(t) => &r.ty == t,
                    Node::Rule(_) => false,
                })
                .filter(|r| self.matches(r))
                .collect();
            v.sort_by_key(|r| (type_order(&r.ty), r.deleted, r.priority(), r.key));
            v.iter().map(|r| r.key).collect()
        };
        let title = match node {
            Node::Root => "Design Rules".to_string(),
            Node::Category(c) => c.name().to_string(),
            Node::Type(t) => t.display_name().to_string(),
            Node::Rule(_) => String::new(),
        };
        let ty = match node {
            Node::Type(t) => Some(t.clone()),
            _ => None,
        };
        let live: Vec<u32> = self
            .grid
            .iter()
            .copied()
            .filter(|k| {
                self.rule(*k)
                    .is_some_and(|r| !r.deleted && r.fixed.is_none())
            })
            .collect();
        ui.horizontal(|ui| {
            ui.heading(&title);
            ui.weak(format!("{} rules", rows.len()));
        });
        ui.horizontal(|ui| {
            let blocked = match &ty {
                Some(t) => self.new_rule_blocked(t),
                None => Some("select a rule type in the tree first"),
            };
            if ui
                .add_enabled(blocked.is_none(), egui::Button::new("New Rule"))
                .on_disabled_hover_text(blocked.unwrap_or(""))
                .on_hover_text("Insert")
                .clicked()
            {
                if let Some(t) = &ty {
                    cmds.push(Cmd::New(t.clone()));
                }
            }
            if ui
                .add_enabled(!live.is_empty(), egui::Button::new("Duplicate Rule"))
                .on_disabled_hover_text("select rules in the list first")
                .clicked()
            {
                cmds.push(Cmd::Duplicate(live.clone()));
            }
            if ui
                .add_enabled(!live.is_empty(), egui::Button::new("Delete Rule"))
                .on_disabled_hover_text("select rules in the list first")
                .on_hover_text("Delete")
                .clicked()
            {
                cmds.push(Cmd::Delete(live.clone()));
            }
            let many = ty
                .as_ref()
                .is_some_and(|t| self.of_type(t).iter().filter(|r| !r.deleted).count() > 1);
            if ui
                .add_enabled(many, egui::Button::new("Priorities…"))
                .on_disabled_hover_text("select a rule type with more than one rule")
                .clicked()
            {
                if let Some(t) = &ty {
                    cmds.push(Cmd::Priorities(t.clone()));
                }
            }
        });
        if let Some(t) = &ty {
            match self.new_rule_blocked(t) {
                Some(why) if rows.is_empty() => {
                    ui.weak(format!("New Rule is not available: {why}."));
                }
                // Q-130: the empty type points at the button above, which fills it from the factory defaults
                None if rows.is_empty() => {
                    ui.weak("No rule of this type yet – New Rule above adds one with the factory defaults.");
                }
                _ => {}
            }
        }
        let mods = ui.input(|i| i.modifiers);
        let mut clicked: Option<u32> = None;
        let mut toggles: Vec<(u32, bool)> = Vec::new();
        egui::Grid::new("rules_summary")
            .striped(true)
            .num_columns(7)
            .show(ui, |ui| {
                for h in [
                    "Name",
                    "Priority",
                    "Enabled",
                    "Type",
                    "Category",
                    "Scope",
                    "Attributes",
                ] {
                    ui.strong(h);
                }
                ui.end_row();
                for k in &rows {
                    let Some(r) = self.rule(*k) else {
                        continue;
                    };
                    let (state, invalid, enabled) =
                        (r.state(), self.invalid(&Node::Rule(*k)), r.enabled());
                    let sel = self.grid.contains(k);
                    let name = r.name().to_string();
                    let resp =
                        ui.selectable_label(sel, decorated(ui, &name, state, invalid, enabled));
                    let l = format!("Row {name}");
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, &l)
                    });
                    if resp.double_clicked() {
                        cmds.push(Cmd::Select(Node::Rule(*k)));
                    } else if resp.clicked() {
                        clicked = Some(*k);
                    }
                    let deleted = state == RuleState::Deleted;
                    let editable = !deleted && r.fixed.is_none();
                    let ty_r = r.ty.clone();
                    resp.context_menu(|ui| {
                        let blocked = self.new_rule_blocked(&ty_r);
                        if ui
                            .add_enabled(blocked.is_none(), egui::Button::new("New Rule…"))
                            .on_disabled_hover_text(blocked.unwrap_or(""))
                            .clicked()
                        {
                            cmds.push(Cmd::New(ty_r.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(editable, egui::Button::new("Duplicate Rule"))
                            .clicked()
                        {
                            cmds.push(Cmd::Duplicate(vec![*k]));
                            ui.close();
                        }
                        if deleted {
                            if ui.button("Undo Deletion").clicked() {
                                cmds.push(Cmd::Undelete(*k));
                                ui.close();
                            }
                        } else if ui
                            .add_enabled(editable, egui::Button::new("Delete Rule"))
                            .clicked()
                        {
                            let mut keys: Vec<u32> = if self.grid.contains(k) {
                                self.grid.iter().copied().collect()
                            } else {
                                vec![*k]
                            };
                            keys.sort_unstable();
                            cmds.push(Cmd::Delete(keys));
                            ui.close();
                        }
                        if ui.button("Priorities…").clicked() {
                            cmds.push(Cmd::Priorities(ty_r.clone()));
                            ui.close();
                        }
                    });
                    ui.label(if deleted {
                        "–".to_string()
                    } else {
                        r.priority().to_string()
                    });
                    let mut on = enabled;
                    let c = ui.add_enabled(editable, egui::Checkbox::without_text(&mut on));
                    let l = format!("Enabled {name}");
                    c.widget_info(|| {
                        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, editable, on, &l)
                    });
                    if c.changed() {
                        toggles.push((*k, on));
                    }
                    ui.label(r.ty.display_name());
                    ui.label(category_of(&r.ty).map_or("Other", |c| c.name()));
                    let scope = if r.binary() {
                        format!("{}  –  {}", r.scope(1), r.scope(2))
                    } else {
                        r.scope(1)
                    };
                    ui.label(egui::RichText::new(scope).monospace());
                    ui.label(r.attributes(self.mil, &self.layer_keys));
                    ui.end_row();
                }
            });
        for (k, on) in toggles {
            self.set_param(k, "ENABLED", bool_text(on));
        }
        if let Some(k) = clicked {
            if let (true, Some(a)) = (mods.shift, self.grid_anchor) {
                let (i, j) = (
                    rows.iter().position(|x| *x == a),
                    rows.iter().position(|x| *x == k),
                );
                if let (Some(i), Some(j)) = (i, j) {
                    self.grid = rows[i.min(j)..=i.max(j)].iter().copied().collect();
                }
            } else if mods.command {
                if !self.grid.remove(&k) {
                    self.grid.insert(k);
                }
                self.grid_anchor = Some(k);
            } else {
                self.grid = BTreeSet::from([k]);
                self.grid_anchor = Some(k);
            }
        }
    }

    fn tree_ui(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<Cmd>) {
        let searching = !self.search.trim().is_empty();
        let root_bad = self.invalid(&Node::Root);
        let mut text = egui::RichText::new("Design Rules").strong();
        if root_bad {
            text = text.color(ui.visuals().error_fg_color);
        }
        let r = ui.selectable_label(self.selected == Node::Root, text);
        labeled(&r, egui::WidgetType::SelectableLabel, "Design Rules tree");
        if r.clicked() {
            cmds.push(Cmd::Select(Node::Root));
        }
        let toggle = |ui: &mut egui::Ui, id: &str, open: bool, what: &str, cmds: &mut Vec<Cmd>| {
            let r = ui.add(
                egui::Button::new(if open { "⏷" } else { "⏵" })
                    .frame(false)
                    .small(),
            );
            labeled(
                &r,
                egui::WidgetType::Button,
                &format!("{} {what}", if open { "Collapse" } else { "Expand" }),
            );
            if r.on_hover_text(if open { "Collapse" } else { "Expand" })
                .clicked()
            {
                cmds.push(Cmd::Toggle(id.to_string()));
            }
        };
        let mut cats: Vec<Option<RuleCategory>> =
            RuleCategory::ALL.iter().copied().map(Some).collect();
        if self.rules.iter().any(|r| category_of(&r.ty).is_none()) {
            cats.push(None);
        }
        for cat in cats {
            let types: Vec<RuleType> = match cat {
                Some(c) => RULE_TYPES
                    .iter()
                    .filter(|i| i.category == c)
                    .map(|i| i.ty.clone())
                    .collect(),
                None => self
                    .types()
                    .into_iter()
                    .filter(|t| t.info().is_none())
                    .collect(),
            };
            let shown: Vec<(RuleType, Vec<u32>)> = types
                .into_iter()
                .map(|t| {
                    let rules: Vec<u32> = self
                        .of_type(&t)
                        .iter()
                        .filter(|r| self.matches(r))
                        .map(|r| r.key)
                        .collect();
                    (t, rules)
                })
                .filter(|(_, rules)| !searching || !rules.is_empty())
                .collect();
            if searching && shown.is_empty() {
                continue;
            }
            let cname = cat.map_or("Other", |c| c.name());
            let cid = format!("c:{cname}");
            let copen = !self.collapsed.contains(&cid);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                toggle(ui, &cid, copen, cname, cmds);
                match cat {
                    Some(c) => {
                        let node = Node::Category(c);
                        let mut t = egui::RichText::new(cname);
                        if self.invalid(&node) {
                            t = t.color(ui.visuals().error_fg_color);
                        }
                        let r = ui.selectable_label(self.selected == node, t);
                        labeled(
                            &r,
                            egui::WidgetType::SelectableLabel,
                            &format!("{cname} category"),
                        );
                        if r.clicked() {
                            cmds.push(Cmd::Select(node));
                        }
                    }
                    None => {
                        ui.label(cname);
                    }
                }
            });
            if !copen {
                continue;
            }
            for (t, rules) in shown {
                let tname = t.display_name().to_string();
                let tid = format!("t:{tname}");
                let topen = !self.collapsed.contains(&tid);
                let node = Node::Type(t.clone());
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    if rules.is_empty() {
                        ui.add_space(18.0);
                    } else {
                        toggle(ui, &tid, topen, &tname, cmds);
                    }
                    let mut text = egui::RichText::new(&tname);
                    if self.invalid(&node) {
                        text = text.color(ui.visuals().error_fg_color);
                    } else if rules.is_empty() {
                        text = text.weak();
                    }
                    let r = ui.selectable_label(self.selected == node, text);
                    labeled(
                        &r,
                        egui::WidgetType::SelectableLabel,
                        &format!("{tname} rules"),
                    );
                    if r.clicked() {
                        cmds.push(Cmd::Select(node.clone()));
                    }
                    let t2 = t.clone();
                    r.context_menu(|ui| {
                        let blocked = self.new_rule_blocked(&t2);
                        if ui
                            .add_enabled(blocked.is_none(), egui::Button::new("New Rule…"))
                            .on_disabled_hover_text(blocked.unwrap_or(""))
                            .clicked()
                        {
                            cmds.push(Cmd::New(t2.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(rules.len() > 1, egui::Button::new("Priorities…"))
                            .clicked()
                        {
                            cmds.push(Cmd::Priorities(t2.clone()));
                            ui.close();
                        }
                    });
                    if !rules.is_empty() {
                        ui.weak(format!("({})", rules.len()));
                    }
                });
                if !topen {
                    continue;
                }
                for k in rules {
                    let Some(r) = self.rule(k) else {
                        continue;
                    };
                    let node = Node::Rule(k);
                    let (state, enabled, name) = (r.state(), r.enabled(), r.name().to_string());
                    let invalid = self.invalid(&node);
                    ui.horizontal(|ui| {
                        ui.add_space(58.0);
                        let resp = ui.selectable_label(
                            self.selected == node,
                            decorated(ui, &name, state, invalid, enabled),
                        );
                        let sel = self.selected == node;
                        let l = format!("Rule {name}");
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                sel,
                                &l,
                            )
                        });
                        if resp.clicked() {
                            cmds.push(Cmd::Select(node.clone()));
                        }
                        resp.context_menu(|ui| {
                            if state == RuleState::Deleted {
                                if ui.button("Undo Deletion").clicked() {
                                    cmds.push(Cmd::Undelete(k));
                                    ui.close();
                                }
                                return;
                            }
                            if ui.button("Duplicate Rule").clicked() {
                                cmds.push(Cmd::Duplicate(vec![k]));
                                ui.close();
                            }
                            if ui.button("Delete Rule").clicked() {
                                cmds.push(Cmd::Delete(vec![k]));
                                ui.close();
                            }
                        });
                    });
                }
            }
        }
    }

    fn run(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Select(n) => {
                if let Node::Rule(_) = n {
                    self.cells.clear();
                    self.cell_anchor = None;
                    self.cell_text.clear();
                }
                self.grid.clear();
                self.grid_anchor = None;
                self.selected = n;
            }
            Cmd::New(ty) => match self.new_rule(&ty) {
                Ok(k) => {
                    self.selected = Node::Rule(k);
                    self.collapsed.remove(&format!("t:{}", ty.display_name()));
                    self.status = format!(
                        "New {} rule \"{}\" (priority 1) – pending until Apply",
                        ty.display_name(),
                        self.rule(k).map_or("", |r| r.name())
                    );
                }
                Err(why) => self.status = format!("New Rule: {why}"),
            },
            Cmd::Duplicate(keys) => {
                let mut last = None;
                for k in keys {
                    last = self.duplicate(k).or(last);
                }
                if let Some(k) = last {
                    self.status = format!(
                        "Duplicated as \"{}\" – pending until Apply",
                        self.rule(k).map_or("", |r| r.name())
                    );
                    if matches!(self.selected, Node::Rule(_)) {
                        self.selected = Node::Rule(k);
                    }
                }
            }
            Cmd::Delete(keys) => {
                let n = self.delete(&keys);
                if n > 0 {
                    self.status = format!("{n} rules marked for deletion – pending until Apply");
                }
            }
            Cmd::Undelete(k) => {
                self.undelete(k);
            }
            Cmd::Priorities(ty) => {
                let selected = match self.selected {
                    Node::Rule(k) if self.rule(k).is_some_and(|r| r.ty == ty && !r.deleted) => {
                        Some(k)
                    }
                    _ => None,
                };
                self.priorities = Some(Priorities { ty, selected });
            }
            Cmd::Move(k, up) => {
                self.move_priority(k, up);
            }
            Cmd::Order(order) => self.set_order(&order),
            Cmd::Toggle(id) => {
                if !self.collapsed.remove(&id) {
                    self.collapsed.insert(id);
                }
            }
        }
    }

    /// The Edit Rule Priorities window.
    fn priorities_ui(&mut self, ctx: &egui::Context, cmds: &mut Vec<Cmd>) {
        let Some(mut p) = self.priorities.take() else {
            return;
        };
        let rows: Vec<(u32, String, String, bool)> = self
            .of_type(&p.ty)
            .iter()
            .filter(|r| !r.deleted)
            .map(|r| (r.key, r.name().to_string(), r.scope(1), r.enabled()))
            .collect();
        let mut open = true;
        let mut close = false;
        let dlg = crate::dialog_window(ctx, format!("Edit Rule Priorities – {}", p.ty.display_name()))
            .open(&mut open)
            .collapsible(false)
            .default_width(460.0)
            .default_pos(egui::pos2(420.0, 200.0))
            .show(ctx, |ui| {
                ui.weak("1 = the highest priority: the first rule whose scope matches an object is applied. Drag a row, or Alt+Up / Alt+Down.");
                let mut rects: Vec<(u32, egui::Rect)> = Vec::new();
                let mut dropped: Option<(u32, f32)> = None;
                egui::Grid::new("rule_priorities").num_columns(3).striped(true).show(ui, |ui| {
                    ui.strong("Priority");
                    ui.strong("Name");
                    ui.strong("Scope");
                    ui.end_row();
                    for (i, (k, name, scope, enabled)) in rows.iter().enumerate() {
                        ui.label((i + 1).to_string());
                        let sel = p.selected == Some(*k);
                        let mut t = egui::RichText::new(name);
                        if !enabled {
                            t = t.weak();
                        }
                        let r = ui.add(egui::Button::selectable(sel, t).sense(egui::Sense::click_and_drag()));
                        let l = format!("Priority row {name}");
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, &l)
                        });
                        if r.clicked() || r.drag_started() {
                            p.selected = Some(*k);
                        }
                        if r.drag_stopped() {
                            if let Some(pos) = r.interact_pointer_pos().or(ui.ctx().pointer_latest_pos()) {
                                dropped = Some((*k, pos.y));
                            }
                        }
                        rects.push((*k, r.rect));
                        ui.label(egui::RichText::new(scope).monospace());
                        ui.end_row();
                    }
                });
                if let Some((k, y)) = dropped {
                    // the row is dropped in front of the first other row whose middle lies below the pointer
                    let mut order: Vec<u32> = rects.iter().map(|(x, _)| *x).filter(|x| *x != k).collect();
                    let at = rects
                        .iter()
                        .filter(|(x, _)| *x != k)
                        .position(|(_, rc)| y < rc.center().y)
                        .unwrap_or(order.len());
                    order.insert(at, k);
                    if order != rects.iter().map(|(x, _)| *x).collect::<Vec<_>>() {
                        cmds.push(Cmd::Order(order));
                    }
                }
                ui.separator();
                let at = p.selected.and_then(|k| rows.iter().position(|r| r.0 == k));
                let (mut up, mut down) = (false, false);
                ui.horizontal(|ui| {
                    up = ui
                        .add_enabled(at.is_some_and(|i| i > 0), egui::Button::new("Increase Priority"))
                        .on_hover_text("Alt+Up")
                        .clicked();
                    down = ui
                        .add_enabled(
                            at.is_some_and(|i| i + 1 < rows.len()),
                            egui::Button::new("Decrease Priority"),
                        )
                        .on_hover_text("Alt+Down")
                        .clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                up |= ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp));
                down |= ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown));
                if let Some(k) = p.selected {
                    if up {
                        cmds.push(Cmd::Move(k, true));
                    } else if down {
                        cmds.push(Cmd::Move(k, false));
                    }
                }
                if !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    close = true;
                }
            });
        crate::esc_closes(ctx, &dlg, &mut open);
        if open && !close {
            self.priorities = Some(p);
        }
    }
}

impl crate::TracetiumApp {
    /// Design › Rules… (D, R): open the rules editor for board `doc`.
    pub fn open_rules_editor(&mut self, doc: &str) {
        let mil = self.egui_ctx.as_ref().is_some_and(crate::board_units_mil);
        let Some(p) = self.project.as_mut() else {
            return;
        };
        match p.load_board(doc) {
            Ok(lb) => self.rules_editor = Some(RulesEditor::open(doc, lb.board(), mil)),
            Err(e) => self.messages = vec![format!("[Error] {e}")],
        }
        if let (Some(w), Some(k)) = (self.rules_editor.as_mut(), p.kicad.as_ref()) {
            let from = p.file_label();
            w.kicad_line = Some(match &k.rules {
                Some(Ok(done)) => format!("KiCad project {from}: {} – {}", done.summary(), crate::kicad::RULES_WRITABLE),
                Some(Err(e)) => format!("KiCad project: {e}"),
                None => "KiCad board opened without its project file: no net classes or design rules – read only here".to_string(),
            });
        }
    }

    /// Write the pending edits of the open rules editor to its board as ONE undo step "Edit Design Rules" and
    /// re-read the rules. `force` = also when [`RulesEditor::apply_warnings`] has something to say (else the window
    /// asks first and nothing is written). Returns whether something was written.
    pub fn rules_apply(&mut self, force: bool, close: bool) -> bool {
        let Some(mut w) = self.rules_editor.take() else {
            return false;
        };
        let Some(Ok(lb)) = self.project.as_mut().and_then(|p| p.boards.get_mut(&w.doc)) else {
            return false;
        };
        if !w.pending() {
            if !close {
                w.status = "Nothing to apply".into();
                self.rules_editor = Some(w);
            }
            return false;
        }
        // the board of a KiCad project: its rules are a view of the project file's values – an edit that file has
        // no place for is not taken (the pending edits stay visible), the others are written there by File › Save
        let mut kicad_note = String::new();
        if w.kicad_line.is_some() {
            let mut b = tr_model::BoardBuilder::from_board(lb.board().clone());
            w.apply(&mut b);
            let candidate = b.build();
            let plan = self
                .project
                .as_ref()
                .map(|p| (p.kicad_rule_changes(&w.doc, &candidate), p.file_label()));
            match plan {
                Some((Ok(changes), file)) if !changes.is_empty() => {
                    kicad_note = format!(
                        " – File › Save writes {} value{} into {file}: {}",
                        changes.len(),
                        if changes.len() == 1 { "" } else { "s" },
                        crate::kicad::rule_change_labels(&changes)
                    );
                }
                Some((Ok(_), file)) => {
                    kicad_note = format!(" – {file} already holds these values");
                }
                Some((Err(why), _)) => {
                    w.status = format!("Not applied – {why}. Nothing was changed");
                    w.confirm = None;
                    self.rules_editor = Some(w);
                    return false;
                }
                None => {}
            }
        }
        let Some(Ok(lb)) = self.project.as_mut().and_then(|p| p.boards.get_mut(&w.doc)) else {
            return false;
        };
        if !force {
            let objects = w.analysis(lb.board()).objects;
            let lines = w.apply_warnings(objects);
            if !lines.is_empty() {
                w.confirm = Some(Confirm::Apply { close, lines });
                self.rules_editor = Some(w);
                return false;
            }
        }
        let count = |s: RuleState| w.rules.iter().filter(|r| r.state() == s).count();
        let (new, changed, deleted) = (
            count(RuleState::New),
            count(RuleState::Modified),
            count(RuleState::Deleted),
        );
        lb.ed.edit_with("Edit Design Rules", |b| w.apply(b));
        if !close {
            w.read(lb.board());
            w.confirm = None;
            w.status = format!(
                "Applied as one undo step (Edit Design Rules): {new} new, {changed} changed, {deleted} deleted{kicad_note}"
            );
            self.rules_editor = Some(w);
        }
        true
    }

    /// The rules editor window.
    pub(crate) fn rules_editor_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.rules_editor.take() else {
            return;
        };
        let Some(Ok(lb)) = self.project.as_ref().and_then(|p| p.boards.get(&w.doc)) else {
            return;
        };
        let board = lb.board();
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let mut stale = false;
        if w.stale(board) {
            if w.pending() {
                stale = true;
            } else {
                w.read(board);
            }
        }
        // the analysis follows the edits at once on a small board, after a pause in typing on a large one
        let cached = matches!(&w.analysis, Some((g, _)) if *g == w.generation);
        if !cached && w.changed_at == 0.0 {
            w.changed_at = now;
        }
        let quick = w.analysis.as_ref().is_none_or(|(_, a)| a.ms < 8.0);
        let ready = cached || quick || now - w.changed_at > 0.3;
        if ready {
            w.changed_at = 0.0;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let mut open = true;
        let mut choice = Choice::None;
        let mut cmds: Vec<Cmd> = Vec::new();
        // Enter is the default button (OK) only when no field had the keyboard when the frame began – the Enter
        // that ends a field's edit must not also close the window – and no drop-down is open
        let enter_free = !ctx.egui_wants_keyboard_input() && !ctx.any_popup_open();
        let units = if w.mil { "mil" } else { "mm" };
        let title = format!(
            "PCB Rules and Constraints Editor [{units}] – {}",
            crate::tab_name(&w.doc)
        );
        let dlg = crate::dialog_window(&ctx, title)
            .id(egui::Id::new("rules_editor_window"))
            .open(&mut open)
            .collapsible(false)
            .default_width(1040.0)
            .default_height(560.0)
            .default_pos(egui::pos2(120.0, 104.0))
            .show(&ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Search");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut w.search)
                            .id(egui::Id::new("rules_editor_search"))
                            .hint_text("name, comment, scope or value – words are alternatives")
                            .desired_width(300.0),
                    );
                    labeled(&r, egui::WidgetType::TextEdit, "Search rules");
                    if ui
                        .button(format!("Units: {units}"))
                        .on_hover_text("Ctrl+Q: switch the window between mm and mil (the board's units stay)")
                        .clicked()
                    {
                        w.mil = !w.mil;
                    }
                });
                if let Some(line) = &w.kicad_line {
                    ui.add(egui::Label::new(line.as_str()).wrap());
                }
                if stale {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "The board's rules changed while this window has pending edits (undo / redo).",
                        );
                        if ui.button("Re-read the rules (drop the pending edits)").clicked() {
                            w.read(board);
                        }
                    });
                }
                ui.separator();
                // what the window leaves between this line and its button row (the window is resizable)
                let h = ui.available_height() - 44.0;
                let h = if h.is_finite() {
                    h.clamp(240.0, 1200.0)
                } else {
                    460.0
                };
                ui.horizontal_top(|ui| {
                    // the separator between the two halves would take the window's whole remaining height
                    ui.set_max_height(h);
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        egui::ScrollArea::vertical()
                            .id_salt("rules_tree")
                            .max_height(h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| w.tree_ui(ui, &mut cmds));
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        egui::ScrollArea::both()
                            .id_salt("rules_detail")
                            .max_height(h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| match w.selected.clone() {
                                Node::Rule(k) => w.rule_ui(ui, board, k, ready, &mut cmds),
                                node => w.summary_ui(ui, &node, &mut cmds),
                            });
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let pending = w.pending();
                    if pending {
                        let count = |s: RuleState| w.rules.iter().filter(|r| r.state() == s).count();
                        ui.label(format!(
                            "Pending: {} new, {} changed, {} deleted",
                            count(RuleState::New),
                            count(RuleState::Modified),
                            count(RuleState::Deleted)
                        ));
                    }
                    ui.weak(&w.status);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(pending, egui::Button::new("Apply"))
                            .on_hover_text("Write the pending edits to the board: one undo step (Edit Design Rules)")
                            .clicked()
                        {
                            choice = Choice::Apply;
                        }
                        if ui.button("Cancel").clicked() {
                            choice = Choice::Cancel;
                        }
                        if ui
                            .button("OK")
                            .on_hover_text("Apply and close (Enter)")
                            .clicked()
                        {
                            choice = Choice::Ok;
                        }
                    });
                });
            });
        // keys of the window: they follow the pointer like everywhere in the application (a key pressed while the
        // pointer is over the board belongs to the board) – not while a text field has the keyboard, not while a
        // question or the priorities window is open
        let over = dlg.as_ref().is_some_and(|d| {
            ctx.pointer_latest_pos()
                .is_none_or(|p| d.response.rect.contains(p))
        });
        if over && w.confirm.is_none() && w.priorities.is_none() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)) {
                w.mil = !w.mil;
            }
            if !ctx.egui_wants_keyboard_input() {
                let keys: Vec<u32> = match &w.selected {
                    Node::Rule(k) => vec![*k],
                    _ => w.grid.iter().copied().collect(),
                };
                if !keys.is_empty()
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
                {
                    cmds.push(Cmd::Delete(keys.clone()));
                }
                let ty = match &w.selected {
                    Node::Type(t) => Some(t.clone()),
                    Node::Rule(k) => w.rule(*k).map(|r| r.ty.clone()),
                    _ => None,
                };
                if let Some(t) = ty {
                    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Insert)) {
                        cmds.push(Cmd::New(t));
                    }
                }
                if let Node::Rule(k) = w.selected {
                    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp)) {
                        cmds.push(Cmd::Move(k, true));
                    }
                    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown))
                    {
                        cmds.push(Cmd::Move(k, false));
                    }
                }
                if enter_free
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                {
                    choice = Choice::Ok;
                }
            }
        }
        crate::esc_closes(&ctx, &dlg, &mut open);
        if !open {
            choice = Choice::Cancel;
        }
        w.priorities_ui(&ctx, &mut cmds);
        // the question window
        let mut answer: Option<bool> = None;
        if let Some(c) = w.confirm.clone() {
            let mut copen = true;
            let q = crate::prompt_window(&ctx, "Edit Design Rules")
                .id(egui::Id::new("rules_editor_confirm"))
                .open(&mut copen)
                .collapsible(false)
                .resizable(false)
                .default_pos(egui::pos2(380.0, 240.0))
                .show(&ctx, |ui| match &c {
                    Confirm::Apply { lines, .. } => {
                        ui.label("Before the edits are written to the board:");
                        for l in lines {
                            ui.colored_label(ui.visuals().warn_fg_color, format!("• {l}"));
                        }
                        ui.weak("An invalid rule is saved as it is; a rule whose scope does not parse is never applied.");
                        ui.horizontal(|ui| {
                            if ui.button("Apply anyway").clicked() {
                                answer = Some(true);
                            }
                            if ui.button("Go back").clicked() {
                                answer = Some(false);
                            }
                        });
                    }
                    Confirm::Discard => {
                        ui.label("The rules have pending edits that were not applied.");
                        ui.horizontal(|ui| {
                            if ui.button("Discard the edits").clicked() {
                                answer = Some(true);
                            }
                            if ui.button("Keep editing").clicked() {
                                answer = Some(false);
                            }
                        });
                    }
                });
            crate::esc_closes(&ctx, &q, &mut copen);
            if !copen {
                answer = Some(false);
            }
        }
        for c in cmds {
            w.run(c);
        }
        let confirm = w.confirm.clone();
        match (answer, confirm) {
            (Some(false), _) => {
                w.confirm = None;
                self.rules_editor = Some(w);
            }
            (Some(true), Some(Confirm::Discard)) => {}
            (Some(true), Some(Confirm::Apply { close, .. })) => {
                w.confirm = None;
                self.rules_editor = Some(w);
                self.rules_apply(true, close);
            }
            _ => match choice {
                Choice::None => self.rules_editor = Some(w),
                Choice::Cancel => {
                    if w.pending() {
                        w.confirm = Some(Confirm::Discard);
                        self.rules_editor = Some(w);
                    }
                }
                Choice::Apply | Choice::Ok => {
                    self.rules_editor = Some(w);
                    self.rules_apply(false, choice == Choice::Ok);
                }
            },
        }
    }
}

/// The built-in template of a New Rule for a type the board has no rule of (Q-112, Q-127, Q-130): the factory record
/// RefEDA wrote for a rule of that kind made unchanged by its rule factory (N-046, `rules_zoo.PcbDoc` `DEF_<n>`,
/// [`tr_model::rule_factory`]) – key order, layer, net scope, scopes and values as there; NAME / PRIORITY / UNIQUEID
/// are set by New Rule. Only for types whose file keys are known ([`RuleType::verified`]).
pub fn builtin_template(ty: &RuleType) -> Option<Record> {
    let info = ty.info()?;
    let kind = info.kind?;
    let text = tr_model::rule_factory::factory_record(info.ordinal)?;
    if tr_model::rule_factory::factory_kind(text) != Some(kind) {
        return None;
    }
    Some(
        text.split('|')
            .filter(|kv| !kv.is_empty())
            .filter_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                Some((k.to_string(), v.to_string()))
            })
            .collect(),
    )
}
