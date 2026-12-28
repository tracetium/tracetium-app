//! What the schematic says about classes and differential pairs (QUEUE Q-054): component classes per sheet and from
//! `ClassName` parameters, net classes from Parameter Set directives and named buses, differential pairs and their
//! classes from directives. Pure data, made by [`crate::compile`]; [`crate::sync`] compares it with a board.
//!
//! Clean room – from the public documentation of the reference tool and from counts over our own files:
//! * a Parameter Set directive names its net by touching it; its parameters decide what it is: `ClassName` (also
//!   `Net Class Name`) = net class, `DifferentialPair` = `True` = one half of a pair, `DifferentialPairClassName` =
//!   class of that pair. The directive's label decides nothing.
//! * a pair is two flagged nets `X<positive suffix>` / `X<negative suffix>`; its name is `X`. Suffixes: `_P` / `_N`,
//!   `_p` / `_n` and the pairs the project file lists (`[DiffPairSuffix<n>]`).
//! * every sheet with components gives a component class named after its sheet symbol.
//! * Generate Net Classes for Components (QUEUE Q-117): one net class per component, named `<Designator>_Nets`,
//!   members = the nets on its pins, those of single and of unconnected pins (`NetR1_1`) included (measured, Q-487).
//! * buses: [`crate::bus_class`]; a signal harness with a net label gives a class named like the label with the nets at
//!   its entries, one is enough (measured, Q-487). A bus or harness without a label gives none.
//!
//! UNVERIFIED (no file of the reference tool shows it): the class name of a top sheet (its file name without
//! extension is used); bus and harness classes of a design with several sheets (buses stay as they were, harnesses
//! give none); one class name from two sources (one class with the members of both); a harness in a harness. Measured,
//! but not made: `N000-1_[0..1]` of a bus that only a port names and `<sheet>_Nets` of a sheet with the scope All Nets.
//!
//! Licence: MIT OR Apache-2.0.

use crate::natural;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::sch::SchId;

/// Class generation options of a project (PrjPcb `[PrjClassGen]`, per document `ClassGen…` keys,
/// `[DiffPairSuffix<n>]`). `Default` = nothing is generated (a design without project file, KiCad projects – their
/// classes live in the project file); [`ClassGen::from_prjpcb`] reads a project file, missing keys = generate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassGen {
    /// Component class per sheet for documents the project file does not list.
    pub comp_per_sheet_default: bool,
    /// Component class per sheet by document file name (lower case, no folder): `ClassGenCCAutoEnabled`.
    pub comp_per_sheet: HashMap<String, bool>,
    /// `ClassGenCCAutoRoomEnabled` per document: a room per sheet class (QUEUE Q-173, [`crate::Netlist::rooms`]).
    pub rooms_per_sheet: HashMap<String, bool>,
    /// Component classes from `ClassName` parameters (`CompClassManualEnabled`).
    pub comp_manual: bool,
    /// `CompClassManualRoomEnabled` – read and kept only.
    pub comp_manual_rooms: bool,
    /// Net classes from directives (`NetClassManualEnabled`).
    pub net_manual: bool,
    /// Net class per named bus (`NetClassAutoBusEnabled`).
    pub net_bus: bool,
    /// Net class per component (`NetClassAutoCompEnabled`, QUEUE Q-117): `<Designator>_Nets` = the nets on its pins.
    pub net_component: bool,
    /// `NetClassSeparateForBusSections`: with [`ClassGen::net_bus`] also a class per section (QUEUE Q-487).
    pub net_bus_sections: bool,
    /// `NetClassAutoNamedHarnessEnabled`: a class per signal harness with a net label (QUEUE Q-487). A rule on a
    /// harness is left out while it is on (its board form is UNVERIFIED, QUEUE Q-303).
    pub net_harness: bool,
    /// Differential pairs from directives.
    pub diff_pairs: bool,
    /// (positive, negative) net name suffixes of the project, without the built-in `_P` / `_N` and `_p` / `_n`.
    pub suffixes: Vec<(String, String)>,
}

impl ClassGen {
    /// Options of a project file. A key the file does not have counts as "generate" for the kinds this crate
    /// generates (the three corpus projects: per-sheet component classes on for every document, bus and directive
    /// net classes on).
    pub fn from_prjpcb(text: &str) -> ClassGen {
        let mut g = ClassGen {
            comp_per_sheet_default: true,
            comp_manual: true,
            net_manual: true,
            net_bus: true,
            diff_pairs: true,
            ..ClassGen::default()
        };
        let mut section = String::new();
        let mut doc: Option<String> = None;
        let mut pos: Option<String> = None;
        let mut neg: Option<String> = None;
        let on = |v: &str| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true");
        let flush = |pos: &mut Option<String>, neg: &mut Option<String>, g: &mut ClassGen| {
            if let (Some(p), Some(n)) = (pos.take(), neg.take()) {
                if !p.is_empty()
                    && !n.is_empty()
                    && p != n
                    && !g.suffixes.contains(&(p.clone(), n.clone()))
                {
                    g.suffixes.push((p, n));
                }
            }
        };
        for line in text.lines() {
            let line = line.trim();
            if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                flush(&mut pos, &mut neg, &mut g);
                pos = None;
                neg = None;
                section = s.to_ascii_lowercase();
                doc = None;
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            if section == "prjclassgen" {
                match k {
                    "CompClassManualEnabled" => g.comp_manual = on(v),
                    "CompClassManualRoomEnabled" => g.comp_manual_rooms = on(v),
                    "NetClassManualEnabled" => g.net_manual = on(v),
                    "NetClassAutoBusEnabled" => g.net_bus = on(v),
                    "NetClassSeparateForBusSections" => g.net_bus_sections = on(v),
                    "NetClassAutoCompEnabled" => g.net_component = on(v),
                    "NetClassAutoNamedHarnessEnabled" => g.net_harness = on(v),
                    _ => {}
                }
            } else if section.starts_with("document")
                && section["document".len()..]
                    .chars()
                    .all(|c| c.is_ascii_digit())
            {
                match k {
                    "DocumentPath" => doc = Some(file_key(v)),
                    "ClassGenCCAutoEnabled" => {
                        if let Some(d) = &doc {
                            g.comp_per_sheet.insert(d.clone(), on(v));
                        }
                    }
                    "ClassGenCCAutoRoomEnabled" => {
                        if let Some(d) = &doc {
                            g.rooms_per_sheet.insert(d.clone(), on(v));
                        }
                    }
                    _ => {}
                }
            } else if section.starts_with("diffpairsuffix") {
                match k {
                    "Positive" => pos = Some(v.trim().to_string()),
                    "Negative" => neg = Some(v.trim().to_string()),
                    _ => {}
                }
            }
        }
        flush(&mut pos, &mut neg, &mut g);
        g
    }

    /// Is anything generated at all?
    pub fn any(&self) -> bool {
        self.comp_per_sheet_default
            || self.comp_per_sheet.values().any(|v| *v)
            || self.comp_manual
            || self.net_manual
            || self.net_bus
            || self.net_component
            || self.net_harness
            || self.diff_pairs
    }

    fn sheet_class(&self, doc: &str) -> bool {
        self.comp_per_sheet
            .get(&file_key(doc))
            .copied()
            .unwrap_or(self.comp_per_sheet_default)
    }
}

/// Key of a document in the per-document tables: its file name, lower case, without folder.
pub fn file_key(doc: &str) -> String {
    doc.trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(doc)
        .to_ascii_lowercase()
}

/// File name of a document without folder and extension.
fn file_stem(doc: &str) -> String {
    let f = doc.trim().rsplit(['\\', '/']).next().unwrap_or(doc);
    match f.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s.to_string(),
        _ => f.to_string(),
    }
}

/// Where a class of the design comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClassOrigin {
    /// All components of a sheet.
    Sheet,
    /// `ClassName` parameter of a component.
    Parameter,
    /// Parameter Set directive.
    Directive,
    /// Named bus.
    Bus,
    /// Signal harness with a net label (QUEUE Q-487).
    Harness,
    /// The nets on the pins of one component (`<Designator>_Nets`, QUEUE Q-117).
    ComponentNets,
}

/// A class the schematic defines: its name and members (designators, net names or pair names; sorted, unique).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignClass {
    pub name: String,
    pub members: Vec<String>,
    pub origin: ClassOrigin,
    /// Sheet objects that define it (directives, the components carrying the parameter): (document, object).
    pub sources: Vec<(String, SchId)>,
}

/// A differential pair the schematic defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignPair {
    pub name: String,
    pub positive: String,
    pub negative: String,
    /// The two directives (or more): (document, object).
    pub sources: Vec<(String, SchId)>,
}

/// A Parameter Set directive of one sheet placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    pub doc: String,
    pub object: SchId,
    /// The net it touches (`None`: it touches no net).
    pub net: Option<String>,
    /// Label of the bus it touches (`None`: not on a bus) and that bus's member nets.
    pub bus: Option<(String, Vec<String>)>,
    /// The nets at the entries of the signal harness it touches, in a design of one sheet (QUEUE Q-487) – for its net
    /// class; a pair is not taken from a harness.
    pub harness: Vec<String>,
    /// (name, value) of its parameters, in file order.
    pub params: Vec<(String, String)>,
}

fn param<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(n, _)| n.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

/// The net class the parameters `params` of a directive name.
pub(crate) fn class_name(params: &[(String, String)]) -> Option<&str> {
    param(params, "ClassName").or_else(|| param(params, "Net Class Name"))
}

impl Directive {
    /// Value of a parameter (name compared without case), blanks trimmed; an empty value counts as absent.
    pub fn param(&self, name: &str) -> Option<&str> {
        param(&self.params, name)
    }
    /// The nets the directive stands for: its net, or the members of its bus.
    pub fn nets(&self) -> Vec<&str> {
        match (&self.net, &self.bus) {
            (Some(n), _) => vec![n.as_str()],
            (None, Some((_, m))) => m.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        }
    }
    /// The nets of its net class: [`Directive::nets`], or those of its harness.
    fn class_nets(&self) -> Vec<&str> {
        let mut v = self.nets();
        if v.is_empty() {
            v = self.harness.iter().map(String::as_str).collect();
        }
        v
    }
}

/// A PCB rule carried by a Parameter Set directive (QUEUE Q-173, N-056 measured in RefEDA): one child parameter
/// `Name=Rule` whose text holds the PCB rule keys without object header, scope, priority, enabled and unique id –
/// `UNIONINDEX=0¦RULEKIND=Width¦NETSCOPE=AnyNet¦LAYERKIND=SameLayer¦NAME=Schematic Width Constraint¦MAXLIMIT=25mil¦…¦UNIT=Imperial`
/// (separator U+00A6 in the `%UTF8%` copy, byte 0x8E in the ANSI copy). Update PCB turns it into a board rule
/// scoped `InNet('<net>')` with `PRIORITY=1`, `UNIQUEID` = the parameter's UniqueID and `DEFINEDBYLOGICALDOCUMENT=TRUE`.
/// QUEUE Q-303 (measured): on a bus it is ONE rule scoped `InNetClass('<bus label>')`; on a signal harness one rule
/// per net of the harness, `UNIQUEID` = `<parameter UniqueID>-<net>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectiveRule {
    pub doc: String,
    /// The directive and its rule parameter.
    pub directive: SchId,
    pub param: SchId,
    /// The board rule's `UNIQUEID`: the UniqueID of the rule parameter, on a harness with `-<net>` behind it.
    pub unique_id: String,
    /// The net the directive touches (empty on a bus).
    pub net: String,
    /// The directive is on a bus: the net class of that bus (QUEUE Q-303).
    pub net_class: Option<String>,
    /// The rule keys in text order (`UNIONINDEX` and `UNIT` included as stored).
    pub keys: Vec<(String, String)>,
}

/// Scope query of a directive rule: its net, or the net class of its bus.
pub(crate) fn rule_scope(net: &str, net_class: Option<&str>) -> String {
    match net_class {
        Some(c) => format!("InNetClass('{c}')"),
        None => format!("InNet('{net}')"),
    }
}

impl DirectiveRule {
    /// The board rule's `SCOPE1EXPRESSION`.
    pub fn scope(&self) -> String {
        rule_scope(&self.net, self.net_class.as_deref())
    }
    pub fn key(&self, k: &str) -> Option<&str> {
        self.keys
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.as_str())
    }
    pub fn kind(&self) -> &str {
        self.key("RULEKIND").unwrap_or("")
    }
    pub fn name(&self) -> &str {
        self.key("NAME").unwrap_or("")
    }
}

/// Keys of a directive rule text (`None`: not a rule text – no `RULEKIND`). Separators: U+00A6 (the `%UTF8%` copy)
/// or the ANSI byte 0x8E as a single-byte reader decodes it (U+017D in Windows-1252, U+008E as Latin-1).
pub fn rule_text_keys(text: &str) -> Option<Vec<(String, String)>> {
    let keys: Vec<(String, String)> = text
        .split(['\u{a6}', '\u{17d}', '\u{8e}'])
        .filter_map(|f| {
            let (k, v) = f.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_string(), v.to_string()))
        })
        .collect();
    keys.iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("RULEKIND") && !v.trim().is_empty())
        .then_some(keys)
}

/// Room per sheet (QUEUE Q-173, N-056): the names of the per-sheet component classes whose document has
/// `ClassGenCCAutoRoomEnabled=1` – the room takes the class's name. Measured on a single sheet only; several sheets
/// UNVERIFIED.
pub(crate) fn sheet_rooms(gen: &ClassGen, comps: &[CompIn<'_>]) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    for c in comps {
        let room = gen
            .rooms_per_sheet
            .get(&file_key(c.doc))
            .copied()
            .unwrap_or(false);
        if !room || !gen.sheet_class(c.doc) {
            continue;
        }
        let name = c
            .hierarchy
            .last()
            .filter(|n| !n.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| file_stem(c.doc));
        if !bad_name(&name) {
            out.insert(name);
        }
    }
    let mut v: Vec<String> = out.into_iter().collect();
    v.sort_by(|a, b| natural(a, b));
    v
}

/// Classes and pairs of the compiled design.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesignClasses {
    pub component_classes: Vec<DesignClass>,
    pub net_classes: Vec<DesignClass>,
    pub diff_pairs: Vec<DesignPair>,
    pub diff_pair_classes: Vec<DesignClass>,
    /// Things the user should know: a directive that touches nothing, half a pair, a net in two classes.
    pub warnings: Vec<String>,
    /// The net classes list their members without a net on the board too, as measured on a design of one sheet
    /// (Q-487). Not set: such a member of the board's class says nothing against the design.
    pub lists_absent: bool,
}

impl DesignClasses {
    pub fn is_empty(&self) -> bool {
        self.component_classes.is_empty()
            && self.net_classes.is_empty()
            && self.diff_pairs.is_empty()
            && self.diff_pair_classes.is_empty()
    }
}

/// A component as the class builder needs it.
pub(crate) struct CompIn<'a> {
    pub designator: &'a str,
    pub doc: &'a str,
    pub object: SchId,
    /// Sheet symbol names from the top sheet down.
    pub hierarchy: &'a [String],
    pub parameters: &'a [(String, String)],
    /// The nets on its pins (unconnected pins left out), those that reach no other pad included (measured, Q-487).
    pub nets: Vec<&'a str>,
}

/// A labelled bus or harness, or the class made of it: (label, member nets).
pub(crate) type BusIn = (String, Vec<String>);

/// Where a class is defined: (document, object).
type Source = (String, SchId);
/// Classes under construction: name → (members, origin, sources).
type ClassMap = BTreeMap<String, (BTreeSet<String>, ClassOrigin, Vec<Source>)>;
/// Nets flagged as half of a pair: name → (directives, pair class names).
type Flagged = BTreeMap<String, (Vec<Source>, BTreeSet<String>)>;

fn push_member(
    map: &mut ClassMap,
    name: &str,
    member: Option<&str>,
    origin: ClassOrigin,
    source: Option<(String, SchId)>,
) {
    let e = map
        .entry(name.to_string())
        .or_insert_with(|| (BTreeSet::new(), origin, Vec::new()));
    if let Some(m) = member {
        e.0.insert(m.to_string());
    }
    if let Some(s) = source {
        if !e.2.contains(&s) {
            e.2.push(s);
        }
    }
}

fn finish(map: ClassMap) -> Vec<DesignClass> {
    let mut v: Vec<DesignClass> = map
        .into_iter()
        .map(|(name, (m, origin, sources))| {
            let mut members: Vec<String> = m.into_iter().collect();
            members.sort_by(|a, b| natural(a, b));
            DesignClass {
                name,
                members,
                origin,
                sources,
            }
        })
        .collect();
    v.sort_by(|a, b| natural(&a.name, &b.name));
    v
}

/// A class name the board could not hold apart from the reference tool's own classes.
pub(crate) fn bad_name(name: &str) -> bool {
    name.is_empty() || name.starts_with('<')
}

pub(crate) fn build(
    gen: &ClassGen,
    comps: &[CompIn<'_>],
    directives: &[Directive],
    buses: &[BusIn],
    harnesses: &[BusIn],
    net_names: &BTreeSet<String>,
) -> DesignClasses {
    let mut out = DesignClasses::default();
    if !gen.any() {
        return out;
    }
    // --- component classes ---------------------------------------------------------------------------------------
    let mut cc = BTreeMap::new();
    for c in comps {
        if gen.sheet_class(c.doc) {
            let name = c
                .hierarchy
                .last()
                .filter(|n| !n.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| file_stem(c.doc));
            if !bad_name(&name) {
                push_member(&mut cc, &name, Some(c.designator), ClassOrigin::Sheet, None);
            }
        }
        if gen.comp_manual {
            for (n, v) in c.parameters {
                if !n.trim().eq_ignore_ascii_case("ClassName") {
                    continue;
                }
                for name in v.split(',').map(str::trim).filter(|x| !bad_name(x)) {
                    push_member(
                        &mut cc,
                        name,
                        Some(c.designator),
                        ClassOrigin::Parameter,
                        Some((c.doc.to_string(), c.object)),
                    );
                }
            }
        }
    }
    out.component_classes = finish(cc);
    // --- net classes ---------------------------------------------------------------------------------------------
    let mut nc = BTreeMap::new();
    if gen.net_bus {
        for (label, members) in buses {
            if bad_name(label) || members.is_empty() {
                continue;
            }
            for m in members {
                push_member(&mut nc, label, Some(m), ClassOrigin::Bus, None);
            }
        }
    }
    // Q-487: a harness with a net label, named like the label
    if gen.net_harness {
        for (label, nets) in harnesses.iter().filter(|(l, _)| !bad_name(l)) {
            for n in nets {
                push_member(&mut nc, label, Some(n), ClassOrigin::Harness, None);
            }
        }
    }
    // Q-117: one class per component, named `<Designator>_Nets` (documented name form), members = the nets on its
    // pins; a component with no net on any pin gives none
    if gen.net_component {
        for c in comps {
            let name = format!("{}_Nets", c.designator);
            for n in &c.nets {
                push_member(&mut nc, &name, Some(n), ClassOrigin::ComponentNets, None);
            }
        }
    }
    let mut classes_of_net: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for d in directives {
        let where_ = || format!("directive on {}", d.doc);
        let class = class_name(&d.params);
        let pair = d
            .param("DifferentialPair")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let pair_class = d.param("DifferentialPairClassName");
        let nets = d.class_nets();
        let has_pair = pair || pair_class.is_some();
        if nets.is_empty() && (class.is_some() || has_pair) {
            out.warnings.push(format!(
                "{} touches no net – its class / differential pair is not transferred",
                where_()
            ));
        } else if d.nets().is_empty() && has_pair {
            out.warnings.push(format!(
                "{} is on a signal harness – its differential pair is not transferred",
                where_()
            ));
        }
        if let (true, Some(class)) = (gen.net_manual, class) {
            if bad_name(class) {
                continue;
            }
            for n in nets {
                if net_names.contains(n) {
                    push_member(
                        &mut nc,
                        class,
                        Some(n),
                        ClassOrigin::Directive,
                        Some((d.doc.clone(), d.object)),
                    );
                    classes_of_net
                        .entry(n.to_string())
                        .or_default()
                        .insert(class.to_string());
                }
            }
        }
    }
    for (n, cs) in &classes_of_net {
        if cs.len() > 1 {
            out.warnings.push(format!(
                "net {n} is in {} net classes ({}) – rules scoped to them may contradict each other",
                cs.len(),
                cs.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    out.net_classes = finish(nc);
    // --- differential pairs --------------------------------------------------------------------------------------
    if gen.diff_pairs {
        // flagged nets → (directive sources, pair class names)
        let mut flagged: Flagged = BTreeMap::new();
        for d in directives {
            if !d
                .param("DifferentialPair")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            {
                continue;
            }
            for n in d.nets() {
                if !net_names.contains(n) {
                    continue;
                }
                let e = flagged.entry(n.to_string()).or_default();
                e.0.push((d.doc.clone(), d.object));
                if let Some(c) = d
                    .param("DifferentialPairClassName")
                    .filter(|c| !bad_name(c))
                {
                    e.1.insert(c.to_string());
                }
            }
        }
        // MEASURED: upper and lower case are the same for the built-in endings
        let mut suffixes: Vec<(String, String)> =
            vec![("_P".into(), "_N".into()), ("_p".into(), "_n".into())];
        for s in &gen.suffixes {
            if !suffixes.contains(s) {
                suffixes.push(s.clone());
            }
        }
        let mut used: BTreeSet<String> = BTreeSet::new();
        let mut pc = BTreeMap::new();
        for (p, (psrc, pcls)) in &flagged {
            for (sp, sn) in &suffixes {
                let Some(base) = p.strip_suffix(sp.as_str()).filter(|b| !b.is_empty()) else {
                    continue;
                };
                let n = format!("{base}{sn}");
                let Some((nsrc, ncls)) = flagged.get(&n) else {
                    continue;
                };
                if used.contains(p) || used.contains(&n) {
                    continue;
                }
                used.insert(p.clone());
                used.insert(n.clone());
                let mut sources = psrc.clone();
                sources.extend(nsrc.iter().cloned());
                for c in pcls.iter().chain(ncls.iter()) {
                    push_member(
                        &mut pc,
                        c,
                        Some(base),
                        ClassOrigin::Directive,
                        sources.first().cloned(),
                    );
                }
                out.diff_pairs.push(DesignPair {
                    name: base.to_string(),
                    positive: p.clone(),
                    negative: n,
                    sources,
                });
                break;
            }
        }
        for n in flagged.keys().filter(|n| !used.contains(*n)) {
            out.warnings.push(format!(
                "net {n} carries a differential pair directive but has no partner (a pair is two flagged nets named \
                 alike with the suffixes {}) – no pair is made",
                suffixes
                    .iter()
                    .map(|(p, n)| format!("{p} / {n}"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ));
        }
        out.diff_pairs.sort_by(|a, b| natural(&a.name, &b.name));
        out.diff_pair_classes = finish(pc);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_classes_for_components_are_named_after_the_designator_and_hold_the_nets_on_its_pins() {
        let gen = ClassGen {
            net_component: true,
            ..ClassGen::default()
        };
        assert!(gen.any());
        let none: [(String, String); 0] = [];
        let comps = [
            CompIn {
                designator: "R1",
                doc: "A.SchDoc",
                object: SchId(1),
                hierarchy: &[],
                parameters: &none,
                nets: vec!["VCC", "OUT", "OUT"],
            },
            CompIn {
                designator: "C2",
                doc: "A.SchDoc",
                object: SchId(2),
                hierarchy: &[],
                parameters: &none,
                nets: vec![],
            },
        ];
        let nets: BTreeSet<String> = ["VCC", "OUT", "GND"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = build(&gen, &comps, &[], &[], &[], &nets);
        assert_eq!(out.net_classes.len(), 1, "{:?}", out.net_classes);
        let c = &out.net_classes[0];
        assert_eq!(c.name, "R1_Nets");
        assert_eq!(c.members, vec!["OUT".to_string(), "VCC".to_string()]);
        assert_eq!(c.origin, ClassOrigin::ComponentNets);
        assert!(out.component_classes.is_empty());
        // off (the key missing from a project file is off too): no class
        let off = ClassGen::from_prjpcb("[PrjClassGen]\nNetClassAutoBusEnabled=1\n");
        assert!(!off.net_component);
        assert!(build(&off, &comps, &[], &[], &[], &nets)
            .net_classes
            .is_empty());
        let on = ClassGen::from_prjpcb("[PrjClassGen]\nNetClassAutoCompEnabled=1\n");
        assert!(on.net_component);
    }
}
