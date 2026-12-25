//! Place › Power Port and Place › Sheet Symbol as measured in the reference tool: the presets, the direction the next
//! port repeats, X / Y while placing, the corners of a sheet symbol, and the keys on a finished one.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-pwrsheet-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[DOC].to_screen(Point::new(mil(x), mil(y)))
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let pos = at(h, x, y);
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

fn keys(h: &mut Harness<'static, TracetiumApp>, keys: &[egui::Key]) {
    for k in keys {
        h.key_press(*k);
        h.run();
    }
}

fn objs(h: &Harness<'static, TracetiumApp>, kind: SchKind) -> Vec<SchObject> {
    let p = h.state().project.as_ref().unwrap();
    let sheet = &p.sheets[DOC].as_ref().unwrap().sheet;
    sheet
        .of_kind(kind)
        .filter(|o| !o.deleted)
        .cloned()
        .collect()
}

fn port_at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> (String, i32, u8) {
    let o = objs(h, SchKind::PowerPort)
        .into_iter()
        .find(|o| o.location == Point::mil(x, y))
        .expect("port placed");
    (o.text, o.style, o.orientation)
}

#[test]
fn presets_and_the_next_port_repeat_style_name_and_direction() {
    use egui::Key;
    let (mut h, dir) = harness("presets");
    // the preset -5 points down
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label_contains("More Power Ports").click();
    h.run();
    h.get_by_label("Power Port -5").click();
    h.run();
    click(&mut h, 2000.0, 1500.0);
    keys(&mut h, &[Key::Escape]);
    assert_eq!(port_at(&h, 2000.0, 1500.0), ("-5".into(), 2, 3));
    // P, O repeats it; X leaves a port that points down, Y turns it round, and the next one keeps that
    let away = at(&h, 2300.0, 1500.0);
    h.hover_at(away);
    h.run();
    keys(&mut h, &[Key::P, Key::O, Key::X]);
    click(&mut h, 2300.0, 1500.0);
    assert_eq!(port_at(&h, 2300.0, 1500.0), ("-5".into(), 2, 3));
    keys(&mut h, &[Key::Y]);
    click(&mut h, 2600.0, 1500.0);
    assert_eq!(port_at(&h, 2600.0, 1500.0), ("-5".into(), 2, 1));
    keys(&mut h, &[Key::Escape, Key::P, Key::O]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::PowerPort(1)));
    keys(&mut h, &[Key::Escape]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_preset_has_the_measured_style_direction_and_name() {
    use tr_ui::power_presets::PRESETS;
    let got: Vec<_> = PRESETS
        .iter()
        .map(|p| (p.name, p.style, p.direction))
        .collect();
    let want = [
        (Some("GND"), 4, 3),
        (Some("VCC"), 2, 1),
        (Some("+12"), 2, 1),
        (Some("+5"), 2, 1),
        (Some("-5"), 2, 3),
        (None, 1, 1),
        (None, 3, 1),
        (None, 2, 1),
        (None, 0, 1),
        (Some("GND"), 5, 3),
        (Some("GND"), 6, 3),
    ];
    assert_eq!(got, want);
}

/// Two clicks with the second one left and above, or at the same place, make the smallest symbol right and below of
/// the first click.
#[test]
fn a_sheet_symbol_dragged_left_or_up_is_not_turned_over() {
    use egui::Key;
    let (mut h, dir) = harness("corner");
    let away = at(&h, 1500.0, 2500.0);
    h.hover_at(away);
    h.run();
    keys(&mut h, &[Key::P, Key::S]);
    for ((x, y), (x2, y2), (w, d)) in [
        ((2500.0, 2500.0), (2000.0, 2900.0), (100.0, 100.0)),
        ((3200.0, 2500.0), (3200.0, 2500.0), (100.0, 100.0)),
        ((3800.0, 2500.0), (3500.0, 2100.0), (100.0, 400.0)),
        ((4500.0, 2500.0), (4900.0, 2200.0), (400.0, 300.0)),
    ] {
        click(&mut h, x, y);
        click(&mut h, x2, y2);
        let s = objs(&h, SchKind::SheetSymbol).pop().unwrap();
        assert_eq!(s.location, Point::mil(x, y));
        assert_eq!(s.corner, Some(Point::mil(x + w, y - d)));
    }
    keys(&mut h, &[Key::Escape]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Space on a finished symbol swaps its sides and is saved: only the sizes and places change, both texts stand at the
/// upper left corner.
#[test]
fn space_turns_a_selected_sheet_symbol_and_it_is_saved() {
    use egui::Key;
    let (mut h, dir) = harness("space");
    let away = at(&h, 1500.0, 2500.0);
    h.hover_at(away);
    h.run();
    keys(&mut h, &[Key::P, Key::S]);
    click(&mut h, 2000.0, 2600.0);
    click(&mut h, 2800.0, 2200.0);
    keys(&mut h, &[Key::Escape]);
    let id = objs(&h, SchKind::SheetSymbol).pop().unwrap().id;
    click(&mut h, 2400.0, 2300.0);
    let selected = h.state().project.as_ref().unwrap().selection[DOC].clone();
    assert_eq!(selected, vec![id]);
    keys(&mut h, &[Key::Space]);
    let s = objs(&h, SchKind::SheetSymbol).pop().unwrap();
    assert_eq!(s.corner.unwrap() - s.location, Point::mil(400.0, -800.0));
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::S);
    h.run();
    h.run();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let s2 = back.of_kind(SchKind::SheetSymbol).last().unwrap();
    assert_eq!((s2.location, s2.corner), (s.location, s.corner));
    let text = |kind| back.children(s2.id).find(|o| o.kind == kind).unwrap();
    assert_eq!(
        text(SchKind::SheetName).location,
        s.location + Point::mil(0.0, 100.0)
    );
    assert_eq!(text(SchKind::SheetFileName).location, s.location);
    let _ = std::fs::remove_dir_all(dir);
}
