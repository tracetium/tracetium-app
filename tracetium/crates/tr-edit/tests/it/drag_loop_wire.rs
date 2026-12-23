//! Dragging a part keeps a T into a pin-to-pin wire (synthetic geometry for the corpus case in
//! a local reference test): a wire leaves pin 1, turns, passes a junction vertex where the wire of pin 2 ends, and
//! comes back to pin 3 of the same part. Both its ends follow the part; the old rubber band moved the whole wire
//! rigidly, the junction vertex left the junction and pin 2's wire, and pin 2 split off the net.
use std::collections::BTreeSet;
use tr_edit::{stretch_orthogonal, SheetEditor};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn obj(id: u32, kind: SchKind, at: Point) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    o.location = at;
    o
}

fn on(pts: &[Point], q: Point) -> bool {
    pts.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        (b.x - a.x) as i128 * (q.y - a.y) as i128 == (b.y - a.y) as i128 * (q.x - a.x) as i128
            && q.x >= a.x.min(b.x)
            && q.x <= a.x.max(b.x)
            && q.y >= a.y.min(b.y)
            && q.y <= a.y.max(b.y)
    })
}

/// Part 0 with pins 1..=3 (ends at x 200, y 100 / 200 / 300 mil); wire 4: pin 1 → (400,100) → junction vertex
/// (400,200) → (400,300) → pin 3; wire 5: junction → pin 2; junction 6 at (400,200).
fn sheet() -> Sheet {
    let mut objects = vec![obj(0, SchKind::Component, Point::mil(100.0, 100.0))];
    for (k, y) in [(1, 100.0), (2, 200.0), (3, 300.0)] {
        let mut pin = obj(k, SchKind::Pin, Point::mil(100.0, y));
        pin.owner = Some(SchId(0));
        pin.pin_length = mil(100.0);
        objects.push(pin);
    }
    let mut w = obj(4, SchKind::Wire, Point::ORIGIN);
    w.points = vec![
        Point::mil(200.0, 100.0),
        Point::mil(400.0, 100.0),
        Point::mil(400.0, 200.0),
        Point::mil(400.0, 300.0),
        Point::mil(200.0, 300.0),
    ];
    objects.push(w);
    let mut w = obj(5, SchKind::Wire, Point::ORIGIN);
    w.points = vec![Point::mil(400.0, 200.0), Point::mil(200.0, 200.0)];
    objects.push(w);
    objects.push(obj(6, SchKind::Junction, Point::mil(400.0, 200.0)));
    Sheet {
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

#[test]
fn part_drag_keeps_the_branch_into_a_pin_to_pin_wire() {
    for delta in [
        Point::mil(500.0, 0.0),
        Point::mil(500.0, 300.0),
        Point::mil(-300.0, 0.0),
    ] {
        let mut e = SheetEditor::new(sheet());
        e.drag_begin(&[SchId(0)], "Move");
        e.drag_to(delta);
        e.drag_end();
        let s = &e.sheet;
        let (loop_w, branch) = (&s.objects[4].points, &s.objects[5].points);
        let j = Point::mil(400.0, 200.0);
        assert_eq!(s.objects[6].location, j, "the junction stays");
        assert_eq!(branch[0], j, "{delta:?}: {branch:?}");
        assert!(
            on(loop_w, j),
            "{delta:?}: loop wire left the junction: {loop_w:?}"
        );
        for k in [1usize, 3] {
            let pe = s.objects[k].pin_end();
            assert!(
                on(loop_w, pe),
                "{delta:?}: pin {k} off the loop wire: {loop_w:?}"
            );
        }
        assert_eq!(branch.last(), Some(&s.objects[2].pin_end()), "{delta:?}");
    }
}

#[test]
fn both_ends_moving_without_held_vertices_still_moves_the_wire_rigidly() {
    let w = [
        Point::mil(0.0, 0.0),
        Point::mil(200.0, 0.0),
        Point::mil(200.0, 200.0),
        Point::mil(0.0, 200.0),
    ];
    let d = Point::mil(300.0, 100.0);
    let out = stretch_orthogonal(&w, &[0, 3], d, mil(100.0), &BTreeSet::new());
    assert_eq!(out, w.iter().map(|p| *p + d).collect::<Vec<_>>());
    // a held corner stays put
    let held: BTreeSet<(i64, i64)> = [(mil(200.0), 0)].into_iter().collect();
    let out = stretch_orthogonal(&w, &[0, 3], d, mil(100.0), &held);
    assert!(on(&out, Point::mil(200.0, 0.0)), "{out:?}");
    assert_eq!(out[0], w[0] + d);
    assert_eq!(*out.last().unwrap(), w[3] + d);
}
