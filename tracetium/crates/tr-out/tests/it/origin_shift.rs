//! Q-395: the same board with two origins. In the files that count from the relative origin every coordinate differs
//! by exactly the shift; the files that count from the absolute origin are the same bytes.
use tr_model::{Board, BoardBuilder, Point};
use tr_out::assembly::{pick_and_place_csv, PnpOptions, Variant};
use tr_out::gerber::GerberOptions;
use tr_out::synth::synth_board;

/// Both boards and the shift in 1e-4 mm (25.4 and -12.7 mm: whole steps of the board file and of the outputs).
const SHIFT: (i64, i64) = (254_000, -127_000);

fn boards() -> [Board; 2] {
    let board = synth_board(7, 4, 600);
    let (a, mut b) = (board.clone(), BoardBuilder::from_board(board));
    b.origin(a.origin() + Point::mm(25.4, -12.7));
    [a, b.build()]
}

fn rows(board: &Board) -> Vec<(Vec<String>, i64, i64)> {
    let csv = pick_and_place_csv(board, &Variant::default(), &PnpOptions::default());
    let text = String::from_utf8(csv).unwrap();
    let number = |s: &str| (s.parse::<f64>().unwrap() * 1e4).round() as i64;
    text.lines()
        .skip(1)
        .map(|l| {
            let mut f: Vec<String> = l.split(',').map(str::to_string).collect();
            let (y, x) = (number(&f.remove(5)), number(&f.remove(4)));
            (f, x, y)
        })
        .collect()
}

#[test]
fn pick_and_place_moves_by_the_shift_of_the_origin() {
    let [a, b] = boards();
    let (a, b) = (rows(&a), rows(&b));
    assert!(a.len() > 10);
    assert_eq!(a.len(), b.len());
    for (p, q) in a.iter().zip(&b) {
        assert_eq!(p.0, q.0);
        assert_eq!((p.1 - q.1, p.2 - q.2), SHIFT, "{:?}", p.0);
    }
}

#[test]
fn drill_files_count_from_the_absolute_origin() {
    let [a, b] = boards();
    let files = |board: &Board| -> Vec<Vec<u8>> {
        tr_out::excellon::drill_sets(board)
            .iter()
            .map(|s| tr_out::excellon::write_excellon(s, 4, &GerberOptions::default()))
            .collect()
    };
    assert!(!files(&a).is_empty());
    assert!(files(&a) == files(&b));
}
