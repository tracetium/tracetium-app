//! QUEUE Q-215 ph5 step (b) (spec docs/features Q-215 §7f.4): Properties of a board entry of a multi-board
//! assembly – the section Placement (X / Y / Z, Rotation X / Y / Z with the −90° / +90° buttons, Side up, Reset
//! Placement). Every change is one undo step; a text that is not taken stays in its field with the reason under
//! it and in the status bar; placing a board does not make the last check old. Synthetic board files only.
use super::assembly_connect::{board_project, disabled, harness, temp, Fp};
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::assembly::{Assembly, SideUp, Transform, ROTATION_ONE as ONE};
use tr_model::our_id::OurId;
use tr_ui::assembly_props::Field;
use tr_ui::TracetiumApp;

const MM: i64 = tr_model::units::UNITS_PER_MM;

/// An assembly "Sys" of the boards Main (MB1) and Psu (MB2). Returns the app, the key of the assembly and the
/// ids of the two board entries.
pub(super) fn two_boards(tag: &str) -> (TracetiumApp, String, OurId, OurId) {
    let dir = temp(tag);
    let fps = |d: &'static str| {
        [Fp {
            designator: d,
            key: Some("/a1"),
            system: true,
            pins: &[("1", "VIN"), ("2", "GND")],
        }]
    };
    let main = board_project(&dir.join("boards"), "Main", &fps("J1"));
    let psu = board_project(&dir.join("boards"), "Psu", &fps("J2"));
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    assert_eq!(app.assembly_add_board(&k, &main, None).unwrap(), "MB1");
    assert_eq!(app.assembly_add_board(&k, &psu, None).unwrap(), "MB2");
    let d = &app.assembly_docs[&k];
    let (b1, b2) = (
        d.board_by_designator("MB1").unwrap(),
        d.board_by_designator("MB2").unwrap(),
    );
    (app, k, b1, b2)
}

fn placement(h: &Harness<'static, TracetiumApp>, k: &str, id: OurId) -> (Transform, SideUp) {
    let b = h.state().assembly_docs[k].assembly().board(id).unwrap();
    (b.transform, b.side_up)
}

fn undo_label(h: &Harness<'static, TracetiumApp>, k: &str) -> Option<String> {
    h.state().assembly_docs[k].undo_label().map(str::to_string)
}

/// Replaces the text of the field with the accessible name `label` and leaves it with Enter.
pub(super) fn type_into(h: &mut Harness<'static, TracetiumApp>, label: &str, text: &str) {
    h.get_by_label(label).focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.get_by_label(label).type_text(text);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
}

/// The text the field with the accessible name `label` shows.
fn shown(h: &Harness<'static, TracetiumApp>, k: &str, id: OurId, f: Field) -> String {
    let s = h.state().assembly_docs[k].placement_shown(id).unwrap();
    let i = Field::ALL.iter().position(|x| *x == f).unwrap();
    s.texts[i].clone()
}

fn has_text_field(h: &Harness<'static, TracetiumApp>, value: &str) -> bool {
    h.query_all(by().role(Role::TextInput))
        .any(|n| n.value().as_deref() == Some(value))
}

#[test]
fn twenty_millimetres_up_and_two_quarter_turns_are_three_undo_steps_and_the_exact_file_text() {
    let (mut app, k, b1, b2) = two_boards("place");
    app.assembly_docs.get_mut(&k).unwrap().select_board(b2);
    let mut h = harness(app);
    let start = (Transform::IDENTITY, SideUp::Top);
    assert_eq!(placement(&h, &k, b2), start);

    // the Properties panel shows the selected board of the assembly: its files, the section Placement
    assert!(h.query_by_label("Board MB2").is_some());
    assert!(h.query_by_label("PLACEMENT").is_some());
    for f in Field::ALL {
        assert!(h.query_by_label(&f.name()).is_some(), "{f:?}");
    }
    assert!(h.query_by_label("Top").is_some());
    assert!(
        disabled(&h, "Reset Placement"),
        "nothing to reset on a board that was never placed"
    );
    let depth = |h: &Harness<'static, TracetiumApp>| h.state().assembly_docs[&k].ed.undo_depth();
    assert_eq!(depth(&h), 2, "the two Add Board Project steps");

    // Z 20 mm: one undo step, the field shows the unit
    type_into(&mut h, "Placement Z", "20");
    assert_eq!(undo_label(&h, &k).as_deref(), Some("Move MB2"));
    assert_eq!(depth(&h), 3);
    assert_eq!(
        placement(&h, &k, b2).0.origin,
        [0, 0, 20 * MM],
        "a bare number is millimetres"
    );
    assert_eq!(shown(&h, &k, b2, Field::ALL[2]), "20mm");
    assert!(has_text_field(&h, "20mm"));
    // the value shown typed again is no edit; another unit is taken
    type_into(&mut h, "Placement Z", "20 mm");
    assert_eq!(depth(&h), 3);
    type_into(&mut h, "Placement X", "0.5in");
    assert_eq!(depth(&h), 4);
    assert_eq!(placement(&h, &k, b2).0.origin, [127 * MM / 10, 0, 20 * MM]);
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(2);
    assert_eq!(depth(&h), 3);

    // +90° about X twice: two undo steps, the exact matrix of half a turn, the bottom side is up
    h.get_by_label("Rotate +90° about X").click();
    h.run_steps(3);
    assert_eq!(
        undo_label(&h, &k).as_deref(),
        Some("Rotate MB2 90° about X")
    );
    h.get_by_label("Rotate +90° about X").click();
    h.run_steps(3);
    assert_eq!(depth(&h), 5);
    let placed = Transform {
        origin: [0, 0, 20 * MM],
        rotation: [[ONE, 0, 0], [0, -ONE, 0], [0, 0, -ONE]],
    };
    assert_eq!(placement(&h, &k, b2), (placed, SideUp::Bottom));
    assert_eq!(placement(&h, &k, b1), start, "the other board stays");
    assert_eq!(shown(&h, &k, b2, Field::ALL[3]), "180°");
    assert!(h.query_by_label("Bottom").is_some());
    assert!(!disabled(&h, "Reset Placement"));

    // the file text holds the integers and reads back as the same document
    let text = h.state().assembly_docs[&k].assembly().to_text().unwrap();
    assert!(text.contains("\"origin\": [0, 0, 2000000000]"), "{text}");
    assert!(text.contains("\"side_up\": \"bottom\""));
    assert_eq!(
        &Assembly::from_text(&text).unwrap(),
        h.state().assembly_docs[&k].assembly()
    );

    // −90° is the turn back; a free angle is one step "Rotate MB2" and the other two fields keep their numbers
    h.get_by_label("Rotate −90° about X").click();
    h.run_steps(3);
    assert_eq!(
        undo_label(&h, &k).as_deref(),
        Some("Rotate MB2 −90° about X")
    );
    assert_eq!(shown(&h, &k, b2, Field::ALL[3]), "90°");
    type_into(&mut h, "Rotation Z angle", "33,5");
    assert_eq!(undo_label(&h, &k).as_deref(), Some("Rotate MB2"));
    assert_eq!(depth(&h), 7);
    assert_eq!(
        [3, 4, 5].map(|i| shown(&h, &k, b2, Field::ALL[i])),
        ["90°", "0°", "33.5°"]
    );
    placement(&h, &k, b2).0.check().unwrap();
    // the angle shown typed again (with the sign of degrees, a full turn more) is no edit
    type_into(&mut h, "Rotation Z angle", "33.5°");
    type_into(&mut h, "Rotation Z angle", "393.5");
    assert_eq!(depth(&h), 7);

    // Reset Placement: one undo step back to the start; Undo brings the placement back
    let before_reset = placement(&h, &k, b2);
    h.get_by_label("Reset Placement").click();
    h.run_steps(3);
    assert_eq!(undo_label(&h, &k).as_deref(), Some("Reset Placement MB2"));
    assert_eq!(depth(&h), 8);
    assert_eq!(placement(&h, &k, b2), start);
    assert!(disabled(&h, "Reset Placement"));
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(2);
    assert_eq!(placement(&h, &k, b2), before_reset);
    assert!(has_text_field(&h, "33.5°"));
}

#[test]
fn a_text_that_is_not_taken_stays_in_the_field_with_the_reason_under_it_and_in_the_status_bar() {
    let (mut app, k, _, b2) = two_boards("refuse");
    app.assembly_docs.get_mut(&k).unwrap().select_board(b2);
    let mut h = harness(app);
    let before = h.state().assembly_docs[&k].assembly().clone();
    let revision = h.state().assembly_docs[&k].ed.revision();
    let unchanged = |h: &Harness<'static, TracetiumApp>| {
        let d = &h.state().assembly_docs[&k];
        d.assembly() == &before && d.ed.revision() == revision
    };

    // not a number
    let not_a_length = "Not a length – type a number in mm or with a unit, e.g. 20 or 0.5in";
    type_into(&mut h, "Placement X", "abc");
    assert!(unchanged(&h));
    assert!(has_text_field(&h, "abc"), "the typed text stays");
    assert!(h.query_by_label(not_a_length).is_some());
    assert!(h
        .query_by_label(&format!("MB2 Placement X \"abc\": {not_a_length}"))
        .is_some());

    // out of range: further than 10 m
    type_into(&mut h, "Placement X", "10000.001");
    assert!(unchanged(&h));
    assert!(has_text_field(&h, "10000.001"));
    let far = format!(
        "Not taken – {}",
        tr_model::assembly::check_origin([tr_model::assembly::PLACEMENT_LIMIT + 1, 0, 0])
            .unwrap_err()
    );
    let far = far.as_str();
    assert!(far.contains("10 000 mm"), "{far}");
    assert!(h.query_by_label(far).is_some(), "{far}");
    assert!(h.query_by_label(not_a_length).is_none());

    // an angle that is not a number, in another field: the one refusal shown moves there
    type_into(&mut h, "Rotation Y angle", "ninety");
    assert!(unchanged(&h));
    let not_an_angle = "Not an angle – type degrees, e.g. 90 or -45.5";
    assert!(h.query_by_label(not_an_angle).is_some());
    assert!(h
        .query_by_label(&format!("MB2 Rotation Y \"ninety\": {not_an_angle}"))
        .is_some());
    assert!(h.query_by_label(far).is_none());
    assert!(has_text_field(&h, "ninety"));

    // a text that is taken clears it: the limit itself is a place
    type_into(&mut h, "Rotation Y angle", "-90");
    assert!(h.query_by_label(not_an_angle).is_none());
    assert!(!has_text_field(&h, "ninety"));
    type_into(&mut h, "Placement X", "-10000");
    let d = &h.state().assembly_docs[&k];
    assert_eq!(
        d.assembly().board(b2).unwrap().transform.origin,
        [-10_000 * MM, 0, 0]
    );
    assert!(d.placement_status().is_none());
    assert_eq!(d.ed.undo_depth(), 4);

    // Enter and Delete typed into a field are the field's: the selected row is neither renamed nor removed
    let d = &h.state().assembly_docs[&k];
    assert!(d.rename.is_none() && d.confirm_remove.is_none());
    h.get_by_label("Placement Z").focus();
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    let d = &h.state().assembly_docs[&k];
    assert!(d.rename.is_none() && d.confirm_remove.is_none());
    assert!(d.assembly().board(b2).is_some());
    assert_eq!(d.ed.undo_depth(), 4);

    // a refusal does not outlive an Undo or another selection
    type_into(&mut h, "Placement Y", "x");
    assert!(h.state().assembly_docs[&k].placement_status().is_some());
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(2);
    assert!(h.state().assembly_docs[&k].placement_status().is_none());
    assert!(!has_text_field(&h, "x"));
}

#[test]
fn placing_a_board_keeps_the_last_check_current_and_properties_stay_on_the_assembly() {
    let (mut app, k, b1, b2) = two_boards("check");
    app.assembly_check(&k);
    assert!(app.assembly_docs[&k].check_is_current());
    app.assembly_docs.get_mut(&k).unwrap().clear_selection();
    let mut h = harness(app);

    // nothing selected: the boards are offered as buttons; one click selects
    assert!(h.query_by_label("Nothing selected").is_some());
    assert!(h.query_by_label("Placement X").is_none());
    h.get_by_label("Select board MB2").click();
    h.run_steps(3);
    assert_eq!(h.state().assembly_docs[&k].selected, Some(b2));
    assert!(h.query_by_label("Board MB2").is_some());

    // the Properties panel has the keyboard now and still shows the board of the assembly
    h.get_by_label("Placement X").click();
    h.run_steps(3);
    assert_eq!(h.state().props_assembly.as_deref(), Some(k.as_str()));
    type_into(&mut h, "Placement X", "12.5");
    h.get_by_label("Rotate +90° about Z").click();
    h.run_steps(3);
    let d = &h.state().assembly_docs[&k];
    let t = d.assembly().board(b2).unwrap().transform;
    assert_eq!(t.origin, [125 * MM / 10, 0, 0]);
    assert_eq!(t.rotation, [[0, -ONE, 0], [ONE, 0, 0], [0, 0, ONE]]);
    assert!(
        d.check_is_current(),
        "the check does not look at the placement"
    );

    // Assembly › Board Placement… is greyed with the reason while no board is selected
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .clear_selection();
    h.run_steps(2);
    h.get_by_label("Assembly").click();
    h.run_steps(3);
    assert!(disabled(&h, "Board Placement…"));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .select_board(b1);
    h.run_steps(2);
    h.get_by_label("Assembly").click();
    h.run_steps(3);
    assert!(!disabled(&h, "Board Placement…"));
    h.get_by_label("Board Placement…").click();
    h.run_steps(4);
    assert!(h.query_by_label("Board MB1").is_some());
    assert!(h.query_by_label("Placement X").is_some());

    // the row of the Boards table has the same way: right-click › Placement… selects it and shows Properties
    h.get_by_label("MB2").click_secondary();
    h.run_steps(3);
    h.get_by_label("Placement…").click();
    h.run_steps(4);
    assert_eq!(h.state().assembly_docs[&k].selected, Some(b2));
    assert!(h.query_by_label("Board MB2").is_some());

    // the assembly closed: the panel is back to what it shows without one
    let app = h.state_mut();
    app.props_assembly = Some(k.clone());
    app.assembly_docs.remove(&k);
    h.run_steps(3);
    assert!(h.state().props_assembly.is_none());
    assert!(h.query_by_label("Placement X").is_none());
}

/// QUEUE Q-323 (reviews/Q-215.ph5-d.ux-review.md #3, #6): a placement field is wide enough for `20mm` at the
/// default panel width with the quarter-turn buttons still in the panel, and Ctrl+S while a typed text is still in
/// the field (not entered) takes that text first – the file has it, the assembly is not modified afterwards. A
/// text that is not taken is not saved over: it stays refused with the reason and the assembly stays modified.
#[test]
fn placement_fields_fit_their_text_and_ctrl_s_takes_a_text_not_entered_yet() {
    let (mut app, k, _b1, b2) = two_boards("props-ctrl-s");
    app.assembly_docs.get_mut(&k).unwrap().select_board(b2);
    app.save_assembly(&k);
    let mut h = harness(app);
    h.run_steps(4);
    let z = h.get_by_label("Placement Z").rect();
    assert!(
        z.width() >= tr_ui::assembly_props::FIELD_MIN_WIDTH,
        "field {} px wide",
        z.width()
    );
    let turn = h.get_by_label("Rotate +90° about X").rect();
    let panel = h.get_by_label("Reset Placement").rect();
    assert!(
        turn.left() > z.left(),
        "the button stays right of the field"
    );
    assert!(
        turn.right() <= h.ctx.content_rect().right() && panel.left() < turn.left(),
        "on screen"
    );

    // typed, not entered, Ctrl+S
    h.get_by_label("Placement Z").focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.get_by_label("Placement Z").type_text("20");
    h.run_steps(2);
    assert_eq!(
        placement(&h, &k, b2).0.origin[2],
        0,
        "not taken before Enter"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run_steps(4);
    assert_eq!(placement(&h, &k, b2).0.origin[2], 20 * MM);
    assert!(!h.state().assembly_docs[&k].is_dirty(), "saved");
    let file =
        Assembly::from_text(&std::fs::read_to_string(&h.state().assembly_docs[&k].path).unwrap())
            .unwrap();
    assert_eq!(file.board(b2).unwrap().transform.origin[2], 20 * MM);
    assert_eq!(shown(&h, &k, b2, Field::ALL[2]), "20mm");
    assert_eq!(undo_label(&h, &k).as_deref(), Some("Move MB2"));
    // leaving the field afterwards makes no second step
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(!h.state().assembly_docs[&k].is_dirty());

    // a text that is not taken: no save, the reason is shown
    h.get_by_label("Placement X").focus();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.get_by_label("Placement X").type_text("abc");
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run_steps(4);
    let st = h.state().assembly_docs[&k].placement_status();
    assert!(
        st.as_deref()
            .is_some_and(|s| s.starts_with("MB2 Placement X \"abc\": Not a length")),
        "{st:?}"
    );
    let file =
        Assembly::from_text(&std::fs::read_to_string(&h.state().assembly_docs[&k].path).unwrap())
            .unwrap();
    assert_eq!(file.board(b2).unwrap().transform.origin[0], 0);
}

/// QUEUE Q-323 (reviews/Q-215.ph5-d.ux-review.md #5): File › Save All is enabled when the only modified document
/// is an assembly, and it writes that assembly.
#[test]
fn save_all_is_enabled_by_a_modified_assembly_alone_and_saves_it() {
    let (mut app, k, _b1, b2) = two_boards("props-save-all");
    app.save_assembly(&k);
    app.assembly_docs
        .get_mut(&k)
        .unwrap()
        .turn_board(b2, tr_model::assembly::Axis::X, 1)
        .unwrap();
    assert!(
        app.dirty_documents().is_empty(),
        "no project document is modified"
    );
    let mut h = harness(app);
    h.run_steps(2);
    assert!(h.state().assembly_docs[&k].is_dirty());
    h.get_by_label("File").click();
    h.run_steps(3);
    assert!(!disabled(&h, "Save All"));
    h.get_by_label("Save All").click();
    h.run_steps(3);
    assert!(!h.state().assembly_docs[&k].is_dirty());
    let file =
        Assembly::from_text(&std::fs::read_to_string(&h.state().assembly_docs[&k].path).unwrap())
            .unwrap();
    assert_eq!(
        file.board(b2).unwrap().transform,
        Transform::IDENTITY.quarter_turned(tr_model::assembly::Axis::X, 1)
    );
}
