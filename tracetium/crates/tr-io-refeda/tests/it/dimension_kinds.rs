//! Dimensions of the kinds 2 to 10 (Q-137): what is drawn for their records, and that a moved one is written and read
//! back at its new place. The expected numbers are computed by hand from the values in the sample board.

use std::io::{Read, Write};
use tr_io_refeda::pcbdoc::{
    detach_dimension_refs, dims_referencing, follow_edit, read_pcbdoc_bytes, PcbReadStats,
};
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_io_refeda::records::parse_props;
use tr_model::units::file_len;
use tr_model::{mil, mm, Board, BoardBuilder, Dimension, Point};

/// The keys of a record, in file order.
pub type Keys = Vec<(String, String)>;

/// The sample board, each `Dimensions6` record changed by `change`.
pub fn sample(tag: &str, change: &dyn Fn(&mut Keys)) -> Vec<u8> {
    let name = format!("tr_dimkinds_{tag}_{}.PcbDoc", std::process::id());
    let path = std::env::temp_dir().join(name);
    tr_io_refeda::sample_dims::write_dimension_kinds_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    with_records(&bytes, change)
}

pub fn with_records(bytes: &[u8], change: &dyn Fn(&mut Keys)) -> Vec<u8> {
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

pub fn read(bytes: &[u8]) -> (Board, PcbReadStats) {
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

pub fn of_kind<'b>(board: &'b Board, name: &str) -> &'b Dimension {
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

pub fn words(d: &Dimension) -> Vec<&str> {
    d.texts().map(|t| t.text.as_str()).collect()
}

pub fn unattached(keys: &mut Keys) {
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
    // 200 from the centre along 45 degrees: 200 / sqrt(2) = 141.421
    assert_line(radial, (1641.421, 641.421), (1800.0, 800.0));
    assert_line(radial, (1800.0, 800.0), (1900.0, 800.0));
    let text = radial.text.as_ref().unwrap().position;
    assert!(near(text, 1912.0, 770.008), "{text:?}");

    let both = of_kind(&board, "Radial Diameter");
    assert_eq!(words(both), ["ø 500.0"]);
    assert_line(both, (2600.0, 1600.0), (2900.0, 1900.0));
    assert_line(both, (2600.0, 1600.0), (2423.223, 1423.223));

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
    assert!(near(text, 412.0, 1670.008));
    let centre = of_kind(&board, "Center");
    assert_eq!(centre.lines.len(), 2);
    assert_line(centre, (2540.0, 500.0), (2660.0, 500.0));
    assert_line(centre, (2600.0, 440.0), (2600.0, 560.0));
}

#[test]
fn a_radius_or_a_diameter_without_its_arc_shows_zero() {
    let (board, stats) = read(&sample("noarc", &unattached));
    assert_eq!(board.dimensions().len(), 8);
    // free on purpose: nothing to report
    assert_eq!(stats.skipped, [""; 0]);
    assert_eq!(words(of_kind(&board, "Radial")), ["0.0"]);
    assert_eq!(words(of_kind(&board, "Radial Diameter")), ["ø 0.0"]);
    let linear = of_kind(&board, "Linear Diameter");
    assert_eq!(words(linear), ["ø 0.0"]);
    // both extension lines from the point of the reference with the pick gap, a tail of 90 to each side
    let up = |l: &&tr_model::DimLine| near(l.start, 2600.0, 811.0) && near(l.end, 2600.0, 1015.0);
    assert_eq!(linear.lines.iter().filter(up).count(), 2);
    assert_line(linear, (2510.0, 1000.0), (2600.0, 1000.0));
    assert_line(linear, (2600.0, 1000.0), (2690.0, 1000.0));

    // the record names an arc that is not there
    let (board, stats) = read(&sample("lostarc", &|keys| {
        let arc = |(k, v): &(String, String)| k == "REFERENCE0OBJECTSTRING" && v == "Arc";
        if keys.iter().any(arc) {
            for (k, v) in keys.iter_mut() {
                match k.as_str() {
                    "REFERENCE0PRIM" => *v = "7".into(),
                    "REFERENCE0POINTX" => *v = "3000mil".into(),
                    _ => {}
                }
            }
        }
    }));
    assert_eq!(board.dimensions().len(), 8);
    assert_eq!(
        stats.skipped[0],
        "Dimensions6: record 1: the arc it measures is not in the file, it shows 0"
    );
    assert_eq!(stats.skipped.len(), 3);
}

#[test]
fn a_leader_has_the_shape_and_the_dot_of_its_record() {
    let leader = |shape: &str| {
        let bytes = sample("shape", &|keys| {
            if !keys.iter().any(|(k, _)| k == "SHAPE") {
                return;
            }
            keys.push(("DOTSIZE".into(), "60mil".into()));
            for (k, v) in keys {
                match k.as_str() {
                    "SHAPE" => *v = shape.into(),
                    "DOT" => *v = "TRUE".into(),
                    "HEIGHT" => *v = "120mil".into(),
                    _ => {}
                }
            }
        });
        let (board, stats) = read(&bytes);
        (of_kind(&board, "Leader").clone(), stats.skipped)
    };
    let (round, skipped) = leader("ROUND");
    assert_eq!(skipped, [""; 0]);
    let [dot, circle] = &round.arcs[..] else {
        panic!("{:?}", round.arcs);
    };
    // the tip stands the pick gap off the middle of the pad; the dot is 60 wide and full
    assert!(near(dot.center, 300.0, 1411.0));
    assert_eq!((dot.radius, dot.width), (mil(15.0), mil(30.0)));
    assert!(near(circle.center, 460.0, 1700.0));
    assert_eq!((circle.radius, circle.width), (mil(60.0), mil(7.0)));
    // no head
    assert_eq!(round.lines.len(), 2);

    let (square, skipped) = leader("RECTANGLE");
    assert_eq!((square.lines.len(), skipped.len()), (6, 0));
    assert_line(&square, (400.0, 1640.0), (520.0, 1640.0));
    assert_line(&square, (520.0, 1760.0), (400.0, 1760.0));

    let (other, skipped) = leader("TRIANGLE");
    assert_eq!((other.lines.len(), skipped.len()), (2, 1), "{skipped:?}");

    // with a stored text place the shape along the last line was not measured: the messages say so
    let bytes = sample("shape", &|keys| {
        if !keys.iter().any(|(k, _)| k == "SHAPE") {
            return;
        }
        keys.retain(|(k, _)| k != "TEXTPOSITION");
        keys.push(("TEXTPOSITION".into(), "Manual".into()));
        for (k, v) in keys {
            if k == "SHAPE" {
                *v = "ROUND".into();
            }
        }
    });
    let (_, stats) = read(&bytes);
    let named = |m: &String| m.contains("leader shape with a stored text place was not measured");
    assert_eq!(
        stats.skipped.iter().filter(|m| named(m)).count(),
        1,
        "{:?}",
        stats.skipped
    );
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

/// The board after `edit`, its attached dimensions following as they do in the editor.
fn edited(board: &Board, edit: &dyn Fn(&mut BoardBuilder)) -> Board {
    let mut b = BoardBuilder::from_board(board.clone());
    edit(&mut b);
    follow_edit(board, &mut b);
    b.build()
}

/// What two readings of a dimension have in common: all but the id of the measured arc.
pub fn shown(board: &Board) -> Vec<Dimension> {
    let mut dimensions = board.dimensions().to_vec();
    dimensions.iter_mut().for_each(|d| d.measured.clear());
    dimensions
}

type Edit = (&'static str, Box<dyn Fn(&mut BoardBuilder)>);

/// Every edit of an object that a dimension of the sample measures.
fn edits(board: &Board) -> Vec<Edit> {
    let arcs: Vec<_> = board.arcs().iter().map(|a| a.id).collect();
    let pads: Vec<_> = board.pads().iter().map(|p| p.id).collect();
    let tracks: Vec<_> = board.tracks().iter().map(|t| t.id).collect();
    let mut all: Vec<Edit> = Vec::new();
    let by = Point::mil(30.0, 20.0);
    for (n, id) in arcs.into_iter().enumerate() {
        let name = |what| -> &'static str { format!("arc {n} {what}").leak() };
        all.push((
            name("moved"),
            Box::new(move |b| assert!(b.translate(id, by))),
        ));
        let radius = move |b: &mut BoardBuilder| b.arc_mut(id).unwrap().radius = mil(170.0);
        all.push((name("radius"), Box::new(radius)));
        let width = move |b: &mut BoardBuilder| b.arc_mut(id).unwrap().width = mil(24.0);
        all.push((name("width"), Box::new(width)));
        all.push((
            name("deleted"),
            Box::new(move |b| assert!(b.remove(id).is_some())),
        ));
    }
    for (n, id) in pads.into_iter().enumerate() {
        let name = |what| -> &'static str { format!("pad {n} {what}").leak() };
        all.push((
            name("moved"),
            Box::new(move |b| assert!(b.translate(id, by))),
        ));
        all.push((
            name("deleted"),
            Box::new(move |b| assert!(b.remove(id).is_some())),
        ));
    }
    for (n, id) in tracks.into_iter().enumerate() {
        let name = |what| -> &'static str { format!("track {n} {what}").leak() };
        all.push((
            name("moved"),
            Box::new(move |b| assert!(b.translate(id, by))),
        ));
        let width = move |b: &mut BoardBuilder| b.track_mut(id).unwrap().width = mil(24.0);
        all.push((name("width"), Box::new(width)));
        all.push((
            name("deleted"),
            Box::new(move |b| assert!(b.remove(id).is_some())),
        ));
    }
    all
}

#[test]
fn a_board_is_saved_after_every_edit_of_a_measured_object() {
    let bytes = sample("edits", &|_| {});
    let (board, _) = read(&bytes);
    let edits = edits(&board);
    assert_eq!(edits.len(), 24);
    for (name, edit) in edits {
        let after = edited(&board, &*edit);
        let (again, _) = read(&written("edits", &after, &bytes));
        if name.ends_with("deleted") {
            continue;
        }
        // the editor shows what the file will show
        assert_eq!(shown(&again), shown(&after), "{name}");
        // only a dimension with extension lines depends on the line width of its arc
        let unseen = ["arc 0 width", "arc 2 width"].contains(&name);
        assert_eq!(shown(&again) == shown(&board), unseen, "{name}");

        // the same edit by a caller that does not let the dimensions follow
        let mut b = BoardBuilder::from_board(board.clone());
        edit(&mut b);
        read(&written("edits", &b.build(), &bytes));
    }
}

#[test]
fn a_dimension_follows_the_object_it_measures() {
    let (board, _) = read(&sample("follow", &|_| {}));
    let arcs: Vec<_> = board.arcs().iter().map(|a| a.id).collect();
    let pad = board.pads().iter().nth(1).unwrap().id;
    let after = edited(&board, &|b| {
        b.translate(arcs[1], Point::mil(-100.0, 0.0));
        b.arc_mut(arcs[2]).unwrap().radius = mil(200.0);
        b.translate(pad, Point::mil(50.0, 0.0));
    });
    let linear = of_kind(&after, "Linear Diameter");
    assert_line(linear, (2200.0, 516.0), (2200.0, 1015.0));
    let both = of_kind(&after, "Radial Diameter");
    assert_eq!(words(both), ["ø 400.0"]);
    let centre = of_kind(&after, "Center");
    assert_line(centre, (2440.0, 500.0), (2560.0, 500.0));
    assert_eq!(words(of_kind(&after, "Datum")), ["0.0", "650.0", "1300.0"]);
    assert_eq!(words(of_kind(&after, "Baseline")), ["650.0", "1300.0"]);
    // nothing else measures them
    assert_eq!(of_kind(&after, "Radial"), of_kind(&board, "Radial"));
}

pub fn key<'a>(board: &'a Board, index: usize, name: &str) -> &'a str {
    let keys = board.dimension_file_record(index).unwrap();
    &keys.iter().find(|(k, _)| k == name).unwrap().1
}

#[test]
fn a_reference_stays_exactly_on_its_object() {
    let bytes = sample("exact", &|_| {});
    let (board, _) = read(&bytes);
    let arcs: Vec<_> = board.arcs().iter().map(|a| a.id).collect();
    let pad = board.pads().iter().nth(1).unwrap().id;
    let track = board.tracks().iter().next().unwrap().id;
    // no whole numbers of mils
    let by = Point::new(file_len(mm(1.0)), file_len(mm(0.3333)));
    let after = edited(&board, &|b| {
        arcs.iter().for_each(|a| assert!(b.translate(*a, by)));
        b.arc_mut(arcs[1]).unwrap().radius = file_len(mm(5.4321));
        assert!(b.translate(pad, by) && b.translate(track, by));
    });
    let out = written("exact", &after, &bytes);
    let (again, _) = read(&out);
    let index = |name| {
        let mut of = again.dimensions().iter();
        of.position(|d| d.kind_name() == Some(name)).unwrap()
    };
    let point = |kind, r: usize| {
        let at = |axis| {
            let v = key(&again, index(kind), &format!("REFERENCE{r}POINT{axis}"));
            // whole steps of 0.0001 mil
            (v.trim_end_matches("mil").parse::<f64>().unwrap() * 1e4).round() as i64
        };
        (at("X"), at("Y"))
    };
    let steps = |p: Point| (p.x / 254, p.y / 254);
    let circles: Vec<_> = again.arcs().iter().map(|a| (a.center, a.radius)).collect();
    assert_eq!(point("Radial", 0), steps(circles[0].0));
    assert_eq!(point("Center", 0), steps(circles[1].0));
    let top = circles[1].0 + Point::new(0, circles[1].1);
    assert_eq!(point("Linear Diameter", 0), steps(top));
    assert_eq!(point("Radial Diameter", 0), steps(circles[2].0));
    let place = again.pads().iter().nth(1).unwrap().position;
    assert_eq!(point("Datum", 1), steps(place));
    assert_eq!(point("Baseline", 1), steps(place));
    let moved = again.tracks().iter().next().unwrap();
    assert_eq!(point("Angular", 0), steps(moved.end));
    assert_eq!(point("Angular", 1), steps(moved.start));
}

#[test]
fn a_deleted_object_leaves_the_other_references_on_their_objects() {
    let bytes = sample("renumber", &|_| {});
    let (board, _) = read(&bytes);
    let arc = board.arcs().iter().next().unwrap().id;
    let pad = board.pads().iter().next().unwrap().id;
    let track = board.tracks().iter().next().unwrap().id;
    let after = edited(&board, &|b| {
        b.remove(arc);
        b.remove(pad);
        b.remove(track);
    });
    let (again, stats) = read(&written("renumber", &after, &bytes));
    // the radius measured the deleted arc
    assert_eq!(stats.skipped, [""; 0]);
    assert_eq!(words(of_kind(&again, "Radial")), ["0.0"]);
    let index = |name| {
        let mut of = again.dimensions().iter();
        of.position(|d| d.kind_name() == Some(name)).unwrap()
    };
    let datum = index("Datum");
    assert_eq!(key(&again, datum, "REFERENCE0OBJECTSTRING"), "NoObject");
    assert_eq!(key(&again, datum, "REFERENCE0PRIM"), "-1");
    assert_eq!(key(&again, datum, "REFERENCE1PRIM"), "0");
    assert_eq!(key(&again, datum, "REFERENCE2PRIM"), "1");
    assert_eq!(key(&again, index("Angular"), "REFERENCE2PRIM"), "0");
    assert_eq!(key(&again, index("Linear Diameter"), "REFERENCE0PRIM"), "0");
    assert_eq!(words(of_kind(&again, "Linear Diameter")), ["ø 600.0"]);
    assert_eq!(words(of_kind(&again, "Radial Diameter")), ["ø 500.0"]);
}

#[test]
fn an_edited_dimension_keeps_its_object_when_another_is_deleted() {
    let bytes = sample("editandremove", &|_| {});
    let (board, _) = read(&bytes);
    let arcs: Vec<_> = board.arcs().iter().map(|a| a.id).collect();
    let after = edited(&board, &|b| {
        b.remove(arcs[0]);
        b.translate(arcs[1], Point::mil(-100.0, 0.0));
    });
    let (again, _) = read(&written("editandremove", &after, &bytes));
    let linear = of_kind(&again, "Linear Diameter");
    assert_line(linear, (2200.0, 516.0), (2200.0, 1015.0));
}

#[test]
fn the_number_in_front_of_a_record_is_its_kind() {
    let bytes = sample("tag", &unattached);
    let (board, _) = read(&bytes);
    let mut b = BoardBuilder::from_board(board.clone());
    let datum = 3;
    let keys = board.dimension_file_record(datum).unwrap().to_vec();
    b.add_dimension(board.dimensions()[datum].clone(), keys);
    b.translate_dimension(0, Point::mil(10.0, 0.0));
    let out = written("tag", &b.build(), &bytes);
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(out)).unwrap();
    let mut data = Vec::new();
    let mut stream = file.open_stream("/Dimensions6/Data").unwrap();
    stream.read_to_end(&mut data).unwrap();
    let mut rest = &data[..];
    let mut tags = Vec::new();
    while let [t0, t1, a, b, c, d, body @ ..] = rest {
        tags.push(u16::from_le_bytes([*t0, *t1]));
        rest = &body[u32::from_le_bytes([*a, *b, *c, *d]) as usize..];
    }
    assert_eq!(tags, [2, 3, 4, 5, 6, 7, 9, 10, 5]);
}

#[test]
fn directions_keep_to_the_stored_angle_step() {
    // the knee lies at 45 degrees; (step, end of the first line)
    for (step, knee) in [(Some("0"), (1924.264, 500.0)), (None, (1800.0, 800.0))] {
        let bytes = sample("step", &|keys| match step {
            Some(s) => {
                for (k, v) in keys.iter_mut().filter(|(k, _)| k == "ANGLESTEP") {
                    assert_eq!(k, "ANGLESTEP");
                    *v = s.into();
                }
            }
            None => keys.retain(|(k, _)| k != "ANGLESTEP"),
        });
        let (board, _) = read(&bytes);
        let radial = of_kind(&board, "Radial");
        let found = radial.lines.iter().any(|l| near(l.end, knee.0, knee.1));
        assert!(found, "{step:?}: {:?}", radial.lines);
    }
}

#[test]
fn a_radius_without_a_prefix_key_gets_the_letter() {
    let (board, _) = read(&sample("prefix", &|keys| {
        keys.retain(|(k, _)| !k.starts_with("TEXTPREFIX"));
    }));
    assert_eq!(words(of_kind(&board, "Radial")), ["R 200.0"]);
}

/// The words of every dimension of the kind `name` after `TEXTFORMAT` became `form` in all records.
fn words_with_form(name: &str, form: &str) -> Vec<String> {
    let bytes = sample("form", &|keys| {
        keys.retain(|(k, _)| k != "UNICODE__TEXTFORMAT");
        for (_, v) in keys.iter_mut().filter(|(k, _)| k == "TEXTFORMAT") {
            *v = form.to_string();
        }
    });
    let (board, _) = read(&bytes);
    let d = of_kind(&board, name);
    assert!(!d.lines.is_empty(), "{name} keeps its lines");
    (d.text.iter().chain(&d.more_texts))
        .map(|t| t.text.clone())
        .collect()
}

#[test]
fn the_form_in_the_record_decides_about_the_unit_and_the_value() {
    for name in ["Radial", "Datum", "Baseline", "Linear Diameter", "Angular"] {
        let empty: &[&str] = match name {
            "Linear Diameter" => &["ø "],
            _ => &[],
        };
        assert_eq!(words_with_form(name, ""), empty, "{name}");
        let plain = words_with_form(name, "10");
        let with_unit = words_with_form(name, "10 (mil)");
        assert!(!plain.is_empty());
        for (a, b) in plain.iter().zip(&with_unit) {
            let end = if name == "Angular" { "°" } else { " (mil)" };
            assert_eq!(&format!("{a}{end}"), b, "{name}");
        }
    }
}

/// `bytes` with `extra` at the start of its board record.
fn with_board_keys(bytes: &[u8], extra: &str) -> Vec<u8> {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes.to_vec())).unwrap();
    let mut old = Vec::new();
    let mut stream = file.open_stream("/Board6/Data").unwrap();
    stream.read_to_end(&mut old).unwrap();
    drop(stream);
    let (len, body) = old.split_at(4);
    let len = u32::from_le_bytes(len.try_into().unwrap()) + extra.len() as u32;
    let new = [&len.to_le_bytes(), extra.as_bytes(), body].concat();
    let mut stream = file.create_stream("/Board6/Data").unwrap();
    stream.write_all(&new).unwrap();
    drop(stream);
    file.flush().unwrap();
    file.into_inner().into_inner()
}

#[test]
fn an_automatic_unit_is_the_unit_of_the_board() {
    let bytes = sample("auto", &|keys| {
        for (_, v) in keys.iter_mut().filter(|(k, _)| k == "TEXTDIMENSIONUNIT") {
            *v = "AutomaticUnit".into();
        }
    });
    let radius = |extra| {
        let (board, _) = read(&with_board_keys(&bytes, extra));
        words(of_kind(&board, "Radial"))[0].to_string()
    };
    assert_eq!(radius("|DISPLAYUNIT=1"), "200.0");
    assert_eq!(radius("|DISPLAYUNIT=0"), "5.1");
}

#[test]
fn deleting_an_object_names_the_dimensions_that_measure_it() {
    let (board, _) = read(&sample("refs", &|_| {}));
    let ids = |k: usize| board.arcs().iter().nth(k).unwrap().id.into();
    // arc 1: centre mark and linear diameter
    assert_eq!(
        dims_referencing(&board, &[ids(1)]),
        [(5, vec![0]), (6, vec![0])]
    );
    let pad = board.pads().iter().nth(1).unwrap().id.into();
    assert_eq!(
        dims_referencing(&board, &[pad]),
        [(3, vec![1]), (4, vec![1])]
    );

    let (d, _, attached) = detach_dimension_refs(&board, 3, &[0, 1, 2]).unwrap();
    assert!(!attached);
    // free points: the lines start on them, no gap for a pad
    assert_line(&d, (900.0, 1400.0), (900.0, 1200.0));
    let (d, _, _) = detach_dimension_refs(&board, 6, &[0]).unwrap();
    assert_eq!(words(&d), ["ø 0.0"]);
}
