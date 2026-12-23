//! Owner click-test #4 item 1: rubber-band (area) selection by a left-drag from empty space – left→right selects the
//! objects fully inside, right→left the objects touching the frame, Shift / Ctrl add; Ctrl+click toggles one object;
//! the selected set moves as one (one undo step).
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point, Rect};
use tr_ui::TracetiumApp;

fn project() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-area-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn harness() -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(&project()).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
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

/// Left-drag from `a` to `b` (world points) with modifiers `m`.
fn band(h: &mut Harness<'static, TracetiumApp>, a: Point, b: Point, m: egui::Modifiers) {
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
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

fn sel(h: &Harness<'static, TracetiumApp>) -> Vec<SchKind> {
    let p = h.state().project.as_ref().unwrap();
    let s = &p.sheets["Child.SchDoc"].as_ref().unwrap().sheet;
    let mut k: Vec<SchKind> = p
        .selection
        .get("Child.SchDoc")
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|id| s.get(*id).map(|o| o.kind))
        .collect();
    k.sort_by_key(|k| format!("{k:?}"));
    k
}

fn sample_sheet() -> tr_model::sch::Sheet {
    let prj = project();
    tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Child.SchDoc")).unwrap()
}

#[test]
fn in_area_inside_vs_touching() {
    use tr_render::pick::in_area;
    let s = sample_sheet();
    let kinds = |ids: Vec<tr_model::sch::SchId>| {
        let mut k: Vec<SchKind> = ids.iter().map(|id| s.get(*id).unwrap().kind).collect();
        k.sort_by_key(|k| format!("{k:?}"));
        k
    };
    let all = Rect::new(
        Point::new(mil(-100000.0), mil(-100000.0)),
        Point::new(mil(100000.0), mil(100000.0)),
    );
    let every = kinds(in_area(&s, all, false));
    assert!(
        every.contains(&SchKind::Component)
            && every.contains(&SchKind::Port)
            && every.contains(&SchKind::PowerPort)
    );
    assert!(
        !every.contains(&SchKind::Designator) && !every.contains(&SchKind::Pin),
        "only top-level objects"
    );
    // a small frame across the middle of the port body: only touching selects it
    let cross = Rect::new(
        Point::new(mil(5200.0), mil(1950.0)),
        Point::new(mil(5400.0), mil(2250.0)),
    );
    assert_eq!(kinds(in_area(&s, cross, true)), vec![SchKind::Port]);
    assert!(in_area(&s, cross, false).is_empty());
    // a frame around the whole port body selects it inside, too
    let around = Rect::new(
        Point::new(mil(4900.0), mil(1800.0)),
        Point::new(mil(5800.0), mil(2200.0)),
    );
    assert!(kinds(in_area(&s, around, false)).contains(&SchKind::Port));
}

#[test]
fn rubber_band_selects_moves_and_ctrl_click_toggles() {
    let mut h = harness();
    // left→right around the port body only
    band(
        &mut h,
        Point::new(mil(4900.0), mil(1800.0)),
        Point::new(mil(5800.0), mil(2200.0)),
        egui::Modifiers::NONE,
    );
    assert_eq!(sel(&h), vec![SchKind::Port]);
    // right→left crossing: the same small frame across the middle of the port body touches it
    band(
        &mut h,
        Point::new(mil(5400.0), mil(2250.0)),
        Point::new(mil(5200.0), mil(1950.0)),
        egui::Modifiers::NONE,
    );
    assert_eq!(sel(&h), vec![SchKind::Port]);
    // a left→right frame that only crosses the port selects nothing (and clears the selection); it starts on empty
    // space above the port (a press on the port itself would drag it)
    band(
        &mut h,
        Point::new(mil(5200.0), mil(2250.0)),
        Point::new(mil(5400.0), mil(1950.0)),
        egui::Modifiers::NONE,
    );
    assert!(sel(&h).is_empty());
    // Shift adds: port, then the power port (VCC at 3000, 4000)
    band(
        &mut h,
        Point::new(mil(5400.0), mil(2250.0)),
        Point::new(mil(5200.0), mil(1950.0)),
        egui::Modifiers::NONE,
    );
    band(
        &mut h,
        Point::new(mil(3300.0), mil(4050.0)),
        Point::new(mil(2950.0), mil(3950.0)),
        egui::Modifiers::SHIFT,
    );
    // (the crossing frame also touches the power port's wire)
    assert_eq!(
        sel(&h),
        vec![SchKind::Port, SchKind::PowerPort, SchKind::Wire]
    );
    // the selected set drags as one: grab the port body, move 200 mil right → both moved, one undo step
    let before: Vec<Point> = {
        let p = h.state().project.as_ref().unwrap();
        let s = &p.sheets["Child.SchDoc"].as_ref().unwrap().sheet;
        [SchKind::Port, SchKind::PowerPort]
            .iter()
            .map(|k| s.of_kind(*k).next().unwrap().location)
            .collect()
    };
    band(
        &mut h,
        Point::new(mil(5300.0), mil(2030.0)),
        Point::new(mil(5500.0), mil(2030.0)),
        egui::Modifiers::NONE,
    );
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets["Child.SchDoc"].as_ref().unwrap();
    let after: Vec<Point> = [SchKind::Port, SchKind::PowerPort]
        .iter()
        .map(|k| ed.sheet.of_kind(*k).next().unwrap().location)
        .collect();
    assert_eq!(after[0].x - before[0].x, mil(200.0));
    assert_eq!(after[1].x - before[1].x, mil(200.0));
    assert!(ed.can_undo());
    // Ctrl+click toggles the power port out of the selection
    let view = p.views["Child.SchDoc"];
    let at = view.to_screen(Point::new(after[1].x + mil(30.0), after[1].y + mil(100.0)));
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::CTRL));
    h.hover_at(at);
    h.run();
    press(&mut h, at, true, egui::Modifiers::CTRL);
    press(&mut h, at, false, egui::Modifiers::CTRL);
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(sel(&h), vec![SchKind::Port, SchKind::Wire]);
}

fn board_harness() -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(&project()).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

/// Left-drag on the board canvas between two world points (modifiers `m`).
fn board_band(h: &mut Harness<'static, TracetiumApp>, a: Point, b: Point, m: egui::Modifiers) {
    let view = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"];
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
fn board_rubber_band_inside_and_touching() {
    let mut h = board_harness();
    let (r1, all) = {
        let b = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board();
        let c = b.components().iter().next().unwrap().id;
        let mut all = Rect::EMPTY;
        for k in b.components().iter() {
            all = all.union(tr_render::board_pick::component_box(b, k.id));
        }
        ((c, tr_render::board_pick::component_box(b, c)), all)
    };
    let sel = |h: &Harness<'static, TracetiumApp>| {
        h.state()
            .project
            .as_ref()
            .unwrap()
            .board_selection
            .get("Demo.PcbDoc")
            .cloned()
            .unwrap_or_default()
    };
    // left→right around the first part (frame 100 mil larger, starting off the board objects)
    let m = mil(100.0);
    let (lo, hi) = (r1.1.min - Point::new(m, m), r1.1.max + Point::new(m, m));
    board_band(
        &mut h,
        Point::new(lo.x, hi.y),
        Point::new(hi.x, lo.y),
        egui::Modifiers::NONE,
    );
    assert!(
        sel(&h).contains(&r1.0.into()),
        "inside frame selects the part: {:?}",
        sel(&h)
    );
    // right→left crossing only the right half of the part: touching selects it, inside would not
    let mid = r1.1.center();
    board_band(
        &mut h,
        Point::new(hi.x, hi.y),
        Point::new(mid.x, lo.y),
        egui::Modifiers::NONE,
    );
    assert!(
        sel(&h).contains(&r1.0.into()),
        "crossing frame touches the part"
    );
    board_band(
        &mut h,
        Point::new(mid.x, hi.y),
        Point::new(hi.x, lo.y),
        egui::Modifiers::NONE,
    );
    assert!(!sel(&h).contains(&r1.0.into()), "half inside is not inside");
    // a frame around every part selects all parts
    let big = mil(300.0);
    board_band(
        &mut h,
        Point::new(all.min.x - big, all.max.y + big),
        Point::new(all.max.x + big, all.min.y - big),
        egui::Modifiers::NONE,
    );
    let n = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board()
        .components()
        .iter()
        .count();
    let comps = sel(&h)
        .iter()
        .filter(|id| {
            h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
                .as_ref()
                .unwrap()
                .board()
                .kind_of(**id)
                == Some(tr_model::ObjKind::Component)
        })
        .count();
    assert_eq!(comps, n);
}

fn menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Select ⏵").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

#[test]
fn edit_select_modes_and_all() {
    let mut h = harness();
    let all = sample_sheet()
        .objects
        .iter()
        .filter(|o| !o.deleted && o.owner.is_none() && !o.kind.is_non_graphical())
        .count();
    // Touching Rectangle: even a left→right frame selects what it only crosses
    menu(&mut h, "Touching Rectangle");
    band(
        &mut h,
        Point::new(mil(5200.0), mil(2250.0)),
        Point::new(mil(5400.0), mil(1950.0)),
        egui::Modifiers::NONE,
    );
    assert_eq!(sel(&h), vec![SchKind::Port]);
    // the mode is used once: the same drag again is a plain left→right (inside) frame → nothing
    band(
        &mut h,
        Point::new(mil(5200.0), mil(2250.0)),
        Point::new(mil(5400.0), mil(1950.0)),
        egui::Modifiers::NONE,
    );
    assert!(sel(&h).is_empty());
    // Outside Area around the port body: everything except the port
    menu(&mut h, "Outside Area");
    band(
        &mut h,
        Point::new(mil(4900.0), mil(1800.0)),
        Point::new(mil(5800.0), mil(2200.0)),
        egui::Modifiers::NONE,
    );
    let s = sel(&h);
    assert_eq!(s.len(), all - 1, "{s:?}");
    assert!(!s.contains(&SchKind::Port));
    // All
    menu(&mut h, "All  Ctrl+A");
    assert_eq!(sel(&h).len(), all);
}
