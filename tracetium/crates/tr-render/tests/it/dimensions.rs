//! Dimension graphics (read-only lines the reader generates from the dimension objects) are drawn on their layer.
use tr_model::pcb::Font;
use tr_model::{mil, BoardBuilder, DimLine, DimText, Dimension, Layer, Point};

#[test]
fn dimension_lines_are_drawn_on_their_layer() {
    let mut b = BoardBuilder::new(2, mil(62.0));
    b.push_dimension(Dimension {
        layer: Layer::Mechanical(13),
        kind: 1,
        lines: vec![
            DimLine {
                start: Point::mil(0.0, 0.0),
                end: Point::mil(1000.0, 0.0),
                width: mil(10.0),
            },
            DimLine {
                start: Point::mil(0.0, 0.0),
                end: Point::mil(47.0, 15.7),
                width: mil(10.0),
            },
        ],
        text: None,
    });
    let board = b.build();
    let scene = tr_render::board::build_scene(&board);
    let m = scene
        .layers
        .iter()
        .find(|l| l.layer == Layer::Mechanical(13))
        .expect("Mechanical 13 layer mesh");
    assert!(m.idx.len() >= 2 * 6, "two stadiums tessellated");
    let max_x = m.pos.iter().map(|p| p[0]).fold(f64::MIN, f64::max);
    assert!(
        max_x >= mil(1000.0) as f64,
        "the long line reaches x = 1000 mil"
    );
    assert_eq!(scene.primitives, 1);
}

#[test]
fn dimension_text_is_drawn_like_a_board_text() {
    let mut b = BoardBuilder::new(2, mil(62.0));
    b.push_dimension(Dimension {
        layer: Layer::Mechanical(13),
        kind: 1,
        lines: Vec::new(),
        text: Some(DimText {
            text: "25.40mm".into(),
            position: Point::mil(400.0, 20.0),
            height: mil(60.0),
            stroke_width: mil(6.0),
            rotation: 90.0,
            font: Font::Stroke,
        }),
    });
    let scene = tr_render::board::build_scene(&b.build());
    let t = scene
        .texts
        .iter()
        .find(|t| t.5 == "25.40mm")
        .expect("dimension text in the scene");
    assert_eq!(t.0, Layer::Mechanical(13));
    assert_eq!(t.1, Point::mil(400.0, 20.0));
    assert_eq!(t.2, mil(60.0));
    assert_eq!(t.3, 90.0);
}
