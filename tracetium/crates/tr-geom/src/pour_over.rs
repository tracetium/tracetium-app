//! Same-net pours that overlap ("Pour Over Same Net") and the pour order (Q-438).
//!
//! Measured on RefEDA with overlapping pairs of one net, all nine pairs of the
//! three styles: a "Don't Pour Over Same Net Objects" pour gives way to a pour
//! of any other style whichever is poured first; two of them give way in pour
//! order; the other styles are never cut by a pour of their net. A pour not
//! poured yet counts with its whole outline, so the way given to a LATER pour
//! is a cut of the zone and does not depend on that pour's copper.
use crate::boolean;
use crate::index::ObjId;
use crate::model::{copper_index, ring_of, ModelClearance};
use crate::pour::{zone_obj, zone_self_gap, Zone};
use crate::shape::{BBox, Coord, Poly, Pt, Shape, MM};
use tr_model::{Board, Polygon};

/// Longer than any distance on a board (4 m), short enough to add to a coordinate.
const MAX_REACH: Coord = 4000 * MM;

/// Pour order on a layer: (priority, id) ascending = poured first.
pub(crate) fn order_key(p: &Polygon) -> (u32, u64) {
    (p.settings.priority, p.id.0)
}

/// Fills a pour must ignore: its own and those of pours on its layer that
/// pour after it (RefEDA pour order: earlier pours do not see later ones).
pub(crate) fn skip_list(b: &Board, p: &Polygon) -> Vec<ObjId> {
    let mut v: Vec<ObjId> = b
        .polygons()
        .iter()
        .filter(|q| q.layer == p.layer && order_key(q) >= order_key(p))
        .map(|q| q.id.0)
        .collect();
    v.sort_unstable();
    v
}

/// Is the copper of other pours of its net an obstacle to `p`?
pub(crate) fn clears_same_net_pours(p: &Polygon) -> bool {
    p.net.is_some() && !p.settings.pour_over_same_net && p.settings.clear_same_net_pours
}

/// Does `p` give way to `q` although `q` is poured after it?
pub fn yields_to_later(p: &Polygon, q: &Polygon) -> bool {
    clears_same_net_pours(p)
        && q.net == p.net
        && q.layer == p.layer
        && !clears_same_net_pours(q)
        && !q.shelved
        && order_key(p) < order_key(q)
}

/// `zone` of `p` without the outlines of the later pours it gives way to,
/// grown by the clearance. The box stays: a hatch keeps its lattice.
pub(crate) fn cut_later(b: &Board, p: &Polygon, tol: Coord, zone: Zone) -> Zone {
    let later: Vec<&Polygon> = b
        .polygons()
        .iter()
        .filter(|q| yields_to_later(p, q))
        .collect();
    let (false, Some(layer)) = (later.is_empty(), copper_index(p.layer, b.copper_count())) else {
        return zone;
    };
    let rule = ModelClearance::new(b);
    let own = zone_obj(p.net, p.settings.clearance);
    let bb = zone.bbox;
    let size = (bb.max.x - bb.min.x) + (bb.max.y - bb.min.y);
    let mut shapes = zone.shapes;
    for q in later {
        let gap = zone_self_gap(&rule, &zone_obj(q.net, None), &own, layer).max(0);
        if gap > size {
            // wider than the whole pour (a damaged file): no room for copper, nothing to offset
            let far = gap.min(MAX_REACH);
            if bb.inflate(far).intersects(&BBox::from(q.outline.bbox())) {
                shapes.clear();
            }
            continue;
        }
        // only what reaches the zone: the rest may lie outside the overlay's range
        let near = boolean::in_range(bb.inflate(gap + boolean::OBSTACLE_SLACK));
        let outline = Shape::Polygon(Poly {
            outer: ring_of(&q.outline, tol),
            holes: vec![],
        });
        let hit = boolean::intersection(
            &boolean::to_polys(&outline, tol, true),
            &boolean::to_polys(&box_shape(near), tol, false),
        );
        if !hit.is_empty() {
            shapes = boolean::difference(&shapes, &boolean::inflated_area(&hit, gap, tol));
        }
    }
    Zone { shapes, bbox: bb }
}

fn box_shape(b: BBox) -> Shape {
    Shape::Polygon(Poly {
        outer: vec![
            b.min,
            Pt::new(b.max.x, b.min.y),
            b.max,
            Pt::new(b.min.x, b.max.y),
        ],
        holes: vec![],
    })
}
