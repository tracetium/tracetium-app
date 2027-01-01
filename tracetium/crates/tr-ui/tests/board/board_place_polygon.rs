//! RUNBOOK §4g gap 8 [UX-BASE board place] – Place › Polygon Pour on a board: Place › Polygon Pour (menu, Active Bar,
//! P, G), each click adds a corner (45° start corner like Place › Line), Esc / right-click closes an outline of ≥ 3
//! corners on the current copper layer (net of the copper under the first corner, default pour settings) and pours it
//! at once – one undo step "Place Polygon Pour"; the tool repeats, Esc without corners leaves it. File › Save appends
//! a Polygons6 record + the fill records and the file reads back with the pours by value.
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

fn polys(b: &tr_model::Board) -> Vec<tr_model::Polygon> {
    b.polygons().iter().cloned().collect()
}

fn corners(r: &tr_model::Polygon) -> Vec<Point> {
    r.outline.vertices.iter().map(|v| v.p).collect()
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
        "tr-ui-place-polygon-{tag}-{}-{:?}",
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

/// The outline used below: its first corner lies on the sample's top pad P1 (centre 251.97 / 322.83 mil, 30 mil
/// square, net of index 2), so the pour takes that net and connects to the pad.
const OUTLINE: [(f64, f64); 4] = [
    (245.0, 315.0),
    (700.0, 315.0),
    (700.0, 700.0),
    (245.0, 700.0),
];

fn outline(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View) {
    for (x, y) in OUTLINE {
        click(h, view.to_screen(p(x, y)));
    }
}

#[test]
fn place_polygon_pour_from_the_menu_and_the_keyboard_then_save() {
    let (mut h, dir) = harness("place");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let before = board(&h);
    let n0 = polys(&before).len();
    let pad_net = before
        .pads()
        .iter()
        .find(|q| near(q.position, p(251.9685, 322.8346)))
        .and_then(|q| q.net)
        .expect("sample pad P1 has a net");
    let d0 = depth(&mut h);
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Polygon Pour  P, G").click();
    h.run();
    assert_eq!(tool_name(&h), Some("Polygon Pour"));
    outline(&mut h, &view);
    assert_eq!(
        polys(&board(&h)).len(),
        n0,
        "corners only, nothing placed yet"
    );
    key(&mut h, egui::Key::Escape);
    let ps = polys(&board(&h));
    assert_eq!(ps.len(), n0 + 1, "Esc closes the outline");
    let new = ps
        .iter()
        .find(|x| before.polygons().get(x.id).is_none())
        .unwrap()
        .clone();
    let c = corners(&new);
    assert_eq!(c.len(), 4, "{c:?}");
    for (x, y) in OUTLINE {
        assert!(c.iter().any(|q| near(*q, p(x, y))), "{c:?} lacks {x} {y}");
    }
    assert_eq!(
        (new.layer, new.net, new.settings.fill),
        (
            tr_model::Layer::Copper(0),
            Some(pad_net),
            tr_model::PourFill::Solid
        )
    );
    let top = before
        .polygons()
        .iter()
        .map(|x| x.settings.priority)
        .max()
        .unwrap_or(0);
    assert_eq!(new.settings.priority, top + 1, "poured last");
    let fill = new.fill.clone().expect("poured at once");
    assert!(!fill.is_empty());
    let area: i128 = fill.iter().map(|s| s.outer.signed_area2().abs()).sum();
    let full = (mil(455.0) as i128) * (mil(385.0) as i128) * 2;
    assert!(
        area > full / 4 && area <= full,
        "pour covers the outline: {area} of {full}"
    );
    assert!(new.name.contains("_L01_P"), "{}", new.name);
    assert_eq!(depth(&mut h), d0 + 1, "placing + pouring = one undo step");
    // the tool repeats; Esc without corners leaves it; two corners + Esc place nothing
    assert_eq!(tool_name(&h), Some("Polygon Pour"));
    click(&mut h, view.to_screen(p(900.0, 400.0)));
    click(&mut h, view.to_screen(p(1000.0, 400.0)));
    key(&mut h, egui::Key::Escape);
    assert_eq!(
        polys(&board(&h)).len(),
        n0 + 1,
        "two corners make no polygon"
    );
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None, "Esc without corners leaves the tool");
    // P, G over the board: a second pour (no copper under the first corner – no net)
    h.hover_at(view.to_screen(p(900.0, 400.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::G);
    assert_eq!(
        tool_name(&h),
        Some("Polygon Pour"),
        "P, G starts Place Polygon Pour"
    );
    for (x, y) in [
        (900.0, 400.0),
        (1100.0, 400.0),
        (1100.0, 600.0),
        (900.0, 600.0),
    ] {
        click(&mut h, view.to_screen(p(x, y)));
    }
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let ps2 = polys(&board(&h));
    assert_eq!(ps2.len(), n0 + 2);
    let second = ps2.last().unwrap().clone();
    assert_eq!(second.net, None);
    // without a net all its copper is dead copper: the board and Properties say so, and the area is no -0.000
    let shown = tr_render::board::build_scene(&board(&h)).placeholders;
    let texts: Vec<String> = shown.iter().map(|x| x.label()).collect();
    assert_eq!(texts, ["polygon pour without net and copper"]);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.into(), vec![second.id.into()]);
    h.run();
    h.get_by_label("0.000 mm²");
    h.get_by_label("A pour without a net has no copper while Remove Dead Copper is on. Choose a net or switch it off.");
    assert_ne!(second.name, new.name, "names stay unique");
    // Undo / Redo
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(
        polys(&board(&h)).len(),
        n0 + 1,
        "Ctrl+Z removes the second pour"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(polys(&board(&h)).len(), n0 + 2, "Ctrl+Y brings it back");
    let model = board(&h);
    // File › Save → the file reads back with both pours, their outlines, nets and fills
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
    let bp = polys(&back);
    assert_eq!(bp.len(), n0 + 2, "saved file has both pours");
    for (a, b) in bp.iter().zip(model.polygons().iter()) {
        let (mut a, mut b) = (a.clone(), b.clone());
        a.id = tr_model::PolygonId(0);
        b.id = tr_model::PolygonId(0);
        assert_eq!(a, b, "read back equal");
    }
    assert!(bp[n0].fill.as_ref().is_some_and(|f| !f.is_empty()));
}

#[test]
fn a_placed_pour_is_selectable_and_repours() {
    let (mut h, _dir) = harness("select");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(p(500.0, 500.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::G);
    outline(&mut h, &view);
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let new = polys(&board(&h)).last().unwrap().clone();
    // a click on a free spot inside the pour (right of the string "R1") selects the polygon (Properties shows it)
    click(&mut h, view.to_screen(p(700.0, 650.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(new.id.0)]);
    let d0 = depth(&mut h);
    h.state_mut().repour_selected(DOC);
    h.run();
    assert_eq!(
        depth(&mut h),
        d0 + 1,
        "Repour Selected works on the new pour"
    );
    let again = polys(&board(&h)).last().unwrap().clone();
    assert_eq!(again.fill, new.fill, "same pour again");
}
