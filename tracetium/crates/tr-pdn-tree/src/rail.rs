//! What the document alone says about its nets: nominal voltages against the return, and the current each rail has to
//! carry. No copper is involved; the solver answers what is lost on the way.

use std::collections::{BTreeMap, BTreeSet};

use tr_model::our_id::OurId;

use crate::settings::{
    DeviceKind, LoadCurrent, NetRole, PowerDevice, PowerNetwork, RegulatorInput,
};
use crate::tree::{Branch, PowerTree};

/// Nominal voltages ([`voltages`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Voltages {
    /// µV against the return nets. A net no given voltage leads to is not listed.
    pub nets: BTreeMap<OurId, i64>,
    /// Sources and regulators that ask for another voltage than the one listed for their nets.
    pub conflicts: Vec<OurId>,
}

/// The nominal voltage of every net against the return nets, which are all at 0 V.
///
/// Voltages come from sources and regulator outputs; a series part passes them on, less its fixed drop, and passes on
/// nothing while that drop is not given. The voltage lost in resistance is not counted: it depends on the current. A
/// part with a drop is a diode: it feeds only from `a` to `b`, and only what is left above the return. Where several
/// parts lead to a net, the highest voltage counts. A series part between a rail and the return is a load of the rail
/// and gives it no voltage: the rail does not become 0 V, it stays unknown until a source says more. A negative rail
/// is one whose source holds it below the return; without a return net nothing has a voltage.
pub fn voltages(doc: &PowerNetwork) -> Voltages {
    let mut out = Voltages::default();
    for n in doc.nets.iter().filter(|n| n.role == NetRole::Ground) {
        out.nets.insert(n.id, 0);
    }
    let ground = |net: OurId| doc.net(net).map(|n| n.role) == Some(NetRole::Ground);
    // (from, to, volts from `from` to `to`)
    let mut given: Vec<(OurId, OurId, i64)> = Vec::new();
    let mut series: Vec<(OurId, OurId, i64)> = Vec::new();
    for d in &doc.devices {
        match &d.kind {
            DeviceKind::Source {
                v_uv: Some(v),
                pos,
                neg,
                ..
            } => given.push((neg.net, pos.net, *v)),
            DeviceKind::Regulator {
                v_out_uv: Some(v),
                out_pos,
                out_neg,
                ..
            } => given.push((out_neg.net, out_pos.net, *v)),
            DeviceKind::Series {
                v_drop_uv: Some(drop),
                a,
                b,
                ..
            } if ground(a.net) == ground(b.net) => series.push((a.net, b.net, *drop)),
            _ => {}
        }
    }
    // a source decides before a series part does, so a resistor between two rails changes neither
    while spread(&given, &mut out.nets) || pass_on(&series, &mut out.nets) {}
    for d in &doc.devices {
        let (v, pos, neg) = match &d.kind {
            DeviceKind::Source {
                v_uv: Some(v),
                pos,
                neg,
                ..
            } => (*v, pos.net, neg.net),
            DeviceKind::Regulator {
                v_out_uv: Some(v),
                out_pos,
                out_neg,
                ..
            } => (*v, out_pos.net, out_neg.net),
            _ => continue,
        };
        if let (Some(p), Some(n)) = (out.nets.get(&pos), out.nets.get(&neg)) {
            if p.checked_sub(*n) != Some(v) {
                out.conflicts.push(d.id);
            }
        }
    }
    out
}

/// Gives a voltage to every net next to one that has it. True when something changed; every change adds a net, so the
/// caller's loop ends. Edges: (from, to, volts from `from` to `to`).
fn spread(edges: &[(OurId, OurId, i64)], nets: &mut BTreeMap<OurId, i64>) -> bool {
    let mut changed = false;
    for (from, to, v) in edges {
        let new = match (nets.get(from), nets.get(to)) {
            (Some(x), None) => (*to, x.saturating_add(*v)),
            (None, Some(y)) => (*from, y.saturating_sub(*v)),
            _ => continue,
        };
        nets.insert(new.0, new.1);
        changed = true;
    }
    changed
}

/// Takes one net without a voltage behind a series part in: the one that gets the highest. The order of the document
/// makes no difference. Parts: (`a`, `b`, fixed drop).
fn pass_on(parts: &[(OurId, OurId, i64)], nets: &mut BTreeMap<OurId, i64>) -> bool {
    let next = parts
        .iter()
        .filter_map(|(a, b, drop)| match (nets.get(a), nets.get(b)) {
            (Some(x), None) if *drop == 0 => Some((*x, *b)),
            (Some(x), None) => Some((x.saturating_sub(*drop), *b)).filter(|(v, _)| *v > 0),
            (None, Some(y)) if *drop == 0 => Some((*y, *a)),
            _ => None,
        })
        .max();
    if let Some((v, net)) = next {
        nets.insert(net, v);
    }
    next.is_some()
}

/// The current drawn from a rail ([`draws`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draw {
    /// µA of everything below the rail that is known.
    pub ua: i64,
    /// Devices below the rail whose current is not known: a load without one, or a regulator whose input current needs
    /// a value that is missing. The current is then more than [`Draw::ua`], never "zero".
    pub unknown: Vec<OurId>,
    /// Another feed carries a part of it; how much of it is a question for the solver.
    pub shared: bool,
    /// The sources and regulators that feed the rail directly.
    pub feeds: Vec<OurId>,
    /// µA these can deliver together; `None` when one of them does not say.
    pub available_ua: Option<i64>,
}

/// The current every fed net has to carry: its loads, what goes on through series parts, and the input current of its
/// regulators (output current and own consumption, or output power over efficiency and input voltage).
pub fn draws(doc: &PowerNetwork, tree: &PowerTree, volts: &Voltages) -> BTreeMap<OurId, Draw> {
    let mut sums = Sums {
        devices: doc.devices.iter().map(|d| (d.id, d)).collect(),
        volts,
        returns: doc
            .nets
            .iter()
            .filter(|n| n.role == NetRole::Ground)
            .map(|n| n.id)
            .collect(),
        done: BTreeMap::new(),
    };
    let shared: BTreeSet<OurId> = tree.several_feeds.iter().map(|(net, _)| *net).collect();
    // the branch that shows the children of a net can come after one that only refers to it
    let mut order: Vec<&Branch> = tree.roots.iter().collect();
    let mut shown: BTreeMap<OurId, &Branch> = BTreeMap::new();
    let mut feeds: BTreeMap<OurId, Vec<OurId>> = BTreeMap::new();
    while let Some(b) = order.pop() {
        if let Some(net) = b.feeds {
            if !b.again {
                shown.insert(net, b);
            }
            if sums
                .devices
                .get(&b.device)
                .is_some_and(|d| d.kind.delivers())
            {
                feeds.entry(net).or_default().push(b.device);
            }
        }
        order.extend(&b.children);
    }
    for net in shown.keys() {
        sums.net(*net, &shown, &mut Vec::new());
    }
    let mut out = sums.done;
    for (net, draw) in &mut out {
        draw.shared |= shared.contains(net);
        draw.feeds = feeds.remove(net).unwrap_or_default();
        draw.feeds.sort();
        draw.feeds.dedup();
        let most = |id: &OurId| {
            doc.devices
                .iter()
                .find(|d| d.id == *id)
                .and_then(|d| d.max_current_ua)
        };
        if !draw.feeds.is_empty() {
            draw.available_ua = draw
                .feeds
                .iter()
                .try_fold(0i64, |sum, id| Some(sum.saturating_add(most(id)?)));
        }
    }
    out
}

struct Sums<'a> {
    devices: BTreeMap<OurId, &'a PowerDevice>,
    volts: &'a Voltages,
    returns: BTreeSet<OurId>,
    done: BTreeMap<OurId, Draw>,
}

impl Sums<'_> {
    /// The draw of a net. `path`: the nets being summed, so a loop ends (and is marked as shared).
    fn net(&mut self, net: OurId, shown: &BTreeMap<OurId, &Branch>, path: &mut Vec<OurId>) -> Draw {
        if let Some(d) = self.done.get(&net) {
            return d.clone();
        }
        if path.contains(&net) {
            return Draw {
                shared: true,
                ..Draw::default()
            };
        }
        path.push(net);
        let mut sum = Draw::default();
        let children = shown.get(&net).map_or(&[][..], |b| &b.children);
        for child in children {
            if child.again {
                // counted where the net is shown; parts in parallel (two beads) show it under the same net
                let parallel = |c: &Branch| !c.again && c.feeds == child.feeds;
                sum.shared |= !children.iter().any(parallel);
                continue;
            }
            let Some(device) = self.devices.get(&child.device).copied() else {
                continue;
            };
            let below = child
                .feeds
                .map(|n| self.net(n, shown, path))
                .unwrap_or_default();
            let own = match self.to_return(device) {
                Some(current) => current,
                None => self.device(device, &below),
            };
            match own {
                Some(ua) => sum.ua = sum.ua.saturating_add(ua),
                None => sum.unknown.push(device.id),
            }
            sum.unknown.extend(below.unknown);
            sum.shared |= below.shared;
        }
        path.pop();
        sum.unknown.sort();
        sum.unknown.dedup();
        self.done.insert(net, sum.clone());
        sum
    }

    /// A resistor from the rail to a return net is a load of its own: `Some` with its current at the nominal voltage,
    /// open when that is not known. One with a fixed drop is a diode: it carries nothing against its direction. `None`
    /// for every other device.
    fn to_return(&self, d: &PowerDevice) -> Option<Option<i64>> {
        let DeviceKind::Series {
            r_uohm,
            v_drop_uv,
            a,
            b,
        } = &d.kind
        else {
            return None;
        };
        if self.returns.contains(&a.net) == self.returns.contains(&b.net) {
            return None;
        }
        let current = || {
            let at = |net| self.volts.nets.get(net).copied();
            let v = i128::from(at(&a.net)?) - i128::from(at(&b.net)?) - i128::from((*v_drop_uv)?);
            if v < 0 && *v_drop_uv != Some(0) {
                return Some(0);
            }
            let ua = (v.abs() * 1_000_000).checked_div(i128::from((*r_uohm)?))?;
            i64::try_from(ua).ok()
        };
        Some(current())
    }

    /// µA a device draws; `below`: the draw of the net it feeds.
    fn device(&self, d: &PowerDevice, below: &Draw) -> Option<i64> {
        match &d.kind {
            DeviceKind::Source { .. } => Some(0),
            DeviceKind::Series { .. } => Some(below.ua),
            DeviceKind::Load { current, .. } => match current {
                LoadCurrent::Total(ua) => *ua,
                LoadCurrent::PerPin(pins) => pins
                    .iter()
                    .try_fold(0i64, |sum, (_, ua)| Some(sum.saturating_add((*ua)?))),
            },
            DeviceKind::Regulator {
                input: RegulatorInput::Bias { na },
                ..
            } => {
                // rounded up: a consumption is never shown as nothing
                let own = na.map(|n| n.div_euclid(1000) + i64::from(n.rem_euclid(1000) > 0))?;
                Some(below.ua.saturating_add(own))
            }
            DeviceKind::Regulator {
                v_out_uv,
                input: RegulatorInput::Efficiency { ppm },
                in_pos,
                in_neg,
                ..
            } => {
                if below.ua == 0 {
                    return ppm.map(|_| 0);
                }
                let at = |net| self.volts.nets.get(&net).copied();
                let v_in = i128::from(at(in_pos.net)?) - i128::from(at(in_neg.net)?);
                let part = v_in.checked_mul(i128::from((*ppm)?))?.abs();
                let power = i128::from((*v_out_uv)?).abs() * i128::from(below.ua);
                // power fits: both factors are at most 2^63
                let ua = power.checked_mul(1_000_000)?.checked_div(part)?;
                i64::try_from(ua).ok()
            }
        }
    }
}
