//! A pad newly placed in the footprint editor accepts a designator value: typed while Place › Pad is paused by Tab
//! (the placed pad gets it, the next pad counts up), and typed later in Properties › Designator of that new pad;
//! File › Save writes the library and it reads back with the new pads under their new designators.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_model::{Layer, Side};
use tr_ui::{Tab, Tool, TracetiumApp};

const KEY: &str = "Sample.PcbLib|R0603";

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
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

fn double_click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

/// (name, x) of every pad of the open footprint, sorted.
fn pads(h: &Harness<'static, TracetiumApp>) -> Vec<(String, i64)> {
    let b = h.state().project.as_ref().unwrap().boards[KEY]
        .as_ref()
        .unwrap()
        .board();
    let mut v: Vec<(String, i64)> = b
        .pads()
        .iter()
        .map(|p| (p.name.clone(), p.position.x))
        .collect();
    v.sort();
    v
}

#[test]
fn a_new_footprint_pad_accepts_a_designator() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-fpnewpad-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    // Edit Footprint of R0603 from the library document
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    double_click(&mut h, at);
    h.get_by_label("Edit Footprint").click();
    h.run();
    h.run();
    assert!(h.state().open_tabs().contains(&Tab::Document(KEY.into())));
    let view = *h.state().project.as_ref().unwrap().views.get(KEY).unwrap();
    assert_eq!(
        pads(&h),
        [("1".into(), mil(-30.0)), ("2".into(), mil(30.0))]
    );
    // Place › Pad, Tab: the Designator of the pad being placed shows the next free number 3; type "EP1"
    let spot = view.to_screen(Point::new(0, mm(0.5)));
    let spot2 = view.to_screen(Point::new(0, -mm(0.5)));
    // a click on empty canvas first gives the editor the keyboard (like any user does before typing a shortcut)
    click(&mut h, spot);
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::P);
    assert_eq!(h.state().tool, Some(Tool::BoardPad));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    retype(&mut h, "3", "EP1");
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, spot);
    click(&mut h, spot2);
    key(&mut h, egui::Key::Escape);
    let names: Vec<String> = pads(&h).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        ["1", "2", "EP1", "EP2"],
        "the placed pad takes the typed designator, the next one counts up"
    );
    // Properties › Designator of the new pad EP2: "A7"
    let ep2 = {
        let b = h.state().project.as_ref().unwrap().boards[KEY]
            .as_ref()
            .unwrap()
            .board();
        b.pads()
            .iter()
            .find(|p| p.name == "EP2")
            .map(|p| tr_model::ObjectId::from(p.id))
            .expect("pad EP2")
    };
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(KEY.into(), vec![ep2]);
    h.run();
    h.get_by_label("Pad");
    retype(&mut h, "EP2", "A7");
    let names: Vec<String> = pads(&h).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        ["1", "2", "A7", "EP1"],
        "new pad renamed in Properties"
    );
    // File › Save writes the library; it reads back with both new pads under their designators
    h.hover_at(spot);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Saved R0603 in")),
        "{:?}",
        h.state().messages
    );
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    let fp = fps.iter().find(|f| f.name == "R0603").expect("R0603");
    let mut saved: Vec<String> = fp.board.pads().iter().map(|p| p.name.clone()).collect();
    saved.sort();
    assert_eq!(saved, ["1", "2", "A7", "EP1"], "saved designators");
}

#[test]
fn the_first_pad_of_an_empty_footprint_is_a_through_hole_pad_and_is_saved() {
    const NEW: &str = "Sample.PcbLib|PCBComponent_1";
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-fpfirstpad-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    // the library File › New › PCB Library starts with: one footprint without a pad
    let bytes = tr_io_refeda::pcblib::new_pcblib_bytes("PCBComponent_1").unwrap();
    std::fs::write(&lib, bytes).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    double_click(&mut h, at);
    h.get_by_label("Edit Footprint").click();
    h.run();
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(NEW).unwrap();
    let spot = view.to_screen(Point::new(0, 0));
    click(&mut h, spot);
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::P);
    assert_eq!(h.state().tool, Some(Tool::BoardPad));
    // Tab: the first pad has a size and a hole to set; the second one copies it
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    retype(&mut h, "1.524mm", "1.4mm");
    retype(&mut h, "0.762mm", "0.75mm");
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, spot);
    let spot2 = view.to_screen(Point::new(mm(2.0), 0));
    click(&mut h, spot2);
    key(&mut h, egui::Key::Escape);
    // the outline: the overlay has its layer tab although nothing is on it yet
    h.get_by_label("Top Overlay").click();
    h.run();
    click(&mut h, view.to_screen(Point::new(0, mm(2.0))));
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::L);
    for x in [-1.0, 3.0] {
        click(&mut h, view.to_screen(Point::new(mm(x), mm(1.5))));
    }
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    h.hover_at(spot);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Saved PCBComponent_1 in")),
        "{:?}",
        h.state().messages
    );
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    let fp = fps.iter().find(|f| f.name == "PCBComponent_1").unwrap();
    let mut saved: Vec<_> = fp
        .board
        .pads()
        .iter()
        .map(|p| {
            let hole = p.hole.as_ref().expect("a through-hole pad");
            // the library stores lengths on its own grid, a few nanometres off
            let um = |v: i64| (tr_model::units::to_mm(v) * 1000.0).round() as i64;
            (p.name.clone(), um(hole.diameter), um(p.position.x))
        })
        .collect();
    saved.sort();
    assert_eq!(saved[0].0, "1");
    assert_eq!(saved[1].0, "2");
    assert_eq!((saved[0].1, saved[1].1), (750, 750));
    assert!((saved[1].2 - saved[0].2 - 2000).abs() <= 100, "{saved:?}");
    let on: Vec<_> = fp.board.tracks().iter().map(|t| t.layer).collect();
    assert_eq!(on, [Layer::Overlay(Side::Top)], "the outline line");
    let _ = std::fs::remove_dir_all(&dir);
}
