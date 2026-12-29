//! How far a pour stays from a board cut-out (QUEUE Q-456), and what the board-edge check asks of its copper.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::HashMap;
use std::sync::Arc;
use tr_model::edge_clearance::EdgeGaps;
use tr_model::rules::{scope_matches, ObjCtx};
use tr_model::{Board, Coord, Layer, NetId, Polygon, PolygonId, RuleKind, Scope};

/// The polygon a piece of poured copper was poured from, as far as the board-edge check needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PourOwner {
    pub polygon: u64,
    pub name: String,
    pub net: Option<NetId>,
    pub layer: Layer,
}

impl PourOwner {
    pub fn of(p: &Polygon) -> PourOwner {
        PourOwner {
            polygon: p.id.0,
            name: p.name.clone(),
            net: p.net,
            layer: p.layer,
        }
    }
}

/// The polygon of every piece of poured copper, by the object id of the piece.
pub type PourOwners = Arc<HashMap<u64, PourOwner>>;

/// [`PourOwners`] of the pieces `pieces` (object id of the piece → its polygon); `b` still holds the polygons. A
/// polygon `b` does not have leaves its pieces out (they are then checked as plain poured copper).
pub fn pour_owners(b: &Board, pieces: &HashMap<u64, PolygonId>) -> PourOwners {
    let of = |(piece, id): (&u64, &PolygonId)| Some((*piece, PourOwner::of(b.polygon(*id)?)));
    Arc::new(pieces.iter().filter_map(of).collect())
}

/// What a piece of the pour of `p` keeps from the board edge, the same distances the pour kept
/// ([`crate::model::zone_of`]): at the outline the rule for "Polygon" (`IsPolygon` true), at a cut-out the rule for
/// the copper of the pour (`InPolygon` true) when pours pass the edge. The part of a cut-out that counts as a region
/// without a net is the clearance rule's, not the board edge's (tracetium-app#310-r1-1).
pub fn pour_edge_gaps(b: &Board, p: &PourOwner) -> EdgeGaps {
    let gaps = crate::model::edge_clearance_for(b, p.net, p.layer, Some("Polygon"));
    if b.pours_pass_edge() {
        let cutout = Some(copper_edge_gap(b, p.net, p.layer, &p.name));
        EdgeGaps { cutout, ..gaps }
    } else {
        gaps
    }
}

/// The gap between pour `p` and a board cut-out; `edge` = the `BoardOutlineClearance` value for `p` at a cut-out.
/// In a RefEDA board a cut-out also counts as a region without a net, and the larger of the two rules holds; the
/// board edge rule is looked up for the copper of the pour, not for the pour itself (both measured).
pub(crate) fn cutout_gap(b: &Board, p: &Polygon, edge: Coord) -> Coord {
    if b.pours_pass_edge() {
        let copper = copper_edge_gap(b, p.net, p.layer, &p.name);
        copper.max(crate::model::keepout_gap(b, p, "Region", None))
    } else {
        edge
    }
}

/// The first `BoardOutlineClearance` rule by priority that applies to the copper of the pour named `name` of `net`
/// on `layer`: `InPolygon` is true for it and `IsPolygon` is not, the other way round than at the outline. 0 without
/// such a rule (tracetium-app#310-r1-2: layer names and the layer count are known).
fn copper_edge_gap(b: &Board, net: Option<NetId>, layer: Layer, name: &str) -> Coord {
    let classes: Vec<&str> = net
        .map(|n| b.classes_of(n).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let ctx = ObjCtx {
        net: b.net_name(net),
        classes: &classes,
        layer: Some(layer),
        component: None,
        diff_pair: net.and_then(|x| b.diff_pair_of(x)).map(|d| d.name.as_str()),
    };
    // what the board knows, as `Board::scope_holds` has it: `OnLayer('Top Layer')` and the layer count evaluate
    let layer_name = b.stackup().layer_name(layer);
    let mut facts = ctx.facts(Some("Region"));
    facts.polygon = Some(Some(name));
    facts.layer_name = Some(&layer_name);
    facts.copper_count = Some(b.copper_count());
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
