//! QUEUE Q-506: Edit › Paste Special… › Paste Array… – the window says what is wrong with a field, the copies are shown
//! under the pointer, one click places them all as ONE undo step, Esc places nothing; a circle takes its centre first;
//! the pads of a footprint count on; File › Save keeps every copy where it was placed.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::units::{file_len, mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const FOOTPRINT: &str = "Sample.PcbLib|R0603";

type App = Harness<'static, TracetiumApp>;

fn open(doc: &str, name: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-array-{name}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn board(h: &App, doc: &str) -> tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[doc].as_ref().unwrap().board().clone()
}

fn undo_label(h: &mut App, doc: &str) -> Option<String> {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(doc)
        .unwrap()
        .undo_label()
        .map(str::to_string)
}

fn hover(h: &mut App, doc: &str, at: Point) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(doc).unwrap();
    let pos = view.to_screen(at);
    h.hover_at(pos);
    h.run();
    h.run_steps(20);
    pos
}

fn click(h: &mut App, doc: &str, at: Point) {
    let pos = hover(h, doc, at);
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

fn press(h: &mut App, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

/// Copy what is selected and open the Paste Array window.
fn copy_and_open(h: &mut App) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::C);
    h.run();
    press(h, "Edit");
    press(h, "Paste Special…");
    press(h, "Paste Array…");
}

/// Type `new` into the field named `name`.
fn retype(h: &mut App, name: &str, new: &str) {
    let field = |h: &App| {
        let n = h.get(by().role(Role::TextInput).label(name));
        n.accesskit_node().value().unwrap_or_default()
    };
    let old = field(h);
    h.get(by().role(Role::TextInput).label(name)).focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in old.chars() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.get(by().role(Role::TextInput).label(name)).type_text(new);
    h.run();
    assert_eq!(field(h), new);
}

/// Positions of the parts on `b` whose designator is one of `names`, in that order.
fn places(b: &tr_model::Board, names: &[&str]) -> Vec<Point> {
    let one = |n: &&str| {
        let mut c = b.components().iter().filter(|c| c.designator == *n);
        c.next().unwrap_or_else(|| panic!("no {n}")).position
    };
    names.iter().map(one).collect()
}

#[test]
fn a_line_and_a_circle_of_parts() {
    let (mut h, dir) = open(DOC, "parts");
    let b0 = board(&h, DOC);
    let r1 = places(&b0, &["R1"])[0];
    click(&mut h, DOC, Point::new(mil(570.0), mil(600.0)));
    copy_and_open(&mut h);

    // a field that says nothing usable names itself and the button waits
    retype(&mut h, "Step X", "0");
    h.get_by_label("Step X and Step Y: 0 puts all copies in one place");
    let ready = |h: &App| !h.get_by_label("Place Array").accesskit_node().is_disabled();
    assert!(!ready(&h));
    retype(&mut h, "Number of copies", "x");
    h.get_by_label("Number of copies: must be a whole number from 1 to 1000");
    retype(&mut h, "Number of copies", "3");
    retype(&mut h, "Step X", "5mm");
    retype(&mut h, "Step Y", "-1");
    retype(&mut h, "Designator increment", "10");
    h.get_by_label("Designators: R11, R21, R31");
    assert!(ready(&h));
    press(&mut h, "Place Array");
    assert!(
        h.query_by_label("Place Array").is_none(),
        "the window closed"
    );

    // the copies follow the pointer without touching the board; Esc leaves nothing behind
    let at = r1 + Point::new(-mm(5.0), mm(10.0));
    hover(&mut h, DOC, at);
    assert_eq!(board(&h, DOC), b0);
    h.key_press(egui::Key::Escape);
    h.run();
    click(&mut h, DOC, at);
    assert_eq!(board(&h, DOC), b0, "Esc ended it");

    // the window remembers its fields; Enter is the button
    click(&mut h, DOC, Point::new(mil(570.0), mil(600.0)));
    copy_and_open(&mut h);
    h.get_by_label("Designators: R11, R21, R31");
    h.key_press(egui::Key::Enter);
    h.run();
    click(&mut h, DOC, at);
    let b = board(&h, DOC);
    assert_eq!(b.components().len(), b0.components().len() + 3);
    let p = places(&b, &["R11", "R21", "R31"]);
    assert!((p[0].x - at.x).abs() < mm(0.7) && (p[0].y - at.y).abs() < mm(0.7));
    let step = Point::new(file_len(mm(5.0)), file_len(-mm(1.0)));
    assert_eq!((p[1] - p[0], p[2] - p[1]), (step, step), "exact steps");
    assert_eq!(undo_label(&mut h, DOC).as_deref(), Some("Paste Array"));
    let messages = h.state().messages.join("\n");
    assert!(
        messages.contains("Paste Array: 3 copies placed (R11, R21, R31)"),
        "{messages}"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(board(&h, DOC), b0, "one undo step");

    // a circle: the first click is the centre
    click(&mut h, DOC, Point::new(mil(570.0), mil(600.0)));
    copy_and_open(&mut h);
    retype(&mut h, "Number of copies", "4");
    retype(&mut h, "Designator increment", "1");
    press(&mut h, "In a circle");
    press(&mut h, "Full circle");
    press(&mut h, "Place Array");
    let center = r1 + Point::new(mm(2.0), mm(8.0));
    click(&mut h, DOC, center);
    assert_eq!(board(&h, DOC), b0, "only the centre so far");
    click(&mut h, DOC, center + Point::new(mm(4.0), 0));
    let b = board(&h, DOC);
    let q = places(&b, &["R2", "R3", "R4", "R5"]);
    // opposite copies stand around the same middle, a quarter turn apart
    let middle = Point::new((q[0].x + q[2].x) / 2, (q[0].y + q[2].y) / 2);
    let arm = q[0] - middle;
    assert_eq!(q[1] - middle, Point::new(-arm.y, arm.x));
    assert_eq!(q[3] - middle, Point::new(arm.y, -arm.x));
    let turns: Vec<f64> = ["R2", "R3", "R4", "R5"]
        .iter()
        .map(|n| {
            let mut c = b.components().iter().filter(|c| c.designator == *n);
            c.next().unwrap().rotation
        })
        .collect();
    assert_eq!(
        turns,
        [0.0, 90.0, 180.0, 270.0].map(|t| (turns[0] + t) % 360.0)
    );

    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let back = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap().0;
    assert_eq!(places(&back, &["R2", "R3", "R4", "R5"]), q);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The pads of a footprint: the copies of pad 2 are 3, 4, 5 and the library reads back with them.
#[test]
fn a_line_of_footprint_pads() {
    let (mut h, dir) = open(FOOTPRINT, "pads");
    let b0 = board(&h, FOOTPRINT);
    let pad = |b: &tr_model::Board, n: &str| {
        let mut p = b.pads().iter().filter(|p| p.name == n);
        let one = p.next().unwrap_or_else(|| panic!("no pad {n}")).clone();
        assert!(p.next().is_none(), "one pad {n}");
        one
    };
    let two = pad(&b0, "2");
    click(&mut h, FOOTPRINT, two.position);
    copy_and_open(&mut h);
    assert!(h.query_by_label("Designator increment").is_none());
    retype(&mut h, "Number of copies", "3");
    retype(&mut h, "Step X", "0");
    retype(&mut h, "Step Y", "-0.35");
    h.get_by_label("Pad numbers: 3, 4, 5");
    press(&mut h, "Place Array");
    click(&mut h, FOOTPRINT, two.position);
    let b = board(&h, FOOTPRINT);
    assert_eq!(b.pads().len(), b0.pads().len() + 3);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let library = dir.join("Sample.PcbLib");
    let back = tr_io_refeda::pcblib::read_pcblib(&library).unwrap();
    let back = &back.iter().find(|f| f.name == "R0603").unwrap().board;
    let first = pad(&b, "3").position;
    for (k, n) in (0..).zip(["3", "4", "5"]) {
        let at = first + Point::new(0, k * file_len(-mm(0.35)));
        for b in [&b, back] {
            let p = pad(b, n);
            assert_eq!((p.position, &p.stack), (at, &two.stack), "pad {n}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
