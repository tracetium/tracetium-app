//! Net names of the schematic → PCB change list: when two nets that match crosswise are renamed, and the Change Net
//! Names rows carried out together, so that nets can pass their names on (A takes B while B takes C) or exchange them.
//!
//! Licence: MIT OR Apache-2.0.
use crate::sync::{Change, ChangeKind, ClassKind, Probe, SyncOptions};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::{Board, BoardBuilder, NetId};

/// Pads as (index of the design component, pad name).
type Members = BTreeSet<(usize, String)>;

/// Of the board nets matched with a design net (`pair_b`), the couples that exchange their names (A takes B, B takes A)
/// only because pins or parts of ONE component were swapped (Q-104). Such nets keep their names and the pins show the
/// swap. Every other exchange is a rename, which keeps the routed copper on its pads (the reference tool does that also
/// when all the pads belong to one component, measured). It is a swap when all pads that go from one of the two nets to
/// the other are pads of one component, and
/// - another pad stays on one of the two nets, so that net is the same net still; or
/// - neither net has any copper. The board is the same either way then, and a swap can be taken back into the sheet.
///
/// A couple the user matched by hand (`by_hand`) is always renamed. Where the project ignores Change Net Names
/// (`renames` off), every exchange is done with the pins.
pub(crate) fn pin_swaps(
    board: &Board,
    pair_b: &BTreeMap<NetId, &str>,
    by_hand: &BTreeSet<NetId>,
    on_board: &BTreeMap<NetId, Members>,
    in_design: &BTreeMap<&str, Members>,
    renames: bool,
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
            (*a < b && pair_b.get(&b).copied() == Some(name)).then_some((*a, b))
        })
        .filter(|(a, b)| {
            if !renames {
                return true;
            }
            if by_hand.contains(a) || by_hand.contains(b) {
                return false;
            }
            // the pads that are on one net and belong to the design net the other one is named after
            let over = [a, b].into_iter().flat_map(|net| {
                let have = on_board.get(net).unwrap_or(&none);
                let want = pair_b.get(net).and_then(|name| in_design.get(name));
                have.intersection(want.unwrap_or(&none))
            });
            if over.map(|(part, _)| *part).collect::<BTreeSet<_>>().len() > 1 {
                return false;
            }
            let stays = [a, b].into_iter().any(|net| {
                let have = on_board.get(net).unwrap_or(&none);
                let same = board.net(*net).and_then(|n| in_design.get(n.name.as_str()));
                !have.is_disjoint(same.unwrap_or(&none))
            });
            stays || !(has_copper(board, *a) || has_copper(board, *b))
        })
        .collect()
}

/// Does the net have copper besides its pads?
fn has_copper(board: &Board, net: NetId) -> bool {
    let on = |n: Option<NetId>| n == Some(net);
    board.tracks().iter().any(|x| on(x.net))
        || board.arcs().iter().any(|x| on(x.net))
        || board.vias().iter().any(|x| on(x.net))
        || board.fills().iter().any(|x| on(x.net))
        || board.regions().iter().any(|x| on(x.net))
        || board.polygons().iter().any(|x| on(x.net))
}

/// Take the rows out of the list that ECO Generation ignores (Q-104). Returns why the board does not have a net under
/// the design's name then, by that name: another net of the board can have it, and no row may take that one for it.
pub(crate) fn leave_out(
    kinds: &mut Vec<(ChangeKind, Option<Probe>)>,
    opts: &SyncOptions,
) -> BTreeMap<String, String> {
    let ignored = "is ignored (Project Options › ECO Generation)";
    let mut nets = BTreeMap::new();
    kinds.retain(|(k, _)| {
        let keep = opts.eco_allowed(k);
        match k {
            ChangeKind::ChangeNetName { from, to, .. } if !keep => {
                nets.insert(
                    to.clone(),
                    format!(
                        "net {from} keeps its name instead of {to}: Change Net Names {ignored}"
                    ),
                );
            }
            ChangeKind::AddNet { name } if !keep => {
                nets.insert(
                    name.clone(),
                    format!("net {name} is not added: Add Nets {ignored}"),
                );
            }
            _ => {}
        }
        keep
    });
    nets
}

/// Why the row cannot be carried out: it names a net the board does not have under that name ([`leave_out`]).
pub(crate) fn without_net(
    kind: &ChangeKind,
    left_out: &BTreeMap<String, String>,
) -> Option<String> {
    let nets: [Option<&String>; 2] = match kind {
        ChangeKind::AddPinToNet { net, .. }
        | ChangeKind::AddRule {
            net,
            net_class: None,
            ..
        } => [Some(net), None],
        ChangeKind::AddClassMember { kind, member, .. }
        | ChangeKind::RemoveClassMember { kind, member, .. }
            if *kind == ClassKind::Net =>
        {
            [Some(member), None]
        }
        ChangeKind::AddDiffPair {
            positive, negative, ..
        }
        | ChangeKind::ChangeDiffPair {
            positive, negative, ..
        } => [Some(positive), Some(negative)],
        _ => return None,
    };
    let mut why = nets.into_iter().flatten().filter_map(|n| left_out.get(n));
    why.next().cloned()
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
