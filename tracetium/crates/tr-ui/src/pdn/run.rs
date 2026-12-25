//! The calculation behind `Run Analysis` (docs/pdn-ui.md, section 3.5): from a snapshot of the board and the setup to
//! an [`Analysis`], without the window. It runs on a worker thread; nothing is written.
//!
//! Nets and devices go into the problem under the names the user knows, so that every sentence of the solver can be
//! shown as it is.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tr_conn::Netlist;
use tr_model::{Board, NetId, ObjectId, PadId};
use tr_pdn::{
    Assumption, DcProblem, DcResult, Device, DeviceId, LayerIndex, NetKey, PdnError, PinRef,
};
use tr_pdn_extract::{ExtractOptions, Extractor, Finding, Plating};
use tr_pdn_tree::settings::{Copper, Detail, Limits, NetRole, PowerDevice, PowerNetwork};
use tr_pdn_tree::{edit, problem};

/// Model units per metre.
pub const UNITS_PER_M: f64 = tr_model::units::UNITS_PER_MM as f64 * 1e3;

/// What the calculation is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Copper,
    /// The solver divides the copper and solves in one step.
    Solve,
    Tables,
    /// The impedance: planes, vias and capacitors of the board.
    Planes,
    Frequencies,
    Proposal,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Copper => "Copper",
            Stage::Solve => "Mesh and Solve",
            Stage::Tables => "Tables",
            Stage::Planes => "Planes and Capacitors",
            Stage::Frequencies => "Frequencies",
            Stage::Proposal => "Capacitor Proposal",
        }
    }
}

/// The way out of an error, offered as a button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WayOut {
    /// Select these pins on the board.
    ShowGap(Vec<PinRef>),
    /// Calculate again with coarse detail.
    Coarse,
}

/// Why there is no result, in the user's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub text: String,
    pub way: Option<WayOut>,
}

impl RunError {
    fn plain(text: impl Into<String>) -> RunError {
        RunError {
            text: text.into(),
            way: None,
        }
    }
}

/// Everything of the setup and the design, except the board itself, that a result depends on. Two equal ones on equal
/// boards give the same result.
#[derive(Debug, Clone, PartialEq)]
pub struct Inputs {
    /// The analysed nets of the board, by the name they have in the problem.
    nets: BTreeMap<NetKey, NetId>,
    devices: Vec<Device>,
    /// Pads of the devices on an analysed net that carry no current ([`left_out`]).
    left_out: Vec<Assumption>,
    limits: Limits,
    copper: Copper,
    pub detail: Detail,
}

impl Inputs {
    pub fn new(doc: &PowerNetwork, netlist: &Netlist, board: &Board) -> Result<Inputs, RunError> {
        let mut nets = BTreeMap::new();
        for n in doc.nets.iter().filter(|n| n.role != NetRole::NotPower) {
            let Some(found) = board.nets().iter().find(|b| b.name == n.net) else {
                return Err(RunError::plain(format!("The board has no net {}", n.net)));
            };
            nets.insert(NetKey(n.net.clone()), found.id);
        }
        let mut devices = problem::devices(doc, netlist, &|n| Some(NetKey(n.net.clone())))
            .map_err(|e| in_words(&e, &[]))?;
        name_devices(doc, netlist, &mut devices);
        Ok(Inputs {
            left_out: left_out(&nets, &devices, netlist, board),
            nets,
            devices,
            limits: doc.limits,
            copper: doc.copper,
            detail: doc.detail,
        })
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// The copper temperature is the program's, not the user's.
    pub fn temperature_assumed(&self) -> bool {
        self.copper.temperature_mc.is_none()
    }
}

/// The pads of the devices that lie on an analysed net and take no part of the current: the schematic, which gives the
/// pins of a device, has theirs elsewhere, or the pad has no name and so belongs to no pin.
fn left_out(
    nets: &BTreeMap<NetKey, NetId>,
    devices: &[Device],
    netlist: &Netlist,
    board: &Board,
) -> Vec<Assumption> {
    let terminals = devices.iter().flat_map(|d| d.kind.terminals());
    let parts: BTreeSet<&str> = terminals
        .flat_map(|t| t.pins.iter().map(|p| p.component.as_str()))
        .collect();
    let mut drawn = BTreeMap::new();
    for n in &netlist.nets {
        for p in n.pins.iter().filter(|p| parts.contains(&*p.designator)) {
            drawn.insert((p.designator.as_str(), p.pin.as_str()), n.name.as_str());
        }
    }
    let names: BTreeMap<NetId, &str> = nets.iter().map(|(k, id)| (*id, k.0.as_str())).collect();
    let (mut differ, mut unnamed) = (BTreeSet::new(), BTreeSet::new());
    for pad in board.pads().iter() {
        let part = pad.component.and_then(|c| board.component(c));
        let net = pad.net.and_then(|n| names.get(&n));
        let (Some(part), Some(net)) = (part, net) else {
            continue;
        };
        if !parts.contains(part.designator.as_str()) {
            continue;
        }
        if pad.name.is_empty() {
            unnamed.insert(format!(
                "{net}: a pad of {} has no name; it belongs to no pin and carries no current here",
                part.designator
            ));
            continue;
        }
        let there = match drawn.get(&(part.designator.as_str(), pad.name.as_str())) {
            Some(n) if n == net => continue,
            Some(n) => format!("on {n}"),
            None => "on no net".into(),
        };
        differ.insert(format!(
            "{}.{} is on {net} on the board and {there} in the schematic; it carries no current here",
            part.designator, pad.name
        ));
    }
    let as_code = |code| move |text| Assumption::new(code, text);
    let differ = differ.into_iter();
    let unnamed = unnamed.into_iter();
    differ
        .map(as_code(tr_pdn_report::SCHEMATIC_DIFFERS))
        .chain(unnamed.map(as_code(tr_pdn_report::COPPER_NOTE)))
        .collect()
}

/// Gives every device the designator the user knows: `U1`, `U1 pin 3` for a current per pin, with the net where a
/// component stands for several devices.
fn name_devices(doc: &PowerNetwork, netlist: &Netlist, devices: &mut [Device]) {
    let mut names = BTreeMap::new();
    let designator = |d: &PowerDevice| {
        let now = edit::component(netlist, &d.component).map(|c| c.designator.clone());
        now.unwrap_or_else(|| d.component.designator.clone())
    };
    for d in &doc.devices {
        let own = designator(d);
        let several = doc.devices.iter().filter(|o| designator(o) == own).count() > 1;
        let net = d.kind.terminals().first().and_then(|(_, t)| doc.net(t.net));
        let name = match net.filter(|_| several) {
            Some(n) => format!("{own} ({})", n.net),
            None => own,
        };
        names.insert(d.id.to_string(), name);
    }
    let mut taken = BTreeSet::new();
    for d in devices {
        let (id, pin) = match d.id.0.split_once('/') {
            Some((id, pin)) => (id, Some(pin)),
            None => (d.id.0.as_str(), None),
        };
        let mut name = names.get(id).cloned().unwrap_or_else(|| id.to_string());
        if let Some(pin) = pin {
            name = format!("{name} pin {pin}");
        }
        let first = name.clone();
        let mut n = 2;
        while !taken.insert(name.clone()) {
            name = format!("{first} #{n}");
            n += 1;
        }
        d.id = DeviceId(name);
    }
}

/// A finished calculation.
#[derive(Debug)]
pub struct Analysis {
    /// The snapshot it was made from.
    pub board: Arc<Board>,
    pub inputs: Inputs,
    pub problem: DcProblem,
    /// The solver's result, with what the extraction assumed and noticed added.
    pub result: DcResult,
    /// Names of the copper layers, by index.
    pub layers: Vec<String>,
    pub tables: super::tables::Tables,
}

impl Analysis {
    pub fn layer(&self, l: LayerIndex) -> &str {
        let name = usize::try_from(l.0).ok().and_then(|i| self.layers.get(i));
        name.map_or("?", String::as_str)
    }
}

/// Names of the copper layers from the top.
fn layer_names(b: &Board) -> Vec<String> {
    let entries = b.stackup().entries.iter();
    let copper = entries.filter_map(|e| match e {
        tr_model::StackEntry::Copper { name, .. } => Some(name.clone()),
        _ => None,
    });
    copper.collect()
}

/// Calculates. `None`: cancelled. The solver itself does not stop half-way: a cancel during [`Stage::Solve`] drops its
/// result when it is done.
pub fn analyse(
    board: Arc<Board>,
    inputs: Inputs,
    cancel: &AtomicBool,
    stage: &dyn Fn(Stage),
) -> Option<Result<Analysis, RunError>> {
    let stopped = || cancel.load(Ordering::Relaxed);
    stage(Stage::Copper);
    let (problem, notes) = match copper(&board, &inputs, &stopped)? {
        Ok(p) => p,
        Err(e) => return Some(Err(e)),
    };
    if stopped() {
        return None;
    }
    stage(Stage::Solve);
    let solved = tr_pdn::solve_dc(&problem);
    if stopped() {
        return None;
    }
    let mut result = match solved {
        Ok(r) => r,
        Err(e) => {
            let mut e = in_words(&e, &problem.devices);
            // nothing coarser is left to try
            if inputs.detail == Detail::Coarse && e.way == Some(WayOut::Coarse) {
                e.way = None;
            }
            return Some(Err(e));
        }
    };
    stage(Stage::Tables);
    result.assumptions.extend(notes);
    // these may mean that the result is about another circuit: they come first
    result
        .assumptions
        .splice(..0, inputs.left_out.iter().cloned());
    let mut done = Analysis {
        layers: layer_names(&board),
        board,
        inputs,
        problem,
        result,
        tables: Default::default(),
    };
    done.tables = super::tables::Tables::new(&done);
    Some(Ok(done))
}

type Prepared = (DcProblem, Vec<Assumption>);

fn copper(
    board: &Board,
    inputs: &Inputs,
    stopped: &dyn Fn() -> bool,
) -> Option<Result<Prepared, RunError>> {
    let from = match Extractor::new(board) {
        Ok(x) => x,
        Err(e) => return Some(Err(in_words(&e, &[]))),
    };
    let plating = problem::plating(&inputs.copper);
    let options = ExtractOptions {
        plating: plating.map_or(Plating::Unknown, Plating::Given),
    };
    let (mut nets, mut notes) = (Vec::new(), Vec::<Assumption>::new());
    for (key, net) in &inputs.nets {
        if stopped() {
            return None;
        }
        let mut one = match from.extract(*net, &options) {
            Ok(x) => x,
            Err(e) => return Some(Err(in_words(&e, &[]))),
        };
        one.copper.net = key.clone();
        nets.push(one.copper);
        // an island comes as a finding too, which knows its place
        let own = one.assumptions.into_iter();
        for a in own.filter(|a| a.code != Assumption::ISLAND_WITHOUT_TERMINAL) {
            if !notes.contains(&a) {
                notes.push(a);
            }
        }
        notes.extend(one.findings.iter().map(|f| note(board, key, f)));
    }
    let problem = DcProblem {
        layers: from.layers().to_vec(),
        nets,
        devices: inputs.devices.clone(),
        material: problem::material(&inputs.copper),
        mesh: problem::mesh(inputs.detail),
        limits: problem::limits(&inputs.limits),
    };
    Some(Ok((problem, notes)))
}

pub fn pad_name(b: &Board, pad: PadId) -> String {
    let Some(p) = b.pad(pad) else {
        return "a pad".into();
    };
    match p.component.and_then(|c| b.component(c)) {
        Some(c) => format!("{}.{}", c.designator, p.name),
        None => format!("free pad {}", p.name),
    }
}

/// A place in millimetres from the origin of the board, as the board view shows it.
pub fn place_text(b: &Board, at: tr_model::Point) -> String {
    let mm = |v: i64, o: i64| (v as f64 - o as f64) / tr_model::units::UNITS_PER_MM as f64;
    let o = b.origin();
    format!("({:.3}, {:.3}) mm", mm(at.x, o.x), mm(at.y, o.y))
}

/// A finding of the extraction as a sentence about the board.
fn note(b: &Board, net: &NetKey, f: &Finding) -> Assumption {
    let names = layer_names(b);
    let layer = |l: &LayerIndex| match usize::try_from(l.0).ok().and_then(|i| names.get(i)) {
        Some(n) => n.clone(),
        None => format!("copper layer {}", l.0),
    };
    let object = |id: &ObjectId| {
        let at = tr_render::board_pick::object_box(b, *id);
        match at.is_empty() {
            true => "an object".to_string(),
            false => format!("the object at {}", place_text(b, at.center())),
        }
    };
    let mm2 = |m2: f64| format!("{:.2} mm²", m2 * 1e6);
    let text = match f {
        Finding::Island { pieces, at } => format!(
            "copper of {} at {} is joined to no pad and carries no current",
            mm2(pieces.iter().map(|p| p.1).sum()),
            place_text(b, model_point(*at))
        ),
        Finding::SplitNet { parts } => {
            let firsts = parts.iter().filter_map(|p| p.first());
            let names: Vec<String> = firsts.map(|p| pad_name(b, *p)).collect();
            format!("no copper joins {}", names.join(" and "))
        }
        Finding::NotPoured { name, layer: l, .. } => format!(
            "the polygon {name} on {} is not poured, its copper is missing",
            layer(l)
        ),
        Finding::NoCopper { object: id } => format!("{} has no copper area", object(id)),
        Finding::PadWithoutCopper { pad } => format!("{} has no copper", pad_name(b, *pad)),
        Finding::NoBarrel { object: id } => {
            format!("the plated hole of {} joins no two layers", object(id))
        }
        Finding::OffBoard { layer: l, area_m2 } => format!(
            "{} of copper on {} lies outside the board and is left out",
            mm2(*area_m2),
            layer(l)
        ),
        Finding::UnnettedCopper { object: id } => {
            format!(
                "{} touches the net but has no net itself and is left out",
                object(id)
            )
        }
    };
    let code = match f {
        Finding::Island { .. } => Assumption::ISLAND_WITHOUT_TERMINAL,
        _ => tr_pdn_report::COPPER_NOTE,
    };
    Assumption::new(code, format!("{}: {text}", net.0))
}

/// A point of the problem on the board.
pub fn model_point(p: tr_pdn::Point) -> tr_model::Point {
    // a float that does not fit saturates
    tr_model::Point::new(
        (p.x * UNITS_PER_M).round() as i64,
        (p.y * UNITS_PER_M).round() as i64,
    )
}

fn pin_list(pins: &[PinRef]) -> String {
    const MOST: usize = 4;
    let mut names: Vec<String> = pins
        .iter()
        .take(MOST)
        .map(|p| format!("{}.{}", p.component, p.pin))
        .collect();
    if pins.len() > MOST {
        names.push(format!("{} more", pins.len() - MOST));
    }
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// An error in the user's words, with the way out where there is one.
pub fn in_words(e: &PdnError, devices: &[Device]) -> RunError {
    // `devices[3]` is the solver's way to name a device
    let named = |text: &str| {
        let mut text = text.to_string();
        for (i, d) in devices.iter().enumerate() {
            text = text.replace(&format!("devices[{i}]"), &d.id.0);
        }
        text
    };
    match e {
        PdnError::Disconnected { net, pins } => RunError {
            text: match pins.len() {
                0 | 1 => format!("{}: its pins are not joined by copper", net.0),
                _ => format!("{}: {} are not joined by copper", net.0, pin_list(pins)),
            },
            way: (!pins.is_empty()).then(|| WayOut::ShowGap(pins.clone())),
        },
        PdnError::NoReturnPath { device } => {
            RunError::plain(format!("{}: no way back to the source", device.0))
        }
        PdnError::TooManyReferences { net, .. } => RunError::plain(format!(
            "{}: reached through series elements with too many different voltage drops to judge its rail; give \
             parallel elements the same Fixed drop or take some of them out",
            net.0
        )),
        PdnError::NotConverged { .. } => RunError {
            text: "The calculation did not converge".into(),
            way: Some(WayOut::Coarse),
        },
        PdnError::MissingData { what } => RunError::plain(format!("Missing: {}", named(what))),
        PdnError::InvalidInput { field, reason } => {
            RunError::plain(format!("{}: {}", named(field), named(reason)))
        }
        other => RunError::plain(named(&other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_name_what_the_user_knows_and_the_way_out() {
        let pins = vec![PinRef::new("J1", "1"), PinRef::new("U1", "1")];
        let e = PdnError::Disconnected {
            net: NetKey("P3V3".into()),
            pins: pins.clone(),
        };
        let e = in_words(&e, &[]);
        assert_eq!(e.text, "P3V3: J1.1 and U1.1 are not joined by copper");
        assert_eq!(e.way, Some(WayOut::ShowGap(pins)));
        let e = PdnError::NoReturnPath {
            device: DeviceId("U1".into()),
        };
        assert_eq!(in_words(&e, &[]).text, "U1: no way back to the source");
        let e = PdnError::TooManyReferences {
            net: NetKey("P3V3".into()),
            count: 4097,
        };
        let e = in_words(&e, &[]);
        let start = "P3V3: reached through series elements with too many different voltage drops";
        assert!(e.text.starts_with(start), "{}", e.text);
        assert!(e
            .text
            .contains("give parallel elements the same Fixed drop"));
        assert_eq!(e.way, None);
        let e = PdnError::NotConverged {
            iterations: 9,
            residual: 1.0,
        };
        let e = in_words(&e, &[]);
        assert_eq!(e.text, "The calculation did not converge");
        assert_eq!(e.way, Some(WayOut::Coarse));
    }

    #[test]
    fn a_long_list_of_pins_is_cut() {
        let pins: Vec<PinRef> = (1..=9).map(|i| PinRef::new("U1", i.to_string())).collect();
        assert_eq!(pin_list(&pins), "U1.1, U1.2, U1.3, U1.4 and 5 more");
        assert_eq!(pin_list(&pins[..1]), "U1.1");
    }
}
