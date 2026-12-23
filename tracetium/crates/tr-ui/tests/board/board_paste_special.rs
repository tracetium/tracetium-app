//! QUEUE Q-022 (UX-BASE 7b, P-pcb-0512 / 0514 / 0516, KB-0078): the board clipboard for components – Ctrl+V and
//! Edit › Paste float the copy on the cursor until a click places it (ONE undo step "Paste"; Esc drops it without a
//! step), Edit › Paste Special… (Paste on current layer, Keep net name, Duplicate designator; Add to component class
//! and Paste Array shown disabled with the reason), Alt+Insert pastes on the current layer, Edit › Duplicate / Ctrl+R
//! rubber-stamps components (each click a copy with the next free designator); File › Save keeps everything.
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

fn ed<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn hover(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(20);
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    hover(h, pos);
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

fn key(h: &mut Harness<'static, TracetiumApp>, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.1) && (a.y - b.y).abs() <= mm(0.1)
}

fn comp<'a>(b: &'a tr_model::Board, des: &str) -> Vec<&'a tr_model::Component> {
    b.components()
        .iter()
        .filter(|c| c.designator == des)
        .collect()
}

#[test]
fn paste_floats_until_a_click_paste_special_alt_insert_and_component_rubber_stamp() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-paste-special-{}-{:?}",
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
    let scr = |p: Point| view.to_screen(p);
    let b0 = board(&h);
    let r1 = comp(&b0, "R1")[0].clone();
    let parts0 = b0.component_parts(r1.id);
    assert!(
        parts0.pads.iter().any(|p| p.net.is_some()),
        "R1 has a pad on a net"
    );
    let nc0 = b0.components().len();
    let cmd = egui::Modifiers::COMMAND;
    let none = egui::Modifiers::NONE;

    // R1 selected (click on its pad 1), Ctrl+C
    click(&mut h, scr(Point::new(mil(570.0), mil(600.0))));
    key(&mut h, cmd, egui::Key::C);
    let d0 = ed(&mut h).undo_depth();

    // 1. Ctrl+V 10 mm above: the copy floats; moving the pointer 5 mm right moves it along; Esc drops it, no step
    let a = Point::new(r1.position.x, r1.position.y + mm(10.0));
    hover(&mut h, scr(a));
    key(&mut h, cmd, egui::Key::V);
    assert!(
        ed(&mut h).dragging(),
        "Ctrl+V: the copy floats on the cursor"
    );
    let b = Point::new(a.x + mm(5.0), a.y);
    hover(&mut h, scr(b));
    let delta = ed(&mut h).drag_state().map(|x| x.1).unwrap();
    assert!(
        near(delta, Point::new(mm(5.0), 0)),
        "follows the pointer: {delta:?}"
    );
    key(&mut h, none, egui::Key::Escape);
    assert!(!ed(&mut h).dragging());
    assert_eq!(
        board(&h).components().len(),
        nc0,
        "Esc drops the floating copy"
    );
    assert_eq!(ed(&mut h).undo_depth(), d0, "and leaves no undo step");

    // 2. Ctrl+V at a, move to b, click: placed at b (reference point), next free designator, ONE step
    hover(&mut h, scr(a));
    key(&mut h, cmd, egui::Key::V);
    click(&mut h, scr(b));
    assert!(!ed(&mut h).dragging(), "placed by the click");
    let b1 = board(&h);
    assert_eq!(b1.components().len(), nc0 + 1);
    let c1 = b1.components().iter().last().unwrap().clone();
    assert_ne!(c1.designator, "R1");
    assert!(
        near(c1.position, b),
        "placed where clicked: {:?} vs {b:?}",
        c1.position
    );
    assert_eq!(ed(&mut h).undo_depth(), d0 + 1, "one undo step");
    assert_eq!(ed(&mut h).undo_label(), Some("Paste"));

    // 3. Edit › Paste Special…: the window with its options; Duplicate designator on, Keep net name off, Paste,
    //    click 10 mm below R1 → a second R1 whose pads have no net
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Paste Special…").click();
    h.run();
    h.get_by_label("Paste on current layer");
    h.get_by_label("Add to component class");
    h.get_by_label("Paste Array…");
    h.get_by_label("Duplicate designator").click();
    h.run();
    h.get_by_label("Keep net name").click();
    h.run();
    h.get_by_label("Paste").click();
    h.run();
    assert!(
        h.query_by_label("Duplicate designator").is_none(),
        "the window closed"
    );
    assert!(ed(&mut h).dragging(), "Paste Special: the copy floats");
    let c = Point::new(r1.position.x, r1.position.y - mm(10.0));
    click(&mut h, scr(c));
    assert!(!ed(&mut h).dragging());
    let b2 = board(&h);
    let twins = comp(&b2, "R1");
    assert_eq!(twins.len(), 2, "Duplicate designator keeps R1");
    let dup = twins.iter().find(|x| x.id != r1.id).unwrap();
    assert!(near(dup.position, c), "{:?} vs {c:?}", dup.position);
    assert!(
        b2.component_parts(dup.id)
            .pads
            .iter()
            .all(|p| p.net.is_none()),
        "Keep net name off: no nets"
    );
    assert_eq!(ed(&mut h).undo_depth(), d0 + 2);
    // the options are remembered
    let o = h.state().paste_special_opts;
    assert!(o.duplicate_designator && !o.keep_nets);
    // Esc closes the window without pasting
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Paste Special…").click();
    h.run();
    key(&mut h, none, egui::Key::Escape);
    assert!(
        h.query_by_label("Duplicate designator").is_none(),
        "Esc closes Paste Special"
    );
    assert!(!ed(&mut h).dragging());
    assert_eq!(ed(&mut h).undo_depth(), d0 + 2);

    // 4. Alt+Insert: the free track pasted on the current layer (Bottom Layer tab)
    let t0 = b0
        .tracks()
        .iter()
        .find(|t| t.component.is_none())
        .unwrap()
        .clone();
    click(&mut h, scr(Point::new(mil(815.0), mil(600.0))));
    key(&mut h, cmd, egui::Key::C);
    h.get_by_label("Bottom Layer").click();
    h.run();
    assert_eq!(
        h.state().project.as_ref().unwrap().layers[DOC].current,
        Some(tr_model::Layer::Copper(1))
    );
    let d = Point::new(t0.start.x, t0.start.y + mm(5.0));
    hover(&mut h, scr(d));
    key(&mut h, egui::Modifiers::ALT, egui::Key::Insert);
    assert!(ed(&mut h).dragging(), "Alt+Insert floats too");
    click(&mut h, scr(d));
    let b3 = board(&h);
    let nt = b3
        .tracks()
        .iter()
        .filter(|t| t.component.is_none())
        .find(|t| near(t.start, d))
        .expect("pasted track");
    assert_eq!(nt.layer, tr_model::Layer::Copper(1), "on the current layer");
    assert_eq!(nt.end - nt.start, t0.end - t0.start);

    // 5. Edit › Duplicate / Ctrl+R on R1: two clicks stamp two copies with new designators, Esc ends
    click(&mut h, scr(Point::new(mil(570.0), mil(600.0))));
    let n4 = board(&h).components().len();
    let e = Point::new(r1.position.x + mm(15.0), r1.position.y + mm(15.0));
    let f = Point::new(r1.position.x + mm(25.0), r1.position.y + mm(15.0));
    hover(&mut h, scr(e));
    key(&mut h, cmd, egui::Key::R);
    click(&mut h, scr(e));
    hover(&mut h, scr(f));
    click(&mut h, scr(f));
    key(&mut h, none, egui::Key::Escape);
    let b4 = board(&h);
    assert_eq!(b4.components().len(), n4 + 2, "two stamped copies");
    let stamped: Vec<_> = b4
        .components()
        .iter()
        .filter(|x| near(x.position, e) || near(x.position, f))
        .collect();
    assert_eq!(stamped.len(), 2);
    assert!(stamped.iter().all(|x| x.designator != "R1"));
    assert_ne!(stamped[0].designator, stamped[1].designator);
    assert_eq!(ed(&mut h).undo_label(), Some("Duplicate"));

    // 6. File › Save: everything reads back
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.components().len(), n4 + 2);
    assert_eq!(comp(&back, "R1").len(), 2);
    assert!(back.tracks().iter().any(|t| t.component.is_none()
        && t.layer == tr_model::Layer::Copper(1)
        && near(t.start, d)));
    let _ = std::fs::remove_dir_all(&dir);
}
