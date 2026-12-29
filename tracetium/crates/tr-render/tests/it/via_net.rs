//! The net a new via takes over from the copper under it: poured copper, fills and copper regions count too.
use tr_model::units::{mm, Point, Rect};
use tr_model::{Board, Contour, Layer, PourSettings, Shape};
use tr_render::board_pick::via_net;

fn square(x: f64, y: f64, size: f64) -> Contour {
    Contour::rect(Rect::new(Point::mm(x, y), Point::mm(x + size, y + size)))
}

#[test]
fn a_via_takes_the_net_of_the_poured_copper() {
    let (top, bottom) = (Layer::Copper(0), Layer::Copper(1));
    let mut b = Board::builder(2, mm(1.6));
    let (gnd, vcc, sig) = (b.net("GND"), b.net("VCC"), b.net("SIG"));
    let mut pour = |layer, at: Contour, hole: Option<Contour>, net| {
        let id = b.add_polygon("P", layer, at.clone(), Some(net), PourSettings::default());
        let mut copper = Shape::new(at);
        copper.holes.extend(hole);
        b.polygon_mut(id).unwrap().fill = Some(vec![copper]);
        id
    };
    pour(
        top,
        square(0.0, 0.0, 20.0),
        Some(square(8.0, 8.0, 4.0)),
        gnd,
    );
    pour(bottom, square(10.0, 0.0, 20.0), None, vcc);
    let bare = pour(top, square(40.0, 0.0, 10.0), None, gnd);
    b.polygon_mut(bare).unwrap().fill = None;
    b.add_track(
        top,
        Point::mm(2.0, 15.0),
        Point::mm(6.0, 15.0),
        mm(0.3),
        Some(sig),
    );
    b.add_fill(
        bottom,
        Point::mm(60.0, 0.0),
        Point::mm(70.0, 4.0),
        0.0,
        Some(vcc),
    );
    let b = b.build();
    let net = |x, y, current| via_net(&b, Point::mm(x, y), 0, current);
    assert_eq!(net(4.0, 4.0, Some(top)), Some(gnd));
    assert_eq!(
        net(4.0, 4.0, Some(bottom)),
        Some(gnd),
        "a pour of another layer"
    );
    assert_eq!(
        net(4.0, 15.0, Some(top)),
        Some(sig),
        "a track before the pour"
    );
    assert_eq!(net(9.0, 9.0, Some(top)), None, "a hole of the copper");
    assert_eq!(
        net(15.0, 4.0, Some(top)),
        Some(gnd),
        "two nets: the current layer"
    );
    assert_eq!(net(15.0, 4.0, Some(bottom)), Some(vcc));
    assert_eq!(net(15.0, 4.0, None), None, "two nets and no current layer");
    assert_eq!(net(45.0, 5.0, Some(top)), None, "a pour without copper");
    assert_eq!(net(65.0, 2.0, Some(top)), Some(vcc), "a fill");
}
