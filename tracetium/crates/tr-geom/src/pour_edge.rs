//! How far a pour stays from a board cut-out (QUEUE Q-456).
//!
//! Licence: MIT OR Apache-2.0.

use tr_model::rules::{scope_matches, ObjCtx};
use tr_model::{Board, Coord, Polygon, RuleKind, Scope};

/// The gap between pour `p` and a board cut-out; `edge` = the `BoardOutlineClearance` value for `p` at the outline.
/// In a RefEDA board a cut-out also counts as a region without a net, and the larger of the two rules holds; the
/// board edge rule is looked up for the copper of the pour, not for the pour itself (both measured).
pub(crate) fn cutout_gap(b: &Board, p: &Polygon, edge: Coord) -> Coord {
    if b.pours_pass_edge() {
        copper_edge_gap(b, p).max(crate::model::keepout_gap(b, p, "Region", None))
    } else {
        edge
    }
}

/// Does the board outline limit pour `p`? In a RefEDA board a pour passes the edge unless a rule keeps it from there.
pub(crate) fn outline_limits(b: &Board, p: &Polygon) -> bool {
    let edge = || crate::model::edge_clearance_for(b, p.net, p.layer, Some("Polygon"));
    !b.outline().is_empty() && (!b.pours_pass_edge() || edge() > 0 || crate::model::OUTLINE_SLITS)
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
            RuleKind::BoardOutlineClearance { gap } if applies(&r.scope1) == Some(true) => {
                Some((r.priority, r.id, gap))
            }
            _ => None,
        })
        .min_by_key(|r| (r.0, r.1))
        .map_or(0, |r| r.2)
}
