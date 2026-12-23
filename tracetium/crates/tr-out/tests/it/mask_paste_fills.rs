//! Fills on paste / solder-mask / copper layers in the Gerber set: one rectangle flash at the fill's centre
//! (RefEDA's released Gerber X2 files flash them – corpus check in a local reference test);
//! a fill at an arbitrary angle stays a region.
use tr_model::{units::mm, Board, Layer, Point, Side};
use tr_out::gerber::GerberOptions;

fn file(set: &[tr_out::OutFile], func: &str) -> String {
    let f = set
        .iter()
        .find(|f| String::from_utf8_lossy(&f.bytes).contains(func))
        .unwrap_or_else(|| panic!("no file with {func}"));
    String::from_utf8_lossy(&f.bytes).to_string()
}

#[test]
fn paste_and_mask_fills_are_rectangle_flashes() {
    let mut b = Board::builder(2, mm(1.6));
    // 1 × 2 mm paste window at (10, 10), 90° → flashed as 2 × 1 mm
    b.add_fill(
        Layer::Paste(Side::Top),
        Point::mm(9.5, 9.0),
        Point::mm(10.5, 11.0),
        90.0,
        None,
    );
    // a 30° paste fill stays a region
    b.add_fill(
        Layer::Paste(Side::Top),
        Point::mm(20.0, 20.0),
        Point::mm(21.0, 21.0),
        30.0,
        None,
    );
    b.add_fill(
        Layer::SolderMask(Side::Bottom),
        Point::mm(4.0, 5.0),
        Point::mm(6.0, 6.0),
        0.0,
        None,
    );
    b.add_fill(
        Layer::Copper(0),
        Point::mm(0.0, 0.0),
        Point::mm(1.0, 1.0),
        0.0,
        None,
    );
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &GerberOptions::default());
    let paste = file(&set, "%TF.FileFunction,Paste,Top*%");
    assert!(paste.contains("%ADD10R,2X1*%"), "{paste}");
    assert!(paste.contains("X10000000Y10000000D03*"), "{paste}");
    assert_eq!(paste.matches("G36*").count(), 1, "the 30° fill: {paste}");
    let mask = file(&set, "%TF.FileFunction,Soldermask,Bot*%");
    assert!(mask.contains("%ADD10R,2X1*%"), "{mask}");
    assert!(mask.contains("X5000000Y5500000D03*"), "{mask}");
    assert!(!mask.contains("G36*"), "{mask}");
    let cu = file(&set, "%TF.FileFunction,Copper,L1,Top");
    assert!(!cu.contains("G36*"), "a copper fill at 0° is flashed: {cu}");
    assert!(cu.contains("X500000Y500000D03*"), "{cu}");
}

#[test]
fn copper_fills_are_flashed_conductor_with_a_net_non_conductor_without() {
    let mut b = Board::builder(2, mm(1.6));
    let n = b.net("GND");
    // 2 × 1 mm copper fill with a net at 180° → R,2X1 Conductor at the centre (3, 4.5)
    b.add_fill(
        Layer::Copper(1),
        Point::mm(2.0, 4.0),
        Point::mm(4.0, 5.0),
        180.0,
        Some(n),
    );
    // 0.35 × 0.6 mm fill without a net at 90° → R,0.6X0.35 NonConductor (RefEDA: a net-less fill in a footprint)
    b.add_fill(
        Layer::Copper(1),
        Point::mm(10.0, 10.0),
        Point::mm(10.35, 10.6),
        90.0,
        None,
    );
    // 45° copper fill stays a region
    b.add_fill(
        Layer::Copper(1),
        Point::mm(20.0, 20.0),
        Point::mm(21.0, 21.0),
        45.0,
        Some(n),
    );
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &GerberOptions::default());
    let cu = file(&set, "%TF.FileFunction,Copper,L2,Bot");
    let cond = cu.find("%TA.AperFunction,Conductor*%\n%ADD").expect(&cu);
    assert!(
        cu[cond..].starts_with("%TA.AperFunction,Conductor*%\n%ADD10R,2X1*%"),
        "{cu}"
    );
    assert!(
        cu.contains("%TA.AperFunction,NonConductor*%\n%ADD11R,0.6X0.35*%"),
        "{cu}"
    );
    assert!(cu.contains("X3000000Y4500000D03*"), "{cu}");
    assert!(cu.contains("X10175000Y10300000D03*"), "{cu}");
    assert_eq!(
        cu.matches("G36*").count(),
        1,
        "only the 45° fill is a region: {cu}"
    );
    // the flash keeps the fill's net (X2 object attribute)
    assert!(cu.contains("%TO.N,GND*%"), "{cu}");
}

#[test]
fn custom_pad_shape_mask_is_the_grown_region() {
    use tr_model::{Contour, PadShape, Rect, RegionKind, Shape};
    let mut b = Board::builder(2, mm(1.6));
    let c = b.add_component("U1", "X", Point::mm(10.0, 10.0), 0.0, Side::Top);
    // 1 mil anchor pad + its 2 × 1 mm copper region (RefEDA custom pad shape, PADINDEX)
    let p = b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(0.0254)),
        None,
    );
    let r = b.add_region(
        Layer::Copper(0),
        Shape::new(Contour::rect(Rect::new(
            Point::mm(9.0, 9.5),
            Point::mm(11.0, 10.5),
        ))),
        RegionKind::Copper,
        None,
    );
    b.region_mut(r).unwrap().pad = Some(p);
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &GerberOptions::default());
    let mask = file(&set, "%TF.FileFunction,Soldermask,Top*%");
    assert_eq!(mask.matches("G36*").count(), 1, "{mask}");
    assert!(!mask.contains("D03*"), "no anchor flash: {mask}");
    let paste = file(&set, "%TF.FileFunction,Paste,Top*%");
    assert!(!paste.contains("D03*"), "no anchor paste: {paste}");
    // copper (R20261106T2109, a reference board vs RefEDA's Gerber X2): the custom shape is ONE outline-macro flash at
    // the pad position (RefEDA `CUSTOMSHAPE<n>`), no anchor flash and no G36 region (was region + anchor before)
    let cu = file(&set, "%TF.FileFunction,Copper,L1,Top");
    assert_eq!(cu.matches("G36*").count(), 0, "no copper region: {cu}");
    assert_eq!(cu.matches("D03*").count(), 1, "one flash: {cu}");
    assert!(cu.contains("X10000000Y10000000D03*"), "at the pad: {cu}");
    assert!(cu.contains("%AMOUT0*\n4,1,4,"), "outline macro: {cu}");
}

#[test]
fn custom_pad_shape_paste_with_manual_expansion_is_the_eroded_region() {
    use tr_model::{Contour, Expansion, PadShape, Rect, RegionKind, Shape};
    let mut b = Board::builder(2, mm(1.6));
    let c = b.add_component("U1", "X", Point::mm(10.0, 10.0), 0.0, Side::Top);
    let p = b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(10.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(0.0254)),
        None,
    );
    let r = b.add_region(
        Layer::Copper(0),
        Shape::new(Contour::rect(Rect::new(
            Point::mm(9.0, 9.5),
            Point::mm(11.0, 10.5),
        ))),
        RegionKind::Copper,
        None,
    );
    b.region_mut(r).unwrap().pad = Some(p);
    b.pad_mut(p).unwrap().paste_mask = Expansion::Manual(mm(-0.2));
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &GerberOptions::default());
    let paste = file(&set, "%TF.FileFunction,Paste,Top*%");
    // RefEDA (a reference board, −0.349 mm on a custom EP): the shape eroded by the expansion, one region
    assert_eq!(paste.matches("G36*").count(), 1, "{paste}");
    assert!(!paste.contains("D03*"), "no anchor paste: {paste}");
    assert!(
        paste.contains("X9200000Y9700000D0"),
        "eroded corner 9.2 / 9.7 mm: {paste}"
    );
}

#[test]
fn swallowed_unplated_hole_pads_are_flashed_on_copper() {
    use tr_model::{Hole, PadShape};
    let mut b = Board::builder(4, mm(1.6));
    // 0.9 mm pad on a 1.0 mm unplated hole (mounting hole): RefEDA's Gerber flashes the pad on every copper layer
    b.add_th_pad(
        None,
        "MH",
        Point::mm(5.0, 5.0),
        PadShape::round(mm(0.9)),
        Hole::round(mm(1.0), false),
        None,
    );
    let board = b.build();
    let set = tr_out::fabrication_set(&board, &GerberOptions::default());
    for func in [
        "%TF.FileFunction,Copper,L1,Top",
        "%TF.FileFunction,Copper,L2,Inr",
        "%TF.FileFunction,Copper,L4,Bot",
    ] {
        let cu = file(&set, func);
        assert!(cu.contains("%ADD10C,0.9*%"), "{func}: {cu}");
        assert!(cu.contains("X5000000Y5000000D03*"), "{func}: {cu}");
    }
}
