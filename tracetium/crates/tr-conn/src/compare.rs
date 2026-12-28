//! Differences between the compiled design and a board, with a decision per difference (QUEUE Q-050): the data
//! behind Project › Show Differences, Design › Update Schematics and Project › Component Links.
//!
//! Pure: no file access, no UI. [`compare`] runs the schematic → PCB comparison of [`crate::sync::diff`] (unchanged –
//! there is ONE matching rule) and groups its rows into differences: one per component-level row, one per net row,
//! one per PIN (a pad that leaves a net and joins another is one difference). Rows that exist only because of
//! another difference – the pins of an added component, the pins of a removed net – are folded into it.
//!
//! Every difference can be resolved on the board (its rows of the forward list). Three kinds can also be resolved
//! in the schematic: designator, comment and footprint ([`SchChange`]) – the properties the reference tool takes
//! back from a board. [`order`] turns the decisions into ONE mixed order: board rows (a subset of the forward list,
//! dependencies kept) and sheet rows. [`validate_design`] checks the sheet rows on the design as it would be after
//! them; [`design_edits`] lists the property edits of the sheet objects (applied by the editor).
//!
//! Component links ([`LinkState`]): matched = by link only, the unmatched lists of both sides, pairing by
//! designator / comment / footprint and the link edits of the board.
//!
//! Licence: MIT OR Apache-2.0.

use crate::sync::{self, Change, ChangeKind, ChangeList, Probe, SyncOptions};
use crate::{natural, CompiledComponent, Netlist};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use tr_model::sch::SchId;
use tr_model::{Board, ComponentId, ComponentKind};

/// What is done about a difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Decision {
    #[default]
    NoChange,
    /// Change the board so it matches the schematic.
    UpdateBoard,
    /// Change the schematic so it matches the board.
    UpdateDesign,
}

/// Comparison type – the groups of the Differences window, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiffType {
    ExtraComponent,
    DifferentFootprint,
    DifferentDesignator,
    DifferentComment,
    /// Component parameters (QUEUE Q-054 phase 6): resolved on the board only.
    DifferentParameters,
    ChangedLink,
    ExtraNet,
    ChangedNetName,
    ExtraPinInNet,
    /// Classes and differential pairs (QUEUE Q-054): resolved on the board only.
    ExtraClass,
    ExtraClassMember,
    ExtraDiffPair,
    ChangedDiffPair,
    /// Rules of directives and rooms of sheets (QUEUE Q-303): the side that is filled tells where the object is.
    ExtraRule,
    ExtraRoomDefinition,
    ChangedRule,
}

impl DiffType {
    pub const ALL: [DiffType; 16] = [
        DiffType::ExtraComponent,
        DiffType::DifferentFootprint,
        DiffType::DifferentDesignator,
        DiffType::DifferentComment,
        DiffType::DifferentParameters,
        DiffType::ChangedLink,
        DiffType::ExtraNet,
        DiffType::ChangedNetName,
        DiffType::ExtraPinInNet,
        DiffType::ExtraClass,
        DiffType::ExtraClassMember,
        DiffType::ExtraDiffPair,
        DiffType::ChangedDiffPair,
        DiffType::ExtraRule,
        DiffType::ExtraRoomDefinition,
        DiffType::ChangedRule,
    ];
    pub fn title(self) -> &'static str {
        match self {
            DiffType::ExtraComponent => "Extra Components",
            DiffType::DifferentFootprint => "Different Footprints",
            DiffType::DifferentDesignator => "Different Designators",
            DiffType::DifferentComment => "Different Comments",
            DiffType::DifferentParameters => "Different Parameters",
            DiffType::ChangedLink => "Changed Component Links",
            DiffType::ExtraNet => "Extra Nets",
            DiffType::ChangedNetName => "Changed Net Names",
            DiffType::ExtraPinInNet => "Extra Pins In Nets",
            DiffType::ExtraClass => "Extra Classes",
            DiffType::ExtraClassMember => "Extra Class Members",
            DiffType::ExtraDiffPair => "Extra Differential Pairs",
            DiffType::ChangedDiffPair => "Different Differential Pairs",
            // measured names of the reference tool
            DiffType::ExtraRule => "Extra Rules",
            DiffType::ExtraRoomDefinition => "Extra Room Definitions",
            DiffType::ChangedRule => "Changed Rule",
        }
    }
}

/// The property of a schematic component a sheet row changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SheetProp {
    Footprint,
    Designator,
    Comment,
    /// A designator of a component of a repeated sheet: stored in the project's annotation file (QUEUE Q-104).
    BoardDesignator,
    /// Two pins of a part exchange their designators (QUEUE Q-104, pin swap on the board).
    SwapPins,
    /// Two part objects of a multi-part component exchange their part (QUEUE Q-104, part swap on the board).
    SubPart,
    /// Two net labels that alone name the nets of two swapped pins exchange their texts (QUEUE Q-134: Allow
    /// Pin-Swapping Using Adding / Removing Net-Labels; the symbol stays as in the library).
    SwapLabels,
    /// The component's parameters take the board component's list (QUEUE Q-117).
    Parameters,
}

impl SheetProp {
    pub const ALL: [SheetProp; 8] = [
        SheetProp::Footprint,
        SheetProp::Designator,
        SheetProp::Comment,
        SheetProp::Parameters,
        SheetProp::BoardDesignator,
        SheetProp::SwapPins,
        SheetProp::SwapLabels,
        SheetProp::SubPart,
    ];
    /// Heading of the group in the change order (the same words as the board groups).
    pub fn title(self) -> &'static str {
        match self {
            SheetProp::Footprint => "Change Component Footprints",
            SheetProp::Designator => "Change Component Designators",
            SheetProp::Comment => "Change Component Comments",
            SheetProp::BoardDesignator => "Change Board-Level Designators",
            SheetProp::SwapPins => "Swap Pins",
            SheetProp::SubPart => "Change Sub Parts",
            SheetProp::SwapLabels => "Swap Pins By Net Labels",
            SheetProp::Parameters => "Change Component Parameters",
        }
    }
}

/// A change of a schematic component that brings it in line with the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchChange {
    pub kind: SheetProp,
    /// Index into `Netlist::components`.
    pub component: usize,
    /// The component's designator in the design as it is.
    pub designator: String,
    /// Sheet document of the component (first part).
    pub doc: String,
    pub from: String,
    pub to: String,
    /// Footprint: the library the board component names (empty: the model's library is kept).
    pub library: String,
    /// Swap Pins / Change Sub Part: (document, object, new value) – pin designators / part numbers (QUEUE Q-104).
    pub targets: Vec<(String, SchId, String)>,
    /// Board-level designator: the uid path of the component (the annotation file's key).
    pub uid_path: String,
    /// Parameters: the edits of the component's parameter objects (QUEUE Q-117).
    pub params: Vec<crate::params::ParamEdit>,
}

impl SchChange {
    /// The "Affected Object" column.
    pub fn object(&self) -> String {
        match self.kind {
            SheetProp::Designator | SheetProp::BoardDesignator => {
                format!("{} -> {}", self.from, self.to)
            }
            SheetProp::SwapPins => {
                format!("{}: pins {} <-> {}", self.designator, self.from, self.to)
            }
            SheetProp::SubPart => {
                format!("{}: parts {} <-> {}", self.designator, self.from, self.to)
            }
            SheetProp::SwapLabels => format!(
                "{}: pins {} <-> {} (net labels)",
                self.designator, self.from, self.to
            ),
            SheetProp::Parameters => format!("{}: {}", self.designator, self.to),
            SheetProp::Footprint if self.from.is_empty() => {
                format!("{}: add {}", self.designator, self.to)
            }
            _ => format!("{}: {} -> {}", self.designator, self.from, self.to),
        }
    }
}

/// One row of a change order that changes a sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct SchRow {
    /// Number of the row – continues the numbers of the board rows of the same order.
    pub id: u32,
    pub change: SchChange,
    pub enabled: bool,
    pub check: Option<Result<(), String>>,
    pub done: Option<Result<(), String>>,
    pub probe: Option<Probe>,
}

/// One difference between the design and the board.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// Stable number (1-based, order of the list).
    pub id: u32,
    pub ty: DiffType,
    /// What the schematic has (`None`: nothing – the object exists on the board only).
    pub design: Option<String>,
    /// What the board has.
    pub board: Option<String>,
    /// Rows of the forward list that resolve the difference on the board (the folded rows included).
    pub to_board: Vec<u32>,
    /// The change that resolves it in the schematic; `None`: that direction cannot be done.
    pub to_design: Option<SchChange>,
    /// Why the schematic cannot be changed (empty when it can).
    pub why_not_design: String,
    /// Why the board cannot be changed when `to_board` is empty (QUEUE Q-104: the ECO Generation tab, Advanced Mode).
    pub why_not_board: String,
    pub decision: Decision,
    pub probe_design: Option<Probe>,
    pub probe_board: Option<Probe>,
    /// The rows folded into the difference, as text (children of the tree).
    pub children: Vec<String>,
}

impl Difference {
    /// One line for lists and reports.
    pub fn label(&self) -> String {
        match (&self.design, &self.board) {
            (Some(d), Some(b)) if d == b => d.clone(),
            (Some(d), Some(b)) => format!("{d} / {b}"),
            (Some(d), None) => d.clone(),
            (None, Some(b)) => b.clone(),
            (None, None) => String::new(),
        }
    }
}

/// The differences of one comparison.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Differences {
    pub items: Vec<Difference>,
    /// The schematic → PCB change list the differences were grouped from (every row enabled).
    pub forward: ChangeList,
    /// Design components / board nets compared (for the "no differences" sentence).
    pub compared: (usize, usize),
}

/// The change order made from the decisions: board rows first, then sheet rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MixedOrder {
    pub board: ChangeList,
    pub sheet: Vec<SchRow>,
}

impl MixedOrder {
    pub fn is_empty(&self) -> bool {
        self.board.is_empty() && self.sheet.is_empty()
    }
    /// Sheet rows per group (groups without rows left out).
    pub fn sheet_groups(&self) -> Vec<(SheetProp, Vec<&SchRow>)> {
        SheetProp::ALL
            .iter()
            .filter_map(|k| {
                let v: Vec<&SchRow> = self.sheet.iter().filter(|r| r.change.kind == *k).collect();
                (!v.is_empty()).then_some((*k, v))
            })
            .collect()
    }
}

impl Differences {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn get(&self, id: u32) -> Option<&Difference> {
        self.items.iter().find(|d| d.id == id)
    }
    /// Differences per comparison type (types without one left out).
    pub fn groups(&self) -> Vec<(DiffType, Vec<&Difference>)> {
        DiffType::ALL
            .iter()
            .filter_map(|t| {
                let v: Vec<&Difference> = self.items.iter().filter(|d| d.ty == *t).collect();
                (!v.is_empty()).then_some((*t, v))
            })
            .collect()
    }
    /// Can difference `id` take this decision? `Err` = the sentence shown on the greyed choice.
    pub fn can(&self, id: u32, decision: Decision) -> Result<(), String> {
        let Some(d) = self.get(id) else {
            return Err("no such difference".into());
        };
        match decision {
            Decision::NoChange => Ok(()),
            Decision::UpdateBoard if d.to_board.is_empty() => Err(if d.why_not_board.is_empty() {
                "the schematic part has no footprint model – nothing to change on the board".into()
            } else {
                d.why_not_board.clone()
            }),
            Decision::UpdateBoard => Ok(()),
            Decision::UpdateDesign if d.to_design.is_some() => Ok(()),
            Decision::UpdateDesign => Err(d.why_not_design.clone()),
        }
    }
    /// Set the decision of a difference; false (nothing changed) when that direction cannot be done.
    pub fn set(&mut self, id: u32, decision: Decision) -> bool {
        if self.can(id, decision).is_err() {
            return false;
        }
        match self.items.iter_mut().find(|d| d.id == id) {
            Some(d) => {
                d.decision = decision;
                true
            }
            None => false,
        }
    }
    /// Set the decision of several differences; returns how many could NOT take it (they keep theirs).
    pub fn set_many(&mut self, ids: &[u32], decision: Decision) -> usize {
        ids.iter().filter(|id| !self.set(**id, decision)).count()
    }
    /// Reverse the direction of the given differences: board ↔ schematic; a difference whose other direction
    /// cannot be done falls back to No Change. Returns how many fell back.
    pub fn reverse(&mut self, ids: &[u32]) -> usize {
        let mut fell = 0;
        for id in ids {
            let Some(cur) = self.get(*id).map(|d| d.decision) else {
                continue;
            };
            let want = match cur {
                Decision::UpdateBoard => Decision::UpdateDesign,
                Decision::UpdateDesign => Decision::UpdateBoard,
                Decision::NoChange => continue,
            };
            if !self.set(*id, want) {
                self.set(*id, Decision::NoChange);
                fell += 1;
            }
        }
        fell
    }
    fn owner_of_row(&self) -> HashMap<u32, u32> {
        let mut m = HashMap::new();
        for d in &self.items {
            for r in &d.to_board {
                m.insert(*r, d.id);
            }
        }
        m
    }
    /// A difference decided "update the board" whose rows need the rows of another difference that is NOT going to
    /// the board: the id of that difference. Such a difference is left out of the order (it counts as No Change).
    pub fn needs(&self, id: u32) -> Option<u32> {
        let owner = self.owner_of_row();
        let mut seen = HashSet::new();
        self.needs_inner(id, &owner, &mut seen)
    }
    fn needs_inner(
        &self,
        id: u32,
        owner: &HashMap<u32, u32>,
        seen: &mut HashSet<u32>,
    ) -> Option<u32> {
        if !seen.insert(id) {
            return None;
        }
        let d = self.get(id)?;
        if d.decision != Decision::UpdateBoard {
            return None;
        }
        for r in &d.to_board {
            let Some(c) = self.forward.get(*r) else {
                continue;
            };
            for dep in &c.depends_on {
                let Some(o) = owner.get(dep).copied().filter(|o| *o != id) else {
                    continue;
                };
                let od = self.get(o)?;
                if od.decision != Decision::UpdateBoard
                    || self.needs_inner(o, owner, seen).is_some()
                {
                    return Some(o);
                }
            }
        }
        None
    }
    /// The decision as it will be carried out ("update the board" that needs a difference left out = No Change).
    pub fn effective(&self, id: u32) -> Decision {
        match self.get(id).map(|d| d.decision) {
            Some(Decision::UpdateBoard) if self.needs(id).is_some() => Decision::NoChange,
            Some(x) => x,
            None => Decision::NoChange,
        }
    }
    /// (to the board, to the schematic, no change) as they will be carried out.
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut n = (0, 0, 0);
        for d in &self.items {
            match self.effective(d.id) {
                Decision::UpdateBoard => n.0 += 1,
                Decision::UpdateDesign => n.1 += 1,
                Decision::NoChange => n.2 += 1,
            }
        }
        n
    }
    /// The change-order columns of a difference under its decision: (action, affected object, true = the board is
    /// the affected document / false = a sheet).
    pub fn action(&self, id: u32) -> (&'static str, String, Option<bool>) {
        let Some(d) = self.get(id) else {
            return ("", String::new(), None);
        };
        match self.effective(id) {
            Decision::UpdateBoard => {
                let first = d.to_board.iter().filter_map(|r| self.forward.get(*r));
                // the row that names the difference: the component / net row, not a folded pin row
                let head = first
                    .clone()
                    .find(|c| {
                        !matches!(
                            c.kind,
                            ChangeKind::AddPinToNet { .. } | ChangeKind::RemovePinFromNet { .. }
                        )
                    })
                    .or_else(|| first.clone().next());
                match head {
                    Some(_) if d.ty == DiffType::ExtraPinInNet => ("Modify", d.label(), Some(true)),
                    Some(c) => (c.kind.action(), c.kind.object(), Some(true)),
                    None => ("No Action", String::new(), None),
                }
            }
            Decision::UpdateDesign => match &d.to_design {
                Some(s) => ("Modify", s.object(), Some(false)),
                None => ("No Action", String::new(), None),
            },
            Decision::NoChange => ("No Action", String::new(), None),
        }
    }
}

fn blank_to_empty(s: &str) -> String {
    if s.trim().is_empty() {
        String::new()
    } else {
        s.to_string()
    }
}

/// Sheet objects of design component `c` (its first document).
fn sheet_probe(c: &CompiledComponent) -> Option<Probe> {
    let objects: Vec<SchId> = c
        .objects
        .iter()
        .filter(|(d, _)| *d == c.doc)
        .map(|(_, o)| *o)
        .collect();
    (!objects.is_empty()).then(|| Probe::Sheet(c.doc.clone(), objects))
}

/// The pins of design net `name` on the sheet that holds most of them.
fn net_probe(design: &Netlist, name: &str) -> Option<Probe> {
    let net = design.nets.iter().find(|n| n.name == name)?;
    let mut by_doc: BTreeMap<&str, Vec<SchId>> = BTreeMap::new();
    for p in &net.pins {
        if let Some(o) = p.object {
            by_doc.entry(p.sheet.as_str()).or_default().push(o);
        }
    }
    by_doc
        .into_iter()
        .max_by(|a, b| a.1.len().cmp(&b.1.len()).then(b.0.cmp(a.0)))
        .map(|(doc, objects)| Probe::Sheet(doc.to_string(), objects))
}

const WHY_BOARD_ONLY: &str =
    "only the board can be changed: the schematic defines components, nets and pins";
const WHY_RULE_ON_SHEET: &str =
    "the rule comes from a directive on the sheet – change the directive there";
const WHY_NOT_FROM_BOARD: &str = "rules and rooms go from the schematic to the board only";
const WHY_RULE_KEPT: &str =
    "Update PCB does not change a rule the board already has – change it in Design › Rules…";
const WHY_RULE_NOT_REMOVED: &str =
    "Update PCB does not remove rules – remove it in Design › Rules…";
const WHY_ROOM_NOT_REMOVED: &str = "Update PCB does not remove rooms – remove it on the board";
const WHY_LINK: &str = "the link is stored on the board only";
const WHY_SHARED: &str =
    "the part stands for several board components (repeated sheet): its designator can go to the annotation file only (Project Options › ECO Generation › Push Component Designator Changes to Annotation File)";
const WHY_SWAP_OFF: &str =
    "pin swaps go back to the schematic only when Project Options › Options › Allow Pin-Swapping allows it";
const WHY_SWAP_LABEL: &str =
    "only the net-label method is allowed and a pin's net is not named by one net label of its own (pin, wires and one label – no other pin, port, power port or sheet entry) – allow Changing Schematic Pins in Project Options › Options";
const WHY_SWAP_MAP: &str =
    "the part's pins have a pin map to other pad names – swap the pins in the part's footprint model by hand";
const WHY_NO_OBJECT: &str = "the component has no sheet object to change";

/// What is known of a difference once its row is read: (index, probe in the schematic, probe on the board, the way
/// back to the schematic or why there is none).
type Late = (
    usize,
    Option<Probe>,
    Option<Probe>,
    Option<(Option<SchChange>, String)>,
);

/// Compare the design with the board: every difference, decision No Change.
pub fn compare(design: &Netlist, board: &Board, opts: &SyncOptions) -> Differences {
    // the window shows every difference; what the ECO Generation tab ignores is greyed below, not hidden
    let mut all = opts.clone();
    all.eco_filter = false;
    let mut forward = sync::diff(design, board, &all);
    for c in &mut forward.changes {
        c.enabled = true;
    }
    let dc = &design.components;
    let d_of: HashMap<ComponentId, usize> = forward.matched.iter().copied().collect();
    let des_index: HashMap<&str, usize> = dc
        .iter()
        .enumerate()
        .map(|(i, c)| (c.designator.as_str(), i))
        .collect();
    let back = |i: usize, kind: SheetProp, from: String, to: String, library: String| {
        let c = &dc[i];
        let objects = match kind {
            SheetProp::Designator => c.back.designators.len(),
            // a part without a Comment record / a footprint model fails Validate with its own sentence
            _ => c.objects.len(),
        };
        if c.back.shared && kind == SheetProp::Designator && opts.project.push_to_annotation {
            // a repeated sheet: the board-level designator goes to the annotation file (Q-104)
            (
                Some(SchChange {
                    kind: SheetProp::BoardDesignator,
                    component: i,
                    designator: c.designator.clone(),
                    doc: c.doc.clone(),
                    from: c.designator.clone(),
                    to,
                    library,
                    targets: Vec::new(),
                    uid_path: c.uid_path.clone(),
                    params: Vec::new(),
                }),
                String::new(),
            )
        } else if c.back.shared {
            (None, WHY_SHARED.to_string())
        } else if objects == 0 {
            (None, WHY_NO_OBJECT.to_string())
        } else {
            (
                Some(SchChange {
                    kind,
                    component: i,
                    designator: c.designator.clone(),
                    doc: c.doc.clone(),
                    from,
                    to,
                    library,
                    targets: Vec::new(),
                    uid_path: c.uid_path.clone(),
                    params: Vec::new(),
                }),
                String::new(),
            )
        }
    };

    let mut items: Vec<Difference> = Vec::new();
    let mut new = |ty: DiffType, design: Option<String>, board: Option<String>, row: u32| {
        items.push(Difference {
            id: 0,
            ty,
            design,
            board,
            to_board: vec![row],
            to_design: None,
            why_not_design: WHY_BOARD_ONLY.to_string(),
            why_not_board: String::new(),
            decision: Decision::NoChange,
            probe_design: None,
            probe_board: None,
            children: Vec::new(),
        });
        items.len() - 1
    };
    // difference index of: an added component (by designator), a removed component, an added net (by name), a
    // removed net
    let mut add_comp: HashMap<String, usize> = HashMap::new();
    let mut rem_comp: HashMap<ComponentId, usize> = HashMap::new();
    let mut add_net: HashMap<String, usize> = HashMap::new();
    let mut rem_net: HashMap<tr_model::NetId, usize> = HashMap::new();
    let mut tmp: Vec<Late> = Vec::new();
    for c in &forward.changes {
        let board_probe = |b: ComponentId| Some(Probe::BoardComponent(b));
        match &c.kind {
            // QUEUE Q-303: a rule / room the board does not have – the schematic side is filled
            ChangeKind::AddRoom { .. } | ChangeKind::AddRule { .. } => {
                let ty = match &c.kind {
                    ChangeKind::AddRoom { .. } => DiffType::ExtraRoomDefinition,
                    _ => DiffType::ExtraRule,
                };
                let k = new(ty, Some(c.kind.object()), None, c.id);
                tmp.push((k, c.probe.clone(), None, None));
            }
            ChangeKind::AddComponent {
                component,
                designator,
                footprint,
            } => {
                let k = new(
                    DiffType::ExtraComponent,
                    Some(format!("{designator} ({footprint})")),
                    None,
                    c.id,
                );
                add_comp.insert(designator.clone(), k);
                tmp.push((k, sheet_probe(&dc[*component]), None, None));
            }
            ChangeKind::RemoveComponent {
                board: b,
                designator,
            } => {
                let fp = board
                    .component(*b)
                    .map(|x| x.footprint.clone())
                    .unwrap_or_default();
                let k = new(
                    DiffType::ExtraComponent,
                    None,
                    Some(format!("{designator} ({fp})")),
                    c.id,
                );
                rem_comp.insert(*b, k);
                tmp.push((k, None, board_probe(*b), None));
            }
            ChangeKind::ChangeFootprint {
                board: b,
                component,
                designator,
                from,
                to,
            } => {
                let k = new(
                    DiffType::DifferentFootprint,
                    Some(format!("{designator}: {to}")),
                    Some(format!("{designator}: {from}")),
                    c.id,
                );
                let library = board
                    .component(*b)
                    .map(|x| {
                        if x.library.is_empty() {
                            x.source
                                .as_ref()
                                .map(|s| s.footprint_library.clone())
                                .unwrap_or_default()
                        } else {
                            x.library.clone()
                        }
                    })
                    .unwrap_or_default();
                let bk = back(
                    *component,
                    SheetProp::Footprint,
                    to.clone(),
                    from.clone(),
                    library,
                );
                tmp.push((k, sheet_probe(&dc[*component]), board_probe(*b), Some(bk)));
            }
            ChangeKind::ChangeDesignator { board: b, from, to } => {
                let k = new(
                    DiffType::DifferentDesignator,
                    Some(to.clone()),
                    Some(from.clone()),
                    c.id,
                );
                let (pd, bk) = match d_of.get(b) {
                    Some(&i) => (
                        sheet_probe(&dc[i]),
                        Some(back(
                            i,
                            SheetProp::Designator,
                            dc[i].source_designator.clone(),
                            from.clone(),
                            String::new(),
                        )),
                    ),
                    None => (None, None),
                };
                tmp.push((k, pd, board_probe(*b), bk));
            }
            ChangeKind::ChangeComment {
                board: b,
                designator,
                from,
                to,
            } => {
                let k = new(
                    DiffType::DifferentComment,
                    Some(format!("{designator}: {to}")),
                    Some(format!("{designator}: {from}")),
                    c.id,
                );
                let (pd, bk) = match d_of.get(b) {
                    Some(&i) => (
                        sheet_probe(&dc[i]),
                        Some(back(
                            i,
                            SheetProp::Comment,
                            to.clone(),
                            blank_to_empty(from),
                            String::new(),
                        )),
                    ),
                    None => (None, None),
                };
                tmp.push((k, pd, board_probe(*b), bk));
            }
            ChangeKind::UpdateLink {
                board: b,
                component,
                designator,
                ..
            } => {
                let bd = board
                    .component(*b)
                    .map(|x| x.designator.clone())
                    .unwrap_or_default();
                let k = new(
                    DiffType::ChangedLink,
                    Some(designator.clone()),
                    Some(bd),
                    c.id,
                );
                tmp.push((
                    k,
                    sheet_probe(&dc[*component]),
                    board_probe(*b),
                    Some((None, WHY_LINK.to_string())),
                ));
            }
            ChangeKind::AddNet { name } => {
                let k = new(DiffType::ExtraNet, Some(name.clone()), None, c.id);
                add_net.insert(name.clone(), k);
                tmp.push((k, net_probe(design, name), None, None));
            }
            ChangeKind::RemoveNet { board: n, name, .. } => {
                let k = new(DiffType::ExtraNet, None, Some(name.clone()), c.id);
                rem_net.insert(*n, k);
                tmp.push((k, None, Some(Probe::BoardNet(*n)), None));
            }
            ChangeKind::ChangeNetName { board: n, from, to } => {
                let k = new(
                    DiffType::ChangedNetName,
                    Some(to.clone()),
                    Some(from.clone()),
                    c.id,
                );
                tmp.push((k, net_probe(design, to), Some(Probe::BoardNet(*n)), None));
            }
            ChangeKind::AddPinToNet { .. } | ChangeKind::RemovePinFromNet { .. } => {}
            // parameters (Q-054 phase 6); the way back takes the board's list onto every part (Q-117)
            ChangeKind::ChangeParameters {
                board: b,
                designator,
                summary,
                ..
            } => {
                let k = new(
                    DiffType::DifferentParameters,
                    Some(format!("{designator}: {summary}")),
                    Some(designator.clone()),
                    c.id,
                );
                let list = board
                    .component(*b)
                    .and_then(|x| x.user_parameters.clone())
                    .unwrap_or_default();
                let (pd, bk) = match d_of.get(b) {
                    Some(&i) => {
                        let d = &dc[i];
                        let bk = match crate::params::back(&d.back.params, &d.objects, &list) {
                            Ok(edits) if !edits.is_empty() => {
                                let (ch, why) = back(
                                    i,
                                    SheetProp::Parameters,
                                    String::new(),
                                    crate::params::edits_summary(&edits),
                                    String::new(),
                                );
                                (
                                    ch.map(|mut ch| {
                                        ch.params = edits;
                                        ch
                                    }),
                                    why,
                                )
                            }
                            Ok(_) => (None, WHY_BOARD_ONLY.to_string()),
                            Err(why) => (None, why),
                        };
                        (sheet_probe(d), Some(bk))
                    }
                    None => (None, None),
                };
                tmp.push((k, pd, board_probe(*b), bk));
            }
            // classes and pairs go from the schematic to the board only (as in the reference tool)
            ChangeKind::AddClass { kind, name } => {
                let k = new(
                    DiffType::ExtraClass,
                    Some(format!("{}: {name}", kind.title())),
                    None,
                    c.id,
                );
                tmp.push((k, c.probe.clone(), None, None));
            }
            ChangeKind::AddClassMember { kind, .. } => {
                let k = new(
                    DiffType::ExtraClassMember,
                    Some(format!("{}: {}", kind.title(), c.kind.object())),
                    None,
                    c.id,
                );
                tmp.push((k, c.probe.clone(), None, None));
            }
            ChangeKind::RemoveClassMember { kind, .. } => {
                let k = new(
                    DiffType::ExtraClassMember,
                    None,
                    Some(format!("{}: {}", kind.title(), c.kind.object())),
                    c.id,
                );
                tmp.push((k, c.probe.clone(), None, None));
            }
            ChangeKind::AddDiffPair { .. } => {
                let k = new(DiffType::ExtraDiffPair, Some(c.kind.object()), None, c.id);
                tmp.push((k, c.probe.clone(), None, None));
            }
            ChangeKind::RemoveDiffPair { name, .. } => {
                let k = new(DiffType::ExtraDiffPair, None, Some(name.clone()), c.id);
                tmp.push((k, None, None, None));
            }
            ChangeKind::ChangeDiffPair { board: b, name, .. } => {
                let have = board
                    .diff_pairs()
                    .get(*b)
                    .map(|p| {
                        let n = |id| board.net(id).map(|x| x.name.clone()).unwrap_or_default();
                        format!("{name}: nets {}, {}", n(p.positive), n(p.negative))
                    })
                    .unwrap_or_else(|| name.clone());
                let k = new(
                    DiffType::ChangedDiffPair,
                    Some(c.kind.object()),
                    Some(have),
                    c.id,
                );
                tmp.push((k, c.probe.clone(), None, None));
            }
        }
    }
    for (k, pd, pb, bk) in tmp {
        items[k].probe_design = pd;
        items[k].probe_board = pb;
        if let Some((ch, why)) = bk {
            items[k].to_design = ch;
            items[k].why_not_design = why;
        }
    }

    // a schematic part WITHOUT a footprint model on a board component that has a footprint: the forward list has
    // no row (there is nothing to place), but it is a difference – and the one way to resolve it, the schematic,
    // fails Validate with the sentence that says what to do (KB-0371: the reference tool skips it silently)
    for (b, i) in &forward.matched {
        let Some(bc) = board.component(*b) else {
            continue;
        };
        let d = &dc[*i];
        if d.footprint.is_empty() && !bc.footprint.trim().is_empty() {
            let (to_design, why) = back(
                *i,
                SheetProp::Footprint,
                String::new(),
                bc.footprint.clone(),
                bc.library.clone(),
            );
            items.push(Difference {
                id: 0,
                ty: DiffType::DifferentFootprint,
                design: Some(format!("{}: (no footprint model)", d.designator)),
                board: Some(format!("{}: {}", d.designator, bc.footprint)),
                to_board: Vec::new(),
                to_design,
                why_not_design: why,
                why_not_board: String::new(),
                decision: Decision::NoChange,
                probe_design: sheet_probe(d),
                probe_board: Some(Probe::BoardComponent(*b)),
                children: Vec::new(),
            });
        }
    }

    // --- rules and rooms the board has already (Q-303): listed, no change order row ----------------------------------
    let mut listed = |ty: DiffType,
                      design: Option<String>,
                      board: Option<String>,
                      probe: Option<Probe>,
                      why: (&str, &str)| {
        items.push(Difference {
            id: 0,
            ty,
            design,
            board,
            to_board: Vec::new(),
            to_design: None,
            why_not_design: why.0.to_string(),
            why_not_board: why.1.to_string(),
            decision: Decision::NoChange,
            probe_design: probe,
            probe_board: None,
            children: Vec::new(),
        });
    };
    for c in crate::rule_compare::changed_rules(design, board) {
        let r = &design.rules[c.rule];
        listed(
            DiffType::ChangedRule,
            Some(c.design),
            Some(c.board),
            Some(Probe::Sheet(r.doc.clone(), vec![r.directive])),
            (WHY_RULE_ON_SHEET, WHY_RULE_KEPT),
        );
    }
    for text in crate::rule_compare::extra_rules(design, board) {
        listed(
            DiffType::ExtraRule,
            None,
            Some(text),
            None,
            (WHY_NOT_FROM_BOARD, WHY_RULE_NOT_REMOVED),
        );
    }
    for text in crate::rule_compare::extra_rooms(design, board) {
        listed(
            DiffType::ExtraRoomDefinition,
            None,
            Some(text),
            None,
            (WHY_NOT_FROM_BOARD, WHY_ROOM_NOT_REMOVED),
        );
    }

    // --- pins: folded into the component that comes or goes, else one difference per pad name -------------------
    #[derive(Default)]
    struct PinDiff {
        add: Vec<(u32, String)>,
        remove: Vec<(u32, String, tr_model::NetId)>,
        board: Option<ComponentId>,
    }
    let mut pins: BTreeMap<(String, String), PinDiff> = BTreeMap::new();
    for c in &forward.changes {
        match &c.kind {
            ChangeKind::AddPinToNet {
                pin,
                net,
                board: None,
            } if add_comp.contains_key(&pin.0) => {
                let k = add_comp[&pin.0];
                items[k].to_board.push(c.id);
                items[k]
                    .children
                    .push(format!("{}-{} to {net}", pin.0, pin.1));
            }
            ChangeKind::RemovePinFromNet {
                pin, net, board: b, ..
            } if rem_comp.contains_key(b) => {
                let k = rem_comp[b];
                items[k].to_board.push(c.id);
                items[k]
                    .children
                    .push(format!("{}-{} from {net}", pin.0, pin.1));
            }
            ChangeKind::AddPinToNet {
                pin, net, board: b, ..
            } => {
                let e = pins.entry(pin.clone()).or_default();
                e.add.push((c.id, net.clone()));
                e.board = e.board.or(*b);
            }
            ChangeKind::RemovePinFromNet {
                pin,
                net,
                board: b,
                net_id,
            } => {
                let e = pins.entry(pin.clone()).or_default();
                e.remove.push((c.id, net.clone(), *net_id));
                e.board = Some(*b);
            }
            _ => {}
        }
    }
    // --- swaps (Q-104): pads of one component that exchanged their nets on the board --------------------------
    let design_name: HashMap<&str, &str> = forward
        .changes
        .iter()
        .filter_map(|c| match &c.kind {
            ChangeKind::ChangeNetName { from, to, .. } => Some((from.as_str(), to.as_str())),
            _ => None,
        })
        .collect();
    // designator → pad → (wanted design net, design name of the board net it has, board net name)
    type Moved = BTreeMap<String, BTreeMap<String, (String, String, String)>>;
    let mut moved: Moved = BTreeMap::new();
    for ((des, pad), p) in &pins {
        if let ([(_, want)], [(_, have, _)]) = (p.add.as_slice(), p.remove.as_slice()) {
            let d = design_name
                .get(have.as_str())
                .copied()
                .unwrap_or(have.as_str())
                .to_string();
            moved
                .entry(des.clone())
                .or_default()
                .insert(pad.clone(), (want.clone(), d, have.clone()));
        }
    }
    let swap_why = |c: &CompiledComponent| -> Option<String> {
        if c.back.shared {
            Some(WHY_SHARED.to_string())
        } else if opts.project.pin_swap_by_pin {
            None
        } else if opts.project.pin_swap_by_label {
            Some(WHY_SWAP_LABEL.to_string())
        } else {
            Some(WHY_SWAP_OFF.to_string())
        }
    };
    let letter = |n: i32| -> String {
        if (1..=26).contains(&n) {
            ((b'A' + (n - 1) as u8) as char).to_string()
        } else {
            n.to_string()
        }
    };
    let mut consumed: HashSet<(String, String)> = HashSet::new();
    for (des, pads) in &moved {
        let Some(&ci) = des_index.get(des.as_str()) else {
            continue;
        };
        let c = &dc[ci];
        let rows_of = |pads: &[&String]| -> Vec<u32> {
            let mut v = Vec::new();
            for pad in pads {
                if let Some(p) = pins.get(&(des.clone(), (*pad).clone())) {
                    v.extend(p.remove.iter().map(|x| x.0));
                    v.extend(p.add.iter().map(|x| x.0));
                }
            }
            v
        };
        let board_probe = pins
            .iter()
            .find(|((d, _), _)| d == des)
            .and_then(|(_, p)| p.board)
            .map(Probe::BoardComponent);
        // part swap: two part objects whose pins (by name) carry exactly each other's nets on the board
        let want: HashMap<&str, Option<&str>> = c
            .pins
            .iter()
            .map(|(pad, n)| (pad.as_str(), n.as_deref()))
            .collect();
        let have = |pad: &str| -> Option<String> {
            match pads.get(pad) {
                Some(m) => Some(m.1.clone()),
                None => want.get(pad).copied().flatten().map(str::to_string),
            }
        };
        let mut part_done = false;
        'parts: for (i, pp) in c.back.parts.iter().enumerate() {
            for qq in c.back.parts.iter().skip(i + 1) {
                if pp.current == qq.current || pp.pins.is_empty() || pp.pins.len() != qq.pins.len()
                {
                    continue;
                }
                let mut pairs: Vec<(&str, &str)> = Vec::new();
                for (name, pd, _) in &pp.pins {
                    match qq.pins.iter().find(|x| x.0 == *name) {
                        Some((_, qd, _)) => pairs.push((pd.as_str(), qd.as_str())),
                        None => continue 'parts,
                    }
                }
                let own: HashSet<&str> = pairs.iter().flat_map(|(a, b)| [*a, *b]).collect();
                if !pads.keys().all(|k| own.contains(k.as_str())) {
                    continue;
                }
                let w = |pad: &str| want.get(pad).copied().flatten().map(str::to_string);
                let ok = pairs
                    .iter()
                    .all(|(a, b)| have(a) == w(b) && have(b) == w(a))
                    && pairs.iter().any(|(a, b)| w(a) != w(b));
                if !ok {
                    continue;
                }
                let (lp, lq) = (letter(pp.current), letter(qq.current));
                let list: Vec<&String> = pads.keys().collect();
                let net_list = |f: &dyn Fn(&str) -> Option<String>| -> String {
                    pairs
                        .iter()
                        .map(|(a, _)| format!("{a} {}", f(a).unwrap_or_else(|| "-".into())))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let (to_design, why) = match swap_why(c) {
                    Some(why) => (None, why),
                    None => (
                        Some(SchChange {
                            kind: SheetProp::SubPart,
                            component: ci,
                            designator: des.clone(),
                            doc: c.doc.clone(),
                            from: lp.clone(),
                            to: lq.clone(),
                            library: String::new(),
                            targets: vec![
                                (pp.doc.clone(), pp.id, qq.current.to_string()),
                                (qq.doc.clone(), qq.id, pp.current.to_string()),
                            ],
                            uid_path: c.uid_path.clone(),
                            params: Vec::new(),
                        }),
                        String::new(),
                    ),
                };
                items.push(Difference {
                    id: 0,
                    ty: DiffType::ExtraPinInNet,
                    design: Some(format!("{des}{lp}: {}", net_list(&w))),
                    board: Some(format!(
                        "{des}{lp}: {} (parts {lp} <-> {lq} swapped)",
                        net_list(&have)
                    )),
                    to_board: rows_of(&list),
                    to_design,
                    why_not_design: why,
                    why_not_board: String::new(),
                    decision: Decision::NoChange,
                    probe_design: sheet_probe(c),
                    probe_board: board_probe.clone(),
                    children: Vec::new(),
                });
                for k in pads.keys() {
                    consumed.insert((des.clone(), k.clone()));
                }
                part_done = true;
                break 'parts;
            }
        }
        if part_done {
            continue;
        }
        // pin swaps: two pads with each other's nets
        let names: Vec<&String> = pads.keys().collect();
        for (i, a) in names.iter().enumerate() {
            if consumed.contains(&(des.clone(), (*a).clone())) {
                continue;
            }
            for b in &names[i + 1..] {
                if consumed.contains(&(des.clone(), (*b).clone())) {
                    continue;
                }
                let (wa, ha, ba) = &pads[*a];
                let (wb, hb, bb) = &pads[*b];
                if !(wa == hb && wb == ha) {
                    continue;
                }
                let pin = |d: &str| -> Option<(String, SchId)> {
                    let mut it = c
                        .back
                        .parts
                        .iter()
                        .flat_map(|pf| pf.pins.iter().map(move |x| (pf, x)))
                        .filter(|(_, x)| x.1 == d);
                    let first = it.next().map(|(pf, x)| (pf.doc.clone(), x.2));
                    if it.next().is_some() {
                        return None;
                    }
                    first
                };
                // Q-134: with only the net-label method allowed the two labels that alone name the pins' nets
                // exchange their texts
                let label = |d: &str| -> Option<(String, SchId, String)> {
                    let (doc, id) = pin(d)?;
                    let (l, t) = design.sole_labels.get(&(doc.clone(), id))?;
                    Some((doc, *l, t.clone()))
                };
                let by_label = !c.back.shared
                    && !opts.project.pin_swap_by_pin
                    && opts.project.pin_swap_by_label;
                let (to_design, why) = match (swap_why(c), pin(a), pin(b)) {
                    _ if by_label => match (label(a), label(b)) {
                        (Some((da, la, ta)), Some((db, lb, tb))) if la != lb && ta != tb => (
                            Some(SchChange {
                                kind: SheetProp::SwapLabels,
                                component: ci,
                                designator: des.clone(),
                                doc: c.doc.clone(),
                                from: (*a).clone(),
                                to: (*b).clone(),
                                library: String::new(),
                                targets: vec![(da, la, tb), (db, lb, ta)],
                                uid_path: c.uid_path.clone(),
                                params: Vec::new(),
                            }),
                            String::new(),
                        ),
                        _ => (None, WHY_SWAP_LABEL.to_string()),
                    },
                    (Some(why), _, _) => (None, why),
                    (None, Some((da, ia)), Some((db, ib))) => (
                        Some(SchChange {
                            kind: SheetProp::SwapPins,
                            component: ci,
                            designator: des.clone(),
                            doc: c.doc.clone(),
                            from: (*a).clone(),
                            to: (*b).clone(),
                            library: String::new(),
                            targets: vec![(da, ia, (*b).clone()), (db, ib, (*a).clone())],
                            uid_path: c.uid_path.clone(),
                            params: Vec::new(),
                        }),
                        String::new(),
                    ),
                    _ => (None, WHY_SWAP_MAP.to_string()),
                };
                items.push(Difference {
                    id: 0,
                    ty: DiffType::ExtraPinInNet,
                    design: Some(format!("{des}-{a} on {wa}, {des}-{b} on {wb}")),
                    board: Some(format!("{des}-{a} on {ba}, {des}-{b} on {bb} (swapped)")),
                    to_board: rows_of(&[*a, *b]),
                    to_design,
                    why_not_design: why,
                    why_not_board: String::new(),
                    decision: Decision::NoChange,
                    probe_design: sheet_probe(c),
                    probe_board: board_probe.clone(),
                    children: Vec::new(),
                });
                consumed.insert((des.clone(), (*a).clone()));
                consumed.insert((des.clone(), (*b).clone()));
                break;
            }
        }
    }
    pins.retain(|k, _| !consumed.contains(k));
    for ((des, pad), p) in pins {
        // a pin that only joins a net the design adds, or only leaves a net the board loses, belongs to that net
        if p.remove.is_empty() && p.add.iter().all(|(_, n)| add_net.contains_key(n)) {
            for (id, n) in &p.add {
                let k = add_net[n];
                items[k].to_board.push(*id);
                items[k].children.push(format!("{des}-{pad}"));
            }
            continue;
        }
        if p.add.is_empty() && p.remove.iter().all(|(_, _, n)| rem_net.contains_key(n)) {
            for (id, _, n) in &p.remove {
                let k = rem_net[n];
                items[k].to_board.push(*id);
                items[k].children.push(format!("{des}-{pad}"));
            }
            continue;
        }
        let names = |v: Vec<&str>| -> Option<String> {
            (!v.is_empty()).then(|| format!("{des}-{pad} on {}", v.join(", ")))
        };
        let mut rows: Vec<u32> = p.remove.iter().map(|x| x.0).collect();
        rows.extend(p.add.iter().map(|x| x.0));
        items.push(Difference {
            id: 0,
            ty: DiffType::ExtraPinInNet,
            design: names(p.add.iter().map(|x| x.1.as_str()).collect()),
            board: names(p.remove.iter().map(|x| x.1.as_str()).collect()),
            to_board: rows,
            to_design: None,
            why_not_design: WHY_BOARD_ONLY.to_string(),
            why_not_board: String::new(),
            decision: Decision::NoChange,
            probe_design: des_index
                .get(des.as_str())
                .and_then(|i| sheet_probe(&dc[*i])),
            probe_board: p.board.map(Probe::BoardComponent),
            children: Vec::new(),
        });
    }
    // --- project options (Q-104): Comparator levels hide, ECO Generation greys -------------------------------------
    let levels = &opts.project.levels;
    let class_of = |d: &Difference| -> Option<sync::ClassKind> {
        d.to_board
            .first()
            .and_then(|r| forward.get(*r))
            .and_then(|c| match &c.kind {
                ChangeKind::AddClass { kind, .. }
                | ChangeKind::AddClassMember { kind, .. }
                | ChangeKind::RemoveClassMember { kind, .. } => Some(*kind),
                _ => None,
            })
    };
    items.retain(|d| {
        // a pair and a parameter list are made of two types: what the row changes says which
        if matches!(
            d.ty,
            DiffType::ChangedDiffPair | DiffType::DifferentParameters
        ) {
            let mut rows = d.to_board.iter().filter_map(|r| forward.get(*r));
            return !rows.any(|c| levels.unseen(&c.kind, board));
        }
        crate::options::diff_ordinal(d.ty, class_of(d)).is_none_or(|n| levels.diff_level(n) != 0)
            && !(d.to_board.iter())
                .filter_map(|r| forward.get(*r))
                .any(|c| levels.case_only(&c.kind))
    });
    for d in &mut items {
        let before = d.to_board.len();
        let mut ignored: BTreeSet<&'static str> = BTreeSet::new();
        d.to_board.retain(|r| match forward.get(*r) {
            Some(c) => match levels.ignored(&c.kind, board) {
                Some(n) => {
                    ignored.insert(crate::options::eco_name(n));
                    false
                }
                None => true,
            },
            None => true,
        });
        if before > 0 && d.to_board.is_empty() {
            d.why_not_board = format!(
                "Project Options › ECO Generation ignores {}",
                ignored.into_iter().collect::<Vec<_>>().join(", ")
            );
        }
        if let Some(ch) = &d.to_design {
            let no_model = ch.kind == SheetProp::Footprint
                && dc
                    .get(ch.component)
                    .is_some_and(|c| c.back.models.is_empty());
            let n = crate::options::sheet_eco_ordinal(ch.kind, no_model);
            // component parameters have a second type (see `eco_types`)
            let n = if n == 40 && levels.eco_on(40) { 90 } else { n };
            if !levels.eco_on(n) {
                d.why_not_design = format!(
                    "Project Options › ECO Generation ignores {}",
                    crate::options::eco_name(n)
                );
                d.to_design = None;
            }
        }
    }
    items.sort_by(|a, b| {
        a.ty.cmp(&b.ty)
            .then_with(|| natural(&a.label(), &b.label()))
    });
    for (i, d) in items.iter_mut().enumerate() {
        d.id = i as u32 + 1;
        d.to_board.sort();
    }
    Differences {
        items,
        forward,
        compared: (dc.len(), board.nets().len()),
    }
}

/// The change order of the decisions: the board rows of every difference that goes to the board (rows of a
/// difference that needs one left out are left out too – [`Differences::needs`]) and one sheet row per difference
/// that goes to the schematic.
pub fn order(d: &Differences) -> MixedOrder {
    let mut keep: BTreeSet<u32> = BTreeSet::new();
    let mut sheet: Vec<SchRow> = Vec::new();
    let mut next = d.forward.changes.iter().map(|c| c.id).max().unwrap_or(0);
    let mut back: Vec<&Difference> = Vec::new();
    for x in &d.items {
        match d.effective(x.id) {
            Decision::UpdateBoard => keep.extend(x.to_board.iter().copied()),
            Decision::UpdateDesign => back.push(x),
            Decision::NoChange => {}
        }
    }
    back.sort_by(|a, b| {
        let (ka, kb) = (
            a.to_design.as_ref().map(|s| s.kind),
            b.to_design.as_ref().map(|s| s.kind),
        );
        ka.cmp(&kb).then(a.id.cmp(&b.id))
    });
    for x in back {
        if let Some(ch) = &x.to_design {
            next += 1;
            sheet.push(SchRow {
                id: next,
                change: ch.clone(),
                enabled: true,
                check: None,
                done: None,
                probe: x.probe_design.clone(),
            });
        }
    }
    let changes: Vec<Change> = d
        .forward
        .changes
        .iter()
        .filter(|c| keep.contains(&c.id))
        .map(|c| Change {
            enabled: true,
            check: None,
            done: None,
            ..c.clone()
        })
        .collect();
    MixedOrder {
        board: ChangeList {
            changes,
            mass_removal: None,
            matched: d.forward.matched.clone(),
            left_out: d.forward.left_out.clone(),
        },
        sheet,
    }
}

/// Validate the enabled sheet rows against the design as it would be after all of them (so a swap R1 ↔ R2 passes).
/// `read_only` = sheet documents that cannot be changed. Disabled rows get no result.
pub fn validate_design(rows: &mut [SchRow], design: &Netlist, read_only: &BTreeSet<String>) {
    let dc = &design.components;
    // designators at the end
    let mut end: Vec<&str> = dc.iter().map(|c| c.designator.as_str()).collect();
    for r in rows.iter() {
        if r.enabled
            && matches!(
                r.change.kind,
                SheetProp::Designator | SheetProp::BoardDesignator
            )
        {
            if let Some(e) = end.get_mut(r.change.component) {
                *e = r.change.to.as_str();
            }
        }
    }
    let results: Vec<Option<Result<(), String>>> = rows
        .iter()
        .map(|r| {
            if !r.enabled {
                return None;
            }
            let ch = &r.change;
            let Some(c) = dc.get(ch.component) else {
                return Some(Err("the component is no longer in the design".into()));
            };
            let des = &c.designator;
            let docs: BTreeSet<&str> = match ch.kind {
                SheetProp::Designator => c.back.designators.iter().map(|x| x.0.as_str()).collect(),
                SheetProp::Comment => c.back.comments.iter().map(|x| x.0.as_str()).collect(),
                SheetProp::Footprint if c.back.models.is_empty() => {
                    c.objects.iter().map(|x| x.0.as_str()).collect()
                }
                SheetProp::Footprint => c.back.models.iter().map(|x| x.doc.as_str()).collect(),
                SheetProp::SwapPins | SheetProp::SubPart | SheetProp::SwapLabels => {
                    ch.targets.iter().map(|x| x.0.as_str()).collect()
                }
                SheetProp::BoardDesignator => BTreeSet::new(),
                SheetProp::Parameters => ch.params.iter().map(|e| e.doc()).collect(),
            };
            if let Some(d) = docs.iter().find(|d| read_only.contains(**d)) {
                return Some(Err(format!("{d} is read-only")));
            }
            if c.back.shared && ch.kind != SheetProp::BoardDesignator {
                return Some(Err(WHY_SHARED.into()));
            }
            Some(match ch.kind {
                SheetProp::BoardDesignator => {
                    if ch.to.trim().is_empty() {
                        Err("the board component has no designator".into())
                    } else if ch.uid_path.is_empty() {
                        Err(format!("{des} has no unique id path"))
                    } else if end
                        .iter()
                        .enumerate()
                        .any(|(i, e)| i != ch.component && *e == ch.to)
                    {
                        Err(format!(
                            "designator {} is used by another component of the design",
                            ch.to
                        ))
                    } else {
                        Ok(())
                    }
                }
                SheetProp::SwapPins | SheetProp::SubPart | SheetProp::SwapLabels => {
                    if ch.targets.len() == 2 {
                        Ok(())
                    } else {
                        Err(format!(
                            "{des}: the swapped objects are not found on the sheet"
                        ))
                    }
                }
                SheetProp::Designator => {
                    if ch.to.trim().is_empty() {
                        Err("the board component has no designator".into())
                    } else if c.back.designators.is_empty() {
                        Err(format!("{des} has no designator object on its sheet"))
                    } else if c.back.designator_locked {
                        Err(format!("the designator of {des} is locked"))
                    } else if end
                        .iter()
                        .enumerate()
                        .any(|(i, e)| i != ch.component && *e == ch.to)
                    {
                        Err(format!(
                            "designator {} is used by another component of the design",
                            ch.to
                        ))
                    } else {
                        Ok(())
                    }
                }
                SheetProp::Comment => match &c.back.comment_raw {
                    None => Err(format!("{des} has no Comment parameter")),
                    Some(raw) if raw.trim_start().starts_with('=') => Err(format!(
                        "comment shows {}; change that parameter",
                        raw.trim()
                    )),
                    Some(_) => Ok(()),
                },
                SheetProp::Parameters => {
                    if ch.params.is_empty() {
                        Err(format!("{des}: the parameters are already the same"))
                    } else {
                        Ok(())
                    }
                }
                SheetProp::Footprint => {
                    if ch.to.trim().is_empty() {
                        Err("the board component names no footprint".into())
                    } else {
                        Ok(())
                    }
                }
            })
        })
        .collect();
    for (r, res) in rows.iter_mut().zip(results) {
        r.check = res;
    }
}

/// [`SheetEdit::key`] of a pin's designator (the pin's text and its `Designator` property).
pub const KEY_PIN_DESIGNATOR: &str = "+PinDesignator";
/// [`SheetEdit::key`] of a part's current part number (`CurrentPartId`).
pub const KEY_CURRENT_PART: &str = "+CurrentPart";
/// [`SheetEdit::key`] that ADDS a footprint model to a part: value = `<model name>\u{1}<library>`; the editor
/// appends an implementation list (when the part has none) and the implementation record.
pub const KEY_ADD_MODEL: &str = "+AddModel";

/// [`SheetEdit::key`] that ADDS a parameter to a part (`id` = the part): value = `<name>\u{1}<text>`; the editor
/// appends a hidden parameter record at the part's location (QUEUE Q-117).
pub const KEY_ADD_PARAMETER: &str = "+AddParameter";
/// [`SheetEdit::key`] that REMOVES the object (QUEUE Q-117: a parameter the board does not have).
pub const KEY_REMOVE: &str = "+Remove";

/// One property edit of a sheet object. `key` `Text` = the object's text (designator, parameter value); every other
/// key is a property of the record as the file stores it. `value` `None` = the key is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetEdit {
    pub doc: String,
    pub id: SchId,
    pub key: &'static str,
    pub value: Option<String>,
}

/// The edits of a sheet row. Footprint: a model of that name the part already has becomes the current one;
/// otherwise the current model is renamed (and takes the library the board names, when it names one).
pub fn design_edits(row: &SchRow, design: &Netlist) -> Vec<SheetEdit> {
    let ch = &row.change;
    let Some(c) = design.components.get(ch.component) else {
        return Vec::new();
    };
    let text = |v: &[(String, SchId)]| -> Vec<SheetEdit> {
        v.iter()
            .map(|(doc, id)| SheetEdit {
                doc: doc.clone(),
                id: *id,
                key: "Text",
                value: Some(ch.to.clone()),
            })
            .collect()
    };
    match ch.kind {
        SheetProp::Designator => text(&c.back.designators),
        SheetProp::Comment => text(&c.back.comments),
        // the annotation file, not a sheet (tr-ui writes it)
        SheetProp::BoardDesignator => Vec::new(),
        SheetProp::Parameters => ch
            .params
            .iter()
            .map(|e| match e {
                crate::params::ParamEdit::Set { doc, id, text, .. } => SheetEdit {
                    doc: doc.clone(),
                    id: *id,
                    key: "Text",
                    value: Some(text.clone()),
                },
                crate::params::ParamEdit::Add {
                    doc,
                    part,
                    name,
                    text,
                } => SheetEdit {
                    doc: doc.clone(),
                    id: *part,
                    key: KEY_ADD_PARAMETER,
                    value: Some(format!("{name}\u{1}{text}")),
                },
                crate::params::ParamEdit::Remove { doc, id, .. } => SheetEdit {
                    doc: doc.clone(),
                    id: *id,
                    key: KEY_REMOVE,
                    value: None,
                },
            })
            .collect(),
        SheetProp::SwapPins => ch
            .targets
            .iter()
            .map(|(doc, id, v)| SheetEdit {
                doc: doc.clone(),
                id: *id,
                key: KEY_PIN_DESIGNATOR,
                value: Some(v.clone()),
            })
            .collect(),
        SheetProp::SubPart => ch
            .targets
            .iter()
            .map(|(doc, id, v)| SheetEdit {
                doc: doc.clone(),
                id: *id,
                key: KEY_CURRENT_PART,
                value: Some(v.clone()),
            })
            .collect(),
        // Q-134: the two net labels exchange their texts
        SheetProp::SwapLabels => ch
            .targets
            .iter()
            .map(|(doc, id, v)| SheetEdit {
                doc: doc.clone(),
                id: *id,
                key: "Text",
                value: Some(v.clone()),
            })
            .collect(),
        // KB-0371: a part without a footprint model gets one (every part object)
        SheetProp::Footprint if c.back.models.is_empty() => c
            .objects
            .iter()
            .map(|(doc, id)| SheetEdit {
                doc: doc.clone(),
                id: *id,
                key: KEY_ADD_MODEL,
                value: Some(format!("{}\u{1}{}", ch.to, ch.library)),
            })
            .collect(),
        SheetProp::Footprint => {
            let mut out = Vec::new();
            let parts: BTreeSet<(&str, SchId)> = c
                .back
                .models
                .iter()
                .map(|m| (m.doc.as_str(), m.part))
                .collect();
            for (doc, part) in parts {
                let models: Vec<&crate::SheetModel> = c
                    .back
                    .models
                    .iter()
                    .filter(|m| m.doc == doc && m.part == part)
                    .collect();
                let Some(cur) = models.iter().find(|m| m.current) else {
                    continue;
                };
                if cur.name == ch.to {
                    continue;
                }
                match models.iter().find(|m| m.name == ch.to) {
                    Some(other) => {
                        // on the files seen, a model that is not the current one carries no IsCurrent key
                        // (corpus: 492 × `T`, 80 × absent, never another value)
                        out.push(SheetEdit {
                            doc: doc.to_string(),
                            id: cur.id,
                            key: "IsCurrent",
                            value: None,
                        });
                        out.push(SheetEdit {
                            doc: doc.to_string(),
                            id: other.id,
                            key: "IsCurrent",
                            value: Some("T".into()),
                        });
                    }
                    None => {
                        out.push(SheetEdit {
                            doc: doc.to_string(),
                            id: cur.id,
                            key: "ModelName",
                            value: Some(ch.to.clone()),
                        });
                        if !ch.library.is_empty() && ch.library != cur.library {
                            out.push(SheetEdit {
                                doc: doc.to_string(),
                                id: cur.id,
                                key: "ModelDatafileEntity0",
                                value: Some(ch.library.clone()),
                            });
                        }
                    }
                }
            }
            out
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Component links
// ---------------------------------------------------------------------------------------------------------------

/// Which properties must be equal for Add Pairs Matched By.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchBy {
    pub designator: bool,
    pub comment: bool,
    pub footprint: bool,
}

impl Default for MatchBy {
    fn default() -> Self {
        MatchBy {
            designator: true,
            comment: false,
            footprint: false,
        }
    }
}

/// Matched and unmatched components of the Component Links window. Design components are indexes into
/// `Netlist::components`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkState {
    /// (design, board) pairs. Pairs the board does not carry yet (or carries with another link) are written by
    /// [`link_edits`].
    pub matched: Vec<(usize, ComponentId)>,
    pub unmatched_design: Vec<usize>,
    pub unmatched_board: Vec<ComponentId>,
    /// Board components that cannot take a link: no pads, or mechanical / graphical art without a link.
    pub not_linkable: Vec<ComponentId>,
}

fn last_segment(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Does the board component's link name design component `d` as it is?
fn linked(d: &CompiledComponent, c: &tr_model::Component) -> bool {
    c.source.as_ref().is_some_and(|s| {
        !last_segment(&s.unique_id).is_empty() && d.uid_paths.contains(&s.unique_id)
    })
}

/// The state the board's links give: matched = a board component whose link is the unique id path of a design
/// component (no pairing by designator – that is what the window is for).
pub fn link_state(design: &Netlist, board: &Board) -> LinkState {
    let dc = &design.components;
    let mut by_uid: HashMap<&str, usize> = HashMap::new();
    for (i, c) in dc.iter().enumerate() {
        for u in &c.uid_paths {
            if !last_segment(u).is_empty() {
                by_uid.entry(u.as_str()).or_insert(i);
            }
        }
    }
    let mut st = LinkState::default();
    let mut used: HashSet<usize> = HashSet::new();
    for c in board.components().iter() {
        let hit = c
            .source
            .as_ref()
            .and_then(|s| by_uid.get(s.unique_id.as_str()).copied())
            .filter(|i| !used.contains(i));
        match hit {
            Some(i) => {
                used.insert(i);
                st.matched.push((i, c.id));
            }
            None => {
                let has_link = c.source.as_ref().is_some_and(|s| !s.unique_id.is_empty());
                let no_pads = board.pads_of(c.id).next().is_none();
                let art = matches!(c.kind, ComponentKind::Mechanical | ComponentKind::Graphical);
                if !has_link && (no_pads || art) {
                    st.not_linkable.push(c.id);
                } else {
                    st.unmatched_board.push(c.id);
                }
            }
        }
    }
    st.unmatched_design = (0..dc.len()).filter(|i| !used.contains(i)).collect();
    st.sort(design, board);
    st
}

impl LinkState {
    fn sort(&mut self, design: &Netlist, board: &Board) {
        let dn = |i: &usize| design.components[*i].designator.clone();
        let bn = |c: &ComponentId| {
            board
                .component(*c)
                .map(|x| x.designator.clone())
                .unwrap_or_default()
        };
        self.matched
            .sort_by(|a, b| natural(&dn(&a.0), &dn(&b.0)).then(a.1.cmp(&b.1)));
        self.unmatched_design
            .sort_by(|a, b| natural(&dn(a), &dn(b)));
        self.unmatched_board
            .sort_by(|a, b| natural(&bn(a), &bn(b)).then(a.cmp(b)));
        self.not_linkable
            .sort_by(|a, b| natural(&bn(a), &bn(b)).then(a.cmp(b)));
    }
    /// Match one unmatched design component with one unmatched board component (`>`).
    pub fn pair(&mut self, design: &Netlist, board: &Board, d: usize, b: ComponentId) -> bool {
        let (Some(i), Some(j)) = (
            self.unmatched_design.iter().position(|x| *x == d),
            self.unmatched_board.iter().position(|x| *x == b),
        ) else {
            return false;
        };
        self.unmatched_design.remove(i);
        self.unmatched_board.remove(j);
        self.matched.push((d, b));
        self.sort(design, board);
        true
    }
    /// Take a matched pair apart (`<`).
    pub fn unpair(&mut self, design: &Netlist, board: &Board, d: usize) -> bool {
        let Some(i) = self.matched.iter().position(|x| x.0 == d) else {
            return false;
        };
        let (d, b) = self.matched.remove(i);
        self.unmatched_design.push(d);
        self.unmatched_board.push(b);
        self.sort(design, board);
        true
    }
    /// Take every pair apart (`<<`).
    pub fn unpair_all(&mut self, design: &Netlist, board: &Board) {
        for (d, b) in std::mem::take(&mut self.matched) {
            self.unmatched_design.push(d);
            self.unmatched_board.push(b);
        }
        self.sort(design, board);
    }
    /// Add Pairs Matched By: an unmatched design component and an unmatched board component are paired when all
    /// ticked properties are equal (designator and footprint exactly, comment without regard to case and blanks
    /// around it – the comparison's rule) and the pair is the only candidate on both sides. Returns (pairs added,
    /// components of either side left because several candidates fit).
    pub fn add_pairs(&mut self, design: &Netlist, board: &Board, by: MatchBy) -> (usize, usize) {
        if !(by.designator || by.comment || by.footprint) {
            return (0, 0);
        }
        let norm = |s: &str| s.trim().to_lowercase();
        let key_d = |i: usize| {
            let c = &design.components[i];
            (
                by.designator.then(|| c.designator.clone()),
                by.comment.then(|| norm(&c.comment)),
                by.footprint.then(|| c.footprint.clone()),
            )
        };
        let key_b = |id: ComponentId| {
            board.component(id).map(|c| {
                (
                    by.designator.then(|| c.designator.clone()),
                    by.comment.then(|| norm(&c.comment)),
                    by.footprint.then(|| c.footprint.clone()),
                )
            })
        };
        type Key = (Option<String>, Option<String>, Option<String>);
        let mut ds: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
        for i in &self.unmatched_design {
            ds.entry(key_d(*i)).or_default().push(*i);
        }
        let mut bs: BTreeMap<Key, Vec<ComponentId>> = BTreeMap::new();
        for b in &self.unmatched_board {
            if let Some(k) = key_b(*b) {
                bs.entry(k).or_default().push(*b);
            }
        }
        let (mut added, mut ambiguous) = (0, 0);
        let mut pairs = Vec::new();
        for (k, d) in &ds {
            let Some(b) = bs.get(k) else { continue };
            if d.len() == 1 && b.len() == 1 {
                pairs.push((d[0], b[0]));
            } else {
                ambiguous += d.len() + b.len();
            }
        }
        for (d, b) in pairs {
            if self.pair(design, board, d, b) {
                added += 1;
            }
        }
        (added, ambiguous)
    }
    /// A matched pair the board does not carry as its link yet.
    pub fn pending(&self, design: &Netlist, board: &Board, d: usize, b: ComponentId) -> bool {
        match (design.components.get(d), board.component(b)) {
            (Some(dc), Some(bc)) => !linked(dc, bc),
            _ => false,
        }
    }
}

/// What Perform Update writes on the board.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkEdits {
    /// (board component, its designator, the unique id path it gets).
    pub modified: Vec<(ComponentId, String, String)>,
    /// Board components that lose their link: (component, designator).
    pub removed: Vec<(ComponentId, String)>,
}

impl LinkEdits {
    pub fn is_empty(&self) -> bool {
        self.modified.is_empty() && self.removed.is_empty()
    }
}

/// The link edits that make the board carry `state`: every matched pair whose board component does not name its
/// design component gets that component's unique id path; every unmatched board component that carries a link
/// loses it.
pub fn link_edits(state: &LinkState, design: &Netlist, board: &Board) -> LinkEdits {
    let mut e = LinkEdits::default();
    for (d, b) in &state.matched {
        let (Some(dc), Some(bc)) = (design.components.get(*d), board.component(*b)) else {
            continue;
        };
        if !linked(dc, bc) {
            e.modified
                .push((*b, bc.designator.clone(), dc.uid_path.clone()));
        }
    }
    for b in &state.unmatched_board {
        if let Some(bc) = board.component(*b) {
            if bc.source.as_ref().is_some_and(|s| !s.unique_id.is_empty()) {
                e.removed.push((*b, bc.designator.clone()));
            }
        }
    }
    e
}

/// Apply link edits to a board (one edit of the caller's undo step).
pub fn apply_link_edits(b: &mut tr_model::BoardBuilder, edits: &LinkEdits) {
    for (c, _, uid) in &edits.modified {
        if let Some(cm) = b.component_mut(*c) {
            let mut s = cm.source.clone().unwrap_or_default();
            s.unique_id = uid.clone();
            cm.source = Some(s);
        }
    }
    for (c, _) in &edits.removed {
        if let Some(cm) = b.component_mut(*c) {
            if let Some(s) = cm.source.as_mut() {
                s.unique_id.clear();
                s.hierarchical_path.clear();
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Advanced Mode (QUEUE Q-104): any document against any document
// ---------------------------------------------------------------------------------------------------------------

/// Why a difference of two documents compared in Advanced Mode has no direction.
pub const WHY_ADVANCED: &str =
    "documents compared in Advanced Mode are shown, not changed – compare the project with a board to update";

/// A document reduced to what Advanced Mode compares: components by designator and nets by their pins.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// designator → (footprint, comment)
    pub components: BTreeMap<String, (String, String)>,
    /// net name → pins (designator, pin)
    pub nets: BTreeMap<String, BTreeSet<(String, String)>>,
    /// Probes into the document (a board of the project / the sheets of the project); empty for files.
    pub component_probes: BTreeMap<String, Probe>,
    pub net_probes: BTreeMap<String, Probe>,
}

impl Snapshot {
    /// The compiled design of the project.
    pub fn of_design(n: &Netlist) -> Snapshot {
        let mut s = Snapshot::default();
        for c in &n.components {
            s.components.insert(
                c.designator.clone(),
                (c.footprint.clone(), c.comment.clone()),
            );
            if let Some(p) = sheet_probe(c) {
                s.component_probes.insert(c.designator.clone(), p);
            }
            for (pin, net) in &c.pins {
                if let Some(net) = net {
                    s.nets
                        .entry(net.clone())
                        .or_default()
                        .insert((c.designator.clone(), pin.clone()));
                }
            }
        }
        for name in s.nets.keys() {
            if let Some(p) = net_probe(n, name) {
                s.net_probes.insert(name.clone(), p);
            }
        }
        s
    }
    /// A board: its components with pads (designator, footprint, comment) and the nets of their pads.
    pub fn of_board(b: &Board) -> Snapshot {
        let mut s = Snapshot::default();
        for c in b.components().iter() {
            if c.designator.trim().is_empty() {
                continue;
            }
            s.components.insert(
                c.designator.clone(),
                (c.footprint.clone(), c.comment.clone()),
            );
            s.component_probes
                .insert(c.designator.clone(), Probe::BoardComponent(c.id));
            for p in b.pads_of(c.id) {
                if let Some(net) = p.net.and_then(|n| b.net(n)) {
                    s.nets
                        .entry(net.name.clone())
                        .or_default()
                        .insert((c.designator.clone(), p.name.clone()));
                    s.net_probes
                        .entry(net.name.clone())
                        .or_insert(Probe::BoardNet(net.id));
                }
            }
        }
        s
    }
    /// A Protel netlist file (`[` component `]`, `(` net `)` blocks).
    pub fn of_protel(text: &str) -> Snapshot {
        let (comps, nets) = crate::protel::parse_protel(text);
        let mut s = Snapshot::default();
        for c in comps {
            s.components.insert(c.designator, (c.footprint, c.comment));
        }
        for (name, pins) in nets {
            let set: BTreeSet<(String, String)> = pins
                .iter()
                .filter_map(|p| p.rsplit_once('-'))
                .map(|(d, p)| (d.to_string(), p.to_string()))
                .collect();
            s.nets.insert(name, set);
        }
        s
    }
}

/// Compare two documents in Advanced Mode: the left one is the "design" column, the right one the "board"
/// column. Components by designator (extra / footprint / comment), nets by members (the net criteria of `opts`) then
/// by name (extra / renamed), pins of components on both sides (one difference per pin). Every decision is greyed.
pub fn compare_snapshots(a: &Snapshot, b: &Snapshot, opts: &SyncOptions) -> Differences {
    let mut items: Vec<Difference> = Vec::new();
    let mut push = |ty: DiffType,
                    design: Option<String>,
                    board: Option<String>,
                    pd: Option<Probe>,
                    pb: Option<Probe>,
                    children: Vec<String>| {
        items.push(Difference {
            id: 0,
            ty,
            design,
            board,
            to_board: Vec::new(),
            to_design: None,
            why_not_design: WHY_ADVANCED.to_string(),
            why_not_board: WHY_ADVANCED.to_string(),
            decision: Decision::NoChange,
            probe_design: pd,
            probe_board: pb,
            children,
        });
    };
    for (des, (fp, cm)) in &a.components {
        let pa = a.component_probes.get(des).cloned();
        match b.components.get(des) {
            None => push(
                DiffType::ExtraComponent,
                Some(format!("{des} ({fp})")),
                None,
                pa,
                None,
                Vec::new(),
            ),
            Some((fp2, cm2)) => {
                let pb = b.component_probes.get(des).cloned();
                if !opts.project.levels.same_text(15, fp, fp2) {
                    push(
                        DiffType::DifferentFootprint,
                        Some(format!("{des}: {fp}")),
                        Some(format!("{des}: {fp2}")),
                        pa.clone(),
                        pb.clone(),
                        Vec::new(),
                    );
                }
                let differs = if opts.comment_exact() {
                    cm != cm2
                } else {
                    cm.trim().to_lowercase() != cm2.trim().to_lowercase()
                };
                if differs {
                    push(
                        DiffType::DifferentComment,
                        Some(format!("{des}: {cm}")),
                        Some(format!("{des}: {cm2}")),
                        pa,
                        pb,
                        Vec::new(),
                    );
                }
            }
        }
    }
    for (des, (fp, _)) in &b.components {
        if !a.components.contains_key(des) {
            push(
                DiffType::ExtraComponent,
                None,
                Some(format!("{des} ({fp})")),
                None,
                b.component_probes.get(des).cloned(),
                Vec::new(),
            );
        }
    }
    // nets: members of components that both documents have
    let both =
        |p: &(String, String)| a.components.contains_key(&p.0) && b.components.contains_key(&p.0);
    let mut cands: Vec<(f64, bool, &str, &str)> = Vec::new();
    for (na, ma) in &a.nets {
        for (nb, mb) in &b.nets {
            let k = ma.iter().filter(|p| both(p) && mb.contains(*p)).count();
            if k == 0 {
                continue;
            }
            let all =
                ma.iter().filter(|p| both(p)).count() + mb.iter().filter(|p| both(p)).count() - k;
            let j = k as f64 / all.max(1) as f64;
            if j >= opts.net_match && k >= opts.min_members {
                cands.push((j, na == nb, na, nb));
            }
        }
    }
    cands.sort_by(|x, y| {
        y.0.partial_cmp(&x.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(y.1.cmp(&x.1))
            .then(x.2.cmp(y.2))
            .then(x.3.cmp(y.3))
    });
    let mut a_to_b: BTreeMap<&str, &str> = BTreeMap::new();
    let mut b_to_a: BTreeMap<&str, &str> = BTreeMap::new();
    for (_, _, na, nb) in cands {
        if !a_to_b.contains_key(na) && !b_to_a.contains_key(nb) {
            a_to_b.insert(na, nb);
            b_to_a.insert(nb, na);
        }
    }
    if opts.use_name {
        for na in a.nets.keys() {
            if !a_to_b.contains_key(na.as_str())
                && b.nets.contains_key(na)
                && !b_to_a.contains_key(na.as_str())
            {
                a_to_b.insert(na, na);
                b_to_a.insert(na, na);
            }
        }
    }
    let pins_text = |set: &BTreeSet<(String, String)>| -> Vec<String> {
        set.iter().map(|(d, p)| format!("{d}-{p}")).collect()
    };
    for (na, ma) in &a.nets {
        match a_to_b.get(na.as_str()) {
            None => push(
                DiffType::ExtraNet,
                Some(na.clone()),
                None,
                a.net_probes.get(na).cloned(),
                None,
                pins_text(ma),
            ),
            Some(nb) if *nb != na => push(
                DiffType::ChangedNetName,
                Some(na.clone()),
                Some(nb.to_string()),
                a.net_probes.get(na).cloned(),
                b.net_probes.get(*nb).cloned(),
                Vec::new(),
            ),
            _ => {}
        }
    }
    for (nb, mb) in &b.nets {
        if !b_to_a.contains_key(nb.as_str()) {
            push(
                DiffType::ExtraNet,
                None,
                Some(nb.clone()),
                None,
                b.net_probes.get(nb).cloned(),
                pins_text(mb),
            );
        }
    }
    // pins: net of every pin of a component both documents have, in matched-net terms
    let net_a: BTreeMap<&(String, String), &str> = a
        .nets
        .iter()
        .flat_map(|(n, m)| m.iter().map(move |p| (p, n.as_str())))
        .collect();
    let net_b: BTreeMap<&(String, String), &str> = b
        .nets
        .iter()
        .flat_map(|(n, m)| m.iter().map(move |p| (p, n.as_str())))
        .collect();
    let mut pins: BTreeSet<&(String, String)> = BTreeSet::new();
    pins.extend(net_a.keys().filter(|p| both(p)));
    pins.extend(net_b.keys().filter(|p| both(p)));
    for p in pins {
        let (x, y) = (net_a.get(p).copied(), net_b.get(p).copied());
        let same = match (x, y) {
            (Some(x), Some(y)) => a_to_b.get(x).copied() == Some(y),
            // a pin of an extra net is shown as a child of that net
            (Some(x), None) => !a_to_b.contains_key(x),
            (None, Some(y)) => !b_to_a.contains_key(y),
            (None, None) => true,
        };
        if same {
            continue;
        }
        push(
            DiffType::ExtraPinInNet,
            x.map(|n| format!("{}-{} on {n}", p.0, p.1)),
            y.map(|n| format!("{}-{} on {n}", p.0, p.1)),
            a.component_probes.get(&p.0).cloned(),
            b.component_probes.get(&p.0).cloned(),
            Vec::new(),
        );
    }
    let levels = &opts.project.levels;
    items.retain(|d| {
        crate::options::diff_ordinal(d.ty, None).is_none_or(|n| levels.diff_level(n) != 0)
    });
    items.sort_by(|x, y| {
        x.ty.cmp(&y.ty)
            .then_with(|| natural(&x.label(), &y.label()))
    });
    for (i, d) in items.iter_mut().enumerate() {
        d.id = i as u32 + 1;
    }
    Differences {
        compared: (a.components.len(), a.nets.len()),
        items,
        forward: ChangeList::default(),
    }
}
