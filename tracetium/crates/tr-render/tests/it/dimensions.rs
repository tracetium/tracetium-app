//! Dimension graphics (read-only lines the reader generates from the dimension objects) are drawn on their layer.
use tr_model::pcb::Font;
use tr_model::{mil, BoardBuilder, DimLine, DimText, Dimension, Layer, Point};

#[test]
fn dimension_lines_are_drawn_on_their_layer() {
    let mut b = BoardBuilder::new(2, mil(62.0));
    b.push_dimension(Dimension {
        measured: Vec::new(),
        arcs: Vec::new(),
        more_texts: Vec::new(),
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
        measured: Vec::new(),
        arcs: Vec::new(),
        more_texts: Vec::new(),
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

/// An angular dimension was not drawn at all: its arc and every text are in the scene, and a click on the arc finds it.
#[test]
fn an_arc_and_further_texts_are_drawn_and_picked() {
    let text = |words: &str, y: f64| DimText {
        text: words.into(),
        position: Point::mil(2000.0, y),
        height: mil(60.0),
        stroke_width: mil(6.0),
        rotation: 0.0,
        font: Font::Stroke,
    };
    let layer = Layer::Mechanical(13);
    let mut b = BoardBuilder::new(2, mil(62.0));
    b.push_dimension(Dimension {
        measured: Vec::new(),
        layer,
        kind: 2,
        lines: Vec::new(),
        arcs: vec![tr_model::DimArc {
            center: Point::ORIGIN,
            radius: mil(1000.0),
            start_angle: 0.0,
            sweep: 90.0,
            width: mil(10.0),
        }],
        text: Some(text("90", 0.0)),
        more_texts: vec![text("45", 200.0)],
    });
    let board = b.build();
    let scene = tr_render::board::build_scene(&board);
    let words: Vec<_> = scene.texts.iter().map(|t| t.5.as_str()).collect();
    assert_eq!(words, ["90", "45"]);
    let mesh = scene.layers.iter().find(|l| l.layer == layer).unwrap();
    let far = mesh.pos.iter().map(|p| p[0].hypot(p[1]));
    let far = far.fold(f64::MIN, f64::max);
    assert!((far - mil(1005.0) as f64).abs() < mil(1.0) as f64, "{far}");

    let at = |x: f64, y: f64| {
        tr_render::board_pick::dimension_at(&board, Point::mil(x, y), mil(5.0), &|_| true)
    };
    // (3, 4) / 5 of the radius lies on the arc; the same point mirrored does not
    assert_eq!(at(600.0, 800.0), Some(0));
    assert_eq!(at(-600.0, 800.0), None);
    assert_eq!(at(2030.0, 230.0), Some(0), "the second text");
}
