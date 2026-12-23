//! QUEUE Q-023: polygon pours on the board clipboard and the Polygon Pour Manager.
//! - Ctrl+C on a selected pour, Ctrl+V floats the copy, a click places it: ONE undo step "Paste" with the copy poured
//!   at its new place (outline moved, same layer / net / settings, a free name, last in the pour order, own copper).
//! - Tools › Polygon Pours › Polygon Manager…: the grid lists both pours with the pasted one selected; Move Up puts it
//!   first in the pour order, Locking › Lock Selected, Violations › Ignore Violations All, a cleared Name + Enter turns
//!   Auto Naming on; nothing changes on the board until OK, which is ONE undo step "Polygon Manager"; Cancel drops
//!   waiting changes; File › Save writes POURINDEX / LOCKED / IGNOREVIOLATIONS of both pours (read back).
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

fn undo_label(h: &mut Harness<'static, TracetiumApp>) -> Option<String> {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_label()
        .map(str::to_string)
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

fn double_click_at(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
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
    h.run();
}

fn ctrl(h: &mut Harness<'static, TracetiumApp>, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run();
}

fn menu(h: &mut Harness<'static, TracetiumApp>, path: &[&str]) {
    for p in path {
        // a submenu button carries an arrow after its text
        match h.query_by_label(p) {
            Some(n) => n.click(),
            None => h.get_by_label_contains(p).click(),
        }
        h.run();
    }
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

#[test]
fn copy_paste_pour_then_manager_order_lock_ignore_save() {
    let dir = std::env::temp_dir().join(format!("tr-ui-pour-mgr-{}", std::process::id()));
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
    let src = b0.polygons().iter().next().unwrap().clone();
    // select the GND pour, copy it
    click(&mut h, view.to_screen(p(149.6063, 129.9213)));
    assert_eq!(h.state().selected_polygons(DOC), vec![src.id]);
    ctrl(&mut h, egui::Key::C);
    // Q-144: the reference point = the pour's first outline corner (its default anchor)
    ref_click(&mut h, view.to_screen(src.outline.vertices[0].p));
    assert_eq!(
        h.state().board_clipboard.polygons.len(),
        1,
        "the pour is on the clipboard"
    );
    let d0 = depth(&mut h);
    // paste: the clipboard anchor (first corner 78.74, 78.74 mil) follows the cursor; the click places it at (300, 300)
    let target = p(300.0, 300.0);
    h.hover_at(view.to_screen(target));
    h.run();
    ctrl(&mut h, egui::Key::V);
    click(&mut h, view.to_screen(target));
    let b1 = board(&h);
    assert_eq!(b1.polygons().len(), 2, "one pour added");
    assert_eq!(depth(&mut h), d0 + 1, "ONE undo step");
    assert_eq!(undo_label(&mut h).as_deref(), Some("Paste"));
    let copy = b1
        .polygons()
        .iter()
        .find(|q| q.id != src.id)
        .unwrap()
        .clone();
    let d = copy.outline.vertices[0].p - src.outline.vertices[0].p;
    assert!(
        (d.x - mil(221.26)).abs() <= mil(4.0) && (d.y - mil(221.26)).abs() <= mil(4.0),
        "moved onto the cursor: {d:?}"
    );
    for (a, b) in copy.outline.vertices.iter().zip(&src.outline.vertices) {
        assert_eq!(a.p - b.p, d, "same shape");
    }
    assert_eq!(
        (copy.layer, copy.net),
        (src.layer, src.net),
        "same layer and net"
    );
    assert_eq!(copy.name, format!("{}_1", src.name), "a free name");
    assert_eq!(
        copy.settings.priority,
        src.settings.priority + 1,
        "last in the pour order"
    );
    let fill = copy.fill.clone().expect("poured at the new place");
    assert!(!fill.is_empty());
    let moved: Vec<tr_model::Shape> = src
        .fill
        .clone()
        .unwrap_or_default()
        .iter()
        .map(|s| {
            let mut s = s.clone();
            for c in std::iter::once(&mut s.outer).chain(s.holes.iter_mut()) {
                *c = c.translated(d);
            }
            s
        })
        .collect();
    assert_ne!(fill, moved, "own copper, not the source's copper moved");
    assert_eq!(
        h.state().selected_polygons(DOC),
        vec![copy.id],
        "the copy is selected"
    );

    // ── Polygon Pour Manager ──
    menu(&mut h, &["Tools", "Polygon Pours", "Polygon Manager…"]);
    let m = h.state().pour_manager.clone().expect("window open");
    assert_eq!(m.rows.len(), 2);
    assert_eq!(
        m.selected,
        vec![copy.id],
        "the board's selection comes along"
    );
    h.get_by_label(&format!("{}. {}", 2, copy.name)).click();
    h.run();
    h.get_by_label("Move Up").click();
    h.run();
    menu(&mut h, &["Locking", "Lock Selected"]);
    menu(&mut h, &["Violations", "Ignore Violations All"]);
    // a cleared name + Enter: Auto Naming
    let at = h.get_by_label(&src.name).rect().center();
    double_click_at(&mut h, at);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.key_press(egui::Key::Backspace);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(depth(&mut h), d0 + 1, "nothing applied before OK");
    assert!(h.state().pour_manager.as_ref().unwrap().pending());
    h.get_by_label("OK").click();
    h.run();
    assert!(h.state().pour_manager.is_none(), "OK closes");
    assert_eq!(depth(&mut h), d0 + 2, "ONE undo step");
    assert_eq!(undo_label(&mut h).as_deref(), Some("Polygon Manager"));
    let b2 = board(&h);
    let (s2, c2) = (b2.polygon(src.id).unwrap(), b2.polygon(copy.id).unwrap());
    assert_eq!(
        (c2.settings.priority, s2.settings.priority),
        (0, 1),
        "the copy pours first"
    );
    assert!(c2.flags.locked && !s2.flags.locked, "Lock Selected");
    assert!(
        c2.ignore_violations && s2.ignore_violations,
        "Ignore Violations All"
    );
    assert!(s2.auto_name, "cleared name = Auto Naming");
    assert_eq!(s2.name, "GND_L02_P000", "named by the scheme");
    assert!(
        s2.fill.is_some() && c2.fill.is_some(),
        "poured again in the new order"
    );
    // Cancel drops waiting changes
    menu(&mut h, &["Tools", "Polygon Pours", "Polygon Manager…"]);
    menu(&mut h, &["Locking", "Unlock All"]);
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().pour_manager.is_none());
    assert_eq!(depth(&mut h), d0 + 2, "Cancel changes nothing");
    assert!(board(&h).polygon(copy.id).unwrap().flags.locked);
    // Ctrl+Z takes the manager's changes back in one step
    h.hover_at(view.to_screen(p(800.0, 1000.0)));
    h.run();
    ctrl(&mut h, egui::Key::Z);
    assert_eq!(board(&h).polygon(copy.id).unwrap().settings.priority, 1);
    ctrl(&mut h, egui::Key::Y);
    // save → read back
    menu(&mut h, &["File", "Save  Ctrl+S"]);
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (rb, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(rb.polygons().len(), 2);
    let by = |name: &str| rb.polygons().iter().find(|q| q.name == name).cloned();
    let rc = by(&copy.name).expect("the pasted pour is saved");
    let rs = by("GND_L02_P000").expect("the renamed pour is saved");
    assert_eq!((rc.settings.priority, rs.settings.priority), (0, 1));
    assert!(rc.flags.locked && !rs.flags.locked);
    assert!(rc.ignore_violations && rs.ignore_violations);
    assert_eq!(rc.outline.vertices[0].p, copy.outline.vertices[0].p);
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
