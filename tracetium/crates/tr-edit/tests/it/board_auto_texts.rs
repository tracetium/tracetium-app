//! Rotate and flip of a component whose designator has an automatic place (Q-137): the string goes to its place
//! in the same step, and undo takes back exactly what was.
use tr_edit::BoardEditor;
use tr_model::auto_text::AutoPlace;
use tr_model::{Board, BoardBuilder, ObjectId, TextRole};

fn board() -> (Board, tr_model::ComponentId, tr_model::TextId) {
    let p = std::env::temp_dir().join(format!("tr_auto_texts_{}.PcbDoc", std::process::id()));
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let one = ONE.lock();
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let b = tr_io_refeda::pcbdoc::read_pcbdoc(&p).unwrap().0;
    drop(std::fs::remove_file(&p));
    drop(one);
    let c = b.component_by_designator("R1").unwrap().id;
    let own = |t: &&tr_model::Text| t.component == Some(c) && t.role == TextRole::Designator;
    let t = b.texts().iter().find(own).unwrap().id;
    let mut b = BoardBuilder::from_board(b);
    b.text_mut(t).unwrap().auto_place = AutoPlace::from_code(8);
    (b.build(), c, t)
}

#[test]
fn rotate_and_flip_undo_and_redo_exactly() {
    let (b, c, t) = board();
    let ids: [ObjectId; 1] = [c.into()];
    let before = b.clone();
    let mut e = BoardEditor::new(b);
    let mut states = vec![before];
    assert!(e.rotate_by(&ids, 90.0, "Rotate"));
    states.push(e.board.clone());
    assert!(e.flip_by(&ids, "Flip"));
    states.push(e.board.clone());
    // other words leave the string where it is, the next rotation places it
    assert!(e.set_component_text(c, TextRole::Designator, "R1234", "Rename"));
    let place = |b: &Board| b.texts().get(t).unwrap().position;
    assert_eq!(place(&e.board), place(&states[2]));
    states.push(e.board.clone());
    assert!(e.rotate_by(&ids, 90.0, "Rotate"));
    states.push(e.board.clone());
    let texts = |b: &Board| b.texts().iter().cloned().collect::<Vec<_>>();
    for (from, to) in [(0, 1), (1, 2), (3, 4)] {
        assert_ne!(place(&states[from]), place(&states[to]));
    }
    assert_eq!(e.undo_depth(), 4);
    for s in states.iter().rev().skip(1) {
        assert!(e.undo());
        assert_eq!(texts(&e.board), texts(s));
        assert_eq!(e.board.component(c), s.component(c));
    }
    for s in &states[1..] {
        assert!(e.redo());
        assert_eq!(texts(&e.board), texts(s));
        assert_eq!(e.board.component(c), s.component(c));
    }
}
