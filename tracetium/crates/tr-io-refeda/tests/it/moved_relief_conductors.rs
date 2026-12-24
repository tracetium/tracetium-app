//! Thermal relief conductors moved by hand name their pad or via by its number in the file (Q-438). Deleting a via or a
//! pad used to leave the numbers as they were, so the moved conductors went to another one.
use crate::pad_via_mask_records::{pad_id, read, streams, Tmp, HOLE_PAD, SMD_PAD};
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Point, ViaId};

const DATA: &str = "/CustomReliefs/Data";
const HEADER: &str = "/CustomReliefs/Header";

fn record(kind: &str, index: usize) -> String {
    format!("|PRIMITIVEINDEX={index}|OBJECTID={kind}|LAYERTORELIEF0LAYER=TOP|LAYERTORELIEF0CR0_PARAM=0.750000|LAYERTORELIEF0CR0_INDEX=2")
}

fn stream_of(records: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in records {
        out.extend(u32::try_from(r.len() + 1).unwrap().to_le_bytes());
        out.extend(r.as_bytes());
        out.push(0);
    }
    out
}

fn with_reliefs(file: &[u8], count: usize, data: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file.to_vec())).unwrap();
    c.create_storage("/CustomReliefs").unwrap();
    let header = u32::try_from(count).unwrap().to_le_bytes();
    for (name, bytes) in [(HEADER, &header[..]), (DATA, data)] {
        std::io::Write::write_all(&mut c.create_stream(name).unwrap(), bytes).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The sample with three vias (numbers 0 to 2) and moved conductors on the lands given.
fn board_file(t: &Tmp, lands: &[(&str, usize)]) -> Vec<u8> {
    let sample = t.sample();
    let mut b = BoardBuilder::from_board(read(&sample));
    for x in [300.0, 500.0] {
        b.add_via(Point::new(mil(x), mil(300.0)), mil(24.0), mil(12.0), None);
    }
    let file = t.save(b.board(), &sample).unwrap();
    let records: Vec<String> = lands.iter().map(|(k, i)| record(k, *i)).collect();
    with_reliefs(&file, records.len(), &stream_of(&records))
}

fn via(b: &Board, k: usize) -> ViaId {
    b.vias().iter().nth(k).unwrap().id
}

fn assert_reliefs(file: &[u8], lands: &[(&str, usize)]) {
    let s = streams(file);
    let want: Vec<String> = lands.iter().map(|(k, i)| record(k, *i)).collect();
    assert_eq!(
        String::from_utf8_lossy(&s[DATA]),
        String::from_utf8_lossy(&stream_of(&want))
    );
    assert_eq!(s[HEADER], u32::try_from(want.len()).unwrap().to_le_bytes());
}

#[test]
fn deleting_a_via_or_pad_keeps_the_others_moved_conductors() {
    let t = Tmp::new("moved_reliefs");
    let lands = [("Pad", 2), ("Via", 0), ("Pad", 3), ("Via", 1), ("Via", 2)];
    let file = board_file(&t, &lands);
    let delete = |edit: &dyn Fn(&mut BoardBuilder)| {
        let mut b = BoardBuilder::from_board(read(&file));
        edit(&mut b);
        t.save(b.board(), &file).unwrap()
    };
    // the first via: its own record goes, the later vias move up, the pads stay
    let out = delete(&|b| {
        let id = via(b.board(), 0);
        b.remove(id);
    });
    assert_reliefs(&out, &[("Pad", 2), ("Pad", 3), ("Via", 0), ("Via", 1)]);
    let out = delete(&|b| {
        let (first, last) = (via(b.board(), 0), via(b.board(), 2));
        b.remove(first);
        b.remove(last);
    });
    assert_reliefs(&out, &[("Pad", 2), ("Pad", 3), ("Via", 0)]);
    let out = delete(&|b| {
        let id = pad_id(b.board(), HOLE_PAD);
        b.remove(id);
    });
    assert_reliefs(&out, &[("Via", 0), ("Pad", 2), ("Via", 1), ("Via", 2)]);
    // nothing in front of a moved one is deleted, or nothing at all: the stream stays
    let out = delete(&|b| {
        b.add_via(
            Point::new(mil(700.0), mil(300.0)),
            mil(24.0),
            mil(12.0),
            None,
        );
    });
    assert_reliefs(&out, &lands);
}

#[test]
fn the_last_moved_conductors_leave_an_empty_stream() {
    let t = Tmp::new("moved_reliefs_last");
    let file = board_file(&t, &[("Pad", SMD_PAD)]);
    let mut b = BoardBuilder::from_board(read(&file));
    let id = pad_id(b.board(), SMD_PAD);
    b.remove(id);
    assert_reliefs(&t.save(b.board(), &file).unwrap(), &[]);
}

#[test]
fn unreadable_moved_conductors_stop_the_deletion() {
    let t = Tmp::new("moved_reliefs_bad");
    let plain = board_file(&t, &[]);
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(plain)).unwrap();
    c.remove_storage_all("/CustomReliefs").unwrap();
    let plain = c.into_inner().into_inner();
    let good = stream_of(&[record("Via", 1)]);
    let cases = [
        good[..good.len() - 3].to_vec(),
        stream_of(&[record("Fill", 1)]),
        stream_of(&["|OBJECTID=Via|LAYERTORELIEF0LAYER=TOP".into()]),
        stream_of(&["|PRIMITIVEINDEX=-1|OBJECTID=Via".into()]),
    ];
    for data in cases {
        let file = with_reliefs(&plain, 1, &data);
        let mut b = BoardBuilder::from_board(read(&file));
        let id = via(b.board(), 0);
        b.remove(id);
        let e = t.save(b.board(), &file).map(|f| f.len()).unwrap_err();
        assert!(e.contains("moved thermal relief conductors"), "{e}");
        // other edits of such a file are saved and leave the stream alone
        let out = t.save(&read(&file), &file).unwrap();
        assert_eq!(streams(&out)[DATA], data);
    }
}
