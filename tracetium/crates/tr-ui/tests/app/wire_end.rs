//! QUEUE Q-477: when Place › Wire ends the wire being placed and when it ends itself, as measured in RefEDA – driven
//! through real pointer and key events on Child.SchDoc of the sample project.
use egui::{Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

const SHEET: &str = "Child.SchDoc";

fn harness(tag: &str, tool: Tool) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-wireend-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(SHEET);
    app.tool = Some(tool);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn press(
    h: &mut Harness<'static, TracetiumApp>,
    x: f64,
    y: f64,
    button: PointerButton,
    times: u32,
) {
    let view = h.state().project.as_ref().unwrap().views[SHEET];
    let pos = view.to_screen(p(x, y));
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for _ in 0..times {
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.step();
    }
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    press(h, x, y, PointerButton::Primary, 1);
}

fn esc(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press_modifiers(Modifiers::NONE, Key::Escape);
    h.run();
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// All lines of `kind` on the sheet.
fn lines(h: &Harness<'static, TracetiumApp>, kind: SchKind) -> Vec<Vec<Point>> {
    let sheets = &h.state().project.as_ref().unwrap().sheets;
    let sheet = &sheets[SHEET].as_ref().unwrap().sheet;
    sheet.of_kind(kind).map(|o| o.points.clone()).collect()
}

/// Vertices of the line being placed; `None` = the command has ended.
fn drawn(h: &Harness<'static, TracetiumApp>) -> Option<usize> {
    match &h.state().tool {
        Some(Tool::Wire(pts) | Tool::Bus(pts)) => Some(pts.len()),
        _ => None,
    }
}

/// R1 pin 2 ends at (3000, 2600), a wire runs (3000, 2600) (3000, 2000) (5000, 2000) mil, R1 pin 1 at (3000, 3400).
#[test]
fn a_click_that_connects_ends_the_wire_and_the_command_goes_on() {
    let mut h = harness("connect", Tool::Wire(Vec::new()));
    let before = lines(&h, SchKind::Wire).len();
    // a pin end, the middle of a wire, a port (where the wire of the port ends, too, drawn thinner)
    for (n, (from, to)) in [
        ((4000.0, 3000.0), (3000.0, 3400.0)),
        ((4000.0, 1500.0), (4000.0, 2000.0)),
        ((5000.0, 1500.0), (5000.0, 2000.0)),
    ]
    .into_iter()
    .enumerate()
    {
        click(&mut h, from.0, from.1);
        assert_eq!(drawn(&h), Some(1), "the next wire starts at once");
        click(&mut h, to.0, to.1);
        assert_eq!(drawn(&h), Some(0), "to {to:?}: ended, command on");
        let wires = lines(&h, SchKind::Wire);
        assert_eq!(wires.len(), before + n + 1);
        let last = wires.last().unwrap();
        assert_eq!(last.first(), Some(&p(from.0, from.1)));
        assert_eq!(last.last(), Some(&p(to.0, to.1)));
        // both shown segments are placed
        assert_eq!(last.len(), if from.0 == to.0 { 2 } else { 3 });
    }
    // a wire that goes on from the end of the last one becomes part of it
    click(&mut h, 5000.0, 1500.0);
    click(&mut h, 5500.0, 1500.0);
    esc(&mut h);
    let wires = lines(&h, SchKind::Wire);
    assert_eq!(wires.len(), before + 3);
    let points = [(5500.0, 1500.0), (5000.0, 1500.0), (5000.0, 2000.0)];
    let want: Vec<Point> = points.iter().map(|c| p(c.0, c.1)).collect();
    assert_eq!(wires.last(), Some(&want));
    esc(&mut h);
    assert_eq!(drawn(&h), None, "no wire being placed: the command ends");
}

#[test]
fn a_wire_that_starts_on_a_pin_goes_on_into_the_empty_sheet() {
    let mut h = harness("start", Tool::Wire(Vec::new()));
    click(&mut h, 3000.0, 3400.0);
    assert_eq!(drawn(&h), Some(1));
    // the same place again adds nothing and ends nothing
    click(&mut h, 3000.0, 3400.0);
    assert_eq!(drawn(&h), Some(1));
    click(&mut h, 6000.0, 3400.0);
    assert_eq!(drawn(&h), Some(2));
    // the body of the pin (its end is at 3400) is no connection: R1 pin 1 runs from 3200 to 3400
    click(&mut h, 3000.0, 3300.0);
    assert!(drawn(&h) > Some(2), "{:?}", drawn(&h));
}

/// Of the two shown segments a click into the empty sheet fixes the first one, the second one goes on with the cursor.
#[test]
fn a_click_into_the_empty_sheet_fixes_one_segment() {
    for (tag, tool, kind) in [
        ("seg-wire", Tool::Wire(Vec::new()), SchKind::Wire),
        ("seg-bus", Tool::Bus(Vec::new()), SchKind::Bus),
    ] {
        let mut h = harness(tag, tool);
        click(&mut h, 6000.0, 1000.0);
        click(&mut h, 6500.0, 1500.0);
        assert_eq!(drawn(&h), Some(2));
        click(&mut h, 7000.0, 1200.0);
        assert_eq!(drawn(&h), Some(3));
        // the second click at one place fixes the second segment
        click(&mut h, 7000.0, 1200.0);
        assert_eq!(drawn(&h), Some(4));
        esc(&mut h);
        let want = [
            (6000.0, 1000.0),
            (6500.0, 1000.0),
            (7000.0, 1000.0),
            (7000.0, 1200.0),
        ];
        let want: Vec<Point> = want.iter().map(|c| p(c.0, c.1)).collect();
        assert_eq!(lines(&h, kind).last(), Some(&want));
    }
}

#[test]
fn right_click_and_esc_end_the_wire_first_and_the_command_next() {
    for right in [true, false] {
        let mut h = harness(if right { "right" } else { "esc" }, Tool::Wire(Vec::new()));
        let end = |h: &mut Harness<'static, TracetiumApp>| {
            if right {
                press(h, 7000.0, 1500.0, PointerButton::Secondary, 1);
            } else {
                esc(h);
            }
        };
        let before = lines(&h, SchKind::Wire).len();
        click(&mut h, 6000.0, 1000.0);
        click(&mut h, 6500.0, 1000.0);
        end(&mut h);
        assert_eq!(drawn(&h), Some(0), "the wire ended, the command goes on");
        let wires = lines(&h, SchKind::Wire);
        assert_eq!(wires.len(), before + 1);
        assert_eq!(
            wires.last().unwrap(),
            &vec![p(6000.0, 1000.0), p(6500.0, 1000.0)],
            "to the last fixed point, the segment on the cursor is gone"
        );
        // only the start point is fixed: nothing is placed, the command goes on
        click(&mut h, 7000.0, 1000.0);
        end(&mut h);
        assert_eq!(drawn(&h), Some(0));
        assert_eq!(lines(&h, SchKind::Wire).len(), before + 1);
        end(&mut h);
        assert_eq!(drawn(&h), None);
    }
}

#[test]
fn a_double_click_ends_a_wire_only_where_it_connects() {
    let mut h = harness("double", Tool::Wire(Vec::new()));
    let before = lines(&h, SchKind::Wire).len();
    click(&mut h, 6000.0, 1000.0);
    press(&mut h, 6500.0, 1000.0, PointerButton::Primary, 2);
    assert_eq!(drawn(&h), Some(2), "into the empty sheet: the wire goes on");
    // on a wire the first click ends it; the second one starts no new wire there
    press(&mut h, 4000.0, 2000.0, PointerButton::Primary, 2);
    assert_eq!(drawn(&h), Some(0));
    assert_eq!(lines(&h, SchKind::Wire).len(), before + 1);
}

#[test]
fn a_bus_ends_on_another_bus_with_a_double_click_and_with_esc() {
    let mut h = harness("bus", Tool::Bus(Vec::new()));
    click(&mut h, 6000.0, 1000.0);
    press(&mut h, 6500.0, 1000.0, PointerButton::Primary, 2);
    assert_eq!(drawn(&h), Some(0));
    // a wire does not end it
    click(&mut h, 4000.0, 1500.0);
    click(&mut h, 4000.0, 2000.0);
    assert_eq!(drawn(&h), Some(2));
    // the middle of the first bus does, the command goes on
    click(&mut h, 6200.0, 1000.0);
    assert_eq!(drawn(&h), Some(0));
    let buses = lines(&h, SchKind::Bus);
    assert_eq!(buses.len(), 2);
    assert_eq!(buses[1].last(), Some(&p(6200.0, 1000.0)));
    click(&mut h, 7000.0, 1500.0);
    esc(&mut h);
    assert_eq!(drawn(&h), Some(0), "the start point is given up");
    esc(&mut h);
    assert_eq!(drawn(&h), None);
}

/// A damaged sheet with a wire longer than the range of a coordinate: a click on it ends the wire like on any other.
#[test]
fn a_wire_ends_on_a_line_longer_than_the_range() {
    let mut h = harness("far", Tool::Wire(Vec::new()));
    let far = 360_000_000_000 * mil(10.0);
    let y = mil(1500.0);
    let project = h.state_mut().project.as_mut().unwrap();
    let editor = project.sheets.get_mut(SHEET).unwrap().as_mut().unwrap();
    editor.add(
        tr_io_refeda::schdoc::new::wire(&[Point::new(-far, y), Point::new(far, y)]),
        "far",
    );
    h.run();
    let before = lines(&h, SchKind::Wire).len();
    click(&mut h, 6000.0, 1000.0);
    assert_eq!(drawn(&h), Some(1));
    click(&mut h, 6000.0, 1500.0);
    assert_eq!(drawn(&h), Some(0));
    let wires = lines(&h, SchKind::Wire);
    assert_eq!(wires.len(), before + 1);
    assert!(wires.contains(&vec![p(6000.0, 1000.0), p(6000.0, 1500.0)]));
}
