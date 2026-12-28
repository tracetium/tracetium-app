//! The hole of a pad is drawn as it is drilled: round, square or a slot, turned with its pad.
use tr_model::units::{mm, Point};
use tr_model::{BoardBuilder, Hole, HoleKind, PadShape};
use tr_render::board::build_scene;

/// Extent of the drawn hole along the direction `deg` and across it, in mm.
fn extent(kind: HoleKind, pad_deg: f64, deg: f64) -> (f64, f64) {
    let mut b = BoardBuilder::new(2, mm(1.6));
    let at = Point::mm(20.0, 10.0);
    let hole = Hole {
        kind,
        ..Hole::round(mm(1.0), true)
    };
    let id = b.add_th_pad(None, "1", at, PadShape::rect(mm(5.0), mm(3.0)), hole, None);
    b.pad_mut(id).unwrap().rotation = pad_deg;
    let scene = build_scene(&b.build());
    let (s, c) = deg.to_radians().sin_cos();
    let mut far = (0f64, 0f64);
    for p in &scene.holes.pos {
        let (x, y) = (p[0] - at.x as f64, p[1] - at.y as f64);
        far.0 = far.0.max((x * c + y * s).abs());
        far.1 = far.1.max((y * c - x * s).abs());
    }
    let size = |v: f64| 2.0 * v / mm(1.0) as f64;
    (size(far.0), size(far.1))
}

#[track_caller]
fn assert_extent(got: (f64, f64), want: (f64, f64)) {
    let close = |a: f64, b: f64| (a - b).abs() < 0.03;
    assert!(close(got.0, want.0) && close(got.1, want.1), "{got:?}");
}

#[test]
fn a_slot_is_drawn_with_its_length_and_angle() {
    let slot = |rotation| HoleKind::Slot {
        length: mm(3.0),
        rotation,
    };
    assert_extent(extent(slot(0.0), 0.0, 0.0), (3.0, 1.0));
    assert_extent(extent(slot(90.0), 0.0, 90.0), (3.0, 1.0));
    assert_extent(extent(slot(15.0), 30.0, 45.0), (3.0, 1.0));
}

#[test]
fn a_square_hole_is_drawn_square_and_a_round_one_round() {
    assert_extent(extent(HoleKind::Square, 0.0, 0.0), (1.0, 1.0));
    let diagonal = 2f64.sqrt();
    assert_extent(extent(HoleKind::Square, 0.0, 45.0), (diagonal, diagonal));
    assert_extent(extent(HoleKind::Square, 45.0, 0.0), (diagonal, diagonal));
    assert_extent(extent(HoleKind::Round, 45.0, 45.0), (1.0, 1.0));
}
