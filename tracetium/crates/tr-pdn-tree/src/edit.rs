//! Changes of the document as a user makes them, for the panel and the tools alike: every function either does all of
//! it or returns why not and leaves the document as it was. Nothing here gives a component a current or a voltage; what
//! the user has not said stays open.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use tr_conn::{natural, CompiledComponent, Netlist};
use tr_model::our_id::{IdSource, OurId};
use tr_model::sch::PinElectrical;

use crate::extend::pins_on;
use crate::link;
use crate::settings::{
    ComponentRef, DeviceKind, LoadCurrent, NetRole, Pins, PowerDevice, PowerNetwork, RegulatorInput,
};
use crate::tree;

/// What a component can be on a power net.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Source,
    Load,
    /// A series part with a resistance only.
    Resistor,
    /// A series part with a resistance and a fixed voltage drop.
    Series,
    Regulator,
}

impl Part {
    /// What a device is. A series part whose drop is 0 is a resistor.
    pub fn of(kind: &DeviceKind) -> Part {
        match kind {
            DeviceKind::Source { .. } => Part::Source,
            DeviceKind::Load { .. } => Part::Load,
            DeviceKind::Series {
                v_drop_uv: Some(0), ..
            } => Part::Resistor,
            DeviceKind::Series { .. } => Part::Series,
            DeviceKind::Regulator { .. } => Part::Regulator,
        }
    }
}

/// A component on a net of the document that no device stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub component: ComponentRef,
    pub net: OurId,
    pub pins: Vec<String>,
    /// It has a power pin on the net: most likely a load or a regulator.
    pub power_pin: bool,
}

/// How a document names a component of the design.
pub fn component_ref(c: &CompiledComponent) -> ComponentRef {
    ComponentRef {
        designator: c.designator.clone(),
        source_key: Some(c.uid_path.clone()).filter(|k| !k.is_empty()),
    }
}

/// The component of the design a document's reference means now.
pub fn component<'n>(netlist: &'n Netlist, wanted: &ComponentRef) -> Option<&'n CompiledComponent> {
    link::component(netlist, wanted).map(|(c, _)| c)
}

/// Both mean the same component of the design: a stored reference can have the designator of before a renumbering.
fn same_part(netlist: &Netlist, a: &ComponentRef, b: &ComponentRef) -> bool {
    match (component(netlist, a), component(netlist, b)) {
        (Some(a), Some(b)) => std::ptr::eq(a, b),
        _ => a == b,
    }
}

/// Components with a pin on a supply net, without the ones that are a device there or that the user ignores: per net
/// of the document the ones with a power pin first, then in natural designator order.
pub fn candidates(doc: &PowerNetwork, netlist: &Netlist) -> Vec<Candidate> {
    let ignored: BTreeSet<&str> = doc
        .ignored
        .iter()
        .filter_map(|c| component(netlist, c))
        .map(|c| c.designator.as_str())
        .collect();
    let described: BTreeSet<(&str, OurId)> = doc
        .devices
        .iter()
        .filter_map(|d| Some((d, component(netlist, &d.component)?)))
        .flat_map(|(d, c)| {
            let nets: Vec<OurId> = d.kind.terminals().iter().map(|(_, t)| t.net).collect();
            nets.into_iter().map(|n| (c.designator.as_str(), n))
        })
        .collect();
    let mut out = Vec::new();
    for n in doc.nets.iter().filter(|n| n.role == NetRole::Supply) {
        let Some(net) = netlist.nets.iter().find(|x| x.name == n.net) else {
            continue;
        };
        let power: BTreeSet<&str> = net
            .pins
            .iter()
            .filter(|p| p.electrical == Some(PinElectrical::Power))
            .map(|p| p.designator.as_str())
            .collect();
        let first = out.len();
        for c in &netlist.components {
            let name = c.designator.as_str();
            let pins = pins_on(c, &n.net);
            if pins.is_empty() || ignored.contains(name) || described.contains(&(name, n.id)) {
                continue;
            }
            out.push(Candidate {
                component: component_ref(c),
                net: n.id,
                pins,
                power_pin: power.contains(name),
            });
        }
        out[first..].sort_by(|a, b| {
            let key = |c: &Candidate| Reverse(c.power_pin);
            key(a)
                .cmp(&key(b))
                .then_with(|| natural(&a.component.designator, &b.component.designator))
        });
    }
    out
}

/// Takes a net into the analysis, or changes its role. Components with a power pin on a supply net become loads with
/// an open current ([`add_loads`]).
pub fn take_net(
    doc: &mut PowerNetwork,
    netlist: &Netlist,
    net: &str,
    role: NetRole,
    ids: &mut dyn IdSource,
) -> Result<OurId, String> {
    if !netlist.nets.iter().any(|n| n.name == net) {
        return Err(format!("The design has no net {net}"));
    }
    if role == NetRole::NotPower {
        return Err(format!("{net}: a net is taken in as a supply or a return"));
    }
    let id = doc.set_net(net, role, ids);
    add_loads(doc, netlist, ids);
    Ok(id)
}

/// Takes a net out of the analysis, together with the devices on it. `refused`: remember that it is no power net.
pub fn drop_net(doc: &mut PowerNetwork, net: &str, refused: bool) {
    let Some(id) = doc.nets.iter().find(|n| n.net == net).map(|n| n.id) else {
        return;
    };
    doc.devices
        .retain(|d| d.kind.terminals().iter().all(|(_, t)| t.net != id));
    if refused {
        for n in doc.nets.iter_mut().filter(|n| n.id == id) {
            n.role = NetRole::NotPower;
        }
    } else {
        doc.nets.retain(|n| n.id != id);
    }
    doc.release_impedance_nets();
}

/// Every component with a power pin on a supply net and a pin on a return net becomes a load there, its current open,
/// unless it is a device or ignored already. Returns how many were added.
pub fn add_loads(doc: &mut PowerNetwork, netlist: &Netlist, ids: &mut dyn IdSource) -> usize {
    let mut added = 0;
    for c in candidates(doc, netlist) {
        if !c.power_pin {
            continue;
        }
        let ends = Ends {
            doc,
            netlist,
            component: &c.component,
        };
        let Ok(kind) = ends.kind(c.net, Part::Load) else {
            continue; // no return net yet
        };
        doc.add_device(c.component, kind, ids);
        added += 1;
    }
    added
}

/// Adds a device for a component on a supply net of the document. A series part can bring the net on its other side
/// into the document, as a supply.
pub fn add_part(
    doc: &mut PowerNetwork,
    netlist: &Netlist,
    component: &ComponentRef,
    net: OurId,
    part: Part,
    ids: &mut dyn IdSource,
) -> Result<OurId, String> {
    let mut new = doc.clone();
    if matches!(part, Part::Series | Part::Resistor) {
        take_other_side(&mut new, netlist, component, net, ids);
    }
    let kind = Ends {
        doc: &new,
        netlist,
        component,
    }
    .kind(net, part)?;
    clear_place(&mut new, netlist, component, &kind, None);
    let id = new.add_device(component.clone(), kind, ids);
    *doc = new;
    Ok(id)
}

/// Makes a device something else. It keeps its ID and its supply net. Values that the new kind has too stay: the
/// resistance of a series part, and voltage, resistance and largest current of what delivers. Other devices of the
/// same component on the pins the new kind takes are removed.
pub fn change_part(
    doc: &mut PowerNetwork,
    netlist: &Netlist,
    device: OurId,
    part: Part,
    ids: &mut dyn IdSource,
) -> Result<(), String> {
    let Some(old) = doc.devices.iter().find(|d| d.id == device).cloned() else {
        return Err("The device is not in the setup any more".into());
    };
    if Part::of(&old.kind) == part {
        return Ok(());
    }
    let mut new = doc.clone();
    let kind = match (old.kind.clone(), part) {
        // the same part, only with or without a fixed drop
        (DeviceKind::Series { r_uohm, a, b, .. }, Part::Resistor | Part::Series) => {
            DeviceKind::Series {
                r_uohm,
                v_drop_uv: (part == Part::Resistor).then_some(0),
                a,
                b,
            }
        }
        _ => {
            let (draws, gives) = tree::flow(doc, &old);
            let net = draws.or(gives).ok_or("The device has no net")?;
            if matches!(part, Part::Series | Part::Resistor) {
                take_other_side(&mut new, netlist, &old.component, net, ids);
            }
            let ends = Ends {
                doc: &new,
                netlist,
                component: &old.component,
            };
            let mut kind = ends.kind(net, part)?;
            keep_output(&old.kind, &mut kind);
            kind
        }
    };
    clear_place(&mut new, netlist, &old.component, &kind, Some(device));
    for d in new.devices.iter_mut().filter(|d| d.id == device) {
        if !kind.delivers() {
            d.max_current_ua = None;
        }
        d.kind = kind.clone();
    }
    *doc = new;
    Ok(())
}

/// Voltage and resistance of a source go on as those of a regulator's output, and the other way.
fn keep_output(old: &DeviceKind, new: &mut DeviceKind) {
    let (DeviceKind::Source {
        v_uv: v,
        r_out_uohm: r,
        ..
    }
    | DeviceKind::Regulator {
        v_out_uv: v,
        r_out_uohm: r,
        ..
    }) = old
    else {
        return;
    };
    if let DeviceKind::Source {
        v_uv, r_out_uohm, ..
    }
    | DeviceKind::Regulator {
        v_out_uv: v_uv,
        r_out_uohm,
        ..
    } = new
    {
        (*v_uv, *r_out_uohm) = (*v, *r);
    }
}

/// Exchanges input and output of a regulator, or the two sides of a series part. False for other devices.
pub fn swap_sides(doc: &mut PowerNetwork, device: OurId) -> bool {
    for d in doc.devices.iter_mut().filter(|d| d.id == device) {
        match &mut d.kind {
            DeviceKind::Regulator {
                in_pos,
                in_neg,
                out_pos,
                out_neg,
                ..
            } => {
                std::mem::swap(in_pos, out_pos);
                std::mem::swap(in_neg, out_neg);
                return true;
            }
            DeviceKind::Series { a, b, .. } => {
                std::mem::swap(a, b);
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Leaves a component out on purpose: its devices go, and it is not asked for again.
pub fn ignore(doc: &mut PowerNetwork, netlist: &Netlist, component: &ComponentRef) {
    let same = |c: &ComponentRef| same_part(netlist, c, component);
    doc.devices.retain(|d| !same(&d.component));
    if !doc.ignored.iter().any(same) {
        doc.ignored.push(component.clone());
    }
}

/// Takes back [`ignore`].
pub fn unignore(doc: &mut PowerNetwork, netlist: &Netlist, component: &ComponentRef) {
    doc.ignored.retain(|c| !same_part(netlist, c, component));
}

/// Removes other devices of `component` that hold a pin `kind` takes on a supply net.
fn clear_place(
    doc: &mut PowerNetwork,
    netlist: &Netlist,
    component: &ComponentRef,
    kind: &DeviceKind,
    keep: Option<OurId>,
) {
    let supplies: BTreeSet<OurId> = doc
        .nets
        .iter()
        .filter(|n| n.role == NetRole::Supply)
        .map(|n| n.id)
        .collect();
    let on_supply = |k: &DeviceKind| -> BTreeSet<(OurId, String)> {
        k.terminals()
            .iter()
            .filter(|(_, t)| supplies.contains(&t.net))
            .flat_map(|(_, t)| t.pins.iter().map(|p| (t.net, p.clone())))
            .collect()
    };
    let taken = on_supply(kind);
    doc.devices.retain(|d: &PowerDevice| {
        Some(d.id) == keep
            || !same_part(netlist, &d.component, component)
            || on_supply(&d.kind).is_disjoint(&taken)
    });
}

/// A part with pins on exactly one more net leads there: that net becomes a supply unless the document has it.
fn take_other_side(
    doc: &mut PowerNetwork,
    netlist: &Netlist,
    part: &ComponentRef,
    net: OurId,
    ids: &mut dyn IdSource,
) {
    let from = doc.net(net).map(|n| n.net.clone()).unwrap_or_default();
    let Some(c) = component(netlist, part) else {
        return;
    };
    let other: BTreeSet<&str> = c
        .pins
        .iter()
        .filter_map(|(_, n)| n.as_deref())
        .filter(|n| *n != from)
        .collect();
    let [only] = other.into_iter().collect::<Vec<_>>()[..] else {
        return;
    };
    match doc.nets.iter().find(|n| n.net == only).map(|n| n.role) {
        Some(NetRole::Supply | NetRole::Ground) => {}
        Some(NetRole::NotPower) | None => {
            doc.set_net(only, NetRole::Supply, ids);
        }
    }
}

/// The nets a component touches, to choose the terminals of a device.
struct Ends<'a> {
    doc: &'a PowerNetwork,
    netlist: &'a Netlist,
    component: &'a ComponentRef,
}

impl Ends<'_> {
    /// The component's pins on every net of this role, the net with the most pins first.
    fn on(&self, role: NetRole) -> Result<Vec<Pins>, String> {
        let c = component(self.netlist, self.component)
            .ok_or_else(|| format!("The design has no component {}", self.component.designator))?;
        let mut out: Vec<Pins> = self
            .doc
            .nets
            .iter()
            .filter(|n| n.role == role)
            .map(|n| Pins {
                net: n.id,
                pins: pins_on(c, &n.net),
            })
            .filter(|p| !p.pins.is_empty())
            .collect();
        out.sort_by_key(|p| Reverse(p.pins.len()));
        Ok(out)
    }

    /// A device of this kind with its first supply terminal on `net`; the values are open.
    fn kind(&self, net: OurId, part: Part) -> Result<DeviceKind, String> {
        let name = &self.component.designator;
        let supplies = self.on(NetRole::Supply)?;
        let first = supplies
            .iter()
            .find(|p| p.net == net)
            .cloned()
            .ok_or_else(|| format!("{name} has no pin on that supply net"))?;
        let ground = || {
            if !self.doc.nets.iter().any(|n| n.role == NetRole::Ground) {
                return Err("Choose the return net first".to_string());
            }
            let found = self.on(NetRole::Ground)?.into_iter().next();
            found.ok_or_else(|| format!("{name} has no pin on a return net"))
        };
        let other = || {
            // the net that is fed already is the input, so the other one is preferred as the output
            supplies.iter().find(|p| p.net != net).cloned()
        };
        Ok(match part {
            Part::Source => DeviceKind::Source {
                v_uv: None,
                r_out_uohm: Some(0),
                pos: first,
                neg: ground()?,
            },
            Part::Load => DeviceKind::Load {
                current: LoadCurrent::Total(None),
                pos: first,
                neg: ground()?,
            },
            Part::Resistor | Part::Series => {
                let missing = || format!("{name} does not lead to another power net");
                let b = match other() {
                    Some(b) => b,
                    // a shunt in the return, or a load drawn as a resistor
                    None => self
                        .on(NetRole::Ground)?
                        .into_iter()
                        .next()
                        .ok_or_else(missing)?,
                };
                DeviceKind::Series {
                    r_uohm: None,
                    v_drop_uv: (part == Part::Resistor).then_some(0),
                    a: first,
                    b,
                }
            }
            Part::Regulator => {
                let out = other().ok_or_else(|| {
                    format!("{name} is on one supply net only: tick its input and its output net")
                })?;
                let neg = ground()?;
                let (input, output) = if self.fed(first.net) || !self.fed(out.net) {
                    (first, out)
                } else {
                    (out, first)
                };
                DeviceKind::Regulator {
                    v_out_uv: None,
                    r_out_uohm: Some(0),
                    input: RegulatorInput::Efficiency { ppm: None },
                    in_pos: input,
                    in_neg: neg.clone(),
                    out_pos: output,
                    out_neg: neg,
                }
            }
        })
    }

    /// Something else feeds the net.
    fn fed(&self, net: OurId) -> bool {
        let own = |d: &PowerDevice| same_part(self.netlist, &d.component, self.component);
        let mut all = self.doc.devices.iter();
        all.any(|d| tree::flow(self.doc, d).1 == Some(net) && !own(d))
    }
}
