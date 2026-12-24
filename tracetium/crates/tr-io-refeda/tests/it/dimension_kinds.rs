//! Dimensions of the kinds 2 to 10 (Q-137): what is drawn for their records, and that a moved one is written and read
//! back at its new place. The expected numbers are computed by hand from the values in the sample board.

use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::{read_pcbdoc_bytes, PcbReadStats};
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_io_refeda::records::parse_props;
use tr_model::{mil, Board, BoardBuilder, Dimension, Point};

/// The keys of a record, in file order.
type Keys = Vec<(String, String)>;

/// The sample board, each `Dimensions6` record changed by `change`.
fn sample(tag: &str, change: &dyn Fn(&mut Keys)) -> Vec<u8> {
    let name = format!("tr_dimkinds_{tag}_{}.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    tr_io_refeda::sample_dims::write_dimension_kinds_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    with_records(&bytes, change)
}

fn with_records(bytes: &[u8], change: &dyn Fn(&mut Keys)) -> Vec<u8> {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes.to_vec())).unwrap();
    let mut old = Vec::new();
    let mut stream = file.open_stream("/Dimensions6/Data").unwrap();
    stream.read_to_end(&mut old).unwrap();
    drop(stream);
    let mut new = Vec::new();
    let mut rest = &old[..];
    while let [t0, t1, a, b, c, d, body @ ..] = rest {
        let (record, after) = body.split_at(u32::from_le_bytes([*a, *b, *c, *d]) as usize);
        rest = after;
        let mut keys = parse_props(record).0;
        change(&mut keys);
        let text: String = keys.iter().map(|(k, v)| format!("|{k}={v}")).collect();
        new.extend([*t0, *t1]);
        new.extend((text.len() as u32 + 1).to_le_bytes());
        new.extend(text.bytes());
        new.push(0);
    }
    let mut stream = file.create_stream("/Dimensions6/Data").unwrap();
    stream.write_all(&new).unwrap();
    drop(stream);
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn read(bytes: &[u8]) -> (Board, PcbReadStats) {
    read_pcbdoc_bytes("kinds", bytes).unwrap()
}

/// The file `bytes` with the changes of `board` saved.
fn written(tag: &str, board: &Board, bytes: &[u8]) -> Vec<u8> {
    let name = format!("tr_dimkinds_{tag}_{}_out.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    write_pcbdoc(board, bytes, &path).unwrap();
    let out = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    out
}

fn of_kind<'b>(board: &'b Board, name: &str) -> &'b Dimension {
    let mut of = board.dimensions().iter();
    of.find(|d| d.kind_name() == Some(name)).expect(name)
}

/// Within a hundredth of a mil.
fn near(p: Point, x: f64, y: f64) -> bool {
    let close = |a: i64, b| (a - mil(b)).abs() <= mil(0.01);
    close(p.x, x) && close(p.y, y)
}

#[track_caller]
fn assert_line(d: &Dimension, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) {
    let found = d.lines.iter().any(|l| {
        near(l.start, x0, y0) && near(l.end, x1, y1) || near(l.start, x1, y1) && near(l.end, x0, y0)
    });
    assert!(found, "no line {x0},{y0} to {x1},{y1} in {:?}", d.lines);
}

fn words(d: &Dimension) -> Vec<&str> {
    d.texts().map(|t| t.text.as_str()).collect()
}

fn unattached(keys: &mut Keys) {
    for (k, v) in keys {
        if k.ends_with("OBJECTSTRING") {
            *v = "NoObject".into();
        }
    }
}

#[test]
fn every_kind_that_is_only_a_record_is_drawn() {
    let (board, stats) = read(&sample("read", &|_| {}));
    let names: Vec<_> = board.dimensions().iter().map(|d| d.kind_name()).collect();
    let expected = [
        "Angular",
        "Radial",
        "Leader",
        "Datum",
        "Baseline",
        "Center",
        "Linear Diameter",
        "Radial Diameter",
    ];
    assert_eq!(names, expected.map(Some));
    assert_eq!(stats.skipped, Vec::<String>::new());
    assert!((0..8).all(|k| board.dimension_is_associative(k)));
}

#[test]
fn an_angular_dimension_has_an_arc_with_its_text_in_the_gap() {
    let (board, _) = read(&sample("angular", &|_| {}));
    let d = of_kind(&board, "Angular");
    assert_eq!(words(d), ["90°"]);
    assert_eq!(d.arcs.len(), 2);
    assert!(near(d.arcs[0].at(0.0), 750.0, 400.0));
    assert!(near(d.arcs[1].at(d.arcs[1].sweep), 400.0, 750.0));
    // half the track and the pick gap free of the vertex, 15 beyond the arc
    assert_line(d, (416.0, 400.0), (765.0, 400.0));
    assert_line(d, (400.0, 416.0), (400.0, 765.0));
    // the text box is 118.299 by 68.315 at -45 degrees, its middle 12 before the middle of the arc
    let t = d.text.as_ref().unwrap();
    assert!(near(t.position, 573.024, 673.644), "{:?}", t.position);
    assert!((t.rotation + 45.0).abs() < 1e-9);
}

#[test]
fn a_radius_and_a_diameter_come_from_the_attached_arc() {
    let (board, _) = read(&sample("radius", &|_| {}));
    let radial = of_kind(&board, "Radial");
    assert_eq!(words(radial), ["200.0"]);
    // 200 and 500 from the centre along (3, 4) / 5
    assert_line(radial, (1620.0, 660.0), (1800.0, 900.0));
    assert_line(radial, (1800.0, 900.0), (1900.0, 900.0));
    let text = radial.text.as_ref().unwrap().position;
    assert!(near(text, 1912.0, 870.008), "{text:?}");

    let both = of_kind(&board, "Radial Diameter");
    assert_eq!(words(both), ["ø 500.0"]);
    assert_line(both, (2600.0, 1600.0), (2900.0, 2000.0));
    assert_line(both, (2600.0, 1600.0), (2450.0, 1400.0));

    // the centre is only in the arc, the record has the top of the circle
    let linear = of_kind(&board, "Linear Diameter");
    assert_eq!(words(linear), ["ø 600.0"]);
    assert_line(linear, (2300.0, 516.0), (2300.0, 1015.0));
    assert_line(linear, (2900.0, 516.0), (2900.0, 1015.0));
}

#[test]
fn several_points_give_several_texts() {
    let (board, _) = read(&sample("points", &|_| {}));
    let datum = of_kind(&board, "Datum");
    assert_eq!(words(datum), ["0.0", "600.0", "1300.0"]);
    assert_line(datum, (300.0, 1369.0), (300.0, 1200.0));
    let baseline = of_kind(&board, "Baseline");
    assert_eq!(words(baseline), ["600.0", "1300.0"]);
    assert_line(baseline, (900.0, 1431.0), (900.0, 1615.0));
    assert_line(baseline, (1600.0, 1431.0), (1600.0, 1815.0));
}

#[test]
fn a_leader_and_a_centre_mark_are_drawn() {
    let (board, _) = read(&sample("fixed", &|_| {}));
    let leader = of_kind(&board, "Leader");
    assert_eq!(words(leader), ["Fiducial"]);
    assert_line(leader, (300.0, 1411.0), (300.0, 1700.0));
    // letters have no measured width: the text stands where the record has it
    let text = leader.text.as_ref().unwrap().position;
    assert!(near(text, 412.0, 1662.0));
    let centre = of_kind(&board, "Center");
    assert_eq!(centre.lines.len(), 2);
    assert_line(centre, (2540.0, 500.0), (2660.0, 500.0));
    assert_line(centre, (2600.0, 440.0), (2600.0, 560.0));
}

#[test]
fn a_record_without_its_arc_is_named_and_the_others_are_drawn() {
    let (board, stats) = read(&sample("noarc", &unattached));
    assert_eq!(board.dimensions().len(), 5);
    assert_eq!(stats.skipped.len(), 3);
    assert_eq!(
        stats.skipped[0],
        "Dimensions6: record 1 not drawn: the arc it measures is not in the file"
    );
}

#[test]
fn a_leader_shape_and_dot_that_are_not_drawn_are_named() {
    let bytes = sample("shape", &|keys| {
        for (k, v) in keys {
            match k.as_str() {
                "SHAPE" => *v = "ROUND".into(),
                "DOT" => *v = "TRUE".into(),
                _ => {}
            }
        }
    });
    let (board, stats) = read(&bytes);
    assert_eq!(board.dimensions().len(), 8);
    assert_eq!(stats.skipped.len(), 2, "{:?}", stats.skipped);
}

#[test]
fn a_moved_free_dimension_is_written_and_read_back_at_its_new_place() {
    let bytes = sample("move", &unattached);
    let (board, _) = read(&bytes);
    let mut b = BoardBuilder::from_board(board.clone());
    for k in 0..board.dimensions().len() {
        assert!(!board.dimension_is_associative(k));
        b.translate_dimension(k, Point::mil(123.4567 * (k + 1) as f64, -77.7));
    }
    let moved = b.build();
    let (again, _) = read(&written("move", &moved, &bytes));
    assert_eq!(again.dimensions(), moved.dimensions());
    assert_ne!(again.dimensions(), board.dimensions());
}

#[test]
fn an_untouched_board_keeps_every_record() {
    let bytes = sample("same", &|_| {});
    let (board, _) = read(&bytes);
    let (again, _) = read(&written("same", &board, &bytes));
    assert_eq!(again.dimensions(), board.dimensions());
}

#[test]
fn a_damaged_value_never_stops_the_reader() {
    let bytes = sample("damage", &|_| {});
    let mut names = std::collections::BTreeSet::new();
    let (board, _) = read(&bytes);
    for k in 0..board.dimensions().len() {
        let record = board.dimension_file_record(k).unwrap();
        names.extend(record.iter().map(|(k, _)| k.clone()));
    }
    for name in &names {
        for bad in [
            "",
            "?",
            "NaN",
            "-1mil",
            "1e300mil",
            "-9e18",
            "99999999999999",
        ] {
            let damaged = with_records(&bytes, &|keys| {
                for (k, v) in keys {
                    if k == name {
                        *v = bad.into();
                    }
                }
            });
            let (board, stats) = read(&damaged);
            let shown = board.dimensions().len();
            assert!(shown + stats.skipped.len() >= 7, "{name}={bad}");
        }
    }
}
