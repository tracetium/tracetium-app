//! How far a pour stays from a board cut-out (QUEUE Q-456) and from a cavity (Q-520).
//!
//! Licence: MIT OR Apache-2.0.

use crate::boolean::{self, Shapes};
use crate::model::{keepout_gap, poly_of, CONTOUR_TOL};
use crate::shape::{Shape, UM};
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
            Some(boolean::ngon_dilate(&area, gap + slack, tol))
        })
        .collect()
}
