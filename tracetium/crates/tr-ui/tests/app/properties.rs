//! Owner click-test #4 item 2: the schematic Properties panel edits a component – Location X / Y with units,
//! Rotation, Designator, Comment visibility, Parameters (add / rename / value / remove); each change one undo step;
//! saved by the SchDoc writer and read back equal.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::units::mil;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-props-{}-{:?}",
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
    (h, dir)
}

fn sheet(h: &Harness<'static, TracetiumApp>) -> tr_model::sch::Sheet {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .clone()
}

fn comp(h: &Harness<'static, TracetiumApp>) -> SchObject {
    sheet(h).of_kind(SchKind::Component).next().unwrap().clone()
}

fn child(s: &tr_model::sch::Sheet, owner: SchId, kind: SchKind, name: &str) -> Option<SchObject> {
    s.children(owner)
        .find(|c| c.kind == kind && (name.is_empty() || c.name == name))
        .cloned()
}

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .undo_depth()
}

/// Replace the text of the field that currently shows `old` and press Enter.
fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    retype_at(h, old, new, false)
}

/// `last` = the last field showing `old` (the Parameters table comes after Description).
fn retype_at(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str, last: bool) {
    {
        let mut all = h
            .query_all(by().role(Role::TextInput))
            .filter(|n| n.value().as_deref() == Some(old));
        let f = if last { all.next_back() } else { all.next() };
        f.unwrap_or_else(|| panic!("a field showing {old:?}"))
            .focus();
    }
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

#[test]
fn parse_length_units() {
    use tr_ui::parse_length;
    let m = tr_model::units::UNITS_PER_MIL;
    assert_eq!(parse_length("100", m), Some(mil(100.0)));
    assert_eq!(parse_length("100mil", m), Some(mil(100.0)));
    assert_eq!(parse_length(" 2.54mm ", m), Some(mil(100.0)));
    assert_eq!(parse_length("2,54 mm", m), Some(mil(100.0)));
    assert_eq!(parse_length("0.1in", m), Some(mil(100.0)));
    assert_eq!(parse_length("-50", m), Some(mil(-50.0)));
    assert_eq!(parse_length("abc", m), None);
}

#[test]
fn component_properties_edit_save_and_read_back() {
    let (mut h, dir) = harness();
    let c = comp(&h);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![c.id]);
    h.run();
    // Location X in mm: 3000 mil → 76.2 mm = 3000 mil (no move), then 81.28 mm = 3200 mil
    let d0 = depth(&h);
    retype(&mut h, "3000mil", "81.28mm");
    assert_eq!(comp(&h).location.x, mil(3200.0));
    assert_eq!(depth(&h), d0 + 1, "one undo step");
    // the designator text moved with the part (children follow)
    let des0 = child(&sheet(&h), c.id, SchKind::Designator, "").unwrap();
    assert_eq!(des0.location.x, mil(3400.0));
    // Location Y as a bare number = mil
    retype(&mut h, "3000mil", "2900");
    assert_eq!(comp(&h).location.y, mil(2900.0));
    // Designator R1 → R7
    retype(&mut h, "R1", "R7");
    assert_eq!(
        child(&sheet(&h), c.id, SchKind::Designator, "")
            .unwrap()
            .text,
        "R7"
    );
    // Comment 10k → 22k and hide it
    retype(&mut h, "10k", "22k");
    assert_eq!(
        child(&sheet(&h), c.id, SchKind::Parameter, "Comment")
            .unwrap()
            .text,
        "22k"
    );
    // Rotation: 0 → 90 degrees (one step, the part turns about its location)
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("0 Degrees"))
        .expect("Rotation combo")
        .click();
    h.run();
    h.get_by_label("90 Degrees").click();
    h.run();
    assert_eq!(comp(&h).orientation, 1);
    // Parameters: Add → Parameter1 (hidden), name → Tolerance, value → 1%
    let d1 = depth(&h);
    h.get_by_label("Add").click();
    h.run();
    assert_eq!(depth(&h), d1 + 1);
    assert!(child(&sheet(&h), c.id, SchKind::Parameter, "Parameter1").is_some());
    retype(&mut h, "Parameter1", "Tolerance");
    let p = child(&sheet(&h), c.id, SchKind::Parameter, "Tolerance").expect("renamed");
    assert!(p.hidden, "a new parameter is hidden");
    retype_at(&mut h, "", "1%", true);
    assert_eq!(
        child(&sheet(&h), c.id, SchKind::Parameter, "Tolerance")
            .unwrap()
            .text,
        "1%"
    );
    // save through the project (the SchDoc writer) and read the file back
    let msg = h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    assert!(!msg.is_empty());
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let bc = back.of_kind(SchKind::Component).next().unwrap().clone();
    assert_eq!(
        (bc.location.x, bc.location.y, bc.orientation),
        (mil(3200.0), mil(2900.0), 1)
    );
    assert_eq!(
        child(&back, bc.id, SchKind::Designator, "").unwrap().text,
        "R7"
    );
    assert_eq!(
        child(&back, bc.id, SchKind::Parameter, "Comment")
            .unwrap()
            .text,
        "22k"
    );
    let t = child(&back, bc.id, SchKind::Parameter, "Tolerance").expect("added parameter saved");
    assert_eq!(t.text, "1%");
    // undo everything step by step goes back to the original part
    let n = depth(&h);
    for _ in 0..n {
        h.state_mut()
            .project
            .as_mut()
            .unwrap()
            .sheets
            .get_mut(DOC)
            .unwrap()
            .as_mut()
            .unwrap()
            .undo();
    }
    let c2 = comp(&h);
    assert_eq!((c2.location, c2.orientation), (c.location, c.orientation));
    assert!(child(&sheet(&h), c.id, SchKind::Parameter, "Tolerance").is_none());
}

#[test]
/// The way a user (and the installed-app driver) does it: a pointer click into the field, End, Backspaces, typing, Enter.
fn pointer_click_into_a_field_then_type() {
    let (mut h, _dir) = harness();
    let c = comp(&h);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![c.id]);
    h.run();
    let r = h
        .query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some("3000mil"))
        .unwrap()
        .rect();
    let at = r.center();
    h.hover_at(at);
    h.run();
    for down in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: down,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..7 {
        h.key_press(egui::Key::Backspace);
    }
    h.event(egui::Event::Text("81.28mm".into()));
    h.run();
    assert!(h
        .query_all(by().role(Role::TextInput))
        .any(|n| n.value().as_deref() == Some("81.28mm")));
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(comp(&h).location.x, mil(3200.0));
}

#[test]
fn wire_width_for_one_and_many_saved() {
    let (mut h, dir) = harness();
    let wires: Vec<SchId> = sheet(&h).of_kind(SchKind::Wire).map(|w| w.id).collect();
    assert!(!wires.is_empty());
    let w0 = sheet(&h).get(wires[0]).unwrap().line_width;
    let current = ["Smallest", "Small", "Medium", "Large"][w0.min(3) as usize];
    // a single wire: Width → Large
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![wires[0]]);
    h.run();
    let d0 = depth(&h);
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(current))
        .expect("Width combo")
        .click();
    h.run();
    h.get_by_label("Large").click();
    h.run();
    assert_eq!(sheet(&h).get(wires[0]).unwrap().line_width, 3);
    assert_eq!(depth(&h), d0 + 1);
    // every wire at once (multi-selection): Width → Medium in one undo step
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), wires.clone());
    h.run();
    let label = if wires.len() > 1 { "*" } else { "Large" };
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(label))
        .expect("Width combo of the selection")
        .click();
    h.run();
    h.get_by_label("Medium").click();
    h.run();
    assert!(wires
        .iter()
        .all(|w| sheet(&h).get(*w).unwrap().line_width == 2));
    assert_eq!(depth(&h), d0 + 2, "one step for all wires");
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    assert!(back.of_kind(SchKind::Wire).all(|w| w.line_width == 2));
}

#[test]
fn location_of_a_wire_is_where_it_starts() {
    let (mut h, dir) = harness();
    let wire = sheet(&h).of_kind(SchKind::Wire).next().unwrap().clone();
    let first = wire.points[0];
    let state = h.state_mut().project.as_mut().unwrap();
    state.selection.insert(DOC.into(), vec![wire.id]);
    h.run();
    let shown = |c: i64| format!("{}mil", tr_model::units::to_mil(c));
    retype(&mut h, &shown(first.x), "4100mil");
    let points = sheet(&h).get(wire.id).unwrap().points.clone();
    assert_eq!(points[0], tr_model::Point::new(mil(4100.0), first.y));
    assert_eq!(points.len(), wire.points.len());
    assert!(
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some("4100mil")),
        "the field keeps showing where the wire starts"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_location_too_far_away_to_move_from_is_said() {
    let (mut h, dir) = harness();
    let wire = sheet(&h).of_kind(SchKind::Wire).next().unwrap().clone();
    let project = h.state_mut().project.as_mut().unwrap();
    let objects = &mut project.editor(DOC).unwrap().sheet.objects;
    let o = objects.iter_mut().find(|o| o.id == wire.id).unwrap();
    o.points[0].x = i64::MIN + mil(100_000.0);
    let before = o.points.clone();
    project.selection.insert(DOC.into(), vec![wire.id]);
    h.run();
    let shown = format!("{}mil", tr_model::units::to_mil(before[0].x));
    retype(&mut h, &shown, "300000mil");
    assert_eq!(sheet(&h).get(wire.id).unwrap().points, before);
    let said = h.state().messages.join("\n");
    assert!(said.contains("too far away to be moved"), "{said}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Messages name a harness object that was left out because its place is out of range; the sheet opens.
#[test]
fn a_harness_object_left_out_of_a_sheet_is_said() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("tr-ui-far-harness-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_harness_project(&dir).unwrap();
    let mut data = tr_io_refeda::sample::harness_additional_bytes();
    let bad = b"|RECORD=218|LocationCount=2|X1=100|Y1=240|X2=99999999999999|Y2=240\0";
    data.extend((bad.len() as u32).to_le_bytes());
    data.extend(bad);
    let mut file = cfb::open_rw(prj.with_file_name("Harness.SchDoc")).unwrap();
    let mut stream = file.create_stream("/Additional").unwrap();
    stream.write_all(&data).unwrap();
    drop(stream);
    drop(file);

    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Harness.SchDoc");
    let mut h = Harness::builder().build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let said = h.state().messages.join("\n");
    let line =
        "Harness.SchDoc: damaged, not everything could be read – harness object left out: record";
    assert_eq!(said.matches(line).count(), 1, "{said}");

    // a cut-off stream: none of them, and that is said
    let mut file = cfb::open_rw(prj.with_file_name("Harness.SchDoc")).unwrap();
    let mut stream = file.create_stream("/Additional").unwrap();
    stream.write_all(&data[..data.len() - 9]).unwrap();
    drop(stream);
    drop(file);
    h.state_mut().open_project(&prj).unwrap();
    h.state_mut().open_document("Harness.SchDoc");
    h.run();
    let said = h.state().messages.join("\n");
    let line =
        "Harness.SchDoc: damaged, not everything could be read – harness objects not loaded: ";
    assert_eq!(said.matches(line).count(), 1, "{said}");
    let _ = std::fs::remove_dir_all(dir);
}
