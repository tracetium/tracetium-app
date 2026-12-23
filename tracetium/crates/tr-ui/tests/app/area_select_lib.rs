//! Owner click-test #4 item 1 in the LIBRARY editors: rubber-band (area) selection in a SchLib component tab and a
//! PcbLib footprint tab (left→right = fully inside, right→left = touching, Shift adds), then Delete removes the
//! selected set as one undo step.
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::mil;
use tr_model::Point;
use tr_ui::TracetiumApp;

fn harness(doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-area-lib-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    assert!(
        h.state().project.as_ref().unwrap().views.contains_key(doc),
        "{doc} tab open"
    );
    // the opened part is fitted to the canvas; zoom out 3× so the frames stay clear of the canvas edges (a drag near
    // an edge auto-pans the view)
    if let Some(v) = h.state_mut().project.as_mut().unwrap().views.get_mut(doc) {
        v.scale /= 3.0;
    }
    h.run();
    h
}

fn press(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2, down: bool, m: egui::Modifiers) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: m,
    });
}

fn band(h: &mut Harness<'static, TracetiumApp>, doc: &str, a: Point, b: Point, m: egui::Modifiers) {
    let view = h.state().project.as_ref().unwrap().views[doc];
    let (from, to) = (view.to_screen(a), view.to_screen(b));
    h.event(egui::Event::ModifiersChanged(m));
    h.hover_at(from);
    h.run();
    press(h, from, true, m);
    h.step();
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
    press(h, to, false, m);
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

#[test]
fn schlib_component_rubber_band() {
    let doc = "Sample.SchLib|RES";
    let mut h = harness(doc);
    let pins = |h: &Harness<'static, TracetiumApp>| -> usize {
        let p = h.state().project.as_ref().unwrap();
        let s = &p.sheets[doc].as_ref().unwrap().sheet;
        p.selection
            .get(doc)
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|id| s.get(**id).map(|o| o.kind) == Some(SchKind::Pin))
            .count()
    };
    // left → right fully around pin A (x -200..-100 mil): only pin A
    band(
        &mut h,
        doc,
        Point::new(mil(-230.0), mil(30.0)),
        Point::new(mil(-90.0), mil(-30.0)),
        egui::Modifiers::NONE,
    );
    assert_eq!(pins(&h), 1, "inside frame: pin A");
    // right → left crossing pin B (touching) with Shift: adds pin B
    band(
        &mut h,
        doc,
        Point::new(mil(170.0), mil(30.0)),
        Point::new(mil(150.0), mil(-30.0)),
        egui::Modifiers::SHIFT,
    );
    assert_eq!(pins(&h), 2, "Shift + touching frame adds pin B");
    // Delete removes both pins as ONE undo step
    let count = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets[doc]
            .as_ref()
            .unwrap()
            .sheet
            .objects
            .iter()
            .filter(|o| o.kind == SchKind::Pin && !o.deleted)
            .count()
    };
    assert_eq!(count(&h), 2);
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(count(&h), 0, "both pins deleted");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(count(&h), 2, "one undo step brings both back");
}

#[test]
fn pcblib_footprint_rubber_band() {
    let doc = "Sample.PcbLib|R0603";
    let mut h = harness(doc);
    let sel = |h: &Harness<'static, TracetiumApp>| -> usize {
        h.state()
            .project
            .as_ref()
            .unwrap()
            .board_selection
            .get(doc)
            .map_or(0, |v| v.len())
    };
    let pads = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards[doc]
            .as_ref()
            .unwrap()
            .board()
            .pads()
            .len()
    };
    assert_eq!(pads(&h), 2);
    // pads at x = ±30 mil (35 × 35 mil); every frame starts in empty space (a press near a pad would drag it):
    // left→right frame fully around the right pad only
    band(
        &mut h,
        doc,
        Point::new(mil(8.0), mil(-35.0)),
        Point::new(mil(60.0), mil(21.0)),
        egui::Modifiers::NONE,
    );
    assert_eq!(sel(&h), 1, "inside frame: right pad");
    // Shift + right→left frame touching the left pad's inner edge (x = -12.5 mil), below the silk line at y = 25 mil
    band(
        &mut h,
        doc,
        Point::new(mil(-1.0), mil(-15.0)),
        Point::new(mil(-20.0), mil(10.0)),
        egui::Modifiers::SHIFT,
    );
    let kinds = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[doc].as_ref().unwrap().board();
        let mut k: Vec<_> = p.board_selection[doc]
            .iter()
            .map(|i| b.kind_of(*i))
            .collect();
        k.sort_by_key(|x| format!("{x:?}"));
        k
    };
    assert_eq!(
        kinds,
        [Some(tr_model::ObjKind::Pad); 2],
        "Shift + touching adds the left pad"
    );
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(pads(&h), 0, "both pads deleted");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(pads(&h), 2, "one undo step");
}
