//! A pad newly placed in the footprint editor accepts a designator value: typed while Place › Pad is paused by Tab
//! (the placed pad gets it, the next pad counts up), and typed later in Properties › Designator of that new pad;
//! File › Save writes the library and it reads back with the new pads under their new designators.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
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

/// The sample project with R0603 opened by Edit Footprint from the library document: (harness, library path, view).
fn edit_r0603(
    tag: &str,
) -> (
    Harness<'static, TracetiumApp>,
    std::path::PathBuf,
    tr_render::View,
) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-fpnewpad-{tag}-{}-{:?}",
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
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    double_click(&mut h, at);
    h.get_by_label("Edit Footprint").click();
    h.run();
    h.run();
    assert!(h.state().open_tabs().contains(&Tab::Document(KEY.into())));
    let view = *h.state().project.as_ref().unwrap().views.get(KEY).unwrap();
    (h, lib, view)
}

/// Q-537: Place › Pad refuses a designator the pad record cannot store (outside Windows-1252) in the field itself,
/// with the reason under it – before, it was taken and only File › Save refused it. A code-page letter outside
/// Latin-1 (Ž) is taken, placed, saved and reads back unchanged.
#[test]
fn place_pad_refuses_a_designator_outside_the_code_page_when_typed() {
    let (mut h, lib, view) = edit_r0603("cp");
    let spot = view.to_screen(Point::new(0, mm(0.5)));
    click(&mut h, spot);
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::P);
    assert_eq!(h.state().tool, Some(Tool::BoardPad));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    retype(&mut h, "3", "Ω1");
    assert!(
        h.query_all(by().label_contains("'Ω' cannot be stored in a pad designator"))
            .next()
            .is_some(),
        "the field says why under it"
    );
    assert_eq!(h.state().board_defaults.pad_designator, None, "not taken");
    retype(&mut h, "3", "Ž1");
    assert_eq!(
        h.state().board_defaults.pad_designator.as_deref(),
        Some("Ž1")
    );
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, spot);
    key(&mut h, egui::Key::Escape);
    let names: Vec<String> = pads(&h).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["1", "2", "Ž1"]);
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
    assert!(fp.board.pads().iter().any(|p| p.name == "Ž1"), "saved");
}

#[test]
fn a_new_footprint_pad_accepts_a_designator() {
    // Edit Footprint of R0603 from the library document
    let (mut h, lib, view) = edit_r0603("des");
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
