//! QUEUE Q-059 (P-pcb-0514, KB-0078): Edit › Paste Special… › Add to component class puts the pasted component into
//! the user component classes of the copied one (the sample's class Passives: R1 → R1, R2), and Keep net name creates
//! a net the board lacks (Messages names it); plain Edit › Paste leaves such a copy without a net. File › Save keeps
//! the class members and the new net (read back from the file).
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

fn paste_special(h: &mut Harness<'static, TracetiumApp>, toggle_class: bool) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Paste Special…").click();
    h.run();
    if toggle_class {
        h.get_by_label("Add to component class").click();
        h.run();
    }
    h.get_by_label("Paste").click();
    h.run();
    assert!(h.query_by_label("Duplicate designator").is_none(), "closed");
}

#[test]
fn paste_special_adds_to_component_class_and_creates_nets() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-paste-class-{}-{:?}",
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
    assert_eq!(
        b0.component_classes_of("R1").collect::<Vec<_>>(),
        ["Passives", "Child"]
    );
    let r1 = b0
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap()
        .clone();

    // R1 copied, Paste Special › Add to component class, click 10 mm above → R2 in Passives
    click(&mut h, scr(Point::new(mil(570.0), mil(600.0))));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::C);
    h.run();
    paste_special(&mut h, true);
    click(
        &mut h,
        scr(Point::new(r1.position.x, r1.position.y + mm(10.0))),
    );
    let b1 = board(&h);
    let r2 = b1.components().iter().last().unwrap().designator.clone();
    assert_eq!(r2, "R2");
    let passives = b1
        .component_classes()
        .iter()
        .find(|c| c.name == "Passives")
        .unwrap();
    assert_eq!(passives.members, vec!["R1".to_string(), "R2".to_string()]);

    // a clipboard track on a net the board lacks: plain Ctrl+V → no net (Messages says how to keep it)
    let t = b0.tracks().iter().next().unwrap().clone();
    let foreign = tr_edit::BoardClip {
        tracks: vec![(
            t.layer,
            t.start,
            t.end,
            t.width,
            Some("FOREIGN".to_string()),
        )],
        anchor: Some(t.start),
        ..Default::default()
    };
    h.state_mut().board_clipboard = foreign.clone();
    let at = Point::new(t.start.x, t.start.y + mm(15.0));
    hover(&mut h, scr(at));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    h.run();
    click(&mut h, scr(at));
    let b2 = board(&h);
    assert!(
        b2.net_by_name("FOREIGN").is_none(),
        "plain paste creates no net"
    );
    assert!(b2.tracks().iter().last().unwrap().net.is_none());
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("FOREIGN not on this board")));

    // Paste Special (Keep net name on): the net is created, Messages names it
    let at2 = Point::new(t.start.x, t.start.y + mm(20.0));
    hover(&mut h, scr(at2));
    paste_special(&mut h, false);
    click(&mut h, scr(at2));
    let b3 = board(&h);
    let net = b3
        .net_by_name("FOREIGN")
        .expect("Keep net name creates the net")
        .id;
    assert_eq!(b3.tracks().iter().last().unwrap().net, Some(net));
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("new net(s) FOREIGN added to this board")));

    // File › Save: the class members and the new net are in the file
    let msg = h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    assert!(msg.starts_with("Saved"), "{msg}");
    let bytes = std::fs::read(dir.join(DOC)).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(DOC, &bytes).unwrap();
    assert!(back.net_by_name("FOREIGN").is_some());
    assert_eq!(
        back.component_classes()
            .iter()
            .find(|c| c.name == "Passives")
            .unwrap()
            .members,
        vec!["R1".to_string(), "R2".to_string()]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
