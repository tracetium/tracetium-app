//! Members of the net classes in a change order (QUEUE Q-487): a class of the design can list nets that never reach the
//! board – all members a bus label names, the net of an unconnected pin. The board's class keeps them by their names
//! ([`NetClass::absent`]), so nothing is left to do after a transfer.
//!
//! Licence: MIT OR Apache-2.0.

use crate::classes::DesignClass;
use crate::Netlist;
use std::collections::HashSet;
use tr_model::{Board, BoardBuilder, NetClass, NetId};

/// The members of the board's class `b` once the rows already in the list are done: a net that goes stays by its name
/// when the design's class `c` still lists it.
pub(crate) fn after_the_rows(
    board: &Board,
    b: &NetClass,
    c: &DesignClass,
    gone: &HashSet<NetId>,
    name_after: &dyn Fn(NetId) -> Option<String>,
) -> Vec<String> {
    let kept = |n: &&NetId| {
        !gone.contains(n) || board.net(**n).is_some_and(|x| c.members.contains(&x.name))
    };
    let nets = b.nets.iter().filter(kept).filter_map(|n| name_after(*n));
    let mut seen = HashSet::new();
    nets.chain(b.absent.iter().cloned())
        .filter(|m| seen.insert(m.clone()))
        .collect()
}

/// Take `member` out of the net class `class`, whether the board has its net or not.
pub(crate) fn remove(b: &mut BoardBuilder, class: &str, member: &str) {
    let net = b.board().net_by_name(member).map(|n| n.id);
    let mut classes = b.board().net_classes().iter();
    let id = classes.find(|c| c.name == *class).map(|c| c.id);
    if let Some(c) = id.and_then(|id| b.net_class_mut(id)) {
        c.nets.retain(|n| Some(*n) != net);
        c.absent.retain(|a| a != member);
    }
}

/// Add `member` to the net class `class`; `transferred` = the nets the design brings to the board.
pub(crate) fn add(
    b: &mut BoardBuilder,
    class: &str,
    member: &str,
    transferred: &HashSet<&str>,
) -> Result<(), String> {
    let net = b.board().net_by_name(member).map(|n| n.id);
    if net.is_none() && transferred.contains(member) {
        return Err(format!("unknown net {member}"));
    }
    let mut classes = b.board().net_classes().iter();
    let id = classes
        .find(|c| c.name == *class)
        .map(|c| c.id)
        .ok_or_else(|| format!("unknown net class {class}"))?;
    if let Some(c) = b.net_class_mut(id) {
        match net {
            Some(n) if !c.nets.contains(&n) => c.nets.push(n),
            None if !c.absent.iter().any(|a| a == member) => c.absent.push(member.to_string()),
            _ => {}
        }
    }
    Ok(())
}

/// Remove the net `net`; the classes the design lists it in keep its name.
pub(crate) fn remove_net(design: &Netlist, b: &mut BoardBuilder, net: NetId) -> Result<(), String> {
    let name = b.board().net(net).map(|n| n.name.clone());
    let name = name.ok_or("net is gone")?;
    let lists = |class: &NetClass| {
        let mut of = design.classes.net_classes.iter();
        of.any(|c| c.name == class.name && c.members.contains(&name))
    };
    let classes = b.board().net_classes().iter();
    let keep: Vec<_> = classes
        .filter(|c| c.nets.contains(&net) && lists(c))
        .map(|c| c.id)
        .collect();
    b.remove(net).ok_or("net is gone")?;
    for id in keep {
        if let Some(c) = b.net_class_mut(id) {
            c.absent.push(name.clone());
        }
    }
    Ok(())
}
