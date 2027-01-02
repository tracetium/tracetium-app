//! Per-layer spatial index (R*-tree, `rstar`, MIT OR Apache-2.0) with
//! incremental insert / remove / update and box, point and nearest queries.
//!
//! The index stores only `(bbox, ObjId)` per copper layer; exact geometry lives
//! in the object store and is consulted for refinement (nearest, clearance).
//! An object may have a different bbox per layer (through pads with
//! top/mid/bottom shapes, vias with per-layer lands): it is placed as a list
//! of `(LayerMask, BBox)` parts with disjoint masks.

use crate::shape::{BBox, Coord, Pt};
use rstar::primitives::{GeomWithData, Rectangle};
use rstar::{RTree, AABB};
use std::collections::HashMap;

/// Object id = `tr_model::ObjectId.0` (unique across kinds, never reused).
pub type ObjId = u64;
pub type LayerId = u8;

/// Bit set of copper layers (up to 64).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct LayerMask(pub u64);

impl LayerMask {
    pub fn single(l: LayerId) -> Self {
        Self(1 << l)
    }
    pub fn all(n: u8) -> Self {
        Self(if n >= 64 { u64::MAX } else { (1u64 << n) - 1 })
    }
    pub fn has(self, l: LayerId) -> bool {
        self.0 & (1 << l) != 0
    }
    pub fn iter(self) -> impl Iterator<Item = LayerId> {
        (0..64u8).filter(move |l| self.has(*l))
    }
}

/// Tree coordinates are f64 (exact for |units| < 2^53, i.e. ±90 km). rstar's integer path
/// overflows in area/margin heuristics for empty envelopes after removals
/// (observed panic "This is a bug in rstar" with i64), so we store f64.
pub type Entry = GeomWithData<Rectangle<[f64; 2]>, ObjId>;

fn entry(b: BBox, id: ObjId) -> Entry {
    GeomWithData::new(
        Rectangle::from_corners(
            [b.min.x as f64, b.min.y as f64],
            [b.max.x as f64, b.max.y as f64],
        ),
        id,
    )
}

fn aabb(b: BBox) -> AABB<[f64; 2]> {
    AABB::from_corners(
        [b.min.x as f64, b.min.y as f64],
        [b.max.x as f64, b.max.y as f64],
    )
}

/// Per-layer placement of one object: disjoint layer masks with their bbox
/// (most objects have exactly one part).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Placement(pub Vec<(LayerMask, BBox)>);

impl Placement {
    pub fn one(m: LayerMask, b: BBox) -> Self {
        Placement(vec![(m, b)])
    }
    pub fn mask(&self) -> LayerMask {
        LayerMask(self.0.iter().fold(0, |a, (m, _)| a | m.0))
    }
    pub fn on(&self, l: LayerId) -> Option<BBox> {
        self.0.iter().find(|(m, _)| m.has(l)).map(|(_, b)| *b)
    }
    pub fn bbox(&self) -> Option<BBox> {
        self.0.iter().map(|x| x.1).reduce(|a, b| a.union(b))
    }
}

#[derive(Default)]
pub struct SpatialIndex {
    layers: Vec<RTree<Entry>>,
    placed: HashMap<ObjId, Placement>,
}

impl SpatialIndex {
    pub fn new(n_layers: u8) -> Self {
        Self {
            layers: (0..n_layers).map(|_| RTree::new()).collect(),
            placed: HashMap::new(),
        }
    }

    /// Bulk build (O(n log n), better tree quality than repeated inserts).
    pub fn bulk(n_layers: u8, items: impl Iterator<Item = (ObjId, Placement)>) -> Self {
        let mut per: Vec<Vec<Entry>> = (0..n_layers).map(|_| Vec::new()).collect();
        let mut placed = HashMap::new();
        for (id, p) in items {
            for (m, b) in &p.0 {
                for l in m.iter().filter(|l| *l < n_layers) {
                    per[l as usize].push(entry(*b, id));
                }
            }
            placed.insert(id, p);
        }
        Self {
            layers: per.into_iter().map(RTree::bulk_load).collect(),
            placed,
        }
    }

    /// Drop / set a placement without its trees; [`SpatialIndex::rebuild_layers`] of its layers has to follow.
    pub(crate) fn forget(&mut self, id: ObjId) {
        self.placed.remove(&id);
    }
    pub(crate) fn note(&mut self, id: ObjId, p: Placement) {
        self.placed.insert(id, p);
    }

    /// Build the trees of `layers` again as [`SpatialIndex::bulk`] does for the same `parts` of placements in the same
    /// order.
    pub(crate) fn rebuild_layers(
        &mut self,
        layers: LayerMask,
        parts: impl Iterator<Item = (ObjId, LayerMask, BBox)>,
    ) {
        if layers.0 == 0 {
            return;
        }
        let n = self.n_layers();
        let mut per: Vec<Vec<Entry>> = (0..n).map(|_| Vec::new()).collect();
        for (id, m, b) in parts {
            for l in LayerMask(m.0 & layers.0).iter().filter(|l| *l < n) {
                per[l as usize].push(entry(b, id));
            }
        }
        for (l, items) in (0..n).zip(per).filter(|(l, _)| layers.has(*l)) {
            self.layers[l as usize] = RTree::bulk_load(items);
        }
    }

    pub fn len(&self) -> usize {
        self.placed.len()
    }
    pub fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }
    pub fn n_layers(&self) -> u8 {
        self.layers.len() as u8
    }

    pub fn insert(&mut self, id: ObjId, p: Placement) {
        if self.placed.contains_key(&id) {
            self.remove(id);
        }
        let n = self.layers.len() as u8;
        for (m, b) in &p.0 {
            for l in m.iter().filter(|l| *l < n) {
                self.layers[l as usize].insert(entry(*b, id));
            }
        }
        self.placed.insert(id, p);
    }

    pub fn remove(&mut self, id: ObjId) -> bool {
        let n = self.layers.len() as u8;
        if let Some(p) = self.placed.remove(&id) {
            for (m, b) in &p.0 {
                let e = entry(*b, id);
                for l in m.iter().filter(|l| *l < n) {
                    let ok = self.layers[l as usize].remove(&e).is_some();
                    debug_assert!(ok, "index entry missing for {id} on layer {l}");
                }
            }
            true
        } else {
            false
        }
    }

    /// Move / reshape an object. Only layers whose bbox changed touch the tree.
    pub fn update(&mut self, id: ObjId, p: Placement) {
        let Some(old) = self.placed.get(&id) else {
            self.insert(id, p);
            return;
        };
        if *old == p {
            return;
        }
        let n = self.layers.len() as u8;
        let all = LayerMask(old.mask().0 | p.mask().0);
        for l in all.iter().filter(|l| *l < n) {
            let (ob, nb) = (old.on(l), p.on(l));
            if ob == nb {
                continue;
            }
            if let Some(b) = ob {
                let ok = self.layers[l as usize].remove(&entry(b, id)).is_some();
                debug_assert!(ok, "index entry missing for {id} on layer {l}");
            }
            if let Some(b) = nb {
                self.layers[l as usize].insert(entry(b, id));
            }
        }
        self.placed.insert(id, p);
    }

    /// Union bbox over all layers.
    pub fn bbox_of(&self, id: ObjId) -> Option<BBox> {
        self.placed.get(&id).and_then(|x| x.bbox())
    }

    pub fn placement(&self, id: ObjId) -> Option<&Placement> {
        self.placed.get(&id)
    }

    /// Objects whose bbox intersects `b` on `layer`.
    pub fn query_box(&self, layer: LayerId, b: BBox) -> impl Iterator<Item = ObjId> + '_ {
        self.layers[layer as usize]
            .locate_in_envelope_intersecting(aabb(b))
            .map(|e| e.data)
    }

    /// Objects whose bbox contains `p` (candidates; refine with exact geometry).
    pub fn query_point(&self, layer: LayerId, p: Pt) -> impl Iterator<Item = ObjId> + '_ {
        self.query_box(layer, BBox { min: p, max: p })
    }

    /// Candidates in increasing bbox-distance order: (id, squared bbox distance).
    pub fn nearest_iter(&self, layer: LayerId, p: Pt) -> impl Iterator<Item = (ObjId, f64)> + '_ {
        self.layers[layer as usize]
            .nearest_neighbor_iter_with_distance_2([p.x as f64, p.y as f64])
            .map(|(e, d)| (e.data, d))
    }

    /// Exact nearest object: walks bbox-ordered candidates and stops once the
    /// bbox lower bound exceeds the best exact distance. `exact(id)` returns
    /// the true distance from `p` to the object (model units).
    pub fn nearest(
        &self,
        layer: LayerId,
        p: Pt,
        mut exact: impl FnMut(ObjId) -> f64,
    ) -> Option<(ObjId, f64)> {
        let mut best: Option<(ObjId, f64)> = None;
        for (id, d2) in self.nearest_iter(layer, p) {
            if let Some((_, bd)) = best {
                if d2 > bd * bd {
                    break;
                }
            }
            let d = exact(id);
            if best.is_none_or(|(bid, bd)| d < bd || (d == bd && id < bid)) {
                best = Some((id, d));
            }
        }
        best
    }

    /// Self-join candidate pairs (a < b) on one layer whose bboxes, inflated
    /// by `margin`, intersect.
    pub fn candidate_pairs(&self, layer: LayerId, margin: Coord, mut f: impl FnMut(ObjId, ObjId)) {
        let t = &self.layers[layer as usize];
        for e in t.iter() {
            let r = e.geom();
            let (lo, hi) = (r.lower(), r.upper());
            let m = margin as f64;
            let q = AABB::from_corners([lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]);
            for o in t.locate_in_envelope_intersecting(q) {
                if o.data > e.data {
                    f(e.data, o.data);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{MM, UM};

    #[test]
    fn insert_query_remove_update() {
        let mut ix = SpatialIndex::new(2);
        ix.insert(
            1,
            Placement::one(LayerMask::single(0), BBox::around(Pt::new(0, 0), MM, MM)),
        );
        ix.insert(
            2,
            Placement::one(LayerMask::all(2), BBox::around(Pt::new(10 * MM, 0), MM, MM)),
        );
        let q: Vec<_> = ix
            .query_box(0, BBox::around(Pt::new(5 * MM, 0), 6 * MM, MM))
            .collect();
        assert_eq!(q.len(), 2);
        assert_eq!(
            ix.query_box(1, BBox::around(Pt::new(0, 0), MM, MM)).count(),
            0
        );
        assert_eq!(
            ix.query_point(1, Pt::new(10 * MM, 0)).collect::<Vec<_>>(),
            vec![2]
        );
        ix.update(
            2,
            Placement::one(LayerMask::all(2), BBox::around(Pt::new(50 * MM, 0), MM, MM)),
        );
        assert_eq!(ix.query_point(1, Pt::new(10 * MM, 0)).count(), 0);
        assert_eq!(ix.query_point(1, Pt::new(50 * MM, 0)).count(), 1);
        assert!(ix.remove(2));
        assert!(!ix.remove(2));
        assert_eq!(ix.query_point(0, Pt::new(50 * MM, 0)).count(), 0);
        assert_eq!(ix.len(), 1);
    }

    #[test]
    fn per_layer_parts() {
        let mut ix = SpatialIndex::new(4);
        let p = Placement(vec![
            (
                LayerMask(0b1001),
                BBox::around(Pt::new(0, 0), 2 * MM, 2 * MM),
            ),
            (LayerMask(0b0110), BBox::around(Pt::new(0, 0), MM, MM)),
        ]);
        ix.insert(7, p);
        let q = BBox::around(Pt::new(1500 * UM, 0), 100 * UM, 100 * UM);
        assert_eq!(ix.query_box(0, q).count(), 1);
        assert_eq!(ix.query_box(1, q).count(), 0);
        assert_eq!(ix.query_box(3, q).count(), 1);
        // shrink only the outer lands
        ix.update(
            7,
            Placement(vec![
                (LayerMask(0b1001), BBox::around(Pt::new(0, 0), MM, MM)),
                (LayerMask(0b0110), BBox::around(Pt::new(0, 0), MM, MM)),
            ]),
        );
        assert_eq!(ix.query_box(0, q).count(), 0);
        assert_eq!(ix.bbox_of(7), Some(BBox::around(Pt::new(0, 0), MM, MM)));
        assert!(ix.remove(7));
        assert!(ix.is_empty());
    }

    #[test]
    fn nearest_exact_refinement() {
        let ix = SpatialIndex::bulk(
            1,
            [
                (1, BBox::around(Pt::new(0, 0), 5 * MM, 5 * MM)),
                (2, BBox::around(Pt::new(8 * MM, 0), MM, MM)),
            ]
            .into_iter()
            .map(|(i, b)| (i, Placement::one(LayerMask::single(0), b))),
        );
        // object 1 is a tiny circle at (0,0) inside a big bbox; query at (6mm,0)
        let exact = |id: ObjId| if id == 1 { 6.0 * MM as f64 } else { MM as f64 };
        assert_eq!(ix.nearest(0, Pt::new(6 * MM, 0), exact).unwrap().0, 2);
    }
}
