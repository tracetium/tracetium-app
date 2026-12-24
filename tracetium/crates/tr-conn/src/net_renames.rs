//! Net names of the schematic → PCB change list: when two nets that match crosswise are renamed, and the Change Net
//! Names rows carried out together, so that nets can pass their names on (A takes B while B takes C) or exchange them.
//!
//! Licence: MIT OR Apache-2.0.
use crate::sync::{Change, ChangeKind};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::{Board, BoardBuilder, NetId};

/// Pads as (index of the design component, pad name).
type Members = BTreeSet<(usize, String)>;

/// Of the board nets matched with a design net (`pair_b`), the couples that exchange their names (A takes B, B takes A)
/// only because pins or parts of ONE component were swapped (Q-104): all pads whose net differs are pads of that
/// component. Such nets keep their names and the pins show the swap. When pads of several components change over, the
/// names were exchanged, and renaming keeps the routed copper on its pads. OUR rule, UNVERIFIED for the reference tool.
/// A couple the user matched by hand (`by_hand`) is always renamed.
pub(crate) fn pin_swaps(
    board: &Board,
    pair_b: &BTreeMap<NetId, &str>,
    by_hand: &BTreeSet<NetId>,
    on_board: &BTreeMap<NetId, Members>,
    in_design: &BTreeMap<&str, Members>,
) -> Vec<(NetId, NetId)> {
    let by_name: HashMap<&str, NetId> = board
        .nets()
        .iter()
        .map(|n| (n.name.as_str(), n.id))
        .collect();
    let none = Members::new();
    pair_b
        .iter()
        .filter_map(|(a, takes)| {
            let name = board.net(*a)?.name.as_str();
            let b = *by_name.get(takes)?;
            let exchange = *a < b && pair_b.get(&b).copied() == Some(name);
            (exchange && !by_hand.contains(a) && !by_hand.contains(&b)).then_some((*a, b))
        })
        .filter(|(a, b)| {
            let mut parts: BTreeSet<usize> = BTreeSet::new();
            for net in [a, b] {
                let name = board.net(*net).map_or("", |n| n.name.as_str());
                let have = on_board.get(net).unwrap_or(&none);
                let want = in_design.get(name).unwrap_or(&none);
                parts.extend(have.symmetric_difference(want).map(|(part, _)| *part));
            }
            parts.len() <= 1
        })
        .collect()
}

/// Give the nets of the Change Net Names rows in `rows` their new names, all at once. A name is free when no net has it
/// after ALL these renames; a net whose own row is refused keeps its name, which can refuse the next one. Returns why a
/// row was refused, by its id.
pub(crate) fn apply<'a>(
    b: &mut BoardBuilder,
    rows: impl Iterator<Item = &'a Change>,
) -> HashMap<u32, String> {
    let mut wanted: BTreeMap<NetId, (u32, &str)> = BTreeMap::new();
    for c in rows {
        if let ChangeKind::ChangeNetName { board, to, .. } = &c.kind {
            if !to.is_empty() && b.board().net(*board).is_some() {
                wanted.insert(*board, (c.id, to));
            }
        }
    }
    let mut refused = HashMap::new();
    // who holds a name in the end; every refusal gives one name back to its net
    let mut holder: HashMap<String, NetId> = HashMap::new();
    let mut back: Vec<NetId> = Vec::new();
    for n in b.board().nets().iter() {
        if !wanted.contains_key(&n.id) {
            holder.insert(n.name.clone(), n.id);
        }
    }
    for (net, (_, to)) in &wanted {
        if holder.contains_key(*to) {
            back.push(*net);
        } else {
            holder.insert(to.to_string(), *net);
        }
    }
    while let Some(net) = back.pop() {
        let Some((id, to)) = wanted.remove(&net) else {
            continue;
        };
        refused.insert(id, format!("net {to} exists already"));
        let old = b.board().net(net).map_or("", |n| n.name.as_str());
        // the net keeps its name: one that was to take it cannot
        if let Some(other) = holder.insert(old.to_string(), net) {
            back.push(other);
        }
    }
    for (net, (_, to)) in wanted {
        if let Some(n) = b.net_mut(net) {
            n.name = to.to_string();
        }
    }
    refused
}
