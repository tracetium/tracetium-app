//! Dimensions attached to objects of a component, linear dimensions and damaged records: a board is saved whatever
//! happens to a measured object, with and without the editor letting the dimension follow it.

use crate::dimension_kinds::{key, of_kind, read, sample, shown, unattached, with_records, words};
use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::{
    dims_referencing, follow_edit, linear_handles, reshape_linear_dimension, DimAttach,
};
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::units::file_len;
use tr_model::{mil, mm, Board, BoardBuilder, ComponentId, ObjectId, Point};

type Edit<'a> = &'a dyn Fn(&mut BoardBuilder);

fn save(tag: &str, board: &Board, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let name = format!("tr_dimobj_{tag}_{}.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    write_pcbdoc(board, bytes, &path).map_err(|e| e.to_string())?;
    let out = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    Ok(out)
}

/// The sample board of all kinds with a component that owns the arc of the radius (arc 0), pad 0 and track 0.
fn with_component(tag: &str) -> Vec<u8> {
    let bytes = sample(tag, &|_| {});
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let path = std::env::temp_dir().join(format!("tr_dimobj_{tag}_{}_c", std::process::id()));
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let mut other = cfb::open(&path).unwrap();
    for storage in ["Components6", "Nets6"] {
        file.create_storage(format!("/{storage}")).unwrap();
        for stream in ["Header", "Data"] {
            let name = format!("/{storage}/{stream}");
            let mut data = Vec::new();
            let mut from = other.open_stream(&name).unwrap();
            from.read_to_end(&mut data).unwrap();
            file.create_stream(&name).unwrap().write_all(&data).unwrap();
        }
    }
    std::fs::remove_file(&path).unwrap();
    // the component number stands 7 bytes into the record head
    let mut own = |stream: &str, blocks_before: usize| {
        let mut data = Vec::new();
        let mut from = file.open_stream(stream).unwrap();
        from.read_to_end(&mut data).unwrap();
        drop(from);
        let mut at = 1;
        for _ in 0..blocks_before {
            let len = data[at..at + 4].try_into().unwrap();
            at += 4 + u32::from_le_bytes(len) as usize;
        }
        data[at + 4 + 7..at + 4 + 9].copy_from_slice(&[0, 0]);
        let mut to = file.create_stream(stream).unwrap();
        to.write_all(&data).unwrap();
    };
    own("/Arcs6/Data", 0);
    own("/Tracks6/Data", 0);
    own("/Pads6/Data", 4);
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn first_component(board: &Board) -> ComponentId {
    board.components().iter().next().unwrap().id
}

fn parts(board: &Board, c: ComponentId) -> Vec<ObjectId> {
    let c = Some(c);
    let arcs = board.arcs().iter().filter(|a| a.component == c);
    let pads = board.pads().iter().filter(|p| p.component == c);
    let tracks = board.tracks().iter().filter(|t| t.component == c);
    let mut ids: Vec<ObjectId> = arcs.map(|a| a.id.into()).collect();
    ids.extend(pads.map(|p| ObjectId::from(p.id)));
    ids.extend(tracks.map(|t| ObjectId::from(t.id)));
    ids
}

fn remove_component(b: &mut BoardBuilder, c: ComponentId) {
    for id in parts(b.board(), c) {
        b.remove(id);
    }
    b.remove(c);
}

fn index(board: &Board, kind: &str) -> usize {
    let mut of = board.dimensions().iter();
    of.position(|d| d.kind_name() == Some(kind)).unwrap()
}

#[test]
fn a_component_goes_and_the_dimensions_of_its_objects_stay_as_free_ones() {
    let bytes = with_component("owned");
    let (board, stats) = read(&bytes);
    assert_eq!((board.dimensions().len(), stats.skipped.len()), (8, 0));
    let c = first_component(&board);
    assert_eq!(parts(&board, c).len(), 3);
    // angle: track 0; radius: arc 0; datum and baseline: pad 0; the leader points at pad 0
    let refs = dims_referencing(&board, &[c.into()]);
    let expected = [
        (0, vec![0, 1]),
        (1, vec![0]),
        (2, vec![0]),
        (3, vec![0]),
        (4, vec![0]),
    ];
    assert_eq!(refs, expected);

    for follows in [true, false] {
        let mut b = BoardBuilder::from_board(board.clone());
        remove_component(&mut b, c);
        if follows {
            assert_eq!(follow_edit(&board, &mut b), 5);
        }
        // the numbers of the objects behind the component's change, and one of them moves
        let arc = board.arcs().iter().nth(1).unwrap().id;
        let before = b.board().clone();
        b.translate(arc, Point::mil(30.0, 20.0));
        follow_edit(&before, &mut b);
        let after = b.build();
        let (again, stats) = read(&save("owned", &after, &bytes).unwrap());
        assert_eq!(stats.skipped, [""; 0]);
        assert_eq!(words(of_kind(&again, "Radial")), ["0.0"]);
        for (kind, r) in [("Angular", 0), ("Leader", 0), ("Datum", 0), ("Baseline", 0)] {
            let k = index(&again, kind);
            let object = key(&again, k, &format!("REFERENCE{r}OBJECTSTRING"));
            assert_eq!(object, "NoObject", "{kind}");
        }
        assert_eq!(key(&again, index(&again, "Datum"), "REFERENCE1PRIM"), "0");
        assert_eq!(key(&again, index(&again, "Angular"), "REFERENCE2PRIM"), "0");
        let linear = index(&again, "Linear Diameter");
        assert_eq!(key(&again, linear, "REFERENCE0PRIM"), "0");
        assert_eq!(key(&again, linear, "REFERENCE0POINTX"), "2630mil");
        assert_eq!(words(of_kind(&again, "Datum")), ["0.0", "600.0", "1300.0"]);
        if follows {
            assert_eq!(shown(&again), shown(&after));
        }
    }

    // the same with the dimensions deleted together with the component
    let mut b = BoardBuilder::from_board(board.clone());
    remove_component(&mut b, c);
    for (k, _) in refs.iter().rev() {
        assert!(b.remove_dimension(*k).is_some());
    }
    let (again, _) = read(&save("owned", &b.build(), &bytes).unwrap());
    assert_eq!(again.dimensions().len(), 3);
}

#[test]
fn a_turned_or_moved_component_takes_its_dimensions_along() {
    let bytes = with_component("turned");
    let (board, _) = read(&bytes);
    let c = first_component(&board);
    let turns: [(&str, Edit); 3] = [
        ("moved", &|b| {
            assert!(b.translate(c, Point::mil(37.5, -12.5)))
        }),
        ("rotated", &|b| {
            assert!(b.rotate_component(c, Point::mil(1000.0, 1000.0), 90.0))
        }),
        ("flipped", &|b| assert!(b.flip_component(c, mil(1000.0)))),
    ];
    for (name, turn) in turns {
        let mut b = BoardBuilder::from_board(board.clone());
        turn(&mut b);
        assert_eq!(follow_edit(&board, &mut b), 0, "{name}");
        let after = b.build();
        let pad = after.pads().iter().next().unwrap().position;
        let centre = after.arcs().iter().next().unwrap().center;
        let (again, stats) = read(&save("turned", &after, &bytes).unwrap());
        assert_eq!(shown(&again), shown(&after), "{name}");
        assert_eq!(stats.skipped, [""; 0], "{name}");
        // turned by 90 degrees the two lines of the angle are parallel
        let angle = if name == "rotated" { "0°" } else { "90°" };
        assert_eq!(words(of_kind(&again, "Angular")), [angle], "{name}");
        // the flipped track runs to the left: the reference names its other end
        let track = after.tracks().iter().next().unwrap();
        let track = if name == "flipped" {
            track.start
        } else {
            track.end
        };
        let angle = after.dimension_file_record(0).unwrap();
        let x = angle.iter().find(|(k, _)| k == "REFERENCE0POINTX").unwrap();
        let steps = x.1.trim_end_matches("mil").parse::<f64>().unwrap() * 1e4;
        assert_eq!(steps.round() as i64, track.x / 254, "{name}");
        for (kind, at) in [("Datum", pad), ("Radial", centre)] {
            let k = index(&again, kind);
            for (axis, at) in [("X", at.x), ("Y", at.y)] {
                let text = key(&again, k, &format!("REFERENCE0POINT{axis}"));
                let steps = text.trim_end_matches("mil").parse::<f64>().unwrap() * 1e4;
                assert_eq!(steps.round() as i64, at / 254, "{name} {kind} {axis}");
            }
        }
    }
}

#[test]
fn a_linear_dimension_is_saved_after_every_edit_of_its_objects() {
    let path = std::env::temp_dir().join(format!("tr_dimobj_{}_lin", std::process::id()));
    tr_io_refeda::sample::write_dimensions_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let (board, _) = read(&bytes);
    let pads: Vec<_> = board.pads().iter().map(|p| p.id).collect();
    let track = board.tracks().iter().next().unwrap().id;
    let by = Point::new(file_len(mm(1.0)), file_len(mm(-0.3)));
    let edits: [(&str, Edit); 5] = [
        ("pad moved", &|b| assert!(b.translate(pads[0], by))),
        ("pad deleted", &|b| assert!(b.remove(pads[0]).is_some())),
        ("track moved", &|b| assert!(b.translate(track, by))),
        ("track width", &|b| {
            b.track_mut(track).unwrap().width = mil(31.0)
        }),
        ("track deleted", &|b| assert!(b.remove(track).is_some())),
    ];
    for (name, edit) in edits {
        let mut b = BoardBuilder::from_board(board.clone());
        edit(&mut b);
        if let Err(e) = save("linear", b.board(), &bytes) {
            panic!(
                "{name}, not followed: {}",
                e.chars().take(300).collect::<String>()
            );
        }
        follow_edit(&board, &mut b);
        let after = b.build();
        let (again, _) = read(&save("linear", &after, &bytes).unwrap());
        assert_eq!(shown(&again), shown(&after), "{name}");
    }
}

#[test]
fn a_key_that_only_looks_like_a_coordinate_is_kept() {
    for name in [
        "TEXT",
        "REFERENCE",
        "TEXTě",
        "REFERENCEX",
        "X",
        "TEXTLOCATIONS",
    ] {
        let bytes = sample("oddkey", &|keys| {
            unattached(keys);
            keys.push((name.into(), "7mil".into()));
        });
        let (board, _) = read(&bytes);
        let mut b = BoardBuilder::from_board(board.clone());
        for k in 0..board.dimensions().len() {
            assert!(b.translate_dimension(k, Point::mil(10.0, 0.0)));
        }
        let (again, _) = read(&save("oddkey", &b.build(), &bytes).unwrap());
        assert_eq!(again.dimensions().len(), board.dimensions().len(), "{name}");
        let kept = again.dimension_file_record(0).unwrap().last().unwrap();
        assert_eq!(kept.1, "7mil", "{name}");
    }
}

#[test]
fn a_diameter_always_has_its_sign() {
    let bytes = with_records(&sample("sign", &|_| {}), &|keys| {
        for (k, v) in keys.iter_mut().filter(|(k, _)| k.contains("TEXTPREFIX")) {
            assert!(!k.is_empty());
            v.clear();
        }
    });
    let (board, _) = read(&bytes);
    assert_eq!(words(of_kind(&board, "Linear Diameter")), ["ø 600.0"]);
    assert_eq!(words(of_kind(&board, "Radial Diameter")), ["ø 500.0"]);
    assert_eq!(words(of_kind(&board, "Radial")), ["200.0"]);
}

/// `REFERENCEnOBJECTSTRING`, `PRIM`, `POINTX` and `POINTY` of reference `r`.
fn reference(board: &Board, k: usize, r: usize) -> [&str; 4] {
    ["OBJECTSTRING", "PRIM", "POINTX", "POINTY"]
        .map(|part| key(board, k, &format!("REFERENCE{r}{part}")))
}

fn set(keys: &mut [(String, String)], name: &str, value: &str) {
    keys.iter_mut().find(|(k, _)| k == name).unwrap().1 = value.into();
}

/// Two tracks meet in (400, 400) and the datum measures the second one there.
#[test]
fn a_dimension_keeps_to_its_own_track_where_two_meet() {
    let bytes = with_records(&sample("corner", &|_| {}), &|keys| {
        if keys.iter().any(|(k, v)| k == "DIMENSIONKIND" && v == "5") {
            for (part, value) in [
                ("OBJECTSTRING", "Track"),
                ("OBJECTID", "4"),
                ("PRIM", "1"),
                ("POINTX", "400mil"),
                ("POINTY", "400mil"),
            ] {
                set(keys, &format!("REFERENCE0{part}"), value);
            }
        }
    });
    let (board, _) = read(&bytes);
    let k = index(&board, "Datum");
    let tracks: Vec<_> = board.tracks().iter().map(|t| t.id).collect();
    let of_datum = |id: ObjectId| {
        let refs = dims_referencing(&board, &[id]);
        refs.iter().any(|(d, _)| *d == k)
    };
    assert!(!of_datum(tracks[0].into()) && of_datum(tracks[1].into()));

    let right = Point::mil(100.0, 0.0);
    let edits: [(&str, Edit, [&str; 4]); 4] = [
        (
            "other moved",
            &|b| assert!(b.translate(tracks[0], right)),
            ["Track", "1", "400mil", "400mil"],
        ),
        (
            "own moved",
            &|b| assert!(b.translate(tracks[1], right)),
            ["Track", "1", "500mil", "400mil"],
        ),
        (
            "other deleted",
            &|b| assert!(b.remove(tracks[0]).is_some()),
            ["Track", "0", "400mil", "400mil"],
        ),
        (
            "own deleted",
            &|b| assert!(b.remove(tracks[1]).is_some()),
            ["NoObject", "-1", "400mil", "400mil"],
        ),
    ];
    for (name, edit, expected) in edits {
        let mut b = BoardBuilder::from_board(board.clone());
        edit(&mut b);
        follow_edit(&board, &mut b);
        let after = b.build();
        let (again, _) = read(&save("corner", &after, &bytes).unwrap());
        assert_eq!(reference(&again, k, 0), expected, "{name}");
        assert_eq!(shown(&again)[k], shown(&after)[k], "{name}");
    }
}

fn linear_sample(tag: &str) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("tr_dimobj_{}_{tag}", std::process::id()));
    tr_io_refeda::sample::write_dimensions_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    bytes
}

/// A second track starts in (800, 300), the end of the first one, and the linear dimension measures it there.
#[test]
fn a_linear_dimension_keeps_to_its_own_track_where_two_meet() {
    let bytes = linear_sample("corner");
    let (board, _) = read(&bytes);
    let mut b = BoardBuilder::from_board(board);
    let (from, to) = (Point::mil(800.0, 300.0), Point::mil(800.0, 700.0));
    b.add_track(tr_model::Layer::Copper(0), from, to, mil(10.0), None);
    let bytes = with_records(&save("lincorner", &b.build(), &bytes).unwrap(), &|keys| {
        if keys.iter().any(|(_, v)| v == "Track") {
            set(keys, "REFERENCE1PRIM", "1");
            set(keys, "REFERENCE1ANCHOR", "1");
        }
    });
    let (board, _) = read(&bytes);
    let tracks: Vec<_> = board.tracks().iter().map(|t| t.id).collect();
    for (own, xs) in [(0, ["200mil", "800mil"]), (1, ["300mil", "700mil"])] {
        let mut b = BoardBuilder::from_board(board.clone());
        assert!(b.translate(tracks[own], Point::mil(-100.0, 0.0)));
        follow_edit(&board, &mut b);
        // the line dragged by its handle: both ends stay on their objects
        let h = linear_handles(b.board(), 1).unwrap();
        let attach = [0, 1].map(|k| DimAttach::of_reference(b.board(), 1, k));
        let index = |a: Option<DimAttach>| match a {
            Some(DimAttach::Track { index, .. }) => index,
            _ => panic!("{a:?}"),
        };
        assert_eq!(attach.map(index), [0, 1]);
        let line = Point::new(h.line.x, mil(100.0));
        let (d, record, attached) =
            reshape_linear_dimension(b.board(), 1, h.refs, line, attach).unwrap();
        assert!(attached);
        b.replace_dimension(1, d, record);
        let after = b.build();
        let (again, _) = read(&save("lincorner", &after, &bytes).unwrap());
        for r in 0..2 {
            let expected = ["Track", ["0", "1"][r], xs[r], "300mil"];
            assert_eq!(reference(&again, 1, r), expected, "track {own}");
        }
        assert_eq!(shown(&again), shown(&after));
    }
}

/// A reference gets the number of a pad, then a pad before it is deleted.
#[test]
fn a_number_from_before_another_edit_is_corrected() {
    let bytes = linear_sample("number");
    let (board, _) = read(&bytes);
    let h = linear_handles(&board, 1).unwrap();
    let attach = [None, Some(DimAttach::Pad { index: 1 })];
    let refs = [h.refs[0], Point::mil(800.0, 600.0)];
    let mut b = BoardBuilder::from_board(board.clone());
    let (d, record, attached) = reshape_linear_dimension(&board, 1, refs, h.line, attach).unwrap();
    b.replace_dimension(1, d, record);
    b.set_dimension_associative(1, attached);
    let before = b.board().clone();
    let first = board.pads().iter().next().unwrap().id;
    assert!(b.remove(first).is_some());
    follow_edit(&before, &mut b);
    let (again, _) = read(&save("number", &b.build(), &bytes).unwrap());
    assert_eq!(reference(&again, 1, 1), ["Pad", "0", "800mil", "600mil"]);
}

#[test]
fn a_reference_stays_exactly_on_its_pad_after_several_edits_off_the_file_grid() {
    let bytes = with_component("offgrid");
    let (board, _) = read(&bytes);
    let c = first_component(&board);
    let mut now = board;
    for turn in 0..12 {
        let mut b = BoardBuilder::from_board(now.clone());
        assert!(b.rotate_component(c, Point::mil(1000.0, 1000.0), 37.0));
        assert!(b.translate(c, Point::new(101, -77)));
        follow_edit(&now, &mut b);
        now = b.build();
        let pad = now.pads().iter().next().unwrap().position;
        let k = index(&now, "Datum");
        for (axis, at) in [("X", pad.x), ("Y", pad.y)] {
            let text = key(&now, k, &format!("REFERENCE0POINT{axis}"));
            let steps = text.trim_end_matches("mil").parse::<f64>().unwrap() * 1e4;
            let expected = (at as f64 / 254.0).round();
            assert_eq!(steps.round(), expected, "turn {turn} {axis}");
        }
    }
}

/// The numbers of a file can be stale: every one is shifted, then each object is deleted in turn. The file keeps the
/// references that the editor keeps.
#[test]
fn a_stale_number_never_takes_a_reference_off_its_object() {
    for (src, by) in [
        (with_component("stale"), 1),
        (with_component("stale"), -1),
        (with_component("stale"), 2),
        (linear_sample("stale"), 1),
        (linear_sample("stale"), -1),
    ] {
        let bytes = with_records(&src, &|keys| {
            let number = |k: &str| k.starts_with("REFERENCE") && k.ends_with("PRIM");
            for (_, v) in keys.iter_mut().filter(|(k, _)| number(k)) {
                if let Some(index) = v.parse::<i64>().ok().filter(|i| *i >= 0) {
                    *v = (index + by).to_string();
                }
            }
        });
        let (board, _) = read(&bytes);
        let mut ids: Vec<ObjectId> = board.pads().iter().map(|p| p.id.into()).collect();
        ids.extend(board.tracks().iter().map(|t| ObjectId::from(t.id)));
        ids.extend(board.arcs().iter().map(|a| ObjectId::from(a.id)));
        // an object of a component goes only with the component
        let owned: Vec<_> = (board.components().iter())
            .flat_map(|c| parts(&board, c.id))
            .collect();
        ids.retain(|id| !owned.contains(id));
        ids.extend(board.components().iter().map(|c| ObjectId::from(c.id)));
        for id in ids {
            let mut b = BoardBuilder::from_board(board.clone());
            if board.kind_of(id) == Some(tr_model::ObjKind::Component) {
                remove_component(&mut b, ComponentId(id.0));
            } else {
                b.remove(id);
            }
            follow_edit(&board, &mut b);
            let after = b.build();
            let what = format!("by {by}, without {:?} {}", board.kind_of(id), id.0);
            let (again, _) = read(&save("stale", &after, &bytes).expect(&what));
            for k in 0..after.dimensions().len() {
                let source = after.dimension_source(k);
                let mut read = 0..again.dimensions().len();
                let j = read.find(|j| again.dimension_source(*j) == source);
                let j = j.expect(&what);
                let words = |b: &Board, k: usize| -> Vec<String> {
                    let record = b.dimension_file_record(k).unwrap().iter();
                    let of = record.filter(|(k, _)| k.ends_with("OBJECTSTRING"));
                    of.map(|(_, v)| v.clone()).collect()
                };
                assert_eq!(words(&again, j), words(&after, k), "{what}, dimension {k}");
                assert_eq!(shown(&again)[j], shown(&after)[k], "{what}");
            }
        }
    }
}

/// Measured: the angle stays on its side of the board when a line turns around, in a component or free.
#[test]
fn an_angle_stays_on_its_side_of_the_board_when_a_line_turns_around() {
    let bytes = with_component("around");
    let (board, _) = read(&bytes);
    let c = first_component(&board);
    let free = board.tracks().iter().nth(1).unwrap().id;
    let turns: [(&str, Edit, f64); 3] = [
        (
            "component",
            &|b| assert!(b.rotate_component(c, Point::mil(600.0, 600.0), 180.0)),
            800.0,
        ),
        (
            "component flipped",
            &|b| assert!(b.flip_component(c, mil(650.0))),
            400.0,
        ),
        (
            "free line",
            &|b| b.track_mut(free).unwrap().end = Point::mil(400.0, -100.0),
            400.0,
        ),
    ];
    for (name, turn, y) in turns {
        let mut b = BoardBuilder::from_board(board.clone());
        turn(&mut b);
        follow_edit(&board, &mut b);
        let after = b.build();
        let angle = of_kind(&after, "Angular");
        assert_eq!(words(angle), ["90°"], "{name}");
        for arc in &angle.arcs {
            assert_eq!(arc.center, Point::mil(400.0, y), "{name}");
            let end = arc.start_angle + arc.sweep;
            assert!(end <= 90.001, "{name}: {arc:?}");
        }
        // a free track of the file is not saved with a new length
        if name != "free line" {
            let (again, _) = read(&save("around", &after, &bytes).unwrap());
            assert_eq!(shown(&again), shown(&after), "{name}");
        }
    }
}

/// A board on which an angle became parallel is saved as often as the user likes. The first save went through and every
/// later one was refused until the board was opened again.
#[test]
fn a_board_is_saved_again_after_an_angle_became_parallel() {
    let bytes = with_component("parallel");
    let (board, _) = read(&bytes);
    let c = first_component(&board);
    let edit = |from: &Board, f: Edit| {
        let mut b = BoardBuilder::from_board(from.clone());
        f(&mut b);
        follow_edit(from, &mut b);
        b.build()
    };
    let turn = |from: &Board, by: f64| {
        let at = Point::mil(1000.0, 1000.0);
        edit(from, &|b| assert!(b.rotate_component(c, at, by)))
    };
    let save = |board: &Board, file: &[u8]| save("parallel", board, file).unwrap();

    let turned = turn(&board, 90.0);
    let once = save(&turned, &bytes);
    assert_eq!(shown(&read(&once).0), shown(&turned));
    assert_eq!(turned.dimensions().len(), board.dimensions().len());
    // nothing changed
    let records = |file: &[u8]| {
        let mut file = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
        let mut data = Vec::new();
        let mut from = file.open_stream("/Dimensions6/Data").unwrap();
        from.read_to_end(&mut data).unwrap();
        data
    };
    assert!(records(&save(&turned, &once)) == records(&once));
    // another object moves, then the component too
    let pad = board.pads().iter().nth(1).unwrap().id;
    let moved = edit(&turned, &|b| {
        assert!(b.translate(pad, Point::mil(30.0, 20.0)))
    });
    let twice = save(&moved, &once);
    assert_eq!(shown(&read(&twice).0), shown(&moved));
    let moved = edit(
        &moved,
        &|b| assert!(b.translate(c, Point::mil(37.5, -12.5))),
    );
    let twice = save(&moved, &twice);
    assert_eq!(shown(&read(&twice).0), shown(&moved));
    // turned on by a quarter
    let on = turn(&moved, 90.0);
    let (again, stats) = read(&save(&on, &twice));
    assert_eq!(shown(&again), shown(&on));
    assert!(stats.skipped.is_empty(), "{:?}", stats.skipped);
    // the component goes: the angle has free points now, the radius shows 0
    let gone = edit(&moved, &|b| remove_component(b, c));
    let (again, stats) = read(&save(&gone, &twice));
    assert!(stats.skipped.is_empty(), "{:?}", stats.skipped);
    assert_eq!(key(&again, 0, "REFERENCE0OBJECTSTRING"), "NoObject");
    // the angle is deleted in the window: the board is saved, too
    let less = edit(&moved, &|b| assert!(b.remove_dimension(0).is_some()));
    assert_eq!(shown(&read(&save(&less, &twice)).0), shown(&less));
}
