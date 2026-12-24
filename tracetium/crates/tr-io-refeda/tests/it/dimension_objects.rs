//! Dimensions attached to objects of a component, linear dimensions and damaged records: a board is saved whatever
//! happens to a measured object, with and without the editor letting the dimension follow it.

use crate::dimension_kinds::{key, of_kind, read, sample, shown, unattached, with_records, words};
use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::{dims_referencing, follow_edit};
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
        assert_eq!(stats.skipped.len(), 1, "the radius: {:?}", stats.skipped);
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
            let shown_here: Vec<_> = shown(&after).into_iter().filter(|d| d.kind != 3).collect();
            assert_eq!(shown(&again), shown_here);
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
        // turned by 90 degrees the two lines of the angle are parallel: the record stays, there is nothing to draw
        let parallel = name == "rotated";
        let mut expected = shown(&after);
        expected.retain(|d| d.kind != 2 || !parallel);
        assert_eq!(shown(&again), expected, "{name}");
        assert_eq!(stats.skipped.len(), usize::from(parallel), "{name}");
        let track = after.tracks().iter().next().unwrap().end;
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
