//! RUNBOOK §4g gap 8 [UX-BASE board place] – Place › Solid Region on a board: Place › Solid Region (menu, Active Bar,
//! P, R), each click adds a corner (45° start corner like Place › Line), Esc / right-click closes a region of ≥ 3
//! corners on the current layer (kind Copper, net of the copper under the first corner – none here), one undo step
//! "Place Solid Region"; the tool repeats, Esc without corners leaves it. A click inside the region selects it;
//! Ctrl+C / Ctrl+V copies it, Delete removes it (one undo step each); File › Save writes the regions (appended to
//! `Regions6` + `ShapeBasedRegions6` after the sample's pour fill record) and the file reads back with them.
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

fn regions(b: &tr_model::Board) -> Vec<tr_model::Region> {
    b.regions().iter().cloned().collect()
}

fn corners(r: &tr_model::Region) -> Vec<Point> {
    r.shape.outer.vertices.iter().map(|v| v.p).collect()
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

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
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

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-place-region-{tag}-{}-{:?}",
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
    (h, dir)
}

fn tool_name(h: &Harness<'static, TracetiumApp>) -> Option<&'static str> {
    h.state().tool.as_ref().map(|t| t.name())
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.1) && (a.y - b.y).abs() <= mm(0.1)
}

fn square(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View, x: f64, y: f64) {
    for (dx, dy) in [(0.0, 0.0), (200.0, 0.0), (200.0, 100.0), (0.0, 100.0)] {
        click(h, view.to_screen(p(x + dx, y + dy)));
    }
}

#[test]
fn place_region_from_the_menu_and_the_keyboard_then_save() {
    let (mut h, dir) = harness("place");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = regions(&board(&h)).len();
    let d0 = depth(&mut h);
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Solid Region  P, R").click();
    h.run();
    assert_eq!(tool_name(&h), Some("Solid Region"));
    square(&mut h, &view, 250.0, 1000.0);
    assert_eq!(
        regions(&board(&h)).len(),
        n0,
        "corners only, nothing placed yet"
    );
    key(&mut h, egui::Key::Escape);
    let r = regions(&board(&h));
    assert_eq!(r.len(), n0 + 1, "Esc closes the region");
    let new = r.last().unwrap().clone();
    let c = corners(&new);
    assert_eq!(c.len(), 4, "{c:?}");
    for (x, y) in [
        (250.0, 1000.0),
        (450.0, 1000.0),
        (450.0, 1100.0),
        (250.0, 1100.0),
    ] {
        assert!(c.iter().any(|q| near(*q, p(x, y))), "{c:?} lacks {x} {y}");
    }
    assert!(
        new.shape.outer.signed_area2() < 0,
        "outer ring stored clockwise"
    );
    assert_eq!(
        (new.kind, new.net, new.component, new.layer),
        (
            tr_model::RegionKind::Copper,
            None,
            None,
            tr_model::Layer::Copper(0)
        )
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // the tool repeats; Esc without corners leaves it; two corners + Esc place nothing
    assert_eq!(tool_name(&h), Some("Solid Region"));
    click(&mut h, view.to_screen(p(600.0, 1000.0)));
    click(&mut h, view.to_screen(p(700.0, 1000.0)));
    key(&mut h, egui::Key::Escape);
    assert_eq!(
        regions(&board(&h)).len(),
        n0 + 1,
        "two corners make no region"
    );
    assert_eq!(tool_name(&h), Some("Solid Region"));
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None, "Esc without corners leaves the tool");
    // P, R over the board: a second region with a diagonal edge (45° corner inserted)
    h.hover_at(view.to_screen(p(700.0, 1000.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::R);
    assert_eq!(
        tool_name(&h),
        Some("Solid Region"),
        "P, R starts Place Solid Region"
    );
    click(&mut h, view.to_screen(p(700.0, 1000.0)));
    click(&mut h, view.to_screen(p(900.0, 1000.0)));
    click(&mut h, view.to_screen(p(800.0, 1150.0)));
    key(&mut h, egui::Key::Escape);
    let r2 = regions(&board(&h));
    assert_eq!(r2.len(), n0 + 2);
    assert!(corners(r2.last().unwrap()).len() >= 3);
    key(&mut h, egui::Key::Escape);
    // Undo / Redo
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(
        regions(&board(&h)).len(),
        n0 + 1,
        "Ctrl+Z removes the second region"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(regions(&board(&h)).len(), n0 + 2, "Ctrl+Y brings it back");
    // File › Save → the file reads back with both regions
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let br = regions(&back);
    assert_eq!(br.len(), n0 + 2, "saved file has both regions");
    assert!(br
        .iter()
        .any(|x| corners(x).len() == 4 && corners(x).iter().any(|q| near(*q, p(250.0, 1000.0)))));
    assert!(br
        .iter()
        .skip(n0)
        .all(|x| x.layer == tr_model::Layer::Copper(0)
            && x.net.is_none()
            && x.kind == tr_model::RegionKind::Copper));
}

#[test]
fn click_selects_a_region_copy_paste_delete_and_save() {
    let (mut h, dir) = harness("edit");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = regions(&board(&h)).len();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Solid Region  P, R").click();
    h.run();
    square(&mut h, &view, 250.0, 1000.0);
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let r0 = regions(&board(&h)).last().unwrap().clone();
    // a click inside the region selects it (and the Properties panel shows "Region")
    click(&mut h, view.to_screen(p(350.0, 1050.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(r0.id.0)]);
    h.run();
    assert!(
        h.query_by_label("Region").is_some(),
        "Properties shows Region"
    );
    let d0 = depth(&mut h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::C);
    h.run();
    let a0 = corners(&r0)[0];
    let target = Point::new(a0.x + mm(10.0), a0.y);
    h.hover_at(view.to_screen(target));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    h.run();
    // QUEUE Q-022: the paste floats on the cursor until a click places it
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: view.to_screen(target),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let r = regions(&board(&h));
    assert_eq!(r.len(), n0 + 2, "Ctrl+V pastes the region");
    let new = r.iter().rev().find(|x| x.id != r0.id).unwrap().clone();
    assert!(
        near(corners(&new)[0], target),
        "{:?} vs {:?}",
        corners(&new)[0],
        target
    );
    let d = |x: &tr_model::Region| corners(x)[2] - corners(x)[0];
    assert_eq!(d(&new), d(&r0), "same shape");
    assert_eq!(depth(&mut h), d0 + 1);
    assert_eq!(selection(&h), vec![tr_model::ObjectId(new.id.0)]);
    key(&mut h, egui::Key::Delete);
    assert_eq!(
        regions(&board(&h)).len(),
        n0 + 1,
        "Delete removes the region"
    );
    assert_eq!(depth(&mut h), d0 + 2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(regions(&back).len(), n0 + 1);
    // the structural save re-read the board (new ids): select the region again, delete, save – gone from the file
    click(&mut h, view.to_screen(p(350.0, 1050.0)));
    let r1 = regions(&board(&h));
    assert_eq!(
        selection(&h),
        vec![tr_model::ObjectId(r1.last().unwrap().id.0)]
    );
    key(&mut h, egui::Key::Delete);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        regions(&back).len(),
        n0,
        "deleted region is gone from the file"
    );
}
