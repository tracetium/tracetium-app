//! How far a pour stays from a board cut-out (QUEUE Q-456) and from a cavity (Q-520).
//!
//! Licence: MIT OR Apache-2.0.

use crate::boolean::{self, Shapes};
use crate::model::{keepout_gap, poly_of, CONTOUR_TOL};
use crate::shape::{Pt, Shape, UM};
use tr_model::rules::{scope_matches, ObjCtx};
use tr_model::{Board, Coord, Layer, Polygon, RegionKind, RuleKind, Scope};

/// The gap between pour `p` and a board cut-out; `edge` = the `BoardOutlineClearance` value for `p` at a cut-out.
/// In a RefEDA board a cut-out also counts as a region without a net, and the larger of the two rules holds; the
/// board edge rule is looked up for the copper of the pour, not for the pour itself (both measured).
pub(crate) fn cutout_gap(b: &Board, p: &Polygon, edge: Coord) -> Coord {
    if b.pours_pass_edge() {
        copper_edge_gap(b, p).max(keepout_gap(b, p, "Region", None))
    } else {
        edge
    }
}

/// The first `BoardOutlineClearance` rule by priority that applies to the copper of `p`: `InPolygon` is true for it and
/// `IsPolygon` is not, the other way round than at the outline. 0 without such a rule.
fn copper_edge_gap(b: &Board, p: &Polygon) -> Coord {
    let classes: Vec<&str> = p
        .net
        .map(|n| b.classes_of(n).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let ctx = ObjCtx {
        net: b.net_name(p.net),
        classes: &classes,
        layer: Some(p.layer),
        component: None,
        diff_pair: None,
    };
    let mut facts = ctx.facts(Some("Region"));
    facts.polygon = Some(Some(&p.name));
    let applies = |s: &Scope| match s {
        Scope::Query(q) => tr_model::query::parse(q).ok()?.matches(&facts),
        s => scope_matches(s, &ctx),
    };
    let rules = b.rules().iter().filter(|r| r.enabled);
    rules
        .filter_map(|r| match r.kind {
            RuleKind::BoardOutlineClearance { .. } if applies(&r.scope1) == Some(true) => {
                let gap = tr_model::edge_clearance::edge_gaps(r, Some("Polygon")).cutout;
                Some((r.priority, r.id, gap.unwrap_or(0)))
            }
            _ => None,
        })
        .min_by_key(|r| (r.0, r.1))
        .map_or(0, |r| r.2)
}

/// A cavity of a damaged file ends here: the polygon engine takes about 1.07 m to each side.
const FAR: Coord = 1_000_000 * UM;

/// What the cavities take from pour `p`: those on its layer, on Multi-Layer from the pours of every layer. A cavity is
/// no copper, but the pour keeps the clearance rule from it (the pair Poly–Region) as from a region of another net,
/// also in a hole of the cavity and whatever the cavity's own net is. The board edge rule has no part in it, not even
/// with its pair Poly–CavityEdge; plane layers and the rule check take no notice (all measured, Q-520).
/// UNVERIFIED: a cavity on Multi-Layer with a pour on another layer than the top one.
pub(crate) fn cavities(b: &Board, p: &Polygon, slack: Coord, tol: Coord) -> Vec<Shapes> {
    let regions = b.regions().iter();
    regions
        .filter(|r| r.kind == RegionKind::Cavity && [p.layer, Layer::MultiLayer].contains(&r.layer))
        .filter_map(|r| {
            let mut poly = poly_of(&r.shape, CONTOUR_TOL);
            poly.holes.retain(|h| h.len() > 2);
            if poly.outer.len() < 3 {
                return None;
            }
            for q in poly.holes.iter_mut().chain([&mut poly.outer]).flatten() {
                (q.x, q.y) = (q.x.clamp(-FAR, FAR), q.y.clamp(-FAR, FAR));
            }
            let area = boolean::to_polys(&Shape::Polygon(poly), tol, true);
            let gap = keepout_gap(b, p, "Region", r.component);
            Some(grown(&area, gap.saturating_add(slack), tol))
        })
        .collect()
}

/// `area` grown by `rho` as [`boolean::ngon_dilate`] grows it, for every `rho`. A gap the polygon engine has no room
/// for beside `area` (a rule of metres, a damaged rule, a cavity far out) takes the rectangle around the grown area
/// instead, cut to the range of the engine: never less than the rule asks, more only in the corners of that rectangle.
pub(crate) fn grown(area: &Shapes, rho: Coord, tol: Coord) -> Shapes {
    if rho <= 0 {
        return area.clone();
    }
    let points = || area.iter().flatten().flatten();
    let Some(reach) = points()
        .map(|q| i64::from(q.x).abs().max(i64::from(q.y).abs()))
        .max()
    else {
        return Shapes::new();
    };
    // a corner of the N-gon lies at most 1 / cos(π/8) = 1.083 of `rho` from its centre, rounded away from it
    let rho = boolean::to_grid(rho.min(4 * boolean::LIM * boolean::GRID));
    let room = boolean::LIM - reach;
    if rho.saturating_add(rho / 8).saturating_add(2) <= room {
        return boolean::ngon_dilate(area, rho * boolean::GRID, tol);
    }
    let side = |of: fn(&boolean::IP) -> i32, out: i64| {
        let ends = points().map(|q| i64::from(of(q)));
        let end = if out < 0 { ends.min() } else { ends.max() };
        let end = end.unwrap_or(0).saturating_add(out.saturating_mul(rho));
        end.clamp(-boolean::LIM, boolean::LIM) as i32
    };
    let (x0, x1) = (side(|q| q.x, -1), side(|q| q.x, 1));
    let (y0, y1) = (side(|q| q.y, -1), side(|q| q.y, 1));
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    vec![vec![corners.map(|(x, y)| boolean::IP::new(x, y)).to_vec()]]
}

/// The largest gap that still takes more copper: twice the range of the polygon engine (about 2.1 m), from one end of
/// it past the other. A gap read from a file is bounded by it before any arithmetic.
pub(crate) const REACH: Coord = 2 * boolean::LIM * boolean::GRID;

/// The zero-area parts of board contour `ring` (slits of the outline, spikes of a cut-out) with `hw` to each side, as
/// [`boolean::lost_contour_edges`] takes them. A width the polygon engine has no room for beside the ring (a rule of
/// metres, r2-1 of the review of PR 329) grows a thin capsule of each part by [`grown`] instead: never less than the
/// rule asks, more only in the corners of the rectangle that [`grown`] takes then.
pub(crate) fn lost_edges(ring: &[Pt], outline: bool, hw: Coord, tol: Coord) -> Vec<Shapes> {
    let reach = ring
        .iter()
        .map(|q| q.x.abs().max(q.y.abs()))
        .max()
        .unwrap_or(0);
    // a capsule end polygon lies at most 1 / cos(π/8) of `hw` out, plus the chord tolerance and rounding
    let out = hw
        .saturating_add(hw / 8)
        .saturating_add(tol + 2 * boolean::GRID);
    if reach.saturating_add(out) <= boolean::LIM * boolean::GRID {
        return boolean::lost_contour_edges(ring, outline, hw, tol);
    }
    let thin = boolean::lost_contour_edges(ring, outline, boolean::GRID, tol);
    thin.iter().map(|s| grown(s, hw, tol)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{mil, mm, Contour, Point, PourSettings, Rect};

    fn square(lo: Coord, hi: Coord) -> Shapes {
        let rect = Rect::new(Point::new(lo, lo), Point::new(hi, hi));
        let poly = poly_of(&tr_model::Shape::new(Contour::rect(rect)), CONTOUR_TOL);
        boolean::to_polys(&Shape::Polygon(poly), 5 * UM, true)
    }

    fn bounds(s: &Shapes) -> [i64; 4] {
        let q = || s.iter().flatten().flatten();
        let (xs, ys) = (
            || q().map(|q| i64::from(q.x)),
            || q().map(|q| i64::from(q.y)),
        );
        [xs().min(), ys().min(), xs().max(), ys().max()].map(Option::unwrap)
    }

    /// A gap with room in the engine is the N-gon as before; one without takes the rectangle, cut to the range.
    #[test]
    fn a_gap_too_wide_for_the_engine_takes_the_rectangle_around() {
        let (tol, lim) = (5 * UM, boolean::LIM);
        let near = square(mm(10.0), mm(20.0));
        for rho in [mil(12.0), mm(900.0)] {
            assert_eq!(
                grown(&near, rho, tol),
                boolean::ngon_dilate(&near, rho, tol),
                "{rho}"
            );
        }
        assert_eq!(grown(&near, 0, tol), near);
        assert_eq!(grown(&Shapes::new(), Coord::MAX, tol), Shapes::new());
        // 3 m is a length a rule of a file can hold; the largest is 5.4 m
        assert_eq!(
            bounds(&grown(&near, mm(3000.0), tol)),
            [-lim, -lim, lim, lim]
        );
        assert_eq!(
            bounds(&grown(&near, Coord::MAX, tol)),
            [-lim, -lim, lim, lim]
        );
        let g = |v: Coord| v / boolean::GRID;
        let wide = grown(&near, mm(1060.0), tol);
        assert_eq!(
            bounds(&wide),
            [
                g(mm(10.0)) - g(mm(1060.0)),
                g(mm(10.0)) - g(mm(1060.0)),
                lim,
                lim
            ]
        );
        // a cavity at the end of what `cavities` lets through: 67 mm of room are left
        let far = square(FAR - mm(10.0), FAR);
        let exact = grown(&far, mm(60.0), tol);
        assert_eq!(exact, boolean::ngon_dilate(&far, mm(60.0), tol));
        let (lo, hi) = (g(FAR - mm(80.0)), g(FAR + mm(70.0)));
        assert_eq!(bounds(&grown(&far, mm(70.0), tol)), [lo, lo, hi, hi]);
    }

    /// A clearance rule of 3 m (a file can hold it) and one past every number (r1-1 of the review of PR 329): the
    /// cavity is taken from the pour without a stop, with everything the engine holds.
    #[test]
    fn a_cavity_with_a_clearance_of_metres_does_not_stop() {
        for gap in [mm(3000.0), Coord::MAX] {
            let mut b = Board::builder(2, mil(62.0));
            let kind = RuleKind::Clearance { gap };
            b.add_rule("Clearance", 1, Scope::All, Scope::All, kind);
            let rect = |a: f64, c: f64| Rect::new(Point::mil(a, a), Point::mil(c, c));
            let outline = Contour::rect(rect(0.0, 2000.0));
            let p = b.add_polygon(
                "P",
                Layer::Copper(0),
                outline,
                None,
                PourSettings::default(),
            );
            let cavity = tr_model::Shape::new(Contour::rect(rect(400.0, 600.0)));
            b.add_region(Layer::Copper(0), cavity, RegionKind::Cavity, None);
            let board = b.board();
            let slack = boolean::OBSTACLE_SLACK + boolean::OFFSET_SLACK;
            let cut = cavities(board, board.polygon(p).unwrap(), slack, 5 * UM);
            let lim = boolean::LIM;
            assert_eq!(cut.len(), 1, "{gap}");
            assert_eq!(bounds(&cut[0]), [-lim, -lim, lim, lim], "{gap}");
        }
    }

    /// The spike of a cut-out (a zero-area part the overlay loses) under a rule of 3 m and one past every number (r2-1
    /// of the review of PR 329): taken whole, cut to the range of the engine, without a stop. An ordinary width
    /// keeps the capsule of [`boolean::lost_contour_edges`].
    #[test]
    fn a_spike_of_a_cut_out_with_a_clearance_of_metres_does_not_stop() {
        let pts = [
            (1500, 1500),
            (1600, 1500),
            (1600, 1600),
            (1500, 1600),
            (1500, 1500),
            (1300, 1300),
            (1500, 1500),
        ];
        let ring: Vec<Pt> = pts
            .iter()
            .map(|&(x, y)| Point::mil(x as f64, y as f64))
            .collect();
        let tol = 5 * UM;
        let near = lost_edges(&ring, false, mil(12.0), tol);
        assert_eq!(
            near,
            boolean::lost_contour_edges(&ring, false, mil(12.0), tol)
        );
        assert_eq!(near.len(), 2, "the spike out and back");
        let lim = boolean::LIM;
        for hw in [mm(3000.0), REACH, Coord::MAX] {
            let wide = lost_edges(&ring, false, hw, tol);
            assert_eq!(wide.len(), 2, "{hw}");
            for w in &wide {
                assert_eq!(bounds(w), [-lim, -lim, lim, lim], "{hw}");
            }
        }
    }
}
