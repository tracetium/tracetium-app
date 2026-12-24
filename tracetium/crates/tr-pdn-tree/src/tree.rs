//! The power tree of a settings document: every source, what it feeds, and so on down to the loads.
//!
//! A series part without a fixed voltage drop conducts both ways, so it is followed from whichever side is fed; one
//! with a drop (a diode) only from `a` to `b`, or from `b` to `a` where it brings a negative rail on. A series part
//! between a rail and the return ends the branch as a load does: the return feeds nothing, so nothing is followed
//! through it.
//!
//! The tree follows the document only. Whether the document fits the schematic is [`crate::check`]'s question.

use std::collections::{BTreeMap, BTreeSet};

use tr_conn::natural;
use tr_model::our_id::OurId;

use crate::rail::voltages;
use crate::settings::{DeviceKind, NetRole, Pins, PowerDevice, PowerNetwork};

/// A device in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// [`PowerDevice::id`].
    pub device: OurId,
    /// The net the device feeds; `None` for a load and for a series part that leads to the return.
    pub feeds: Option<OurId>,
    /// What draws from that net. Empty when the net is drawn elsewhere in the tree already ([`Branch::again`]).
    pub children: Vec<Branch>,
    /// The net has another feed whose branch shows its children.
    pub again: bool,
}

/// The tree and what does not fit into it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerTree {
    /// One branch per source.
    pub roots: Vec<Branch>,
    /// Devices no source reaches.
    pub unfed: Vec<OurId>,
    /// Nets with more than one feed a source reaches: (net, feeding devices). Redundant supplies do this on purpose.
    pub several_feeds: Vec<(OurId, Vec<OurId>)>,
    /// Regulators and series parts that feed a net they are fed from.
    pub loops: Vec<OurId>,
}

/// The net of a pair that is not the return: `pos`, or `neg` for a negative rail (`pos` on a ground net).
fn hot(doc: &PowerNetwork, pos: &Pins, neg: &Pins) -> OurId {
    let role = |t: &Pins| doc.net(t.net).map(|n| n.role);
    match (role(pos), role(neg)) {
        (Some(NetRole::Ground), Some(NetRole::Supply)) => neg.net,
        _ => pos.net,
    }
}

/// The net a device draws from and the net it feeds.
pub(crate) fn flow(doc: &PowerNetwork, device: &PowerDevice) -> (Option<OurId>, Option<OurId>) {
    match &device.kind {
        DeviceKind::Source { pos, neg, .. } => (None, Some(hot(doc, pos, neg))),
        DeviceKind::Load { pos, neg, .. } => (Some(hot(doc, pos, neg)), None),
        DeviceKind::Series { a, b, .. } => {
            let ground = |t: &Pins| doc.net(t.net).map(|n| n.role) == Some(NetRole::Ground);
            match (ground(a), ground(b)) {
                (true, false) => (Some(b.net), None),
                (false, true) => (Some(a.net), None),
                _ => (Some(a.net), Some(b.net)),
            }
        }
        DeviceKind::Regulator {
            in_pos,
            in_neg,
            out_pos,
            out_neg,
            ..
        } => (
            Some(hot(doc, in_pos, in_neg)),
            Some(hot(doc, out_pos, out_neg)),
        ),
    }
}

/// A series part that conducts both ways.
pub(crate) fn both_ways(device: &PowerDevice) -> bool {
    matches!(
        device.kind,
        DeviceKind::Series {
            v_drop_uv: None | Some(0),
            ..
        }
    )
}

/// A series part between two return nets: part of the way back, not of the tree.
pub(crate) fn in_return(doc: &PowerNetwork, device: &PowerDevice) -> bool {
    let ground = |t: &Pins| doc.net(t.net).map(|n| n.role) == Some(NetRole::Ground);
    matches!(&device.kind, DeviceKind::Series { a, b, .. } if ground(a) && ground(b))
}

struct Builder<'a> {
    /// Devices drawing from a net, in component order.
    from: BTreeMap<OurId, Vec<(&'a PowerDevice, Option<OurId>)>>,
    drawn: BTreeSet<OurId>,
    reached: BTreeSet<OurId>,
    loops: BTreeSet<OurId>,
    feeds: BTreeMap<OurId, Vec<OurId>>,
}

/// Builds the tree. Branches are in natural designator order; the same document gives the same tree.
pub fn build(doc: &PowerNetwork) -> PowerTree {
    let mut devices: Vec<&PowerDevice> =
        doc.devices.iter().filter(|d| !in_return(doc, d)).collect();
    devices.sort_by(|a, b| {
        natural(&a.component.designator, &b.component.designator).then(a.id.cmp(&b.id))
    });
    let mut b = Builder {
        from: BTreeMap::new(),
        drawn: BTreeSet::new(),
        reached: BTreeSet::new(),
        loops: BTreeSet::new(),
        feeds: BTreeMap::new(),
    };
    let volts = voltages(doc);
    let mut sources = Vec::new();
    for d in &devices {
        let (mut draws, mut gives) = flow(doc, d);
        if draws.is_some_and(|a| !both_ways(d) && volts.through.get(&a) == Some(&d.id)) {
            std::mem::swap(&mut draws, &mut gives);
        }
        if let (Some(a), Some(b_side), true) = (draws, gives, both_ways(d)) {
            b.from.entry(b_side).or_default().push((d, Some(a)));
        }
        match draws {
            Some(net) => b.from.entry(net).or_default().push((d, gives)),
            None => sources.push((d.id, gives)),
        }
    }
    let roots = sources
        .into_iter()
        .map(|(id, gives)| b.branch(id, gives, &mut Vec::new()))
        .collect();
    PowerTree {
        roots,
        unfed: devices
            .iter()
            .map(|d| d.id)
            .filter(|id| !b.reached.contains(id))
            .collect(),
        several_feeds: b.feeds.into_iter().filter(|(_, by)| by.len() > 1).collect(),
        loops: b.loops.into_iter().collect(),
    }
}

impl Builder<'_> {
    /// The depth is at most the number of nets: a net expands once.
    fn branch(&mut self, device: OurId, feeds: Option<OurId>, path: &mut Vec<OurId>) -> Branch {
        self.reached.insert(device);
        if let Some(net) = feeds {
            self.feeds.entry(net).or_default().push(device);
        }
        let mut out = Branch {
            device,
            feeds,
            children: Vec::new(),
            again: false,
        };
        let Some(net) = feeds else { return out };
        if path.contains(&net) {
            self.loops.insert(device);
        }
        if !self.drawn.insert(net) {
            out.again = true;
            return out;
        }
        path.push(net);
        // all of them are taken before the first is followed: of two parallel beads neither leads back
        let mut next = self.from.get(&net).cloned().unwrap_or_default();
        next.retain(|(d, _)| self.reached.insert(d.id));
        for (d, gives) in next {
            let child = self.branch(d.id, gives, path);
            out.children.push(child);
        }
        path.pop();
        out
    }
}

impl PowerTree {
    /// The tree as indented lines: designator, kind and the net it feeds. For reports and logs.
    pub fn describe(&self, doc: &PowerNetwork) -> String {
        fn line(out: &mut String, doc: &PowerNetwork, b: &Branch, depth: usize) {
            let device = doc.devices.iter().find(|d| d.id == b.device);
            let (name, kind) = device.map_or(("?", "?"), |d| {
                (d.component.designator.as_str(), d.kind.as_str())
            });
            out.push_str(&format!("{}{name} {kind}", "  ".repeat(depth)));
            if let Some(net) = b.feeds.and_then(|n| doc.net(n)) {
                out.push_str(&format!(" -> {}", net.net));
            }
            out.push_str(if b.again { " (shown above)\n" } else { "\n" });
            for c in &b.children {
                line(out, doc, c, depth + 1);
            }
        }
        let mut out = String::new();
        for r in &self.roots {
            line(&mut out, doc, r, 0);
        }
        out
    }
}
