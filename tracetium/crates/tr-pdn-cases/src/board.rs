//! The board of the case [`SAMPLE_CASE`], for tests that start from a board instead of a finished problem.

use tr_model::{
    mm, Board, BoardBuilder, ConnectStyle, Contour, Hole, Layer, PadShape, PadShapeKind, Point,
    PourSettings, Rect, Shape, Side, StackEntry, Stackup,
};

/// Id of the case that has the same copper as [`sample_board`]; its values are the expected results of the board.
pub const SAMPLE_CASE: &str = "dc-sample-board";

const TOP: Layer = Layer::Copper(0);
const BOTTOM: Layer = Layer::Copper(1);

fn p(x: f64, y: f64) -> Point {
    Point::new(mm(x), mm(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(p(x0, y0), p(x1, y1)))
}

/// Rectangular land of a pad.
fn land(width: f64, height: f64) -> PadShape {
    PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mm(width),
        size_y: mm(height),
        offset: Point::ORIGIN,
    }
}

/// Two copper layers of 35 µm, 1.5 mm apart from middle to middle.
fn stack() -> Stackup {
    let mut s = Stackup::simple(2, mm(1.535));
    for e in &mut s.entries {
        match e {
            StackEntry::Copper { thickness, .. } => *thickness = mm(0.035),
            StackEntry::Dielectric { thickness, .. } => *thickness = mm(1.465),
        }
    }
    s
}

/// A supplied load on a two-layer board, 70 mm × 32 mm, built in code.
///
/// Connector J1 brings 3.3 V (pin 1, net `P3V3`) and ground (pin 2, net `GND`). The load U1 has two supply pins: pin 1
/// at the end of a 2 mm × 50 mm track on the top layer, pin 2 behind an 8 mm wide area that changes from the bottom to
/// the top layer through four vias. Its ground pin 3 returns through a poured area on the bottom layer. The pour holds
/// its fill, so nothing has to be poured first.
///
/// The case [`SAMPLE_CASE`] describes the same copper by hand and gives the voltages for a load of 2 A.
pub fn sample_board() -> Board {
    let mut b: BoardBuilder = Board::builder(2, mm(1.535));
    b.stackup(stack());
    b.outline(rect(0.0, 0.0, 70.0, 32.0));
    let supply = Some(b.net("P3V3"));
    let ground = Some(b.net("GND"));
    let j1 = Some(b.add_component("J1", "POWER_2", p(4.0, 16.0), 0.0, Side::Top));
    let u1 = Some(b.add_component("U1", "LOAD_3", p(56.0, 16.0), 0.0, Side::Top));

    // each pad is as wide as the copper it feeds: the current enters over the whole width, as in the case
    let hole = || Hole::round(mm(1.0), true);
    b.add_th_pad(j1, "1", p(4.0, 23.0), land(2.0, 12.0), hole(), supply);
    b.add_th_pad(j1, "2", p(4.0, 8.0), land(2.0, 10.0), hole(), ground);
    b.add_smd_pad(u1, "1", p(56.0, 18.0), TOP, land(2.0, 2.0), supply);
    b.add_smd_pad(u1, "2", p(66.0, 25.0), TOP, land(2.0, 8.0), supply);
    b.add_th_pad(u1, "3", p(56.0, 8.0), land(2.0, 10.0), hole(), ground);

    b.add_track(TOP, p(5.0, 18.0), p(55.0, 18.0), mm(2.0), supply);
    b.add_fill(BOTTOM, p(5.0, 21.0), p(45.0, 29.0), 0.0, supply);
    b.add_fill(TOP, p(25.0, 21.0), p(65.0, 29.0), 0.0, supply);
    for y in [22.0, 24.0, 26.0, 28.0] {
        b.add_via(p(35.0, y), mm(0.8), mm(0.4), supply);
    }

    let area = rect(3.0, 3.0, 57.0, 13.0);
    let settings = PourSettings {
        connect: Some(ConnectStyle::Direct),
        ..PourSettings::default()
    };
    let pour = b.add_polygon("GND_BOTTOM", BOTTOM, area.clone(), ground, settings);
    if let Some(p) = b.polygon_mut(pour) {
        p.fill = Some(vec![Shape::new(area)]);
    }
    let mut board = b.build();
    board.set_name("sample_pdn");
    board
}
