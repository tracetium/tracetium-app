//! Piece statistics of a GND pour on the synthetic budget board (dead copper
//! kept): how many pieces are slivers / tiny. `cargo run --release --example piece_stats`
use tr_geom::diag::{fill_shapes, pieces};
use tr_geom::model::{from_model, gid, pour_polygon, ModelClearance};
use tr_geom::shape::{MM, UM};
use tr_geom::synth::{generate, GenSpec};
use tr_model::*;

fn main() {
    let s = generate(&GenSpec::budget());
    let mut b = BoardBuilder::from_board(s.board);
    let p = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(100 * MM, 100 * MM))),
        Some(s.gnd),
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    );
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let fill = pour_polygon(&g, b.board(), p, &rule).unwrap();
    let sh = fill_shapes(&fill, 5 * UM);
    let t = std::time::Instant::now();
    let info = pieces(&g, b.board(), 0, Some(s.gnd), Some(gid(p)), &sh);
    println!(
        "{} pieces, diag {:.1} ms",
        info.len(),
        t.elapsed().as_secs_f64() * 1e3
    );
    let um2 = (UM * UM) as f64;
    for (lo, hi) in [(0.0, 1e2), (1e2, 1e4), (1e4, 1e5), (1e5, 1e6), (1e6, 1e12)] {
        let v: Vec<_> = info
            .iter()
            .filter(|i| i.area / um2 >= lo && i.area / um2 < hi)
            .collect();
        let conn = v.iter().filter(|i| i.touches_net()).count();
        let wmin = v.iter().map(|i| i.width).min().unwrap_or(0) as f64 / UM as f64;
        println!(
            "area [{lo:e}, {hi:e}) µm²: {} pieces ({conn} touch GND), min width {wmin:.0} µm",
            v.len()
        );
    }
    for w in [5, 20, 50, 100, 200] {
        println!(
            "width < {w} µm: {}",
            info.iter().filter(|i| i.width < w * UM).count()
        );
    }
}
