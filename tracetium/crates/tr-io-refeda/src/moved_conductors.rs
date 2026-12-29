//! `CustomReliefs`: the places of thermal relief conductors moved by hand (Q-438). A text record names its pad or via
//! (`OBJECTID` + `PRIMITIVEINDEX`) and has a group `LAYERTORELIEF<n>` per layer with every conductor of the land as
//! `CR<k>_INDEX` (side of the outline) and `CR<k>_PARAM` (0 to 1 along it). Measured in the reference tool 26.10.1: the
//! group of a simple pad or a via is `TOP`, for a pad on the bottom side too, and holds for all its layers.
use std::collections::HashMap;
use tr_model::sch::Props;
use tr_model::{BoardBuilder, ConductorPoint, PadShape, PadShapeKind, PadStack};

pub(crate) type Points = Vec<ConductorPoint>;

/// Sides of a round land: its quarters.
pub(crate) const ROUND_SIDES: u8 = 4;
/// A land has at most 8 sides; a file that lists far more conductors is damaged.
const MOST_POINTS: usize = 256;

/// Points by record number.
#[derive(Default)]
pub(crate) struct Moved {
    pads: HashMap<usize, Points>,
    vias: HashMap<usize, Points>,
}

impl Moved {
    /// Records that cannot be read are left out; the pad or via then reports that its conductors are drawn unmoved.
    pub(crate) fn read(data: &[u8]) -> Moved {
        let mut out = Moved::default();
        for record in crate::unicode_keys::text_records(data) {
            let to = match record.get("OBJECTID") {
                Some("Pad") => &mut out.pads,
                Some("Via") => &mut out.vias,
                _ => continue,
            };
            let index = record.get("PRIMITIVEINDEX").and_then(|v| v.parse().ok());
            if let (Some(index), Some(points)) = (index, points(&record)) {
                to.insert(index, points);
            }
        }
        out
    }

    pub(crate) fn pad(&mut self, record: usize) -> Option<Points> {
        self.pads.remove(&record)
    }

    pub(crate) fn via(&mut self, record: usize) -> Option<Points> {
        self.vias.remove(&record)
    }
}

/// Whether `key` says where a conductor of the first group is; in any case, as [`Props::get`] finds it.
fn is_conductor(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    key.strip_prefix("LAYERTORELIEF0CR")
        .is_some_and(|rest| rest.ends_with("_INDEX") || rest.ends_with("_PARAM"))
}

/// `None` = not a single group of the top layer, a value out of range, or a list with something missing.
fn points(record: &Props) -> Option<Points> {
    if record.get("LAYERTORELIEF0LAYER") != Some("TOP")
        || record.get("LAYERTORELIEF1LAYER").is_some()
    {
        return None;
    }
    let listed = record.0.iter().filter(|(key, _)| is_conductor(key)).count();
    if listed > 2 * MOST_POINTS || listed % 2 != 0 {
        return None;
    }
    let mut out = Points::new();
    // every key of the list belongs to a conductor counted from 0: a gap or half a conductor is damage
    for k in 0..listed / 2 {
        let of = |name: &str| record.get(&format!("LAYERTORELIEF0CR{k}_{name}"));
        let at: f64 = of("PARAM")?.parse().ok()?;
        if !(0.0..=1.0).contains(&at) {
            return None;
        }
        let edge = of("INDEX")?.parse().ok()?;
        out.push(ConductorPoint { edge, at });
    }
    Some(out)
}

/// How many sides the outline of a simple pad has; `None` = a shape whose sides are not measured.
pub(crate) fn sides(p: &tr_model::Pad) -> Option<u8> {
    let (PadStack::Smd { shape, .. } | PadStack::Through { top: shape, .. }) = &p.stack;
    let PadShape::Simple {
        kind,
        size_x,
        size_y,
        ..
    } = shape
    else {
        return None;
    };
    match kind {
        PadShapeKind::Round if size_x == size_y => Some(ROUND_SIDES),
        PadShapeKind::Round => Some(6),
        PadShapeKind::Rect => Some(4),
        // without straight ends it counts as an oval or a circle
        PadShapeKind::RoundedRect { radius_pct: 100.. } if size_x == size_y => Some(ROUND_SIDES),
        PadShapeKind::RoundedRect { radius_pct: 100.. } => Some(6),
        PadShapeKind::RoundedRect { .. } | PadShapeKind::Octagon => Some(8),
        PadShapeKind::Chamfered { .. } => None,
    }
}

/// A pad with a custom shape has sides of its own, which are not measured: it keeps its unmoved conductors.
pub(crate) fn leave_custom_shapes(b: &mut BoardBuilder, skipped: &mut Vec<String>) {
    let shaped: Vec<_> = b.board().regions().iter().filter_map(|r| r.pad).collect();
    for id in shaped {
        let moved = b
            .board()
            .pad(id)
            .is_some_and(|p| !p.conductor_points.is_empty());
        if let (true, Some(p)) = (moved, b.pad_mut(id)) {
            p.conductor_points.clear();
            skipped.push(crate::own_connect::not_moved("pad"));
        }
    }
}
