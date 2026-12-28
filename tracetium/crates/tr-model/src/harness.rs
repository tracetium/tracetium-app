//! The harness document: ONE cable harness in a file of our own (`.TrHar`, text form in [`crate::harness_file`]),
//! with its own connectors and wires. It knows nothing about boards: an assembly refers to the file and says which
//! connector of the harness plugs into which connector of a board, so one harness can be used in several assemblies.
//!
//! An empty text and the number 0 mean "not given", as in the harness library ([`crate::harness_lib`]).
//!
//! Invariants ([`Harness::validate`], also run by the reader and before every write):
//! * IDs are unique and of the right kind; the harness has a name; connector designators are given and unique;
//! * the pins of a connector are given and unique, kept in the order the user gave (the order of the cavities);
//! * a wire has at least one end on a connector; an end names a connector of this harness and one of its pins; the
//!   two ends of a wire are different pins. Several wires on one pin are allowed (a double crimp);
//! * areas, diameters and lengths are within [`MAX_AREA`], [`MAX_DIAMETER`] and [`MAX_LENGTH`]; texts hold no control characters.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::assembly::pin_order;
use crate::harness_lib::{check_kind, fail};
use crate::our_id::{self, IdKind, IdSource, OurId};
use crate::units::{Coord, UNITS_PER_MM};

pub use crate::harness_lib::HlibError as HarnessError;

/// The largest cross-section of a wire: 1000 mm², in µm².
pub const MAX_AREA: i64 = 1_000_000_000;
/// The largest outer diameter of a wire: 1 m.
pub const MAX_DIAMETER: Coord = 1_000 * UNITS_PER_MM;
/// The largest length of a wire: 1 km.
pub const MAX_LENGTH: Coord = 1_000_000 * UNITS_PER_MM;

/// One pin of one connector of the harness.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WireEnd {
    pub connector: OurId,
    pub pin: String,
}

/// An order number and its maker; both empty = not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    pub mpn: String,
    pub maker: String,
}

/// Where a wire ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Pin(WireEnd),
    /// Not on a connector: a stripped or tinned end, or one with a part on it (a ring terminal, a ferrule).
    /// [`Wire::note`] says what it goes to.
    Free(Part),
}

impl End {
    /// The end on `pin` of `connector`.
    pub fn at(connector: OurId, pin: &str) -> End {
        End::Pin(WireEnd {
            connector,
            pin: pin.to_string(),
        })
    }

    /// The pin it is on; `None` for a free end.
    pub fn pin(&self) -> Option<&WireEnd> {
        match self {
            End::Pin(end) => Some(end),
            End::Free(_) => None,
        }
    }
}

/// One cavity of a connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cavity {
    /// The pin number.
    pub number: String,
    /// The crimp contact in it.
    pub contact: Part,
}

/// A connector of the harness: the cable-side part that plugs into a connector of a board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessConnector {
    pub id: OurId,
    /// User text, unique in the harness, e.g. `P1`.
    pub designator: String,
    /// Order number and maker of the housing.
    pub mpn: String,
    pub maker: String,
    /// The cavities, in the user's order.
    pub pins: Vec<Cavity>,
    pub note: String,
}

/// A wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub id: OurId,
    pub from: End,
    pub to: End,
    /// What runs through the wire, as the wire list shows it. The nets of the boards are not read from it.
    pub signal: String,
    /// The colour of the insulation as the user names it, e.g. `red` or `white/blue`.
    pub colour: String,
    /// Cross-section of the conductor in µm² (0.35 mm² = 350 000).
    pub area: i64,
    /// Outer diameter with the insulation; 0 = not given.
    pub diameter: Coord,
    /// The wire itself.
    pub part: Part,
    /// Length of this wire; 0 = the length of the harness.
    pub length: Coord,
    pub note: String,
}

/// A harness document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Harness {
    pub id: OurId,
    pub name: String,
    /// Length of every wire that has none of its own.
    pub length: Coord,
    pub note: String,
    pub connectors: Vec<HarnessConnector>,
    pub wires: Vec<Wire>,
}

impl HarnessConnector {
    pub fn new(ids: &mut dyn IdSource, designator: &str, pins: &[&str]) -> HarnessConnector {
        HarnessConnector {
            id: our_id::mint(IdKind::HarnessConnector, ids),
            designator: designator.to_string(),
            mpn: String::new(),
            maker: String::new(),
            pins: pins
                .iter()
                .map(|p| Cavity {
                    number: (*p).to_string(),
                    contact: Part::default(),
                })
                .collect(),
            note: String::new(),
        }
    }

    pub fn has_pin(&self, number: &str) -> bool {
        self.pins.iter().any(|p| p.number == number)
    }
}

impl Wire {
    pub fn new(ids: &mut dyn IdSource, from: End, to: End) -> Wire {
        Wire {
            id: our_id::mint(IdKind::Wire, ids),
            from,
            to,
            signal: String::new(),
            colour: String::new(),
            area: 0,
            diameter: 0,
            part: Part::default(),
            length: 0,
            note: String::new(),
        }
    }

    /// The ends that are on a connector.
    pub fn ends(&self) -> impl Iterator<Item = &WireEnd> {
        self.from.pin().into_iter().chain(self.to.pin())
    }
}

impl Harness {
    /// An empty harness with a freshly minted ID.
    pub fn new(name: &str, ids: &mut dyn IdSource) -> Harness {
        Harness {
            id: our_id::mint(IdKind::Harness, ids),
            name: name.to_string(),
            length: 0,
            note: String::new(),
            connectors: Vec::new(),
            wires: Vec::new(),
        }
    }

    /// A cable with the connectors `P1` and `P2` that carry the pins of two board connectors, and one wire for each
    /// pair of `pin_map` (pin of P1, pin of P2). An empty or repeated pin number is left out, as is a pair that
    /// names a pin its connector does not have.
    pub fn between(
        name: &str,
        ids: &mut dyn IdSource,
        pins: [&[&str]; 2],
        pin_map: &[(&str, &str)],
    ) -> Harness {
        let mut h = Harness::new(name, ids);
        let pins = pins.map(|list| {
            let mut seen = BTreeSet::new();
            let mut usable = Vec::new();
            for pin in list {
                if given("", pin).is_ok() && seen.insert(*pin) {
                    usable.push(*pin);
                }
            }
            usable
        });
        let p1 = HarnessConnector::new(ids, "P1", &pins[0]);
        let p2 = HarnessConnector::new(ids, "P2", &pins[1]);
        for (a, b) in pin_map {
            if pins[0].contains(a) && pins[1].contains(b) {
                let wire = Wire::new(ids, End::at(p1.id, a), End::at(p2.id, b));
                h.wires.push(wire);
            }
        }
        h.connectors = vec![p1, p2];
        h
    }

    pub fn connector(&self, id: OurId) -> Option<&HarnessConnector> {
        self.connectors.iter().find(|c| c.id == id)
    }

    /// The length of `wire`: its own, else the length of the harness; `None` when neither is given.
    pub fn wire_length(&self, wire: &Wire) -> Option<Coord> {
        [wire.length, self.length].into_iter().find(|l| *l > 0)
    }

    /// `P1.3` of a wire end; a free end is `None`.
    pub fn end_text(&self, end: &End) -> Option<String> {
        let end = end.pin()?;
        let c = self.connector(end.connector)?;
        Some(format!("{}.{}", c.designator, end.pin))
    }

    /// The wires in the order a wire list shows them: by the connector and the pin of the first end, then of the
    /// second one; free ends last.
    pub fn wires_in_order(&self) -> Vec<&Wire> {
        let names: BTreeMap<OurId, (&str, BTreeMap<&str, usize>)> = self
            .connectors
            .iter()
            .map(|c| {
                let pins = c.pins.iter().enumerate();
                (
                    c.id,
                    (
                        c.designator.as_str(),
                        pins.map(|(i, p)| (p.number.as_str(), i)).collect(),
                    ),
                )
            })
            .collect();
        let by_end = |a: Option<&WireEnd>, b: Option<&WireEnd>| match (a, b) {
            (Some(a), Some(b)) => {
                let key = |e: &WireEnd| {
                    names
                        .get(&e.connector)
                        .map(|(d, pins)| (*d, pins.get(e.pin.as_str()).copied()))
                };
                match (key(a), key(b)) {
                    (Some((da, pa)), Some((db, pb))) => pin_order(da, db).then(pa.cmp(&pb)),
                    (x, y) => y.is_some().cmp(&x.is_some()),
                }
            }
            (a, b) => match (a.is_some(), b.is_some()) {
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                _ => Ordering::Equal,
            },
        };
        let mut out: Vec<&Wire> = self.wires.iter().collect();
        out.sort_by(|a, b| {
            by_end(a.from.pin(), b.from.pin())
                .then_with(|| by_end(a.to.pin(), b.to.pin()))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Puts the connectors and the wires in ID order – the order of the file. Pins keep the user's order.
    pub fn normalize(&mut self) {
        self.connectors.sort_by_key(|c| c.id);
        self.wires.sort_by_key(|w| w.id);
    }

    /// Checks every invariant (module text). The first problem is returned; its path indexes the lists in their
    /// current order.
    pub fn validate(&self) -> Result<(), HarnessError> {
        check_kind("id", self.id, IdKind::Harness)?;
        given("name", &self.name)?;
        plain("note", &self.note)?;
        in_range("length", self.length, MAX_LENGTH)?;

        let mut ids: BTreeSet<OurId> = BTreeSet::new();
        let mut names: BTreeSet<&str> = BTreeSet::new();
        let mut pins: BTreeMap<OurId, BTreeSet<&str>> = BTreeMap::new();
        for (i, c) in self.connectors.iter().enumerate() {
            let path = format!("connectors[{i}]");
            check_kind(&format!("{path}.id"), c.id, IdKind::HarnessConnector)?;
            once(&path, c.id, &mut ids)?;
            given(&format!("{path}.designator"), &c.designator)?;
            if !names.insert(&c.designator) {
                return Err(fail(
                    format!("{path}.designator"),
                    format!("the designator \"{}\" is used twice", c.designator),
                ));
            }
            for (key, text) in [("mpn", &c.mpn), ("maker", &c.maker), ("note", &c.note)] {
                plain(&format!("{path}.{key}"), text)?;
            }
            let own = pins.entry(c.id).or_default();
            for (k, pin) in c.pins.iter().enumerate() {
                let path = format!("{path}.pins[{k}]");
                given(&format!("{path}.number"), &pin.number)?;
                if !own.insert(&pin.number) {
                    return Err(fail(
                        format!("{path}.number"),
                        format!("the pin \"{}\" is listed twice", pin.number),
                    ));
                }
                plain(&format!("{path}.contact"), &pin.contact.mpn)?;
                plain(&format!("{path}.contact_maker"), &pin.contact.maker)?;
            }
        }
        for (i, w) in self.wires.iter().enumerate() {
            let path = format!("wires[{i}]");
            check_kind(&format!("{path}.id"), w.id, IdKind::Wire)?;
            once(&path, w.id, &mut ids)?;
            for (key, end) in [("from", &w.from), ("to", &w.to)] {
                let end = match end {
                    End::Pin(end) => end,
                    End::Free(part) => {
                        plain(&format!("{path}.{key}.mpn"), &part.mpn)?;
                        plain(&format!("{path}.{key}.maker"), &part.maker)?;
                        continue;
                    }
                };
                let Some(own) = pins.get(&end.connector) else {
                    return Err(fail(
                        format!("{path}.{key}"),
                        format!("the connector {} is not in the harness", end.connector),
                    ));
                };
                if !own.contains(end.pin.as_str()) {
                    return Err(fail(
                        format!("{path}.{key}"),
                        format!("the connector has no pin \"{}\"", end.pin),
                    ));
                }
            }
            if w.ends().next().is_none() {
                return Err(fail(path, "both ends of the wire are free"));
            }
            if w.from == w.to {
                return Err(fail(
                    format!("{path}.to"),
                    "both ends of the wire are on the same pin",
                ));
            }
            for (key, text) in [
                ("signal", &w.signal),
                ("colour", &w.colour),
                ("mpn", &w.part.mpn),
                ("maker", &w.part.maker),
                ("note", &w.note),
            ] {
                plain(&format!("{path}.{key}"), text)?;
            }
            in_range(&format!("{path}.area"), w.area, MAX_AREA)?;
            in_range(&format!("{path}.diameter"), w.diameter, MAX_DIAMETER)?;
            in_range(&format!("{path}.length"), w.length, MAX_LENGTH)?;
        }
        Ok(())
    }
}

fn once(path: &str, id: OurId, ids: &mut BTreeSet<OurId>) -> Result<(), HarnessError> {
    if ids.insert(id) {
        return Ok(());
    }
    Err(fail(
        format!("{path}.id"),
        format!("the ID {id} is used twice"),
    ))
}

fn plain(path: &str, text: &str) -> Result<(), HarnessError> {
    if text.chars().any(char::is_control) {
        return Err(fail(path, "the text holds a control character"));
    }
    Ok(())
}

fn given(path: &str, text: &str) -> Result<(), HarnessError> {
    if text.trim().is_empty() {
        return Err(fail(path, "the text is empty"));
    }
    plain(path, text)
}

fn in_range(path: &str, value: i64, max: i64) -> Result<(), HarnessError> {
    if (0..=max).contains(&value) {
        return Ok(());
    }
    Err(fail(
        path,
        format!("the number {value} is outside 0 to {max}"),
    ))
}
