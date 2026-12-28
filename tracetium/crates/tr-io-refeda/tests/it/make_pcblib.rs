//! QUEUE Q-493: a library made from a board has every different footprint once, at 0° on the top side. The footprints
//! come from the synthetic libraries, are placed turned and on both sides, saved, and taken back out of the board
//! file; what the library says must be what the first library said, and where it stands on the board is computed here.
use std::path::PathBuf;
use tr_io_refeda::pcblib::{make_pcblib, read_pcblib, read_pcblib_bytes, LibFootprint};
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Point, Side};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr_make_pcblib_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn body_library(dir: &std::path::Path) -> Vec<LibFootprint> {
    let path = dir.join("SampleBody.PcbLib");
    tr_io_refeda::sample::write_sample_body_pcblib(&path).unwrap();
    read_pcblib(&path).unwrap()
}

/// Place `f` as `des`.
fn place(b: &mut BoardBuilder, f: &LibFootprint, des: &str, at: Point, turn: f64, side: Side) {
    let p = f.placed("SampleBody.PcbLib");
    let mut c = p.component;
    c.designator = des.into();
    c.source = Some(tr_model::SourceLink {
        footprint_library: "SampleBody.PcbLib".into(),
        ..Default::default()
    });
    let id = b.add_component_copy(&c, &p.parts);
    b.set_footprint_records(id, p.records);
    if side == Side::Bottom {
        b.flip_component(id, 0);
    }
    let now = b.board().component(id).unwrap().rotation;
    if turn != now {
        b.rotate_component(id, Point::ORIGIN, turn - now);
        tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, id);
    }
    b.translate(id, at);
}

/// The sample board with `edit` applied, saved: the file and what it reads back as.
fn saved(dir: &std::path::Path, edit: impl FnOnce(&mut BoardBuilder)) -> (Vec<u8>, Board) {
    let path = dir.join("Sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let template = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    saved_from(dir, template, edit)
}

/// The board file `template` with `edit` applied, saved.
fn saved_from(
    dir: &std::path::Path,
    template: Vec<u8>,
    edit: impl FnOnce(&mut BoardBuilder),
) -> (Vec<u8>, Board) {
    let path = dir.join("Board.PcbDoc");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Board", &template).unwrap();
    let mut b = BoardBuilder::from_board(board);
    edit(&mut b);
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &template, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Board", &bytes).unwrap();
    (bytes, board)
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= 1000 && (a.y - b.y).abs() <= 1000
}

/// Where a point of a footprint is on the board: mirrored in Y on the bottom, turned, moved.
fn on_board(p: Point, c: &tr_model::Component) -> Point {
    let (x, y) = (p.x as f64, p.y as f64);
    let y = if c.side == Side::Bottom { -y } else { y };
    let (s, k) = c.rotation.to_radians().sin_cos();
    c.position
        + Point::new(
            (x * k - y * s).round() as i64,
            (x * s + y * k).round() as i64,
        )
}

const PLACES: [(f64, Side); 8] = [
    (90.0, Side::Top),
    (0.0, Side::Bottom),
    (37.5, Side::Top),
    (270.0, Side::Bottom),
    (0.0, Side::Top),
    (180.0, Side::Top),
    (212.3, Side::Bottom),
    (90.0, Side::Bottom),
];

#[test]
fn a_footprint_placed_every_way_is_in_the_library_once_as_it_was() {
    let dir = dir("ways");
    let first = body_library(&dir);
    let names = ["R0603B", "C0603M", "R0603A"];
    let (bytes, _) = saved(&dir, |b| {
        for (row, name) in names.iter().enumerate() {
            let f = first.iter().find(|f| f.name == *name).unwrap();
            for (k, (turn, side)) in PLACES.iter().enumerate() {
                // the board writer refuses the rounded body of this one at an odd angle
                if *name == "R0603A" && turn % 90.0 != 0.0 {
                    continue;
                }
                let at = Point::new(
                    mil(1000.0 + 300.0 * k as f64),
                    mil(1000.0 + 300.0 * row as f64),
                );
                place(b, f, &format!("X{row}{k}"), at, *turn, *side);
            }
        }
    });
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Board", &bytes).unwrap();
    let made = make_pcblib(&bytes, &dir.join("Board.PcbLib")).unwrap();
    let said = [
        &made.other_look,
        &made.renamed,
        &made.values_differ,
        &made.left_out,
        &made.lost,
    ];
    assert!(said.iter().all(|l| l.is_empty()), "{said:?}");
    assert_eq!(made.components, board.components().len());
    let lib = read_pcblib_bytes(&made.bytes).unwrap();
    assert_eq!(lib.len(), made.footprints.len());
    for name in names {
        assert_eq!(made.footprints.iter().filter(|n| *n == name).count(), 1);
        let was = &first.iter().find(|f| f.name == name).unwrap().board;
        let f = lib.iter().find(|f| f.name == name).unwrap();
        let is = &f.board;
        assert!(f.unplaceable.is_empty());
        assert_eq!(is.pads().len(), was.pads().len());
        for (p, q) in was.pads().iter().zip(is.pads().iter()) {
            assert!(near(p.position, q.position), "{name}: {p:?} {q:?}");
            assert_eq!(p.rotation, q.rotation);
            assert_eq!((&p.name, &p.stack, &p.hole), (&q.name, &q.stack, &q.hole));
            assert_eq!((p.solder_mask, p.paste_mask), (q.solder_mask, q.paste_mask));
            assert_eq!((q.net, q.component), (None, None));
        }
        for (p, q) in was.tracks().iter().zip(is.tracks().iter()) {
            assert!(near(p.start, q.start) && near(p.end, q.end));
            assert_eq!((p.layer, p.width), (q.layer, q.width));
        }
        for (p, q) in was.vias().iter().zip(is.vias().iter()) {
            assert!(near(p.position, q.position) && p.diameter == q.diameter);
        }
        let counts = |b: &Board| {
            (
                b.tracks().len(),
                b.vias().len(),
                b.bodies().len(),
                b.texts().len(),
            )
        };
        assert_eq!(counts(is), counts(was), "{name}");
        for (p, q) in was.bodies().iter().zip(is.bodies().iter()) {
            assert_eq!((&p.model, p.side), (&q.model, q.side));
            assert_eq!((p.standoff, p.overall), (q.standoff, q.overall));
            assert_eq!(p.rotation, q.rotation);
            assert!(near(p.position, q.position), "{name}: {p:?} {q:?}");
        }
        assert_eq!(
            is.embedded_models()
                .iter()
                .map(|m| &m.id)
                .collect::<Vec<_>>(),
            was.embedded_models()
                .iter()
                .map(|m| &m.id)
                .collect::<Vec<_>>()
        );
    }
    // the pads of every part of the board stand where the made footprint puts them
    let mut seen = 0;
    for c in board.components().iter() {
        let f = lib.iter().find(|f| f.name == c.footprint).unwrap();
        let mine: Vec<_> = (board.pads().iter())
            .filter(|p| p.component == Some(c.id))
            .collect();
        assert_eq!(mine.len(), f.board.pads().len());
        for (p, q) in f.board.pads().iter().zip(mine) {
            assert!(
                near(on_board(p.position, c), q.position),
                "{}",
                c.designator
            );
            assert_eq!((&p.name, p.is_smd()), (&q.name, q.is_smd()));
            seen += 1;
        }
    }
    assert!(seen >= 2 * (names.len() * PLACES.len() - 2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Custom pad shapes, slots, arcs, fills and openings of their own come back from every way a part can stand.
#[test]
fn custom_pads_slots_and_openings_come_back() {
    let dir = dir("openings");
    let mut first = crate::eco_library_shapes::library(&dir);
    first.retain(|f| ["OFFGRID", "CUSTOM", "SLOT"].contains(&f.name.as_str()));
    assert_eq!(first.len(), 3);
    let ways = PLACES.iter().filter(|(turn, _)| turn % 90.0 == 0.0);
    let ways: Vec<_> = ways.collect();
    let (bytes, _) = saved(&dir, |b| {
        for (row, f) in first.iter().enumerate() {
            for (k, (turn, side)) in ways.iter().enumerate() {
                let at = Point::new(
                    mil(1000.0 + 500.0 * k as f64),
                    mil(1000.0 + 500.0 * row as f64),
                );
                place(b, f, &format!("X{row}{k}"), at, *turn, *side);
            }
        }
    });
    let made = make_pcblib(&bytes, &dir.join("Board.PcbLib")).unwrap();
    let said = [
        &made.other_look,
        &made.renamed,
        &made.values_differ,
        &made.left_out,
        &made.lost,
    ];
    assert!(said.iter().all(|l| l.is_empty()), "{said:?}");
    let lib = read_pcblib_bytes(&made.bytes).unwrap();
    for was in &first {
        let is = lib.iter().find(|f| f.name == was.name).unwrap();
        assert_eq!(look(&is.board), look(&was.board), "{}", was.name);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Everything of a footprint that is made: copper, openings, holes, silk. Points in half thousandths of an inch.
fn look(b: &Board) -> Vec<String> {
    let at = |p: Point| {
        let half = |v: i64| (v as f64 / mil(0.5) as f64).round() as i64;
        (half(p.x), half(p.y))
    };
    let mut v: Vec<String> = Vec::new();
    for p in b.pads().iter() {
        let place = (at(p.position), p.rotation.rem_euclid(360.0));
        let openings = (p.solder_mask, p.paste_mask);
        v.push(format!(
            "{} {place:?} {:?} {:?} {openings:?}",
            p.name, p.stack, p.hole
        ));
    }
    for t in b.tracks().iter() {
        let mut ends = [at(t.start), at(t.end)];
        ends.sort();
        v.push(format!("track {ends:?} {} {:?}", t.width, t.layer));
    }
    for a in b.arcs().iter() {
        let angles = (a.start_angle, a.end_angle);
        v.push(format!(
            "arc {:?} {} {angles:?} {:?}",
            at(a.center),
            a.radius,
            a.layer
        ));
    }
    for f in b.fills().iter() {
        let mut c = [at(f.corner1), at(f.corner2)];
        c.sort();
        v.push(format!("fill {c:?} {} {:?}", f.rotation, f.layer));
    }
    for r in b.regions().iter() {
        let mut ring: Vec<_> = r.shape.outer.vertices.iter().map(|x| at(x.p)).collect();
        ring.sort();
        let pad = r.pad.and_then(|p| b.pad(p)).map(|p| p.name.clone());
        v.push(format!("region {ring:?} {:?} of pad {pad:?}", r.layer));
    }
    v.sort();
    v
}

/// The same name with other copper gets another name; the texts of the part, its nets and its lock stay on the board.
#[test]
fn another_shape_of_the_same_name_is_kept_under_a_name_with_a_number() {
    let dir = dir("shapes");
    let first = body_library(&dir);
    let (bytes, before) = saved(&dir, |b| {
        let mut f = first.iter().find(|f| f.name == "R0603B").unwrap().clone();
        place(
            b,
            &f,
            "X1",
            Point::new(mil(1000.0), mil(1000.0)),
            0.0,
            Side::Top,
        );
        place(
            b,
            &f,
            "X2",
            Point::new(mil(1000.0), mil(1300.0)),
            0.0,
            Side::Top,
        );
        f.name = "R06/03 with a name of more than thirty-one".into();
        place(
            b,
            &f,
            "X3",
            Point::new(mil(1000.0), mil(1600.0)),
            0.0,
            Side::Top,
        );
    });
    // X2: the first pad 10 mil further out, written into the file as another tool would
    let x2 = before
        .components()
        .iter()
        .find(|c| c.designator == "X2")
        .unwrap()
        .id;
    let pad = before
        .pads()
        .iter()
        .find(|p| p.component == Some(x2))
        .unwrap()
        .id;
    let bytes = {
        let p = before.pad(pad).unwrap();
        let at = |p: Point| {
            let unit = |v| (tr_model::units::to_refeda(v) as i32).to_le_bytes();
            [unit(p.x), unit(p.y)].concat()
        };
        let moved = Point::new(p.position.x - mil(10.0), p.position.y);
        replaced(&bytes, &["/Pads6/Data"], &at(p.position), &at(moved))
    };
    let made = make_pcblib(&bytes, &dir.join("Board.PcbLib")).unwrap();
    assert_eq!(made.other_look, ["R0603B_2"]);
    let long = "R06_03 with a name of more than";
    assert_eq!(
        made.renamed,
        [format!(
            "R06/03 with a name of more than thirty-one as {long}"
        )]
    );
    assert!(made.left_out.is_empty() && made.lost.is_empty() && made.values_differ.is_empty());
    let lib = read_pcblib_bytes(&made.bytes).unwrap();
    let x = |name: &str| {
        let f = lib.iter().find(|f| f.name == name).unwrap();
        let first = f.board.pads().iter().next().unwrap();
        assert!(f.board.texts().is_empty(), "{:?}", f.board.texts());
        first.position.x
    };
    assert_eq!(x("R0603B") - x("R0603B_2"), mil(10.0));
    assert_eq!(x(long), x("R0603B"));
    // only the temporary files of the command were beside the library, and they are gone
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(left.len(), 2, "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `file` with `edit` applied to each of the `streams`.
fn edited(file: &[u8], streams: &[&str], edit: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file.to_vec())).unwrap();
    for name in streams {
        let mut d = Vec::new();
        c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
        edit(&mut d);
        c.create_stream(name).unwrap().write_all(&d).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// `file` with the one place of `from` in each of the `streams` replaced.
fn replaced(file: &[u8], streams: &[&str], from: &[u8], to: &[u8]) -> Vec<u8> {
    edited(file, streams, |d| {
        let at: Vec<usize> = (0..d.len() - from.len())
            .filter(|i| d[*i..].starts_with(from))
            .collect();
        assert_eq!(at.len(), 1);
        d[at[0]..at[0] + from.len()].copy_from_slice(to);
    })
}

/// Nothing that differs disappears without a word: a colour of a 3D body makes another footprint, a byte the program
/// does not know is said, and a micro sign in a name stays.
#[test]
fn small_differences_are_kept_or_said() {
    let dir = dir("small");
    let first = body_library(&dir);
    let at = |k: usize| Point::new(mil(1000.0 + 300.0 * k as f64), mil(1000.0));
    let (bytes, _) = saved(&dir, |b| {
        for (k, (name, as_name)) in [
            ("C0603M", "C0603M"),
            ("C0603M", "C0603M"),
            ("R0603B", "10u"),
            ("R0603B", "R0603B"),
            ("R0603B", "R0603B"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut f = first.iter().find(|f| f.name == name).unwrap().clone();
            f.name = as_name.into();
            place(b, &f, &format!("X{k}"), at(k), 0.0, Side::Top);
        }
    });
    let bytes = replaced(
        &bytes,
        &["/Components6/Data"],
        b"|PATTERN=10u|",
        b"|PATTERN=10\xb5|",
    );
    let make = |bytes: &[u8]| make_pcblib(bytes, &dir.join("Board.PcbLib")).unwrap();
    let made = make(&bytes);
    let quiet = made.other_look.is_empty() && made.values_differ.is_empty();
    assert!(quiet && made.renamed.is_empty(), "{:?}", made.footprints);
    let lib = read_pcblib_bytes(&made.bytes).unwrap();
    assert!(lib.iter().any(|f| f.name == "10\u{b5}"));

    // another opacity of the body of X1
    let bodies = ["/ComponentBodies6/Data", "/ShapeBasedComponentBodies6/Data"];
    let other = edited(&bytes, &bodies, |d| {
        let from = b"BODYOPACITY3D=1.000";
        let at: Vec<usize> = (0..d.len() - from.len())
            .filter(|i| d[*i..].starts_with(from))
            .collect();
        d[at[1] + from.len() - 1] = b'1';
    });
    assert_eq!(make(&other).other_look, ["C0603M_2"]);

    // a byte of the last pad of X4 that the model does not know (geometry byte 70)
    let pads = edited(&bytes, &["/Pads6/Data"], |d| {
        let (mut i, mut geometry) = (0, 0);
        while i < d.len() {
            i += 1;
            for k in 0..6 {
                if k == 4 {
                    geometry = i + 4;
                }
                let n = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
                i += 4 + n as usize;
            }
        }
        d[geometry + 70] ^= 1;
    });
    let made = make(&pads);
    assert_eq!(made.values_differ, ["R0603B"]);
    assert!(made.other_look.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_without_components_makes_no_library() {
    let dir = dir("empty");
    let bytes = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let e = make_pcblib(&bytes, &dir.join("Board.PcbLib")).unwrap_err();
    assert!(e.to_string().contains("no component"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The sample board with Mechanical 13 and 14 as a pair of layers, as the file says it.
fn paired_board(dir: &std::path::Path) -> Vec<u8> {
    let path = dir.join("Pairs.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let file = edited(&file, &["/Board6/Data"], |d| {
        let n = u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
        let pair = b"|MECHPAIR0L1=MECHANICAL13|MECHPAIR0L2=MECHANICAL14";
        // in front of the zero that ends the record
        let at = 4 + n - 1;
        assert_eq!(d[at], 0);
        d.splice(at..at, *pair);
        d[..4].copy_from_slice(&((n + pair.len()) as u32).to_le_bytes());
    });
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Pairs", &file).unwrap();
    assert!(board.stackup().mechanical_pairs.contains(&(13, 14)));
    file
}

/// A line on one layer of a pair (a courtyard) stands on the other one on the bottom side: a footprint that is only
/// there comes into the library on the layer of the top side.
#[test]
fn a_footprint_only_on_the_bottom_keeps_its_paired_layers() {
    use tr_model::Layer::Mechanical;
    let dir = dir("pairs");
    let mut f = body_library(&dir)
        .into_iter()
        .find(|f| f.name == "C0603M")
        .unwrap();
    let mut b = BoardBuilder::from_board(f.board.clone());
    let end = |x: f64, y: f64| Point::new(mil(x), mil(y));
    b.add_track(
        Mechanical(13),
        end(-60.0, 40.0),
        end(60.0, 40.0),
        mil(4.0),
        None,
    );
    // a layer without a partner stays what it is
    b.add_track(
        Mechanical(2),
        end(-60.0, 50.0),
        end(60.0, 50.0),
        mil(4.0),
        None,
    );
    f = with_board(&dir, &f, b.build());
    let template = paired_board(&dir);
    let (bytes, board) = saved_from(&dir, template.clone(), |b| {
        place(b, &f, "X1", end(1000.0, 1000.0), 0.0, Side::Bottom);
        place(b, &f, "X2", end(1000.0, 1500.0), 90.0, Side::Bottom);
    });
    let layers = |b: &Board, y: i64| {
        let of = b.tracks().iter().filter(|t| t.start.y.abs() == y);
        of.map(|t| t.layer).collect::<Vec<_>>()
    };
    let x1 = board.components().iter().find(|c| c.designator == "X1");
    let x1 = x1.unwrap().id;
    let mine = board.tracks().iter().filter(|t| t.component == Some(x1));
    let mine: Vec<_> = mine.map(|t| t.layer).collect();
    assert!(mine.contains(&Mechanical(14)) && mine.contains(&Mechanical(2)));
    assert!(!mine.contains(&Mechanical(13)));
    // measured in the reference tool: the layer of a 3D body changes with its pair, too
    let body = |b: &Board| b.bodies().iter().map(|x| x.layer).collect::<Vec<_>>();
    assert_eq!(body(&board), [Mechanical(14); 2]);
    let made = make_pcblib(&bytes, &dir.join("Board.PcbLib")).unwrap();
    assert!(made.left_out.is_empty(), "{:?}", made.left_out);
    assert!(made.other_look.is_empty(), "{:?}", made.other_look);
    let lib = read_pcblib_bytes(&made.bytes).unwrap();
    let is = &lib.iter().find(|x| x.name == "C0603M").unwrap().board;
    assert_eq!(layers(is, mil(40.0)), [Mechanical(13)]);
    assert_eq!(layers(is, mil(50.0)), [Mechanical(2)]);
    assert_eq!(body(is), [Mechanical(13)]);

    // the same writer saves a part that is flipped in the editor, there and back
    let id = |b: &Board| {
        let c = b.components().iter().find(|c| c.designator == "X1");
        c.unwrap().id
    };
    let mut b = BoardBuilder::from_board(board.clone());
    b.flip_component(id(&board), mil(1000.0));
    let path = dir.join("Flipped.PcbDoc");
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &bytes, &path).unwrap();
    let file = std::fs::read(&path).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Flipped", &file).unwrap();
    let x1 = id(&back);
    let mine = back.tracks().iter().filter(|t| t.component == Some(x1));
    let mine: Vec<_> = mine.map(|t| t.layer).collect();
    assert!(mine.contains(&Mechanical(13)) && !mine.contains(&Mechanical(14)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `f` with the primitives of `board`, through its library file.
fn with_board(dir: &std::path::Path, f: &LibFootprint, board: Board) -> LibFootprint {
    let path = dir.join("SampleBody.PcbLib");
    let template = std::fs::read(&path).unwrap();
    tr_io_refeda::pcblib::write_pcblib_footprint(&template, f, &board, &path).unwrap();
    let all = read_pcblib(&path).unwrap();
    all.into_iter().find(|x| x.name == f.name).unwrap()
}

/// The angle of a STEP model in the file: the reference tool adds the angle of the part on the top side and subtracts
/// it on the bottom side. The expected values are the measured ones for a model without a turn of its own.
#[test]
fn a_step_model_has_the_measured_angle_on_both_sides() {
    let dir = dir("turn");
    let lib = body_library(&dir);
    let f = lib.iter().find(|f| f.name == "C0603M").unwrap();
    let measured = [
        (0.0, "0.000", "0.000"),
        (90.0, "90.000", "270.000"),
        (180.0, "180.000", "180.000"),
        (270.0, "270.000", "90.000"),
        (37.0, "37.000", "323.000"),
    ];
    let at = |k: usize, y: f64| Point::new(mil(1000.0 + 300.0 * k as f64), mil(y));
    let (bytes, board) = saved(&dir, |b| {
        for (k, (turn, _, _)) in measured.iter().enumerate() {
            place(b, f, &format!("T{k}"), at(k, 1000.0), *turn, Side::Top);
            place(b, f, &format!("B{k}"), at(k, 1500.0), *turn, Side::Bottom);
        }
    });
    let want = measured.iter().flat_map(|(_, t, b)| [*t, *b]);
    assert_eq!(model_angles(&bytes), want.collect::<Vec<_>>());

    // turned on in the editor, both sides, the parts are in the file already: 90 more for the part
    let ids: Vec<_> = (board.components().iter())
        .filter(|c| c.footprint == "C0603M")
        .map(|c| (c.id, c.position))
        .collect();
    let mut b = BoardBuilder::from_board(board);
    for (id, at) in ids {
        b.rotate_component(id, at, 90.0);
        tr_io_refeda::pcbwrite::snap_component_to_file_grid(&mut b, id);
    }
    let path = dir.join("Turned.PcbDoc");
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &bytes, &path).unwrap();
    let want = [
        "90.000", "270.000", "180.000", "180.000", "270.000", "90.000", "0.000", "0.000",
        "127.000", "233.000",
    ];
    assert_eq!(model_angles(&std::fs::read(&path).unwrap()), want);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `MODEL.3D.ROTZ` of the STEP models of a board file, in file order; both body streams say the same.
fn model_angles(file: &[u8]) -> Vec<String> {
    body_values(file, "MODEL.3D.ROTZ")
}

/// One key of the 3D bodies of a board file, in file order; both body streams say the same.
fn body_values(file: &[u8], key: &str) -> Vec<String> {
    use std::io::Read;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut read = |name: &str| {
        let mut d = Vec::new();
        c.open_stream(name).unwrap().read_to_end(&mut d).unwrap();
        let text = String::from_utf8_lossy(&d).to_string();
        let bar = format!("|{key}=");
        text.split(&bar)
            .skip(1)
            .map(|t| t.split('|').next().unwrap_or("").to_string())
            .collect::<Vec<_>>()
    };
    let plain = read("/ComponentBodies6/Data");
    assert_eq!(read("/ShapeBasedComponentBodies6/Data"), plain);
    plain
}

/// The side a 3D body is projected to follows its part, for a STEP model, an extruded body and a cylinder: measured
/// 0 on the top side and 1 on the bottom side. A flip there and back gives the first value again; a turn alone does
/// not touch it.
#[test]
fn a_body_is_projected_to_the_side_of_its_part() {
    const TOP_FIRST: [&str; 6] = ["0", "1", "0", "0", "1", "1"];
    const TOP_LAST: [&str; 6] = ["1", "0", "1", "1", "0", "0"];
    let dir = dir("projection");
    let lib = body_library(&dir);
    let f = lib.iter().find(|f| f.name == "C0603M").unwrap();
    let g = lib.iter().find(|f| f.name == "R0603B").unwrap();
    let at = |k: usize| Point::new(mil(1000.0 + 300.0 * k as f64), mil(1000.0));
    let (mut bytes, mut board) = saved(&dir, |b| {
        place(b, f, "T", at(0), 0.0, Side::Top);
        place(b, f, "B", at(1), 90.0, Side::Bottom);
        // an extruded body and a cylinder
        place(b, g, "XT", at(2), 0.0, Side::Top);
        place(b, g, "XB", at(3), 90.0, Side::Bottom);
    });
    assert_eq!(body_values(&bytes, "BODYPROJECTION"), TOP_FIRST);
    let path = dir.join("Flipped.PcbDoc");
    for (flip, want) in [(true, TOP_LAST), (false, TOP_LAST), (true, TOP_FIRST)] {
        let ids: Vec<_> = (board.components().iter())
            .filter(|c| ["C0603M", "R0603B"].contains(&c.footprint.as_str()))
            .map(|c| (c.id, c.position))
            .collect();
        let mut b = BoardBuilder::from_board(board);
        for (id, at) in ids {
            if flip {
                b.flip_component(id, at.x);
            } else {
                b.rotate_component(id, at, 90.0);
            }
        }
        tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &bytes, &path).unwrap();
        bytes = std::fs::read(&path).unwrap();
        board = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Flipped", &bytes)
            .unwrap()
            .0;
        assert_eq!(body_values(&bytes, "BODYPROJECTION"), want);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The outline vertex count of each body record of `stream` (shape-based: no closing vertex when it is 0).
fn outline_counts(file: &[u8], stream: &str) -> Vec<u32> {
    use std::io::Read;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut d = Vec::new();
    c.open_stream(stream).unwrap().read_to_end(&mut d).unwrap();
    let u32_at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let (mut o, mut out) = (0, Vec::new());
    while o + 5 <= d.len() {
        let ring = o + 27 + u32_at(o + 23) as usize;
        out.push(u32_at(ring));
        o += 5 + u32_at(o + 1) as usize;
    }
    out
}

/// PR 264 r1-1: a 3D body without an outline (0 vertices) is flipped and turned with its part. The board saves each
/// time, the side the body is projected to follows the part, the turn goes into its angle, and the outline stays
/// empty in both body streams (no closing vertex in the shape-based one).
#[test]
fn a_body_without_an_outline_flips_and_turns() {
    let dir = dir("no_outline");
    let lib = body_library(&dir);
    let mut p = lib
        .iter()
        .find(|f| f.name == "R0603B")
        .unwrap()
        .placed("SampleBody.PcbLib");
    for body in &mut p.parts.bodies {
        body.outline = tr_model::Contour::default();
    }
    let mut records = (*p.records).clone();
    records.data = edited(&records.data, &["/ComponentBodies6/Data"], |d| {
        let u32_at =
            |d: &[u8], o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
        let (mut o, mut out) = (0, Vec::new());
        while o + 5 <= d.len() {
            let end = o + 5 + u32_at(d, o + 1);
            let mut r = d[o..o + 27 + u32_at(d, o + 23)].to_vec();
            r.extend(0u32.to_le_bytes());
            let len = (r.len() - 5) as u32;
            r[1..5].copy_from_slice(&len.to_le_bytes());
            out.extend(r);
            o = end;
        }
        *d = out;
    });
    let (mut bytes, mut board) = saved(&dir, |b| {
        let mut c = p.component.clone();
        c.designator = "X".into();
        c.source = Some(tr_model::SourceLink {
            footprint_library: "SampleBody.PcbLib".into(),
            ..Default::default()
        });
        let id = b.add_component_copy(&c, &p.parts);
        b.set_footprint_records(id, std::sync::Arc::new(records));
        b.translate(id, Point::new(mil(1000.0), mil(1000.0)));
    });
    let start = body_values(&bytes, "BODYPROJECTION");
    assert!(
        !start.is_empty() && start.iter().all(|v| v == "0"),
        "{start:?}"
    );
    let path = dir.join("Turned.PcbDoc");
    for (flip, side) in [(true, "1"), (false, "1"), (true, "0")] {
        let angles = body_values(&bytes, "MODEL.3D.ROTZ");
        let (id, at) = (board.components().iter())
            .find(|c| c.designator == "X")
            .map(|c| (c.id, c.position))
            .unwrap();
        let mut b = BoardBuilder::from_board(board);
        if flip {
            b.flip_component(id, at.x);
        } else {
            b.rotate_component(id, at, 90.0);
        }
        tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &bytes, &path).unwrap();
        bytes = std::fs::read(&path).unwrap();
        board = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Turned", &bytes)
            .unwrap()
            .0;
        assert!(body_values(&bytes, "BODYPROJECTION")
            .iter()
            .all(|v| v == side));
        if !flip {
            assert_ne!(body_values(&bytes, "MODEL.3D.ROTZ"), angles);
        }
        for stream in ["/ComponentBodies6/Data", "/ShapeBasedComponentBodies6/Data"] {
            let counts = outline_counts(&bytes, stream);
            assert!(
                !counts.is_empty() && counts.iter().all(|&n| n == 0),
                "{stream}: {counts:?}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
