//! QUEUE Q-477: what placing a wire or a bus does to the lines it is joined to (measured in RefEDA), in one undo step
//! and without changing what is connected.
use tr_edit::SheetEditor;
use tr_io_refeda::schdoc::new;
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn p(x: f64, y: f64) -> Point {
    Point::mil(x, y)
}

fn editor(file_name: &str, objects: Vec<SchObject>) -> SheetEditor {
    let mut all = vec![SchObject::new(SchId(0), SchKind::Sheet)];
    for mut o in objects {
        o.id = SchId(all.len() as u32);
        all.push(o);
    }
    SheetEditor::new(Sheet {
        file_name: file_name.into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: all,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    })
}

fn lines(ed: &SheetEditor, kind: SchKind) -> Vec<Vec<Point>> {
    ed.sheet.of_kind(kind).map(|o| o.points.clone()).collect()
}

fn state(s: &Sheet) -> Vec<String> {
    s.objects.iter().map(|o| format!("{o:?}")).collect()
}

/// Place `new`, check that one undo brings the old sheet back and one redo the new one.
fn place(ed: &mut SheetEditor, new: SchObject) -> SchId {
    let old = state(&ed.sheet);
    let id = ed.place_line(new, "Place Wire");
    let now = state(&ed.sheet);
    ed.undo();
    assert_eq!(state(&ed.sheet), old, "one undo");
    ed.redo();
    assert_eq!(state(&ed.sheet), now, "one redo");
    id
}

#[test]
fn two_wires_that_meet_with_their_ends_become_the_older_one() {
    let (a, b, c) = (p(1000.0, 1000.0), p(2000.0, 1000.0), p(2000.0, 2000.0));
    // every direction of both wires
    for old in [[a, b], [b, a]] {
        for fresh in [[b, c], [c, b]] {
            let label = new::net_label(p(1500.0, 1000.0), "SIG");
            let erc = new::no_erc(b);
            let mut ed = editor("t.SchDoc", vec![new::wire(&old), label, erc]);
            let uid = ed.sheet.objects[1]
                .props
                .get("UniqueID")
                .map(str::to_string);
            let id = place(&mut ed, new::wire(&fresh));
            assert_eq!(id, SchId(1));
            let mut line = vec![a, b, c];
            if old[0] == b {
                line.reverse();
            }
            assert_eq!(lines(&ed, SchKind::Wire), vec![line]);
            assert_eq!(ed.sheet.objects[1].props.get("UniqueID"), uid.as_deref());
            assert_eq!(ed.sheet.objects[2].location, p(1500.0, 1000.0));
            assert_eq!(ed.sheet.objects[3].location, b);
        }
    }
}

#[test]
fn a_wire_between_two_wires_joins_all_three_and_a_loop_closes_once() {
    let (a, b, c, d) = (
        p(1000.0, 1000.0),
        p(2000.0, 1000.0),
        p(2000.0, 2000.0),
        p(1000.0, 2000.0),
    );
    let mut ed = editor("t.SchDoc", vec![new::wire(&[a, b]), new::wire(&[c, d])]);
    assert_eq!(place(&mut ed, new::wire(&[c, b])), SchId(1));
    assert_eq!(lines(&ed, SchKind::Wire), vec![vec![a, b, c, d]]);
    // the same wire at both ends
    place(&mut ed, new::wire(&[d, a]));
    let loops = lines(&ed, SchKind::Wire);
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].len(), 5);
    assert_eq!(loops[0].first(), loops[0].last());
    // straight on: the joint is no vertex
    let mut ed = editor("t.SchDoc", vec![new::wire(&[a, b])]);
    place(&mut ed, new::wire(&[b, p(3000.0, 1000.0)]));
    assert_eq!(lines(&ed, SchKind::Wire), vec![vec![a, p(3000.0, 1000.0)]]);
}

#[test]
fn a_wire_joined_in_its_middle_gets_a_vertex_there() {
    let (a, b) = (p(1000.0, 1000.0), p(3000.0, 1000.0));
    let (t, top) = (p(2000.0, 1000.0), p(2000.0, 2000.0));
    for (kind, make) in [
        (SchKind::Wire, new::wire as fn(&[Point]) -> SchObject),
        (SchKind::Bus, new::bus),
    ] {
        let mut ed = editor("t.SchDoc", vec![make(&[a, b])]);
        place(&mut ed, make(&[top, t]));
        assert_eq!(lines(&ed, kind), vec![vec![a, t, b], vec![top, t]]);
        // the dot at the joint: a record for wires, only drawn for buses
        let stored = ed.sheet.of_kind(SchKind::Junction).map(|o| o.location);
        let drawn = tr_model::line_dots::line_dots(&ed.sheet);
        let dots: Vec<Point> = stored.chain(drawn.iter().map(|d| d.0)).collect();
        assert_eq!(dots, vec![t]);
        assert_eq!(drawn.len(), usize::from(kind == SchKind::Bus));
    }
    // its own earlier segment
    let mut ed = editor("t.SchDoc", Vec::new());
    place(
        &mut ed,
        new::wire(&[a, b, p(3000.0, 2000.0), top, t, p(2000.0, 500.0)]),
    );
    assert_eq!(lines(&ed, SchKind::Wire)[0][..3], [a, t, b]);
}

#[test]
fn what_stays_apart() {
    let (a, b, c) = (p(1000.0, 1000.0), p(2000.0, 1000.0), p(2000.0, 2000.0));
    let count = |ed: &SheetEditor, k| lines(ed, k).len();
    // two buses (measured), wires of another look, a locked wire
    let mut ed = editor("t.SchDoc", vec![new::bus(&[a, b])]);
    place(&mut ed, new::bus(&[b, c]));
    assert_eq!(count(&ed, SchKind::Bus), 2);
    let mut wide = new::wire(&[a, b]);
    wide.line_width = 3;
    let mut locked = new::wire(&[a, b]);
    locked.locked = true;
    for old in [wide, locked] {
        let mut ed = editor("t.SchDoc", vec![old]);
        place(&mut ed, new::wire(&[b, c]));
        assert_eq!(count(&ed, SchKind::Wire), 2);
    }
    // three wires at one point keep their junction
    let mut ed = editor(
        "t.SchDoc",
        vec![new::wire(&[a, b]), new::wire(&[b, p(3000.0, 1000.0)])],
    );
    place(&mut ed, new::wire(&[c, b]));
    assert_eq!(count(&ed, SchKind::Wire), 3);
    assert_eq!(ed.sheet.of_kind(SchKind::Junction).count(), 1);
    // KiCad keeps one wire per segment
    let mut ed = editor("t.kicad_sch", vec![new::wire(&[a, b])]);
    place(&mut ed, new::wire(&[b, c]));
    assert_eq!(count(&ed, SchKind::Wire), 2);
}

/// 3000 random sheets: the nets (labels, power ports, ports, No ERC) are the same as with the line only added.
#[test]
fn placing_a_line_connects_the_same_as_adding_it() {
    let mut seed = 0x9e37_79b9_u64;
    let mut rnd = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let nets = |s: &Sheet| {
        let sheets = [tr_conn::SheetIn {
            doc: "t.SchDoc",
            sheet: s,
        }];
        let list = tr_conn::compile(&sheets, &tr_conn::Options::default());
        let mut v: Vec<String> = Vec::new();
        for n in list.nets {
            let mut on = n.identifiers;
            on.sort();
            v.push(format!("{} {on:?} {}", n.name, n.no_erc));
        }
        v.sort();
        v
    };
    let mut joined = 0;
    for _ in 0..3000 {
        let at = |r: &mut dyn FnMut(u64) -> u64| p(100.0 * r(6) as f64, 100.0 * r(6) as f64);
        let line = |r: &mut dyn FnMut(u64) -> u64| {
            let mut v = vec![at(r)];
            for k in 0..1 + r(3) {
                let l = v[v.len() - 1];
                let q = at(r);
                let q = if k % 2 == 0 {
                    Point::new(q.x, l.y)
                } else {
                    Point::new(l.x, q.y)
                };
                if q != l {
                    v.push(q);
                }
            }
            v
        };
        let mut objects = Vec::new();
        for _ in 0..4 {
            let v = line(&mut rnd);
            if v.len() > 1 {
                objects.push(new::wire(&v));
            }
        }
        let fresh = line(&mut rnd);
        if fresh.len() < 2 {
            continue;
        }
        for k in 0..6 {
            let q = at(&mut rnd);
            objects.push(match k {
                0 => new::power_port(q, "VCC", 0, 0),
                1 => new::port(q, "PA"),
                2 => new::no_erc(q),
                _ => new::net_label(q, &format!("N{k}")),
            });
        }
        let mut plain = editor("t.SchDoc", objects.clone());
        plain.add(new::wire(&fresh), "Place Wire");
        let mut ed = editor("t.SchDoc", objects);
        place(&mut ed, new::wire(&fresh));
        joined += usize::from(lines(&ed, SchKind::Wire).len() < lines(&plain, SchKind::Wire).len());
        assert_eq!(
            nets(&ed.sheet),
            nets(&plain.sheet),
            "{:?}",
            ed.sheet.objects
        );
    }
    assert!(joined > 100, "only {joined} sheets joined wires");
}
