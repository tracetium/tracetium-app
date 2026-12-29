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
    file_of(vec![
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
    ])
}

/// The sample board with the records of the given streams replaced.
fn file_of(streams_of: Vec<(&str, Vec<Vec<u8>>)>) -> Vec<u8> {
    let dir = tmpdir();
    let sample = dir.join("in.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&sample).unwrap();
    let bytes = std::fs::read(&sample).unwrap();
    let mut s = streams(&bytes);
    for (key, records) in streams_of {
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

/// The records of the regions, `KEEPOUTRESTRICTIONS` of each.
fn region_keys(bytes: &[u8]) -> Vec<Option<String>> {
    let data = stream(bytes, "Regions6/Data");
    let text = String::from_utf8_lossy(&data);
    text.split("V7_LAYER=")
        .skip(1)
        .map(|r| {
            let r = r.split('\0').next().unwrap();
            let v = r
                .split('|')
                .find_map(|kv| kv.strip_prefix("KEEPOUTRESTRICTIONS="));
            v.map(str::to_string)
        })
        .collect()
}

/// A copy of the keep-out region `r` moved by `by`.
fn add_region(b: &mut BoardBuilder, r: &tr_model::Region, by: Point) {
    let outer = r.shape.outer.translated(by);
    let id = b.add_region(r.layer, tr_model::Shape::new(outer), r.kind, None);
    b.region_mut(id).unwrap().flags = r.flags;
}

/// Copies of every keep-out (Paste adds the same objects), then a save: the copies are keep-outs with the same
/// restrictions in the file.
#[test]
fn copies_of_keepouts_are_saved_as_keepouts() {
    let original = file();
    let b = read(&original);
    let mut e = BoardBuilder::from_board(b.clone());
    let by = |p: Point| p + Point::mil(0.0, 1000.0);
    for t in b.tracks().iter() {
        let id = e.add_track(t.layer, by(t.start), by(t.end), t.width, None);
        e.track_mut(id).unwrap().flags = t.flags;
    }
    for a in b.arcs().iter() {
        let (s, t) = (a.start_angle, a.end_angle);
        let id = e.add_arc(a.layer, by(a.center), a.radius, s, t, a.width, None);
        e.arc_mut(id).unwrap().flags = a.flags;
    }
    for f in b.fills().iter() {
        let id = e.add_fill(f.layer, by(f.corner1), by(f.corner2), f.rotation, None);
        e.fill_mut(id).unwrap().flags = f.flags;
    }
    for r in b.regions().iter() {
        add_region(&mut e, r, Point::mil(0.0, 1000.0));
    }
    let saved = save(e.board(), &original);
    let twice = |v: &[(bool, u8)]| [v, v].concat();
    let [tracks, arcs, fills, regions] = expected();
    let got = masks(&read(&saved));
    assert_eq!(got[1..], [twice(&arcs), twice(&fills), twice(&regions)]);
    let paired: Vec<_> = tracks.iter().flat_map(|t| [*t, *t]).collect();
    assert_eq!(got[0], paired);
    let keys: Vec<Option<String>> = [
        Some("16"),
        None,
        Some("x"),
        Some("16"),
        Some("31"),
        Some("31"),
    ]
    .map(|k| k.map(str::to_string))
    .to_vec();
    assert_eq!(region_keys(&saved), keys);
}

/// A keep-out region into a board without one, then deleted again.
#[test]
fn a_keepout_region_can_be_added_to_another_board_and_deleted() {
    let source = read(&file());
    let region = source.regions().iter().next().unwrap();
    let dir = tmpdir();
    let plain = dir.join("plain.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&plain).unwrap();
    let plain = std::fs::read(&plain).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let mut e = BoardBuilder::from_board(read(&plain));
    add_region(&mut e, region, Point::ORIGIN);
    let saved = save(e.board(), &plain);
    let b = read(&saved);
    let keepouts: Vec<_> = b.regions().iter().filter(|r| r.flags.keepout).collect();
    assert_eq!(keepouts.len(), 1);
    assert_eq!(keepouts[0].flags.keepout_restrictions(), 16);
    assert_eq!(keepouts[0].layer, Layer::Copper(0));
    let id = tr_model::ObjectId::from(keepouts[0].id);
    let mut b = BoardBuilder::from_board(b);
    b.remove(id);
    let after = read(&save(b.board(), &saved));
    assert_eq!(
        after.regions().iter().filter(|r| r.flags.keepout).count(),
        0
    );
}

/// The only track of the file is a short record of an old file, without a byte for the restrictions.
#[test]
fn a_new_keepout_does_not_need_a_long_record_in_the_file() {
    let original = file_of(vec![("Tracks6", vec![track(1, false, 100.0, 45, 0)])]);
    let mut b = BoardBuilder::from_board(read(&original));
    for (y, mask) in [(500.0, 27), (600.0, 31)] {
        let (p, q) = (Point::mil(900.0, y), Point::mil(950.0, y));
        let id = b.add_track(Layer::Copper(0), p, q, tr_model::mil(10.0), None);
        let f = &mut b.track_mut(id).unwrap().flags;
        f.keepout = true;
        f.set_keepout_restrictions(mask);
    }
    let saved = read(&save(b.board(), &original));
    let mut got = masks(&saved)[0].clone();
    got.sort_unstable();
    assert_eq!(got, [(false, 31), (true, 27), (true, 31)]);
}

/// A mask outside the five boxes (unknown bits, negative, not a number) never switches a keep-out off: it forbids
/// every kind and the read reports each such record (review PR 160 r1-1).
#[test]
fn restrictions_outside_the_five_boxes_forbid_everything_and_are_reported() {
    let bytes = file_of(vec![
        (
            "Tracks6",
            vec![
                track(1, true, 100.0, 49, 32),
                track(1, true, 200.0, 49, 255),
                track(1, true, 300.0, 49, 9),
            ],
        ),
        (
            "Regions6",
            vec![
                region(100.0, "|KEEPOUTRESTRICTIONS=256"),
                region(300.0, "|KEEPOUTRESTRICTIONS=32"),
                region(500.0, "|KEEPOUTRESTRICTIONS=-1"),
                region(700.0, "|KEEPOUTRESTRICTIONS=x"),
                region(900.0, "|KEEPOUTRESTRICTIONS=5"),
            ],
        ),
    ]);
    let (b, st) = read_pcbdoc_bytes("ko", &bytes).unwrap();
    let [tracks, _, _, regions] = masks(&b);
    assert_eq!(tracks, [(true, 31), (true, 31), (true, 9)]);
    assert_eq!(
        regions,
        [(true, 31), (true, 31), (true, 31), (true, 31), (true, 5)]
    );
    let reported: Vec<_> = st
        .skipped
        .iter()
        .filter(|s| s.contains("outside 0..31"))
        .collect();
    assert_eq!(reported.len(), 6, "{reported:?}");
    assert!(reported
        .iter()
        .any(|s| s.starts_with("track") && s.contains(" 32 ")));
    assert!(reported
        .iter()
        .any(|s| s.starts_with("region") && s.contains(" 256 ")));
    assert!(reported
        .iter()
        .any(|s| s.starts_with("region") && s.contains("not a number")));
}

/// A board whose only free region is an old keep-out without `KEEPOUTRESTRICTIONS`: a new plain copper region is
/// saved as plain copper, not as a copy of that keep-out (review PR 160 r1-2).
#[test]
fn a_new_copper_region_does_not_copy_an_old_keepout_record() {
    let original = file_of(vec![("Regions6", vec![region(300.0, "|KEEPOUT=TRUE")])]);
    let mut b = BoardBuilder::from_board(read(&original));
    let ring = [
        (900.0, 700.0),
        (950.0, 700.0),
        (950.0, 750.0),
        (900.0, 750.0),
    ];
    let outer = tr_model::Contour::from_points(ring.iter().map(|&(x, y)| Point::mil(x, y)));
    b.add_region(
        Layer::Copper(0),
        tr_model::Shape::new(outer),
        tr_model::RegionKind::Copper,
        None,
    );
    let bytes = save(b.board(), &original);
    let saved = read(&bytes);
    let mut got: Vec<_> = saved
        .regions()
        .iter()
        .map(|r| (r.shape.outer.bbox().min.x, r.flags.keepout))
        .collect();
    got.sort_unstable();
    assert_eq!(
        got,
        [
            (Point::mil(300.0, 0.0).x, true),
            (Point::mil(900.0, 0.0).x, false)
        ]
    );
    let text = String::from_utf8_lossy(&stream(&bytes, "Regions6/Data")).into_owned();
    assert_eq!(text.matches("KEEPOUT=TRUE").count(), 1, "{text}");
}
