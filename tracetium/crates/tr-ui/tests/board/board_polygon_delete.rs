//! RUNBOOK §4g gap 8d [UX-BASE board polygon edit] slice 1 – a polygon pour selected by a click in its area is deleted
//! by Delete / Edit › Delete (the pour and its fill, ONE undo step "Delete", Ctrl+Z / Ctrl+Y), Edit › Cut takes it
//! onto the board clipboard (QUEUE Q-023: ONE undo step "Cut", Ctrl+Z brings it back), File › Save drops the Polygons6
//! record and its fill records (read back: no polygon, no record pointing at a polygon).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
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

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn selected(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::PolygonId> {
    h.state().selected_polygons(DOC)
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

#[test]
fn delete_selected_polygon_pour_undo_save() {
    let dir = std::env::temp_dir().join(format!("tr-ui-poly-del-{}", std::process::id()));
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
    assert_eq!(b0.polygons().len(), 1);
    let poly = b0.polygons().iter().next().unwrap().clone();
    // a free spot inside the GND pour selects the polygon
    click(&mut h, view.to_screen(p(149.6063, 129.9213)));
    assert_eq!(selected(&h), vec![poly.id], "pour selected");
    let d0 = depth(&mut h);
    // Ctrl+X (Q-023): the pour goes onto the board clipboard and off the board, ONE undo step; Ctrl+Z brings it back
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::X);
    h.run();
    // Q-144: Ctrl+X waits for the reference point – the pour's first outline corner (its default anchor)
    assert_eq!(
        board(&h).polygons().len(),
        1,
        "Ctrl+X waits for the reference point"
    );
    ref_click(&mut h, view.to_screen(poly.outline.vertices[0].p));
    assert!(board(&h).polygons().is_empty(), "cut takes the pour");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step Cut");
    assert_eq!(
        h.state().board_clipboard.polygons.len(),
        1,
        "on the clipboard"
    );
    assert_eq!(
        h.state().board_clipboard.polygons[0].0,
        poly,
        "copied whole"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(
        board(&h).polygons().len(),
        1,
        "Ctrl+Z restores the cut pour"
    );
    assert_eq!(depth(&mut h), d0);
    // Delete removes it (one undo step)
    click(&mut h, view.to_screen(p(149.6063, 129.9213)));
    assert_eq!(selected(&h), vec![poly.id]);
    key(&mut h, egui::Key::Delete);
    assert!(board(&h).polygons().is_empty(), "pour deleted");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert!(selected(&h).is_empty(), "selection cleared");
    // Ctrl+Z restores the pour with its fill, Ctrl+Y deletes it again
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    let back = board(&h);
    assert_eq!(back.polygons().len(), 1);
    assert_eq!(
        back.polygons().iter().next().unwrap(),
        &poly,
        "restored as it was"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert!(board(&h).polygons().is_empty(), "redone");
    // Ctrl+Z, select again, Edit › Delete
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    click(&mut h, view.to_screen(p(149.6063, 129.9213)));
    assert_eq!(selected(&h), vec![poly.id]);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Delete  Del").click();
    h.run();
    assert!(board(&h).polygons().is_empty(), "Edit › Delete");
    // save → read back
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (rb, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(rb.polygons().is_empty(), "no polygon after reading back");
    assert_eq!(rb.regions().len(), b0.regions().len(), "free regions kept");
    assert_eq!(rb.tracks().len(), b0.tracks().len(), "tracks kept");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-144 (P-pcb-0512): a board Cut / Copy waits for the reference point – a press + release at `pos`.
fn ref_click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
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
