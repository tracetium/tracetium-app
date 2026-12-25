//! Boards and footprint libraries with ONE damaged field of ONE record: the readers never panic, end and stay within a
//! memory limit; a footprint library reports every record it cannot use. The generator and its settings (a long run)
//! are in `damaged/mod.rs`.

mod damaged;

use damaged::{damage_framed, run, stream, walk_framed, with_stream, Framing, Rng};
use std::io::Write;
use tr_io_refeda::{pcbdoc, pcblib, pcbwrite, sample};
use tr_model::{mil, BoardBuilder, Layer, Point};

fn file(name: &str, write: impl FnOnce(&std::path::Path) -> std::io::Result<()>) -> Vec<u8> {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("tr_damaged_pcb_{}_{k}_{name}", std::process::id()));
    write(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    bytes
}

/// A path for a file that a test writes, removed afterwards.
fn file_name(test: impl FnOnce(&std::path::Path)) {
    let path = std::env::temp_dir().join(format!("tr_damaged_out_{}.PcbLib", std::process::id()));
    test(&path);
    let _ = std::fs::remove_file(&path);
}

/// The sample board with at least one record in every stream of [`STREAMS`]: an arc, a fill and a dimension from the board
/// writer, 3D bodies and their models from a sample footprint, one group of component parameters.
fn board() -> Vec<u8> {
    let sound = file("Demo.PcbDoc", sample::write_sample_pcbdoc);
    let (b, _) = pcbdoc::read_pcbdoc_bytes("Demo", &sound).unwrap();
    let p = |x, y| Point::mil(x, y);
    let (dim, record) = pcbdoc::new_linear_dimension(
        &b,
        Layer::Mechanical(1),
        p(100.0, 100.0),
        p(900.0, 100.0),
        p(500.0, 300.0),
        0.0,
    )
    .unwrap();
    let mut edit = BoardBuilder::from_board(b);
    edit.add_arc(
        Layer::Copper(0),
        p(700.0, 900.0),
        mil(50.0),
        0.0,
        90.0,
        mil(10.0),
        None,
    );
    edit.add_fill(
        Layer::Copper(0),
        p(800.0, 900.0),
        p(850.0, 950.0),
        0.0,
        None,
    );
    edit.add_dimension(dim, record);
    let edited = edit.build();
    let written = file("Full.PcbDoc", |path| {
        pcbwrite::write_pcbdoc(&edited, &sound, path).unwrap();
        Ok(())
    });
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(written)).unwrap();
    let fp = &pcblib::read_pcblib_bytes(&libraries()[2]).unwrap()[0].pcbdoc;
    let parameters = [
        "|PRIMITIVEID=AAAAAAAA|ID=Component#0|VARIANTGUID=|COUNT=1",
        "|NAME=Value|VALUE=10k|ISIMPORTED=FALSE",
    ]
    .iter()
    .flat_map(|r| [&(r.len() as u32 + 1).to_le_bytes()[..], r.as_bytes(), &[0]].concat())
    .collect();
    for (name, data) in [
        ("/ComponentBodies6", stream(fp, "/ComponentBodies6/Data")),
        ("/Models", stream(fp, "/Models/Data")),
        ("/PrimitiveParameters", parameters),
    ] {
        c.create_storage_all(name).unwrap();
        let mut s = c.create_stream(format!("{name}/Data")).unwrap();
        s.write_all(&data).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// The streams of a board that the reader takes records from.
const STREAMS: [(&str, Framing); 20] = [
    ("/Board6/Data", Framing::Text),
    ("/Nets6/Data", Framing::Text),
    ("/Classes6/Data", Framing::Text),
    ("/DifferentialPairs6/Data", Framing::Text),
    ("/Components6/Data", Framing::Text),
    ("/PrimitiveParameters/Data", Framing::Text),
    ("/Polygons6/Data", Framing::Text),
    ("/Models/Data", Framing::Text),
    ("/Design Rule Checker Options6/Data", Framing::Text),
    ("/Rules6/Data", Framing::KindText),
    ("/Dimensions6/Data", Framing::KindText),
    ("/Tracks6/Data", Framing::Blocks),
    ("/Arcs6/Data", Framing::Blocks),
    ("/Vias6/Data", Framing::Blocks),
    ("/Fills6/Data", Framing::Blocks),
    ("/Pads6/Data", Framing::Blocks),
    ("/Texts6/Data", Framing::Blocks),
    ("/Regions6/Data", Framing::Blocks),
    ("/ShapeBasedRegions6/Data", Framing::Blocks),
    ("/ComponentBodies6/Data", Framing::Blocks),
];

fn has(bytes: &[u8], name: &str) -> bool {
    cfb::CompoundFile::open(std::io::Cursor::new(bytes))
        .unwrap()
        .exists(name)
        && !stream(bytes, name).is_empty()
}

/// Cases per stream in an ordinary run: a board or library takes about 20 ms in a debug build.
const CASES: usize = 40;

#[test]
fn a_damaged_board_record_never_stops_the_reader() {
    let file = board();
    for (name, framing) in STREAMS {
        assert!(has(&file, name), "{name}");
        run(
            CASES,
            &file,
            name,
            move |d, r| damage_framed(framing, 0, d, r),
            |bytes, _| {
                // what is lost is checked below
                let _ = pcbdoc::read_pcbdoc_bytes("damaged", bytes);
                Ok(())
            },
        );
    }
}

fn libraries() -> [Vec<u8>; 3] {
    [
        file("a.PcbLib", sample::write_sample_pcblib),
        file("b.PcbLib", sample::write_sample_0805_pcblib),
        file("c.PcbLib", sample::write_sample_body_pcblib),
    ]
}

/// End of the `u32 length | bytes` a stream starts with: the name in front of a footprint's records.
fn name_len(data: &[u8]) -> usize {
    4 + u32::from_le_bytes(data[..4].try_into().unwrap()) as usize
}

#[test]
fn a_damaged_footprint_record_is_kept_reported_or_an_error() {
    for file in libraries() {
        let (sound, notes) = pcblib::read_pcblib_reported(&file).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        for fp in sound {
            let storage = fp.storage;
            let name = format!("{storage}/Data");
            let skip = name_len(&stream(&file, &name));
            run(
                CASES,
                &file,
                &name,
                move |d, r| damage_framed(Framing::Blocks, skip, d, r),
                move |bytes, data| {
                    let Ok((all, notes)) = pcblib::read_pcblib_reported(bytes) else {
                        return Ok(());
                    };
                    let recs = walk_framed(&data[skip..], Framing::Blocks)
                        .ok_or("a stream that does not split was read without an error")?;
                    let fp = all.iter().find(|f| f.storage == storage).ok_or("missing")?;
                    let b = &fp.board;
                    let objects = b.pads().iter().count()
                        + b.tracks().iter().count()
                        + b.arcs().iter().count()
                        + b.vias().iter().count()
                        + b.fills().iter().count()
                        + b.regions().iter().count()
                        + b.texts().iter().count()
                        + b.bodies().iter().count();
                    if objects != recs.len() && !notes.iter().any(|m| m.starts_with(&storage)) {
                        return Err(format!("{} records, {objects} objects", recs.len()));
                    }
                    Ok(())
                },
            );
        }
    }
}

/// The length of the name in front of the records: too long for the stream it is an error, any other wrong length is an
/// error or is named, also when it ends exactly with the stream and leaves no record at all.
#[test]
fn a_damaged_footprint_name_length_is_reported_or_an_error() {
    for file in libraries() {
        for fp in pcblib::read_pcblib_bytes(&file).unwrap() {
            let name = format!("{}/Data", fp.storage);
            let sound = stream(&file, &name);
            let (all, right) = (sound.len() as u32, name_len(&sound) as u32 - 4);
            let read = |n: u32| {
                let mut d = sound.clone();
                d[..4].copy_from_slice(&n.to_le_bytes());
                pcblib::read_pcblib_reported(&with_stream(&file, &name, &d))
            };
            for n in [all - 3, all, 0xFF_FFFF, u32::MAX] {
                assert!(read(n).is_err(), "{name}: {n}");
            }
            let (_, notes) = read(all - 4).unwrap();
            assert!(notes.iter().any(|m| m.starts_with(&fp.storage)), "{name}");
            // every length near the right one, then some over the whole stream (each read takes milliseconds)
            let near = 0..(right + 20).min(all - 4);
            let far = (near.end..all - 4).step_by(all as usize / 20 + 1);
            for n in near.chain(far).filter(|n| *n != right) {
                if let Ok((_, notes)) = read(n) {
                    let named = notes.iter().any(|m| m.starts_with(&fp.storage));
                    assert!(named, "{name}: {n}");
                }
            }
        }
    }
}

/// A stream whose sector chain is broken is not taken as an empty one: the reader names it, and the writer refuses to
/// save the library instead of writing the stream empty.
#[test]
fn a_library_stream_that_cannot_be_read_is_named_and_never_written_empty() {
    let [_, _, sound] = libraries();
    let fp = &pcblib::read_pcblib_bytes(&sound).unwrap()[0];
    let names = [
        "/Library/Data".to_string(),
        "/Library/Models/Data".to_string(),
        "/Library/Models/0".to_string(),
        format!("{}/Parameters", fp.storage),
    ];
    let unreadable = |file: &[u8], name: &str| {
        let Ok(mut c) = cfb::CompoundFile::open(std::io::Cursor::new(file)) else {
            return false;
        };
        c.is_stream(name)
            && c.open_stream(name)
                .is_ok_and(|mut s| std::io::Read::read_to_end(&mut s, &mut Vec::new()).is_err())
    };
    let mut seen = std::collections::BTreeMap::new();
    // ends the sector chains of the file one after the other, a few cases for each stream
    for at in (512..sound.len() - 4).step_by(4) {
        let mut file = sound.clone();
        file[at..at + 4].copy_from_slice(&0xFFFF_FFFE_u32.to_le_bytes());
        for name in names.iter().filter(|n| unreadable(&file, n)) {
            let cases = seen.entry(name).or_insert(0);
            *cases += 1;
            if *cases > 5 {
                continue;
            }
            if let Ok((_, notes)) = pcblib::read_pcblib_reported(&file) {
                // a model or the parameters are not asked for when what leads to them is gone, which is named
                let above = match name.strip_suffix("/Parameters") {
                    Some(footprint) => format!("{footprint}: left out"),
                    None => "/Library/Models/Data: cannot be read".to_string(),
                };
                let own = format!("{name}: cannot be read");
                let named =
                    |m: &String| *m == own || (name != "/Library/Data" && m.starts_with(&above));
                assert!(notes.iter().any(named), "byte {at}, {name}: {notes:?}");
            }
            file_name(|path| {
                let r = pcblib::write_pcblib_footprint(&file, fp, &fp.board, path);
                assert!(r.is_err() && !path.exists(), "byte {at}: {name} saved");
            });
        }
    }
    assert_eq!(seen.len(), names.len(), "{seen:?}");
}

#[test]
fn damaged_library_streams_never_stop_the_reader() {
    let [_, _, file] = libraries();
    let read = |bytes: &[u8], _: &[u8]| {
        let _ = pcblib::read_pcblib_bytes(bytes);
        Ok(())
    };
    let models = "/Library/Models/Data";
    run(
        CASES,
        &file,
        models,
        |d, r| damage_framed(Framing::Text, 0, d, r),
        read,
    );
    // `Library/Data` = one record and the list of footprints
    let library = |d: &[u8], r: &mut Rng| {
        let (record, list) = d.split_at(name_len(d));
        let (mut out, what) = damage_framed(Framing::Text, 0, record, r);
        out.extend(list);
        (out, what)
    };
    run(CASES, &file, "/Library/Data", library, read);
}

/// `file` with byte `at` of the largest block of the first record of a stream set to `v`.
fn with_byte(file: &[u8], name: &str, at: usize, v: u8) -> Vec<u8> {
    let mut data = stream(file, name);
    let recs = walk_framed(&data, Framing::Blocks).unwrap();
    let block = recs[0].1.iter().max_by_key(|b| b.1 - b.0).unwrap();
    data[block.0 + at] = v;
    with_stream(file, name, &data)
}

#[test]
fn a_pad_cut_short_is_named() {
    let [_, _, file] = libraries();
    let fp = &pcblib::read_pcblib_bytes(&file).unwrap()[0];
    let name = format!("{}/Data", fp.storage);
    let data = stream(&file, &name);
    let skip = name_len(&data);
    assert_eq!(data[skip], 2);
    let recs = walk_framed(&data[skip..], Framing::Blocks).unwrap();
    let pads = recs.iter().filter(|r| data[skip + r.0 .0] == 2).count();
    // cut the pad's geometry to 40 bytes: too short for a pad
    let (from, to) = recs[0].1[4];
    let mut cut = data[..skip + from - 4].to_vec();
    cut.extend(40u32.to_le_bytes());
    cut.extend(&data[skip + from..skip + from + 40]);
    cut.extend(&data[skip + to..]);
    let (_, notes) = pcblib::read_pcblib_reported(&with_stream(&file, &name, &cut)).unwrap();
    let want = format!(
        "{}: 1 of {pads} record(s) of kind 2 could not be used",
        fp.storage
    );
    assert!(notes.contains(&want), "{notes:?}");
}

#[test]
fn a_library_in_an_intlib_cut_short_is_an_error() {
    let sound = file("Sample.IntLib", sample::write_sample_intlib);
    let read = |bytes: Vec<u8>| {
        let mut r = None;
        file("Damaged.IntLib", |p| {
            std::fs::write(p, &bytes)?;
            r = Some(pcblib::read_intlib_footprints(p));
            Ok(())
        });
        r.unwrap()
    };
    assert!(!read(sound.clone()).unwrap().is_empty());
    for n in [1, 2, 40] {
        // two bytes were taken as "no library here"
        let data = &stream(&sound, "/PCBLib/0.pcblib")[..n];
        assert!(
            read(with_stream(&sound, "/PCBLib/0.pcblib", data)).is_err(),
            "{n}"
        );
    }
}

/// Q-468: a text record whose geometry length says u32::MAX (read from what is left of the stream) and whose string
/// is edited: saving the board is refused with an error, it never panics and leaves no file.
#[test]
fn saving_an_edited_text_with_a_damaged_geometry_length_is_an_error() {
    let name = "/Texts6/Data";
    let sound = board();
    let mut data = stream(&sound, name);
    let last = walk_framed(&data, Framing::Blocks).unwrap().pop().unwrap();
    assert_eq!(data[(last.0).0], 5, "a text record");
    let (from, _) = last.1[0];
    data[from - 4..from].copy_from_slice(&u32::MAX.to_le_bytes());
    let damaged = with_stream(&sound, name, &data);
    let (b, _) = pcbdoc::read_pcbdoc_bytes("damaged", &damaged).unwrap();
    let mut edit = BoardBuilder::from_board(b.clone());
    for t in b.texts().iter() {
        edit.text_mut(t.id).unwrap().text = format!("{}B", t.text);
    }
    let edited = edit.build();
    let path = std::env::temp_dir().join(format!("tr_damaged_text_{}.PcbDoc", std::process::id()));
    let r = std::panic::catch_unwind(|| pcbwrite::write_pcbdoc(&edited, &damaged, &path));
    let saved = path.exists();
    let _ = std::fs::remove_file(&path);
    let r = r.expect("the writer panicked");
    assert!(!saved, "a file was written: {r:?}");
    let e = r
        .expect_err("the damaged text record was saved")
        .to_string();
    assert!(e.contains("geometry runs past the record"), "{e}");
}

// The next tests show faults of `pcbdoc.rs`, which other open changes work on. They are to be fixed there.

/// The messages of a board that a sound one does not have.
fn new_messages(file: &[u8]) -> Vec<String> {
    let (_, before) = pcbdoc::read_pcbdoc_bytes("sound", &board()).unwrap();
    match pcbdoc::read_pcbdoc_bytes("damaged", file) {
        Ok((_, now)) => now
            .skipped
            .into_iter()
            .filter(|m| !before.skipped.contains(m))
            .collect(),
        Err(e) => vec![e.to_string()],
    }
}

#[test]
fn a_board_object_on_an_unknown_layer_is_reported() {
    for name in [
        "/Tracks6/Data",
        "/Arcs6/Data",
        "/Fills6/Data",
        "/Texts6/Data",
    ] {
        // byte 0 of the body = the layer
        let m = new_messages(&with_byte(&board(), name, 0, 200));
        assert!(!m.is_empty(), "{name}: layer 200, no message");
    }
}

#[test]
fn a_board_record_past_the_end_is_reported() {
    for (name, framing) in STREAMS {
        let mut data = stream(&board(), name);
        let last = walk_framed(&data, framing).unwrap().pop().unwrap();
        let (from, to) = *last.1.last().unwrap();
        // the last block says 1000 bytes more than there are
        let len = (to - from) as u32 + 1000;
        data[from - 4..from].copy_from_slice(&len.to_le_bytes());
        let m = new_messages(&with_stream(&board(), name, &data));
        assert!(!m.is_empty(), "{name}: no message");
    }
}

#[test]
fn a_board_body_cut_short_is_reported() {
    let name = "/ComponentBodies6/Data";
    let mut data = vec![12];
    data.extend(10u32.to_le_bytes());
    data.extend([0; 10]);
    data.extend(stream(&board(), name));
    let m = new_messages(&with_stream(&board(), name, &data));
    assert!(!m.is_empty(), "no message");
}

/// Every kind of damage the tests above report: (stream, the file).
fn damaged_boards() -> Vec<(&'static str, Vec<u8>)> {
    let sound = board();
    let mut out: Vec<(&str, Vec<u8>)> = [
        "/Tracks6/Data",
        "/Arcs6/Data",
        "/Fills6/Data",
        "/Texts6/Data",
    ]
    .map(|name| (name, with_byte(&sound, name, 0, 200)))
    .to_vec();
    for (name, framing) in STREAMS {
        let data = stream(&sound, name);
        let last = walk_framed(&data, framing).unwrap().pop().unwrap();
        let (from, to) = *last.1.last().unwrap();
        // a length past the end, and a stream that ends within its last record
        let mut long = data.clone();
        long[from - 4..from].copy_from_slice(&((to - from) as u32 + 1000).to_le_bytes());
        out.push((name, with_stream(&sound, name, &long)));
        out.push((name, with_stream(&sound, name, &data[..data.len() - 1])));
    }
    let body = [
        &[12, 10, 0, 0, 0][..],
        &[0; 10],
        &stream(&sound, "/ComponentBodies6/Data"),
    ]
    .concat();
    out.push((
        "/ComponentBodies6/Data",
        with_stream(&sound, "/ComponentBodies6/Data", &body),
    ));
    out
}

fn p(x: f64, y: f64) -> Point {
    Point::mil(x, y)
}

/// Saves `b`, read from `original`: the new file.
fn saved(b: &tr_model::Board, original: &[u8]) -> Result<Vec<u8>, String> {
    let mut result = Ok(());
    let bytes = file("Saved.PcbDoc", |path| {
        result = pcbwrite::write_pcbdoc(b, original, path)
            .map(|_| ())
            .map_err(|e| e.to_string());
        if result.is_err() {
            assert!(!path.exists(), "a refused save leaves no file");
            std::fs::write(path, [])?;
        }
        Ok(())
    });
    result.map(|()| bytes)
}

/// A moved object of another stream: the damaged stream is saved byte for byte, and the board says the same again.
#[test]
fn saving_a_damaged_board_leaves_the_damaged_stream_alone() {
    for (name, bytes) in damaged_boards() {
        let (b, st) = pcbdoc::read_pcbdoc_bytes("damaged", &bytes).unwrap();
        let mut edit = BoardBuilder::from_board(b.clone());
        let id: tr_model::ObjectId = match name {
            "/Vias6/Data" => b.tracks().iter().next().unwrap().id.into(),
            _ => b.vias().iter().next().unwrap().id.into(),
        };
        edit.translate(id, p(10.0, 0.0));
        let now = saved(edit.board(), &bytes).unwrap();
        for (other, _) in STREAMS {
            let moved = match name {
                "/Vias6/Data" => "/Tracks6/Data",
                _ => "/Vias6/Data",
            };
            let same = stream(&now, other) == stream(&bytes, other);
            assert_eq!(same, other != moved, "{name}: {other}");
        }
        let (_, again) = pcbdoc::read_pcbdoc_bytes("damaged", &now).unwrap();
        assert_eq!(again.skipped, st.skipped, "{name}");
    }
}

/// An object added behind a cut record would be taken for a part of it: that save is refused, every other one has it.
#[test]
fn an_object_added_behind_a_cut_record_is_never_lost() {
    type Add = fn(&mut BoardBuilder, Layer);
    let kinds: [(&str, Add); 4] = [
        ("/Tracks6/Data", |b, l| {
            b.add_track(l, p(1.0, 2.0), p(3.0, 4.0), mil(5.0), None);
        }),
        ("/Arcs6/Data", |b, l| {
            b.add_arc(l, p(1.0, 2.0), mil(30.0), 0.0, 90.0, mil(5.0), None);
        }),
        ("/Fills6/Data", |b, l| {
            b.add_fill(l, p(1.0, 2.0), p(3.0, 4.0), 0.0, None);
        }),
        ("/Texts6/Data", |b, l| {
            b.add_text(l, p(1.0, 2.0), mil(50.0), "NEW");
        }),
    ];
    let count = |b: &tr_model::Board| {
        [
            b.tracks().iter().count(),
            b.arcs().iter().count(),
            b.fills().iter().count(),
            b.texts().iter().count(),
        ]
    };
    let boards = damaged_boards();
    for (name, bytes) in boards.iter().filter(|b| kinds.iter().any(|k| k.0 == b.0)) {
        let (b, st) = pcbdoc::read_pcbdoc_bytes("damaged", bytes).unwrap();
        let cut = st.skipped.iter().any(|m| m.contains("is longer than"));
        for (added, add) in &kinds {
            let mut edit = BoardBuilder::from_board(b.clone());
            add(&mut edit, Layer::Copper(0));
            let now = saved(edit.board(), bytes);
            assert_eq!(now.is_err(), cut && added == name, "{name}, new {added}");
            if let Ok(now) = now {
                let (now, _) = pcbdoc::read_pcbdoc_bytes("damaged", &now).unwrap();
                assert_eq!(count(&now), count(edit.board()), "{name}, new {added}");
            }
        }
    }
}
