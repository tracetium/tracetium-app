//! Protel netlist export (R4: Design › Netlist For Project › Protel) – the classic text format: one block per
//! component `[` designator / footprint / comment / three empty lines `]`, then one block per net `(` name / `DES-PIN`
//! lines `)`. Lines end with CR LF. Clean room: written from the public format description; nets come from
//! [`crate::compile`] (equal to the reference tool's own netlists on the corpus, a local reference test).
use crate::{natural, Netlist, SheetIn};
use std::collections::{BTreeMap, BTreeSet};
use tr_model::sch::{SchKind, SchObject, Sheet};

/// A component line of the netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetlistComponent {
    pub designator: String,
    pub footprint: String,
    pub comment: String,
}

fn param<'a>(sh: &'a Sheet, c: &SchObject, name: &str) -> Option<&'a str> {
    sh.children(c.id)
        .find(|o| o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case(name))
        .map(|o| o.text.as_str())
}

/// Footprint of a part: the current PCB model of its implementation list (`ModelType=PCBLIB`, `IsCurrent=T` when
/// several), else the first PCB model.
fn footprint(sh: &Sheet, c: &SchObject) -> String {
    footprint_model(sh, c).0
}

/// The part's comment as the netlist shows it: the `Comment` parameter, an `=Name` value replaced by that parameter.
pub(crate) fn comment_of(sh: &Sheet, c: &SchObject) -> String {
    let comment = param(sh, c, "Comment").unwrap_or("");
    match comment.strip_prefix('=') {
        Some(ind) => param(sh, c, ind.trim()).unwrap_or("").to_string(),
        None => comment.to_string(),
    }
}

/// Pin map of the part's footprint model: schematic pin designator → pad designators. Only pins the model maps
/// to something else than the pad of their own name are listed (file: `ImplMap` records under the model's map list,
/// `DesIntf` = pin, `DesImpCount` / `DesImp<n>` = pads; a record without `DesIntf` maps nothing – on the corpus every
/// such record is a lone entry that names no pin of its part).
pub(crate) fn pin_map(sh: &Sheet, c: &SchObject) -> BTreeMap<String, Vec<String>> {
    let mut first: Option<BTreeMap<String, Vec<String>>> = None;
    for list in sh
        .children(c.id)
        .filter(|o| o.kind == SchKind::ImplementationList)
    {
        for m in sh.children(list.id).filter(|o| {
            o.kind == SchKind::Implementation && o.props.get("ModelType") == Some("PCBLIB")
        }) {
            let mut map = BTreeMap::new();
            for ml in sh.children(m.id).filter(|o| o.kind == SchKind::ImplMapList) {
                for e in sh.children(ml.id).filter(|o| o.kind == SchKind::ImplMap) {
                    let Some(pin) = e.props.get("DesIntf") else {
                        continue;
                    };
                    // the numbers the record really has below its count: a damaged count can be any number
                    let n = e.props.get_i64("DesImpCount").unwrap_or(0);
                    let number = |k: &str| -> Option<i64> {
                        let (head, tail) = k.split_at_checked(6)?;
                        let k = tail.parse::<i64>().ok()?;
                        (head.eq_ignore_ascii_case("DesImp") && (0..n).contains(&k)).then_some(k)
                    };
                    let at: BTreeSet<i64> =
                        e.props.0.iter().filter_map(|(k, _)| number(k)).collect();
                    let pads: Vec<String> = at
                        .into_iter()
                        .filter_map(|k| e.props.get(&format!("DesImp{k}")))
                        .map(String::from)
                        .collect();
                    if !pads.is_empty() && pads != [pin.to_string()] {
                        map.insert(pin.to_string(), pads);
                    }
                }
            }
            if m.props.get("IsCurrent") == Some("T") {
                return map;
            }
            first.get_or_insert(map);
        }
    }
    first.unwrap_or_default()
}

/// (footprint name, library named by the model) of a part – see [`footprint`].
pub(crate) fn footprint_model(sh: &Sheet, c: &SchObject) -> (String, String) {
    let mut first = None;
    for list in sh
        .children(c.id)
        .filter(|o| o.kind == SchKind::ImplementationList)
    {
        for m in sh.children(list.id).filter(|o| {
            o.kind == SchKind::Implementation && o.props.get("ModelType") == Some("PCBLIB")
        }) {
            let name = (
                m.props.get("ModelName").unwrap_or("").to_string(),
                m.props
                    .get("ModelDatafileEntity0")
                    .unwrap_or("")
                    .to_string(),
            );
            if m.props.get("IsCurrent") == Some("T") {
                return name;
            }
            first.get_or_insert(name);
        }
    }
    first.unwrap_or_default()
}

/// The sheet objects of part `c` a change from the board would edit (Q-050) – see [`crate::SheetFacts`].
pub(crate) fn sheet_facts(sh: &Sheet, doc: &str, c: &SchObject) -> crate::SheetFacts {
    let mut f = crate::SheetFacts {
        designator_locked: c.props.flag("DesignatorLocked"),
        ..Default::default()
    };
    if let Some(d) = sh.children(c.id).find(|o| o.kind == SchKind::Designator) {
        f.designators.push((doc.to_string(), d.id));
    }
    if let Some(p) = sh
        .children(c.id)
        .find(|o| o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case("Comment"))
    {
        f.comments.push((doc.to_string(), p.id));
        f.comment_raw = Some(p.text.clone());
    }
    f.params = sh
        .children(c.id)
        .filter(|o| o.kind == SchKind::Parameter)
        .map(|o| crate::SheetParam {
            doc: doc.to_string(),
            part: c.id,
            id: o.id,
            name: o.name.clone(),
            text: o.text.clone(),
        })
        .collect();
    let first = f.models.len();
    for list in sh
        .children(c.id)
        .filter(|o| o.kind == SchKind::ImplementationList)
    {
        for m in sh.children(list.id).filter(|o| {
            o.kind == SchKind::Implementation && o.props.get("ModelType") == Some("PCBLIB")
        }) {
            f.models.push(crate::SheetModel {
                doc: doc.to_string(),
                part: c.id,
                id: m.id,
                name: m.props.get("ModelName").unwrap_or("").to_string(),
                library: m
                    .props
                    .get("ModelDatafileEntity0")
                    .unwrap_or("")
                    .to_string(),
                current: m.props.get("IsCurrent") == Some("T"),
            });
        }
    }
    // no model marked: the first one is the part's footprint (the rule of `footprint_model`)
    if !f.models[first..].iter().any(|m| m.current) {
        if let Some(m) = f.models.get_mut(first) {
            m.current = true;
        }
    }
    f
}

/// A compiled schematic part (R4 BOM from the compiled schematic): designator after channel naming, footprint,
/// comment, RefEDA component type and the part's parameters (name → value, as on the sheet).
#[derive(Debug, Clone, PartialEq)]
pub struct SchPart {
    pub designator: String,
    pub footprint: String,
    pub comment: String,
    pub kind: tr_model::ComponentKind,
    pub parameters: BTreeMap<String, String>,
}

/// Component lines for the netlist: every designator that has a pin in a net (multi-channel designators matched to
/// their sheet part by the longest designator prefix) plus every other placed part with a designator.
pub fn components(sheets: &[SheetIn<'_>], nl: &Netlist) -> Vec<NetlistComponent> {
    parts(sheets, nl)
        .into_iter()
        .map(|p| NetlistComponent {
            designator: p.designator,
            footprint: p.footprint,
            comment: p.comment,
        })
        .collect()
}

/// The compiled parts of the project – the same set and designators as [`components`], with component type and
/// parameters. The type is the newest of `ComponentKindVersion3` / `…2` / `ComponentKind` (like the PcbDoc reader).
pub fn parts(sheets: &[SheetIn<'_>], nl: &Netlist) -> Vec<SchPart> {
    // base designator → (sheet document, part)
    let mut base: BTreeMap<String, (String, SchPart)> = BTreeMap::new();
    for s in sheets {
        let sh = s.sheet;
        for c in sh.live().filter(|o| o.kind == SchKind::Component) {
            let Some(des) = sh
                .children(c.id)
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| o.text.clone())
            else {
                continue;
            };
            if des.is_empty() || des.ends_with('?') {
                continue;
            }
            let comment = comment_of(sh, c);
            let kind = [
                "ComponentKindVersion3",
                "ComponentKindVersion2",
                "ComponentKind",
            ]
            .iter()
            .find_map(|k| c.props.get_i64(k))
            .map(tr_model::ComponentKind::from_code)
            .unwrap_or_default();
            let mut parameters: BTreeMap<String, String> = sh
                .children(c.id)
                .filter(|o| o.kind == SchKind::Parameter && !o.name.eq_ignore_ascii_case("Comment"))
                .map(|o| (o.name.clone(), o.text.clone()))
                .collect();
            if let Some(d) = c.props.get("ComponentDescription") {
                parameters
                    .entry("Description".into())
                    .or_insert_with(|| d.to_string());
            }
            base.entry(des.clone()).or_insert((
                s.doc.to_string(),
                SchPart {
                    designator: des,
                    footprint: footprint(sh, c),
                    comment,
                    kind,
                    parameters,
                },
            ));
        }
    }
    let mut out: BTreeMap<String, SchPart> = BTreeMap::new();
    // channel suffixes seen per sheet document (designator = base + suffix, e.g. "A" … "E" or "_ROOM")
    let mut suffixes: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    for n in &nl.nets {
        for p in &n.pins {
            if out.contains_key(&p.designator) {
                continue;
            }
            let b = base.get_key_value(&p.designator).or_else(|| {
                base.iter()
                    .filter(|(k, _)| p.designator.starts_with(k.as_str()))
                    .max_by_key(|(k, _)| k.len())
            });
            let mut c = match b {
                Some((k, (doc, part))) => {
                    if k.len() < p.designator.len() {
                        suffixes
                            .entry(doc.clone())
                            .or_default()
                            .insert(p.designator[k.len()..].to_string());
                    }
                    part.clone()
                }
                None => SchPart {
                    designator: String::new(),
                    footprint: String::new(),
                    comment: String::new(),
                    kind: Default::default(),
                    parameters: BTreeMap::new(),
                },
            };
            c.designator = p.designator.clone();
            out.insert(p.designator.clone(), c);
        }
    }
    // parts without any connected pin: on a multi-channel sheet one copy per channel suffix of that sheet (R4 BOM –
    // a pin-less switch on a 5-channel sheet is 5 parts), else their sheet designator – unless a copy is listed already
    for (k, (doc, v)) in base {
        if out.keys().any(|d| d.starts_with(k.as_str())) {
            continue;
        }
        match suffixes.get(&doc) {
            Some(sfx) if !sfx.is_empty() => {
                for x in sfx {
                    let mut c = v.clone();
                    c.designator = format!("{k}{x}");
                    out.insert(c.designator.clone(), c);
                }
            }
            _ => {
                out.insert(k, v);
            }
        }
    }
    let mut v: Vec<SchPart> = out.into_values().collect();
    v.sort_by(|a, b| natural(&a.designator, &b.designator));
    v
}

/// The nets the Protel netlist lists, in its order. Without the project option Allow Single Pin Nets
/// ([`crate::Options::single_pin_nets`]) every net of one pin is left out, also one with a net label, power port or
/// port (MEASURED; Update PCB does take such a named net).
pub fn listed_nets(nl: &Netlist, single_pin_nets: bool) -> Vec<&crate::Net> {
    let least = if single_pin_nets { 1 } else { 2 };
    let mut nets: Vec<&crate::Net> = nl.nets.iter().filter(|n| n.pins.len() >= least).collect();
    nets.sort_by(|a, b| natural(&a.name, &b.name));
    nets
}

/// The Protel netlist text of the components and [`listed_nets`].
pub fn protel(nets: &[&crate::Net], comps: &[NetlistComponent]) -> String {
    let mut s = String::new();
    let mut line = |t: &str| {
        s.push_str(t);
        s.push_str("\r\n");
    };
    for c in comps {
        line("[");
        line(&c.designator);
        line(&c.footprint);
        line(&c.comment);
        line("");
        line("");
        line("");
        line("]");
    }
    for n in nets {
        line("(");
        line(&n.name);
        for p in &n.pins {
            line(&format!("{}-{}", p.designator, p.pin));
        }
        line(")");
    }
    s
}

/// Parse a Protel netlist back (tests / round trip): (components, nets as name → sorted `DES-PIN`).
pub fn parse_protel(text: &str) -> (Vec<NetlistComponent>, BTreeMap<String, Vec<String>>) {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    let (mut comps, mut nets) = (Vec::new(), BTreeMap::new());
    let mut i = 0;
    while i < lines.len() {
        match lines[i] {
            "[" => {
                let g = |k: usize| lines.get(i + k).copied().unwrap_or("").to_string();
                comps.push(NetlistComponent {
                    designator: g(1),
                    footprint: g(2),
                    comment: g(3),
                });
                while i < lines.len() && lines[i] != "]" {
                    i += 1;
                }
            }
            "(" => {
                let name = lines.get(i + 1).copied().unwrap_or("").to_string();
                let mut pins = Vec::new();
                i += 2;
                while i < lines.len() && lines[i] != ")" {
                    pins.push(lines[i].to_string());
                    i += 1;
                }
                pins.sort();
                nets.insert(name, pins);
            }
            _ => {}
        }
        i += 1;
    }
    (comps, nets)
}
