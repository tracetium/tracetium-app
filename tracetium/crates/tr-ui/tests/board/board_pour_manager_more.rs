//! QUEUE Q-101 (P-pcb-0761 / P-pcb-0762 / P-pcb-0763): the rest of the Polygon Pour Manager – New Polygon from ›
//! Selected Polygon / Board Outline (pour order: directly after the source), drag and drop in the pour order list,
//! Animate Pour Order, New Polygon Class… (saved as a `Classes6` KIND=7 record and read back), New Clearance Rule…
//! (the rules editor opens with a new rule scoped `InNamedPolygon('…')`), New Connect Style Rule… without a rule of
//! that type to copy (refused with the reason), the grid's right-click › Delete, and the confirmation before a handle
//! of a locked pour is dragged (Unlock And Edit).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-pour-mgr2-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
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

fn menu(h: &mut Harness<'static, TracetiumApp>, path: &[&str]) {
    for p in path {
        match h.query_by_label(p) {
            Some(n) => n.click(),
            None => h.get_by_label_contains(p).click(),
        }
        h.run();
    }
}

fn open_manager(h: &mut Harness<'static, TracetiumApp>) {
    menu(h, &["Tools", "Polygon Pours", "Polygon Manager…"]);
    assert!(h.state().pour_manager.is_some(), "window open");
}

#[test]
fn new_polygon_from_selected_and_outline_drag_drop_animate_class_rule_delete() {
    let (mut h, dir) = harness("main");
    let gnd = board(&h).polygons().iter().next().unwrap().clone();
    open_manager(&mut h);
    // select the GND row in the order list, New Polygon from › Selected Polygon
    h.get_by_label(&format!("1. {}", gnd.name)).click();
    h.run();
    menu(&mut h, &["New Polygon from", "Selected Polygon"]);
    let b = board(&h);
    assert_eq!(b.polygons().len(), 2);
    let copy = b
        .polygons()
        .iter()
        .find(|p| p.id != gnd.id)
        .unwrap()
        .clone();
    assert_eq!(copy.layer, gnd.layer);
    assert_eq!(copy.outline, gnd.outline, "the source's outline");
    assert_eq!(copy.net, gnd.net);
    assert!(copy.auto_name);
    assert_eq!(
        (
            b.polygon(gnd.id).unwrap().settings.priority,
            copy.settings.priority
        ),
        (0, 1),
        "poured directly after its source"
    );
    assert_eq!(
        undo_label(&mut h).as_deref(),
        Some("New Polygon from Selected Polygon")
    );
    let m = h.state().pour_manager.clone().unwrap();
    assert_eq!(m.rows.len(), 2, "the grid read the board again");
    assert_eq!(m.selected, vec![copy.id], "the new pour is selected");
    // drag and drop: the copy onto the GND row = poured first (waits for OK)
    let from = h.get_by_label(&format!("2. {}", copy.name)).rect().center();
    let to = h.get_by_label(&format!("1. {}", gnd.name)).rect().center();
    h.hover_at(from);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
    // (a drag in progress keeps repainting: fixed step counts instead of run)
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.hover_at(from + (to - from) * t + egui::vec2(0.0, -2.0));
        h.run_steps(2);
    }
    h.event(egui::Event::PointerButton {
        pos: to + egui::vec2(0.0, -2.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(10);
    let m = h.state().pour_manager.clone().unwrap();
    assert_eq!(
        m.row(copy.id).unwrap().priority,
        0,
        "dropped onto the first row = first"
    );
    assert!(m.pending());
    // Animate Pour Order runs (the preview shows the pours one after another)
    h.get_by_label("Animate Pour Order").click();
    // the animation repaints until the last pour appeared (ANIM_STEP per pour, + one step)
    h.run_steps(5);
    assert!(h.state().pour_manager.as_ref().unwrap().anim.is_some());
    assert!(h
        .query_by_label_contains("Animate Pour Order: 1 of 2")
        .is_some());
    h.run_steps(200);
    assert!(h
        .query_by_label_contains("Animate Pour Order: 2 of 2")
        .is_some());
    h.run_steps(400);
    assert!(
        h.state().pour_manager.as_ref().unwrap().anim.is_none(),
        "the animation ends"
    );
    h.run();
    // New Polygon Class… with both pours selected (the waiting order is applied first: one undo step each)
    h.get_by_label(&format!("1. {}", copy.name)).click();
    h.run();
    h.state_mut().pour_manager.as_mut().unwrap().selected = vec![copy.id, gnd.id];
    h.run();
    h.get_by_label("New Polygon Class…").click();
    h.run();
    assert!(h.query_by_label("Object Class Name").is_some());
    h.state_mut().pour_manager.as_mut().unwrap().class_name = Some("POURS".into());
    h.run();
    h.get_by_label("Create Class").click();
    h.run();
    let b = board(&h);
    assert_eq!(
        b.polygon(copy.id).unwrap().settings.priority,
        0,
        "the drop was applied"
    );
    let cl = b
        .polygon_classes()
        .iter()
        .find(|c| c.name == "POURS")
        .expect("class added");
    assert_eq!(cl.members.len(), 2);
    assert!(!cl.auto);
    assert_eq!(undo_label(&mut h).as_deref(), Some("New Polygon Class"));
    // the same name again is refused
    h.state_mut().pour_manager.as_mut().unwrap().class_name = Some("POURS".into());
    h.run();
    h.get_by_label("Create Class").click();
    h.run();
    assert_eq!(
        board(&h)
            .polygon_classes()
            .iter()
            .filter(|c| c.name == "POURS")
            .count(),
        1
    );
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("a polygon class of that name exists")));
    // New Clearance Rule…: the rules editor opens with a new rule scoped to the two pours
    h.get_by_label("New Clearance Rule…").click();
    h.run();
    {
        let w = h.state().rules_editor.as_ref().expect("rules editor open");
        let key = match &w.selected {
            tr_ui::rules_editor::Node::Rule(k) => *k,
            other => panic!("rule selected: {other:?}"),
        };
        let r = w.rule(key).unwrap();
        let s = r.scope(1);
        assert!(
            s.contains(&format!("InNamedPolygon('{}')", copy.name)),
            "{s}"
        );
        assert!(s.contains(" Or "), "{s}");
        assert!(
            w.pending(),
            "the new rule waits for OK / Apply in the editor"
        );
    }
    // New Connect Style Rule… on a board without a connect style rule to copy: the measured factory template
    // (Q-130, N-046 DEF_20: Relief, 10 mil conductor, 4 entries, 90°, 10 mil air gap) scoped to the pours
    h.state_mut().rules_editor = None;
    h.run();
    h.get_by_label("New Connect Style Rule…").click();
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("New Connect Style Rule: PolygonConnect for ")),
        "{:?}",
        h.state().messages
    );
    {
        let w = h.state().rules_editor.as_ref().expect("rules editor open");
        let tr_ui::rules_editor::Node::Rule(key) = &w.selected else {
            panic!("rule selected: {:?}", w.selected)
        };
        let r = w.rule(*key).unwrap();
        assert!(r.scope(1).contains("InNamedPolygon("), "{}", r.scope(1));
        let get = |k: &str| r.raw.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
        assert_eq!(get("CONNECTSTYLE"), Some("Relief"));
        assert_eq!(get("RELIEFENTRIES"), Some("4"));
        assert_eq!(get("AIRGAPWIDTH"), Some("10mil"));
    }
    h.state_mut().rules_editor = None;
    h.run();
    // New Polygon from › Board Outline: a third pour over the board shape, after the selected one
    h.state_mut().pour_manager.as_mut().unwrap().selected = vec![gnd.id];
    h.run();
    menu(&mut h, &["New Polygon from", "Board Outline"]);
    let b = board(&h);
    assert_eq!(b.polygons().len(), 3);
    let outl = b
        .polygons()
        .iter()
        .find(|p| p.id != gnd.id && p.id != copy.id)
        .unwrap()
        .clone();
    let pts = outl.outline.flatten(mil(1.0));
    assert!(pts.len() >= 4);
    let bb = b.outline().flatten(mil(1.0));
    assert_eq!(
        pts.iter().map(|q| q.x).max(),
        bb.iter().map(|q| q.x).max(),
        "the board shape"
    );
    assert_eq!(
        b.polygon(outl.id).unwrap().settings.priority,
        b.polygon(gnd.id).unwrap().settings.priority + 1,
        "directly after the selected pour"
    );
    // right-click › Delete on the outline pour
    h.state_mut().pour_manager.as_mut().unwrap().selected = vec![outl.id];
    h.run();
    let name = h
        .state()
        .pour_manager
        .as_ref()
        .unwrap()
        .row(outl.id)
        .unwrap()
        .name
        .clone();
    let at = h.get_by_label(&format!("{name} (auto)")).rect().center();
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.get_by_label("Delete Selected").click();
    h.run();
    assert_eq!(board(&h).polygons().len(), 2, "deleted");
    assert_eq!(undo_label(&mut h).as_deref(), Some("Delete Polygon"));
    // OK, File › Save: the polygon class is written and read back
    h.get_by_label("OK").click();
    h.run();
    menu(&mut h, &["File", "Save  Ctrl+S"]);
    let back = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap().0;
    let cl = back
        .polygon_classes()
        .iter()
        .find(|c| c.name == "POURS")
        .expect("POURS saved");
    assert_eq!(cl.members.len(), 2);
}

#[test]
fn a_handle_of_a_locked_pour_asks_before_the_edit() {
    let (mut h, _dir) = harness("locked");
    let gnd = board(&h).polygons().iter().next().unwrap().clone();
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        ed.edit_with("Lock", |b| {
            b.polygon_mut(gnd.id).unwrap().flags.locked = true;
        });
    }
    h.run();
    // select the pour, then press-drag its first corner
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let inside = view.to_screen(Point::new(mil(149.6063), mil(129.9213)));
    h.hover_at(inside);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: inside,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    assert_eq!(h.state().selected_polygons(DOC), vec![gnd.id]);
    let corner = gnd.outline.flatten(mil(1.0))[0];
    let c = view.to_screen(corner);
    h.hover_at(c);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::PointerButton {
        pos: c,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    for k in 1..6 {
        h.hover_at(c + egui::vec2(4.0 * k as f32, 0.0));
        h.run();
    }
    h.event(egui::Event::PointerButton {
        pos: c + egui::vec2(20.0, 0.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert!(h.state().locked_ask.is_some(), "the confirmation is open");
    assert_eq!(
        board(&h).polygon(gnd.id).unwrap().outline,
        gnd.outline,
        "nothing reshaped"
    );
    h.get_by_label("Unlock And Edit").click();
    h.run();
    assert!(h.state().locked_ask.is_none());
    assert!(!board(&h).polygon(gnd.id).unwrap().flags.locked, "unlocked");
    assert_eq!(undo_label(&mut h).as_deref(), Some("Unlock Polygon"));
}
