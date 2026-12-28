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
    assert_eq!(r.position, e.position);
    // the file holds the sum of several turns without their rounding
    let turn = (r.rotation - e.rotation).abs();
    assert!(turn < 1e-9, "{} {}", r.rotation, e.rotation);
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

/// A copy of the component `of` named `name`, 300 mil beside it.
fn add_copy(b: &mut BoardBuilder, of: ComponentId, name: &str) {
    let mut copy = b.board().component(of).unwrap().clone();
    copy.designator = name.into();
    let mut parts = b.board().component_parts(of);
    for t in &mut parts.texts {
        if t.role == TextRole::Designator {
            t.text = name.into();
        }
    }
    let id = b.add_component_copy(&copy, &parts);
    b.translate(id, by(300.0, 0.0));
}

#[test]
fn a_moved_designator_of_a_component_added_in_the_session_is_saved_in_place() {
    let (read, edited, _) = saved("added", |b, r1| {
        add_copy(b, r1, "R2");
        shift_designator(b, "R2", by(20.0, 35.0), 90.0);
    });
    assert_same_place(&read, &edited, "R2");
}

/// The place number of the designator in the record of each component, in the order of the file.
fn designator_places(bytes: &[u8]) -> Vec<Option<String>> {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut records = Vec::new();
    let mut stream = file.open_stream("/Components6/Data").unwrap();
    std::io::Read::read_to_end(&mut stream, &mut records).unwrap();
    let text = String::from_utf8_lossy(&records).into_owned();
    (text.split("|PATTERN=").skip(1))
        .map(|r| {
            let (_, v) = r.split_once("|NAMEAUTOPOSITION=")?;
            Some(v.chars().take_while(char::is_ascii_digit).collect())
        })
        .collect()
}

#[test]
fn a_copy_keeps_the_automatic_place_of_its_designator_until_that_is_moved() {
    // R1 of this board places its designator itself: the number a move writes, changed from 0 to 3
    let (_, _, mut bytes) = saved("automatic", |b, _| {
        shift_designator(b, "R1", by(40.0, -25.0), 90.0);
    });
    let key = b"|NAMEAUTOPOSITION=0";
    let found: Vec<usize> = (0..bytes.len() - key.len())
        .filter(|i| bytes[*i..].starts_with(key))
        .collect();
    assert_eq!(found.len(), 1);
    bytes[found[0] + key.len() - 1] = b'3';
    let before = designator_places(&bytes);
    let three = Some("3".to_string());
    assert_eq!(before.iter().filter(|p| **p == three).count(), 1);

    let copied = |test: &str, edit: &dyn Fn(&mut BoardBuilder)| {
        let (board, _) = read_pcbdoc_bytes("T", &bytes).unwrap();
        let r1 = board.component_by_designator("R1").unwrap().id;
        let mut b = BoardBuilder::from_board(board);
        add_copy(&mut b, r1, "R2");
        edit(&mut b);
        let edited = b.build();
        let path =
            std::env::temp_dir().join(format!("tr-own-text-{test}-{}.PcbDoc", std::process::id()));
        write_pcbdoc(&edited, &bytes, &path).unwrap();
        let written = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let read = read_pcbdoc_bytes("T", &written).unwrap().0;
        assert_same_place(&read, &edited, "R2");
        let places = designator_places(&written);
        assert_eq!(places[..before.len()], before, "{test}: the others stay");
        places.last().unwrap().clone()
    };
    let turn = |b: &mut BoardBuilder| {
        let c = b.board().component_by_designator("R2").unwrap();
        let (id, at) = (c.id, c.position);
        b.rotate_component(id, at, 90.0);
        snap_component_to_file_grid(b, id);
    };
    assert_eq!(copied("copy", &|_| ()), three);
    assert_eq!(copied("turned", &turn), three);
    let moved = |b: &mut BoardBuilder| shift_designator(b, "R2", by(20.0, 35.0), 0.0);
    assert_eq!(copied("moved", &moved).as_deref(), Some("0"));
    // however little it is turned; a turn of the whole component in parts that add up is none of the designator's own
    for by_hand in [0.0004, -0.0004] {
        let little = |b: &mut BoardBuilder| shift_designator(b, "R2", Point::ORIGIN, by_hand);
        assert_eq!(copied("little", &little).as_deref(), Some("0"), "{by_hand}");
    }
    let in_parts = |b: &mut BoardBuilder| {
        let c = b.board().component_by_designator("R2").unwrap();
        let (id, at) = (c.id, c.position);
        for part in [18.1, 34.3, 37.6] {
            b.rotate_component(id, at, part);
        }
        snap_component_to_file_grid(b, id);
    };
    assert_eq!(copied("parts", &in_parts), three);
    // the same for the component that was in the file
    let (board, _) = read_pcbdoc_bytes("T", &bytes).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().clone();
    let mut b = BoardBuilder::from_board(board);
    for part in [18.1, 34.3, 37.6] {
        b.rotate_component(r1.id, r1.position, part);
    }
    snap_component_to_file_grid(&mut b, r1.id);
    let path = std::env::temp_dir().join(format!("tr-own-text-old-{}.PcbDoc", std::process::id()));
    write_pcbdoc(&b.build(), &bytes, &path).unwrap();
    let written = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(designator_places(&written), before);
    let both = |b: &mut BoardBuilder| {
        turn(b);
        moved(b);
    };
    assert_eq!(copied("both", &both).as_deref(), Some("0"));
}
