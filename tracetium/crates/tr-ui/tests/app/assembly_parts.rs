//! Mechanical parts of an assembly: Add Mechanical Part, the table, Properties, the 3D view and collisions.
use super::assembly_3d::{click_at, show_3d, value};
use super::assembly_connect::harness;
use super::assembly_props::{two_boards, type_into};
use egui_kittest::kittest::Queryable;
use std::path::PathBuf;
use tr_model::our_id::OurId;
use tr_ui::assembly_cmds::AsmCmd;
use tr_ui::assembly_parts::Field;
use tr_ui::TracetiumApp;

/// A box of 1.6 × 0.8 × 0.45 mm, centred over the origin, standing on Z 0.
pub(super) const BOX: &[u8] = include_bytes!("../../../tr-io-refeda/src/sample_box.step");

/// Two boards and the folder of the assembly with `parts/Case.step` in it.
pub(super) fn with_case(tag: &str) -> (TracetiumApp, String, [OurId; 2], PathBuf) {
    let (app, k, b1, b2) = two_boards(tag);
    let dir = app.assembly_docs[&k].dir();
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::write(dir.join("parts/Case.step"), BOX).unwrap();
    (app, k, [b1, b2], dir)
}

#[test]
fn a_step_file_becomes_a_part_and_every_change_is_one_undo_step() {
    let (mut app, k, boards, dir) = with_case("part-add");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let not_there = doc.add_part_file(&dir.join("None.step")).unwrap_err();
    assert!(not_there.contains("is not there"), "{not_there}");
    assert!(doc
        .add_part_file(&dir.join("Sys.TrMbd"))
        .unwrap_err()
        .contains("STEP"));

    let id = doc.add_part_file(&dir.join("parts/Case.step")).unwrap();
    assert_eq!(doc.undo_label(), Some("Add Part Case"));
    assert_eq!(doc.selected_part(), Some(id));
    assert_eq!(doc.assembly().part(id).unwrap().file, "parts/Case.step");
    // the commands of a board are not for a part
    assert!(!AsmCmd::RemoveBoard.enabled(doc) && !AsmCmd::OpenBoard.enabled(doc));
    assert!(AsmCmd::RemovePart.enabled(doc) && AsmCmd::BoardPlacement.enabled(doc));
    // the same file once more has a name of its own and lies where the selected part lies
    let place = [150, 80, 40].map(|mm| mm * tr_model::units::UNITS_PER_MM);
    doc.ed.set_origin(id, place).unwrap();
    let twin = doc.add_part_file("parts/Case.step".as_ref()).unwrap();
    assert_eq!(doc.assembly().part(twin).unwrap().designator, "Case 2");
    assert_eq!(doc.assembly().part(twin).unwrap().transform.origin, place);

    let part = |doc: &tr_ui::assembly_doc::AssemblyDoc| doc.assembly().part(id).unwrap().clone();
    assert!(doc.set_part_text(id, Field::Name, "Case 2").is_err());
    doc.set_part_text(id, Field::Name, "Chassis").unwrap();
    assert_eq!(doc.undo_label(), Some("Rename Part Case"));
    doc.set_part_text(id, Field::Colour, "#c04020").unwrap();
    assert_eq!(part(doc).colour, Some([0xc0, 0x40, 0x20]));
    assert!(doc.set_part_text(id, Field::Colour, "rust").is_err());
    doc.set_part_text(id, Field::Opacity, "40").unwrap();
    assert!(doc.set_part_text(id, Field::Opacity, "0").is_err());
    assert_eq!(part(doc).opacity, 40);
    doc.undo();
    assert_eq!(part(doc).opacity, 100);
    doc.set_part_text(id, Field::Colour, "").unwrap();
    assert_eq!(part(doc).colour, None);

    doc.select_part(id);
    doc.remove_selected_part().unwrap();
    assert_eq!((doc.part_rows(), doc.selected), (vec![twin], None));
    assert!(dir.join("parts/Case.step").is_file());
    doc.select_board(boards[0]);
    assert!(!AsmCmd::RemovePart.enabled(doc) && AsmCmd::RemoveBoard.enabled(doc));
}

#[test]
fn a_part_is_drawn_picked_and_moved_in_the_3d_view_and_stops_at_a_board() {
    let (mut app, k, [_, b2], dir) = with_case("part-3d");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.ed
        .set_origin(b2, [0, 0, 40 * tr_model::units::UNITS_PER_MM])
        .unwrap();
    let id = doc.add_part_file(&dir.join("parts/Case.step")).unwrap();
    doc.set_part_text(id, Field::Colour, "#ff0000").unwrap();
    doc.set_part_text(id, Field::Opacity, "50").unwrap();
    let mut h = harness(app);
    let shown = show_3d(&mut h);
    assert!(shown.starts_with("2 boards, bounds"), "{shown}");
    assert!(shown.contains(", 1 mechanical part ·"), "{shown}");
    let v = &h.state().assembly_docs[&k].view3d;
    let scene = v.scene().unwrap();
    let last = scene.parts[2];
    assert_eq!((scene.parts[0].alpha, last.alpha), (1.0, 0.5));
    assert_eq!(scene.tris[last.start..last.end].len(), 12);
    let colour = scene.tris[last.start].color;
    assert_eq!((colour[1], colour[2]), (0.0, 0.0));

    // the part goes to a free place beside the boards; a click there selects it, not a board
    assert!(h.query_by_label("Part Case").is_some());
    type_into(&mut h, "Placement X", "-60");
    type_into(&mut h, "Placement Z", "60");
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    assert_eq!(doc.undo_label(), Some("Move Case"));
    doc.select_board(b2);
    h.run_steps(3);
    let at = {
        let v = &h.state().assembly_docs[&k].view3d;
        let rect = h.get_by_label(tr_ui::assembly_3d::VIEW_LABEL).rect();
        v.camera.unwrap().project([-60.0, 0.0, 60.2], rect).0
    };
    click_at(&mut h, at);
    assert_eq!(h.state().assembly_docs[&k].selected, Some(id));

    // down onto the upper board it stops
    let boxes = h.state().assembly_docs[&k].view3d.boxes().to_vec();
    let on = boxes.iter().find(|b| b.id == b2).unwrap();
    let mid = [0, 1].map(|i| ((on.min[i] + on.max[i]) / 2.0).to_string());
    for (field, text) in [
        ("Placement X", mid[0].as_str()),
        ("Placement Y", mid[1].as_str()),
        ("Placement Z", "40.5"),
    ] {
        type_into(&mut h, field, text);
    }
    let doc = &h.state().assembly_docs[&k];
    let z = doc.assembly().part(id).unwrap().transform.origin[2];
    let note = doc.placement_note(id).unwrap_or_default().to_string();
    assert!(z > 41 * tr_model::units::UNITS_PER_MM, "{z}");
    assert!(
        note.contains("Case – MB2 board") || note.contains("Case – MB2 J2"),
        "{note}"
    );
}

#[test]
fn the_window_adds_one_part_after_another_and_a_missing_file_is_named() {
    let (app, k, _, dir) = with_case("part-window");
    let mut h = harness(app);
    h.run_steps(3);
    h.get_by_label("+ Add Mechanical Part…").click();
    h.run_steps(3);
    h.get_by_label("parts/Case.step").click();
    h.run_steps(3);
    assert!(h.query_by_label("Added Case").is_some());
    // the window is still open for the next one
    type_into(&mut h, "STEP file path", "parts/Case.step");
    assert!(h.query_by_label("Added Case 2").is_some());
    h.get_by_label("Close").click();
    h.run_steps(3);
    assert!(h.query_by_label("Mechanical Parts (2)").is_some());
    // its row, not the title of Properties
    h.get_all_by_label("Part Case 2").next().unwrap().click();
    h.run_steps(3);
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    assert!(h.query_by_label("Mechanical Parts (1)").is_some());

    std::fs::remove_file(dir.join("parts/Case.step")).unwrap();
    h.state_mut().assembly_run(&k, AsmCmd::ReloadBoards);
    h.run_steps(3);
    assert!(h.query_by_label("file missing").is_some());
    show_3d(&mut h);
    assert!(h.query_by_label("Case: part not read").is_some());
    assert!(value(&h).contains("1 not read"));

    // a file that is there and is no STEP file: the table says so as well
    std::fs::write(dir.join("parts/Case.step"), "no STEP file").unwrap();
    h.state_mut().assembly_run(&k, AsmCmd::ReloadBoards);
    show_3d(&mut h);
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.set_view_mode(tr_ui::assembly_canvas::ViewMode::Tables);
    h.run_steps(3);
    assert!(h.query_by_label("not read").is_some());
    assert!(h.query_by_label("file missing").is_none());
}
