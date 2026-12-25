//! Q-284 – solder mask "From Hole Edge": the opening is the outline of the hole grown by the value. The openings here
//! are the ones the reference tool 26.10.1 wrote for these holes (pad 80 x 80 mil, via 50 mil).
use tr_model::units::mil;
use tr_model::{
    Board, BoardBuilder, Contour, Expansion, Hole, HoleKind, Layer, PadShape, Point, Region,
    RegionKind, Shape, Side,
};
use tr_out::gerber::{ApShape, Prim};
use tr_out::image::{layer_image, OutLayer};

/// (aperture, x, y) of every opening of one side, in mil.
fn openings(b: &Board, side: Side) -> Vec<(String, f64, f64)> {
    let img = layer_image(b, OutLayer::Mask(side));
    let m = |nm: i64| (nm as f64 / 25_400.0 * 100.0).round() / 100.0;
    img.prims
        .iter()
        .map(|p| {
            let Prim::Flash { ap, at, .. } = p else {
                panic!("not a flash: {p:?}")
            };
            let shape = match img.apertures.list[*ap as usize].0 {
                ApShape::Circle(d) => format!("circle {}", m(d)),
                ApShape::Rect(w, h) => format!("rect {} x {}", m(w), m(h)),
                ApShape::Obround(w, h) => format!("oval {} x {}", m(w), m(h)),
                ApShape::RotObround { w, h, rot } => {
                    format!("oval {} x {} at {rot}", m(w), m(h))
                }
                s => format!("{s:?}"),
            };
            (shape, m(at.x), m(at.y))
        })
        .collect()
}

fn shapes(b: &Board, side: Side) -> Vec<String> {
    openings(b, side).into_iter().map(|o| o.0).collect()
}

fn pad(kind: HoleKind, offset: Point, rotation: f64, mask: Expansion) -> BoardBuilder {
    let mut b = BoardBuilder::new(2, mil(62.0));
    let hole = Hole {
        kind,
        offset,
        ..Hole::round(mil(40.0), true)
    };
    let at = Point::new(mil(1000.0), mil(500.0));
    let land = PadShape::rect(mil(80.0), mil(80.0));
    let id = b.add_th_pad(None, "1", at, land, hole, None);
    let p = b.pad_mut(id).unwrap();
    (p.solder_mask, p.rotation) = (mask, rotation);
    b
}

fn slot(rotation: f64) -> HoleKind {
    HoleKind::Slot {
        length: mil(70.0),
        rotation,
    }
}

#[test]
fn a_pad_opens_as_wide_as_its_hole_and_the_value() {
    use HoleKind::{Round, Square};
    for (kind, rotation, value, want) in [
        (Round, 0.0, 5.0, "circle 50"),
        (Round, 0.0, 0.0, "circle 40"),
        (Round, 0.0, -5.0, "circle 30"),
        (slot(0.0), 0.0, 5.0, "oval 80 x 50"),
        (Square, 0.0, 5.0, "rect 50 x 50"),
        // the slot turns with the pad
        (slot(0.0), 90.0, 5.0, "oval 50 x 80"),
        (slot(90.0), 90.0, 5.0, "oval 80 x 50"),
    ] {
        let b = pad(
            kind,
            Point::ORIGIN,
            rotation,
            Expansion::FromHole(mil(value)),
        )
        .build();
        for side in [Side::Top, Side::Bottom] {
            let want = vec![(want.to_string(), 1000.0, 500.0)];
            assert_eq!(openings(&b, side), want, "{kind:?} {value}");
        }
    }
    // by 30 degrees, turned as a slot or with the pad: the same opening
    let own = |k, r| {
        let e = Expansion::FromHole(mil(5.0));
        shapes(&pad(k, Point::ORIGIN, r, e).build(), Side::Top)
    };
    assert_eq!(own(slot(30.0), 0.0), own(slot(0.0), 30.0));
    assert!(own(slot(30.0), 0.0)[0].starts_with("oval 80 x 50 at 30"));
    // from the pad edge, as before
    let b = pad(Round, Point::ORIGIN, 0.0, Expansion::Manual(mil(5.0))).build();
    assert_eq!(shapes(&b, Side::Top), ["rect 90 x 90"]);
}

#[test]
fn an_offset_hole_takes_the_opening_along() {
    let off = Point::new(mil(10.0), 0);
    let e = Expansion::FromHole(mil(5.0));
    let b = pad(HoleKind::Round, off, 90.0, e).build();
    let want = vec![("circle 50".to_string(), 1000.0, 510.0)];
    assert_eq!(openings(&b, Side::Top), want);
}

#[test]
fn a_via_opens_as_wide_as_its_hole_and_the_value() {
    for (value, want) in [(5.0, "circle 30"), (0.0, "circle 20"), (-5.0, "circle 10")] {
        let mut b = BoardBuilder::new(2, mil(62.0));
        let id = b.add_via(Point::new(0, 0), mil(50.0), mil(20.0), None);
        let v = b.via_mut(id).unwrap();
        v.solder_mask = Expansion::FromHole(mil(value));
        v.tented_top = value == 5.0;
        let b = b.build();
        assert_eq!(shapes(&b, Side::Bottom), [want]);
        let top: &[&str] = if value == 5.0 { &[] } else { &[want] };
        assert_eq!(shapes(&b, Side::Top), top, "tented on top");
    }
}

#[test]
fn a_rule_from_the_hole_edge_opens_pads_and_vias_that_follow_it() {
    let rule = |more: &[(&str, &str)]| {
        let mut b = pad(HoleKind::Round, Point::ORIGIN, 0.0, Expansion::FromRules);
        b.add_via(Point::new(0, 0), mil(50.0), mil(20.0), None);
        // a surface pad has no hole: its own edge counts
        let land = PadShape::rect(mil(30.0), mil(20.0));
        b.add_smd_pad(None, "2", Point::ORIGIN, Layer::Copper(0), land, None);
        let mut raw = vec![
            ("RULEKIND", "SolderMaskExpansion"),
            ("NAME", "Mask"),
            ("ENABLED", "TRUE"),
            ("PRIORITY", "1"),
            ("SCOPE1EXPRESSION", "All"),
            ("SCOPE2EXPRESSION", "All"),
            ("EXPANSION", "0mil"),
        ];
        raw.extend(more);
        let raw = raw.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        b.add_rule_record(Some(13), raw.collect());
        shapes(&b.build(), Side::Top)
    };
    assert_eq!(
        rule(&[("SOLDERMASKFROMHOLE", "TRUE")]),
        ["circle 40", "rect 30 x 20", "circle 20"]
    );
    assert_eq!(rule(&[]), ["rect 80 x 80", "rect 30 x 20", "circle 50"]);
}

/// The copper region of a custom pad shape is not what opens the mask when the hole does.
#[test]
fn a_custom_pad_shape_has_no_say() {
    let mut b = pad(
        HoleKind::Round,
        Point::ORIGIN,
        0.0,
        Expansion::FromHole(mil(5.0)),
    );
    let id = b.board().pads().iter().next().unwrap().id;
    let square = Contour::from_points([
        Point::new(mil(900.0), mil(400.0)),
        Point::new(mil(900.0), mil(600.0)),
        Point::new(mil(1100.0), mil(600.0)),
    ]);
    let r = b.add_region(
        Layer::Copper(0),
        Shape::new(square),
        RegionKind::Copper,
        None,
    );
    let region: &mut Region = b.region_mut(r).unwrap();
    region.pad = Some(id);
    assert_eq!(shapes(&b.build(), Side::Top), ["circle 50"]);
}
