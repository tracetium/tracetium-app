//! Copper inside a model `Keepout` object (a rule area): how deep it may reach without being a violation.
//!
//! Licence: MIT OR Apache-2.0.

use crate::board::{translate, Obj};
use crate::boolean::{self, place_of, Place};
use crate::dist::{core_dist, core_of, segs_intersect, Core};
use crate::model::{pour_tol, CONTOUR_TOL};
use crate::shape::{BBox, Coord, Poly, Pt, Shape, NM, UM};
use std::collections::HashMap;
use tr_model::{Board, PolygonId};

/// Overlap a copper object must exceed to violate a model `Keepout`; touching the edge is allowed. The KiCad 7.0.11
/// rule check passes a track, via or pad 490 nm inside a rule area and reports it from 510 nm.
const OVERLAP_TOL: Coord = 500 * NM;
/// The least for a pour: a stored fill of another tool and a round keep-out are polygons, each off the true arc by its
/// own chord tolerance.
const POUR_TOL: Coord = 10 * UM;

/// Overlap the object `o` may have. The fill of a pour replaces the arcs around a round keep-out by chords up to the
/// arc tolerance of its polygon inside the true edge, and the keep-out is a polygon with [`CONTOUR_TOL`] itself.
pub(crate) fn tolerance(b: &Board, o: &Obj, pour: bool) -> Coord {
    if !pour {
        return OVERLAP_TOL;
    }
    let of = |p: &tr_model::Polygon| p.settings.arc_tolerance;
    let all = || b.polygons().iter().map(of).max();
    let arc = b.polygon(PolygonId(o.id)).map(of).or_else(all);
    arc.map_or(POUR_TOL, |t| (pour_tol(t) + CONTOUR_TOL).max(POUR_TOL))
}

/// The keep-out areas shrunk by a tolerance, by (index of the keep-out, tolerance).
#[derive(Default)]
pub(crate) struct Overlap {
    inner: HashMap<(usize, Coord), Vec<Core>>,
}

impl Overlap {
    /// Does `copper` lie inside the keep-out (index, core, shape) by more than `tol`? `raw` = distance of the two
    /// cores.
    pub(crate) fn exceeds(
        &mut self,
        copper: &Core,
        (k, core, shape): (usize, &Core, &Shape),
        tol: Coord,
        raw: f64,
    ) -> bool {
        let r = copper.r + core.r;
        // Cores apart: the rounding around them is all that can overlap. Cores that meet say how deep only when the
        // rounding alone is over the tolerance; a thin track or a pad with a tiny corner radius may lie whole inside.
        if r > 0.0 && (raw > 0.0 || r > tol as f64) {
            return r - raw > tol as f64;
        }
        let shrunk = || {
            let d = match place_of([core.bbox()]) {
                Place::InRange => Pt::ORIGIN,
                Place::Move(d) => d,
                // a corner far away (a damaged file): cannot be shrunk, so touching it counts
                Place::TooLarge => return vec![core.clone()],
            };
            let near = translate(shape, d.x, d.y);
            let ko = boolean::to_polys(&near, CONTOUR_TOL, false);
            let inner = boolean::offset(&ko, -tol, boolean::Join::Miter(0.5));
            inner.iter().filter_map(|s| area_core(s, d)).collect()
        };
        let inner = self.inner.entry((k, tol)).or_insert_with(shrunk);
        let reaches = |i: &Core| copper.r > 0.0 && core_dist(copper, i) < copper.r;
        inner.iter().any(|i| areas_meet(copper, i) || reaches(i))
    }
}

/// The area of `rings`, which were moved by `d` to fit the overlay, at its own place.
fn area_core(rings: &[Vec<boolean::IP>], d: Pt) -> Option<Core> {
    let back = |p: &boolean::IP| boolean::pt(*p) - d;
    let mut rings = rings.iter().map(|r| r.iter().map(back).collect());
    let outer: Vec<Pt> = rings.next().filter(|r: &Vec<Pt>| r.len() >= 3)?;
    let holes = rings.collect();
    Some(core_of(&Shape::Polygon(Poly { outer, holes }), CONTOUR_TOL))
}

/// Do two areas share a point? The distance of two cores looks at one point of each, which misses a piece of a pour
/// that lies whole inside the keep-out while the others are elsewhere. Only the edges of `copper` near `area` are
/// looked at.
fn areas_meet(copper: &Core, area: &Core) -> bool {
    if copper.contains_point_of(area) {
        return true;
    }
    let bb = area.bbox();
    let mut meet = false;
    copper.edges_in(bb, |p, q| {
        if meet || !BBox::of_points(&[p, q]).intersects(&bb) {
            return;
        }
        meet = area.area_contains(p);
        area.for_each_edge(|s, t| meet = meet || segs_intersect(p, q, s, t));
    });
    meet
}
