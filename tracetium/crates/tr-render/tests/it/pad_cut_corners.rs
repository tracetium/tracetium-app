//! The cut corners of pads in the 2D board view (Q-438): an octagon by a quarter of its shorter side, a chamfered pad by
//! its own percentage and only at its own corners.
use tr_model::{mm, Board, Layer, PadShape, PadShapeKind, Point};

/// Corners of the drawn pad, in µm from its centre.
fn drawn(kind: PadShapeKind) -> Vec<(i64, i64)> {
    let mut b = Board::builder(2, mm(1.6));
    let shape = PadShape::Simple {
        kind,
        size_x: mm(4.0),
        size_y: mm(2.0),
        offset: Point::ORIGIN,
    };
    b.add_smd_pad(None, "1", Point::ORIGIN, Layer::Copper(0), shape, None);
    let scene = tr_render::board::build_scene(&b.build());
    let um = mm(0.001) as f64;
    let mut v: Vec<(i64, i64)> = scene
        .layers
        .iter()
        .filter(|m| m.layer == Layer::Copper(0))
        .flat_map(|m| &m.pos)
        .map(|p| ((p[0] / um).round() as i64, (p[1] / um).round() as i64))
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[test]
fn cut_pad_corners_are_drawn_where_they_are() {
    assert_eq!(
        drawn(PadShapeKind::Octagon),
        [
            (-2000, -500),
            (-2000, 500),
            (-1500, -1000),
            (-1500, 1000),
            (1500, -1000),
            (1500, 1000),
            (2000, -500),
            (2000, 500),
        ]
    );
    let top_right = PadShapeKind::Chamfered {
        chamfer_pct: 25,
        corners: 0b0010,
    };
    assert_eq!(
        drawn(top_right),
        [
            (-2000, -1000),
            (-2000, 1000),
            (1750, 1000),
            (2000, -1000),
            (2000, 750)
        ]
    );
}
