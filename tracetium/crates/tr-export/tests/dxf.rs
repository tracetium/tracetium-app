use tr_export::{board_dxf, dxf_census};
use tr_model::units::{mil, mm, Point, Rect};
use tr_model::{Board, Layer, PadShape, Side};

fn board() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    let n = b.net("N");
    let c = b.add_component("R1", "R0603", Point::mm(10.0, 10.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(9.0, 10.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(1.2)),
        Some(n),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(9.0, 10.0),
        Point::mm(20.0, 10.0),
        mm(0.25),
        Some(n),
    );
    b.add_via(Point::mm(20.0, 10.0), mil(24.0), mil(12.0), Some(n));
    b.build()
}

#[test]
fn board_dxf_has_layers_entities_and_mm() {
    let (t, st) = board_dxf(&board());
    let (sections, ents, layers) = dxf_census(&t);
    assert_eq!(sections, ["HEADER", "TABLES", "ENTITIES"]);
    assert!(t.contains("AC1009") && t.trim_end().ends_with("EOF"));
    assert!(
        layers.contains(&"Board Outline".to_string()) && layers.contains(&"Top Layer".to_string())
    );
    assert_eq!(
        ents.get("CIRCLE"),
        Some(&3),
        "via on 2 copper layers + its hole"
    );
    assert_eq!(ents.get("POLYLINE"), Some(&3), "outline + pad + track");
    assert_eq!(st.entities, ents.values().sum::<usize>());
    // track width in mm (constant width group codes 40 / 41)
    assert!(t.contains(" 40\r\n0.25\r\n 41\r\n0.25\r\n"));
    // outline corner (40, 30) mm
    assert!(t.contains(" 10\r\n40\r\n 20\r\n30\r\n"));
}
