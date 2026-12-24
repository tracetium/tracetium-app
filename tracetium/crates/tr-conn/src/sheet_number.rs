//! Append Sheet Numbers to Local Nets (QUEUE Q-390, `AppendSheetNumberToLocalNets`): a net named by a net label gets
//! the number of the label's sheet, `LOC` → `LOC_20`. MEASURED: the number is the sheet parameter `SheetNumber` as
//! text (`2A` too); no number when it is empty or `*`, on a sheet placed in channels (its names have the channel; Flat
//! and Global scope have no channels), with a power port on the net, and with a port on the net on the label's own
//! sheet.
//!
//! An element of a bus has none, either (MEASURED), when a net label on a bus line has it in its range (on the label's
//! own sheet, in Global scope on any sheet), or when a bus entry connects the net to a bus line that leads to a port or
//! sheet entry with such a range. A port or sheet entry alone, without the bus line or the bus entry, does not take the
//! number away. Of `D[0..1],E[0..1]` only the first part counts, a range with a step counts for nothing, and upper and
//! lower case are the same.
//!
//! The number goes before the ending `_P` / `_N` in upper or lower case (`USB_P` → `USB_20_P`, with a pair directive or
//! without), so the halves of a pair stay a pair; after every other name (`USB+` → `USB+_20`, `A_DP` → `A_DP_20`;
//! MEASURED). Not measured: endings the project adds for its pairs.
//!
//! In Global scope one label on several sheets makes one net. Which sheet's number the reference tool takes there was
//! not found out; here it is the first sheet of the project.

use crate::{bus_elements, bus_groups, on_line, port_points, sheet_entry_point, Dsu, Scope};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// The number to append on `sheet`, if it has one.
fn number(sheet: &Sheet) -> Option<String> {
    let p = sheet
        .live()
        .find(|o| {
            o.kind == SchKind::Parameter
                && o.owner.is_none()
                && o.name.eq_ignore_ascii_case("SheetNumber")
        })?
        .text
        .trim();
    (!p.is_empty() && p != "*").then(|| p.to_string())
}

/// `name` with the sheet `number`.
pub(crate) fn with_number(name: &str, number: &str) -> String {
    let split = name.len().saturating_sub(2);
    match name.get(split..) {
        Some(end @ ("_P" | "_N" | "_p" | "_n")) => format!("{}_{number}{end}", &name[..split]),
        _ => format!("{name}_{number}"),
    }
}

/// The elements that take the number away when `text` names a bus, in lower case.
fn elements(text: &str) -> Vec<String> {
    let first = text.split(',').next().unwrap_or_default();
    bus_elements(&first.trim().to_lowercase()).unwrap_or_default()
}

/// The bus lines of a sheet, each with the number of its bus.
struct Buses<'a>(Vec<(&'a SchObject, usize)>);

impl<'a> Buses<'a> {
    fn new(sheet: &'a Sheet) -> Self {
        let lines: Vec<&SchObject> = sheet
            .of_kind(SchKind::Bus)
            .filter(|b| b.points.len() >= 2)
            .collect();
        let groups = bus_groups(&lines);
        Buses(lines.into_iter().zip(groups).collect())
    }

    fn at(&self, p: Point) -> Option<usize> {
        let mut lines = self.0.iter();
        lines.find(|(b, _)| on_line(b, p)).map(|(_, group)| *group)
    }
}

/// The elements of the net labels on the bus lines of `sheet`.
fn labelled(sheet: &Sheet) -> HashSet<String> {
    let buses = Buses::new(sheet);
    sheet
        .of_kind(SchKind::NetLabel)
        .filter(|l| buses.at(l.location).is_some())
        .flat_map(|l| elements(&l.text))
        .collect()
}

/// The bus entries on a bus line that leads to a port or sheet entry: the end away from the line, and the elements
/// of the port or sheet entry.
pub(crate) fn taps(sheet: &Sheet) -> Vec<(Point, Rc<HashSet<String>>)> {
    let buses = Buses::new(sheet);
    let ports = sheet
        .of_kind(SchKind::Port)
        .flat_map(|o| port_points(o).map(|p| (p, o)));
    let entries = sheet
        .of_kind(SchKind::SheetEntry)
        .filter_map(|o| Some((sheet_entry_point(sheet, o)?, o)));
    let mut named: HashMap<usize, HashSet<String>> = HashMap::new();
    for (p, o) in ports.chain(entries) {
        if let Some(bus) = buses.at(p) {
            named.entry(bus).or_default().extend(elements(&o.name));
        }
    }
    let named: HashMap<usize, Rc<HashSet<String>>> = named
        .into_iter()
        .map(|(bus, e)| (bus, Rc::new(e)))
        .collect();
    let tap = |e: &SchObject| {
        let corner = e.corner?;
        let (bus, end) = match buses.at(e.location) {
            Some(bus) => (bus, corner),
            None => (buses.at(corner)?, e.location),
        };
        Some((end, named.get(&bus)?.clone()))
    };
    sheet.of_kind(SchKind::BusEntry).filter_map(tap).collect()
}

/// The labels and ports of the placed sheets.
#[derive(Default)]
pub(crate) struct Numbers {
    /// Node of a label → (placed sheet, number, text of the label in lower case).
    labels: HashMap<usize, (usize, String, String)>,
    /// (node of a port, placed sheet)
    ports: Vec<(usize, usize)>,
    /// (node a bus entry ends on, placed sheet, elements of its bus)
    taps: Vec<(usize, usize, Rc<HashSet<String>>)>,
    /// Placed sheet → the elements of the net labels on its bus lines.
    buses: HashMap<usize, HashSet<String>>,
    /// Net labels hold in the whole project (Global scope).
    global: bool,
}

impl Numbers {
    pub fn new(scope: Scope) -> Self {
        Numbers {
            global: scope == Scope::Global,
            ..Default::default()
        }
    }

    /// The placed sheet `inst`, not one of several channels of a hierarchical scope: its net labels as (node, text).
    pub fn sheet<'a>(
        &mut self,
        inst: usize,
        sheet: &Sheet,
        labels: impl Iterator<Item = (usize, &'a str)>,
    ) {
        self.buses.insert(inst, labelled(sheet));
        let Some(number) = number(sheet) else {
            return;
        };
        self.labels
            .extend(labels.map(|(n, text)| (n, (inst, number.clone(), text.to_lowercase()))));
    }

    pub fn port(&mut self, node: usize, inst: usize) {
        self.ports.push((node, inst));
    }

    pub fn tap(&mut self, node: usize, inst: usize, elements: Rc<HashSet<String>>) {
        self.taps.push((node, inst, elements));
    }

    /// The number for a net that the label at `node` names, unless a port of the same sheet or a bus with that element
    /// is on it.
    pub fn of(&self, node: usize, d: &mut Dsu) -> Option<&str> {
        let (inst, number, text) = self.labels.get(&node)?;
        let net = d.find(node);
        let on_bus =
            |(i, e): (&usize, &HashSet<String>)| (self.global || i == inst) && e.contains(text);
        if self.buses.iter().any(on_bus) {
            return None;
        }
        let mut on_net = |n: usize, i: usize| i == *inst && d.find(n) == net;
        let port = self.ports.iter().any(|(p, i)| on_net(*p, *i));
        let tapped =
            |(n, i, e): &(usize, usize, Rc<HashSet<String>>)| e.contains(text) && on_net(*n, *i);
        (!port && !self.taps.iter().any(tapped)).then_some(number.as_str())
    }
}
