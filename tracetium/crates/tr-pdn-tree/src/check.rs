//! Is the document complete, and does it still fit the compiled schematic?

use std::collections::{BTreeMap, BTreeSet};

use tr_conn::{CompiledComponent, Netlist};
use tr_model::our_id::OurId;
use tr_model::sch::PinElectrical;

use crate::extend::pins_on;
use crate::link::{self, Found};
use crate::rail::voltages;
use crate::settings::{DeviceKind, NetRole, PowerDevice, PowerNetwork};
use crate::tree::{self, PowerTree};

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Worth a look; a computation can run.
    Note,
    /// A computation would fail or answer another question than the user asked.
    Error,
}

/// One finding. IDs are those of the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// The schematic has no net of this name. `now`: nets that hold the pins the document puts on it.
    NetMissing { net: OurId, now: Vec<String> },
    /// The schematic has no such component.
    ComponentMissing { device: OurId },
    /// Found by designator only: the link stored for it is gone, so it may be another part.
    LinkLost { device: OurId },
    /// The component has another designator now.
    Renumbered { device: OurId, designator: String },
    /// A pin is not on the net the document says. `now`: `None` when it is open or the component has no such pin.
    PinElsewhere {
        device: OurId,
        pin: String,
        net: OurId,
        now: Option<String>,
    },
    /// Pins of the component on a net of the device that no device of that component lists.
    PinsLeftOut {
        device: OurId,
        net: OurId,
        pins: Vec<String>,
    },
    /// Two terminals that must differ are on one net: a source is shorted, a load or a series part has no effect.
    OneNet { device: OurId, net: OurId },
    /// A value is not given.
    ValueMissing { device: OurId, key: &'static str },
    /// A supply net no device touches.
    NetUnused { net: OurId },
    /// A component has a power pin on a supply net and no device stands for it there.
    NotDescribed { net: OurId, designator: String },
    /// No source reaches the device.
    Unfed { device: OurId },
    /// The device returns its current into a net that does not lead back to what feeds it.
    NoReturn { device: OurId },
    /// A net has more than one feed.
    SeveralFeeds { net: OurId, devices: Vec<OurId> },
    /// The device feeds a net it is fed from.
    Loop { device: OurId },
    /// There is no source at all.
    NoSource,
}

impl Finding {
    /// How much it matters.
    pub fn severity(&self) -> Severity {
        match self {
            Finding::LinkLost { .. }
            | Finding::Renumbered { .. }
            | Finding::PinsLeftOut { .. }
            | Finding::NetUnused { .. }
            | Finding::NotDescribed { .. }
            | Finding::SeveralFeeds { .. } => Severity::Note,
            _ => Severity::Error,
        }
    }

    /// The finding as one sentence with the names of the document, for panels, reports and messages.
    pub fn describe(&self, doc: &PowerNetwork) -> String {
        let net = |id: &OurId| doc.net(*id).map_or("?", |n| n.net.as_str());
        let part = |id: &OurId| {
            let d = doc.devices.iter().find(|d| d.id == *id);
            d.map_or("?", |d| d.component.designator.as_str())
        };
        match self {
            Finding::NetMissing { net: n, now } if now.is_empty() => {
                format!("The design has no net {}", net(n))
            }
            Finding::NetMissing { net: n, now } => format!(
                "The design has no net {}; its pins are on {} now",
                net(n),
                now.join(", ")
            ),
            Finding::ComponentMissing { device } => {
                format!("The design has no component {}", part(device))
            }
            Finding::LinkLost { device } => format!(
                "{} was found by its designator only, it may be another part",
                part(device)
            ),
            Finding::Renumbered { device, designator } => {
                format!("{} is named {designator} now", part(device))
            }
            Finding::PinElsewhere {
                device,
                pin,
                net: n,
                now,
            } => {
                let now = now.as_deref().unwrap_or("no net");
                format!("Pin {}.{pin} is on {now}, not on {}", part(device), net(n))
            }
            Finding::PinsLeftOut {
                device,
                net: n,
                pins,
            } => format!(
                "{} has more pins on {} than listed: {}",
                part(device),
                net(n),
                pins.join(", ")
            ),
            Finding::OneNet { device, net: n } => {
                format!("Both sides of {} are on {}", part(device), net(n))
            }
            Finding::ValueMissing { device, key } => {
                let what = match *key {
                    "v_uv" => "Voltage missing",
                    "v_out_uv" => "Output voltage missing",
                    "r_out_uohm" => "Output resistance missing",
                    "input.efficiency_ppm" => "Efficiency missing",
                    "input.bias_na" => "Own consumption missing",
                    "current_ua" | "pin_currents_ua" => "Current missing",
                    "r_uohm" => "Resistance missing",
                    "v_drop_uv" => "Voltage drop missing",
                    other => other,
                };
                format!("{}: {what}", part(device))
            }
            Finding::NetUnused { net: n } => format!("No source or load is on {}", net(n)),
            Finding::NotDescribed { net: n, designator } => {
                format!(
                    "{designator} has a power pin on {} and is not listed",
                    net(n)
                )
            }
            Finding::Unfed { device } => format!("No source feeds {}", part(device)),
            Finding::NoReturn { device } => {
                format!("{} has no way back to its source", part(device))
            }
            Finding::SeveralFeeds { net: n, devices } => {
                let by: Vec<&str> = devices.iter().map(part).collect();
                format!("{} is fed by {}", net(n), by.join(" and "))
            }
            Finding::Loop { device } => format!("{} feeds the net it is fed from", part(device)),
            Finding::NoSource => "There is no source yet".to_string(),
        }
    }
}

/// Everything found, in document order: nets, devices, then the tree. Runs only when called.
pub fn check(doc: &PowerNetwork, netlist: &Netlist) -> Vec<Finding> {
    let mut out = Vec::new();
    let parts: Vec<Option<(&CompiledComponent, Found)>> = doc
        .devices
        .iter()
        .map(|d| link::component(netlist, &d.component))
        .collect();
    let known: BTreeSet<&str> = netlist.nets.iter().map(|n| n.name.as_str()).collect();
    let name = |id: OurId| doc.net(id).map_or("", |n| n.net.as_str());

    // pins the document lists: (component designator, net) → pins
    let mut listed: BTreeMap<(&str, OurId), BTreeSet<&str>> = BTreeMap::new();
    for (d, part) in doc.devices.iter().zip(&parts) {
        let Some((c, _)) = part else { continue };
        for (_, t) in d.kind.terminals() {
            let pins = listed.entry((&c.designator, t.net)).or_default();
            pins.extend(t.pins.iter().map(String::as_str));
        }
    }

    let ignored: BTreeSet<&str> = doc
        .ignored
        .iter()
        .filter_map(|c| link::component(netlist, c))
        .map(|(c, _)| c.designator.as_str())
        .collect();

    for n in &doc.nets {
        if n.role == NetRole::NotPower {
            continue;
        }
        if !known.contains(n.net.as_str()) {
            let now: BTreeSet<&String> = listed
                .iter()
                .filter(|((_, net), _)| *net == n.id)
                .flat_map(|((designator, _), pins)| {
                    let c = netlist
                        .components
                        .iter()
                        .find(|c| c.designator == *designator);
                    c.into_iter()
                        .flat_map(|c| &c.pins)
                        .filter(|(pin, _)| pins.contains(pin.as_str()))
                        .filter_map(|(_, net)| net.as_ref())
                })
                .collect();
            out.push(Finding::NetMissing {
                net: n.id,
                now: now.into_iter().cloned().collect(),
            });
        }
        if n.role != NetRole::Supply {
            continue;
        }
        let used = |d: &crate::settings::PowerDevice| {
            d.kind.terminals().iter().any(|(_, t)| t.net == n.id)
        };
        if !doc.devices.iter().any(used) {
            out.push(Finding::NetUnused { net: n.id });
        }
        let consumers: BTreeSet<&str> = netlist
            .nets
            .iter()
            .filter(|x| x.name == n.net)
            .flat_map(|x| &x.pins)
            .filter(|p| p.electrical == Some(PinElectrical::Power))
            .map(|p| p.designator.as_str())
            .collect();
        for designator in consumers {
            if !listed.contains_key(&(designator, n.id)) && !ignored.contains(designator) {
                out.push(Finding::NotDescribed {
                    net: n.id,
                    designator: designator.to_string(),
                });
            }
        }
    }

    let mut left_out_seen = BTreeSet::new();
    for (d, part) in doc.devices.iter().zip(&parts) {
        let device = d.id;
        for key in d.kind.missing_values() {
            out.push(Finding::ValueMissing { device, key });
        }
        // the terminals come in pairs: pos / neg, a / b, in_pos / in_neg, out_pos / out_neg
        for pair in d.kind.terminals().chunks_exact(2) {
            if pair[0].1.net == pair[1].1.net {
                let net = pair[0].1.net;
                out.push(Finding::OneNet { device, net });
            }
        }
        let Some((c, found)) = part else {
            out.push(Finding::ComponentMissing { device });
            continue;
        };
        if *found == Found::LinkLost {
            out.push(Finding::LinkLost { device });
        }
        if c.designator != d.component.designator {
            out.push(Finding::Renumbered {
                device,
                designator: c.designator.clone(),
            });
        }
        let mut pins_seen = BTreeSet::new();
        for (_, t) in d.kind.terminals() {
            if !known.contains(name(t.net)) {
                continue; // said once for the net
            }
            for pin in t.pins.iter().filter(|p| pins_seen.insert(p.as_str())) {
                let now = c.pins.iter().find(|(p, _)| p == pin);
                let now = now.and_then(|(_, net)| net.clone());
                if now.as_deref() != Some(name(t.net)) {
                    out.push(Finding::PinElsewhere {
                        device,
                        pin: pin.clone(),
                        net: t.net,
                        now,
                    });
                }
            }
            let place = (c.designator.as_str(), t.net);
            if left_out_seen.insert(place) {
                let mut pins = pins_on(c, name(t.net));
                pins.retain(|p| listed.get(&place).is_none_or(|l| !l.contains(p.as_str())));
                if !pins.is_empty() {
                    out.push(Finding::PinsLeftOut {
                        device,
                        net: t.net,
                        pins,
                    });
                }
            }
        }
    }

    tree_findings(doc, &tree::build(doc), &mut out);
    out
}

fn tree_findings(doc: &PowerNetwork, tree: &PowerTree, out: &mut Vec<Finding>) {
    if tree.roots.is_empty() {
        // everything else about the tree follows from this
        if !doc.devices.is_empty() {
            out.push(Finding::NoSource);
        }
        return;
    }
    out.extend(tree.unfed.iter().map(|d| Finding::Unfed { device: *d }));
    out.extend(no_return(doc, tree));
    out.extend(
        tree.several_feeds
            .iter()
            .map(|(net, devices)| Finding::SeveralFeeds {
                net: *net,
                devices: devices.clone(),
            }),
    );
    out.extend(tree.loops.iter().map(|d| Finding::Loop { device: *d }));
}

/// Fed loads and regulators whose return net is not joined with the return of any source or regulator output that
/// feeds them. Return nets are joined by series parts between them (a net tie, a shunt) and by nothing else: the two
/// sides of an isolated regulator stay apart, and one without isolation has the same net on both.
fn no_return(doc: &PowerNetwork, tree: &PowerTree) -> Vec<Finding> {
    let mut group: BTreeMap<OurId, OurId> = doc.nets.iter().map(|n| (n.id, n.id)).collect();
    for d in doc.devices.iter().filter(|d| tree::in_return(doc, d)) {
        if let DeviceKind::Series { a, b, .. } = &d.kind {
            if let (Some(x), Some(y)) = (group.get(&a.net).copied(), group.get(&b.net).copied()) {
                group.values_mut().filter(|g| **g == y).for_each(|g| *g = x);
            }
        }
    }
    let other =
        |hot: Option<OurId>, pos: OurId, neg: OurId| if hot == Some(neg) { pos } else { neg };

    // return groups behind every net, carried through series parts until nothing changes
    let mut behind: BTreeMap<OurId, BTreeSet<OurId>> = BTreeMap::new();
    for d in &doc.devices {
        let (_, gives) = tree::flow(doc, d);
        let back = match &d.kind {
            DeviceKind::Source { pos, neg, .. } => other(gives, pos.net, neg.net),
            DeviceKind::Regulator {
                out_pos, out_neg, ..
            } => other(gives, out_pos.net, out_neg.net),
            _ => continue,
        };
        if let (Some(net), Some(g)) = (gives, group.get(&back)) {
            behind.entry(net).or_default().insert(*g);
        }
    }
    let volts = voltages(doc);
    let back_to_a = |d: &PowerDevice, a| {
        // a diode in a negative rail feeds its anode
        tree::both_ways(d) || volts.through.get(&a) == Some(&d.id)
    };
    let series: Vec<(OurId, OurId)> = doc
        .devices
        .iter()
        .filter(|d| matches!(d.kind, DeviceKind::Series { .. }) && !tree::in_return(doc, d))
        .filter_map(|d| match tree::flow(doc, d) {
            (Some(a), Some(b)) => Some(
                [(a, b)]
                    .into_iter()
                    .chain(back_to_a(d, a).then_some((b, a))),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    for _ in 0..series.len() {
        for (a, b) in &series {
            let from = behind.get(a).cloned().unwrap_or_default();
            behind.entry(*b).or_default().extend(from);
        }
    }

    doc.devices
        .iter()
        .filter(|d| !tree.unfed.contains(&d.id))
        .filter_map(|d| {
            let (draws, _) = tree::flow(doc, d);
            let back = match &d.kind {
                DeviceKind::Load { pos, neg, .. } => other(draws, pos.net, neg.net),
                DeviceKind::Regulator { in_pos, in_neg, .. } => {
                    other(draws, in_pos.net, in_neg.net)
                }
                _ => return None,
            };
            let ok = behind.get(&draws?)?.contains(group.get(&back)?);
            (!ok).then_some(Finding::NoReturn { device: d.id })
        })
        .collect()
}
