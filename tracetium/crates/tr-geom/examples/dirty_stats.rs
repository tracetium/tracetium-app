//! How large the pour change regions (`PourCache::dirty`) and plane change
//! regions are per edit on the budget-size routed board, compared with the
//! area of the re-poured tiles. `cargo run --release --example dirty_stats`
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::routed::{generate_routed, RoutedSpec, G};
use tr_geom::shape::*;
use tr_model::{BoardBuilder, Point};

fn main() {
    let (s, _) = generate_routed(&RoutedSpec::budget());
    let mut b = BoardBuilder::from_board(s.board);
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let tile = 5 * MM;
    let mut cache = PourCache::new(tile);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let mut r = tr_geom::synth::Rng::new(78);
    let mm2 = (MM as f64) * (MM as f64);
    let area = |bb: &BBox| (bb.max.x - bb.min.x) as f64 * (bb.max.y - bb.min.y) as f64 / mm2;
    let (mut tot_boxes, mut tot_area, mut max_area) = (0usize, 0f64, 0f64);
    for step in 0..40 {
        let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        let d = if r.chance(0.5) { G } else { -G };
        let what = if step % 2 == 0 {
            let t = b.track_mut(id).unwrap();
            let dv = if t.start.y == t.end.y {
                Point::new(0, d)
            } else {
                Point::new(d, 0)
            };
            t.start = t.start + dv;
            t.end = t.end + dv;
            "track"
        } else {
            let vias: Vec<_> = b.board().vias().iter().map(|v| v.id).collect();
            let v = b
                .via_mut(vias[r.range(0, vias.len() as i64 - 1) as usize])
                .unwrap();
            v.position = v.position + Point::new(d, 0);
            "via"
        };
        let _ = cache.apply(&mut g, &mut b, &rule);
        let mut line = format!("{step:2} {what:5}");
        for (p, boxes) in cache.dirty() {
            let a: f64 = boxes.iter().map(area).sum();
            let m = boxes.iter().map(area).fold(0.0, f64::max);
            tot_boxes += boxes.len();
            tot_area += a;
            max_area = max_area.max(m);
            line += &format!(
                " | pour {} {} boxes {:.3} mm² (max {:.3})",
                p.0,
                boxes.len(),
                a,
                m
            );
        }
        let pc = cache.plane_changes();
        let pa: f64 = pc
            .regions
            .iter()
            .flat_map(|(_, v)| v.iter())
            .map(area)
            .sum();
        line += &format!(
            " | plane {} regions {:.3} mm², {} replaced",
            pc.regions.len(),
            pa,
            pc.replaced.len()
        );
        println!("{line}");
    }
    println!(
        "pour boxes {} total {:.2} mm², largest {:.3} mm² (tile = {:.0} mm²)",
        tot_boxes,
        tot_area,
        max_area,
        (tile as f64 / MM as f64).powi(2)
    );
}
