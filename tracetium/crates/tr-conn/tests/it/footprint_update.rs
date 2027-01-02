//! Parts of a board against the footprints of their libraries.
use tr_conn::footprint_update::{compare, update, FootprintPart};
use tr_conn::sync::{Footprint, FootprintSource};
use tr_model::pcb::{Expansion, Hole, HoleKind, PadShape, PadShapeKind, PadStack};
use tr_model::shape::{ArcEdge, Contour, Shape, Vertex};
use tr_model::units::mm;
use tr_model::{Board, BoardBuilder, ComponentId, Layer, Point, Side};

/// A library with one footprint LED: two pads `apart` mm from each other, a line on the overlay `line` mm up.
struct Lib(Footprint);

impl FootprintSource for Lib {
    fn find(&self, name: &str, _: &str) -> Result<Footprint, String> {
        match name {
            "LED" => Ok(self.0.clone()),
            _ => Err(format!("no footprint {name}")),
        }
    }
}

fn led(b: &mut BoardBuilder, designator: &str, apart: f64, line: f64) -> ComponentId {
    let c = b.add_component(designator, "LED", Point::ORIGIN, 0.0, Side::Top);
    for (name, x) in [("1", -apart / 2.0), ("2", apart / 2.0)] {
        let at = Point::new(mm(x), 0);
        let shape = tr_model::pcb::PadShape::Simple {
            kind: tr_model::pcb::PadShapeKind::Rect,
            size_x: mm(1.0),
            size_y: mm(0.6),
            offset: Point::ORIGIN,
        };
        b.add_smd_pad(Some(c), name, at, Layer::Copper(0), shape, None);
    }
    let up = |x: f64| Point::new(mm(x), mm(line));
    let t = b.add_track(Layer::Overlay(Side::Top), up(-1.0), up(1.0), mm(0.15), None);
    b.track_mut(t).unwrap().component = Some(c);
    c
}

fn lib(apart: f64, line: f64) -> Lib {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let c = led(&mut b, "", apart, line);
    Lib(Footprint::from_board(&b.build(), c).unwrap())
}

/// D1 turned by 37°, D2 on the bottom side; pad 1 of both on the net A. J1 has a footprint no library knows.
fn board() -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let net = b.net("A");
    let d1 = led(&mut b, "D1", 3.0, 1.5);
    b.translate(d1, Point::new(mm(10.0), mm(20.0)));
    b.rotate_component(d1, Point::new(mm(10.0), mm(20.0)), 37.0);
    let d2 = led(&mut b, "D2", 3.0, 1.5);
    b.translate(d2, Point::new(mm(30.0), mm(20.0)));
    b.flip_component(d2, mm(30.0));
    b.add_component("J1", "XT30", Point::ORIGIN, 0.0, Side::Top);
    let first: Vec<_> = b
        .board()
        .pads()
        .iter()
        .filter(|p| p.name == "1")
        .map(|p| p.id)
        .collect();
    for p in first {
        b.pad_mut(p).unwrap().net = Some(net);
    }
    b.build()
}

#[test]
fn parts_as_in_the_library_are_not_listed_however_they_are_turned() {
    let c = compare(&board(), &lib(3.0, 1.5));
    assert_eq!((c.same, c.outdated.len()), (2, 0), "{c:?}");
    let (why, parts) = c.missing.iter().next().unwrap();
    assert_eq!(
        (why.as_str(), parts.as_slice()),
        ("no footprint XT30", &["J1".to_string()][..])
    );
}

#[test]
fn a_changed_footprint_comes_to_the_board_where_the_part_is() {
    let before = board();
    let new = lib(3.0, 1.8);
    let c = compare(&before, &new);
    let names: Vec<_> = c.outdated.iter().map(|o| o.designator.as_str()).collect();
    assert_eq!(names, ["D1", "D2"]);
    assert!(c
        .outdated
        .iter()
        .all(|o| o.differences == [FootprintPart::Drawing] && o.blocked.is_none()));
    // one of them
    let mut b = BoardBuilder::from_board(before.clone());
    let ids = update(&mut b, &[c.outdated[1].component], &new);
    let after = b.build();
    let d2 = after.component(ids[0]).unwrap();
    assert_eq!((d2.designator.as_str(), d2.side), ("D2", Side::Bottom));
    assert_eq!(d2.position, Point::new(mm(30.0), mm(20.0)));
    let nets: Vec<_> = after.pads_of(d2.id).map(|p| p.net.is_some()).collect();
    assert_eq!(nets.iter().filter(|n| **n).count(), 1);
    let left = compare(&after, &new);
    assert_eq!(left.outdated.len(), 1);
    assert_eq!(left.outdated[0].designator, "D1");
}

#[test]
fn a_footprint_without_a_connected_pad_is_not_exchanged() {
    let mut new = lib(3.2, 1.5);
    new.0.parts.pads.retain(|p| p.name != "1");
    let c = compare(&board(), &new);
    assert_eq!(c.outdated[0].differences, [FootprintPart::Pads]);
    let why = c.outdated[0].blocked.as_deref().unwrap();
    assert!(why.contains("no pad 1, which has a net"), "{why}");
}

/// The footprint of [`lib`] with a change to its pads.
fn lib_with(change: impl Fn(&mut tr_model::Pad)) -> Lib {
    let mut l = lib(3.0, 1.5);
    l.0.parts.pads.iter_mut().for_each(change);
    l
}

/// D1 (37°) and D2 (bottom side) with the footprint of `l`.
fn board_of(l: &Lib) -> Board {
    let start = board();
    let ids: Vec<_> = start.components().iter().map(|c| c.id).collect();
    let mut b = BoardBuilder::from_board(start);
    update(&mut b, &ids, l);
    b.build()
}

fn simple(kind: PadShapeKind, x: f64, y: f64, offset: f64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mm(x),
        size_y: mm(y),
        offset: Point::new(mm(offset), 0),
    }
}

fn smd(shape: PadShape) -> impl Fn(&mut tr_model::Pad) {
    move |p| {
        p.stack = PadStack::Smd {
            layer: Layer::Copper(0),
            shape: shape.clone(),
        }
    }
}

/// A through pad with a slot; the shape on inner copper layer 1 is `inner` wide.
fn slot(length: f64, rotation: f64, plated: bool, inner: f64) -> impl Fn(&mut tr_model::Pad) {
    move |p| {
        let shape = |x| simple(PadShapeKind::Rect, x, 0.8, 0.0);
        p.stack = PadStack::Through {
            top: shape(1.0),
            mid: shape(1.0),
            bottom: shape(1.0),
            per_layer: [(1, shape(inner))].into(),
            remove_unused_inner: false,
        };
        let mut h = Hole::round(mm(0.3), plated);
        h.kind = HoleKind::Slot {
            length: mm(length),
            rotation,
        };
        p.hole = Some(h);
    }
}

/// Every part of a board with `old` is as in `old`, and differs from `new` in `what`.
fn told_apart(name: &str, old: &Lib, new: &Lib, what: FootprintPart) {
    let b = board_of(old);
    let same = compare(&b, old);
    assert_eq!((same.same, same.outdated.len()), (2, 0), "{name}: {same:?}");
    let c = compare(&b, new);
    let found: Vec<_> = c.outdated.iter().map(|o| o.differences.clone()).collect();
    assert_eq!(found, [[what], [what]], "{name}");
}

#[test]
fn a_pad_of_the_same_size_and_another_shape_is_a_change() {
    use FootprintPart::{Masks, Pads};
    let rounded = |radius_pct| PadShapeKind::RoundedRect { radius_pct };
    let cut = |corners| PadShapeKind::Chamfered {
        chamfer_pct: 50,
        corners,
    };
    let rect = lib(3.0, 1.5);
    for kind in [
        PadShapeKind::Round,
        PadShapeKind::Octagon,
        rounded(50),
        cut(1),
    ] {
        let new = lib_with(smd(simple(kind, 1.0, 0.6, 0.0)));
        told_apart(&format!("{kind:?}"), &rect, &new, Pads);
    }
    let pad = |k, offset| lib_with(smd(simple(k, 1.0, 0.6, offset)));
    told_apart(
        "radius",
        &pad(rounded(25), 0.0),
        &pad(rounded(50), 0.0),
        Pads,
    );
    told_apart("corner", &pad(cut(1), 0.0), &pad(cut(2), 0.0), Pads);
    told_apart("offset", &rect, &pad(PadShapeKind::Rect, 0.1), Pads);
    let turned = lib_with(|p| p.rotation = 10.0);
    told_apart("turn", &rect, &turned, Pads);

    let old = lib_with(slot(0.6, 0.0, true, 1.0));
    for (name, new) in [
        ("slot length", slot(0.7, 0.0, true, 1.0)),
        ("slot turn", slot(0.6, 90.0, true, 1.0)),
        ("plating", slot(0.6, 0.0, false, 1.0)),
        ("inner layer", slot(0.6, 0.0, true, 0.9)),
    ] {
        told_apart(name, &old, &lib_with(new), Pads);
    }
    let round = lib_with(|p| {
        slot(0.6, 0.0, true, 1.0)(p);
        p.hole = Some(Hole::round(mm(0.3), true));
    });
    told_apart("hole shape", &old, &round, Pads);
    let moved = lib_with(|p| {
        slot(0.6, 0.0, true, 1.0)(p);
        p.hole.as_mut().unwrap().offset = Point::new(mm(0.1), 0);
    });
    told_apart("hole place", &old, &moved, Pads);

    let closed = lib_with(|p| p.solder_mask = Expansion::None);
    told_apart("solder mask", &rect, &closed, Masks);
    let paste = lib_with(|p| p.paste_mask = Expansion::Manual(mm(-0.05)));
    told_apart("paste", &rect, &paste, Masks);
}

/// A square of 1 mm; `top` is the way from its upper right to its upper left corner.
fn square(start: usize, top: &[Vertex]) -> Shape {
    let at = |x, y| Vertex::line(Point::new(mm(x), mm(y)));
    let mut v = vec![at(-0.5, -0.5), at(0.5, -0.5)];
    v.extend(top);
    v.push(at(-0.5, 0.5));
    v.rotate_left(start);
    Shape::new(Contour { vertices: v })
}

#[test]
fn a_corner_moved_inside_the_box_of_an_outline_is_a_change() {
    let at = |x, y| Vertex::line(Point::new(mm(x), mm(y)));
    let plain = [at(0.5, 0.5)];
    let notch = [at(0.5, 0.5), at(0.0, 0.2)];
    let deeper = [at(0.5, 0.5), at(0.0, 0.1)];
    let mut dip = at(0.5, 0.5);
    dip.arc = Some(ArcEdge {
        center: Point::new(0, mm(0.5)),
        ccw: false,
    });
    let custom = |s: Shape| lib_with(smd(PadShape::Custom { shape: s }));
    let region = |s: Shape| {
        let mut b = BoardBuilder::new(2, mm(1.6));
        let c = led(&mut b, "", 3.0, 1.5);
        let kind = tr_model::pcb::RegionKind::Copper;
        let r = b.add_region(Layer::Copper(0), s, kind, None);
        b.region_mut(r).unwrap().component = Some(c);
        Lib(Footprint::from_board(&b.build(), c).unwrap())
    };
    for (name, a, b) in [
        ("notch", &plain[..], &notch[..]),
        ("deeper", &notch, &deeper),
        ("arc", &plain, &[dip]),
    ] {
        let (old, new) = (square(0, a), square(0, b));
        let p = (custom(old.clone()), custom(new.clone()));
        told_apart(name, &p.0, &p.1, FootprintPart::Pads);
        let r = (region(old), region(new));
        told_apart(name, &r.0, &r.1, FootprintPart::Drawing);
    }
    // the same outline from another corner
    let b = board_of(&region(square(0, &[dip])));
    let c = compare(&b, &region(square(2, &[dip])));
    assert_eq!((c.same, c.outdated.len()), (2, 0), "{c:?}");
}

/// The footprint of [`lib`] with more objects of its own.
fn lib_drawn(extra: impl Fn(&mut BoardBuilder, ComponentId)) -> Lib {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let c = led(&mut b, "", 3.0, 1.5);
    extra(&mut b, c);
    Lib(Footprint::from_board(&b.build(), c).unwrap())
}

/// A square fill of 1 mm on the top overlay, turned by `turn`°.
fn fill(turn: f64) -> Lib {
    lib_drawn(move |b, c| {
        let (a, z) = (
            Point::new(mm(-0.5), mm(-2.5)),
            Point::new(mm(0.5), mm(-1.5)),
        );
        let f = b.add_fill(Layer::Overlay(Side::Top), a, z, turn, None);
        b.fill_mut(f).unwrap().component = Some(c);
    })
}

#[test]
fn a_turned_fill_with_the_same_box_is_a_change() {
    // a square turned by 30° and by 60° has the same box
    told_apart(
        "fill turn",
        &fill(30.0),
        &fill(60.0),
        FootprintPart::Drawing,
    );
    told_apart("fill turn", &fill(0.0), &fill(20.0), FootprintPart::Drawing);
    // a quarter turn of a square is the same square
    let b = board_of(&fill(10.0));
    let c = compare(&b, &fill(100.0));
    assert_eq!((c.same, c.outdated.len()), (2, 0), "{c:?}");
}

/// A body of the part: a STEP model turned by `turn` about Z, or (`turn` = `None`) an extruded `outline`.
fn body(layer: Layer, side: Side, turn: Option<f64>, outline: &Shape) -> Lib {
    let outline = outline.outer.clone();
    lib_drawn(move |b, c| {
        let model = match turn {
            Some(_) => tr_model::BodyModel::Step {
                model_id: "M1".into(),
            },
            None => tr_model::BodyModel::Extruded,
        };
        let rotation = [0.0, 0.0, turn.unwrap_or(0.0)];
        let x = b.add_body(Some(c), layer, side, model, Point::ORIGIN, rotation, 0);
        let x = b.body_mut(x).unwrap();
        x.outline = outline.clone();
        x.overall = mm(1.0);
    })
}

#[test]
fn a_body_on_another_layer_side_outline_or_turn_is_a_change() {
    use FootprintPart::Model;
    let at = |x, y| Vertex::line(Point::new(mm(x), mm(y)));
    let plain = square(0, &[at(0.5, 0.5)]);
    let notch = square(0, &[at(0.5, 0.5), at(0.0, 0.2)]);
    let (m1, m2) = (Layer::Mechanical(1), Layer::Mechanical(2));
    let top = Side::Top;
    let step = |l, s, turn| body(l, s, Some(turn), &plain);
    told_apart(
        "outline",
        &body(m1, top, None, &plain),
        &body(m1, top, None, &notch),
        Model,
    );
    told_apart("layer", &step(m1, top, 0.0), &step(m2, top, 0.0), Model);
    told_apart(
        "side",
        &step(m1, top, 0.0),
        &step(m1, Side::Bottom, 0.0),
        Model,
    );
    told_apart("turn", &step(m1, top, 0.0), &step(m1, top, 0.05), Model);
    // turns closer than a hundredth of a degree are the same, also across a rounding step and a whole turn
    for (a, b) in [
        (0.004, 0.006),
        (359.996, 0.0),
        (90.0, 90.004),
        (-0.003, 0.003),
    ] {
        let board = board_of(&step(m1, top, a));
        let c = compare(&board, &step(m1, top, b));
        assert_eq!((c.same, c.outdated.len()), (2, 0), "{a} {b}: {c:?}");
    }
}

/// A via of the part, 0.6 mm wide, `wide` mm on the copper layer `layer`.
fn via(layer: u8, wide: f64) -> Lib {
    lib_drawn(move |b, c| {
        let v = b.add_via(Point::new(0, mm(-2.0)), mm(0.6), mm(0.3), None);
        let v = b.via_mut(v).unwrap();
        v.component = Some(c);
        v.per_layer = [(layer, mm(wide))].into();
    })
}

#[test]
fn a_via_land_on_another_layer_is_a_change() {
    use FootprintPart::Vias;
    told_apart("layer", &via(0, 0.8), &via(1, 0.8), Vias);
    told_apart("size", &via(0, 0.8), &via(0, 0.9), Vias);
    // a land of the via's own size on one layer is the plain via
    let b = board_of(&via(0, 0.6));
    let c = compare(&b, &via(1, 0.6));
    assert_eq!((c.same, c.outdated.len()), (2, 0), "{c:?}");
}
