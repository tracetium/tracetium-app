//! Interactive fill placement and contact with the copper on its layer.
use std::collections::BTreeSet;

use tr_geom::shape::Shape;
use tr_model::{Board, Layer, NetId, Point};

use crate::{project::LayerState, Action, Tool};

/// Discard axis memory when the active document, placement tool or pause state changes.
pub(crate) fn sync_axis(ctx: &egui::Context, doc: Option<&str>, tool: Option<&Tool>, paused: bool) {
    let tag = match tool {
        Some(Tool::BoardPad) => 1_u8,
        Some(Tool::BoardVia) => 2,
        Some(Tool::BoardFill(_)) => 3,
        _ => 0,
    };
    let current = (doc.map(str::to_owned), tag, paused);
    let id = egui::Id::new("placement_axis_owner");
    ctx.memory_mut(|m| {
        if let Some(doc) = m
            .data
            .get_temp::<(Option<String>, u8, bool)>(id)
            .filter(|old| old != &current)
            .and_then(|old| old.0)
        {
            m.data
                .remove::<(Point, u8)>(egui::Id::new(("alt_axis", doc.as_str())));
        }
        m.data.insert_temp(id, current);
    });
}

/// Flip the current paired layer before the first corner is anchored.
pub(crate) fn flip(ui: &egui::Ui, tool: Option<&Tool>, st: &mut LayerState, n: u8, paused: bool) {
    if !paused
        && matches!(tool, Some(Tool::BoardFill(None)))
        && ui.input(|i| !i.modifiers.any() && i.key_pressed(egui::Key::L))
    {
        st.current = Some(st.current.unwrap_or(Layer::Copper(0)).flipped(n));
    }
}

/// The canvas input needed by a fill placement step.
pub(crate) struct Input {
    pub layer: Layer,
    pub cursor: Option<Point>,
    pub click: bool,
    pub esc: bool,
}

/// Handle both corner clicks and the two stages of cancellation.
pub(crate) fn interact(
    ui: &egui::Ui,
    doc: &str,
    ed: &mut tr_edit::BoardEditor,
    corner: &mut Option<Point>,
    input: Input,
    actions: &mut Vec<Action>,
) -> bool {
    let Input {
        layer,
        cursor,
        click,
        esc,
    } = input;
    if let Some(c) = cursor.filter(|_| click) {
        match *corner {
            None => *corner = Some(c),
            Some(a) if a.x != c.x && a.y != c.y => {
                let net = match contacts(&ed.board, layer, a, c) {
                    Ok(nets) if nets.len() <= 1 => nets.first().copied(),
                    Ok(nets) => {
                        actions.push(Action::Message(format!(
                            "Place Fill: touches {} nets - placed without a net",
                            nets.len()
                        )));
                        None
                    }
                    Err(message) => {
                        actions.push(Action::Message(message.into()));
                        None
                    }
                };
                let r = tr_model::Rect::new(a, c);
                ed.edit_with("Place Fill", |b| b.add_fill(layer, r.min, r.max, 0.0, net));
                *corner = None;
                reset_axis(ui, doc);
            }
            Some(_) => {} // A zero-area rectangle still waits for its second corner.
        }
    }
    if esc {
        reset_axis(ui, doc);
        return corner.take().is_none();
    }
    false
}

fn reset_axis(ui: &egui::Ui, doc: &str) {
    ui.memory_mut(|m| {
        m.data
            .remove::<(Point, u8)>(egui::Id::new(("alt_axis", doc)))
    });
}

const FAR_PLANE: &str =
    "Place Fill: the plane copper is not computed, the board or an object reaches farther than \
    1.07 m from the origin - placed without a net";

/// Distinct nets whose actual copper touches the rectangle, independent of either corner.
fn contacts(
    board: &Board,
    layer: Layer,
    a: Point,
    b: Point,
) -> Result<BTreeSet<NetId>, &'static str> {
    let Layer::Copper(l) = layer else {
        return Ok(BTreeSet::new());
    };
    let r = tr_model::Rect::new(a, b);
    let rect = Shape::Polygon(tr_geom::shape::Poly {
        outer: vec![
            r.min,
            Point::new(r.max.x, r.min.y),
            r.max,
            Point::new(r.min.x, r.max.y),
        ],
        holes: vec![],
    });
    // Normalize only nearby copper on signal layers; avoid rebuilding the whole spatial index per click.
    let planes = tr_geom::plane::plane_mask(board);
    let on_plane = planes >> l & 1 == 1;
    if on_plane && tr_geom::reach::plane_board(board).1.is_some() {
        return Err(FAR_PLANE);
    }
    let plane_geom = on_plane.then(|| tr_geom::model::from_model(board));
    let mut objects = Vec::new();
    if let Some(geom) = plane_geom.as_ref() {
        objects.extend(geom.iter().filter(|o| o.part_on(l).is_some()).cloned());
    } else {
        for c in board.copper_on(l) {
            if !tr_geom::shape::BBox::from(c.bbox()).intersects(&rect.bbox()) {
                continue;
            }
            let keepout = match c {
                tr_model::CopperRef::Track(t) => t.flags.keepout,
                tr_model::CopperRef::Arc(t) => t.flags.keepout,
                tr_model::CopperRef::Fill(t) => t.flags.keepout,
                tr_model::CopperRef::Region(t) => {
                    t.flags.keepout || t.kind != tr_model::RegionKind::Copper
                }
                tr_model::CopperRef::Polygon(p) => p.shelved || p.flags.keepout,
                _ => false,
            };
            if keepout {
                continue;
            }
            if let Some(mut obj) = tr_geom::model::obj_of_planes(c, board.copper_count(), planes) {
                tr_geom::model::apply_pad_role(board, &c, &mut obj);
                objects.push(obj);
            }
        }
    }
    let mut nets = BTreeSet::new();
    for obj in &objects {
        let Some(net) = obj.net else { continue };
        let Some(part) = obj.part_on(l).filter(|p| !p.hole) else {
            continue;
        };
        if !tr_geom::dist::intersects(&rect, &part.shape) {
            continue;
        }
        let drill = board
            .pad(tr_model::PadId(obj.id))
            .or_else(|| {
                board
                    .region(tr_model::RegionId(obj.id))
                    .and_then(|r| tr_geom::model::linked_pad(board, r))
            })
            .and_then(|p| {
                p.hole.as_ref().map(|h| {
                    tr_geom::holes::hole_shape(
                        &h.kind,
                        (p.position + h.offset).rotated(p.position, p.rotation),
                        h.diameter,
                        p.rotation,
                    )
                })
            })
            .or_else(|| {
                board.via(tr_model::ViaId(obj.id)).map(|v| Shape::Circle {
                    c: v.position,
                    r: v.hole / 2,
                })
            });
        if let Some(drill) = drill {
            if tr_geom::dist::contains(&drill, &rect) {
                continue;
            }
            // Subtract the drill even for offset / slotted holes that break out of a land.
            if tr_geom::dist::intersects(&rect, &drill) {
                if !overlay_range(&part.shape) || !overlay_range(&drill) {
                    return Err(
                        "Place Fill: drill geometry outside supported range - placed without a net",
                    );
                }
                let copper = tr_geom::boolean::difference(
                    &tr_geom::boolean::to_polys(&part.shape, tr_geom::shape::NM, false),
                    &tr_geom::boolean::to_polys(&drill, tr_geom::shape::NM, false),
                );
                if !tr_geom::model::to_model_shapes(&copper).iter().any(|s| {
                    tr_geom::dist::intersects(
                        &rect,
                        &Shape::Polygon(tr_geom::model::poly_of(s, tr_geom::shape::NM)),
                    )
                }) {
                    continue;
                }
            }
        }
        nets.insert(net);
    }
    Ok(nets)
}

fn overlay_range(shape: &Shape) -> bool {
    let b = shape.bbox();
    [b.min.x, b.min.y, b.max.x, b.max.y]
        .iter()
        .all(|v| v.unsigned_abs() < tr_model::units::mm(1000.0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::{units::mm, BoardBuilder, Contour, Hole, PadShape, PadShapeKind, RegionKind};

    fn p(x: f64, y: f64) -> Point {
        Point::new(mm(x), mm(y))
    }
    fn shape(a: Point, b: Point) -> tr_model::Shape {
        tr_model::Shape {
            outer: Contour::from_points([a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)]),
            holes: vec![],
        }
    }
    fn pad_shape() -> PadShape {
        PadShape::Simple {
            kind: PadShapeKind::Round,
            size_x: mm(1.0),
            size_y: mm(1.0),
            offset: Point::new(0, 0),
        }
    }

    #[test]
    fn a_fill_on_a_plane_layer_of_a_board_out_of_range_says_that_its_net_is_unknown() {
        for side in [50.0, 1500.0] {
            let mut b = BoardBuilder::new(4, mm(1.6));
            let net = b.net("GND");
            b.outline(shape(p(-1.0, -1.0), p(side, side)).outer);
            let mut st = b.board().stackup().clone();
            for e in &mut st.entries {
                if let tr_model::StackEntry::Copper {
                    index: 1,
                    kind,
                    plane_net,
                    ..
                } = e
                {
                    (*kind, *plane_net) = (tr_model::CopperKind::Plane, Some("GND".into()));
                }
            }
            b.stackup(st);
            let got = contacts(&b.build(), Layer::Copper(1), p(5.0, 5.0), p(7.0, 7.0));
            let near = side < 1000.0;
            assert_eq!(got, near.then(|| BTreeSet::from([net])).ok_or(FAR_PLANE));
        }
    }

    #[test]
    fn contact_uses_tracks_arcs_pads_vias_fills_regions_and_poured_copper() {
        for kind in 0..7 {
            let mut b = BoardBuilder::new(4, mm(1.6));
            let net = b.net("GND");
            let layer = Layer::Copper(0);
            match kind {
                0 => {
                    b.add_track(layer, p(-1.0, 1.0), p(3.0, 1.0), mm(0.1), Some(net));
                }
                1 => {
                    b.add_arc(layer, p(1.0, 1.0), mm(0.5), 0.0, 360.0, mm(0.1), Some(net));
                }
                2 => {
                    b.add_smd_pad(None, "1", p(1.0, 1.0), layer, pad_shape(), Some(net));
                }
                3 => {
                    b.add_via_span(p(1.0, 1.0), mm(0.8), mm(0.4), 0, 1, Some(net));
                }
                4 => {
                    b.add_fill(layer, p(0.5, 0.5), p(1.5, 1.5), 35.0, Some(net));
                }
                5 => {
                    b.add_region(
                        layer,
                        shape(p(0.5, 0.5), p(1.5, 1.5)),
                        RegionKind::Copper,
                        Some(net),
                    );
                }
                6 => {
                    let id = b.add_polygon(
                        "GND",
                        layer,
                        shape(p(-5.0, -5.0), p(5.0, 5.0)).outer,
                        Some(net),
                        Default::default(),
                    );
                    b.polygon_mut(id).unwrap().fill = Some(vec![shape(p(0.5, 0.5), p(1.5, 1.5))]);
                }
                _ => unreachable!(),
            }
            let board = b.build();
            assert_eq!(
                contacts(&board, layer, p(0.0, 0.0), p(2.0, 2.0)).unwrap(),
                BTreeSet::from([net]),
                "kind {kind}"
            );
            assert!(
                contacts(&board, Layer::Copper(3), p(0.0, 0.0), p(2.0, 2.0))
                    .unwrap()
                    .is_empty(),
                "wrong layer, kind {kind}"
            );
            assert!(contacts(
                &board,
                Layer::Overlay(tr_model::Side::Top),
                p(0.0, 0.0),
                p(2.0, 2.0)
            )
            .unwrap()
            .is_empty());
        }
    }

    #[test]
    fn contact_counts_edge_touches_but_not_no_net_or_keepout_copper() {
        let mut b = BoardBuilder::new(2, mm(1.6));
        let net = b.net("GND");
        b.add_fill(Layer::Copper(0), p(2.0, 0.5), p(3.0, 1.5), 0.0, Some(net));
        b.add_fill(Layer::Copper(0), p(0.2, 0.2), p(0.4, 0.4), 0.0, None);
        let other = b.net("SIG");
        let id = b.add_fill(Layer::Copper(0), p(0.5, 0.5), p(1.5, 1.5), 0.0, Some(other));
        b.fill_mut(id).unwrap().flags.keepout = true;
        assert_eq!(
            contacts(&b.build(), Layer::Copper(0), p(0.0, 0.0), p(2.0, 2.0)).unwrap(),
            BTreeSet::from([net])
        );
    }

    #[test]
    fn region_holes_and_unpoured_polygon_interiors_are_not_copper() {
        let mut b = BoardBuilder::new(2, mm(1.6));
        let net = b.net("GND");
        let mut ring = shape(p(-3.0, -3.0), p(3.0, 3.0));
        ring.holes.push(shape(p(-1.0, -1.0), p(1.0, 1.0)).outer);
        b.add_region(Layer::Copper(0), ring, RegionKind::Copper, Some(net));
        b.add_polygon(
            "not poured",
            Layer::Copper(0),
            shape(p(-3.0, -3.0), p(3.0, 3.0)).outer,
            Some(net),
            Default::default(),
        );
        assert!(
            contacts(&b.build(), Layer::Copper(0), p(-0.5, -0.5), p(0.5, 0.5))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn pad_and_via_drills_are_empty_but_annuli_and_through_pads_connect() {
        for via in [false, true] {
            let mut b = BoardBuilder::new(4, mm(1.6));
            let net = b.net("GND");
            if via {
                b.add_via(p(0.0, 0.0), mm(1.0), mm(0.6), Some(net));
            } else {
                b.add_th_pad(
                    None,
                    "1",
                    p(0.0, 0.0),
                    pad_shape(),
                    Hole::round(mm(0.6), true),
                    Some(net),
                );
            }
            let board = b.build();
            for layer in [Layer::Copper(0), Layer::Copper(3)] {
                assert!(contacts(&board, layer, p(-0.1, -0.1), p(0.1, 0.1))
                    .unwrap()
                    .is_empty());
                assert_eq!(
                    contacts(&board, layer, p(0.2, -0.1), p(0.4, 0.1)).unwrap(),
                    BTreeSet::from([net])
                );
            }
        }
    }
}
