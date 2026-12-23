//! ODB++ writes a full circle as ONE arc record with start = end (RefEDA's export – oracle refout: overlay and
//! solder-mask arc counts were exactly twice RefEDA's on all three boards while the layer image's two half arcs
//! were written as two records). Half arcs and partial arcs stay as they are.
use tr_model::{units::mm, Board, Layer, Point, Side};

fn features(b: &Board, layer_dir: &str) -> String {
    let j = tr_out::odbpp::odbpp(b, &Default::default());
    let (_, f) = j
        .files
        .iter()
        .find(|(p, _)| p.contains(&format!("/layers/{layer_dir}/features")))
        .unwrap_or_else(|| {
            panic!(
                "{layer_dir}: {:?}",
                j.files.iter().map(|f| &f.0).collect::<Vec<_>>()
            )
        });
    String::from_utf8(f.clone()).unwrap()
}

#[test]
fn full_circle_is_one_arc_record() {
    let mut b = Board::builder(2, mm(1.6));
    b.add_arc(
        Layer::Overlay(Side::Top),
        Point::mm(10.0, 10.0),
        mm(1.0),
        0.0,
        360.0,
        mm(0.2),
        None,
    );
    b.add_arc(
        Layer::Overlay(Side::Top),
        Point::mm(20.0, 10.0),
        mm(1.0),
        0.0,
        180.0,
        mm(0.2),
        None,
    );
    let board = b.build();
    let f = features(&board, "top_overlay");
    let arcs: Vec<&str> = f.lines().filter(|l| l.starts_with("A ")).collect();
    assert_eq!(arcs.len(), 2, "one full circle + one half arc:\n{f}");
    let full = arcs
        .iter()
        .find(|l| {
            let v: Vec<&str> = l.split_whitespace().collect();
            v[1] == v[3] && v[2] == v[4]
        })
        .unwrap_or_else(|| panic!("a record with start = end:\n{f}"));
    let v: Vec<f64> = full
        .split_whitespace()
        .skip(1)
        .take(6)
        .map(|x| x.parse().unwrap())
        .collect();
    // start (11, 10) on the circle around (10, 10) – relative to the board origin (0, 0 here)
    assert!(
        (v[4] - 10.0).abs() < 1e-6 && (v[5] - 10.0).abs() < 1e-6,
        "{full}"
    );
    assert!(
        ((v[0] - v[4]).hypot(v[1] - v[5]) - 1.0).abs() < 1e-6,
        "{full}"
    );
}
