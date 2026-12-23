//! ODB++ copper surfaces like RefEDA's export (oracle refout, R20261107T0808): a pour island with holes is ONE surface
//! with the island as `OB … I` and every hole as its own `OB … H` contour (no cut-in bridges), and a custom pad's copper
//! region – flashed as a user-symbol pad – is not an island of its net's surface (a reference board top copper had one extra
//! island before).
use tr_model::shape::{Contour, Shape};
use tr_model::{units::mm, Board, Layer, PadShape, Point, PourSettings, Rect, RegionKind, Side};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(Point::mm(x0, y0), Point::mm(x1, y1)))
}

fn top_copper(board: &Board) -> String {
    let j = tr_out::odbpp::odbpp(board, &Default::default());
    let (_, f) = j
        .files
        .iter()
        .find(|(p, _)| p.contains("/layers/top_layer") && p.ends_with("/features"))
        .expect("top copper features");
    String::from_utf8(f.clone()).unwrap()
}

#[test]
fn pour_holes_are_h_contours_and_custom_pads_stay_out_of_the_surface() {
    let mut b = Board::builder(2, mm(1.6));
    let gnd = b.net("GND");
    let p = b.add_polygon(
        "GP",
        Layer::Copper(0),
        rect(0.0, 0.0, 20.0, 20.0),
        Some(gnd),
        PourSettings::default(),
    );
    let mut island = Shape::new(rect(1.0, 1.0, 19.0, 19.0));
    island.holes = vec![rect(5.0, 5.0, 7.0, 7.0), rect(12.0, 12.0, 14.0, 15.0)];
    b.polygon_mut(p).unwrap().fill = Some(vec![island]);
    // a custom pad of the same net outside the pour: copper region linked to the pad
    let c = b.add_component("U1", "X", Point::mm(30.0, 10.0), 0.0, Side::Top);
    let pad = b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(30.0, 10.0),
        Layer::Copper(0),
        PadShape::round(mm(0.0254)),
        Some(gnd),
    );
    let r = b.add_region(
        Layer::Copper(0),
        Shape::new(rect(29.0, 9.0, 31.0, 11.5)),
        RegionKind::Copper,
        Some(gnd),
    );
    b.region_mut(r).unwrap().pad = Some(pad);
    let f = top_copper(&b.build());
    let surfaces = f.lines().filter(|l| l.starts_with("S ")).count();
    let islands = f
        .lines()
        .filter(|l| l.starts_with("OB") && l.trim_end().ends_with(" I"))
        .count();
    let holes = f
        .lines()
        .filter(|l| l.starts_with("OB") && l.trim_end().ends_with(" H"))
        .count();
    assert_eq!((surfaces, islands, holes), (1, 1, 2), "{f}");
    // no bridge: no contour visits a point twice
    let mut cur: Vec<String> = Vec::new();
    for l in f.lines() {
        if l.starts_with("OB") {
            cur.clear();
        }
        if l.starts_with("OS") {
            let k = l
                .split_whitespace()
                .skip(1)
                .take(2)
                .collect::<Vec<_>>()
                .join(" ");
            assert!(!cur.contains(&k), "point visited twice (bridge) in {f}");
            cur.push(k);
        }
    }
    // the custom pad is a user-symbol pad
    let pads: Vec<&str> = f.lines().filter(|l| l.starts_with("P ")).collect();
    assert_eq!(pads.len(), 1, "{f}");
}

#[test]
fn free_region_hole_is_an_h_contour() {
    let mut b = Board::builder(2, mm(1.6));
    let mut sh = Shape::new(rect(0.0, 0.0, 10.0, 10.0));
    sh.holes = vec![rect(3.0, 3.0, 5.0, 5.0)];
    b.add_region(Layer::Copper(0), sh, RegionKind::Copper, None);
    let f = top_copper(&b.build());
    let ob: Vec<&str> = f.lines().filter(|l| l.starts_with("OB")).collect();
    assert_eq!(ob.len(), 2, "{f}");
    assert!(
        ob[0].trim_end().ends_with(" I") && ob[1].trim_end().ends_with(" H"),
        "{f}"
    );
}
