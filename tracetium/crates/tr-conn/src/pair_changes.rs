//! The Change Differential Pairs rows of the schematic → PCB change list, carried out together: a net belongs to one pair
//! at most, and two pairs can exchange nets in one list.
//!
//! Licence: MIT OR Apache-2.0.
use crate::sync::{Change, ChangeKind};
use std::collections::{BTreeMap, HashMap};
use tr_model::{Board, BoardBuilder, DiffPairId, NetId};

/// The two nets of a pair by name: both known and different.
fn two_nets(board: &Board, positive: &str, negative: &str) -> Result<[NetId; 2], String> {
    let id = |name: &str| {
        let net = board.net_by_name(name).map(|n| n.id);
        net.ok_or_else(|| format!("unknown net {name}"))
    };
    let (p, n) = (id(positive)?, id(negative)?);
    if p == n {
        return Err("a pair needs two different nets".into());
    }
    Ok([p, n])
}

fn taken(board: &Board, net: NetId, pair: &str) -> String {
    let name = board.net_name(Some(net)).unwrap_or_default();
    format!("net {name} is in differential pair {pair} already")
}

/// The two nets of a new pair by name: both known, different, and in no pair of the board.
pub(crate) fn free_nets(
    board: &Board,
    positive: &str,
    negative: &str,
) -> Result<(NetId, NetId), String> {
    let nets = two_nets(board, positive, negative)?;
    for x in board.diff_pairs().iter() {
        if let Some(net) = nets.iter().find(|n| [x.positive, x.negative].contains(n)) {
            return Err(taken(board, *net, &x.name));
        }
    }
    Ok((nets[0], nets[1]))
}

/// Give the pairs of the rows in `rows` their new nets, all at once. A net is free when no pair has it after ALL these
/// changes; a pair whose own row is refused keeps its nets, which can refuse the next one. Returns why a row was refused,
/// by its id.
pub(crate) fn apply<'a>(
    b: &mut BoardBuilder,
    rows: impl Iterator<Item = &'a Change>,
) -> HashMap<u32, String> {
    let mut refused = HashMap::new();
    let mut wanted: BTreeMap<DiffPairId, (u32, [NetId; 2])> = BTreeMap::new();
    for c in rows {
        let ChangeKind::ChangeDiffPair {
            board,
            positive,
            negative,
            ..
        } = &c.kind
        else {
            continue;
        };
        match two_nets(b.board(), positive, negative) {
            Ok(nets) => {
                wanted.insert(*board, (c.id, nets));
            }
            Err(why) => {
                refused.insert(c.id, why);
            }
        }
    }
    // every refusal gives a pair its old nets back, so this ends after as many rounds as there are rows
    loop {
        let after = |x: &tr_model::DiffPair| match wanted.get(&x.id) {
            Some((_, nets)) => *nets,
            None => [x.positive, x.negative],
        };
        let mut clash: Option<(DiffPairId, u32, String)> = None;
        for (pair, (row, nets)) in &wanted {
            // a pair that stays as it is goes before one that changes; of two that change the first one stays
            let holder = b.board().diff_pairs().iter().find_map(|x| {
                let first = !wanted.contains_key(&x.id) || x.id < *pair;
                let net = nets.iter().find(|n| after(x).contains(n))?;
                (x.id != *pair && first).then_some((*net, x.name.clone()))
            });
            if let Some((net, other)) = holder {
                clash = Some((*pair, *row, taken(b.board(), net, &other)));
                break;
            }
        }
        let Some((pair, row, why)) = clash else {
            break;
        };
        wanted.remove(&pair);
        refused.insert(row, why);
    }
    for (pair, (_, [positive, negative])) in wanted {
        if let Some(x) = b.diff_pair_mut(pair) {
            x.positive = positive;
            x.negative = negative;
        }
    }
    refused
}
