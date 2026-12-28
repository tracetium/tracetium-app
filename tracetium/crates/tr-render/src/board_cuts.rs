//! Areas of copper that are cut into triangles already: after an edit the scene takes them from the scene before it.
//! Cutting a pour with many holes takes seconds, and most edits leave most pours as they are.
//!
//! An area counts as the same only when every corner of its border and of its holes is the same, in the same order.
//! That is all the cutting looks at, so the triangles are the ones a new cut would give, whatever the edit was.

use crate::board::LayerMesh;
use crate::board_cull::Part;
use std::collections::HashMap;

/// Number of corners, number of holes and first corner: tells most areas apart before their corners are compared.
type Key = (usize, usize, [u64; 2]);

fn key(corners: &[[f64; 2]], holes: &[u32]) -> Key {
    let first = corners.first().map_or([0; 2], |p| p.map(f64::to_bits));
    (corners.len(), holes.len(), first)
}

/// The cut areas of some meshes.
#[derive(Default)]
pub(crate) struct Cuts<'a> {
    known: HashMap<Key, Vec<(&'a LayerMesh, Part<'a>)>>,
}

impl<'a> Cuts<'a> {
    pub(crate) fn of(meshes: impl Iterator<Item = &'a LayerMesh>) -> Cuts<'a> {
        let mut known: HashMap<Key, Vec<_>> = HashMap::new();
        for m in meshes {
            for part in m.pieces.iter() {
                let k = key(&m.pos[part.corners.clone()], part.holes);
                known.entry(k).or_default().push((m, part));
            }
        }
        Cuts { known }
    }

    /// The triangles of the area with these corners and hole starts, and the number its first corner has in them.
    pub(crate) fn find(&self, corners: &[[f64; 2]], holes: &[u32]) -> Option<(&'a [u32], u32)> {
        let same = self.known.get(&key(corners, holes))?;
        let (m, part) = (same.iter())
            .find(|(m, p)| p.holes == holes && m.pos[p.corners.clone()] == *corners)?;
        Some((&m.idx[part.idx.clone()], part.corners.start as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::Layer;

    #[test]
    fn the_same_corners_with_other_holes_are_another_area() {
        let corners: Vec<[f64; 2]> = (0..11).map(|i| [f64::from(i), f64::from(i * i)]).collect();
        let mut m = LayerMesh::empty(Layer::Copper(0), egui::Color32::WHITE, None);
        for holes in [&[4, 8][..], &[4, 7]] {
            let b = m.pos.len() as u32;
            m.pos.extend_from_slice(&corners);
            m.idx.extend([b, b + 1, b + holes[1]]);
            m.pieces.close_with_holes(&m.pos, &m.idx, holes);
        }
        let cuts = Cuts::of([&m].into_iter());
        assert_eq!(cuts.find(&corners, &[4, 8]), Some((&[0, 1, 8][..], 0)));
        assert_eq!(cuts.find(&corners, &[4, 7]), Some((&[11, 12, 18][..], 11)));
        assert_eq!(cuts.find(&corners, &[3, 8]), None);
        assert_eq!(cuts.find(&corners, &[4]), None);
        assert_eq!(cuts.find(&[], &[]), None);
        let mut moved = corners.clone();
        moved[10][0] += 1.0;
        assert_eq!(cuts.find(&moved, &[4, 8]), None);
    }
}
