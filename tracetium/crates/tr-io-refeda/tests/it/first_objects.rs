//! The first object of a kind on a board file without a storage for that kind, as RefEDA saves a board that has none of
//! it. Reported: the first via was refused with "vias: 0 vs 1 objects", a component and a text the same way.
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::{board_difference_by_value, write_pcbdoc};
use tr_model::units::{mil, Point};
use tr_model::{Board, BoardBuilder, Contour, Layer, PadShape, PadShapeKind, RegionKind, Shape};

/// The kinds a board may have none of.
const KINDS: [&str; 12] = [
    "Components6",
    "Polygons6",
    "Regions6",
    "ShapeBasedRegions6",
    "Tracks6",
    "Arcs6",
    "Vias6",
    "Pads6",
    "Fills6",
    "Texts6",
    "ComponentBodies6",
    "ShapeBasedComponentBodies6",
];

fn streams(file: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let paths: Vec<_> = (c.walk().filter(|e| e.is_stream()))
        .map(|e| e.path().to_path_buf())
        .collect();
    let read = |p: std::path::PathBuf| {
        let mut v = Vec::new();
        c.open_stream(&p).unwrap().read_to_end(&mut v).unwrap();
        (p.to_string_lossy().replace('\\', "/"), v)
    };
    paths.into_iter().map(read).collect()
}

/// A new board without the storages of the kinds it has none of.
pub fn bare_board() -> Vec<u8> {
    let file = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    for k in KINDS {
        let dir = format!("/{k}");
        if c.exists(&dir) {
            c.remove_storage_all(&dir).unwrap();
        }
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

type Add = fn(&mut BoardBuilder);

/// Name, the storages it needs, and how one is placed.
const OBJECTS: [(&str, &[&str], Add); 7] = [
    ("track", &["Tracks6"], |b| {
        let (from, to) = (at(100.0, 100.0), at(300.0, 100.0));
        b.add_track(Layer::Copper(0), from, to, mil(10.0), None);
    }),
    ("arc", &["Arcs6"], |b| {
        let (r, w) = (mil(50.0), mil(10.0));
        b.add_arc(Layer::Copper(0), at(500.0, 100.0), r, 0.0, 90.0, w, None);
    }),
    ("via", &["Vias6"], |b| {
        b.add_via(at(700.0, 100.0), mil(50.0), mil(28.0), None);
    }),
    ("fill", &["Fills6"], |b| {
        let (p, q) = (at(900.0, 100.0), at(1000.0, 200.0));
        b.add_fill(Layer::Copper(0), p, q, 0.0, None);
    }),
    ("text", &["Texts6"], |b| {
        b.add_text(Layer::Mechanical(1), at(1100.0, 100.0), mil(60.0), "First");
    }),
    ("region", &["Regions6", "ShapeBasedRegions6"], |b| {
        let corners = [at(1300.0, 100.0), at(1400.0, 100.0), at(1400.0, 200.0)];
        let shape = Shape::new(Contour::from_points(corners));
        b.add_region(Layer::Copper(0), shape, RegionKind::Copper, None);
    }),
    ("pad", &["Pads6"], |b| {
        let shape = PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x: mil(60.0),
            size_y: mil(40.0),
            offset: Point::ORIGIN,
        };
        b.add_smd_pad(None, "1", at(1500.0, 100.0), Layer::Copper(0), shape, None);
    }),
];

/// Saves `file` with what `add` places and checks the result; the streams of the new file.
fn save_with(file: &[u8], out: &Path, name: &str, add: Add) -> Vec<u8> {
    let (board, _) = read_pcbdoc_bytes("Board", file).unwrap();
    let mut b = BoardBuilder::from_board(board);
    add(&mut b);
    let edited = b.build();
    let done = write_pcbdoc(&edited, file, out).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(done.structural(), "{name}: {done:?}");
    let saved = std::fs::read(out).unwrap();
    let (back, _) = read_pcbdoc_bytes("Board", &saved).unwrap();
    // (the file may turn the ring of a region round: the writer compares those itself)
    let boxes =
        |b: &Board| -> Vec<_> { b.regions().iter().map(|r| r.shape.outer.bbox()).collect() };
    assert_eq!(boxes(&edited), boxes(&back), "{name}");
    if edited.regions().is_empty() {
        assert_eq!(board_difference_by_value(&edited, &back), None, "{name}");
    }
    saved
}

#[test]
fn the_first_object_of_every_kind_is_saved_and_nothing_else_changes() {
    let out = std::env::temp_dir().join(format!("tr-first-{}.PcbDoc", std::process::id()));
    let bare = bare_board();
    let before = streams(&bare);
    for (name, stems, add) in OBJECTS {
        let first = save_with(&bare, &out, name, add);
        let mut after = streams(&first);
        for stem in stems {
            assert!(!before.contains_key(&format!("/{stem}/Data")));
            let count = after.remove(&format!("/{stem}/Header")).unwrap();
            assert_eq!(count, 1u32.to_le_bytes(), "{name}");
            let data = after.remove(&format!("/{stem}/Data")).unwrap();
            assert!(!data.is_empty(), "{name}");
        }
        assert_eq!(after, before, "{name}: another stream changed");
        // the next one is appended to it
        let second = streams(&save_with(&first, &out, name, add));
        for stem in stems {
            assert_eq!(second[&format!("/{stem}/Header")], 2u32.to_le_bytes());
            let (old, new) = (&streams(&first), format!("/{stem}/Data"));
            assert!(second[&new].starts_with(&old[&new]), "{name}");
        }
    }
    // all of them in one save
    let all = save_with(&bare, &out, "all", |b| OBJECTS.iter().for_each(|o| o.2(b)));
    let after = streams(&all);
    assert!(before.iter().all(|(n, d)| after[n] == *d));
    let _ = std::fs::remove_file(out);
}

/// `file` with a storage of `stem` that has only a count: `header`.
fn with_count_only(file: Vec<u8>, stem: &str, header: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    c.create_storage(format!("/{stem}")).unwrap();
    let mut s = c.create_stream(format!("/{stem}/Header")).unwrap();
    s.write_all(header).unwrap();
    drop(s);
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// Review tracetium-app#249 r1-1: a storage with a count and no records is empty only when the count is a whole zero.
/// A cut-off count, or one that says there are objects, is a damaged file: the first object is refused with the
/// storage named and the file at the destination stays as it was (before: saved, with the bad count left or made 1).
#[test]
fn the_first_object_beside_a_damaged_count_is_refused_and_the_file_kept() {
    let out = std::env::temp_dir().join(format!("tr-first-bad-{}.PcbDoc", std::process::id()));
    let seven = 7u32.to_le_bytes();
    let damaged: [(&[u8], &str); 3] = [
        (&[], "has 0 bytes instead of 4"),
        (&[0, 0], "has 2 bytes instead of 4"),
        (&seven, "counts 7 objects but holds no records"),
    ];
    for (name, stems, add) in OBJECTS {
        for stem in stems {
            for (header, said) in damaged {
                let file = with_count_only(bare_board(), stem, header);
                let (board, _) = read_pcbdoc_bytes("Board", &file).unwrap();
                let mut b = BoardBuilder::from_board(board);
                add(&mut b);
                std::fs::write(&out, b"kept").unwrap();
                let refused = write_pcbdoc(&b.build(), &file, &out)
                    .expect_err(&format!(
                        "{name}: {stem} with the count {header:?} was saved"
                    ))
                    .to_string();
                assert!(
                    refused.contains(stem) && refused.contains(said),
                    "{refused}"
                );
                assert!(refused.contains("nothing was saved"), "{refused}");
                assert_eq!(std::fs::read(&out).unwrap(), b"kept", "{name} {stem}");
            }
        }
    }
    let _ = std::fs::remove_file(out);
}

/// The other side of it: a storage RefEDA-style empty (a count of zero, no records) takes the first object, and a
/// longer count stream keeps what follows its four bytes.
#[test]
fn the_first_object_beside_a_count_of_zero_is_saved() {
    let out = std::env::temp_dir().join(format!("tr-first-zero-{}.PcbDoc", std::process::id()));
    for (name, stems, add) in OBJECTS {
        for header in [&[0u8; 4][..], &[0, 0, 0, 0, 0xAB, 0xCD][..]] {
            let bare = bare_board();
            let file = (stems.iter()).fold(bare, |f, stem| with_count_only(f, stem, header));
            let after = streams(&save_with(&file, &out, name, add));
            for stem in stems {
                let count = &after[&format!("/{stem}/Header")];
                assert_eq!(count[..4], 1u32.to_le_bytes(), "{name}");
                assert_eq!(count[4..], header[4..], "{name}");
                assert!(!after[&format!("/{stem}/Data")].is_empty(), "{name}");
            }
        }
    }
    let _ = std::fs::remove_file(out);
}
