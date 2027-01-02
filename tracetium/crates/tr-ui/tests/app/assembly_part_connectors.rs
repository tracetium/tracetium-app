//! Connectors of a mechanical part: placed by a click in the 3D view, typed in Properties, joined by a cable.
use super::assembly_3d::{click_at, show_3d};
use super::assembly_cables::{laid, on_screen};
use super::assembly_harness::joined;
use super::assembly_props::type_into;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::assembly_part_connector::PartConnector;
use tr_model::our_id::OurId;
use tr_model::units::UNITS_PER_MM;
use tr_ui::assembly_3d::VIEW_LABEL;
use tr_ui::assembly_canvas::ViewMode;
use tr_ui::assembly_cmds::AsmCmd;
use tr_ui::TracetiumApp;

/// A box of 1.6 × 0.8 × 0.45 mm, centred over the origin, standing on Z 0.
const BOX: &[u8] = include_bytes!("../../../tr-io-refeda/src/sample_box.step");
/// Where the part is, mm: beside the boards and above them.
const PLACE: [i64; 3] = [-60, 0, 60];
/// The middle of its top, mm.
const TOP: [f64; 3] = [-60.0, 0.0, 60.45];

type App = Harness<'static, TracetiumApp>;

/// Two boards and the part Case, which is selected and shown in 3D.
fn case(tag: &str) -> (App, String, OurId, [OurId; 2]) {
    let (mut app, k, ends) = joined(tag);
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let b2 = doc.assembly().connector(ends[1]).unwrap().board();
    doc.ed.set_origin(b2, [0, 60 * UNITS_PER_MM, 0]).unwrap();
    std::fs::write(doc.dir().join("Case.step"), BOX).unwrap();
    let part = doc.add_part_file("Case.step".as_ref()).unwrap();
    doc.ed
        .set_origin(part, PLACE.map(|mm| mm * UNITS_PER_MM))
        .unwrap();
    let mut h = super::assembly_connect::harness(app);
    show_3d(&mut h);
    (h, k, part, ends)
}

fn connectors(h: &App, k: &str, part: OurId) -> Vec<PartConnector> {
    let doc = &h.state().assembly_docs[k];
    doc.assembly().part(part).unwrap().connectors.clone()
}

fn press(h: &mut App, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

/// Properties › Add Connector and a click on the top of the box.
fn on_top(h: &mut App, k: &str) {
    press(h, "Add Connector");
    let at = on_screen(h, k, TOP);
    click_at(h, at);
    h.run_steps(3);
}

#[test]
fn a_click_on_the_part_places_a_connector_and_a_click_beside_it_does_not() {
    let (mut h, k, part, _) = case("pc-click");
    press(&mut h, "Add Connector");
    assert!(h
        .query_by_label("Click the place on Case where the cable goes · Escape stops")
        .is_some());
    let corner = h.get_by_label(VIEW_LABEL).rect().left_top() + egui::vec2(12.0, 12.0);
    click_at(&mut h, corner);
    let said = h.state().messages.last().cloned().unwrap_or_default();
    assert!(said.starts_with("That is beside Case"), "{said}");
    assert!(connectors(&h, &k, part).is_empty());
    assert_eq!(h.state().assembly_docs[&k].selected, Some(part));

    // Escape ends it: the next click selects again
    assert!(h.state().assembly_docs[&k].connector_pick().is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().assembly_docs[&k].connector_pick().is_none());
    let top = on_screen(&h, &k, TOP);
    click_at(&mut h, top);
    assert!(connectors(&h, &k, part).is_empty());

    on_top(&mut h, &k);
    let list = connectors(&h, &k, part);
    let [j1] = list.as_slice() else {
        panic!("{list:?}")
    };
    assert_eq!(
        (j1.designator.as_str(), j1.out()),
        ("J1", [0, 0, 1_000_000_000])
    );
    // in the coordinates of the file, on the face that was clicked
    assert_eq!(j1.at[2], 45 * UNITS_PER_MM / 100);
    assert!(
        j1.at[0].abs() < UNITS_PER_MM / 4 && j1.at[1].abs() < UNITS_PER_MM / 4,
        "{:?}",
        j1.at
    );
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    assert!(doc.connector_pick().is_none(), "one click, one connector");
    doc.undo();
    h.run_steps(3);
    assert!(connectors(&h, &k, part).is_empty());
}

#[test]
fn a_cable_ends_at_the_part_and_goes_with_it() {
    let (mut h, k, part, ends) = case("pc-cable");
    on_top(&mut h, &k);
    let plug = connectors(&h, &k, part)[0].id();
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.set_view_mode(ViewMode::Tables);
    h.run_steps(3);
    assert!(h.query_by_label("on a mechanical part").is_some());
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = vec![ends[0], plug];
    assert!(
        !AsmCmd::ConnectDirect.enabled(doc),
        "a part has no nets to join"
    );
    assert!(AsmCmd::ConnectHarness.enabled(doc));
    h.state_mut().assembly_run(&k, AsmCmd::ConnectHarness);
    let said = h.state().messages.last().cloned().unwrap_or_default();
    assert!(
        said.contains("connects MB1:J1 and Case:J1 with 2 wires"),
        "{said}"
    );
    assert_eq!(h.state().assembly_docs[&k].report().findings, vec![]);

    show_3d(&mut h);
    let far = |t: &tr_ui::assembly_cables::Tube, p: [f64; 3]| {
        let ends = [t.points[0], t.points[t.points.len() - 1]];
        let d = |q: [f64; 3]| (0..3).map(|i| (q[i] - p[i]).powi(2)).sum::<f64>().sqrt();
        ends.map(d).into_iter().fold(f64::INFINITY, f64::min)
    };
    let tube = laid(&mut h, &k);
    assert!(tube.free && far(&tube, TOP) < 0.5, "{:?}", tube.points);

    // the part moves: the cable ends where it is now
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.select_part(part);
    h.run_steps(3);
    type_into(&mut h, "Placement X", "-75");
    let tube = laid(&mut h, &k);
    assert!(
        tube.free && far(&tube, [-75.0, 0.0, 60.45]) < 0.5,
        "{:?}",
        tube.points
    );

    // without its connector the cable is pulled out, and one undo step plugs it in again
    let text = |h: &App| {
        let doc = &h.state().assembly_docs[&k];
        doc.harness_ends_text(doc.assembly().harnesses().next().unwrap().id())
    };
    let plugged = text(&h);
    assert!(plugged.contains("Case:J1"), "{plugged}");
    press(&mut h, "Connector J1 remove");
    assert!(connectors(&h, &k, part).is_empty());
    assert!(!text(&h).contains("Case:J1"), "{}", text(&h));
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    assert_eq!(text(&h), plugged);
}

#[test]
fn name_pins_place_and_direction_are_typed_and_a_wrong_text_says_why() {
    let (mut h, k, part, _) = case("pc-typed");
    on_top(&mut h, &k);
    type_into(&mut h, "Connector J1 name", "Lead");
    type_into(&mut h, "Connector Lead pins", "+ -");
    type_into(&mut h, "Connector Lead Z", "0.2");
    let c = connectors(&h, &k, part)[0].clone();
    assert_eq!((c.designator.as_str(), c.at[2]), ("Lead", UNITS_PER_MM / 5));
    assert_eq!(c.pins().len(), 2, "{:?}", c.pins());
    press(&mut h, "Connector Lead direction");
    press(&mut h, "−X");
    assert_eq!(connectors(&h, &k, part)[0].out(), [-1_000_000_000, 0, 0]);
    type_into(&mut h, "Connector Lead X", "far");
    assert!(h
        .query_by_label("Not a length – type a number in mm, e.g. 20")
        .is_some());
    // a second one has a name of its own, and the name of the first is taken
    on_top(&mut h, &k);
    type_into(&mut h, "Connector J1 name", "Lead");
    let names: Vec<_> = connectors(&h, &k, part)
        .into_iter()
        .map(|c| c.designator)
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"J1".to_string()), "{names:?}");
}

/// Q-530 (4): a refused text stays in its field with the reason, as in the fields of the placement and the part.
#[test]
fn a_refused_text_stays_in_its_field_until_the_assembly_changes() {
    let (mut h, k, part, _) = case("pc-stays");
    on_top(&mut h, &k);
    let value = |h: &App, label: &str| {
        let field = h.get_by_role_and_label(egui::accesskit::Role::TextInput, label);
        field.value().unwrap_or_default()
    };
    let before = value(&h, "Connector J1 X");
    type_into(&mut h, "Connector J1 X", "far");
    h.run_steps(3);
    assert_eq!(value(&h, "Connector J1 X"), "far");
    assert!(h.query_by_label_contains("Not a length").is_some());
    let c = connectors(&h, &k, part)[0].clone();
    let doc = &h.state().assembly_docs[&k];
    let (text, why) = doc
        .connector_refusal(c.id(), tr_ui::assembly_part_connectors::Field::At(0))
        .unwrap();
    assert_eq!(text, "far");
    assert!(why.starts_with("Not a length"), "{why}");

    // a name used twice stays too
    on_top(&mut h, &k);
    type_into(&mut h, "Connector J2 name", "J1");
    h.run_steps(3);
    assert_eq!(value(&h, "Connector J2 name"), "J1");
    assert!(h.query_by_label_contains("used twice").is_some());

    // the next change of the assembly shows the stored values again
    type_into(&mut h, "Connector J1 pins", "1 2 3");
    h.run_steps(3);
    assert_eq!(value(&h, "Connector J1 X"), before);
    assert_eq!(value(&h, "Connector J2 name"), "J2");
    assert!(h.query_by_label_contains("Not a length").is_none());
}

#[test]
fn a_refused_text_is_told_when_ctrl_s_takes_it_and_nothing_is_saved() {
    let (mut h, k, part, _) = case("pc-save");
    on_top(&mut h, &k);
    on_top(&mut h, &k);
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.save().unwrap();
    let file = doc.path.clone();
    let before = std::fs::read(&file).unwrap();
    for (field, text, why) in [
        ("Connector J1 name", "J2", "connector 'J2' is used twice"),
        ("Connector J1 X", "far", "Not a length"),
    ] {
        // typed, not entered
        h.get_by_label(field).focus();
        h.run_steps(2);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run_steps(2);
        h.get_by_label(field).type_text(text);
        h.run_steps(2);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
        h.run_steps(3);
        assert!(h.query_by_label_contains(why).is_some(), "{field}: {why}");
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(connectors(&h, &k, part)[0].designator, "J1");
    }
}

#[test]
fn another_selection_or_view_ends_the_wait_for_a_click() {
    let (mut h, k, part, _) = case("pc-ends");
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let board = doc.rows()[0];
    doc.pick_connector_place(part, None);
    assert!(doc.connector_pick().is_some());
    doc.select_board(board);
    doc.select_part(part);
    assert!(doc.connector_pick().is_none());
    doc.pick_connector_place(part, None);
    doc.set_view_mode(ViewMode::Tables);
    doc.set_view_mode(ViewMode::View3d);
    assert!(doc.connector_pick().is_none());
}

/// The two wires of a motor go to two tags: each pin gets a place of its own.
#[test]
fn a_wire_ends_at_the_place_its_pin_was_given() {
    let (mut h, k, part, ends) = case("pc-wires");
    on_top(&mut h, &k);
    let plug = connectors(&h, &k, part)[0].id();
    press(&mut h, "Wire places of J1");
    press(&mut h, "Connector J1 pin 2 place");
    assert!(h
        .query_by_label("Click the place on Case where the wire of pin 2 ends · Escape stops")
        .is_some());
    let top = on_screen(&h, &k, TOP);
    click_at(&mut h, top);
    h.run_steps(3);
    let c = connectors(&h, &k, part)[0].clone();
    assert_eq!(c.pin_place("1"), None);
    assert_eq!(c.pin_place("2").unwrap()[2], 45 * UNITS_PER_MM / 100);
    type_into(&mut h, "Connector J1 pin 2 X", "7.5");
    type_into(&mut h, "Connector J1 pin 2 Y", "0.1");
    let c = connectors(&h, &k, part)[0].clone();
    let want = [
        75 * UNITS_PER_MM / 10,
        UNITS_PER_MM / 10,
        45 * UNITS_PER_MM / 100,
    ];
    assert_eq!(c.pin_place("2"), Some(want));
    type_into(&mut h, "Connector J1 pin 2 Z", "low");
    assert!(h.query_by_label_contains("Not a length").is_some());

    // the drawn wire and its length go there
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = vec![ends[0], plug];
    h.state_mut().assembly_run(&k, AsmCmd::ConnectHarness);
    show_3d(&mut h);
    let tube = laid(&mut h, &k);
    let doc = &h.state().assembly_docs[&k];
    let harness = doc.assembly().harnesses().next().unwrap().id();
    assert_eq!(tube.id.harness, harness);
    assert!(tube.free, "{:?}", tube.points);

    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.select_part(part);
    h.run_steps(3);
    press(&mut h, "Connector J1 pin 2 clear");
    assert_eq!(connectors(&h, &k, part)[0].pin_place("2"), None);
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    assert_eq!(connectors(&h, &k, part)[0].pin_place("2"), Some(want));
}
