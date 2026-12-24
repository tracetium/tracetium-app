//! Q-395: Edit › Origin › Set / Reset on a board – one click, one undo step each, the coordinates of the status bar and
//! of the Guide Manager count from the new origin, and the saved file keeps it.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::mm;
use tr_model::Point;
use tr_ui::{Tool, TracetiumApp};

use super::board_guides::retype;

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-board-origin-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn screen(h: &Harness<'static, TracetiumApp>, p: Point) -> egui::Pos2 {
    let views = &h.state().project.as_ref().unwrap().views;
    views.get(DOC).unwrap().to_screen(p)
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    for label in ["Edit", "Origin ⏵", item] {
        h.get_by_label(label).click();
        h.run();
    }
}

fn origin(h: &Harness<'static, TracetiumApp>) -> Point {
    let p = h.state().project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board().origin()
}

#[test]
fn set_takes_one_click_and_the_coordinates_count_from_it() {
    let mut h = harness("set");
    let (at, other) = (Point::mm(5.0, 7.0), Point::mm(17.0, 14.0));
    let (pos, other_pos) = (screen(&h, at), screen(&h, other));
    menu(&mut h, "Set");
    assert!(matches!(h.state().tool, Some(Tool::BoardOrigin)));
    click(&mut h, pos);
    assert!(h.state().tool.is_none(), "one click ends the command");
    let o = origin(&h);
    // the 0.1 mm snap grid, on the 1e-4 mil grid of the file
    assert!(
        (o.x - at.x).abs() < 254 && (o.y - at.y).abs() < 254,
        "{o:?}"
    );
    assert_eq!((o.x % 254, o.y % 254), (0, 0));
    let line = h.state().messages.last().unwrap().to_string();
    assert!(
        line.starts_with("Set Origin: coordinates count from this point, (5"),
        "{line}"
    );
    h.hover_at(other_pos);
    h.run();
    h.get_by_label("X:12.000mm Y:7.000mm");

    // one undo step
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Set Origin  Ctrl+Z").click();
    h.run();
    assert_eq!(origin(&h), Point::ORIGIN);
    h.hover_at(other_pos);
    h.run();
    h.get_by_label("X:17.000mm Y:14.000mm");
}

#[test]
fn escape_cancels_and_reset_goes_back() {
    let mut h = harness("reset");
    menu(&mut h, "Set");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none());
    assert_eq!(origin(&h), Point::ORIGIN);

    menu(&mut h, "Set");
    let pos = screen(&h, Point::mm(10.0, 10.0));
    click(&mut h, pos);
    assert_ne!(origin(&h), Point::ORIGIN);
    menu(&mut h, "Reset");
    assert_eq!(origin(&h), Point::ORIGIN);
    assert_eq!(
        h.state().messages.last().unwrap().to_string(),
        "Reset Origin: coordinates count from the absolute origin again"
    );
}

#[test]
fn a_guide_is_shown_and_typed_from_the_origin() {
    let mut h = harness("guide");
    let app = h.state_mut();
    let ed = app.project.as_mut().unwrap().board_editor(DOC).unwrap();
    ed.edit_with("Test", |b| {
        b.origin(Point::mil(1000.0, 500.0));
        let kind = tr_model::GuideKind::Vertical;
        b.set_guides(vec![tr_model::SnapGuide::new(
            kind,
            Point::mil(1500.0, 0.0),
        )]);
    });
    h.run();
    let guide_x = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        p.boards[DOC].as_ref().unwrap().board().guides()[0].at.x
    };
    // the Guide Manager: 500 mil from the origin, 25.4 mm from the absolute one
    retype(&mut h, "GUIDE MANAGER", "12.7mm", "2.54");
    assert_eq!(guide_x(&h), mm(25.4 + 2.54));
    // the properties of the selected guide show and take the same
    let pos = screen(&h, Point::mm(25.4 + 2.54, 2.0));
    click(&mut h, pos);
    retype(&mut h, "Guide X", "2.54mm", "5.08");
    assert_eq!(guide_x(&h), mm(25.4 + 5.08));
}

fn set_origin(h: &mut Harness<'static, TracetiumApp>, at: Point) {
    let project = h.state_mut().project.as_mut().unwrap();
    let ed = project.board_editor(DOC).unwrap();
    ed.edit_with("Test", |b| {
        b.origin(at);
    });
    h.run();
}

#[test]
fn the_marker_lies_on_the_origin_and_leaves_with_it() {
    let mut h = harness("marker");
    let painted = |h: &Harness<'static, TracetiumApp>| tr_ui::board_origin::painted(&h.ctx, DOC);
    assert_eq!(painted(&h), Some(Point::ORIGIN));
    let at = Point::mil(1000.0, 500.0);
    set_origin(&mut h, at);
    assert_eq!(painted(&h), Some(at));
    // far outside the view nothing is drawn
    set_origin(&mut h, Point::mm(5000.0, 0.0));
    assert_eq!(painted(&h), None);
}

#[test]
fn properties_of_a_part_count_from_the_origin_and_take_it_back() {
    let mut h = harness("props");
    let project = h.state_mut().project.as_mut().unwrap();
    let ed = project.board_editor(DOC).unwrap();
    let part = ed.board.components().iter().next().unwrap().clone();
    let id = tr_model::ObjectId(part.id.0);
    set_origin(&mut h, part.position - Point::mm(12.5, 3.25));
    let app = h.state_mut();
    let project = app.project.as_mut().unwrap();
    project.board_selection.insert(DOC.into(), vec![id]);
    h.run();
    h.run();
    retype(&mut h, "X", "12.5mm", "15");
    let project = h.state().project.as_ref().unwrap();
    let board = project.boards[DOC].as_ref().unwrap().board();
    let now = board.component(part.id).unwrap().position;
    let moved = now - part.position;
    // on the 2.54 nm grid of the file
    assert!((moved.x - mm(2.5)).abs() <= 254, "{moved:?}");
    assert_eq!(moved.y, 0);
}

/// The centres of the holes, in nm: the flashes of a Gerber drill file / the hits of an Excellon file.
fn holes(text: &str, number: impl Fn(&str) -> i64) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = text
        .lines()
        .filter_map(|l| {
            let xy = l.strip_suffix("D03*").unwrap_or(l).strip_prefix('X')?;
            let (x, y) = xy.split_once('Y')?;
            Some((number(x), number(y)))
        })
        .collect();
    v.sort_unstable();
    v
}

/// The Gerber X2 output of an output job counts from the origin; its Excellon files must agree with its copper.
#[test]
fn both_drill_formats_of_a_gerber_x2_set_count_from_the_origin() {
    let mut h = harness("outjob");
    let set = |h: &mut Harness<'static, TracetiumApp>| {
        let files = h.state_mut().generate_outjob("Demo.OutJob");
        let read = |end: &str| {
            let f = files.iter().find(|f| f.to_string_lossy().ends_with(end));
            std::fs::read_to_string(f.unwrap_or_else(|| panic!("{end} in {files:?}"))).unwrap()
        };
        let gerber = holes(&read("_PTH_Drill.gbr"), |s| s.parse().unwrap());
        let mm = |s: &str| (s.parse::<f64>().unwrap() * 1e6).round() as i64;
        (gerber, holes(&read("drill_pth.drl"), mm))
    };
    let (gerber, excellon) = set(&mut h);
    assert!(!gerber.is_empty());
    assert_eq!(gerber, excellon);
    set_origin(&mut h, Point::mm(25.4, -12.7));
    let (moved_gerber, moved_excellon) = set(&mut h);
    let want: Vec<_> = gerber
        .iter()
        .map(|(x, y)| (x - 25_400_000, y + 12_700_000))
        .collect();
    assert_eq!(moved_gerber, want);
    assert_eq!(moved_excellon, want);
}
