//! Block-edit helpers shared by `tests/block_edit.rs` and the budget-board
//! block-edit timing in `tests/budgets.rs` (run 27).
#![allow(dead_code)]

use tr_geom::shape::{MM, UM};
use tr_geom::synth::Rng;
use tr_model::*;

pub fn inside(r: &Rect, p: Point) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

pub struct Sel {
    pub comps: Vec<ComponentId>,
    pub tracks: Vec<TrackId>,
    pub vias: Vec<ViaId>,
}

impl Sel {
    pub fn len(&self) -> usize {
        self.comps.len() + self.tracks.len() + self.vias.len()
    }
}

pub fn select(b: &Board, r: &Rect) -> Sel {
    Sel {
        comps: b
            .components()
            .iter()
            .filter(|c| inside(r, c.position))
            .map(|c| c.id)
            .collect(),
        tracks: b
            .tracks()
            .iter()
            .filter(|t| t.component.is_none() && inside(r, t.start) && inside(r, t.end))
            .map(|t| t.id)
            .collect(),
        vias: b
            .vias()
            .iter()
            .filter(|v| inside(r, v.position))
            .map(|v| v.id)
            .collect(),
    }
}

/// Apply one block edit; returns its name.
pub fn block_edit(b: &mut BoardBuilder, s: &Sel, c: Point, r: &mut Rng) -> &'static str {
    match r.range(0, 9) {
        0..=3 => {
            let k = if r.chance(0.6) { 300 * UM } else { 5 * MM };
            let d = Point::new(r.range(-k, k), r.range(-k, k));
            for &id in &s.comps {
                assert!(b.translate(id, d));
            }
            for &id in &s.tracks {
                assert!(b.translate(id, d));
            }
            for &id in &s.vias {
                assert!(b.translate(id, d));
            }
            "move"
        }
        4..=5 => {
            let deg = [90.0, 180.0, 270.0, 45.0, 17.0][r.range(0, 4) as usize];
            for &id in &s.comps {
                assert!(b.rotate_component(id, c, deg));
            }
            for &id in &s.tracks {
                let t = b.track_mut(id).unwrap();
                t.start = t.start.rotated(c, deg);
                t.end = t.end.rotated(c, deg);
            }
            for &id in &s.vias {
                let v = b.via_mut(id).unwrap();
                v.position = v.position.rotated(c, deg);
            }
            "rotate"
        }
        6..=7 => {
            // RefEDA `L` on a selection: mirror about the box centre line, free
            // copper goes to the mirrored copper layer, vias stay (through)
            let n = b.board().copper_count();
            for &id in &s.comps {
                assert!(b.flip_component(id, c.x));
            }
            let m = |p: Point| Point::new(2 * c.x - p.x, p.y);
            for &id in &s.tracks {
                let t = b.track_mut(id).unwrap();
                t.start = m(t.start);
                t.end = m(t.end);
                t.layer = t.layer.flipped(n);
            }
            for &id in &s.vias {
                let v = b.via_mut(id).unwrap();
                v.position = m(v.position);
            }
            "flip"
        }
        _ => {
            for &id in &s.comps {
                assert!(b.remove(id).is_some());
            }
            for &id in &s.tracks {
                assert!(b.remove(id).is_some());
            }
            for &id in &s.vias {
                assert!(b.remove(id).is_some());
            }
            "delete"
        }
    }
}
