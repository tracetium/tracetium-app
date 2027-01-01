//! Properties of a component's designator: Text Height, Stroke Width and Font, for one string and for several, saved
//! and read back.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::mil;
use tr_model::{Font, ObjectId, Text, TextRole};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(test: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-style-{test}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn designator(b: &tr_model::Board, of: &str) -> Text {
    let c = b.component_by_designator(of).unwrap().id;
    let own = |t: &&Text| t.component == Some(c) && t.role == TextRole::Designator;
    b.texts().iter().find(own).unwrap().clone()
}

fn shown(h: &Harness<'static, TracetiumApp>, of: &str) -> Text {
    let p = h.state().project.as_ref().unwrap();
    designator(p.boards[DOC].as_ref().unwrap().board(), of)
}

fn select(h: &mut Harness<'static, TracetiumApp>, of: &[&str]) {
    let ids: Vec<ObjectId> = of.iter().map(|n| shown(h, n).id.into()).collect();
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), ids);
    h.run();
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(DOC).unwrap().undo_depth()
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

fn pick_font(h: &mut Harness<'static, TracetiumApp>, cur: &str, item: &str) {
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(cur))
        .unwrap_or_else(|| panic!("a list showing {cur:?}"))
        .click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

fn length(c: i64) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    format!("{}mm", s.trim_end_matches('0').trim_end_matches('.'))
}

fn save(h: &mut Harness<'static, TracetiumApp>, dir: &std::path::Path) -> tr_model::Board {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let said = h.state().messages.join("\n");
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {said}"
    );
    tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap().0
}

fn true_type(name: &str, bold: bool, italic: bool) -> Font {
    Font::TrueType {
        name: name.into(),
        bold,
        italic,
    }
}

#[test]
fn a_designator_has_a_height_a_stroke_width_and_a_font_that_are_saved() {
    let (mut h, dir) = harness("one");
    let before = shown(&h, "R1");
    select(&mut h, &["R1"]);
    let steps = depth(&mut h);
    retype(&mut h, &length(before.height), "45mil");
    assert_eq!(shown(&h, "R1").height, mil(45.0));
    retype(&mut h, &length(before.stroke_width), "7mil");
    assert_eq!(shown(&h, "R1").stroke_width, mil(7.0));
    pick_font(&mut h, "Stroke", "TrueType");
    assert_eq!(shown(&h, "R1").font, true_type("Arial", false, false));
    assert!(h.query_by_label("Stroke Width").is_none(), "no strokes");
    retype(&mut h, "Arial", "Consolas");
    h.get_by_label("Bold").click();
    h.run();
    h.get_by_label("Italic").click();
    h.run();
    assert_eq!(depth(&mut h), steps + 6, "one undo step each");
    // a name the record cannot hold changes nothing
    retype(&mut h, "Consolas", "abcdefghijklmnopqrstuvwxyz123456");
    assert_eq!(depth(&mut h), steps + 6);
    let read = designator(&save(&mut h, &dir), "R1");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!((read.height, read.stroke_width), (mil(45.0), mil(7.0)));
    assert_eq!(read.font, true_type("Consolas", true, true));
    assert_eq!(read.position, before.position, "it grows from its place");
}

#[test]
fn the_designators_of_several_components_change_in_one_step() {
    let (mut h, dir) = harness("many");
    let names: Vec<String> = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[DOC].as_ref().unwrap().board();
        let named = b.components().iter().map(|c| c.designator.clone());
        named.filter(|n| !n.is_empty()).take(2).collect()
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(names.len(), 2);
    select(&mut h, &names[..1]);
    let one = length(shown(&h, names[0]).height);
    retype(&mut h, &one, "50mil");
    select(&mut h, &names);
    let steps = depth(&mut h);
    retype(&mut h, "*", "44mil");
    pick_font(&mut h, "Stroke", "TrueType");
    assert_eq!(depth(&mut h), steps + 2);
    let read = save(&mut h, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    for n in names {
        let t = designator(&read, n);
        assert_eq!(
            (t.height, t.font),
            (mil(44.0), true_type("Arial", false, false))
        );
    }
}
