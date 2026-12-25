//! What stops the router (Q-042 spec §8 KB-0306, Q-095): when the head cannot reach the cursor, the heads-up display
//! names the design rule that keeps it away – the clearance rule between the routed net and the copper in the way, or
//! the board outline clearance at the board edge – instead of leaving the user to guess at a rule they cannot see.

use tr_route::item::{Item, Shape};

/// The rule (and the object it applies to) that keeps a head of net `net` and width `width` on copper layer `layer`
/// from going straight from `from` to `to`: the copper the straight probe would violate nearest to `from`. `None`
/// when nothing is in the way (the head is limited by something else, e.g. the search budget).
#[allow(clippy::too_many_arguments)]
pub fn blocking_rule(
    board: &tr_model::Board,
    world: &tr_route::world::World,
    rules: &dyn tr_route::item::ClearanceProvider,
    net: Option<tr_model::NetId>,
    layer: u8,
    width: tr_model::Coord,
    from: tr_model::Point,
    to: tr_model::Point,
) -> Option<String> {
    if from == to {
        return None;
    }
    let probe = Item {
        id: 0,
        net: tr_route::item::net_of(net),
        shape: Shape::Track {
            a: from,
            b: to,
            width,
            layer,
        },
        locked: false,
    };
    let hit = world
        .colliding(&probe, rules)
        .into_iter()
        .filter_map(|id| world.get(id).map(|it| (id, it)))
        .min_by(|a, b| {
            a.1.core_dist_point(from)
                .total_cmp(&b.1.core_dist_point(from))
        })?;
    let (id, it) = hit;
    Some(describe(board, world, net, layer, id, it))
}

/// The rule text for obstacle `it` (router item `id`).
fn describe(
    board: &tr_model::Board,
    world: &tr_route::world::World,
    net: Option<tr_model::NetId>,
    layer: u8,
    id: tr_route::item::ItemId,
    it: &Item,
) -> String {
    let origin = world.origin(id);
    let kind = origin.and_then(|o| board.kind_of(o));
    // walls: the board outline / cut-outs (no board object) and keep-outs
    if it.net == tr_route::item::FIXED_NET && kind.is_none() {
        return match outline_rule(board) {
            Some(rule) => format!(
                "Blocked by the board edge – rule Board Outline Clearance \"{}\" ({})",
                rule.name,
                mm(tr_model::edge_clearance::edge_gaps(rule, Some("Track")).max())
            ),
            None => format!(
                "Blocked by the board edge – Board Outline Clearance (no rule: the default clearance {})",
                mm(board.defaults().clearance)
            ),
        };
    }
    if it.net == tr_route::item::KEEPOUT_TRACKS
        || it.net == tr_route::item::KEEPOUT_VIAS
        || origin.is_some_and(|o| is_keepout(board, o))
    {
        return "Blocked by a keep-out on this layer".to_string();
    }
    let what = match kind {
        Some(tr_model::ObjKind::Pad) => "pad",
        Some(tr_model::ObjKind::Via) => "via",
        Some(tr_model::ObjKind::Track) => "track",
        Some(tr_model::ObjKind::Arc) => "arc",
        Some(tr_model::ObjKind::Fill) => "fill",
        Some(tr_model::ObjKind::Region) => "region",
        Some(tr_model::ObjKind::Polygon) => "polygon pour",
        _ => "copper",
    };
    let other = tr_route::item::model_net(it.net);
    let other_name = board.net_name(other).unwrap_or("No Net");
    let desc_b = origin
        .map(|o| tr_model::ObjDesc::of(board, o))
        .unwrap_or_else(|| tr_model::ObjDesc::new(tr_model::ObjKind::Track, other));
    let desc_a = tr_model::ObjDesc::new(tr_model::ObjKind::Track, net);
    let gap = board.clearance_for(&desc_a, &desc_b, tr_model::Layer::Copper(layer));
    match clearance_rule(board, net, &desc_b, layer) {
        Some(name) => format!(
            "Blocked by rule Clearance \"{name}\" ({}) to a {what} of {other_name}",
            mm(gap)
        ),
        None => format!(
            "Blocked by the default clearance ({}) to a {what} of {other_name}",
            mm(gap)
        ),
    }
}

fn mm(c: tr_model::Coord) -> String {
    format!("{:.3} mm", tr_model::units::to_mm(c))
}

fn is_keepout(board: &tr_model::Board, o: tr_model::ObjectId) -> bool {
    match board.kind_of(o) {
        Some(tr_model::ObjKind::Track) => board
            .track(tr_model::TrackId(o.0))
            .is_some_and(|t| t.flags.keepout),
        _ => false,
    }
}

/// The enabled Board Outline Clearance rule of highest priority.
fn outline_rule(board: &tr_model::Board) -> Option<&tr_model::rules::Rule> {
    let of_type = |r: &&tr_model::rules::Rule| {
        r.enabled
            && matches!(
                r.kind,
                tr_model::rules::RuleKind::BoardOutlineClearance { .. }
            )
    };
    board
        .rules()
        .iter()
        .filter(of_type)
        .min_by_key(|r| r.priority)
}

/// Name of the clearance rule between a track of `net` and object `b` on copper `layer` – the same choice as
/// `Board::clearance_for` (first enabled rule by priority whose scopes match the pair in either order).
fn clearance_rule(
    board: &tr_model::Board,
    net: Option<tr_model::NetId>,
    b: &tr_model::ObjDesc,
    layer: u8,
) -> Option<String> {
    let names = |n: Option<tr_model::NetId>| {
        let classes: Vec<&str> = n
            .map(|n| board.classes_of(n).map(|c| c.name.as_str()).collect())
            .unwrap_or_default();
        (
            board.net_name(n),
            classes,
            n.and_then(|n| board.diff_pair_of(n))
                .map(|d| d.name.as_str()),
        )
    };
    let comp = |c: Option<tr_model::ComponentId>| {
        c.and_then(|c| board.component(c))
            .map(|c| c.designator.as_str())
    };
    let (an, ac, ad) = names(net);
    let (bn, bc, bd) = names(b.net);
    let ca = tr_model::rules::ObjCtx {
        net: an,
        classes: &ac,
        layer: Some(tr_model::Layer::Copper(layer)),
        component: None,
        diff_pair: ad,
    };
    let cb = tr_model::rules::ObjCtx {
        net: bn,
        classes: &bc,
        layer: Some(tr_model::Layer::Copper(layer)),
        component: comp(b.component),
        diff_pair: bd,
    };
    board
        .rule_for_kind(
            |k| matches!(k, tr_model::rules::RuleKind::Clearance { .. }),
            (&ca, Some("Track")),
            Some((&cb, Some(b.query_kind()))),
        )
        .map(|r| r.name.clone())
}
