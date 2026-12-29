//! What an object of a schematic is on the board, and back (QUEUE Q-233): parts and components, pins and pads, nets
//! and board nets. Pure data for Cross Probe and Cross Select Mode – no selection, no view.
//!
//! The components are matched exactly like Update PCB and the comparison match them ([`crate::sync::component_pairs`]),
//! so a probe never disagrees with them. Nets are matched by name.
//!
//! One sheet object may stand for several things of the design: a sheet placed twice gives every part two components
//! and every wire two nets. All lookups therefore return lists.
//!
//! Licence: MIT OR Apache-2.0.

use crate::{bus_elements, bus_groups, on_line, port_points, sheet_entry_point, sync, Netlist};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::{Board, ComponentId, NetId, PadId, Point};

/// One connected object of one sheet placement: a wire, junction, net label, port, power port, pin, bus line or bus
/// entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetLink {
    pub doc: String,
    pub object: SchId,
    /// Name of its net – none for an object that connects nothing. A bus line or bus entry: the nets of the members
    /// that have a net label on its sheet (in a KiCad project of all members), in the order of the bus name.
    pub nets: Vec<String>,
    /// The nets of `nets` in the same order as numbers of this compilation: two objects are on one net exactly when
    /// they share a number. Names do not tell that, separate nets can have one name ([`crate::nets_of_one_name`]).
    pub net_ids: Vec<usize>,
    /// The piece of connected wiring the object is part of, as a number of this compilation of the same kind as
    /// `net_ids` – also when that wiring has no net name (wires that reach no pin and carry no identifier). None for a
    /// pin that touches nothing and for a bus.
    pub island: Option<usize>,
    /// A pin: its component, as an index in [`Netlist::components`]. Not the designator: two components can get the
    /// same one from the board-level designators.
    pub component: Option<usize>,
    /// A pin: the pads it feeds (the footprint model's pin map, else the pad of its own name).
    pub pads: Vec<String>,
    /// A bus line or a bus entry.
    pub bus: bool,
}

/// An object of a sheet document.
pub type SheetObject = (String, SchId);

/// The counterparts of the sheets' objects on one board, both ways. Made by [`CrossMap::build`]; it describes the
/// design and the board it was built from and has to be built again when either changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrossMap {
    parts: HashMap<ComponentId, Vec<SheetObject>>,
    components: HashMap<SheetObject, Vec<ComponentId>>,
    pads: HashMap<SheetObject, Vec<PadId>>,
    pins: HashMap<PadId, Vec<SheetObject>>,
    nets: HashMap<SheetObject, Vec<String>>,
    objects: HashMap<String, Vec<SheetObject>>,
    board_nets: HashMap<String, NetId>,
    warnings: Vec<String>,
}

/// Append `v` to the list of `k` unless it is there.
fn put<K: std::hash::Hash + Eq, V: PartialEq>(m: &mut HashMap<K, Vec<V>>, k: K, v: V) {
    let list = m.entry(k).or_default();
    if !list.contains(&v) {
        list.push(v);
    }
}

fn list<'a, K: std::hash::Hash + Eq, V>(m: &'a HashMap<K, Vec<V>>, k: &K) -> &'a [V] {
    m.get(k).map(Vec::as_slice).unwrap_or_default()
}

impl CrossMap {
    /// The counterparts between the compiled design and `board`.
    pub fn build(design: &Netlist, board: &Board) -> CrossMap {
        let mut m = CrossMap {
            warnings: design.damaged.clone(),
            ..Default::default()
        };
        let mut component_of: HashMap<usize, ComponentId> = HashMap::new();
        for (id, i) in sync::component_pairs(design, board) {
            let c = &design.components[i];
            component_of.insert(i, id);
            for o in &c.objects {
                put(&mut m.parts, id, o.clone());
                put(&mut m.components, o.clone(), id);
            }
        }
        // several pads of a component may have one name
        let mut pads_named: HashMap<(ComponentId, &str), Vec<PadId>> = HashMap::new();
        for p in board.pads().iter() {
            if let Some(c) = p.component {
                pads_named.entry((c, &p.name)).or_default().push(p.id);
            }
        }
        // a net has as many objects as a sheet has wires: a set tells repeats apart, not a search of the list
        let mut seen: HashSet<(&str, &str, SchId)> = HashSet::new();
        for l in &design.links {
            let o = (l.doc.clone(), l.object);
            for n in &l.nets {
                put(&mut m.nets, o.clone(), n.clone());
                if !l.bus && seen.insert((n, &l.doc, l.object)) {
                    m.objects.entry(n.clone()).or_default().push(o.clone());
                }
            }
            let Some(c) = l.component.and_then(|i| component_of.get(&i)) else {
                continue;
            };
            for pad in &l.pads {
                for id in pads_named.get(&(*c, pad.as_str())).into_iter().flatten() {
                    put(&mut m.pads, o.clone(), *id);
                    put(&mut m.pins, *id, o.clone());
                }
            }
        }
        for n in board.nets().iter() {
            m.board_nets.entry(n.name.clone()).or_insert(n.id);
        }
        m
    }

    /// Why the mapping is not complete: connections of a damaged sheet that could not be made, one sentence each.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The part objects behind a board component: every part of a multi-part component, on every sheet.
    pub fn parts_of_component(&self, c: ComponentId) -> &[SheetObject] {
        list(&self.parts, &c)
    }

    /// The board components a part object stands for (several on a sheet that is placed more than once).
    pub fn components_of_part(&self, doc: &str, part: SchId) -> &[ComponentId] {
        list(&self.components, &(doc.to_string(), part))
    }

    /// The pads a pin object feeds.
    pub fn pads_of_pin(&self, doc: &str, pin: SchId) -> &[PadId] {
        list(&self.pads, &(doc.to_string(), pin))
    }

    /// The pin objects that feed a pad.
    pub fn pins_of_pad(&self, pad: PadId) -> &[SheetObject] {
        list(&self.pins, &pad)
    }

    /// The net named `name` on the board.
    pub fn board_net(&self, name: &str) -> Option<NetId> {
        self.board_nets.get(name).copied()
    }

    /// The nets a sheet object is part of – one, several for a bus and on a sheet that is placed more than once, none
    /// for an object that connects nothing.
    pub fn nets_of_object(&self, doc: &str, object: SchId) -> &[String] {
        list(&self.nets, &(doc.to_string(), object))
    }

    /// The wires, junctions, net labels, ports, power ports and pins of a net on the sheets (no buses: they carry other
    /// nets too).
    pub fn objects_of_net(&self, name: &str) -> &[SheetObject] {
        self.objects
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}

/// The members of the buses that the bus entries at `touches` lead to.
pub(crate) fn entry_members(sh: &Sheet, touches: impl Fn(Point) -> bool) -> HashSet<String> {
    let at = |e: &SchObject| touches(e.location) || e.corner.is_some_and(&touches);
    let here: HashSet<SchId> = sh
        .of_kind(SchKind::BusEntry)
        .filter(|e| at(e))
        .map(|e| e.id)
        .collect();
    if here.is_empty() {
        return HashSet::new();
    }
    buses(sh)
        .into_iter()
        .filter(|(id, _)| here.contains(id))
        .flat_map(|(_, members)| members.to_vec())
        .collect()
}

/// The bus lines and bus entries of a sheet with the member names that the net labels, ports and sheet entries on the
/// bus give it, as drawn (the lines of one bus share the list). A bus without a name has no members.
pub(crate) fn buses(sh: &Sheet) -> Vec<(SchId, Rc<Vec<String>>)> {
    let lines: Vec<&SchObject> = sh
        .of_kind(SchKind::Bus)
        .filter(|o| o.points.len() >= 2)
        .collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let group = bus_groups(&lines);
    let at = |p: Point| lines.iter().position(|b| on_line(b, p)).map(|i| group[i]);
    let mut members: HashMap<usize, Rc<Vec<String>>> = HashMap::new();
    let mut seen: HashSet<(usize, String)> = HashSet::new();
    let mut name = |p: Point, text: &str| {
        if let (Some(e), Some(g)) = (bus_elements(text), at(p)) {
            let list = Rc::make_mut(members.entry(g).or_default());
            list.extend(e.into_iter().filter(|m| seen.insert((g, m.clone()))));
        }
    };
    for o in sh.of_kind(SchKind::NetLabel) {
        name(o.location, &o.text);
    }
    for o in sh.of_kind(SchKind::Port) {
        for p in port_points(o) {
            name(p, &o.name);
        }
    }
    for o in sh.of_kind(SchKind::SheetEntry) {
        if let Some(p) = sheet_entry_point(sh, o) {
            name(p, &o.name);
        }
    }
    let of = |g: Option<usize>| g.and_then(|g| members.get(&g)).cloned().unwrap_or_default();
    let mut out: Vec<(SchId, Rc<Vec<String>>)> = lines
        .iter()
        .zip(&group)
        .map(|(o, g)| (o.id, of(Some(*g))))
        .collect();
    for e in sh.of_kind(SchKind::BusEntry) {
        let end = at(e.location).or_else(|| e.corner.and_then(at));
        out.push((e.id, of(end)));
    }
    out
}
