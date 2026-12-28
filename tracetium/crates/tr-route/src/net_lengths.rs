//! The routed length of every net of a board in one pass (Reports › Net Lengths).
//!
//! [`crate::model::routed_length`] and [`crate::model::via_length`] walk the whole board for one net; a table of all
//! nets would walk it once per net. The numbers here follow the same definition, with one difference: the tracks a
//! hatched pour is made of are copper of an area, not a route, and are left out.
use std::collections::BTreeMap;

use tr_model::units::Point;
use tr_model::{Board, Layer, NetId};

use crate::geom::PtExt;
use crate::model::copper_depths;

/// Length of one net, in tr-model units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NetLength {
    /// Tracks and arcs along their centre lines.
    pub routed: f64,
    /// What the vias add: the stack distance between the outermost layers the route uses at each via.
    pub in_vias: f64,
    /// Vias of the net.
    pub vias: usize,
}

impl NetLength {
    /// Route and vias together, the length the tuner measures.
    pub fn total(&self) -> f64 {
        self.routed + self.in_vias
    }
}

/// The length of every net that has a track, an arc or a via.
pub fn net_lengths(board: &Board) -> BTreeMap<NetId, NetLength> {
    let mut out: BTreeMap<NetId, NetLength> = BTreeMap::new();
    let mut ends: BTreeMap<NetId, Vec<(Point, u8)>> = BTreeMap::new();
    let mut piece = |net: Option<NetId>, layer: Layer, length: f64, tips: [Point; 2]| {
        let Some(net) = net else { return };
        out.entry(net).or_default().routed += length;
        if let Layer::Copper(l) = layer {
            ends.entry(net).or_default().extend(tips.map(|p| (p, l)));
        }
    };
    for t in board.tracks().iter().filter(|t| t.pour.is_none()) {
        piece(t.net, t.layer, t.start.dist(t.end), [t.start, t.end]);
    }
    for a in board.arcs().iter() {
        let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
        let sweep = if sweep == 0.0 { 360.0 } else { sweep };
        let length = a.radius as f64 * sweep.to_radians();
        piece(a.net, a.layer, length, [a.start_point(), a.end_point()]);
    }
    for e in ends.values_mut() {
        e.sort_unstable_by_key(|(p, _)| p.x);
    }
    let depth = copper_depths(board);
    for v in board.vias().iter() {
        let Some(net) = v.net else { continue };
        let sum = out.entry(net).or_default();
        sum.vias += 1;
        let Some(ends) = ends.get(&net) else { continue };
        // only the ends within the via's land in x are looked at
        let reach = v.diameter / 2 + 1;
        let first = ends.partition_point(|(p, _)| p.x < v.position.x.saturating_sub(reach));
        let used = ends[first..]
            .iter()
            .take_while(|(p, _)| p.x <= v.position.x.saturating_add(reach))
            .filter(|(p, l)| v.spans(*l) && p.dist(v.position) <= v.diameter as f64 / 2.0)
            .map(|(_, l)| *l);
        let Some((low, high)) = used.fold(None, |span: Option<(u8, u8)>, l| {
            Some(span.map_or((l, l), |(a, b)| (a.min(l), b.max(l))))
        }) else {
            continue;
        };
        if let (Some(a), Some(b)) = (depth.get(&low), depth.get(&high)) {
            sum.in_vias += (b - a).abs();
        }
    }
    out
}
