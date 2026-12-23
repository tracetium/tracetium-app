//! RUNBOOK §4g gap 7b [UX-BASE board clipboard components]: on a board, a selected component (click on one of its
//! pads) is copied whole by Ctrl+C / Edit › Copy; Ctrl+V pastes a copy with every pad / track / text / body it owns,
//! its reference point at the cursor, the next free designator (R1 → R2 …), nets by name, one undo step "Paste", the
//! copy selected; Edit › Paste from the menu lands 1 mm right / 1 mm down; File › Save writes the copies and the file
//! reads back with them (PcbDoc writer: component copy records).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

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

fn ctrl(h: &mut Harness<'static, TracetiumApp>, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run();
}

#[test]
fn ctrl_c_ctrl_v_pastes_a_component_with_its_parts_and_save_keeps_it() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-comp-clip-{}-{:?}",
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
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let r1 = b0
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap()
        .clone();
    let parts0 = b0.component_parts(r1.id);
    let (nc0, np0) = (b0.components().len(), b0.pads().len());
    // click pad 1 of R1 → R1 is selected; Ctrl+C copies it (nothing changes)
    click(&mut h, view.to_screen(Point::new(mil(570.0), mil(600.0))));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(r1.id.0)]);
    ctrl(&mut h, egui::Key::C);
    assert_eq!(board(&h).components().len(), nc0, "copy changes nothing");
    let d0 = depth(&mut h);
    // 10 mm above, Ctrl+V: a copy with the next free designator, its reference point at the cursor
    let target = Point::new(r1.position.x, r1.position.y + mm(10.0));
    h.hover_at(view.to_screen(target));
    h.run();
    ctrl(&mut h, egui::Key::V);
    // QUEUE Q-022: the copy floats on the cursor; the click places it
    click(&mut h, view.to_screen(target));
    let b1 = board(&h);
    assert_eq!(b1.components().len(), nc0 + 1, "Ctrl+V adds one component");
    let c = b1.components().iter().last().unwrap().clone();
    let taken: std::collections::HashSet<String> = b0
        .components()
        .iter()
        .map(|x| x.designator.clone())
        .collect();
    assert_eq!(c.designator, tr_edit::next_free_designator("R1", &taken));
    assert_ne!(c.designator, "R1");
    assert!(
        (c.position.x - target.x).abs() <= mm(0.1) && (c.position.y - target.y).abs() <= mm(0.1),
        "pasted at the cursor: {:?} vs {:?}",
        c.position,
        target
    );
    assert_eq!(
        (c.footprint.as_str(), c.rotation, c.side),
        (r1.footprint.as_str(), r1.rotation, r1.side)
    );
    let parts = b1.component_parts(c.id);
    assert_eq!(parts.len(), parts0.len(), "every part copied");
    assert_eq!(b1.pads().len(), np0 + parts0.pads.len());
    let d = c.position - r1.position;
    for (a, o) in parts.pads.iter().zip(&parts0.pads) {
        assert_eq!(a.position, o.position + d, "pad moved with the copy");
        assert_eq!((&a.name, a.net), (&o.name, o.net), "pad name / net kept");
    }
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert_eq!(
        selection(&h),
        vec![tr_model::ObjectId(c.id.0)],
        "the copy is selected"
    );
    ctrl(&mut h, egui::Key::Z);
    assert_eq!(board(&h).components().len(), nc0, "Ctrl+Z removes the copy");
    ctrl(&mut h, egui::Key::Y);
    assert_eq!(
        board(&h).components().len(),
        nc0 + 1,
        "Ctrl+Y brings it back"
    );
    // Edit › Copy / Edit › Paste from the menu on the selected copy: a third one, another designator
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Copy  Ctrl+C").click();
    h.run();
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Paste  Ctrl+V").click();
    h.run();
    // QUEUE Q-022: the menu paste floats 1 mm right / 1 mm down of the copied R2 until a click places it
    click(
        &mut h,
        view.to_screen(Point::new(c.position.x + mm(1.0), c.position.y - mm(1.0))),
    );
    let b2 = board(&h);
    assert_eq!(
        b2.components().len(),
        nc0 + 2,
        "Edit › Paste adds another copy"
    );
    let des: std::collections::HashSet<String> = b2
        .components()
        .iter()
        .map(|x| x.designator.clone())
        .collect();
    assert_eq!(des.len(), nc0 + 2, "designators stay unique");
    // File › Save → the file reads back with both copies (PcbDoc writer: component copies)
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        back.components().len(),
        nc0 + 2,
        "saved file has the copies"
    );
    for x in b2.components().iter() {
        let y = back
            .components()
            .iter()
            .find(|y| y.designator == x.designator)
            .unwrap_or_else(|| panic!("{} in the file", x.designator));
        assert_eq!(
            (y.position, y.rotation),
            (x.position, x.rotation),
            "{}",
            x.designator
        );
        assert_eq!(
            back.component_parts(y.id).len(),
            b2.component_parts(x.id).len()
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
