//! The `rout` layer of ODB++ as measured in RefEDA 26: only on a board with a cut-out, the outline and every cut-out as
//! clockwise lines on the edge, relative to the board origin.
use tr_model::{units::mm, ArcEdge, Board, BoardBuilder, Contour, Point, Rect, Vertex};
use tr_out::odbpp::{odbpp, OdbJob, OdbOptions};

fn board() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.origin(Point::mm(50.0, 30.0));
    b.outline_rect(Rect::new(Point::mm(50.0, 30.0), Point::mm(110.0, 70.0)));
    b
}

fn file(job: &OdbJob, end: &str) -> Option<String> {
    let f = job.files.iter().find(|(p, _)| p.ends_with(end));
    f.map(|(_, b)| String::from_utf8(b.clone()).unwrap())
}

#[test]
fn a_board_without_a_cutout_has_no_rout_layer() {
    let job = odbpp(&board().build(), &OdbOptions::default());
    assert!(!file(&job, "matrix/matrix").unwrap().contains("ROUT"));
    assert!(!job.files.iter().any(|(p, _)| p.contains("/rout/")));
}

#[test]
fn the_outline_and_every_cutout_are_milled_on_the_edge() {
    let mut b = board();
    b.add_cutout(Contour::rect(Rect::new(
        Point::mm(70.0, 52.0),
        Point::mm(78.0, 58.0),
    )));
    // a round one, counter-clockwise
    let centre = Point::mm(100.0, 60.0);
    let half = |x: f64| Vertex {
        p: Point::mm(x, 60.0),
        arc: Some(ArcEdge {
            center: centre,
            ccw: true,
        }),
    };
    b.add_cutout(Contour {
        vertices: vec![half(105.0), half(95.0)],
    });
    let job = odbpp(&b.build(), &OdbOptions::default());

    let matrix = file(&job, "matrix/matrix").unwrap();
    let last = matrix.trim_end().rsplit("LAYER {").next().unwrap();
    for line in [
        "TYPE=ROUT",
        "NAME=rout",
        "START_NAME=TOP_LAYER",
        "END_NAME=BOTTOM_LAYER",
    ] {
        assert!(last.lines().any(|l| l.trim() == line), "{line}: {last}");
    }
    let tools = file(&job, "layers/rout/tools").unwrap();
    assert!(tools.contains("FINISH_SIZE=254\n") && tools.contains("TYPE=NON_PLATED\n"));
    let eda = file(&job, "eda/data").unwrap();
    let lyr = eda.lines().find(|l| l.starts_with("LYR ")).unwrap();
    assert!(lyr.ends_with(" rout"), "{lyr}");

    let features = file(&job, "layers/rout/features").unwrap();
    assert!(features.contains("$0 r254\n") && features.contains("@0 .rout_chain\n"));
    let mut found: Vec<_> = (features.lines())
        .filter(|l| l.starts_with("L ") || l.starts_with("A "))
        .collect();
    found.sort_unstable();
    let mut want = [
        // the outline, 60 x 40 mm from the origin
        "L 0 0 0 40 0 P 0;0=1",
        "L 0 40 60 40 0 P 0;0=1",
        "L 60 40 60 0 0 P 0;0=1",
        "L 60 0 0 0 0 P 0;0=1",
        "L 20 22 20 28 0 P 0;0=1",
        "L 20 28 28 28 0 P 0;0=1",
        "L 28 28 28 22 0 P 0;0=1",
        "L 28 22 20 22 0 P 0;0=1",
        "A 45 30 55 30 50 30 0 P 0 Y;0=1",
        "A 55 30 45 30 50 30 0 P 0 Y;0=1",
    ];
    want.sort_unstable();
    assert_eq!(found, want);
}
