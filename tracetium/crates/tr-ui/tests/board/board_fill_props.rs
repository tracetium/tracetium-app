//! RUNBOOK §4g gap 8b [UX-BASE board fill edit] slice 2 – every Properties field of a free fill is editable: Corner 1 /
//! Corner 2 X / Y (any unit, relative to the board origin), Rotation, Layer, Net; each change is ONE undo step and File ›
//! Save writes it into the fill's record (also for a fill read from the file) – the file reads back equal.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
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

fn save(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn mm_text(c: i64) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mm", if s == "-0" { "0" } else { s })
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
    // the popup's entry is the node with that label nearest to the combo box (the layer tabs below the board carry
    // layer names too)
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    h.run();
    h.run();
}

#[test]
fn fill_properties_edit_undo_save_and_read_back() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fill-props-{}", std::process::id()));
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
    // P, F a fill (250,1000)-(450,1100) mil, Save → a file fill (re-read)
    h.hover_at(view.to_screen(p(250.0, 1000.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::F);
    click(&mut h, view.to_screen(p(250.0, 1000.0)));
    click(&mut h, view.to_screen(p(450.0, 1100.0)));
    key(&mut h, egui::Key::Escape);
    save(&mut h);
    // click inside it → Properties › Fill with editable fields
    click(&mut h, view.to_screen(p(350.0, 1050.0)));
    let b0 = board(&h);
    let org = b0.origin();
    let f0 = b0.fills().iter().next().unwrap().clone();
    let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let fill = |h: &Harness<'static, TracetiumApp>| board(h).fills().get(f0.id).unwrap().clone();
    // Corner 2 X → +1 mm (one undo step)
    let d0 = depth(&mut h);
    let x2 = f0.corner2.x - org.x + mm(1.0);
    retype(&mut h, &mm_text(f0.corner2.x - org.x), &mm_text(x2));
    assert_eq!(fill(&h).corner2.x, org.x + g(x2), "Corner 2 X");
    assert_eq!(fill(&h).corner1, f0.corner1, "corner 1 stays");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // Corner 1 Y typed in mil
    retype(&mut h, &mm_text(f0.corner1.y - org.y), "980mil");
    assert_eq!(
        fill(&h).corner1.y,
        org.y + g(mil(980.0)),
        "Corner 1 Y in mil"
    );
    // Rotation 0 → 30
    retype(&mut h, "0", "30");
    assert_eq!(fill(&h).rotation, 30.0, "Rotation");
    // Layer Top → Bottom
    let top = b0.stackup().layer_name(tr_model::Layer::Copper(0));
    let bottom = b0.stackup().layer_name(tr_model::Layer::Copper(1));
    pick(&mut h, &top, &bottom);
    assert_eq!(fill(&h).layer, tr_model::Layer::Copper(1), "Layer");
    // Net No Net → the first net of the board
    let net = b0.nets().iter().next().expect("sample has a net").clone();
    pick(&mut h, "No Net", &net.name);
    assert_eq!(fill(&h).net, Some(net.id), "Net");
    assert_eq!(depth(&mut h), d0 + 5, "five edits = five undo steps");
    // Ctrl+Z / Ctrl+Y (pointer over the board)
    h.hover_at(view.to_screen(p(1500.0, 1150.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(fill(&h).net, None, "Ctrl+Z undoes the net");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(fill(&h).net, Some(net.id), "Ctrl+Y");
    let model = fill(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let r = back.fills().iter().next().expect("fill saved").clone();
    assert_eq!(
        (
            r.corner1,
            r.corner2,
            r.rotation,
            r.layer,
            back.net_name(r.net)
        ),
        (
            model.corner1,
            model.corner2,
            model.rotation,
            model.layer,
            Some(net.name.as_str())
        ),
        "saved and read back equal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
