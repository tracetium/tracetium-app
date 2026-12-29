//! Electrical rules check on demand (D-049: never runs by itself). v0 checks, named like the reference tool reports
//! them so results can be compared with its own violation lists:
//! * "Nets with multiple names" – more than one distinct net label / port / power port text on one net;
//! * "Nets containing floating input pins" – an input pin alone on its net;
//! * "Nets with no driving source" – input pins but no output / IO / open collector / open emitter / power / Hi-Z pin
//!   and no power port on the net;
//!
//! * "Sheet symbols" (Q-390, Q-418) – several top sheets, symbols and entries `Repeat(…)` that do not give what is
//!   drawn ([`Netlist::placing_notes`]).
//! * "Duplicate nets" (Q-400, Q-390) – separate nets of one name ([`crate::same_name`]).
//!   The number of this type in the project file is not known, so it is always an error (level UNVERIFIED).
//! * "Off-grid object" (R20261103T0108) – a part, net label or directive (parameter set) whose location is off its
//!   sheet's snap grid (text frames are not checked); matches the reference's 139 findings on a corpus project exactly.
//!
//! Report levels follow the project's `[Electrical Rules Check]` `TypeN` table ([`Levels::from_prjpcb`]; 0 = no report).
//! * "Unconnected objects in net" (R20261103T0407) – a net whose only pin is an input pin. Census on two corpus
//!   projects: the reference reports exactly the two lone input pins and none of the 19 lone output / IO / open
//!   collector / power pins nor the 47 lone passive pins (wired or not) – so the pin type decides, not the wiring.
//!
//! * "Nets with possible connection problems" (R20261103T0407) – the project's connection matrix
//!   ([`connection_problems`]); equals the reference's 32 / 20 findings object for object on two corpus projects.
//!
//! A net with an active Generic No ERC marker on it (`Net::no_erc`, Q-402: on a wire of the net or on the connection
//! point of one of its pins) is not reported by the three pin checks – floating input pins, no driving source,
//! unconnected objects.
//!
//! [`check_project`] runs everything with the project's levels. Not yet: component revision checks (need the Workspace).

use crate::Netlist;
use tr_model::sch::{PinElectrical, Sheet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub kind: &'static str,
    /// 1 = warning, 2 = error (reference tool default levels).
    pub level: u8,
    pub text: String,
    /// Where the finding is on the sheets (may be empty: a check that only knows a net name and no sheet was given).
    /// Not part of the reference's violation lists – it lets a Messages row jump to the objects (Q-041 phase 4).
    pub places: Vec<Place>,
}

/// One object a finding is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// Document as given to the check (`sheets[..].0`).
    pub doc: String,
    /// The top-level object to select (the part of a pin, the sheet symbol of a sheet entry, the label / port itself).
    pub object: tr_model::sch::SchId,
    /// The child the finding is about (pin, sheet entry) – what the view should show; `None` = `object` itself.
    pub part: Option<tr_model::sch::SchId>,
}

/// The place of a child object (pin, sheet entry): its top-level owner is what gets selected.
fn child_place(doc: &str, sh: &Sheet, child: tr_model::sch::SchId) -> Place {
    let mut top = child;
    let mut guard = 0;
    while let Some(o) = sh.objects.get(top.0 as usize) {
        match o.owner {
            Some(p) if guard < 8 => {
                top = p;
                guard += 1;
            }
            _ => break,
        }
    }
    Place {
        doc: doc.to_string(),
        object: top,
        part: (top != child).then_some(child),
    }
}

/// Places of the pins of a net that `keep` accepts.
fn pin_places(
    n: &crate::Net,
    sheets: &[(&str, &Sheet)],
    keep: impl Fn(&crate::PinRef) -> bool,
) -> Vec<Place> {
    let mut out = Vec::new();
    for p in n.pins.iter().filter(|p| keep(p)) {
        let Some(id) = p.object else { continue };
        let place = match sheets.iter().find(|(d, _)| *d == p.sheet) {
            Some((d, sh)) => child_place(d, sh, id),
            None => Place {
                doc: p.sheet.clone(),
                object: id,
                part: None,
            },
        };
        if !out.contains(&place) {
            out.push(place);
        }
    }
    out
}

/// Places of the naming objects (net labels, power ports, off sheet connectors, ports) with one of `names` on the
/// sheets the net has pins on (every sheet when the net has no pin with a sheet). Objects of one kind and name on one
/// sheet are on one net, so the ones the net lists among its identifiers are its own.
fn name_places(n: &crate::Net, names: &[&str], sheets: &[(&str, &Sheet)]) -> Vec<Place> {
    use tr_model::sch::SchKind;
    let docs: Vec<&str> = n.pins.iter().map(|p| p.sheet.as_str()).collect();
    let mut out = Vec::new();
    for (d, sh) in sheets {
        if !docs.is_empty() && !docs.contains(d) {
            continue;
        }
        for o in sh.live().filter(|o| o.owner.is_none()) {
            let (kind, text) = match o.kind {
                SchKind::NetLabel => ("Net Label", o.text.as_str()),
                SchKind::PowerPort if o.is_off_sheet_connector() => {
                    (crate::off_sheet::KIND, o.text.as_str())
                }
                SchKind::PowerPort => ("Power Port", o.text.as_str()),
                SchKind::Port => ("Port", o.name.as_str()),
                _ => continue,
            };
            // an off sheet connector and a net label of one name are on two nets
            let on_net = n.identifiers.iter().any(|(k, t)| *k == kind && t == text);
            if names.contains(&text) && on_net {
                out.push(Place {
                    doc: d.to_string(),
                    object: o.id,
                    part: None,
                });
            }
        }
    }
    out
}

/// One violation type of the Error Reporting tab whose `[Electrical Rules Check]` number is known (QUEUE Q-171):
/// the reference's own kind number (stored as `Type<kind + 1>`), its name, its group in the tab and the level the
/// check uses when the project does not store one. Only the types this version checks are listed – the numbers of
/// the reference's other types are UNVERIFIED (no source names them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErcType {
    pub kind: u32,
    pub name: &'static str,
    pub group: &'static str,
    pub default: u8,
    /// The level of each finding comes from the connection matrix; this type's level only switches it off (0).
    pub matrix: bool,
}

/// The checked violation types, in the order of the tab (group, then name).
pub const ERC_TYPES: [ErcType; 6] = [
    ErcType {
        kind: 10,
        name: "Nets containing floating input pins",
        group: "Nets",
        default: 2,
        matrix: false,
    },
    ErcType {
        kind: 13,
        name: "Nets with multiple names",
        group: "Nets",
        default: 1,
        matrix: false,
    },
    ErcType {
        kind: 9,
        name: "Nets with no driving source",
        group: "Nets",
        default: 1,
        matrix: false,
    },
    ErcType {
        kind: 11,
        name: "Nets with possible connection problems",
        group: "Nets",
        default: 1,
        matrix: true,
    },
    ErcType {
        kind: 8,
        name: "Unconnected objects in net",
        group: "Nets",
        default: 1,
        matrix: false,
    },
    ErcType {
        kind: 0,
        name: "Off-grid object",
        group: "Others",
        default: 1,
        matrix: false,
    },
];

/// Level the check uses for reference kind `kind` when the project stores none (1 for a kind not listed).
pub fn default_level(kind: u32) -> u8 {
    ERC_TYPES
        .iter()
        .find(|t| t.kind == kind)
        .map(|t| t.default)
        .unwrap_or(1)
}

/// Report levels per violation type from the project file (`[Electrical Rules Check]` `TypeN` = level of the
/// reference's violation kind N − 1: 0 no report, 1 warning, 2 error, 3 fatal). Missing entries = the defaults the
/// checks below use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Levels(pub std::collections::BTreeMap<u32, u8>);

impl Levels {
    pub fn from_prjpcb(text: &str) -> Levels {
        let mut m = std::collections::BTreeMap::new();
        let mut on = false;
        for l in text.lines() {
            let l = l.trim();
            if l.starts_with('[') {
                on = l.eq_ignore_ascii_case("[Electrical Rules Check]");
                continue;
            }
            if !on {
                continue;
            }
            if let Some((k, v)) = l.split_once('=') {
                if let (Some(n), Ok(lv)) = (
                    k.strip_prefix("Type").and_then(|n| n.parse::<u32>().ok()),
                    v.trim().parse::<u8>(),
                ) {
                    m.insert(n, lv);
                }
            }
        }
        Levels(m)
    }
    /// Level of the reference's violation kind `kind` (its own numbering, e.g. 0 = off-grid object).
    pub fn of(&self, kind: u32, default: u8) -> u8 {
        self.0.get(&(kind + 1)).copied().unwrap_or(default)
    }
}

/// "Off-grid object": parts, net labels and directives (parameter sets) whose location is not on the sheet's snap grid.
pub fn off_grid(sheets: &[(&str, &Sheet)], level: u8) -> Vec<Violation> {
    use tr_model::sch::SchKind;
    let mut v = Vec::new();
    if level == 0 {
        return v;
    }
    for (doc, sh) in sheets {
        let g = sh.snap_grid;
        if g <= 0 {
            continue;
        }
        for o in sh.live().filter(|o| o.owner.is_none()) {
            let what = match o.kind {
                SchKind::Component => sh
                    .children(o.id)
                    .find(|c| c.kind == SchKind::Designator)
                    .map(|c| c.text.clone())
                    .unwrap_or_else(|| "part".into()),
                SchKind::NetLabel => format!("Net Label {}", o.text),
                SchKind::ParameterSet => format!("Directive {}", o.name),
                _ => continue,
            };
            if o.location.x % g != 0 || o.location.y % g != 0 {
                v.push(Violation {
                    kind: "Off-grid object",
                    level,
                    text: format!("{what} ({doc})"),
                    places: vec![Place {
                        doc: doc.to_string(),
                        object: o.id,
                        part: None,
                    }],
                });
            }
        }
    }
    v
}

/// [`check_with`] with the default levels.
pub fn check(nl: &Netlist, sheets: &[(&str, &Sheet)]) -> Vec<Violation> {
    check_with(nl, sheets, &Levels::default())
}

/// The ERC with the project's report levels (a type at level 0 is not reported).
pub fn check_with(nl: &Netlist, sheets: &[(&str, &Sheet)], levels: &Levels) -> Vec<Violation> {
    let mut v = multiple_names_at(nl, true, sheets);
    // Q-402: a net under an active Generic No ERC marker (Suppress All Violations) gets none of the three pin
    // checks below. "Nets with multiple names" and the connection matrix do not look at the marker (UNVERIFIED /
    // see `connection_problems`).
    for n in nl.nets.iter().filter(|n| !n.no_erc) {
        let inputs = n
            .pins
            .iter()
            .filter(|p| p.electrical == Some(PinElectrical::Input))
            .count();
        // MEASURED for hidden power pins (the only kind measured): nothing about its one pin when that is a hidden
        // pin. UNVERIFIED for a hidden pin of another electrical type; it is treated the same.
        let hidden = |p: &crate::PinRef| {
            let sheet = sheets.iter().find(|(doc, _)| *doc == p.sheet);
            let pin = sheet.zip(p.object).and_then(|((_, sh), o)| sh.get(o));
            pin.is_some_and(|o| o.hidden)
        };
        if inputs > 0 && n.pins.len() == 1 && !hidden(&n.pins[0]) {
            v.push(Violation {
                kind: "Nets containing floating input pins",
                level: default_level(10),
                text: format!("{}: pin {}-{}", n.name, n.pins[0].designator, n.pins[0].pin),
                places: pin_places(n, sheets, |_| true),
            });
            v.push(Violation {
                kind: "Unconnected objects in net",
                level: default_level(8),
                text: format!("{}: pin {}-{}", n.name, n.pins[0].designator, n.pins[0].pin),
                places: pin_places(n, sheets, |_| true),
            });
        }
        let driver = n.pins.iter().any(|p| {
            matches!(
                p.electrical,
                Some(
                    PinElectrical::Output
                        | PinElectrical::Io
                        | PinElectrical::OpenCollector
                        | PinElectrical::OpenEmitter
                        | PinElectrical::Power
                        | PinElectrical::HiZ
                )
            )
        }) || n.identifiers.iter().any(|(k, _)| *k == "Power Port");
        if inputs > 0 && !driver {
            v.push(Violation {
                kind: "Nets with no driving source",
                level: default_level(9),
                text: n.name.clone(),
                places: pin_places(n, sheets, |p| p.electrical == Some(PinElectrical::Input)),
            });
        }
    }
    for (name, nets) in crate::same_name::nets_of_one_name(nl) {
        let mut places = Vec::new();
        for n in &nets {
            let names: Vec<&str> = n.identifiers.iter().map(|(_, t)| t.as_str()).collect();
            places.extend(name_places(n, &names, sheets));
        }
        v.push(Violation {
            kind: "Duplicate nets",
            level: 2,
            text: crate::same_name::text(name, &nets),
            places,
        });
    }
    v.extend(nl.placing_notes.iter().map(|(level, note)| Violation {
        kind: "Sheet symbols",
        level: *level as _,
        text: note.clone(),
        places: Vec::new(),
    }));
    v.extend(off_grid(sheets, levels.of(0, default_level(0))));
    // project levels for the net checks (reference kinds 13 / 10 / 9); a level of 0 drops the type
    v.retain_mut(|x| {
        let k = match x.kind {
            "Nets with multiple names" => Some(13),
            "Nets containing floating input pins" => Some(10),
            "Nets with no driving source" => Some(9),
            "Unconnected objects in net" => Some(8),
            _ => None,
        };
        if let Some(k) = k {
            x.level = levels.of(k, x.level);
        }
        x.level > 0
    });
    v
}

/// The project's `[ERC Connection Matrix]` (`L1`..`L17`): rows / columns = Input, IO, Output, Open Collector, Passive,
/// Hi-Z, Open Emitter, Power pin; Input, Output, Bidirectional, Unspecified port; Input, Output, Bidirectional,
/// Unspecified sheet entry; Unconnected. `N` = no report, `W` / `E` / `F` = report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionMatrix(pub Vec<Vec<u8>>);

impl ConnectionMatrix {
    /// `None` when the project has no complete matrix (then the check does not run).
    pub fn from_prjpcb(text: &str) -> Option<ConnectionMatrix> {
        let mut in_sec = false;
        let mut rows = vec![Vec::new(); 17];
        for l in text.lines() {
            let l = l.trim();
            if l.starts_with('[') {
                in_sec = l.eq_ignore_ascii_case("[ERC Connection Matrix]");
                continue;
            }
            if !in_sec {
                continue;
            }
            if let Some((k, v)) = l.split_once('=') {
                if let Some(n) = k.strip_prefix('L').and_then(|n| n.parse::<usize>().ok()) {
                    if (1..=17).contains(&n) {
                        rows[n - 1] = v.trim().bytes().collect();
                    }
                }
            }
        }
        rows.iter()
            .all(|r| r.len() >= 17)
            .then_some(ConnectionMatrix(rows))
    }
    /// Report level of a pair: `W` 1 (warning), `E` 2 (error), `F` 3 (fatal), anything else 0 (no report).
    pub fn level(&self, a: usize, b: usize) -> u8 {
        match self.0[a][b] {
            b'W' => 1,
            b'E' => 2,
            b'F' => 3,
            _ => 0,
        }
    }
}

fn pin_col(e: Option<PinElectrical>) -> usize {
    match e {
        Some(PinElectrical::Input) => 0,
        Some(PinElectrical::Io) => 1,
        Some(PinElectrical::Output) => 2,
        Some(PinElectrical::OpenCollector) => 3,
        Some(PinElectrical::HiZ) => 5,
        Some(PinElectrical::OpenEmitter) => 6,
        Some(PinElectrical::Power) => 7,
        Some(PinElectrical::Passive) | None => 4,
    }
}

/// Port / sheet entry `IOType` (0 unspecified, 1 output, 2 input, 3 bidirectional) → matrix column.
fn io_col(io: &str, entry: bool) -> usize {
    let base = if entry { 12 } else { 8 };
    base + match io {
        "1" => 1,
        "2" => 0,
        "3" => 2,
        _ => 3,
    }
}

/// "Nets with possible connection problems" (R20261103T0407): two connected pins / ports / sheet entries whose
/// electrical types meet a non-`N` cell of the project's connection matrix. Rules measured against the reference's own
/// ERC on two corpus projects (spec = the legacy prototype W14 slice 2, our own code):
/// * pairs are evaluated inside a SHEET-LOCAL net: wire islands, joined on that sheet by net labels of the same text,
///   by ports when the project allows port net names (`AllowPortNetNames=1`: a port joins the net label of its name),
///   and project-wide by power ports of the same text (in Strict Hierarchical scope only on their sheet, Q-390);
/// * one violation per such net, listing every object that takes part in a reported pair;
/// * plus pin–pin pairs of one compiled net that sit in different sheet-local nets (joined through ports / entries) –
///   one violation per compiled net.
///
/// The level of a violation is the highest matrix cell among its reported pairs (W warning, E error, F fatal) – the
/// reference reports a W pair as a warning even where the project's `Type12` level says error.
/// No ERC markers are not honoured (the reference reported those pairs anyway on the corpus).
pub fn connection_problems(
    nl: &Netlist,
    sheets: &[(&str, &Sheet)],
    prj_text: &str,
) -> Vec<Violation> {
    use crate::hidden_pins::same_case;
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use tr_model::sch::SchKind;
    use tr_model::units::Point;
    let Some(m) = ConnectionMatrix::from_prjpcb(prj_text) else {
        return Vec::new();
    };
    let apn = prj_text.lines().any(|l| l.trim() == "AllowPortNetNames=1");
    // keys of the union-find: 0 = wire island, 1 = bare point, 2 = net label text, 3 = power port text
    #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
    enum Key {
        Wire(usize, usize),
        Point(usize, i64, i64),
        Label(usize, String),
        /// The sheet of a local power port; `None` = the port joins every sheet.
        Power(Option<usize>, String),
        /// A net that hidden pins name, in [`same_case`]; the sheet as for a power port.
        Hidden(Option<usize>, String),
    }
    let local_power = crate::stored_hierarchy_mode(prj_text).and_then(crate::Scope::of_stored)
        == Some(crate::Scope::StrictHierarchical);
    let mut par: HashMap<Key, Key> = HashMap::new();
    fn find(par: &mut HashMap<Key, Key>, k: &Key) -> Key {
        let mut k = k.clone();
        par.entry(k.clone()).or_insert_with(|| k.clone());
        loop {
            let p = par[&k].clone();
            if p == k {
                return k;
            }
            let pp = par.entry(p.clone()).or_insert_with(|| p.clone()).clone();
            par.insert(k.clone(), pp.clone());
            k = p;
        }
    }
    fn union(par: &mut HashMap<Key, Key>, a: &Key, b: &Key) {
        let (ra, rb) = (find(par, a), find(par, b));
        if ra != rb {
            par.insert(ra, rb);
        }
    }
    let named_by_hidden_pins: BTreeSet<Key> = sheets
        .iter()
        .enumerate()
        .flat_map(|(si, (_, sh))| {
            let pins = sh.of_kind(SchKind::Pin).filter(|p| p.hidden);
            let nets = pins.filter_map(|p| crate::hidden_pins::net(sh, p));
            nets.map(move |net| Key::Hidden(local_power.then_some(si), same_case(net)))
        })
        .collect();
    // (key, object name, matrix column)
    let mut objs: Vec<(Key, String, usize)> = Vec::new();
    // the sheet object behind `objs[i]` (same index)
    let mut obj_place: Vec<Place> = Vec::new();
    for (si, (doc, sh)) in sheets.iter().enumerate() {
        let segs: Vec<(Point, Point)> = sh
            .live()
            .filter(|o| o.kind == SchKind::Wire && o.points.len() >= 2)
            .flat_map(|o| {
                o.points
                    .windows(2)
                    .map(|w| (w[0], w[1]))
                    .collect::<Vec<_>>()
            })
            .collect();
        // wire islands: segments joined at shared vertices and where a vertex lies on a segment
        let mut isl: Vec<usize> = (0..segs.len()).collect();
        fn f(isl: &mut [usize], mut i: usize) -> usize {
            while isl[i] != i {
                isl[i] = isl[isl[i]];
                i = isl[i];
            }
            i
        }
        for i in 0..segs.len() {
            for pt in [segs[i].0, segs[i].1] {
                for (k, s) in segs.iter().enumerate() {
                    if k != i && crate::on_segment(pt, s.0, s.1) {
                        let (a, b) = (f(&mut isl, i), f(&mut isl, k));
                        isl[a] = b;
                    }
                }
            }
        }
        let raw = |isl: &mut Vec<usize>, p: Point| -> Key {
            match segs.iter().position(|s| crate::on_segment(p, s.0, s.1)) {
                Some(i) => Key::Wire(si, f(isl, i)),
                None => Key::Point(si, p.x, p.y),
            }
        };
        for o in sh.of_kind(SchKind::NetLabel) {
            let k = raw(&mut isl, o.location);
            union(&mut par, &k, &Key::Label(si, o.text.clone()));
        }
        for o in sh.power_ports() {
            let k = raw(&mut isl, o.location);
            let on = local_power.then_some(si);
            union(&mut par, &k, &Key::Power(on, o.text.clone()));
            let hidden = Key::Hidden(on, same_case(&o.text));
            if named_by_hidden_pins.contains(&hidden) {
                union(&mut par, &k, &hidden);
            }
        }
        for c in sh.of_kind(SchKind::Component) {
            let des = sh
                .children(c.id)
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| o.text.clone())
                .unwrap_or_default();
            for p in sh
                .children(c.id)
                .filter(|o| o.kind == SchKind::Pin && sh.child_visible(o))
            {
                // (a KiCad project has no matrix and does not come here)
                let k = match crate::hidden_pins::net(sh, p) {
                    _ if !p.hidden => raw(&mut isl, p.pin_end()),
                    None => continue, // on no net
                    Some(net) => {
                        let net = same_case(net);
                        let key = Key::Hidden(local_power.then_some(si), net.clone());
                        for o in sh.of_kind(SchKind::NetLabel) {
                            if same_case(&o.text) == net {
                                union(&mut par, &key, &Key::Label(si, o.text.clone()));
                            }
                        }
                        key
                    }
                };
                objs.push((k, format!("Pin {des}-{}", p.text), pin_col(p.electrical)));
                obj_place.push(child_place(doc, sh, p.id));
            }
        }
        for o in sh.of_kind(SchKind::Port) {
            let ends = crate::port_points(o);
            let k0 = raw(&mut isl, ends[0]);
            let k1 = raw(&mut isl, ends[1]);
            union(&mut par, &k0, &k1);
            if apn {
                union(&mut par, &k0, &Key::Label(si, o.name.clone()));
            }
            let io = o.props.get("IOType").unwrap_or("0").to_string();
            objs.push((k0, format!("Port {}", o.name), io_col(&io, false)));
            obj_place.push(Place {
                doc: doc.to_string(),
                object: o.id,
                part: None,
            });
        }
        for sym in sh.of_kind(SchKind::SheetSymbol) {
            for e in sh
                .children(sym.id)
                .filter(|o| o.kind == SchKind::SheetEntry)
            {
                let Some(p) = crate::sheet_entry_point(sh, e) else {
                    continue;
                };
                let k = raw(&mut isl, p);
                let io = e.props.get("IOType").unwrap_or("0").to_string();
                objs.push((k, format!("Sheet Entry {}", e.name), io_col(&io, true)));
                obj_place.push(child_place(doc, sh, e.id));
            }
        }
    }
    let mut groups: BTreeMap<Key, Vec<(String, usize)>> = BTreeMap::new();
    let mut group_of: HashMap<String, (Key, usize)> = HashMap::new();
    let mut first_key: Vec<Key> = Vec::new();
    // (group, object name) → the sheet objects with that name in the group
    let mut places_of: HashMap<(Key, String), Vec<Place>> = HashMap::new();
    for ((k, n, t), place) in objs.iter().zip(&obj_place) {
        let r = find(&mut par, k);
        if !groups.contains_key(&r) {
            first_key.push(r.clone());
        }
        groups.entry(r.clone()).or_default().push((n.clone(), *t));
        places_of
            .entry((r.clone(), n.clone()))
            .or_default()
            .push(place.clone());
        if n.starts_with("Pin ") {
            group_of.insert(n.clone(), (r, *t));
        }
    }
    let mut out = Vec::new();
    let mut seen: BTreeSet<Vec<String>> = BTreeSet::new();
    // RefEDA oracle (R20261106T1809, standing refout of 3 corpus projects): per object group the conflicts among pins
    // and ports form one violation, and conflicts that involve a sheet entry are reported apart (one corpus project: a
    // pin touching a port and a sheet entry gives two violations "Pin | Port" and "Pin | Sheet Entry"; another keeps
    // one violation of 29 pins / ports on one net)
    let class = |n: &str| u8::from(n.starts_with("Sheet Entry "));
    for r in &first_key {
        let ob = &groups[r];
        for pass in 0..2u8 {
            let mut inv: BTreeSet<String> = BTreeSet::new();
            let mut level = 0;
            for i in 0..ob.len() {
                for j in i + 1..ob.len() {
                    let entry = class(&ob[i].0) == 1 || class(&ob[j].0) == 1;
                    if entry != (pass == 1) {
                        continue;
                    }
                    let l = m.level(ob[i].1, ob[j].1);
                    if l > 0 {
                        level = level.max(l);
                        inv.insert(ob[i].0.clone());
                        inv.insert(ob[j].0.clone());
                    }
                }
            }
            let inv: Vec<String> = inv.into_iter().collect();
            if !inv.is_empty() && seen.insert(inv.clone()) {
                let places = inv
                    .iter()
                    .flat_map(|n| places_of.get(&(r.clone(), n.clone())).cloned())
                    .flatten()
                    .collect();
                out.push(Violation {
                    kind: "Nets with possible connection problems",
                    level,
                    text: inv.join(", "),
                    places,
                });
            }
        }
    }
    for n in &nl.nets {
        let pins: Vec<(String, Key, usize)> = n
            .pins
            .iter()
            .filter_map(|p| {
                let nm = format!("Pin {}-{}", p.designator, p.pin);
                group_of.get(&nm).map(|(k, t)| (nm, k.clone(), *t))
            })
            .collect();
        let mut inv: BTreeSet<String> = BTreeSet::new();
        let mut level = 0;
        for i in 0..pins.len() {
            for j in i + 1..pins.len() {
                let l = m.level(pins[i].2, pins[j].2);
                if pins[i].1 != pins[j].1 && l > 0 {
                    level = level.max(l);
                    inv.insert(pins[i].0.clone());
                    inv.insert(pins[j].0.clone());
                }
            }
        }
        let inv: Vec<String> = inv.into_iter().collect();
        if !inv.is_empty() && seen.insert(inv.clone()) {
            let places = inv
                .iter()
                .filter_map(|nm| {
                    let (k, _) = group_of.get(nm)?;
                    places_of.get(&(k.clone(), nm.clone())).cloned()
                })
                .flatten()
                .collect();
            out.push(Violation {
                kind: "Nets with possible connection problems",
                level,
                text: format!("{} (net {})", inv.join(", "), n.name),
                places,
            });
        }
    }
    out
}

/// "Nets with multiple names": more than one distinct name among the net's naming identifiers (net labels, power
/// ports, off sheet connectors and – when `ports` – ports; sheet entries never). RefEDA oracle (R20261106T1809,
/// standing refout of 3 corpus projects): with the project option `AllowPortNetNames=0` ports do not take part – one
/// project 2 violations (two different net labels on one net) where counting ports gave 16 (child-sheet port vs parent label, chained channel
/// ports); a project with `AllowPortNetNames=1` 11 incl. port-only conflicts of sibling sheets.
pub fn multiple_names(nl: &Netlist, ports: bool) -> Vec<Violation> {
    multiple_names_at(nl, ports, &[])
}

/// [`multiple_names`] with the places of the naming objects on `sheets`.
pub fn multiple_names_at(nl: &Netlist, ports: bool, sheets: &[(&str, &Sheet)]) -> Vec<Violation> {
    let mut v = Vec::new();
    for n in &nl.nets {
        let mut names: Vec<&str> = n
            .identifiers
            .iter()
            .filter(|(k, t)| *k != "Sheet Entry" && (ports || *k != "Port") && !t.is_empty())
            .map(|(_, t)| t.as_str())
            .collect();
        names.sort();
        names.dedup();
        if names.len() > 1 {
            v.push(Violation {
                kind: "Nets with multiple names",
                level: default_level(13),
                text: format!("{}: {}", n.name, names.join(", ")),
                places: if sheets.is_empty() {
                    Vec::new()
                } else {
                    name_places(n, &names, sheets)
                },
            });
        }
    }
    v
}

/// The whole on-demand ERC of a project: [`check_with`] with the project's levels plus the connection matrix check.
/// Objects under an active Compile Mask are not checked (Q-092).
pub fn check_project(nl: &Netlist, sheets: &[(&str, &Sheet)], prj_text: &str) -> Vec<Violation> {
    let copies: Vec<Option<Sheet>> = sheets.iter().map(|(_, s)| crate::mask::masked(s)).collect();
    let sheets: Vec<(&str, &Sheet)> = sheets
        .iter()
        .zip(&copies)
        .map(|((d, s), c)| (*d, c.as_ref().unwrap_or(s)))
        .collect();
    let sheets = &sheets[..];
    let levels = Levels::from_prjpcb(prj_text);
    let mut v = check_with(nl, sheets, &levels);
    // ports name nets only with AllowPortNetNames=1 – otherwise they do not count as a second name either
    if !prj_text.lines().any(|l| l.trim() == "AllowPortNetNames=1") {
        let kind = "Nets with multiple names";
        let at = v.iter().position(|x| x.kind == kind).unwrap_or(0);
        v.retain(|x| x.kind != kind);
        let at = at.min(v.len());
        v.splice(at..at, multiple_names_at(nl, false, sheets));
    }
    // the matrix cells give each finding's level; the project's Type12 = 0 switches the kind off
    if levels.of(11, default_level(11)) > 0 {
        v.extend(connection_problems(nl, sheets, prj_text));
    }
    v
}
