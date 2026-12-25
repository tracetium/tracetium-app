//! The copper of a pour whose outline runs counter-clockwise in the file, as in the sample board: the writer turns such
//! a ring (RefEDA drops it when it loads the file), so moving the pour with its copper has to be saved all the same.
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, Contour, Point};

/// Twice the signed area: positive for a counter-clockwise ring.
fn area2(c: &Contour) -> i128 {
    let v = &c.vertices;
    let next = v.iter().cycle().skip(1);
    (v.iter().zip(next))
        .map(|(a, b)| i128::from(a.p.x) * i128::from(b.p.y) - i128::from(b.p.x) * i128::from(a.p.y))
        .sum()
}

fn copper(b: &Board) -> &Contour {
    let pour = b.polygons().iter().next().unwrap();
    &pour.fill.as_ref().unwrap()[0].outer
}

fn corners(c: &Contour) -> Vec<Point> {
    let mut p: Vec<Point> = c.vertices.iter().map(|v| v.p).collect();
    p.sort_unstable_by_key(|p| (p.x, p.y));
    p
}

#[test]
fn a_pour_moved_with_copper_that_runs_counter_clockwise_is_saved() {
    let dir = std::env::temp_dir().join(format!("tr_fill_direction_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let source = std::fs::read(&path).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &source).unwrap();
    assert!(area2(copper(&board)) > 0, "the sample pour runs that way");

    let id = board.polygons().iter().next().unwrap().id;
    let mut b = BoardBuilder::from_board(board.clone());
    b.translate(id, Point::new(mil(50.0), mil(20.0)));
    let moved = b.build();
    let result = write_pcbdoc(&moved, &source, &path);
    let saved = std::fs::read(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    result.unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &saved).unwrap();
    assert!(area2(copper(&back)) < 0, "written clockwise");
    assert_eq!(corners(copper(&back)), corners(copper(&moved)));
    assert_ne!(corners(copper(&back)), corners(copper(&board)));
}
