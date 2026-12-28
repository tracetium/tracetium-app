//! Every way to change a board through the editor lets the attached dimensions follow, in the step of the edit: a move,
//! a turn, a flip, a changed value, a change folded into the last step, a deletion. Undo brings the board back exactly.

use tr_edit::BoardEditor;
use tr_model::{mil, Board, Dimension, ObjectId, Point};

/// The sample board with one attached dimension of every kind.
fn board(tag: &str) -> Board {
    let name = format!("tr_dimfollow_{tag}_{}.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    tr_io_refeda::sample_dims::write_dimension_kinds_pcbdoc(&path).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    board
}

fn words(board: &Board, kind: &str) -> Vec<String> {
    let mut of = board.dimensions().iter();
    let d: &Dimension = of.find(|d| d.kind_name() == Some(kind)).unwrap();
    d.texts().map(|t| t.text.clone()).collect()
}

/// One step was made; undo gives `before` back and redo the edited board.
fn undo_and_redo(ed: &mut BoardEditor, before: &Board) {
    let after = ed.board.dimensions().to_vec();
    assert_eq!(ed.undo_depth(), 1);
    assert!(ed.undo());
    assert_eq!(ed.board.dimensions(), before.dimensions());
    assert!(ed.redo());
    assert_eq!(ed.board.dimensions(), after);
}

#[test]
fn a_changed_radius_changes_the_diameter_that_measures_it() {
    let before = board("radius");
    let mut ed = BoardEditor::new(before.clone());
    let arc = before.arcs().iter().nth(1).unwrap().id;
    ed.edit_with("Change Arc Radius", |b| {
        b.arc_mut(arc).unwrap().radius = mil(170.0)
    });
    assert_eq!(words(&ed.board, "Linear Diameter"), ["ø 340.0"]);
    let k = (ed.board.dimensions().iter())
        .position(|d| d.kind_name() == Some("Linear Diameter"))
        .unwrap();
    let record = ed.board.dimension_file_record(k).unwrap();
    let top = record.iter().find(|(k, _)| k == "REFERENCE0POINTY");
    // the top of the circle: 500 + 170
    assert_eq!(top.unwrap().1, "670mil");
    undo_and_redo(&mut ed, &before);
}

#[test]
fn a_move_a_drag_and_a_later_change_of_the_same_step_are_followed() {
    let before = board("move");
    let pad = before.pads().iter().nth(1).unwrap().id;
    let by = Point::mil(50.0, 0.0);
    for drag in [false, true] {
        let mut ed = BoardEditor::new(before.clone());
        if drag {
            ed.drag_begin(&[pad.into()], "Move");
            ed.drag_to(by);
            ed.drag_end();
        } else {
            ed.move_by(&[pad.into()], by, "Move");
        }
        assert_eq!(words(&ed.board, "Datum"), ["0.0", "650.0", "1300.0"]);
        ed.amend_last(|b| b.translate(pad, by));
        assert_eq!(words(&ed.board, "Datum"), ["0.0", "700.0", "1300.0"]);
        assert_eq!(words(&ed.board, "Baseline"), ["700.0", "1300.0"]);
        undo_and_redo(&mut ed, &before);
    }
}

#[test]
fn a_turned_and_a_flipped_component_take_their_dimensions_along() {
    let mut b = tr_model::BoardBuilder::from_board(board("turn"));
    let pad = b.board().pads().iter().nth(1).unwrap().id;
    let at = Point::mil(1000.0, 1400.0);
    let c = b.add_component("U1", "ONE", at, 0.0, tr_model::Side::Top);
    b.pad_mut(pad).unwrap().component = Some(c);
    let before = b.build();
    // the pad stands 100 mil left of the reference point of the component
    let mut ed = BoardEditor::new(before.clone());
    assert!(ed.rotate_by(&[c.into()], 180.0, "Rotate"));
    assert_eq!(words(&ed.board, "Datum"), ["0.0", "800.0", "1300.0"]);
    undo_and_redo(&mut ed, &before);
    // Properties turns by a free angle: 100 * cos 30 = 86.6 left of the reference point
    let mut ed = BoardEditor::new(before.clone());
    ed.edit_with("Rotate", |b| {
        b.rotate_component(c, at, 30.0);
    });
    assert_eq!(words(&ed.board, "Datum"), ["0.0", "613.4", "1300.0"]);
    undo_and_redo(&mut ed, &before);
    let mut ed = BoardEditor::new(before.clone());
    assert!(ed.flip_by(&[c.into()], "Flip"));
    assert_eq!(words(&ed.board, "Datum"), ["0.0", "800.0", "1300.0"]);
    undo_and_redo(&mut ed, &before);
}

#[test]
fn a_deleted_object_frees_its_dimensions_and_is_counted() {
    let before = board("delete");
    let mut ed = BoardEditor::new(before.clone());
    let arc: ObjectId = before.arcs().iter().next().unwrap().id.into();
    let pad: ObjectId = before.pads().iter().next().unwrap().id.into();
    assert_eq!(ed.delete(&[arc, pad], "Delete"), 2);
    // the radius, the leader, the datum and the baseline
    assert_eq!(ed.take_lost_references(), 4);
    assert_eq!(ed.take_lost_references(), 0);
    let kinds = |attached: bool| -> Vec<_> {
        (ed.board.dimensions().iter().enumerate())
            .filter(|(k, _)| ed.board.dimension_is_associative(*k) == attached)
            .filter_map(|(_, d)| d.kind_name())
            .collect()
    };
    assert_eq!(kinds(false), ["Radial", "Leader"]);
    assert_eq!(words(&ed.board, "Radial"), ["0.0"]);
    let (clip, left) = ed.copy_with_dimensions(&[], &[1, 2]);
    assert_eq!((clip.dimensions.len(), left), (2, 0));
    undo_and_redo(&mut ed, &before);
}
