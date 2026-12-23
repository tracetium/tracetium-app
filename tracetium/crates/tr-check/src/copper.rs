//! The report options "Report Broken Planes" and "Report Dead Copper larger than" of the Design Rule Checker
//! (QUEUE Q-074; reference documentation: batch-only checks that need the Un-Routed Net type ticked for batch).
//!
//! * Dead copper: (a) a piece of stored polygon pour copper that touches no other copper at all (its whole
//!   connected copper is pour fill of the same polygon) and is at least the option's area; (b) a piece of plane
//!   copper (plane layers, computed by tr-geom) that holds no pad or via of its net and is at least that area;
//!   (c) every free copper object without a net – track, arc, fill, copper region, via, a pour without a net – the
//!   reference's default for no-net objects ("all except free pads, text and component objects"; a pad, a text and
//!   anything that belongs to a component is never listed here). No-net copper is listed whatever its size
//!   (KB-0294: a zero-area region is reported). Every piece of a plane layer without a plane net is no-net copper
//!   too (QUEUE Q-287): one row per piece, whatever its size; a plane net that names no net of the board counts as
//!   no plane net.
//! * Broken plane: on one plane layer the copper of a net falls apart into several pieces; every piece except the
//!   largest that still holds a pad or via of the net is listed (the connections on it are cut off from the rest
//!   of the plane on that layer, even if routing on another layer joins them again). Net-only: a plane without a
//!   net has nothing to be cut off from.
//!
//! Deviations, UNVERIFIED against the reference (no oracle lane): which piece counts as "the rest" (ours: the
//! largest), whether a pour island that touches a same-net track but no pad is dead (ours: not dead – it touches
//! copper), the wording, and whether the area limit applies to plane islands (ours: yes). For a plane without a
//! net: whether the reference lists it as dead copper or under its internal plane warnings (ours: dead copper),
//! and one row per piece – anti-pads may cut such a plane into many small fragments, each listed (no area limit).

use crate::batch::{BatchOptions, Ctx};
use crate::violation::{Violation, ViolationKind};
use std::collections::{BTreeMap, BTreeSet};
use tr_geom::board::Kind;
use tr_geom::conn::{touching, Connectivity};
use tr_geom::index::LayerId;
use tr_geom::plane::is_plane_id;
use tr_model::{Board, Layer, NetId, Point, RuleType};

/// Area of a model shape (outer contour minus holes), square internal units.
fn shape_area(s: &tr_model::Shape) -> f64 {
    s.outer.signed_area().abs() - s.holes.iter().map(|h| h.signed_area().abs()).sum::<f64>()
}

/// Area of a geometry shape that is a polygon (plane pieces): the signed ring areas summed – the pieces are made
/// of tile pieces whose outer rings and holes have opposite orientation.
fn poly_area(s: &tr_geom::shape::Shape) -> f64 {
    let ring = |r: &[Point]| -> f64 {
        let n = r.len();
        (0..n)
            .map(|i| {
                let (a, b) = (r[i], r[(i + 1) % n]);
                a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
            })
            .sum::<f64>()
            / 2.0
    };
    match s {
        tr_geom::shape::Shape::Polygon(p) => {
            (ring(&p.outer) + p.holes.iter().map(|h| ring(h)).sum::<f64>()).abs()
        }
        _ => 0.0,
    }
}

/// The first outline point of a plane piece (where its row points).
fn first_point(s: &tr_geom::shape::Shape) -> Point {
    match s {
        tr_geom::shape::Shape::Polygon(p) => p.outer.first().copied().unwrap_or(Point::ORIGIN),
        _ => Point::ORIGIN,
    }
}

/// A plane piece: geometry id, area, the pads and vias of its net it holds.
type Piece = (u64, f64, Vec<u64>);

/// `1.234 mm²`.
pub fn area_text(a: f64) -> String {
    let mm2 = tr_model::units::UNITS_PER_MM as f64 * tr_model::units::UNITS_PER_MM as f64;
    format!("{:.3} mm²", a / mm2)
}

/// The rows of the two report options on the poured board `poured` (every stored pour fill as copper regions,
/// `c.owner` maps them to their polygon). Without Un-Routed Net ticked for batch nothing is looked at and the
/// warnings say so.
pub(crate) fn copper_options(
    c: &Ctx,
    poured: &Board,
    opts: &BatchOptions,
    warnings: &mut Vec<String>,
) -> Vec<Violation> {
    let mut out = Vec::new();
    if !opts.broken_planes && opts.dead_copper.is_none() {
        return out;
    }
    if !opts.types.contains(&RuleType::UnRoutedNet) {
        warnings.push(
            "Report Broken Planes / Report Dead Copper: not looked at – both need the Un-Routed Net type ticked \
             for the batch check"
                .into(),
        );
        return out;
    }
    let g = tr_geom::model::from_model(poured);
    let conn = Connectivity::build(&g);
    let min = opts.dead_copper.unwrap_or(f64::INFINITY);
    let layer_of = |l: LayerId| Layer::Copper(l);
    let net_text = |n: Option<NetId>| c.board.net_name(n).map(str::to_string);

    if opts.dead_copper.is_some() {
        // (a) pour islands: a component made only of pour regions of one polygon, with a net
        let mut seen_no_net_poly = BTreeSet::new();
        for comp in &conn.components {
            let all_pour = comp.objs.iter().all(|id| c.owner.contains_key(id));
            if !all_pour {
                continue;
            }
            let first = comp.objs[0];
            let Some(region) = poured.region(tr_model::RegionId(first)) else {
                continue;
            };
            if region.net.is_none() {
                continue; // listed below as copper without a net
            }
            let area: f64 = comp
                .objs
                .iter()
                .filter_map(|id| poured.region(tr_model::RegionId(*id)))
                .map(|r| shape_area(&r.shape))
                .sum();
            if area < min {
                continue;
            }
            let at = region
                .shape
                .outer
                .vertices
                .first()
                .map_or(Point::ORIGIN, |v| v.p);
            let layer = Some(region.layer);
            out.push(c.violation(
                None,
                ViolationKind::DeadCopper,
                layer,
                &[first],
                None,
                None,
                at,
                net_text(region.net).into_iter().collect(),
                format!(
                    "Dead copper: an island of {} ({}){} touches no other copper",
                    c.text(first),
                    area_text(area),
                    c.layer_text(layer)
                ),
            ));
        }
        // (c) free copper without a net
        for o in g.iter() {
            if o.net.is_some() || o.comp.is_some() || is_plane_id(o.id) {
                continue;
            }
            if !matches!(
                o.kind,
                Kind::Via | Kind::Track | Kind::Arc | Kind::Fill | Kind::Region | Kind::Pour
            ) {
                continue;
            }
            if let Some(p) = c.owner.get(&o.id) {
                if !seen_no_net_poly.insert(p.0) {
                    continue; // one row per pour
                }
            }
            let layer = o
                .parts
                .first()
                .and_then(|p| p.layers.iter().next())
                .map(layer_of);
            let layer = if o.kind == Kind::Via { None } else { layer };
            let bb = o.bbox();
            let at = Point::new((bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2);
            out.push(c.violation(
                None,
                ViolationKind::DeadCopper,
                layer,
                &[o.id],
                None,
                None,
                at,
                Vec::new(),
                format!(
                    "Dead copper – net not assigned: {}{}",
                    c.text(o.id),
                    c.layer_text(layer)
                ),
            ));
        }
    }

    // plane pieces per (layer, net)
    let mut groups: BTreeMap<(LayerId, NetId), Vec<Piece>> = BTreeMap::new();
    for o in g.plane_objs() {
        let Some(part) = o.parts.first() else {
            continue;
        };
        let Some(l) = part.layers.iter().next() else {
            continue;
        };
        let Some(net) = o.net else {
            // a plane layer without a plane net: every piece is copper without a net
            if opts.dead_copper.is_some() {
                let layer = Some(layer_of(l));
                out.push(c.violation(
                    None,
                    ViolationKind::DeadCopper,
                    layer,
                    &[o.id],
                    None,
                    None,
                    first_point(&part.shape),
                    Vec::new(),
                    format!(
                        "Dead copper – net not assigned: plane piece ({}){}",
                        area_text(poly_area(&part.shape)),
                        c.layer_text(layer)
                    ),
                ));
            }
            continue;
        };
        let holds: Vec<u64> = touching(&g, o.id)
            .into_iter()
            .filter(|id| !is_plane_id(*id))
            .filter(|id| {
                g.get(*id)
                    .is_some_and(|x| x.net == Some(net) && matches!(x.kind, Kind::Pad | Kind::Via))
            })
            .collect();
        groups
            .entry((l, net))
            .or_default()
            .push((o.id, poly_area(&part.shape), holds));
    }
    for ((l, net), pieces) in groups {
        let main = if pieces.len() > 1 {
            pieces
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
                .map(|p| p.0)
        } else {
            None
        };
        let layer = Some(layer_of(l));
        let net_name = net_text(Some(net)).unwrap_or_default();
        for (id, area, holds) in &pieces {
            let at = g
                .get(*id)
                .and_then(|o| o.parts.first())
                .map_or(Point::ORIGIN, |p| first_point(&p.shape));
            if holds.is_empty() {
                if opts.dead_copper.is_some() && *area >= min {
                    out.push(c.violation(
                        None,
                        ViolationKind::DeadCopper,
                        layer,
                        &[*id],
                        None,
                        None,
                        at,
                        vec![net_name.clone()],
                        format!(
                            "Dead copper: an island of plane {net_name} ({}){} holds no pad or via",
                            area_text(*area),
                            c.layer_text(layer)
                        ),
                    ));
                }
            } else if opts.broken_planes && main.is_some_and(|m| m != *id) {
                let mut ids = vec![*id];
                ids.extend(holds.iter().take(1));
                out.push(c.violation(
                    None,
                    ViolationKind::BrokenPlane,
                    layer,
                    &ids,
                    None,
                    None,
                    at,
                    vec![net_name.clone()],
                    format!(
                        "Broken plane: a piece of plane {net_name} ({}){} with {} connection(s) ({}) is cut off \
                         from the rest of the plane",
                        area_text(*area),
                        c.layer_text(layer),
                        holds.len(),
                        c.text(holds[0])
                    ),
                ));
            }
        }
    }
    out
}
