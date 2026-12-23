//! Time `zone_of` on a round 100 mm board with an edge rule (N-gon erosion of
//! a many-edge outline). `cargo run --release --example zone_time`
use tr_geom::model::zone_of;
use tr_geom::shape::{MM, UM};
use tr_model::*;

fn main() {
    let mut b = Board::builder(2, MM);
    b.outline(Contour::circle(Point::new(50 * MM, 50 * MM), 50 * MM));
    b.add_cutout(Contour::circle(Point::new(30 * MM, 50 * MM), 5 * MM));
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 300 * UM },
    );
    let gnd = b.net("GND");
    let p = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(100 * MM, 100 * MM))),
        Some(gnd),
        PourSettings::default(),
    );
    for tol in [UM, 5 * UM, 13 * UM] {
        let t = std::time::Instant::now();
        let z = zone_of(b.board(), b.board().polygon(p).unwrap(), tol);
        println!(
            "tol {} µm: zone_of {:.2} ms ({} shapes)",
            tol / UM,
            t.elapsed().as_secs_f64() * 1e3,
            z.shapes.len()
        );
    }
}
