//! Automatic length tuning (DESIGN.md §3.102): bring the routed length of several nets into a
//! window by adding meanders to their free track chains – the one-shot counterpart of the
//! interactive tuner ([`crate::tune::tune_chain`] per chain, walkaround only: nothing is pushed).
//!
//! Deterministic: nets in the order given, the chains of a net by their longest straight piece
//! (longest first, ties by the lowest item id); a later net sees the patterns of the earlier ones.

use std::collections::BTreeSet;

use crate::geom::{Coord, PtExt};
use crate::item::{ClearanceProvider, ItemId, NetId, Shape};
use crate::router::Transaction;
use crate::shove::tune_chain_of;
use crate::tune::{tune_chain, MeanderSettings};
use crate::world::World;

/// One net to tune.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TuneJob {
    pub net: NetId,
    /// Routed length of the net now, as the caller measures it (tracks + arcs).
    pub length: f64,
    /// The window the length shall be in; `max` may be infinite.
    pub min: f64,
    pub max: f64,
}

/// How a net ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NetState {
    /// Inside the window (it was, or it is now).
    Inside,
    /// Still shorter than the window by this much: no room for more pattern.
    Short(f64),
    /// Longer than the window by this much: tuning only adds length.
    Long(f64),
    /// The net has no free track a pattern could go on.
    NoTrack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetTune {
    pub net: NetId,
    pub before: f64,
    pub after: f64,
    pub state: NetState,
    /// Chains that got a pattern.
    pub patterns: usize,
}

#[derive(Clone, Debug, Default)]
pub struct AutoTune {
    pub nets: Vec<NetTune>,
    /// Old chains removed, tuned chains added (arc corners in `arcs`).
    pub tx: Transaction,
}

/// At most this many chains of one net get a pattern.
const MAX_CHAINS: usize = 8;

/// Tune every job's net into its window. `settings(net, width)` gives the pattern for a track
/// of that net and width.
pub fn auto_tune(
    world: &World,
    cp: &dyn ClearanceProvider,
    jobs: &[TuneJob],
    settings: &dyn Fn(NetId, Coord) -> MeanderSettings,
) -> AutoTune {
    let mut w = world.clone();
    let mut out = AutoTune::default();
    for job in jobs {
        let mut done = NetTune {
            net: job.net,
            before: job.length,
            after: job.length,
            state: NetState::Inside,
            patterns: 0,
        };
        if job.length > job.max {
            done.state = NetState::Long(job.length - job.max);
            out.nets.push(done);
            continue;
        }
        if job.length >= job.min {
            out.nets.push(done);
            continue;
        }
        // aim at the middle of the window (the minimum when the window has no upper end)
        let aim = if job.max.is_finite() {
            (job.min + job.max) / 2.0
        } else {
            job.min
        };
        // the net's free chains in the BASE board: (longest straight piece, lowest id, a member)
        let mut seen: BTreeSet<ItemId> = BTreeSet::new();
        let mut chains: Vec<(f64, ItemId, Coord)> = Vec::new();
        for it in world.iter() {
            let Shape::Track { width, .. } = it.shape else {
                continue;
            };
            if it.net != job.net || it.locked || seen.contains(&it.id) || w.get(it.id).is_none() {
                continue;
            }
            // (a chord of an imported arc starts no chain of its own; chains span them)
            if world.origin(it.id).is_some_and(|o| o.0 != it.id) {
                continue;
            }
            let Some((chain, _)) = tune_chain_of(&w, it.id) else {
                continue;
            };
            seen.extend(chain.ids.iter().copied());
            let longest = chain
                .path
                .windows(2)
                .map(|p| p[0].dist(p[1]))
                .fold(0.0f64, f64::max);
            let low = chain.ids.iter().copied().min().unwrap_or(it.id);
            chains.push((longest, low, width));
        }
        if chains.is_empty() {
            done.state = NetState::NoTrack;
            out.nets.push(done);
            continue;
        }
        chains.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        for &(_, id, width) in chains.iter().take(MAX_CHAINS) {
            let need = aim - done.after;
            let ms = settings(job.net, width);
            if need <= ms.tolerance {
                break;
            }
            // the chain's present length in the tuner's own measure: a tune to length 0 changes
            // nothing and reports it
            let Some(now) = tune_chain(&w, cp, id, 0.0, &ms) else {
                continue;
            };
            let l0 = now.result.length;
            let Some(t) = tune_chain(&w, cp, id, l0 + need, &ms) else {
                continue;
            };
            let gain = t.result.length - l0;
            // a pattern that would take the net over the window is not placed
            if gain <= ms.tolerance || done.after + gain > job.max {
                continue;
            }
            for r in &t.removed {
                w.remove(*r);
            }
            for a in &t.added {
                w.insert(a.clone());
            }
            out.tx.removed.extend(t.removed.iter().copied());
            out.tx.added.extend(t.added.iter().cloned());
            out.tx.arcs.extend(t.arcs.iter().cloned());
            done.after += gain;
            done.patterns += 1;
        }
        done.state = if done.after + 100.0 >= job.min {
            NetState::Inside
        } else {
            NetState::Short(job.min - done.after)
        };
        out.nets.push(done);
    }
    out.tx.removed.sort_unstable();
    out.tx.removed.dedup();
    out
}
