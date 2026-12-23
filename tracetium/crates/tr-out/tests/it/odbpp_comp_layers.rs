//! RefEDA's own ODB++ export leaves out the component layer of a side without components: a top-only board has no
//! comp_+_bot row in the matrix and no comp_+_bot directory in the step; a board with bottom parts keeps it.
use tr_model::{BoardBuilder, Side};
use tr_out::odbpp::{odb_layers, odbpp, OdbOptions};
use tr_out::synth::synth_board;

fn comp_layers(board: &tr_model::Board) -> (bool, bool, Vec<String>) {
    let job = odbpp(board, &OdbOptions::default());
    let matrix = job
        .files
        .iter()
        .find(|(p, _)| p.ends_with("/matrix/matrix"))
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .expect("matrix");
    let row = matrix.lines().any(|l| l.trim() == "NAME=COMP_+_BOT");
    let dir = job
        .files
        .iter()
        .any(|(p, _)| p.contains("/layers/comp_+_bot/"));
    let names = odb_layers(board).into_iter().map(|l| l.name).collect();
    (row, dir, names)
}

#[test]
fn bottom_component_layer_only_with_bottom_parts() {
    let board = synth_board(7, 4, 600);
    assert!(board.components().iter().any(|c| c.side == Side::Bottom));
    let (row, dir, names) = comp_layers(&board);
    assert!(
        row && dir,
        "board with bottom parts: comp_+_bot row {row} dir {dir}"
    );
    assert!(names.iter().any(|n| n == "comp_+_bot"));

    // the same board with every component on top
    let ids: Vec<_> = board.components().iter().map(|c| c.id).collect();
    let mut bb = BoardBuilder::from_board(board);
    for id in ids {
        if let Some(c) = bb.component_mut(id) {
            c.side = Side::Top;
        }
    }
    let top_only = bb.build();
    let (row, dir, names) = comp_layers(&top_only);
    assert!(
        !row && !dir,
        "top-only board: comp_+_bot row {row} dir {dir}"
    );
    assert!(!names.iter().any(|n| n == "comp_+_bot"));
    assert!(names.iter().any(|n| n == "comp_+_top"));
    // matrix rows stay numbered 1..n without a gap
    let job = odbpp(&top_only, &OdbOptions::default());
    let m = job
        .files
        .iter()
        .find(|(p, _)| p.ends_with("/matrix/matrix"))
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    let rows: Vec<usize> = m
        .lines()
        .filter_map(|l| l.trim().strip_prefix("ROW="))
        .map(|v| v.parse().unwrap())
        .collect();
    assert_eq!(rows, (1..=rows.len()).collect::<Vec<_>>());
}
