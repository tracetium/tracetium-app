//! Moving, dragging and undoing wires keeps the junction dots right: after every step the dots the editor placed by
//! itself sit exactly on the points where at least three connections meet with something ending there (no needed
//! dot missing, no extra dot), a dot the user placed is never removed, and undo restores the sheet exactly.
//! Generated wire networks on a small grid, so T joints, corners and crossings are frequent.
use tr_edit::junctions::{auto_junction_points, is_manual};
use tr_edit::SheetEditor;
use tr_io_refeda::schdoc::new;
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

/// Small deterministic generator (no extra crates; the same cases on every run).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// A grid coordinate 0..=8 in steps of 100 mil.
    fn grid(&mut self) -> f64 {
        (self.below(9) * 100) as f64
    }
}

fn empty() -> Sheet {
    Sheet {
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet)],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// An orthogonal wire with one or two segments on the grid.
fn random_wire(r: &mut Rng) -> Vec<Point> {
    let (ax, ay) = (r.grid(), r.grid());
    let horizontal_first = r.below(2) == 0;
    let (bx, by) = if horizontal_first {
        (r.grid(), ay)
    } else {
        (ax, r.grid())
    };
    let mut pts = vec![(ax, ay)];
    if (bx, by) != (ax, ay) {
        pts.push((bx, by));
    }
    if r.below(2) == 0 {
        let (cx, cy) = if horizontal_first {
            (bx, r.grid())
        } else {
            (r.grid(), by)
        };
        if (cx, cy) != *pts.last().unwrap() {
            pts.push((cx, cy));
        }
    }
    if pts.len() < 2 {
        pts.push((ax + 100.0, ay));
    }
    pts.into_iter().map(|(x, y)| Point::mil(x, y)).collect()
}

fn auto_dots(ed: &SheetEditor) -> Vec<Point> {
    let mut v: Vec<Point> = ed
        .sheet
        .live()
        .filter(|o| o.kind == SchKind::Junction && !is_manual(o))
        .map(|o| o.location)
        .collect();
    v.sort_by_key(|p| (p.x, p.y));
    v
}

fn manual_dots(ed: &SheetEditor) -> Vec<Point> {
    let mut v: Vec<Point> = ed
        .sheet
        .live()
        .filter(|o| is_manual(o))
        .map(|o| o.location)
        .collect();
    v.sort_by_key(|p| (p.x, p.y));
    v
}

/// The live objects as text (every field), for an exact before / after comparison.
fn snapshot(ed: &SheetEditor) -> Vec<String> {
    ed.sheet.live().map(|o| format!("{o:?}")).collect()
}

fn check(ed: &SheetEditor, manual: &[Point], case: u64, step: usize, what: &str) {
    let want = auto_junction_points(&ed.sheet);
    let have = auto_dots(ed);
    assert_eq!(
        have, want,
        "case {case} step {step} ({what}): junction dots differ from the points that need one"
    );
    assert_eq!(
        manual_dots(ed),
        manual,
        "case {case} step {step} ({what}): a dot the user placed changed"
    );
}

#[test]
fn moves_drags_and_undo_keep_exactly_the_needed_junctions() {
    let mut dots_seen = 0usize;
    for case in 0..60u64 {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15 ^ (case * 7919));
        let mut ed = SheetEditor::new(empty());
        ed.break_wires = case % 3 == 0;
        // one dot the user placed, away from the generated area: never touched
        let manual = vec![Point::mil(5000.0, 5000.0)];
        ed.add(new::junction(manual[0]), "Place Junction");
        for _ in 0..(4 + r.below(5)) {
            ed.add(new::wire(&random_wire(&mut r)), "Place Wire");
        }
        check(&ed, &manual, case, 0, "placed");
        dots_seen += auto_dots(&ed).len();
        for step in 1..=12usize {
            let live: Vec<SchId> = ed
                .sheet
                .live()
                .filter(|o| o.kind == SchKind::Wire)
                .map(|o| o.id)
                .collect();
            if live.is_empty() {
                break;
            }
            let pick = live[r.below(live.len() as u64) as usize];
            let delta = Point::mil(
                (r.below(5) as f64 - 2.0) * 100.0,
                (r.below(5) as f64 - 2.0) * 100.0,
            );
            let before = snapshot(&ed);
            let depth = ed.undo_depth();
            let what = match r.below(3) {
                0 => {
                    ed.move_by(&[pick], delta, "Move");
                    "move"
                }
                1 => {
                    ed.drag_begin(&[pick], "Drag");
                    ed.drag_to(Point::mil(100.0, 0.0));
                    ed.drag_to(delta);
                    ed.drag_end();
                    "drag"
                }
                _ => {
                    let w = random_wire(&mut r);
                    ed.add(new::wire(&w), "Place Wire");
                    "place"
                }
            };
            check(&ed, &manual, case, step, what);
            dots_seen += auto_dots(&ed).len();
            // every second step is undone: the sheet is exactly as before, dots included
            if step % 2 == 0 && ed.undo_depth() > depth {
                assert!(ed.undo(), "case {case} step {step}: undo");
                assert_eq!(
                    snapshot(&ed),
                    before,
                    "case {case} step {step} ({what}): undo did not restore the sheet"
                );
                check(&ed, &manual, case, step, "undo");
                assert!(ed.redo(), "case {case} step {step}: redo");
                check(&ed, &manual, case, step, "redo");
            }
        }
    }
    // the generated networks really contain T joints (the property is not checked on empty sets only)
    assert!(
        dots_seen > 100,
        "only {dots_seen} junction dots in all cases"
    );
}
