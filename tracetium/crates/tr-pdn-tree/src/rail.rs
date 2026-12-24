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
    /// µV against the return nets. A net whose voltage the document does not settle is not listed.
    pub nets: BTreeMap<OurId, i64>,
    /// Net → the series part its voltage comes through. A net held by a source or a regulator is not listed.
    pub through: BTreeMap<OurId, OurId>,
    /// Diodes (parts with a drop) in a negative rail: they feed the net at `a` from the one at `b`.
    pub backwards: BTreeSet<OurId>,
    /// Sources and regulators that ask for another voltage than the one listed for their nets.
    pub conflicts: Vec<OurId>,
}

/// The nominal voltage of every net against the return nets, which are all at 0 V.
///
/// Voltages come from sources and regulator outputs; a series part passes them on, less its fixed drop. The voltage
/// lost in resistance is not counted: it depends on the current. A part with a drop is a diode: it conducts only from
/// `a` to `b`, so it feeds `b` from a positive rail and `a` from a negative one, and only with what is left of the
/// voltage. Where several parts lead to a net, the voltage furthest from the return counts. A series part between a
/// rail and the return is a load of the rail and gives it no voltage: the rail does not become 0 V, it stays unknown
/// until a source says more. A negative rail is one whose source holds it below the return; without a return net
/// nothing has a voltage.
///
/// A value that is missing leaves open every net it could change: behind a part without its drop there may be up to
/// the whole voltage, and a source without a voltage may be higher than the others. This holds for supplies of one
/// polarity; where missing values could join a positive and a negative rail, a listed voltage can still change.
pub fn voltages(doc: &PowerNetwork) -> Voltages {
    let edges = Edges::of(doc);
    let mut out = Voltages::default();
    let mut nets = edges.settle(None, &mut out.through);
    // what the missing values leave out, and the most they could make of it in either direction: only a net that is
    // the same every time is settled
    if edges.any_open() {
        for most in [i64::MAX, i64::MIN] {
            let other = edges.settle(Some(most), &mut BTreeMap::new());
            nets.retain(|net, v| other.get(net) == Some(v));
        }
        out.through.retain(|net, _| nets.contains_key(net));
    }
    out.nets = nets;
    out.backwards = edges.backwards();
    for (id, neg, pos, v) in &edges.held {
        if let (Some(p), Some(n), Some(v)) = (out.nets.get(pos), out.nets.get(neg), v) {
            if p.checked_sub(*n) != Some(*v) {
                out.conflicts.push(*id);
            }
        }
    }
    out
}

/// What joins the nets of a document; an open value is `None`.
#[derive(Default)]
struct Edges {
    ground: Vec<OurId>,
    /// Sources and regulator outputs: (device, `neg`, `pos`, volts from `neg` to `pos`).
    held: Vec<(OurId, OurId, OurId, Option<i64>)>,
    /// Series parts that do not end on the return: (device, `a`, `b`, fixed drop).
    series: Vec<(OurId, OurId, OurId, Option<i64>)>,
}

impl Edges {
    fn of(doc: &PowerNetwork) -> Edges {
        let mut out = Edges::default();
        let ground = doc.nets.iter().filter(|n| n.role == NetRole::Ground);
        out.ground.extend(ground.map(|n| n.id));
        for d in &doc.devices {
            match &d.kind {
                DeviceKind::Source { v_uv, pos, neg, .. } => {
                    out.held.push((d.id, neg.net, pos.net, *v_uv));
                }
                DeviceKind::Regulator {
                    v_out_uv,
                    out_pos,
                    out_neg,
                    ..
                } => out.held.push((d.id, out_neg.net, out_pos.net, *v_out_uv)),
                DeviceKind::Series {
                    v_drop_uv, a, b, ..
                } if out.ground.contains(&a.net) == out.ground.contains(&b.net) => {
                    // a drop below zero would make voltage out of nothing: it is no usable value
                    let drop = v_drop_uv.filter(|drop| *drop >= 0);
                    out.series.push((d.id, a.net, b.net, drop));
                }
                _ => {}
            }
        }
        out
    }

    fn any_open(&self) -> bool {
        self.held.iter().any(|(.., v)| v.is_none()) || self.series.iter().any(|(.., d)| d.is_none())
    }

    /// See [`Voltages::backwards`]. The polarity of the rails decides, not which part brings the highest voltage; an
    /// open source counts with the polarity its terminals give it, an open drop as none.
    fn backwards(&self) -> BTreeSet<OurId> {
        const ANY: i64 = 1_000_000_000_000;
        let nets = self.settle(Some(ANY), &mut BTreeMap::new());
        let sign = |net: &OurId| nets.get(net).map_or(0, |v| v.signum());
        let series = self.series.iter();
        series
            .filter(|(_, a, b, drop)| {
                drop.is_some_and(|d| d > 0) && (sign(a) < 0 || (sign(a) == 0 && sign(b) < 0))
            })
            .map(|(id, ..)| *id)
            .collect()
    }

    /// The voltages with the open values left out (`most`: `None`), or with every open source at `most` and every open
    /// drop at 0. `through`: see [`Voltages::through`].
    fn settle(
        &self,
        most: Option<i64>,
        through: &mut BTreeMap<OurId, OurId>,
    ) -> BTreeMap<OurId, i64> {
        let mut nets: BTreeMap<OurId, i64> = self.ground.iter().map(|net| (*net, 0)).collect();
        let edges = |open: bool| {
            let held = self.held.iter().filter(move |(.., v)| v.is_none() == open);
            held.filter_map(|(_, neg, pos, v)| Some((*neg, *pos, (*v).or(most)?)))
                .collect::<Vec<_>>()
        };
        let (given, open) = (edges(false), edges(true));
        let series: Vec<(OurId, OurId, OurId, i64)> = self
            .series
            .iter()
            .filter_map(|(id, a, b, drop)| Some((*id, *a, *b, drop.or(most.map(|_| 0))?)))
            .collect();
        // a source decides before a series part does, so a resistor between two rails changes neither
        while spread(&given, &mut nets)
            || spread(&open, &mut nets)
            || pass_on(&series, &mut nets, through)
        {}
        nets
    }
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

/// Takes one net without a voltage behind a series part in: the one that gets the voltage furthest from the return. The
/// order of the document makes no difference. Parts: (device, `a`, `b`, fixed drop).
fn pass_on(
    parts: &[(OurId, OurId, OurId, i64)],
    nets: &mut BTreeMap<OurId, i64>,
    through: &mut BTreeMap<OurId, OurId>,
) -> bool {
    let next = parts
        .iter()
        .filter_map(|(id, a, b, drop)| {
            let (v, net) = match (nets.get(a), nets.get(b)) {
                (Some(x), None) if *drop == 0 => (*x, *b),
                (None, Some(y)) if *drop == 0 => (*y, *a),
                (Some(x), None) => (Some(x.saturating_sub(*drop)).filter(|v| *v > 0)?, *b),
                (None, Some(y)) => (Some(y.saturating_add(*drop)).filter(|v| *v < 0)?, *a),
                _ => return None,
            };
            Some((v.unsigned_abs(), v, net, *id))
        })
        .max();
    if let Some((_, v, net, id)) = next {
        nets.insert(net, v);
        through.insert(net, id);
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
    /// Another feed carries a part of it, or can; how much of it is a question for the solver. The whole current is
    /// counted on the way the nominal voltage comes from: the source or regulator that holds the net, otherwise the
    /// part it comes through.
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
        ways: BTreeMap::new(),
        done: BTreeMap::new(),
    };
    let shared: BTreeSet<OurId> = tree.several_feeds.iter().map(|(net, _)| *net).collect();
    // the branch that shows the children of a net can come after one that only refers to it
    let mut shown: BTreeMap<OurId, &Branch> = BTreeMap::new();
    let mut feeds: BTreeMap<OurId, Vec<OurId>> = BTreeMap::new();
    let mut order: Vec<(Option<OurId>, &Branch)> = tree.roots.iter().map(|b| (None, b)).collect();
    while let Some((from, b)) = order.pop() {
        if let Some(net) = b.feeds {
            if !b.again {
                shown.insert(net, b);
            }
            sums.ways.entry(net).or_default().insert((from, b.device));
            if sums
                .devices
                .get(&b.device)
                .is_some_and(|d| d.kind.delivers())
            {
                feeds.entry(net).or_default().push(b.device);
            }
        }
        order.extend(b.children.iter().map(|c| (b.feeds, c)));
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
    /// Net → (the net it is fed from, the device between them); no net for a source.
    ways: BTreeMap<OurId, BTreeSet<(Option<OurId>, OurId)>>,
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
            if let Some(fed) = child.feeds {
                let (carries, other_ways) = self.way(net, fed, child.device, shown);
                sum.shared |= other_ways;
                if !carries {
                    continue;
                }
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

    /// Whether the current of the net `fed` is counted through `device`, which stands below the net `from`, and whether
    /// it can come from another net than `from` too. It is counted once ([`Draw::shared`]). Parts in parallel (two
    /// beads) are one way.
    fn way(
        &self,
        from: OurId,
        fed: OurId,
        device: OurId,
        shown: &BTreeMap<OurId, &Branch>,
    ) -> (bool, bool) {
        let none = BTreeSet::new();
        let ways = self.ways.get(&fed).unwrap_or(&none);
        let others = ways.iter().any(|(net, _)| *net != Some(from));
        let holds = |id: &OurId| self.devices.get(id).is_some_and(|d| d.kind.delivers());
        // a part that conducts both ways can stand in the tree the other way round
        let listed = |id: &&OurId| ways.iter().any(|(_, way)| way == *id);
        let first = shown.get(&fed).map(|b| b.device);
        let carrier = first
            .filter(holds)
            .or_else(|| ways.iter().map(|(_, id)| *id).find(holds))
            .or_else(|| self.volts.through.get(&fed).filter(listed).copied())
            .or(first);
        (carrier == Some(device), others)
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
