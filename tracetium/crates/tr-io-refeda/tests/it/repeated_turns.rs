//! A component turned again and again by angles that are no quarters is saved. The editor rounds its parts to whole file
//! units after every turn and the writer turns the records of the file once, so the two came a few units apart and the
//! writer refused the board ("other change: pads"). A place that really changed is still refused.

use std::io::{Read, Write};

use super::circle_turn::{save, temp_file, with_circle};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::{snap_component_to_file_grid, write_pcbdoc};
use tr_model::shape::{Contour, Shape};
use tr_model::{mil, Board, BoardBuilder, ComponentId, Layer, Point, RegionKind, Side, TextRole};

/// One unit of the file, 0.0001 mil.
const UNIT: i64 = 254;

fn read(bytes: &[u8]) -> Board {
    read_pcbdoc_bytes("t", bytes).unwrap().0
}

/// As the window does it: about the component's own place, then onto the file's units.
fn turn(board: Board, id: ComponentId, deg: f64) -> Board {
    let at = board.component(id).unwrap().position;
    let mut b = BoardBuilder::from_board(board);
    assert!(b.rotate_component(id, at, deg));
    if deg % 90.0 != 0.0 {
        snap_component_to_file_grid(&mut b, id);
    }
    b.build()
}

/// The places of the pads, tracks, arcs and vias the component owns, in the order of the board.
fn points(board: &Board, id: ComponentId) -> Vec<Point> {
    let own = board.component_parts(id);
    let mut out: Vec<Point> = own.pads.iter().map(|x| x.position).collect();
    out.extend(own.tracks.iter().flat_map(|x| [x.start, x.end]));
    out.extend(own.arcs.iter().map(|x| x.center));
    out.extend(own.vias.iter().map(|x| x.position));
    out
}

/// The largest distance along an axis between two lists of points, in units of the file.
fn apart(a: &[Point], b: &[Point]) -> i64 {
    assert_eq!(a.len(), b.len());
    let far = |(p, q): (&Point, &Point)| (p.x - q.x).abs().max((p.y - q.y).abs());
    a.iter().zip(b).map(far).max().unwrap() / UNIT
}

/// Pseudo-random numbers below `n`, the same in every run.
fn random(mut seed: u64) -> impl FnMut(u64) -> u64 {
    move |n| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    }
}

/// The last record of a stream becomes one of the first component: its number stands 7 bytes into the record.
fn own_last(file: &mut cfb::CompoundFile<std::io::Cursor<Vec<u8>>>, stream: &str) {
    let mut data = Vec::new();
    let mut from = file.open_stream(stream).unwrap();
    from.read_to_end(&mut data).unwrap();
    drop(from);
    let (mut at, mut last) = (0, 0);
    while at < data.len() {
        last = at;
        at += 5 + u32::from_le_bytes(data[at + 1..at + 5].try_into().unwrap()) as usize;
    }
    data[last + 5 + 7..last + 5 + 9].copy_from_slice(&[0, 0]);
    let mut to = file.create_stream(stream).unwrap();
    to.write_all(&data).unwrap();
}

/// The sample whose first component owns two pads, two texts, two arcs, a track, a fill, a via and a region.
fn sample() -> (Vec<u8>, ComponentId) {
    let bytes = with_circle();
    let board = read(&bytes);
    let part = board.components().iter().next().unwrap();
    let (id, at) = (part.id, part.position);
    let near = |x: f64, y: f64| Point::new(at.x + mil(x), at.y + mil(y));
    let mut b = BoardBuilder::from_board(board);
    let (silk, top) = (Layer::Overlay(Side::Top), Layer::Copper(1));
    b.add_track(silk, near(-31.4, 17.3), near(52.7, 17.3), mil(6.0), None);
    b.add_fill(silk, near(11.1, -40.0), near(33.3, -27.9), 0.0, None);
    b.add_via(near(-61.3, 22.2), mil(24.0), mil(12.0), None);
    let corners = [(70.1, 0.0), (91.3, 3.7), (80.9, 33.1)].map(|(x, y)| near(x, y));
    let shape = Shape::new(Contour::from_points(corners));
    b.add_region(top, shape, RegionKind::Copper, None);
    let bytes = save("parts", &b.build(), &bytes);
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    for stream in [
        "Tracks6",
        "Fills6",
        "Vias6",
        "Regions6",
        "ShapeBasedRegions6",
    ] {
        own_last(&mut file, &format!("/{stream}/Data"));
    }
    file.flush().unwrap();
    let bytes = file.into_inner().into_inner();
    let own = read(&bytes).component_parts(id);
    let few = (own.tracks.len(), own.fills.len(), own.vias.len());
    assert_eq!((few, own.regions.len()), ((1, 1, 1), 1));
    (bytes, id)
}

/// The points of the file turned once by an own calculation: flipped or not, then by `deg` about `at`.
fn turned_once(from: &[Point], at: Point, flipped: bool, deg: f64) -> Vec<Point> {
    let (sin, cos) = deg.to_radians().sin_cos();
    let one = |p: &Point| {
        let x = (if flipped { at.x - p.x } else { p.x - at.x }) as f64;
        let y = (p.y - at.y) as f64;
        let on_grid = |v: f64| (v / UNIT as f64).round() as i64 * UNIT;
        let (x, y) = (x * cos - y * sin, x * sin + y * cos);
        Point::new(at.x + on_grid(x), at.y + on_grid(y))
    };
    from.iter().map(one).collect()
}

fn flip(board: Board, id: ComponentId) -> Board {
    let at = board.component(id).unwrap().position;
    let mut b = BoardBuilder::from_board(board);
    assert!(b.flip_component(id, at.x));
    b.build()
}

/// Saves the board over `bytes`; the file has the places of `bytes` turned once, by an own calculation.
fn saved_once_turned(board: &Board, bytes: &[u8], id: ComponentId) -> Vec<u8> {
    let saved = save("turned", board, bytes);
    let (before, now) = (read(bytes), read(&saved));
    let (old, new) = (before.component(id).unwrap(), now.component(id).unwrap());
    assert_eq!(new.position, board.component(id).unwrap().position);
    let flipped = old.side != new.side;
    let stood = if flipped {
        180.0 - old.rotation
    } else {
        old.rotation
    };
    let once = turned_once(
        &points(&before, id),
        old.position,
        flipped,
        new.rotation - stood,
    );
    assert!(apart(&points(&now, id), &once) <= 1);
    saved
}

#[test]
fn a_component_turned_many_times_is_saved() {
    let (bytes, id) = sample();
    let mut r = random(77);
    let mut beside = 0;
    for _ in 0..12 {
        let mut board = read(&bytes);
        for _ in 0..3 + r(10) {
            board = match r(4) {
                0 => flip(board, id),
                1 => turn(board, id, 90.0),
                _ => turn(board, id, (1 + r(359_999)) as f64 / 1000.0),
            };
        }
        let saved = saved_once_turned(&board, &bytes, id);
        let far = apart(&points(&board, id), &points(&read(&saved), id));
        beside = beside.max(far);
        // the board stays in the window as it is: saved again, and after one more turn
        let again = saved_once_turned(&board, &saved, id);
        saved_once_turned(&turn(board, id, 33.3), &again, id);
    }
    // the case of this test did happen: the window and the file are not the same to the last unit
    assert!((1..=9).contains(&beside), "{beside} units");
}

#[test]
fn a_component_turned_by_many_small_steps_is_saved() {
    let (bytes, id) = sample();
    let mut board = read(&bytes);
    for _ in 0..40 {
        board = turn(board, id, 1.7);
    }
    saved_once_turned(&board, &bytes, id);
}

#[test]
fn a_copy_turned_many_times_is_saved_as_a_copy() {
    let (bytes, id) = sample();
    let board = read(&bytes);
    let source = board.component(id).unwrap().clone();
    let mut b = BoardBuilder::from_board(board.clone());
    let copy = b.add_component_copy(&source, &board.component_parts(id));
    b.translate(copy, Point::new(mil(800.0), 0));
    let mut board = b.build();
    for deg in [33.3, 71.9, 12.345, 200.2, 47.1, 5.5, 101.3] {
        board = turn(board, copy, deg);
        let again = read(&save("copy", &board, &bytes));
        let last = again.components().iter().last().unwrap().id;
        assert!(apart(&points(&again, last), &points(&board, copy)) <= 9);
    }
}

#[test]
fn a_place_that_really_changed_is_refused() {
    let (bytes, id) = sample();
    let board = turn(read(&bytes), id, 33.3);
    let own = board.component_parts(id);
    let path = temp_file("place");
    // 0.001 mil, the smallest step a window shows
    for by in [10 * UNIT, -10 * UNIT, mil(5.0)] {
        type Edit<'a> = (&'a str, &'a dyn Fn(&mut BoardBuilder));
        let edits: [Edit; 6] = [
            ("pads", &|b| {
                b.pad_mut(own.pads[1].id).unwrap().position.x += by
            }),
            ("tracks", &|b| {
                b.track_mut(own.tracks[0].id).unwrap().end.y += by
            }),
            ("arcs", &|b| {
                b.arc_mut(own.arcs[0].id).unwrap().center.x += by
            }),
            ("fills", &|b| {
                b.fill_mut(own.fills[0].id).unwrap().corner2.y += by
            }),
            ("vias", &|b| {
                b.via_mut(own.vias[0].id).unwrap().position.y += by
            }),
            ("regions", &|b| {
                let region = b.region_mut(own.regions[0].id).unwrap();
                region.shape.outer.vertices[2].p.x += by;
            }),
        ];
        for (what, edit) in edits {
            let mut b = BoardBuilder::from_board(board.clone());
            edit(&mut b);
            let e = write_pcbdoc(&b.build(), &bytes, &path).unwrap_err();
            assert!(
                e.to_string().contains(&format!("other change: {what}")),
                "{e}"
            );
            assert!(!path.exists());
        }
        // the designator can be moved on its own
        let mut b = BoardBuilder::from_board(board.clone());
        let text = own.texts[0].id;
        assert_eq!(own.texts[0].role, TextRole::Designator);
        b.text_mut(text).unwrap().position.x += by;
        let edited = b.build();
        let saved = save("designator", &edited, &bytes);
        let place = |b: &Board| b.texts().get(text).unwrap().position;
        assert_eq!(place(&read(&saved)), place(&edited));
        assert!(is_manual(&saved));
    }
    assert!(!is_manual(&save("by_part", &board, &bytes)));
}

/// How many components of the file do not place their designator themselves?
fn marked(bytes: &[u8]) -> usize {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut data = Vec::new();
    let mut from = file.open_stream("/Components6/Data").unwrap();
    from.read_to_end(&mut data).unwrap();
    let text = String::from_utf8_lossy(&data).into_owned();
    text.matches("|NAMEAUTOPOSITION=0").count()
}

/// Does the first component of the file no longer place its designator itself?
fn is_manual(bytes: &[u8]) -> bool {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut data = Vec::new();
    let mut from = file.open_stream("/Components6/Data").unwrap();
    from.read_to_end(&mut data).unwrap();
    let first = &data[4..4 + u32::from_le_bytes(data[..4].try_into().unwrap()) as usize];
    let first = String::from_utf8_lossy(first).into_owned();
    first.contains("|NAMEAUTOPOSITION=0")
}

/// The rounding of many turns is no move of the designator by hand.
#[test]
fn a_designator_that_turned_many_times_with_its_component_keeps_its_automatic_place() {
    let (bytes, id) = sample();
    let mut board = read(&bytes);
    for _ in 0..40 {
        board = turn(board, id, 1.7);
    }
    let own = board.component_parts(id).texts[0].clone();
    let saved = save("automatic", &board, &bytes);
    assert_eq!(
        read(&saved).texts().get(own.id).unwrap().position,
        own.position
    );
    assert!(!is_manual(&saved));
    // a copy takes the key over from the component it is a copy of
    let board = read(&bytes);
    let source = board.component(id).unwrap().clone();
    let mut b = BoardBuilder::from_board(board.clone());
    let copy = b.add_component_copy(&source, &board.component_parts(id));
    let text = b.board().component_parts(copy).texts[0].id;
    // a part of another schematic symbol: its strings are its own, not those of the component it is a copy of
    b.component_mut(copy).unwrap().source = Some(tr_model::SourceLink {
        unique_id: "ABCDEFGH".into(),
        lib_reference: "RES".into(),
        description: "Resistor".into(),
        ..Default::default()
    });
    b.translate(copy, Point::new(mil(800.0), 0));
    let mut board = b.build();
    for _ in 0..40 {
        board = turn(board, copy, 1.7);
    }
    assert_eq!(marked(&save("automatic", &board, &bytes)), marked(&bytes));
    let mut b = BoardBuilder::from_board(board);
    b.text_mut(text).unwrap().position.y += 10 * UNIT;
    let saved = save("automatic", &b.build(), &bytes);
    assert_eq!(marked(&saved), marked(&bytes) + 1);
}

/// A move by hand counts however small it is and whatever the rounding of the turns did before or after it: the string
/// moved by 0.001 mil in each direction, before and after 40 turns, also where the two cancel out.
#[test]
fn a_designator_moved_by_hand_between_many_turns_is_manual() {
    let (bytes, id) = sample();
    let start = read(&bytes);
    let text = start.component_parts(id).texts[0].id;
    let turns = |mut board: Board| {
        for _ in 0..40 {
            board = turn(board, id, 1.7);
        }
        board
    };
    let step = |board: Board, x: i64, y: i64| {
        let mut b = BoardBuilder::from_board(board);
        assert!(b.translate(text, Point::new(x * UNIT, y * UNIT)));
        b.build()
    };
    let place = |b: &Board| b.texts().get(text).unwrap().position;
    for (x, y) in [(-10, 0), (10, 0), (0, -10), (0, 10), (-1, 0), (1, 1)] {
        for board in [
            step(turns(start.clone()), x, y),
            turns(step(start.clone(), x, y)),
        ] {
            let saved = save("by_hand", &board, &bytes);
            assert_eq!(place(&read(&saved)), place(&board), "{x} {y}");
            assert!(is_manual(&saved), "{x} {y}");
        }
    }
    // the place the file would have it: the difference is gone, the move was still made
    let auto = turns(start.clone());
    let mut once = BoardBuilder::from_board(start);
    let at = once.board().component(id).unwrap().position;
    once.rotate_component(id, at, 40.0 * 1.7);
    snap_component_to_file_grid(&mut once, id);
    let d = place(once.board()) - place(&auto);
    let mut b = BoardBuilder::from_board(auto);
    b.translate(text, Point::new(UNIT, 0));
    b.translate(text, d - Point::new(UNIT, 0));
    assert!(is_manual(&save("by_hand", &b.build(), &bytes)));
}

/// The same on a copy: moved after it was pasted, or a copy of a component whose string was moved before.
#[test]
fn a_designator_moved_by_hand_is_manual_on_a_copy_too() {
    let (bytes, id) = sample();
    let start = read(&bytes);
    let turned = |mut board: Board, id: ComponentId| {
        for _ in 0..40 {
            board = turn(board, id, 1.7);
        }
        board
    };
    let copied = |board: Board, id: ComponentId| {
        let source = board.component(id).unwrap().clone();
        let parts = board.component_parts(id);
        let mut b = BoardBuilder::from_board(board);
        let copy = b.add_component_copy(&source, &parts);
        b.translate(copy, Point::new(mil(800.0), 0));
        (b.build(), copy)
    };
    let step = |board: Board, id: ComponentId, by: Point| {
        let text = board.component_parts(id).texts[0].id;
        let mut b = BoardBuilder::from_board(board);
        assert!(b.translate(text, by));
        b.build()
    };
    let place = |b: &Board, id: ComponentId| b.component_parts(id).texts[0].position;
    let before = marked(&bytes);
    for (x, y) in [(-10, 0), (10, 0), (0, -10), (0, 10), (1, 0)] {
        let by = Point::new(x * UNIT, y * UNIT);
        let (board, copy) = copied(start.clone(), id);
        let after = step(turned(board.clone(), copy), copy, by);
        let first = turned(step(board, copy, by), copy);
        for board in [after, first] {
            let saved = save("copy_by_hand", &board, &bytes);
            assert_eq!(marked(&saved), before + 1, "{x} {y}");
            let last = read(&saved);
            let id = last.components().iter().last().unwrap().id;
            assert_eq!(place(&last, id), place(&board, copy), "{x} {y}");
        }
        let (board, copy) = copied(step(turned(start.clone(), id), id, by), id);
        let saved = save("copy_of_moved", &board, &bytes);
        assert_eq!(marked(&saved), before + 2, "{x} {y}");
        let back = read(&saved);
        let last = back.components().iter().last().unwrap().id;
        assert_eq!(place(&back, last), place(&board, copy), "{x} {y}");
        assert_eq!(place(&back, id), place(&board, id), "{x} {y}");
    }
    // a copy nobody touched is as automatic as its template, however often it turned
    let (board, copy) = copied(start, id);
    assert_eq!(marked(&save("plain", &turned(board, copy), &bytes)), before);
}

/// The first component's designator in a TrueType font, inverted (white in a filled box) or not.
fn with_font(bytes: &[u8], text: usize, inverted: bool) -> Vec<u8> {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes.to_vec())).unwrap();
    let mut data = Vec::new();
    let mut from = file.open_stream("/Texts6/Data").unwrap();
    from.read_to_end(&mut data).unwrap();
    drop(from);
    let length = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let mut at = 0;
    for _ in 0..text {
        at += 5 + length(at + 1);
        at += 4 + length(at);
    }
    let geometry = &mut data[at + 5..];
    geometry[43] = 1;
    for (k, c) in "Consolas\0".encode_utf16().enumerate() {
        geometry[46 + 2 * k..48 + 2 * k].copy_from_slice(&c.to_le_bytes());
    }
    if inverted {
        geometry[110] = 1;
        geometry[111..115].copy_from_slice(&50_000u32.to_le_bytes());
    }
    let mut to = file.create_stream("/Texts6/Data").unwrap();
    to.write_all(&data).unwrap();
    drop(to);
    file.flush().unwrap();
    file.into_inner().into_inner()
}

/// Move, save, copy, paste and save again with the same board in the window; and the copy moved once more on its own.
#[test]
fn a_copy_keeps_the_font_of_a_designator_placed_by_hand() {
    let (bytes, id) = sample();
    let plain = read(&bytes);
    let own = plain.component_parts(id).texts[0].id;
    let at = plain.texts().iter().position(|t| t.id == own).unwrap();
    for inverted in [false, true] {
        let bytes = with_font(&bytes, at, inverted);
        let board = read(&bytes);
        let styled = board.texts().get(own).unwrap().clone();
        assert!(
            matches!(&styled.font, tr_model::Font::TrueType { name, .. } if name == "Consolas")
        );
        assert_eq!(styled.inverted.is_some(), inverted);
        for first_saved in [true, false] {
            let mut b = BoardBuilder::from_board(board.clone());
            b.translate(own, Point::new(mil(40.0), 0));
            b.turn_string(own, 90.0);
            let moved = b.build();
            let file = if first_saved {
                save("font", &moved, &bytes)
            } else {
                bytes.clone()
            };
            let source = moved.component(id).unwrap().clone();
            let parts = moved.component_parts(id);
            let mut b = BoardBuilder::from_board(moved);
            let copy = b.add_component_copy(&source, &parts);
            b.translate(copy, Point::new(mil(800.0), 0));
            let pasted = b.build();
            let string = pasted.component_parts(copy).texts[0].id;
            let mut b = BoardBuilder::from_board(turn(pasted.clone(), copy, 33.3));
            b.translate(string, Point::new(-10 * UNIT, 7 * UNIT));
            for edited in [pasted, b.build()] {
                let saved = save("font", &edited, &file);
                let back = read(&saved);
                let last = back.components().iter().last().unwrap().id;
                let new = back.component_parts(last).texts[0].clone();
                let want = edited.texts().get(string).unwrap();
                assert_eq!((&new.font, new.inverted), (&styled.font, styled.inverted));
                assert_eq!((new.position, new.mirrored), (want.position, want.mirrored));
                assert!((new.rotation - want.rotation).abs() < 1e-9);
                assert_eq!(marked(&saved), marked(&bytes) + 2);
            }
        }
    }
}

#[test]
fn a_free_object_moved_by_one_unit_is_saved_there() {
    let bytes = with_circle();
    let mut b = BoardBuilder::from_board(read(&bytes));
    let silk = Layer::Overlay(Side::Top);
    let at = Point::new(mil(500.0), mil(500.0));
    b.add_track(silk, at, Point::new(at.x + mil(50.0), at.y), mil(6.0), None);
    let bytes = save("free", &b.build(), &bytes);
    let board = read(&bytes);
    let track = board.tracks().iter().last().unwrap().clone();
    assert_eq!((track.component, track.start), (None, at));
    let mut b = BoardBuilder::from_board(board);
    b.translate(track.id, Point::new(UNIT, 0));
    let again = read(&save("unit", &b.build(), &bytes));
    let moved = again.tracks().iter().last().unwrap().start;
    assert_eq!(moved, Point::new(at.x + UNIT, at.y));
}

/// `MODEL.3D.ROTZ` of the 3D bodies of a board file; both body streams say the same.
fn model_angles(bytes: &[u8]) -> Vec<String> {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut read = |stream: &str| -> Vec<String> {
        let mut data = Vec::new();
        let mut from = file.open_stream(stream).unwrap();
        from.read_to_end(&mut data).unwrap();
        let text = String::from_utf8_lossy(&data).to_string();
        let angles = text.split("MODEL.3D.ROTZ=").skip(1);
        angles
            .map(|t| t.split('|').next().unwrap().to_string())
            .collect()
    };
    let plain = read("/ComponentBodies6/Data");
    assert_eq!(read("/ShapeBasedComponentBodies6/Data"), plain);
    plain
}

/// The sample with a part from a library that has a STEP model.
fn with_model() -> (Vec<u8>, ComponentId) {
    let path = temp_file("model_lib");
    tr_io_refeda::sample::write_sample_body_pcblib(&path).unwrap();
    let lib = tr_io_refeda::pcblib::read_pcblib(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let placed = lib.iter().find(|f| f.name == "C0603M").unwrap();
    let placed = placed.placed("SampleBody.PcbLib");
    let mut part = placed.component;
    part.designator = "C1".into();
    part.source = Some(tr_model::SourceLink {
        footprint_library: "SampleBody.PcbLib".into(),
        ..Default::default()
    });
    let bytes = with_circle();
    let mut b = BoardBuilder::from_board(read(&bytes));
    let id = b.add_component_copy(&part, &placed.parts);
    b.set_footprint_records(id, placed.records);
    b.translate(id, Point::new(mil(1000.0), mil(1000.0)));
    let bytes = save("model", &b.build(), &bytes);
    let board = read(&bytes);
    let id = board.component_by_designator("C1").unwrap().id;
    (bytes, id)
}

fn model_angle(board: &Board, id: ComponentId) -> f64 {
    board.component_parts(id).bodies[0].rotation[2]
}

/// The file holds the angle of a STEP model with three decimals. A part turned by more of them was refused ("other
/// change: bodies"). The angle written is the one of the window rounded once, also after many saves of one session.
#[test]
fn a_part_with_a_step_model_is_saved_at_any_angle() {
    let (first, id) = with_model();
    for deg in [33.3333, 0.0004, 0.0005, 123.45678, 359.9996, 16.66665] {
        for flipped in [false, true] {
            let mut bytes = first.clone();
            let mut board = read(&bytes);
            if flipped {
                board = flip(board, id);
            }
            for _ in 0..12 {
                board = turn(board, id, deg);
                bytes = save("model", &board, &bytes);
                let shown = model_angle(&board, id);
                let told = model_angles(&bytes);
                let [told] = told.as_slice() else {
                    panic!("{told:?}")
                };
                let off = (told.parse::<f64>().unwrap() - shown).abs();
                assert!(off.min(360.0 - off) <= 0.000_500_001, "{told} for {shown}");
                assert_eq!(told.split('.').nth(1).map(str::len), Some(3), "{told}");
                assert_ne!(told, "360.000");
            }
            // the board as the window has it is saved again without a change, and so is a copy turned on
            assert_eq!(
                model_angles(&save("again", &board, &bytes)),
                model_angles(&bytes)
            );
            let source = board.component(id).unwrap().clone();
            let mut b = BoardBuilder::from_board(board.clone());
            let copy = b.add_component_copy(&source, &board.component_parts(id));
            b.translate(copy, Point::new(mil(700.0), 0));
            let board = turn(b.build(), copy, deg);
            let told = model_angles(&save("copy", &board, &bytes));
            let off = (told[1].parse::<f64>().unwrap() - model_angle(&board, copy)).abs();
            assert!(off.min(360.0 - off) <= 0.000_500_001, "{told:?}");
        }
    }
}

/// A model turned by the last decimal of the file, without its part, is no rounding.
#[test]
fn a_model_that_really_turned_is_refused() {
    let (bytes, id) = with_model();
    for by in [0.001, 0.0006, 1.0] {
        let board = turn(read(&bytes), id, 33.3333);
        let body = board.component_parts(id).bodies[0].id;
        let mut b = BoardBuilder::from_board(board);
        b.body_mut(body).unwrap().rotation[2] += by;
        let path = temp_file("model_refused");
        let e = write_pcbdoc(&b.build(), &bytes, &path).unwrap_err();
        assert!(e.to_string().contains("other change: bodies"), "{e}");
    }
}
