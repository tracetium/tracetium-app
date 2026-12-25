//! Restrictions of a keep-out in a board file (measured): track byte 45, arc byte 56, fill byte 46, region key
//! `KEEPOUTRESTRICTIONS`; read, kept by a save and written into a record that Undo brings back.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{Board, BoardBuilder, Layer, Point, PrimFlags};

fn tmpdir() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("tr_ko_{}_{n}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut read = |n: String| {
        let mut d = Vec::new();
        c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
        (n, d)
    };
    names.into_iter().map(&mut read).collect()
}

fn stream(bytes: &[u8], key: &str) -> Vec<u8> {
    let mut s = streams(bytes).into_iter();
    s.find(|(n, _)| n.trim_start_matches('/') == key).unwrap().1
}

/// A record: layer 1 (top) or 56 (Keep-Out), the keep-out flag, no net, `body` after the head, `len` bytes.
fn record(
    kind: u8,
    layer: u8,
    keepout: bool,
    body: &[u8],
    len: usize,
    mask: (usize, u8),
) -> Vec<u8> {
    let mut b = vec![layer, 0x0c, if keepout { 2 } else { 0 }];
    b.extend([0xff; 10]);
    b.extend(body);
    b.resize(len, 0);
    if let Some(m) = b.get_mut(mask.0) {
        *m = mask.1;
    }
    let mut r = vec![kind];
    r.extend((b.len() as u32).to_le_bytes());
    r.extend(b);
    r
}

fn mils(v: &[f64]) -> Vec<u8> {
    let bytes = |x: &f64| ((x * 10000.0).round() as i32).to_le_bytes();
    v.iter().flat_map(bytes).collect()
}

fn track(layer: u8, keepout: bool, x: f64, len: usize, mask: u8) -> Vec<u8> {
    let b = mils(&[x, 100.0, x, 300.0, 10.0]);
    record(4, layer, keepout, &b, len, (45, mask))
}

fn arc(mask: u8) -> Vec<u8> {
    let mut b = mils(&[500.0, 500.0, 50.0]);
    b.extend(0f64.to_le_bytes());
    b.extend(180f64.to_le_bytes());
    b.extend(mils(&[10.0]));
    record(1, 1, true, &b, 60, (56, mask))
}

fn fill(mask: u8) -> Vec<u8> {
    let mut b = mils(&[700.0, 500.0, 800.0, 600.0]);
    b.extend(0f64.to_le_bytes());
    record(6, 1, true, &b, 50, (46, mask))
}

fn region(x: f64, key: &str) -> Vec<u8> {
    let mut b = vec![0u8; 5];
    let props = format!("V7_LAYER=TOP|NAME= |KIND=0|SUBPOLYINDEX=-1|UNIONINDEX=0{key}\0");
    b.extend((props.len() as u32).to_le_bytes());
    b.extend(props.as_bytes());
    let ring = [(x, 700.0), (x + 50.0, 700.0), (x + 50.0, 750.0), (x, 750.0)];
    b.extend((ring.len() as u32).to_le_bytes());
    for (x, y) in ring {
        b.extend((x * 10000.0f64).to_le_bytes());
        b.extend((y * 10000.0f64).to_le_bytes());
    }
    let len = 13 + b.len();
    record(11, 1, true, &b, len, (usize::MAX, 0))
}

fn file() -> Vec<u8> {
    let dir = tmpdir();
    let sample = dir.join("in.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&sample).unwrap();
    let bytes = std::fs::read(&sample).unwrap();
    let mut s = streams(&bytes);
    for (key, records) in [
        (
            "Tracks6",
            vec![
                track(1, true, 100.0, 49, 27),
                track(56, true, 200.0, 49, 1),
                track(1, true, 300.0, 49, 0),
                // no byte for the restrictions; not a keep-out, the byte says nothing
                track(1, true, 400.0, 45, 0),
                track(1, false, 500.0, 49, 2),
            ],
        ),
        ("Arcs6", vec![arc(2)]),
        ("Fills6", vec![fill(12)]),
        (
            "Regions6",
            vec![
                region(100.0, "|KEEPOUTRESTRICTIONS=16"),
                region(300.0, ""),
                region(500.0, "|KEEPOUTRESTRICTIONS=x"),
            ],
        ),
    ] {
        s.retain(|(n, _)| !n.trim_start_matches('/').starts_with(&format!("{key}/")));
        let count = (records.len() as u32).to_le_bytes().to_vec();
        s.push((format!("/{key}/Header"), count));
        s.push((format!("/{key}/Data"), records.concat()));
    }
    let out = dir.join("out.PcbDoc");
    tr_io_refeda::records::write_compound_like(&out, Some(&bytes), &s).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    bytes
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("ko", bytes).unwrap().0
}

fn save(b: &Board, original: &[u8]) -> Vec<u8> {
    let dir = tmpdir();
    let out = dir.join("saved.PcbDoc");
    write_pcbdoc(b, original, &out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    bytes
}

/// (keep-out, restrictions) of the tracks, arcs, fills and regions, each sorted by place.
fn masks(b: &Board) -> [Vec<(bool, u8)>; 4] {
    let of = |f: &PrimFlags| (f.keepout, f.keepout_restrictions());
    let mut tracks: Vec<_> = b.tracks().iter().collect();
    tracks.sort_by_key(|t| t.start.x);
    [
        tracks.iter().map(|t| of(&t.flags)).collect(),
        b.arcs().iter().map(|t| of(&t.flags)).collect(),
        b.fills().iter().map(|t| of(&t.flags)).collect(),
        b.regions().iter().map(|t| of(&t.flags)).collect(),
    ]
}

fn expected() -> [Vec<(bool, u8)>; 4] {
    [
        vec![(true, 27), (true, 1), (true, 0), (true, 31), (false, 31)],
        vec![(true, 2)],
        vec![(true, 12)],
        vec![(true, 16), (true, 31), (true, 31)],
    ]
}

#[test]
fn restrictions_are_read_where_the_reference_tool_stores_them() {
    let b = read(&file());
    assert_eq!(masks(&b), expected());
    let on_layer = |t: &&tr_model::Track| t.layer == Layer::KeepOut;
    assert_eq!(b.tracks().iter().filter(on_layer).count(), 1);
}

#[test]
fn a_save_keeps_the_restrictions_of_moved_keepouts() {
    let original = file();
    let mut b = BoardBuilder::from_board(read(&original));
    let by = Point::mil(20.0, 0.0);
    let ids: Vec<tr_model::ObjectId> = (b.board().tracks().iter().map(|t| t.id.into()))
        .chain(b.board().arcs().iter().map(|t| t.id.into()))
        .chain(b.board().fills().iter().map(|t| t.id.into()))
        .collect();
    for id in ids {
        b.translate(id, by);
    }
    let saved = save(b.board(), &original);
    assert_ne!(
        stream(&original, "Tracks6/Data"),
        stream(&saved, "Tracks6/Data")
    );
    assert_eq!(
        stream(&original, "Regions6/Data"),
        stream(&saved, "Regions6/Data")
    );
    assert_eq!(masks(&read(&saved)), expected());
}

/// Delete, save, Undo, save: the records are new ones.
#[test]
fn keepouts_brought_back_after_a_save_keep_their_restrictions() {
    let original = file();
    let whole = read(&original);
    let mut b = BoardBuilder::from_board(whole.clone());
    let ids: Vec<tr_model::ObjectId> = (whole.tracks().iter().map(|t| t.id.into()))
        .chain(whole.arcs().iter().map(|t| t.id.into()))
        .chain(whole.fills().iter().map(|t| t.id.into()))
        .collect();
    for id in ids {
        b.remove(id);
    }
    let without = save(b.board(), &original);
    assert!(read(&without).tracks().iter().next().is_none());
    // Undo on the board that was read again
    let mut b = BoardBuilder::from_board(read(&without));
    for t in whole.tracks().iter() {
        let id = b.add_track(t.layer, t.start, t.end, t.width, None);
        b.track_mut(id).unwrap().flags = t.flags;
    }
    for a in whole.arcs().iter() {
        let (s, e) = (a.start_angle, a.end_angle);
        let id = b.add_arc(a.layer, a.center, a.radius, s, e, a.width, None);
        b.arc_mut(id).unwrap().flags = a.flags;
    }
    for f in whole.fills().iter() {
        let id = b.add_fill(f.layer, f.corner1, f.corner2, f.rotation, None);
        b.fill_mut(id).unwrap().flags = f.flags;
    }
    let again = save(b.board(), &without);
    let got = masks(&read(&again));
    assert_eq!(got[..3], expected()[..3]);
}
