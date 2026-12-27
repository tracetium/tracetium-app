//! The designator string of a component, moved or turned on its own, is saved where it is – also when its component
//! moves, turns or flips in the same session, and on a component added in it.
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::{snap_component_to_file_grid, write_pcbdoc};
use tr_io_refeda::sample::write_sample_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, ComponentId, Point, Text, TextRole};

fn designator(b: &Board, name: &str) -> Text {
    let c = b.component_by_designator(name).unwrap().id;
    let own = |t: &&Text| t.component == Some(c) && t.role == TextRole::Designator;
    b.texts().iter().find(own).unwrap().clone()
}

/// The board after `edit` of the sample and saving it, and as it was edited; with the bytes of the saved file.
fn saved(test: &str, edit: impl FnOnce(&mut BoardBuilder, ComponentId)) -> (Board, Board, Vec<u8>) {
    let dir = std::env::temp_dir().join(format!("tr-own-text-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("T.PcbDoc");
    write_sample_pcbdoc(&path).unwrap();
    let template = std::fs::read(&path).unwrap();
    let (board, _) = read_pcbdoc_bytes("T", &template).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().id;
    let mut b = BoardBuilder::from_board(board);
    edit(&mut b, r1);
    let edited = b.build();
    write_pcbdoc(&edited, &template, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (read_pcbdoc_bytes("T", &bytes).unwrap().0, edited, bytes)
}

fn shift_designator(b: &mut BoardBuilder, name: &str, d: Point, turn: f64) {
    let id = designator(b.board(), name).id;
    let t = b.text_mut(id).unwrap();
    t.position = t.position + d;
    t.rotation = (t.rotation + turn).rem_euclid(360.0);
}

fn assert_same_place(read: &Board, edited: &Board, name: &str) {
    let (r, e) = (designator(read, name), designator(edited, name));
    assert_eq!((r.position, r.rotation), (e.position, e.rotation));
    assert_eq!((r.mirrored, r.layer), (e.mirrored, e.layer));
    let place = |b: &Board| b.component_by_designator(name).unwrap().position;
    assert_eq!(place(read), place(edited));
}

fn by(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

#[test]
fn a_moved_designator_stays_there_and_its_component_no_longer_places_it() {
    let (read, edited, bytes) = saved("move", |b, _| {
        shift_designator(b, "R1", by(40.0, -25.0), 90.0);
    });
    assert_same_place(&read, &edited, "R1");
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(&bytes)).unwrap();
    let mut records = Vec::new();
    let mut stream = file.open_stream("/Components6/Data").unwrap();
    std::io::Read::read_to_end(&mut stream, &mut records).unwrap();
    let records = String::from_utf8_lossy(&records).into_owned();
    assert!(records.contains("|NAMEAUTOPOSITION=0"), "{records}");
}

#[test]
fn a_designator_moved_with_and_without_its_component_is_saved_in_both_places() {
    let (read, edited, _) = saved("both", |b, r1| {
        b.translate(r1, by(100.0, 50.0));
        shift_designator(b, "R1", by(-15.0, 30.0), 0.0);
    });
    assert_same_place(&read, &edited, "R1");
}

#[test]
fn a_designator_moved_after_its_component_was_turned_and_flipped_is_saved_in_place() {
    let (read, edited, _) = saved("flip", |b, r1| {
        let at = b.board().component(r1).unwrap().position;
        b.flip_component(r1, at.x);
        b.rotate_component(r1, at, 90.0);
        snap_component_to_file_grid(b, r1);
        shift_designator(b, "R1", by(12.0, 8.0), 180.0);
    });
    assert_same_place(&read, &edited, "R1");
}

#[test]
fn a_moved_designator_of_a_component_added_in_the_session_is_saved_in_place() {
    let (read, edited, _) = saved("added", |b, r1| {
        let mut copy = b.board().component(r1).unwrap().clone();
        copy.designator = "R2".into();
        let mut parts = b.board().component_parts(r1);
        for t in &mut parts.texts {
            if t.role == TextRole::Designator {
                t.text = "R2".into();
            }
        }
        let r2 = b.add_component_copy(&copy, &parts);
        b.translate(r2, by(300.0, 0.0));
        shift_designator(b, "R2", by(20.0, 35.0), 90.0);
    });
    assert_same_place(&read, &edited, "R2");
}
