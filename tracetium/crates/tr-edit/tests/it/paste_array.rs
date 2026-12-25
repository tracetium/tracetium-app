//! QUEUE Q-506: Paste Array on a board and in a footprint – the exact place of every copy, checked against places worked
//! out here (not with the code under test), the numbers of designators and pads, the bottom side, one undo step, and a
//! board that saves and reads back with every copy where it was placed.
use tr_edit::{BoardClip, BoardEditor, PasteArray, PasteOptions, Pasted, Spread};
use tr_model::units::{file_len, mil, mm, Point};
use tr_model::{Board, BoardBuilder, ComponentId, Layer, PadShape, Side};

fn line(count: u32, x: i64, y: i64) -> PasteArray {
    PasteArray {
        count,
        spread: Spread::Line {
            step: Point::new(x, y),
        },
        designator_step: 1,
        pad_step: 1,
    }
}

fn circle(count: u32, center: Point, step_deg: f64, turn: bool) -> PasteArray {
    PasteArray {
        spread: Spread::Circle {
            center,
            step_deg,
            turn,
        },
        ..line(count, 0, 0)
    }
}

fn paste(ed: &mut BoardEditor, clip: &BoardClip, first: Point, a: &PasteArray) -> Pasted {
    ed.paste_array(
        clip,
        first,
        a,
        "Paste Array",
        PasteOptions::default(),
        tr_io_refeda::pcbwrite::shift_dimension_record,
        |_, _| {},
    )
}

/// `p` turned about `c` by plain trigonometry, onto the 1e-4 mil grid of the file.
fn turned(p: Point, c: Point, deg: f64) -> Point {
    let (s, k) = (deg * std::f64::consts::PI / 180.0).sin_cos();
    let (x, y) = ((p.x - c.x) as f64, (p.y - c.y) as f64);
    let grid = |v: f64| ((v / 254.0).round() * 254.0) as i64;
    Point::new(
        grid(c.x as f64 + x * k - y * s),
        grid(c.y as f64 + x * s + y * k),
    )
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= 254 && (a.y - b.y).abs() <= 254
}

fn part(b: &Board, designator: &str) -> ComponentId {
    let mut found = b.components().iter().filter(|c| c.designator == designator);
    let c = found.next().unwrap_or_else(|| panic!("no {designator}"));
    assert!(found.next().is_none(), "one {designator}");
    c.id
}

/// The sample project's board, its file and an empty folder to save into.
fn sample(name: &str) -> (Board, Vec<u8>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-edit-array-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let board = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &bytes)
        .unwrap()
        .0;
    (board, bytes, dir)
}

/// Save the board over its own file and read it again.
fn saved(ed: &BoardEditor, file: &[u8], dir: &std::path::Path) -> Board {
    let path = dir.join("Saved.PcbDoc");
    tr_io_refeda::pcbwrite::write_pcbdoc(&ed.board, file, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    tr_io_refeda::pcbdoc::read_pcbdoc_bytes("Demo", &bytes)
        .unwrap()
        .0
}

#[test]
fn a_line_stands_at_exact_steps_and_is_one_undo_step() {
    let (board, file, dir) = sample("line");
    let r1 = part(&board, "R1");
    let from = board.component(r1).unwrap().position;
    let pads: Vec<_> = board.component_parts(r1).pads;
    let mut ed = BoardEditor::new(board);
    let clip = ed.copy(&[r1.into()]);
    let first = from + Point::new(0, mil(500.0));
    // 2.5 mm is no whole number of 1e-4 mil: every copy still stands at k equal steps of the file's grid
    let done = paste(&mut ed, &clip, first, &line(5, mm(2.5), -mil(10.0)));
    assert_eq!((done.objects.len(), ed.undo_depth()), (5, 1));
    let after = saved(&ed, &file, &dir);
    for b in [&ed.board, &after] {
        // the sample has no other R
        for (k, name) in (0i64..).zip(["R2", "R3", "R4", "R5", "R6"]) {
            let c = part(b, name);
            let d = Point::new(k * file_len(mm(2.5)), mil(500.0) - k * mil(10.0));
            assert_eq!(b.component(c).unwrap().position, from + d, "{name}");
            for (p, q) in b.component_parts(c).pads.iter().zip(&pads) {
                assert_eq!(
                    (&p.name, p.position, p.rotation),
                    (&q.name, q.position + d, q.rotation)
                );
                assert_eq!(b.net_name(p.net), board_net(b, q), "{name}");
            }
        }
    }
    ed.undo();
    assert_eq!(ed.board.components().len(), after.components().len() - 5);
}

/// The net name of pad `q` of R1 on `b` (the sample's net ids stay).
fn board_net<'a>(b: &'a Board, q: &tr_model::Pad) -> Option<&'a str> {
    b.net_name(q.net)
}

#[test]
fn a_circle_turns_the_copies_or_keeps_them() {
    let (board, file, dir) = sample("circle");
    let r1 = part(&board, "R1");
    let part0 = board.component(r1).unwrap().clone();
    let pads = board.component_parts(r1).pads;
    let first = part0.position + Point::new(mil(700.0), 0);
    let shift = first - part0.position;
    let center = first - Point::new(mil(400.0), mil(37.0));
    let step = 360.0 / 7.0;
    for turn in [true, false] {
        let mut ed = BoardEditor::new(board.clone());
        let clip = ed.copy(&[r1.into()]);
        paste(&mut ed, &clip, first, &circle(7, center, step, turn));
        let after = saved(&ed, &file, &dir);
        for b in [&ed.board, &after] {
            for k in 0..7 {
                let deg = step * f64::from(k);
                let c = part(b, &format!("R{}", k + 2));
                let x = b.component(c).unwrap();
                let at = turned(first, center, deg);
                assert!(near(x.position, at), "copy {k}: {:?} {at:?}", x.position);
                let rotation = if turn {
                    part0.rotation + deg
                } else {
                    part0.rotation
                };
                let off = (x.rotation - rotation).rem_euclid(360.0);
                // the file keeps three decimals of a 3D body's angle, so a copy turns by whole thousandths
                assert!(off.min(360.0 - off) < 0.00051, "copy {k}: {}", x.rotation);
                for (p, q) in b.component_parts(c).pads.iter().zip(&pads) {
                    let want = if turn {
                        let own = q.position - part0.position + x.position;
                        turned(own, x.position, x.rotation - part0.rotation)
                    } else {
                        q.position + shift + (at - first)
                    };
                    assert!(near(p.position, want), "copy {k} pad {}", p.name);
                }
            }
        }
    }
}

/// Two parts copied together, the hole first, so that R1 is not the reference point: every copy of R1 still is R1
/// turned about itself (the file refused a pad one grid step off), and the saved board reads back the same.
#[test]
fn a_group_turned_with_the_circle_is_saved_whichever_part_is_the_reference() {
    let (board, file, dir) = sample("group");
    let (r1, hole) = (part(&board, "R1"), part(&board, "MH1"));
    let at = |b: &Board, c: ComponentId| b.component(c).unwrap().position;
    let apart = at(&board, r1) - at(&board, hole);
    let rotation = board.component(r1).unwrap().rotation;
    let pads = board.component_parts(r1).pads;
    for (count, x) in [(5, 13.0), (7, 0.0), (7, 26.0), (9, 39.0)] {
        let center = Point::new(mm(100.0) + mil(x), mm(100.0));
        let first = center + Point::new(mm(20.0) + mil(x), mm(1.0));
        let step = 360.0 / f64::from(count);
        let mut ed = BoardEditor::new(board.clone());
        let clip = ed.copy(&[hole.into(), r1.into()]);
        paste(&mut ed, &clip, first, &circle(count, center, step, true));
        let after = saved(&ed, &file, &dir);
        for b in [&ed.board, &after] {
            for k in 0..count {
                let c = part(b, &format!("R{}", k + 2));
                let want = turned(first + apart, center, step * f64::from(k));
                // the turn of a copy is rounded to 0.001 degrees, which shifts a part beside the reference point
                let off = at(b, c) - want;
                assert!(off.x.abs().max(off.y.abs()) < mm(0.001), "{count}/{k}");
                for (p, q) in b.component_parts(c).pads.iter().zip(&pads) {
                    let own = q.position - at(&board, r1) + at(b, c);
                    let turn = b.component(c).unwrap().rotation - rotation;
                    let own = turned(own, at(b, c), turn);
                    assert_eq!(p.position, own, "{count}/{k} pad {}", p.name);
                }
            }
        }
    }
}

/// A part on the bottom: its copies stay there, and turning them goes the same way as on the top.
#[test]
fn copies_of_a_bottom_part_stay_on_the_bottom() {
    let (board, file, dir) = sample("bottom");
    let r1 = part(&board, "R1");
    let mut ed = BoardEditor::new(board);
    ed.flip_by(&[r1.into()], "Flip");
    let bottom = ed.board.component(r1).unwrap().clone();
    assert_eq!(bottom.side, Side::Bottom);
    let clip = ed.copy(&[r1.into()]);
    let first = bottom.position + Point::new(mil(600.0), mil(300.0));
    let center = first + Point::new(0, mil(250.0));
    paste(&mut ed, &clip, first, &circle(4, center, 90.0, true));
    let after = saved(&ed, &file, &dir);
    for b in [&ed.board, &after] {
        for (k, name) in (0..4).zip(["R2", "R3", "R4", "R5"]) {
            let x = b.component(part(b, name)).unwrap();
            assert_eq!(x.side, Side::Bottom);
            assert_eq!(x.position, turned(first, center, 90.0 * f64::from(k)));
            let rotation = (bottom.rotation + 90.0 * f64::from(k)) % 360.0;
            assert_eq!(x.rotation, rotation, "{name}");
            let bottom_copper = Layer::Copper(b.copper_count() - 1);
            for p in &b.component_parts(x.id).pads {
                assert!(
                    matches!(&p.stack, tr_model::PadStack::Smd { layer, .. } if *layer == bottom_copper)
                );
            }
        }
    }
}

/// Free objects of every kind turn with the circle; a whole circle stays whole, a round pad needs no angle.
#[test]
fn free_objects_turn_with_the_circle() {
    let top = Layer::Copper(0);
    let mut b = BoardBuilder::new(2, mm(1.6));
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let t = b.add_track(top, p(100.0, 0.0), p(150.0, 0.0), mil(8.0), None);
    let v = b.add_via_span(p(120.0, 10.0), mil(20.0), mil(10.0), 0, 1, None);
    let whole = b.add_arc(top, p(100.0, 0.0), mil(20.0), 0.0, 360.0, mil(5.0), None);
    let part = b.add_arc(top, p(100.0, 0.0), mil(30.0), 0.0, 90.0, mil(5.0), None);
    let square = PadShape::rect(mil(30.0), mil(60.0));
    let round = PadShape::round(mil(30.0));
    let s = b.add_smd_pad(None, "1", p(130.0, 0.0), top, square, None);
    let r = b.add_smd_pad(None, "2", p(140.0, 0.0), top, round, None);
    let f = b.add_fill(top, p(100.0, 20.0), p(110.0, 50.0), 0.0, None);
    let x = b.add_text(Layer::Overlay(Side::Top), p(100.0, 60.0), mil(40.0), "A");
    let mut ed = BoardEditor::new(b.build());
    let ids = [
        t.into(),
        v.into(),
        whole.into(),
        part.into(),
        s.into(),
        r.into(),
        f.into(),
        x.into(),
    ];
    let clip = ed.copy(&ids);
    assert_eq!(clip.anchor, Some(p(100.0, 0.0)));
    let a = PasteArray {
        pad_step: 2,
        ..circle(2, Point::ORIGIN, 90.0, true)
    };
    let done = paste(&mut ed, &clip, p(100.0, 0.0), &a);
    // the second copy
    let new = &done.objects[8..];
    let b = &ed.board;
    let t = b.track(tr_model::TrackId(new[0].0)).unwrap();
    assert_eq!((t.start, t.end), (p(0.0, 100.0), p(0.0, 150.0)));
    let arcs: Vec<_> = new[1..3]
        .iter()
        .map(|i| b.arcs().get(tr_model::ArcId(i.0)).unwrap())
        .map(|a| (a.center, a.start_angle, a.end_angle))
        .collect();
    assert_eq!(
        arcs,
        [(p(0.0, 100.0), 0.0, 360.0), (p(0.0, 100.0), 90.0, 180.0)]
    );
    let v = b.via(tr_model::ViaId(new[3].0)).unwrap();
    assert_eq!(v.position, p(-10.0, 120.0));
    let pads: Vec<_> = new[4..6]
        .iter()
        .map(|i| b.pad(tr_model::PadId(i.0)).unwrap())
        .map(|x| (x.name.as_str(), x.position, x.rotation))
        .collect();
    assert_eq!(
        pads,
        [("5", p(0.0, 130.0), 90.0), ("6", p(0.0, 140.0), 0.0)]
    );
    let x = b.texts().get(tr_model::TextId(new[6].0)).unwrap();
    assert_eq!((x.position, x.rotation), (p(-60.0, 100.0), 90.0));
    let f = b.fills().get(tr_model::FillId(new[7].0)).unwrap();
    let middle = |f: &tr_model::Fill| {
        Point::new(
            (f.corner1.x + f.corner2.x) / 2,
            (f.corner1.y + f.corner2.y) / 2,
        )
    };
    assert_eq!((middle(f), f.rotation), (p(-35.0, 105.0), 90.0));
    assert_eq!(f.corner2.x - f.corner1.x, mil(10.0), "the size stays");
}

/// Pads of a footprint count on from the copied number; a pad that was cut gives its own number to the first copy.
#[test]
fn pad_numbers_count_on() {
    let names = |left: &[&str], copied: &[&str], count: u32, pad_step: u32| {
        let shape = || PadShape::rect(mil(30.0), mil(60.0));
        let add = |names: &[&str]| {
            let mut b = BoardBuilder::new(2, mm(1.6));
            let ids: Vec<tr_model::ObjectId> = names
                .iter()
                .map(|n| {
                    b.add_smd_pad(None, n, Point::ORIGIN, Layer::Copper(0), shape(), None)
                        .into()
                })
                .collect();
            (BoardEditor::new(b.build()), ids)
        };
        let (from, ids) = add(copied);
        let clip = from.copy(&ids);
        let (mut ed, _) = add(left);
        let a = PasteArray {
            pad_step,
            ..line(count, mil(50.0), 0)
        };
        let listed: Vec<String> = a
            .names(&ed.board, &clip, false)
            .into_iter()
            .flat_map(|x| x.1)
            .collect();
        let done = paste(&mut ed, &clip, Point::ORIGIN, &a);
        let got: Vec<String> = done
            .objects
            .iter()
            .map(|i| ed.board.pad(tr_model::PadId(i.0)).unwrap().name.clone())
            .collect();
        assert_eq!(got, listed);
        got.join(" ")
    };
    assert_eq!(names(&["1"], &["1"], 4, 1), "2 3 4 5");
    assert_eq!(names(&[], &["1"], 4, 1), "1 2 3 4");
    assert_eq!(names(&["1", "2"], &["1", "2"], 3, 2), "3 4 5 6 7 8");
    assert_eq!(names(&["A1", "A9"], &["A1"], 3, 1), "A2 A3 A4");
    assert_eq!(names(&["A1", "A3"], &["A1"], 3, 1), "A4 A5 A6");
    assert_eq!(names(&["1"], &["1"], 3, 0), "1 1 1");
    assert_eq!(names(&["GND"], &["GND"], 2, 1), "GND GND");
    // the largest number there is ends the counting, not the program
    let last = u64::MAX.to_string();
    assert_eq!(names(&[&last], &[&last], 1, 1), last);
}

#[test]
fn designators_take_the_next_free_number_at_the_step() {
    let mut b = BoardBuilder::new(2, mm(1.6));
    for d in ["R1", "R2", "R7"] {
        b.add_component(d, "0603", Point::ORIGIN, 0.0, Side::Top);
    }
    let mut ed = BoardEditor::new(b.build());
    let clip = ed.copy(&[part(&ed.board, "R1").into(), part(&ed.board, "R2").into()]);
    let a = PasteArray {
        designator_step: 2,
        ..line(3, mil(100.0), 0)
    };
    let names = |ed: &BoardEditor, done: &Pasted| {
        let of = |i: &tr_model::ObjectId| ed.board.component(ComponentId(i.0)).unwrap();
        let all: Vec<_> = done
            .objects
            .iter()
            .map(|i| of(i).designator.clone())
            .collect();
        all.join(" ")
    };
    let done = paste(&mut ed, &clip, Point::ORIGIN, &a);
    assert_eq!(names(&ed, &done), "R3 R4 R5 R6 R9 R8");
    // Duplicate designator keeps them all
    let same = PasteOptions {
        duplicate_designator: true,
        ..PasteOptions::default()
    };
    let done = ed.paste_array(
        &clip,
        Point::ORIGIN,
        &a,
        "Paste",
        same,
        |_, _| {},
        |_, _| {},
    );
    assert_eq!(names(&ed, &done), "R1 R2 R1 R2 R1 R2");
}
