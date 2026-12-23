//! Q-027 (UX baseline, Q-010 leftovers): Place › Directives › Generic No ERC paused by Tab – Properties › Symbol
//! chooses the marker's symbol style (the values the corpus stores: Checkbox, Thin Cross, Small Cross, Thick Cross).
//! The next marker carries it (record 22 key `Symbol`), the choice is kept in the placement defaults and the saved
//! file reads back with it.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

fn keys(h: &mut Harness<'static, TracetiumApp>, ks: &[egui::Key]) {
    for k in ks {
        h.key_press(*k);
        h.run();
    }
}

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

#[test]
fn paused_no_erc_placement_chooses_the_symbol_style() {
    let dir = std::env::temp_dir().join(format!("tr-noerc-symbol-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    assert_eq!(h.state().sheet_defaults.no_erc_symbol, "Checkbox");
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::V, egui::Key::N]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::NoErc));
    // Tab pauses: Properties › Symbol shows the factory Checkbox; choose Thin Cross
    keys(&mut h, &[egui::Key::Tab]);
    assert!(h.state().placement_paused);
    h.get_by_label("Symbol");
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("Checkbox"))
        .expect("Symbol combo showing Checkbox")
        .click();
    h.run();
    h.get_by_label("Thin Cross").click();
    h.run();
    h.run();
    assert_eq!(h.state().sheet_defaults.no_erc_symbol, "Thin Cross");
    // Tab resumes; a click places a marker with that symbol
    keys(&mut h, &[egui::Key::Tab]);
    assert!(!h.state().placement_paused);
    click(&mut h, at(7000.0, 5000.0));
    keys(&mut h, &[egui::Key::Escape]);
    let sym = |h: &Harness<'static, TracetiumApp>| -> Vec<Option<String>> {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(SchKind::NoErc)
            .filter(|o| o.location == Point::new(mil(7000.0), mil(5000.0)))
            .map(|o| o.props.get("Symbol").map(str::to_string))
            .collect()
    };
    assert_eq!(sym(&h), vec![Some("Thin Cross".to_string())]);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let saved: Vec<_> = back
        .of_kind(SchKind::NoErc)
        .filter(|o| o.location == Point::new(mil(7000.0), mil(5000.0)))
        .map(|o| o.props.get("Symbol").map(str::to_string))
        .collect();
    assert_eq!(
        saved,
        vec![Some("Thin Cross".to_string())],
        "{:?}",
        h.state().messages
    );
    // the placement helper ignores a style the corpus does not know
    let (o, _) = tr_ui::place::no_erc_object_styled(Point::new(0, 0), 255, true, "Star");
    assert_eq!(o.props.get("Symbol"), Some("Checkbox"));
}

/// QUEUE Q-100: Properties of PLACED Generic No ERC markers – Symbol and Suppress All Violations editable, one undo
/// step per change, for one marker or several at once (mixed values show "*"); the saved file carries the change.
#[test]
fn placed_no_erc_properties_edit_symbol_and_suppress_all() {
    let dir = std::env::temp_dir().join(format!("tr-noerc-props-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let (a, b) = {
        let p = app.project.as_mut().unwrap();
        let ed = p.sheets.get_mut("Top.SchDoc").unwrap().as_mut().unwrap();
        let (o1, l1) = tr_ui::place::no_erc_object(Point::new(mil(6000.0), mil(6000.0)), 255, true);
        let a = ed.add(o1, l1);
        let (o2, l2) = tr_ui::place::no_erc_object_styled(
            Point::new(mil(6500.0), mil(6000.0)),
            255,
            true,
            "Thin Cross",
        );
        let b = ed.add(o2, l2);
        p.selection.insert("Top.SchDoc".into(), vec![a]);
        (a, b)
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let prop = |h: &Harness<'static, TracetiumApp>, id, k: &str| -> Option<String> {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .get(id)
            .and_then(|o: &tr_model::sch::SchObject| o.props.get(k).map(str::to_string))
    };
    let depth = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .undo_depth()
    };
    // one marker: Symbol Checkbox → Small Cross
    h.get_by_label("Suppress All Violations");
    let d0 = depth(&h);
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("Checkbox"))
        .expect("Symbol combo showing Checkbox")
        .click();
    h.run();
    h.get_by_label("Small Cross").click();
    h.run();
    h.run();
    assert_eq!(prop(&h, a, "Symbol").as_deref(), Some("Small Cross"));
    assert_eq!(depth(&h), d0 + 1);
    // Suppress All Violations off
    h.get_by_label("Suppress All Violations").click();
    h.run();
    h.run();
    assert_eq!(prop(&h, a, "SuppressAll"), None);
    assert_eq!(depth(&h), d0 + 2);
    // both markers: Symbol mixed "*", one choice sets both in one undo step
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert("Top.SchDoc".into(), vec![a, b]);
    h.run();
    h.run();
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("*"))
        .expect("Symbol combo showing * for mixed styles")
        .click();
    h.run();
    h.get_by_label("Thick Cross").click();
    h.run();
    h.run();
    assert_eq!(prop(&h, a, "Symbol").as_deref(), Some("Thick Cross"));
    assert_eq!(prop(&h, b, "Symbol").as_deref(), Some("Thick Cross"));
    assert_eq!(depth(&h), d0 + 3);
    // saved file
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let saved: Vec<(Option<String>, Option<String>)> = back
        .of_kind(SchKind::NoErc)
        .filter(|o| o.location.y == mil(6000.0))
        .map(|o| {
            (
                o.props.get("Symbol").map(str::to_string),
                o.props.get("SuppressAll").map(str::to_string),
            )
        })
        .collect();
    assert_eq!(
        saved,
        vec![
            (Some("Thick Cross".to_string()), None),
            (Some("Thick Cross".to_string()), Some("T".to_string()))
        ],
        "{:?}",
        h.state().messages
    );
    let _ = std::fs::remove_dir_all(&dir);
}
