//! QUEUE Q-076 (P-pcb-0415 / 0416 / 0417): an associative linear dimension follows the pad it measures – moved by
//! Ctrl+arrow and by a mouse drag, regenerated in the move's own undo step (Undo brings both back) and saved in
//! place of its record; Properties › Rotation turns a free dimension (one undo step "Change Dimension Rotation", an
//! associative one shows its rotation read-only); while placing, Shift+Space turns the direction clockwise and the
//! numpad +/- keys change the layer it is placed on.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Dimensions.PcbDoc";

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

fn drag(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        h.hover_at(from + (to - from) * t);
        h.run();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn value(b: &tr_model::Board, k: usize) -> String {
    b.dimensions()[k].text.as_ref().unwrap().text.clone()
}

/// The value the dimension between pad A1 (300 mil) and pad A2 shows (mm, 2 decimals).
fn expected(b: &tr_model::Board) -> String {
    let a2 = b.pads().iter().find(|q| q.name == "A2").unwrap().position.x;
    format!("{:.2}mm", tr_model::units::to_mm(a2 - mil(300.0)))
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-dimension-follow-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&dir.join("Dimensions").join("Dimensions.PrjPcb"))
        .unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

#[test]
fn associative_dimension_follows_its_pad_then_saves() {
    let (mut h, dir) = harness("follow");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    assert_eq!(value(&board(&h), 0), "12.70mm");
    // select pad A2, Ctrl+→ moves it one grid step: the dimension follows in the same undo step
    click(&mut h, view.to_screen(p(800.0, 600.0)));
    let d0 = depth(&mut h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::ArrowRight);
    h.run();
    h.run();
    let b = board(&h);
    let a2 = b.pads().iter().find(|q| q.name == "A2").unwrap().position;
    assert!(a2.x > mil(800.0), "the pad moved: {a2:?}");
    assert_eq!(value(&b, 0), expected(&b), "the dimension follows the pad");
    assert_eq!(value(&b, 1), "12.70mm", "the track's dimension stays");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(value(&board(&h), 0), "12.70mm", "Undo brings both back");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    let b = board(&h);
    assert_eq!(value(&b, 0), expected(&b), "Redo");
    // a mouse drag of the pad 200 mil further right
    let at = b.pads().iter().find(|q| q.name == "A2").unwrap().position;
    let d1 = depth(&mut h);
    drag(
        &mut h,
        view.to_screen(at),
        view.to_screen(Point::new(at.x + mil(200.0), at.y)),
    );
    let b = board(&h);
    let a2 = b.pads().iter().find(|q| q.name == "A2").unwrap().position;
    assert!(a2.x > at.x + mil(150.0), "dragged: {a2:?}");
    assert_eq!(value(&b, 0), expected(&b), "the dimension follows the drag");
    assert_eq!(depth(&mut h), d1 + 1, "one undo step");
    // the rotation of an associative dimension is shown, not editable (click on its line at y = 750 mil)
    click(&mut h, view.to_screen(p(450.0, 750.0)));
    h.get_by_label("Linear Dimension");
    h.get_by_label("0.000");
    assert!(
        h.query_all(by().role(Role::TextInput))
            .all(|n| n.value().as_deref() != Some("0.000")),
        "no Rotation field for an associative dimension"
    );
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join("Dimensions").join(DOC)).unwrap();
    assert!(back.dimension_is_associative(0), "still associative");
    assert_eq!(value(&back, 0), expected(&b), "saved with the new value");
    assert_eq!(back.dimensions(), b.dimensions(), "read back equal");
}

#[test]
fn rotation_and_placement_keys() {
    let (mut h, _dir) = harness("rotate");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = board(&h).dimensions().len();
    let cur0 = h
        .state()
        .project
        .as_ref()
        .unwrap()
        .layers
        .get(DOC)
        .and_then(|s| s.current);
    // P, D, L; numpad + moves to the next layer; Shift+Space: vertical (270°)
    h.hover_at(view.to_screen(p(100.0, 100.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::D);
    key(&mut h, egui::Key::L);
    key(&mut h, egui::Key::Plus);
    let cur1 = h
        .state()
        .project
        .as_ref()
        .unwrap()
        .layers
        .get(DOC)
        .and_then(|s| s.current);
    assert_ne!(cur0, cur1, "numpad + changes the layer while placing");
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    for q in [p(100.0, 100.0), p(200.0, 500.0), p(150.0, 300.0)] {
        click(&mut h, view.to_screen(q));
    }
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let b = board(&h);
    assert_eq!(b.dimensions().len(), n0 + 1);
    let d = &b.dimensions()[n0];
    assert_eq!(Some(d.layer), cur1, "placed on the layer numpad + chose");
    assert_eq!(
        d.text.as_ref().unwrap().rotation,
        90.0,
        "vertical after Shift+Space"
    );
    assert_eq!(d.text.as_ref().unwrap().text, "10.20mm");
    let rec = tr_io_refeda::pcbdoc::dimension_record_now(&b, n0).unwrap();
    let ang = rec
        .iter()
        .find(|(k, _)| k == "ANGLE")
        .unwrap()
        .1
        .trim()
        .parse::<f64>()
        .unwrap();
    assert_eq!(ang, 270.0, "Shift+Space turns clockwise");
    // select it (click on its line at x = 150 mil), Rotation 270.000 → 0: horizontal, one undo step
    click(&mut h, view.to_screen(p(150.0, 400.0)));
    h.get_by_label("Linear Dimension");
    let d0 = depth(&mut h);
    let field = h
        .query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some("270.000"))
        .expect("Rotation field showing 270.000");
    field.focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..7 {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .unwrap()
        .type_text("0");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    let b = board(&h);
    let d = &b.dimensions()[n0];
    assert_eq!(d.text.as_ref().unwrap().rotation, 0.0);
    assert_eq!(
        d.text.as_ref().unwrap().text,
        "2.60mm",
        "x 2.5 mm → 5.1 mm (100 / 200 mil on the 0.1 mm grid), along x"
    );
    assert_eq!(depth(&mut h), d0 + 1);
    let label = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_label()
        .map(str::to_string);
    assert_eq!(label.as_deref(), Some("Change Dimension Rotation"));
}

#[test]
fn a_dimension_follows_what_flip_selection_moves() {
    let (mut h, dir) = harness("flip");
    let start = board(&h);
    let pads: Vec<tr_model::ObjectId> = start.pads().iter().map(|x| x.id.into()).collect();
    let track = start.tracks().iter().next().unwrap().id;
    // both pads swap their places, then one of them and the track go to the other side of a line between them
    for ids in [pads.clone(), vec![pads[0], track.into()]] {
        let before = board(&h);
        let d0 = depth(&mut h);
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection.insert(DOC.into(), ids);
        h.run();
        for label in ["Edit", "Move", "Flip Selection"] {
            if label == "Move" {
                h.get_by_label_contains(label).click();
            } else {
                h.get_by_label(label).click();
            }
            h.run();
        }
        assert_eq!(depth(&mut h), d0 + 1, "one undo step");
        let b = board(&h);
        // the same edit with the dimensions left where they were: how each of them has to follow
        let mut left = tr_model::BoardBuilder::from_board(b.clone());
        for k in 0..before.dimensions().len() {
            let record = before.dimension_record(k);
            let record = record.or_else(|| before.dimension_file_record(k)).unwrap();
            left.replace_dimension(k, before.dimensions()[k].clone(), record.to_vec());
            left.set_dimension_associative(k, before.dimension_is_associative(k));
        }
        let follow = tr_io_refeda::pcbdoc::follow_associative(&before, left.board());
        assert!(!follow.is_empty(), "the objects moved");
        for f in follow {
            let k = f.index;
            assert_eq!(
                b.dimensions()[k],
                f.dimension,
                "dimension {k} is where its objects are"
            );
        }
        let p = h.state_mut().project.as_mut().unwrap();
        p.save_board(DOC).unwrap();
        let file = dir.join("Dimensions").join(DOC);
        let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
        assert_eq!(back.dimensions(), b.dimensions(), "read back equal");
        for k in 0..back.dimensions().len() {
            assert!(
                back.dimension_is_associative(k),
                "dimension {k} still follows"
            );
        }
    }
}
