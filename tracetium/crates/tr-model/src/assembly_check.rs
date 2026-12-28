//! The check of a multi-board assembly and its system nets. Nothing here reads a file,
//! changes the assembly or is stored: [`check`] takes the [`Assembly`] and what each of its boards says NOW
//! ([`BoardFacts`], or the reason the board was not read) and each of its harness files ([`Harnesses`]) and returns
//! the findings and the system nets.
//!
//! * A connector reference is looked up on its board the way a reload does ([`crate::assembly_link::resolve`]:
//!   source key first, then designator).
//! * A **system net** is a set of board nets joined through the pin maps of the `Direct` connections and the
//!   wires of the harnesses (pin 3 of a harness connector is pin 3 of the connector it is plugged into). Its members
//!   read `MB1:GND`; its name is the first member in alphabetical order.
//! * The findings are listed by kind in the order of [`FindingKind`], inside a kind by the names of the rows they
//!   point at.
//!
//! A board file carries no mark that says "this net is a power net". The finding [`FindingKind::PowerNetsJoined`]
//! therefore reports a system net that holds two different **named** nets of one board, where named means: not a
//! name the tools generate for a net the user left unnamed ([`is_generated_net_name`]).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::assembly::{pin_order, Assembly, ConnectionKind};
use crate::assembly_link::{board_components, resolve, BoardComponent};
use crate::assembly_mate::{seats, Seat};
use crate::board::Board;
use crate::harness::{self, Harness};
use crate::our_id::OurId;
use crate::units::Coord;

/// Per harness entry of the assembly: its harness file as read now, or the reason it was not read.
pub type Harnesses = BTreeMap<OurId, Result<Harness, String>>;

/// What the check needs from one board document, as read now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoardFacts {
    /// The placed components in designator order.
    pub components: Vec<BoardComponent>,
    /// (designator, pin) → the names of the nets of that pin's pads, each once, sorted.
    pin_nets: BTreeMap<(String, String), Vec<String>>,
    /// Where the components are, by designator, and how thick the board is ([`crate::assembly_mate`]).
    seats: BTreeMap<String, Seat>,
    thickness: Coord,
}

impl BoardFacts {
    /// From parts: `nets` lists (designator, pin, net name); an empty net name is left out, a repeated line counts
    /// once.
    pub fn new<'a>(
        components: Vec<BoardComponent>,
        nets: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> BoardFacts {
        let mut pin_nets: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for (designator, pin, net) in nets {
            if net.is_empty() {
                continue;
            }
            let list = pin_nets
                .entry((designator.to_string(), pin.to_string()))
                .or_default();
            if !list.iter().any(|n| n == net) {
                list.push(net.to_string());
            }
        }
        for list in pin_nets.values_mut() {
            list.sort();
        }
        BoardFacts {
            components,
            pin_nets,
            ..BoardFacts::default()
        }
    }

    /// From a board that was read: its components ([`board_components`]) and the nets of their named pads.
    pub fn from_board(board: &Board) -> BoardFacts {
        let names: BTreeMap<_, &str> = board
            .components()
            .iter()
            .map(|c| (c.id, c.designator.as_str()))
            .collect();
        let mut nets: Vec<(&str, &str, &str)> = Vec::new();
        for pad in board.pads().iter() {
            let Some(designator) = pad.component.and_then(|c| names.get(&c)) else {
                continue;
            };
            if let Some(net) = board.net_name(pad.net) {
                nets.push((designator, pad.name.as_str(), net));
            }
        }
        let (thickness, seats) = seats(board);
        BoardFacts {
            thickness,
            seats,
            ..BoardFacts::new(board_components(board), nets)
        }
    }

    /// The same facts with the places of the components (a board that is not read from a file: tests).
    pub fn with_seats(mut self, thickness: Coord, seats: BTreeMap<String, Seat>) -> BoardFacts {
        (self.thickness, self.seats) = (thickness, seats);
        self
    }

    /// Where the component `designator` is; `None` when it is not there or its designator is used twice.
    pub fn seat(&self, designator: &str) -> Option<&Seat> {
        self.seats.get(designator)
    }

    /// The thickness of the board.
    pub fn thickness(&self) -> Coord {
        self.thickness
    }

    /// The nets of pin `pin` of the component `designator`; empty when the pin has no net or is not there.
    pub fn nets(&self, designator: &str, pin: &str) -> &[String] {
        self.pin_nets
            .get(&(designator.to_string(), pin.to_string()))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// A net name the tools give a net the user left unnamed: `Net<designator>_<pin>` (`NetC1_1`, as `.PcbDoc` files
/// hold it) and `Net-(…)` / `unconnected-(…)` (as `.kicad_pcb` files hold it). Every other name counts as named.
pub fn is_generated_net_name(name: &str) -> bool {
    if name.starts_with("Net-(") || name.starts_with("unconnected-(") {
        return true;
    }
    let Some(rest) = name.strip_prefix("Net") else {
        return false;
    };
    let Some((designator, pin)) = rest.rsplit_once('_') else {
        return false;
    };
    let alnum = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric());
    alnum(designator)
        && alnum(pin)
        && designator.as_bytes()[0].is_ascii_alphabetic()
        && designator.as_bytes()[designator.len() - 1].is_ascii_digit()
}

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    /// The lower-case word shown with a finding.
    pub fn text(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

/// The kinds of findings, in the order [`check`] lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FindingKind {
    /// A board entry whose board could not be read.
    MissingBoard,
    /// A connector reference that matches no component of its (read) board.
    UnresolvedConnector,
    /// Two connector references mean the same component of one board entry.
    DuplicateReference,
    /// A connector reference is an end of two or more `Direct` connections and harnesses.
    ConnectorInSeveralConnections,
    /// The two connectors of a `Direct` connection have different numbers of pins.
    PinCountDiffers,
    /// A pair of a pin map, or a wire of a harness, needs a pin the connector does not have.
    MappedPinMissing,
    /// One pin is in two or more pairs of a pin map.
    PinInSeveralPairs,
    /// The two pins of a pair, or the two ends of a wire, are on nets with different names (names may differ per board: information only).
    NetNamesDiffer,
    /// A system net holds two different named nets of one board.
    PowerNetsJoined,
    /// A harness whose file could not be read.
    MissingHarness,
    /// The entry of a harness names a connector the harness file does not have (any more).
    HarnessEndGone,
    /// A connector of a harness that has wires is not plugged into a connector.
    HarnessEndOpen,
}

impl FindingKind {
    /// Every kind, in listing order.
    pub const ALL: [FindingKind; 12] = [
        FindingKind::MissingBoard,
        FindingKind::UnresolvedConnector,
        FindingKind::DuplicateReference,
        FindingKind::ConnectorInSeveralConnections,
        FindingKind::PinCountDiffers,
        FindingKind::MappedPinMissing,
        FindingKind::PinInSeveralPairs,
        FindingKind::NetNamesDiffer,
        FindingKind::PowerNetsJoined,
        FindingKind::MissingHarness,
        FindingKind::HarnessEndGone,
        FindingKind::HarnessEndOpen,
    ];

    /// How serious a finding of this kind is.
    pub fn severity(self) -> Severity {
        match self {
            FindingKind::PinCountDiffers | FindingKind::HarnessEndOpen => Severity::Warning,
            FindingKind::NetNamesDiffer => Severity::Info,
            _ => Severity::Error,
        }
    }

    /// A fixed lower-case word for the kind (machine-readable output).
    pub fn key(self) -> &'static str {
        match self {
            FindingKind::MissingBoard => "missing_board",
            FindingKind::UnresolvedConnector => "unresolved_connector",
            FindingKind::DuplicateReference => "duplicate_reference",
            FindingKind::ConnectorInSeveralConnections => "connector_in_several_connections",
            FindingKind::PinCountDiffers => "pin_count_differs",
            FindingKind::MappedPinMissing => "mapped_pin_missing",
            FindingKind::PinInSeveralPairs => "pin_in_several_pairs",
            FindingKind::NetNamesDiffer => "net_names_differ",
            FindingKind::PowerNetsJoined => "power_nets_joined",
            FindingKind::MissingHarness => "missing_harness",
            FindingKind::HarnessEndGone => "harness_end_gone",
            FindingKind::HarnessEndOpen => "harness_end_open",
        }
    }
}

/// The row a finding points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A board entry.
    Board(OurId),
    /// A connector reference.
    Connector(OurId),
    /// A connection.
    Connection(OurId),
    /// One pair (pin of A, pin of B) of a connection's pin map.
    Pair {
        connection: OurId,
        a: String,
        b: String,
    },
    /// The system net of that name.
    SystemNet(String),
    /// A harness of the assembly.
    Harness(OurId),
    /// One wire of a harness.
    Wire { harness: OurId, wire: OurId },
}

/// One line of the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: FindingKind,
    pub severity: Severity,
    /// The line for the Messages panel.
    pub text: String,
    /// The row the line selects.
    pub target: Target,
}

/// Board nets joined through the assembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemNet {
    /// The first member in alphabetical order.
    pub name: String,
    /// `MB1:GND`, … sorted without case, then bytewise.
    pub members: Vec<String>,
}

/// What [`check`] returns.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// By kind in the order of [`FindingKind`], inside a kind by the rows' names.
    pub findings: Vec<Finding>,
    /// In alphabetical order of their names.
    pub system_nets: Vec<SystemNet>,
}

impl Report {
    /// The findings of one kind.
    pub fn of(&self, kind: FindingKind) -> Vec<&Finding> {
        self.findings.iter().filter(|f| f.kind == kind).collect()
    }
}

fn alphabetical(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// `A`, `A and B`, `A, B and C`.
fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

/// One connector reference as the check sees it.
struct End<'a> {
    /// `MB1:J1` with the stored designator – the row the tables show.
    name: String,
    board: OurId,
    board_name: &'a str,
    /// The board as read, when it was read AND the reference matches a component of it.
    found: Option<(&'a BoardFacts, String)>,
    /// The component's pins as read now when found, else the stored pins.
    pins: Vec<String>,
}

impl End<'_> {
    fn nets(&self, pin: &str) -> &[String] {
        match &self.found {
            Some((facts, designator)) => facts.nets(designator, pin),
            None => &[],
        }
    }
}

/// Union-find over the nodes (board entry, net name).
#[derive(Default)]
struct Classes {
    index: BTreeMap<(OurId, String), usize>,
    nodes: Vec<(OurId, String)>,
    parent: Vec<usize>,
}

impl Classes {
    fn node(&mut self, board: OurId, net: &str) -> usize {
        let key = (board, net.to_string());
        if let Some(i) = self.index.get(&key) {
            return *i;
        }
        let i = self.nodes.len();
        self.index.insert(key.clone(), i);
        self.nodes.push(key);
        self.parent.push(i);
        i
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.root(a), self.root(b));
        if ra != rb {
            // the smaller index stays the root, so the result does not depend on the order of the joins
            let (low, high) = (ra.min(rb), ra.max(rb));
            self.parent[high] = low;
        }
    }
}

/// Checks `assembly` against its boards as read now. `boards` holds, per board entry, the facts of its board or
/// the reason it was not read; an entry that is absent counts as `board not read`. `harnesses` holds the same per
/// harness entry.
pub fn check(
    assembly: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    harnesses: &Harnesses,
) -> Report {
    let mut by_kind: BTreeMap<FindingKind, Vec<(String, Finding)>> = BTreeMap::new();
    let mut add = |kind: FindingKind, sort: String, text: String, target: Target| {
        by_kind.entry(kind).or_default().push((
            sort,
            Finding {
                kind,
                severity: kind.severity(),
                text,
                target,
            },
        ));
    };

    // boards
    let not_read = Err("board not read".to_string());
    let mut ends: BTreeMap<OurId, End> = BTreeMap::new();
    for entry in assembly.boards() {
        let facts = boards.get(&entry.id()).unwrap_or(&not_read);
        let own: Vec<_> = assembly
            .connectors()
            .filter(|c| c.board() == entry.id())
            .collect();
        match facts {
            Err(reason) => {
                add(
                    FindingKind::MissingBoard,
                    entry.designator.clone(),
                    format!("{}: {reason}", entry.designator),
                    Target::Board(entry.id()),
                );
                for c in own {
                    ends.insert(
                        c.id(),
                        End {
                            name: format!("{}:{}", entry.designator, c.designator),
                            board: entry.id(),
                            board_name: &entry.designator,
                            found: None,
                            pins: c.pins().to_vec(),
                        },
                    );
                }
            }
            Ok(facts) => {
                let resolved = resolve(&entry.designator, own.iter().copied(), &facts.components);
                // (designator, key) of the component now → the references that mean it
                let mut same: BTreeMap<(String, Option<String>), Vec<OurId>> = BTreeMap::new();
                for (c, r) in own.iter().zip(resolved) {
                    let name = format!("{}:{}", entry.designator, c.designator);
                    let found = r.is_resolved();
                    if found {
                        let component = facts
                            .components
                            .iter()
                            .find(|x| x.designator == r.state.designator)
                            .map(|x| x.source_key.clone())
                            .unwrap_or_default();
                        same.entry((r.state.designator.clone(), component))
                            .or_default()
                            .push(c.id());
                    } else {
                        add(
                            FindingKind::UnresolvedConnector,
                            name.clone(),
                            format!("{name} is not on the board any more"),
                            Target::Connector(c.id()),
                        );
                    }
                    ends.insert(
                        c.id(),
                        End {
                            name,
                            board: entry.id(),
                            board_name: &entry.designator,
                            found: found.then(|| (facts, r.state.designator.clone())),
                            pins: if found {
                                r.state.pins
                            } else {
                                c.pins().to_vec()
                            },
                        },
                    );
                }
                for ((designator, _), list) in same {
                    if list.len() > 1 {
                        let name = format!("{}:{designator}", entry.designator);
                        add(
                            FindingKind::DuplicateReference,
                            name.clone(),
                            format!("{name} is referenced {} times", list.len()),
                            Target::Connector(list[0]),
                        );
                    }
                }
            }
        }
    }

    // connections
    let mut uses: BTreeMap<OurId, usize> = BTreeMap::new();
    let mut classes = Classes::default();
    for cnx in assembly.connections() {
        if cnx.kind() != ConnectionKind::Direct {
            continue;
        }
        let Some(b_id) = cnx.b() else { continue };
        let (Some(a), Some(b)) = (ends.get(&cnx.a()), ends.get(&b_id)) else {
            continue;
        };
        *uses.entry(cnx.a()).or_default() += 1;
        *uses.entry(b_id).or_default() += 1;
        let name = format!("{} – {}", a.name, b.name);
        if a.pins.len() != b.pins.len() {
            add(
                FindingKind::PinCountDiffers,
                name.clone(),
                format!(
                    "{name}: pin count differs (A {} / B {})",
                    a.pins.len(),
                    b.pins.len()
                ),
                Target::Connection(cnx.id()),
            );
        }
        let mut count_a: BTreeMap<&str, usize> = BTreeMap::new();
        let mut count_b: BTreeMap<&str, usize> = BTreeMap::new();
        for (i, (pa, pb)) in cnx.pin_map().iter().enumerate() {
            *count_a.entry(pa.as_str()).or_default() += 1;
            *count_b.entry(pb.as_str()).or_default() += 1;
            let pair = || Target::Pair {
                connection: cnx.id(),
                a: pa.clone(),
                b: pb.clone(),
            };
            let sort = |side: u8| format!("{name}\u{0}{i:09}{side}");
            for (side, end, pin) in [(0, a, pa), (1, b, pb)] {
                if !end.pins.contains(pin) {
                    add(
                        FindingKind::MappedPinMissing,
                        sort(side),
                        format!("{name}: pair {pa}-{pb}: {} has no pin {pin}", end.name),
                        pair(),
                    );
                }
            }
            let (nets_a, nets_b) = (a.nets(pa), b.nets(pb));
            if !nets_a.is_empty() && !nets_b.is_empty() && nets_a != nets_b {
                add(
                    FindingKind::NetNamesDiffer,
                    sort(0),
                    format!(
                        "{name}: pair {pa}-{pb}: net names differ ({} / {})",
                        nets_a.join(", "),
                        nets_b.join(", ")
                    ),
                    pair(),
                );
            }
            let mut first: Option<usize> = None;
            for (end, nets) in [(a, nets_a), (b, nets_b)] {
                for net in nets {
                    let node = classes.node(end.board, net);
                    match first {
                        Some(f) => classes.join(f, node),
                        None => first = Some(node),
                    }
                }
            }
        }
        for (side, end, counts) in [(0u8, a, &count_a), (1, b, &count_b)] {
            let mut pins: Vec<(&str, usize)> = counts
                .iter()
                .filter(|(_, n)| **n > 1)
                .map(|(p, n)| (*p, *n))
                .collect();
            pins.sort_by(|x, y| pin_order(x.0, y.0));
            for (k, (pin, n)) in pins.into_iter().enumerate() {
                add(
                    FindingKind::PinInSeveralPairs,
                    format!("{name}\u{0}{side}{k:09}"),
                    format!("{name}: pin {pin} of {} is in {n} pairs", end.name),
                    Target::Connection(cnx.id()),
                );
            }
        }
    }

    // a cable ends at a mechanical part as at a connector of a board, only without nets
    for part in assembly.parts() {
        for c in &part.connectors {
            ends.insert(
                c.id(),
                End {
                    name: format!("{}:{}", part.designator, c.designator),
                    board: part.id(),
                    board_name: &part.designator,
                    found: None,
                    pins: c.pins().to_vec(),
                },
            );
        }
    }

    // harnesses: a wire joins two pins as a pair of a pin map does; wires that meet in one pin of the harness join
    // whatever they lead to, also when that pin is not plugged in
    let mut cables: BTreeMap<OurId, Vec<&str>> = BTreeMap::new();
    for entry in assembly.harnesses() {
        let name = entry.designator.as_str();
        for connector in entry.ends().values() {
            cables.entry(*connector).or_default().push(name);
        }
        let harness = match harnesses.get(&entry.id()) {
            Some(Ok(h)) => h,
            other => {
                let why = match other {
                    Some(Err(why)) => why.as_str(),
                    _ => "harness not read",
                };
                add(
                    FindingKind::MissingHarness,
                    name.to_string(),
                    format!("{name}: {why}"),
                    Target::Harness(entry.id()),
                );
                continue;
            }
        };
        let names: BTreeMap<OurId, &str> = harness
            .connectors
            .iter()
            .map(|c| (c.id, c.designator.as_str()))
            .collect();
        let gone = entry.ends().iter();
        for (_, connector) in gone.filter(|(e, _)| !names.contains_key(e)) {
            add(
                FindingKind::HarnessEndGone,
                name.to_string(),
                format!(
                    "{name}: the end plugged into {} is not in the harness any more",
                    ends.get(connector).map_or("?", |e| e.name.as_str())
                ),
                Target::Harness(entry.id()),
            );
        }
        let wired: BTreeSet<OurId> = harness
            .wires
            .iter()
            .flat_map(|w| w.ends().map(|e| e.connector))
            .collect();
        for c in &harness.connectors {
            if !entry.ends().contains_key(&c.id) && wired.contains(&c.id) {
                add(
                    FindingKind::HarnessEndOpen,
                    format!("{name}:{}", c.designator),
                    format!("{name}: {} is not plugged into a connector", c.designator),
                    Target::Harness(entry.id()),
                );
            }
        }
        // the first system net node of every pin of the harness, joined along the wires
        let mut pins = Classes::default();
        let mut on_pin: Vec<(usize, usize)> = Vec::new();
        for (i, w) in harness.wires_in_order().into_iter().enumerate() {
            let target = Target::Wire {
                harness: entry.id(),
                wire: w.id,
            };
            let label = |e: &harness::End| match e.pin() {
                Some(e) => format!(
                    "{}.{}",
                    names.get(&e.connector).copied().unwrap_or("?"),
                    e.pin
                ),
                None => "free end".to_string(),
            };
            let wire = format!("{name}: wire {} – {}", label(&w.from), label(&w.to));
            let mut nets: Vec<&[String]> = Vec::new();
            let mut last: Option<usize> = None;
            for (side, e) in w.ends().enumerate() {
                let pin = pins.node(e.connector, &e.pin);
                if let Some(other) = last.replace(pin) {
                    pins.join(other, pin);
                }
                let Some(end) = entry.ends().get(&e.connector).and_then(|c| ends.get(c)) else {
                    continue;
                };
                if !end.pins.contains(&e.pin) {
                    add(
                        FindingKind::MappedPinMissing,
                        format!("{name}\u{0}{i:09}{side}"),
                        format!("{wire}: {} has no pin {}", end.name, e.pin),
                        target.clone(),
                    );
                }
                nets.push(end.nets(&e.pin));
                for net in end.nets(&e.pin) {
                    on_pin.push((pin, classes.node(end.board, net)));
                }
            }
            if let [a, b] = nets[..] {
                if !a.is_empty() && !b.is_empty() && a != b {
                    add(
                        FindingKind::NetNamesDiffer,
                        format!("{name}\u{0}{i:09}0"),
                        format!(
                            "{wire}: net names differ ({} / {})",
                            a.join(", "),
                            b.join(", ")
                        ),
                        target,
                    );
                }
            }
        }
        let mut first: BTreeMap<usize, usize> = BTreeMap::new();
        for (pin, node) in on_pin {
            let one = *first.entry(pins.root(pin)).or_insert(node);
            classes.join(one, node);
        }
    }
    for names in cables.values_mut() {
        names.sort_by(|a, b| pin_order(a, b));
    }
    let used: BTreeSet<OurId> = uses.keys().chain(cables.keys()).copied().collect();
    for id in used {
        let direct = uses.get(&id).copied().unwrap_or_default();
        let cables = cables.get(&id).map(Vec::as_slice).unwrap_or_default();
        if direct + cables.len() < 2 {
            continue;
        }
        let name = &ends[&id].name;
        let by = match (direct, cables) {
            (n, []) => format!("{n} direct connections"),
            (0, _) => format!("the harnesses {}", listed(cables)),
            (n, _) => format!(
                "{n} direct connection{} and the harness{} {}",
                if n == 1 { "" } else { "s" },
                if cables.len() == 1 { "" } else { "es" },
                listed(cables)
            ),
        };
        add(
            FindingKind::ConnectorInSeveralConnections,
            name.clone(),
            format!("{name} is used by {by}"),
            Target::Connector(id),
        );
    }

    // system nets
    let board_names: BTreeMap<OurId, &str> =
        ends.values().map(|e| (e.board, e.board_name)).collect();
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..classes.nodes.len() {
        let root = classes.root(i);
        groups.entry(root).or_default().push(i);
    }
    let mut system_nets = Vec::new();
    for members in groups.values() {
        let mut texts: Vec<String> = members
            .iter()
            .map(|i| {
                let (board, net) = &classes.nodes[*i];
                format!("{}:{net}", board_names[board])
            })
            .collect();
        texts.sort_by(|a, b| alphabetical(a, b));
        let name = texts[0].clone();
        let mut named: BTreeMap<OurId, BTreeSet<&str>> = BTreeMap::new();
        for i in members {
            let (board, net) = &classes.nodes[*i];
            if !is_generated_net_name(net) {
                named.entry(*board).or_default().insert(net);
            }
        }
        for (board, nets) in named {
            if nets.len() > 1 {
                let mut list: Vec<&str> = nets.into_iter().collect();
                list.sort_by(|a, b| alphabetical(a, b));
                let board_name = board_names[&board];
                add(
                    FindingKind::PowerNetsJoined,
                    format!("{name}\u{0}{board_name}"),
                    format!("system net {name} joins {} of {board_name}", listed(&list)),
                    Target::SystemNet(name.clone()),
                );
            }
        }
        system_nets.push(SystemNet {
            name,
            members: texts,
        });
    }
    system_nets.sort_by(|a, b| alphabetical(&a.name, &b.name));

    let mut findings = Vec::new();
    for (_, mut list) in by_kind {
        list.sort_by(|a, b| pin_order(&a.0, &b.0).then_with(|| a.1.text.cmp(&b.1.text)));
        findings.extend(list.into_iter().map(|(_, f)| f));
    }
    Report {
        findings,
        system_nets,
    }
}

/// The system nets alone (the list View › System Nets shows).
pub fn system_nets(
    assembly: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    harnesses: &Harnesses,
) -> Vec<SystemNet> {
    check(assembly, boards, harnesses).system_nets
}

/// What a system net runs through in the assembly (the block view highlights it).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reach {
    /// Connector references with at least one pin on a member net of the system net.
    pub connectors: BTreeSet<OurId>,
    /// `Direct` connections with at least one pair whose pin is on a member net.
    pub connections: BTreeSet<OurId>,
    /// Wires with a plugged end on a member net: (harness entry, wire).
    pub wires: BTreeSet<(OurId, OurId)>,
}

/// The connector references and connections system net `net` reaches, from the boards as read now. A connector is
/// looked up on its board the way [`check`] does; one that is not found, or whose board was not read, is not
/// reached (its pins have no nets).
pub fn system_net_reach(
    assembly: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    harnesses: &Harnesses,
    net: &SystemNet,
) -> Reach {
    let members: BTreeSet<&str> = net.members.iter().map(String::as_str).collect();
    // connector reference → (facts of its board, board designator, component designator, pins as read)
    let mut found: BTreeMap<OurId, (&BoardFacts, &str, String, Vec<String>)> = BTreeMap::new();
    for entry in assembly.boards() {
        let Some(Ok(facts)) = boards.get(&entry.id()) else {
            continue;
        };
        let own: Vec<_> = assembly
            .connectors()
            .filter(|c| c.board() == entry.id())
            .collect();
        let resolved = resolve(&entry.designator, own.iter().copied(), &facts.components);
        for (c, r) in own.iter().zip(resolved) {
            if r.is_resolved() {
                found.insert(
                    c.id(),
                    (
                        facts,
                        entry.designator.as_str(),
                        r.state.designator.clone(),
                        r.state.pins,
                    ),
                );
            }
        }
    }
    let on_net = |connector: OurId, pin: &str| {
        found
            .get(&connector)
            .is_some_and(|(facts, board, designator, _)| {
                facts
                    .nets(designator, pin)
                    .iter()
                    .any(|n| members.contains(format!("{board}:{n}").as_str()))
            })
    };
    let mut reach = Reach::default();
    for (id, (.., pins)) in &found {
        if pins.iter().any(|p| on_net(*id, p)) {
            reach.connectors.insert(*id);
        }
    }
    for cnx in assembly.connections() {
        let Some(b) = cnx.b() else {
            continue;
        };
        if cnx.kind() == ConnectionKind::Direct
            && cnx
                .pin_map()
                .iter()
                .any(|(pa, pb)| on_net(cnx.a(), pa) || on_net(b, pb))
        {
            reach.connections.insert(cnx.id());
        }
    }
    for entry in assembly.harnesses() {
        let Some(Ok(harness)) = harnesses.get(&entry.id()) else {
            continue;
        };
        for w in &harness.wires {
            let mut plugged = w
                .ends()
                .filter_map(|e| Some((entry.ends().get(&e.connector)?, e.pin.as_str())));
            if plugged.any(|(c, pin)| on_net(*c, pin)) {
                reach.wires.insert((entry.id(), w.id));
            }
        }
    }
    reach
}

/// Which findings of a report mark which block and port of the block view: the numbers are indexes into
/// [`Report::findings`], in the report's order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marks {
    /// Per board entry: the findings about the entry itself.
    pub boards: BTreeMap<OurId, Vec<usize>>,
    /// Per connector reference: the findings about it, about a connection it is an end of (or a pair of that
    /// connection), and about a system net that runs through such a connection.
    pub connectors: BTreeMap<OurId, Vec<usize>>,
}

impl Marks {
    /// The worst severity among the findings `list` names (`None`: the list is empty).
    pub fn worst(findings: &[Finding], list: &[usize]) -> Option<Severity> {
        list.iter()
            .filter_map(|i| findings.get(*i))
            .map(|f| f.severity)
            .min()
    }
}

/// The marks of `report` on the blocks and ports of `assembly`. Rows that are not in the assembly get no mark.
pub fn marks(
    assembly: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    harnesses: &Harnesses,
    report: &Report,
) -> Marks {
    let mut marks = Marks::default();
    let ends = |connection: OurId| -> Vec<OurId> {
        assembly
            .connection(connection)
            .map(|c| std::iter::once(c.a()).chain(c.b()).collect())
            .unwrap_or_default()
    };
    let wire_ends = |entry: OurId, wire: OurId| -> Vec<OurId> {
        let (Some(entry), Some(Ok(h))) = (assembly.harness(entry), harnesses.get(&entry)) else {
            return Vec::new();
        };
        h.wires
            .iter()
            .filter(|w| w.id == wire)
            .flat_map(|w| w.ends())
            .filter_map(|e| entry.ends().get(&e.connector).copied())
            .collect()
    };
    for (i, f) in report.findings.iter().enumerate() {
        let ports: Vec<OurId> = match &f.target {
            Target::Board(id) => {
                if assembly.board(*id).is_some() {
                    marks.boards.entry(*id).or_default().push(i);
                }
                Vec::new()
            }
            Target::Connector(id) => vec![*id],
            Target::Connection(id) => ends(*id),
            Target::Pair { connection, .. } => ends(*connection),
            Target::SystemNet(name) => report
                .system_nets
                .iter()
                .find(|n| &n.name == name)
                .map(|n| {
                    let reach = system_net_reach(assembly, boards, harnesses, n);
                    let wires = reach.wires.into_iter();
                    reach
                        .connections
                        .into_iter()
                        .flat_map(ends)
                        .chain(wires.flat_map(|(h, w)| wire_ends(h, w)))
                        .collect()
                })
                .unwrap_or_default(),
            Target::Harness(id) => assembly
                .harness(*id)
                .map(|h| h.ends().values().copied().collect())
                .unwrap_or_default(),
            Target::Wire { harness, wire } => wire_ends(*harness, *wire),
        };
        for p in ports {
            if assembly.connector(p).is_some() {
                let list = marks.connectors.entry(p).or_default();
                if !list.contains(&i) {
                    list.push(i);
                }
            }
        }
    }
    marks
}
