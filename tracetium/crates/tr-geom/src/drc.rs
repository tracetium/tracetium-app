//! Clearance / DRC primitives for tr-check: all-pairs on a layer via the
//! index, reporting violating pairs with location and actual distance.

use crate::board::{same_net, GeomBoard, Obj};
use crate::dist::{core_dist_below, core_witness_at};
use crate::index::{LayerId, ObjId};
use crate::shape::{BBox, Coord, Pt};

#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    pub layer: LayerId,
    pub a: ObjId,
    pub b: ObjId,
    /// Actual edge-to-edge distance (model units, 0 = touching/overlap).
    pub actual: f64,
    pub required: Coord,
    pub at: Pt,
}

/// Clearance rule: required gap between two objects on a copper layer, or
/// `None` if the pair is exempt (e.g. same net). `max_rule` must bound every
/// returned value.
pub trait ClearanceRule {
    fn required(&self, a: &Obj, b: &Obj, layer: LayerId) -> Option<Coord>;
    fn max_rule(&self) -> Coord;
    /// Clearance between `hole`'s drill on `layer` (a [`crate::board::Part::hole`]
    /// part: RefEDA object kind "Hole") and `b` – rules with a per object-kind
    /// table use its "Hole" entry (DESIGN.md §6v). Default: [`Self::required`].
    fn required_hole(&self, hole: &Obj, b: &Obj, layer: LayerId) -> Option<Coord> {
        self.required(hole, b, layer)
    }
}

/// Same-net exempt, one gap for everything else ("no net" never matches).
pub struct UniformClearance(pub Coord);
impl ClearanceRule for UniformClearance {
    fn required(&self, a: &Obj, b: &Obj, _layer: LayerId) -> Option<Coord> {
        if same_net(a.net, b.net) {
            None
        } else {
            Some(self.0)
        }
    }
    fn max_rule(&self) -> Coord {
        self.0
    }
}

/// Check one pair on `layer`; returns a violation if the gap is below the rule.
pub fn check_pair(
    board: &GeomBoard,
    layer: LayerId,
    a: ObjId,
    b: ObjId,
    rule: &dyn ClearanceRule,
) -> Option<Violation> {
    let (oa, ob) = (board.get(a)?, board.get(b)?);
    let (pa, pb) = (oa.part_on(layer)?, ob.part_on(layer)?);
    // a drill hole (npth or plated barrel without land) takes the "Hole"
    // object-kind clearance; hole to hole is check_hole_to_hole's
    let req = if pa.hole != pb.hole {
        let ((h, ph), c) = if pa.hole {
            ((oa, pa), ob)
        } else {
            ((ob, pb), oa)
        };
        match rule.required_hole(h, c, layer) {
            Some(r) => r,
            // a non-plated hole needs clearance from its own net too, and so
            // does a barrel without land from a pour of its net (pours do not
            // connect there: RefEDA DRC, main's R3 finding 3)
            None if ph.npth
                || (c.kind == crate::board::Kind::Pour && !crate::plane::is_plane_id(c.id)) =>
            {
                rule.required_hole(&h.rule_view_no_net(), c, layer)?
            }
            None => return None,
        }
    } else {
        match rule.required(oa, ob, layer) {
            Some(r) => r,
            None if pa.npth != pb.npth => {
                let (h, c) = if pa.npth { (oa, ob) } else { (ob, oa) };
                rule.required(&h.rule_view_no_net(), c, layer)?
            }
            None => return None,
        }
    };
    if pa.npth && pb.npth {
        return None;
    }
    let (ca, cb) = (&pa.core, &pb.core);
    // strictly below the rule is a violation; equal is OK (integer rules)
    let limit = req as f64 - 1e-6 + ca.r + cb.r;
    let d = core_dist_below(ca, cb, limit)?;
    let raw = d - ca.r - cb.r;
    if raw < req as f64 - 1e-6 {
        Some(Violation {
            layer,
            a,
            b,
            actual: raw.max(0.0),
            required: req,
            at: core_witness_at(ca, cb, d),
        })
    } else {
        None
    }
}

/// All violating pairs on one layer, sorted by (a, b) => deterministic.
pub fn check_layer(board: &GeomBoard, layer: LayerId, rule: &dyn ClearanceRule) -> Vec<Violation> {
    let mut out = Vec::new();
    board.index.candidate_pairs(layer, rule.max_rule(), |a, b| {
        if let Some(v) = check_pair(board, layer, a, b, rule) {
            out.push(v);
        }
    });
    out.sort_unstable_by_key(|v| (v.a, v.b));
    out
}

/// All layers.
pub fn check_board(board: &GeomBoard, rule: &dyn ClearanceRule) -> Vec<Violation> {
    (0..board.n_layers)
        .flat_map(|l| check_layer(board, l, rule))
        .collect()
}

/// All layers in parallel (scoped std threads over chunks of each layer's
/// objects; each pair is found from its smaller id). Output identical to
/// [`check_board`].
pub fn check_board_par(board: &GeomBoard, rule: &(dyn ClearanceRule + Sync)) -> Vec<Violation> {
    const CHUNK: usize = 512;
    let m = rule.max_rule();
    let mut jobs: Vec<(LayerId, Vec<(ObjId, crate::shape::BBox)>)> = Vec::new();
    for l in 0..board.n_layers {
        let mut items: Vec<(ObjId, crate::shape::BBox)> = board
            .iter()
            .filter_map(|o| {
                board
                    .index
                    .placement(o.id)
                    .and_then(|p| p.on(l))
                    .map(|b| (o.id, b))
            })
            .collect();
        items.sort_unstable_by_key(|x| x.0);
        for c in items.chunks(CHUNK) {
            jobs.push((l, c.to_vec()));
        }
    }
    let parts = crate::tiled::par_map(jobs.len(), |k| {
        let (l, items) = &jobs[k];
        let mut out = Vec::new();
        for &(id, bb) in items {
            for other in board.index.query_box(*l, bb.inflate(m)) {
                if other > id {
                    if let Some(v) = check_pair(board, *l, id, other, rule) {
                        out.push(v);
                    }
                }
            }
        }
        out
    });
    let mut per_layer: Vec<Vec<Violation>> = vec![Vec::new(); board.n_layers as usize];
    for (k, v) in parts.into_iter().enumerate() {
        per_layer[jobs[k].0 as usize].extend(v);
    }
    per_layer
        .into_iter()
        .flat_map(|mut v| {
            v.sort_unstable_by_key(|x| (x.a, x.b));
            v
        })
        .collect()
}

/// Incremental: violations involving `id` on all its layers (after a move).
pub fn check_object(board: &GeomBoard, id: ObjId, rule: &dyn ClearanceRule) -> Vec<Violation> {
    let Some(o) = board.get(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for part in &o.parts {
        let bb = part.core.bbox().inflate(rule.max_rule());
        for l in part.layers.iter().filter(|l| *l < board.n_layers) {
            for other in board.index.query_box(l, bb) {
                if other == id {
                    continue;
                }
                let (a, b) = if id < other { (id, other) } else { (other, id) };
                if let Some(v) = check_pair(board, l, a, b, rule) {
                    out.push(v);
                }
            }
        }
    }
    out.sort_by_key(|v| (v.layer, v.a, v.b));
    out
}

/// Key of a violation: (a, b, layer) with a < b.
pub type ViolationKey = (ObjId, ObjId, LayerId);

/// Online (incremental) clearance DRC for the editor: the full violation set
/// kept current per edit by re-checking only the touched objects – or, for big
/// objects such as pour fills, only the pairs near the regions that changed.
/// After any sequence of updates the set equals a fresh [`check_board`].
#[derive(Default)]
pub struct OnlineDrc {
    viol: std::collections::BTreeMap<ViolationKey, Violation>,
    by_obj: std::collections::HashMap<ObjId, std::collections::BTreeSet<ViolationKey>>,
    /// keys inserted or removed since the last [`OnlineDrc::take_log`]
    /// (only while logging is on)
    log: Option<Vec<ViolationKey>>,
}

impl OnlineDrc {
    pub fn full(board: &GeomBoard, rule: &dyn ClearanceRule) -> Self {
        let mut s = OnlineDrc::default();
        for v in check_board(board, rule) {
            s.insert(v);
        }
        s
    }

    fn insert(&mut self, v: Violation) {
        let k = (v.a, v.b, v.layer);
        if let Some(l) = self.log.as_mut() {
            l.push(k);
        }
        self.by_obj.entry(v.a).or_default().insert(k);
        self.by_obj.entry(v.b).or_default().insert(k);
        self.viol.insert(k, v);
    }

    fn remove_key(&mut self, k: ViolationKey) {
        if self.viol.remove(&k).is_some() {
            if let Some(l) = self.log.as_mut() {
                l.push(k);
            }
            for id in [k.0, k.1] {
                if let Some(s) = self.by_obj.get_mut(&id) {
                    s.remove(&k);
                    if s.is_empty() {
                        self.by_obj.remove(&id);
                    }
                }
            }
        }
    }

    /// Re-check objects that were added, moved, reshaped, re-netted or
    /// removed (ids from `model::sync_changes` / the journal).
    pub fn update(&mut self, board: &GeomBoard, rule: &dyn ClearanceRule, ids: &[ObjId]) {
        for id in ids {
            let keys: Vec<ViolationKey> = self
                .by_obj
                .get(id)
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            for k in keys {
                self.remove_key(k);
            }
        }
        for id in ids {
            for v in check_object(board, *id, rule) {
                if !self.viol.contains_key(&(v.a, v.b, v.layer)) {
                    self.insert(v);
                }
            }
        }
    }

    /// Re-check a big object (pour fill) only where it changed: pairs with
    /// objects whose clearance reach meets one of `regions`. Elsewhere its
    /// copper within any rule distance of other objects is unchanged, so their
    /// violations (and actual distances) are too.
    pub fn update_region(
        &mut self,
        board: &GeomBoard,
        rule: &dyn ClearanceRule,
        id: ObjId,
        regions: &[BBox],
    ) {
        let Some(o) = board.get(id) else {
            let keys: Vec<ViolationKey> = self
                .by_obj
                .get(&id)
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();
            for k in keys {
                self.remove_key(k);
            }
            return;
        };
        let m = rule.max_rule();
        let mut others: std::collections::BTreeSet<(LayerId, ObjId)> = Default::default();
        for part in &o.parts {
            for l in part.layers.iter().filter(|l| *l < board.n_layers) {
                for r in regions {
                    for other in board.index.query_box(l, r.inflate(m)) {
                        if other != id {
                            others.insert((l, other));
                        }
                    }
                }
            }
        }
        // stale entries: on a layer the object no longer has, or with a re-checked partner
        let keys: Vec<ViolationKey> = self
            .by_obj
            .get(&id)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        for k in keys {
            let other = if k.0 == id { k.1 } else { k.0 };
            if o.part_on(k.2).is_none() || others.contains(&(k.2, other)) {
                self.remove_key(k);
            }
        }
        for (l, other) in others {
            let (a, b) = if id < other { (id, other) } else { (other, id) };
            if let Some(v) = check_pair(board, l, a, b, rule) {
                self.insert(v);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.viol.len()
    }

    pub fn is_empty(&self) -> bool {
        self.viol.is_empty()
    }

    /// Violations sorted by (a, b, layer).
    pub fn violations(&self) -> impl Iterator<Item = &Violation> + '_ {
        self.viol.values()
    }

    /// Start recording the keys of inserted / removed violations (for
    /// change deltas); [`OnlineDrc::take_log`] drains them.
    pub fn enable_log(&mut self) {
        self.log.get_or_insert_with(Vec::new);
    }

    /// Keys touched since the last call (sorted, each once; a key may be
    /// present again with new values). Empty when logging is off.
    pub fn take_log(&mut self) -> Vec<ViolationKey> {
        let mut v = self.log.as_mut().map(std::mem::take).unwrap_or_default();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn get(&self, k: &ViolationKey) -> Option<&Violation> {
        self.viol.get(k)
    }

    pub fn involving(&self, id: ObjId) -> impl Iterator<Item = &Violation> + '_ {
        self.by_obj
            .get(&id)
            .into_iter()
            .flat_map(move |s| s.iter().map(move |k| &self.viol[k]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{GeomBoard, Kind, Obj};
    use crate::index::LayerMask;
    use crate::shape::*;
    use tr_model::NetId;

    fn trk(id: u64, net: u64, y: Coord) -> Obj {
        Obj::single(
            id,
            Kind::Track,
            LayerMask::single(0),
            Some(NetId(net)),
            Shape::Capsule {
                a: Pt::new(0, y),
                b: Pt::new(10 * MM, y),
                hw: 100 * UM,
            },
        )
    }

    #[test]
    fn finds_exactly_the_close_pair() {
        let b = GeomBoard::new(
            1,
            BBox::around(Pt::new(0, 0), 20 * MM, 20 * MM),
            vec![
                trk(0, 1, 0),
                trk(1, 2, 350 * UM),
                trk(2, 3, 2 * MM),
                trk(3, 1, -300 * UM),
            ],
        );
        let v = check_board(&b, &UniformClearance(200 * UM));
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!((v[0].a, v[0].b), (0, 1));
        assert!((v[0].actual - (150 * UM) as f64).abs() < 1e-6);
        assert_eq!(v[0].at.y, 175 * UM);
        // brute force agrees
        let mut brute = 0;
        for i in 0..4 {
            for j in i + 1..4 {
                brute += check_pair(&b, 0, i, j, &UniformClearance(200 * UM)).is_some() as usize;
            }
        }
        assert_eq!(brute, 1);
        assert_eq!(check_object(&b, 1, &UniformClearance(200 * UM)).len(), 1);
    }

    #[test]
    fn no_net_objects_clear_each_other() {
        let mut a = trk(0, 1, 0);
        let mut c = trk(1, 1, 300 * UM);
        a.net = None;
        c.net = None;
        let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), 20 * MM, 20 * MM), vec![a, c]);
        assert_eq!(check_board(&b, &UniformClearance(200 * UM)).len(), 1);
    }
}
