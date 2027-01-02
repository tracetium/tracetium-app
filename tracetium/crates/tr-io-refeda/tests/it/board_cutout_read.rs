//! Q-224 – a board cut-out as RefEDA 26 stores it (measured on a synthetic board): a record on layer byte 56 (Keep-Out)
//! in both region streams with `V7_LAYER=MULTILAYER|…|LAYER=KEEPOUT|KEEPOUT=TRUE|ISBOARDCUTOUT=TRUE|KIND=0`. It was
//! read as a solid keep-out region: no hole in the Gerber profile and in 3D, no board edge for the rule check. RefEDA
//! takes `KIND=3` without the key as a cut-out too, and `KIND=0` without the key as a plain region. The records here
//! are built byte by byte in the measured layout, not with the writer under test.
use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{
    mil, ArcEdge, Board, BoardBuilder, Contour, Layer, Point, Region, RegionKind, Shape, Vertex,
};

const STREAMS: [&str; 2] = ["Regions6", "ShapeBasedRegions6"];

/// Head, properties and vertex count of a measured cut-out record; the vertices follow.
fn record(keys: &str, arcs: bool, n: u32, vertices: &[u8]) -> Vec<u8> {
    let mut b = vec![56u8, 0x0c, 0];
    b.extend([0xff; 10]);
    b.extend([0; 5]);
    let shape_based = if arcs { "TRUE" } else { "FALSE" };
    let props = format!(
        "V7_LAYER=MULTILAYER|NAME= |LAYER=KEEPOUT|KEEPOUT=TRUE|{keys}|SUBPOLYINDEX=-1|UNIONINDEX=0|\
         ARCRESOLUTION=0.5mil|ISSHAPEBASED={shape_based}|CAVITYHEIGHT=0mil\0"
    );
    b.extend((props.len() as u32).to_le_bytes());
    b.extend(props.as_bytes());
    b.extend(n.to_le_bytes());
    b.extend(vertices);
    let mut r = vec![11u8];
    r.extend((b.len() as u32).to_le_bytes());
    r.extend(b);
    r
}

/// The record of a 400 mil square from (`x`, 1300) mil in both streams; `round` = its upper right corner has a
/// radius of 100 mil (`Regions6` then holds chords, the other stream the arc).
fn square(keys: &str, x: i32, round: bool) -> [Vec<u8>; 2] {
    let (l, r, d, u) = (x, x + 400, 1300, 1700);
    let (cx, cy) = (r - 100, u - 100);
    // counter-clockwise, as RefEDA stores them (measured)
    let mut plain = vec![(l, d), (r, d)];
    let mut exact: Vec<(i32, i32, bool)> = vec![(l, d, false), (r, d, false)];
    if round {
        plain.push((r, cy));
        plain.push((cx + 71, cy + 71));
        plain.push((cx, u));
        exact.push((r, cy, true));
        exact.push((cx, u, false));
    } else {
        plain.push((r, u));
        exact.push((r, u, false));
    }
    plain.push((l, u));
    exact.push((l, u, false));
    let n = exact.len() as u32;
    exact.push(exact[0]);
    let unit = |v: i32| v * 10_000;
    let mut a = Vec::new();
    for (x, y) in &plain {
        a.extend(f64::from(unit(*x)).to_le_bytes());
        a.extend(f64::from(unit(*y)).to_le_bytes());
    }
    let mut b = Vec::new();
    for (x, y, arc) in &exact {
        b.push(u8::from(*arc));
        let c = if *arc { [cx, cy, 100] } else { [0; 3] };
        for v in [*x, *y, c[0], c[1], c[2]] {
            b.extend(unit(v).to_le_bytes());
        }
        b.extend(0f64.to_le_bytes());
        b.extend(if *arc { 90f64 } else { 0.0 }.to_le_bytes());
    }
    [
        record(keys, round, plain.len() as u32, &a),
        record(keys, round, n, &b),
    ]
}

fn sample() -> Vec<u8> {
    let p = std::env::temp_dir().join(format!("tr_cutout_read_{}_{}", std::process::id(), id()));
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let b = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    b
}

fn id() -> usize {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The sample board with these region records and no other.
fn file(records: &[[Vec<u8>; 2]]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(sample())).unwrap();
    for (k, s) in STREAMS.iter().enumerate() {
        let data: Vec<u8> = records.iter().flat_map(|r| r[k].clone()).collect();
        c.create_storage_all(format!("/{s}")).unwrap();
        let head = (records.len() as u32).to_le_bytes();
        for (name, d) in [("Header", &head[..]), ("Data", &data[..])] {
            c.create_stream(format!("/{s}/{name}"))
                .unwrap()
                .write_all(d)
                .unwrap();
        }
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("t", bytes).unwrap().0
}

fn save(b: &Board, original: &[u8]) -> Vec<u8> {
    let p = std::env::temp_dir().join(format!("tr_cutout_save_{}_{}", std::process::id(), id()));
    write_pcbdoc(b, original, &p).unwrap();
    let out = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    out
}

fn stream(bytes: &[u8], storage: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut v = Vec::new();
    c.open_stream(format!("/{storage}/Data"))
        .unwrap()
        .read_to_end(&mut v)
        .unwrap();
    v
}

/// (layer byte, properties) of the records of a region stream.
fn records(d: &[u8]) -> Vec<(u8, String)> {
    let (mut o, mut out) = (0, Vec::new());
    let u32_at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
    while o + 5 <= d.len() {
        let pl = u32_at(o + 23);
        let t = String::from_utf8_lossy(&d[o + 27..o + 27 + pl]);
        out.push((d[o + 5], t.trim_end_matches('\0').to_string()));
        o += 5 + u32_at(o + 1);
    }
    out
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn straight(x: f64) -> Contour {
    Contour::from_points([
        pt(x, 1300.0),
        pt(x + 400.0, 1300.0),
        pt(x + 400.0, 1700.0),
        pt(x, 1700.0),
    ])
}

const REFEDA: &str = "ISBOARDCUTOUT=TRUE|KIND=0";

#[test]
fn every_measured_form_of_a_board_cutout_is_read() {
    for (keys, kind) in [
        (REFEDA, RegionKind::BoardCutout),
        ("KIND=3", RegionKind::BoardCutout),
        ("ISBOARDCUTOUT=TRUE|KIND=3", RegionKind::BoardCutout),
        ("KIND=0", RegionKind::Copper),
        ("ISBOARDCUTOUT=FALSE|KIND=0", RegionKind::Copper),
    ] {
        let bytes = file(&[square(keys, 2100, true), square(keys, 1300, false)]);
        let b = read(&bytes);
        let r: Vec<&Region> = b.regions().iter().collect();
        assert_eq!(r.len(), 2, "{keys}");
        assert!(r.iter().all(|r| r.kind == kind), "{keys}");
        let cut = kind == RegionKind::BoardCutout;
        assert_eq!(b.board_cutouts().count(), if cut { 2 } else { 0 }, "{keys}");
        let layer = if cut {
            Layer::MultiLayer
        } else {
            Layer::KeepOut
        };
        assert!(r.iter().all(|r| r.layer == layer), "{keys}");
        assert_eq!(r[1].shape.outer, straight(1300.0), "{keys}");
        // the corner is the true arc of the shape-based copy
        let mut round = straight(2100.0);
        round.vertices[2] = Vertex {
            p: pt(2500.0, 1600.0),
            arc: Some(ArcEdge {
                center: pt(2400.0, 1600.0),
                ccw: true,
            }),
        };
        round.vertices.insert(3, Vertex::line(pt(2400.0, 1700.0)));
        assert_eq!(r[0].shape.outer, round, "{keys}");
    }
}

/// Moved, reshaped, deleted and left alone: a cut-out of RefEDA stays one, in RefEDA's own form.
#[test]
fn a_refeda_cutout_survives_editing_and_saving() {
    let bytes = file(&[square(REFEDA, 2100, true), square(REFEDA, 1300, false)]);
    let b = read(&bytes);
    let ids: Vec<_> = b.regions().iter().map(|r| r.id).collect();
    // another object is edited: both records stay byte for byte
    let mut e = BoardBuilder::from_board(b.clone());
    let track = b.tracks().iter().next().unwrap().id;
    e.translate(track, pt(10.0, 0.0));
    let saved = save(&e.build(), &bytes);
    for s in STREAMS {
        assert_eq!(stream(&saved, s), stream(&bytes, s), "{s}");
    }
    // the first one is moved, the second one gets another corner
    let mut e = BoardBuilder::from_board(b.clone());
    e.translate(ids[0], pt(0.0, -50.0));
    e.region_mut(ids[1]).unwrap().shape.outer.vertices[2].p = pt(1750.0, 1750.0);
    let edited = e.build();
    let saved = save(&edited, &bytes);
    let back = read(&saved);
    // a record written anew runs clockwise
    let shapes = |b: &Board| -> Vec<Contour> { b.board_cutouts().map(|c| c.1.cw()).collect() };
    assert_eq!(shapes(&back), shapes(&edited));
    for s in STREAMS {
        let recs = records(&stream(&saved, s));
        assert_eq!(recs.len(), 2, "{s}");
        for (layer, p) in recs {
            assert_eq!(layer, 56, "{s}: {p}");
            assert!(p.contains("|ISBOARDCUTOUT=TRUE"), "{s}: {p}");
            assert!(p.starts_with("V7_LAYER=MULTILAYER|"), "{s}: {p}");
        }
    }
    let mut e = BoardBuilder::from_board(b);
    e.remove(ids[0]);
    assert_eq!(read(&save(&e.build(), &bytes)).board_cutouts().count(), 1);
}

/// Properties changes the lock and the kind without touching the outline, which stays counter-clockwise.
#[test]
fn the_lock_and_the_kind_of_a_refeda_cutout_are_saved() {
    let bytes = file(&[square(REFEDA, 2100, true), square(REFEDA, 1300, false)]);
    let b = read(&bytes);
    for k in 0..2 {
        let id = b.regions().iter().nth(k).unwrap().id;
        let shape = b.region(id).unwrap().shape.outer.cw();
        for (kind, layer, locked) in [
            (RegionKind::BoardCutout, Layer::MultiLayer, true),
            (RegionKind::Copper, Layer::Copper(0), false),
            (RegionKind::PolygonCutout, Layer::Copper(1), false),
        ] {
            let mut e = BoardBuilder::from_board(b.clone());
            let r = e.region_mut(id).unwrap();
            (r.kind, r.layer, r.flags.locked) = (kind, layer, locked);
            let back = read(&save(&e.build(), &bytes));
            assert_eq!(back.regions().len(), 2);
            let r = back.regions().iter().last().unwrap();
            assert_eq!((r.kind, r.layer, r.flags.locked), (kind, layer, locked));
            assert_eq!(r.shape.outer, shape);
        }
    }
}

/// A new copper region takes a free copper record of the file as its pattern; a cut-out with `KIND=0` is not one.
#[test]
fn a_new_copper_region_does_not_become_a_cutout() {
    let bytes = file(&[square(REFEDA, 1300, false)]);
    let mut e = BoardBuilder::from_board(read(&bytes));
    for (x, kind) in [
        (100.0, RegionKind::Copper),
        (700.0, RegionKind::BoardCutout),
    ] {
        let layer = if kind == RegionKind::Copper {
            Layer::Copper(0)
        } else {
            Layer::MultiLayer
        };
        e.add_region(layer, Shape::new(straight(x)), kind, None);
    }
    let saved = save(&e.build(), &bytes);
    let kinds: Vec<_> = read(&saved).regions().iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            RegionKind::BoardCutout,
            RegionKind::Copper,
            RegionKind::BoardCutout
        ]
    );
    for s in STREAMS {
        let recs = records(&stream(&saved, s));
        assert_eq!(recs[1].0, 1, "{s}");
        assert!(!recs[1].1.contains("CUTOUT"), "{s}: {}", recs[1].1);
        assert_eq!(recs[2].0, 56, "{s}");
        for k in ["LAYER=KEEPOUT", "KEEPOUT=TRUE", "ISBOARDCUTOUT=TRUE"] {
            assert!(recs[2].1.contains(&format!("|{k}")), "{s}: {}", recs[2].1);
        }
    }
}

/// Q-520: RefEDA stores a cut-out it read as `KIND=3` again as `KIND=0` with the flags (measured). A new cut-out
/// gets exactly the keys of the measured record, also beside one with `KIND=3`; that one is moved and stays a cut-out.
#[test]
fn a_written_cutout_has_the_keys_of_the_measured_record() {
    let keys = |p: &str| -> Vec<String> {
        let mut k: Vec<String> = p.split('|').map(str::to_string).collect();
        k.sort();
        k
    };
    let measured = &records(&square(REFEDA, 1300, false)[0])[0].1;
    let old = file(&[square("ISBOARDCUTOUT=TRUE|KIND=3", 1300, false)]);
    let bare = file(&[square("KIND=3", 1300, false)]);
    for bytes in [old, bare, file(&[]), sample()] {
        let b = read(&bytes);
        let first = b.board_cutouts().count();
        let mut e = BoardBuilder::from_board(b.clone());
        for r in b.regions().iter() {
            e.translate(r.id, pt(0.0, 50.0));
        }
        e.add_region(
            Layer::MultiLayer,
            Shape::new(straight(700.0)),
            RegionKind::BoardCutout,
            None,
        );
        let edited = e.build();
        let saved = save(&edited, &bytes);
        assert_eq!(read(&saved).board_cutouts().count(), first + 1);
        for s in STREAMS {
            let recs = records(&stream(&saved, s));
            assert_eq!(recs.len(), records(&stream(&bytes, s)).len() + 1, "{s}");
            let (layer, p) = recs.last().unwrap();
            assert_eq!(*layer, 56, "{s}");
            assert_eq!(keys(p), keys(measured), "{s}");
        }
    }
}

/// Q-456: only a board of the reference tool pours past its outline without a rule for it, also after a save.
#[test]
fn a_read_board_pours_past_its_edge() {
    assert!(!Board::builder(2, mil(62.0)).board().pours_pass_edge());
    let bytes = sample();
    let board = read(&bytes);
    assert!(board.pours_pass_edge());
    assert!(read(&save(&board, &bytes)).pours_pass_edge());
}
