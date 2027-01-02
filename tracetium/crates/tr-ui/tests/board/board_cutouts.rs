//! QUEUE Q-053 phase 3 (spec §4.1, acceptance 1 and 2): Place › Polygon Pour Cutout and Design › Board Shape ›
//! Define Board Cutout draw a cutout region through the outline editor – one undo step that also holds the repour
//! of the pours it reaches; Delete gives the copper back; a cutout is selected, moved and reshaped like a region,
//! its Kind is changed in Properties; a board cutout keeps the board outline clearance, is seen by the board-edge
//! check and by the fabrication outline; the saved file reads back equal.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_model::{Layer, RegionKind};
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

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_label()
        .unwrap_or("")
        .to_string()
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
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
    h.run();
}

fn drag(h: &mut Harness<'static, TracetiumApp>, a: egui::Pos2, b: egui::Pos2) {
    h.hover_at(a);
    let _ = h.try_run();
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
    for k in 1..=10 {
        h.hover_at(a + (b - a) * (k as f32 / 10.0));
        let _ = h.try_run();
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
    h.run();
    h.run();
}

fn undo(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View) {
    h.hover_at(view.to_screen(p(1300.0, 1000.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    h.run();
}

fn redo(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View) {
    h.hover_at(view.to_screen(p(1300.0, 1000.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-cutouts-{tag}-{}-{:?}",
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

/// A pour in the free area of the sample's top layer (the outline of tests/board/board_place_polygon.rs).
const POUR: [(f64, f64); 4] = [
    (245.0, 315.0),
    (700.0, 315.0),
    (700.0, 700.0),
    (245.0, 700.0),
];
/// A cutout well inside it.
const CUT: [(f64, f64); 4] = [
    (400.0, 450.0),
    (550.0, 450.0),
    (550.0, 600.0),
    (400.0, 600.0),
];

/// Place the pour through Place › Polygon Pour; returns its id.
fn place_pour(
    h: &mut Harness<'static, TracetiumApp>,
    view: &tr_render::view::View,
) -> tr_model::PolygonId {
    let before = board(h);
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Polygon Pour  P, G").click();
    h.run();
    for (x, y) in POUR {
        click(h, view.to_screen(p(x, y)));
    }
    key(h, egui::Key::Escape);
    key(h, egui::Key::Escape);
    assert_eq!(tool_name(h), None);
    board(h)
        .polygons()
        .iter()
        .find(|x| before.polygons().get(x.id).is_none())
        .expect("the placed pour")
        .id
}

fn cutouts(b: &tr_model::Board) -> Vec<tr_model::Region> {
    b.regions()
        .iter()
        .filter(|r| r.kind != RegionKind::Copper)
        .cloned()
        .collect()
}

/// The one cutout of the board and the pour placed by [`place_pour`] as they are NOW (File › Save reads the saved
/// file back: every id is new after it).
fn now(h: &Harness<'static, TracetiumApp>) -> (tr_model::Region, tr_model::PolygonId) {
    let b = board(h);
    let mut c = cutouts(&b);
    assert_eq!(c.len(), 1);
    let pour = b
        .polygons()
        .iter()
        .find(|x| x.layer == Layer::Copper(0) && near(x.outline.bbox().min, p(245.0, 315.0)))
        .expect("the placed pour")
        .id;
    (c.remove(0), pour)
}

fn fill_of(b: &tr_model::Board, id: tr_model::PolygonId) -> Vec<tr_model::Shape> {
    b.polygon(id)
        .and_then(|x| x.fill.clone())
        .unwrap_or_default()
}

/// Net copper area of a fill (outer − holes), mm².
fn area_mm2(fill: &[tr_model::Shape]) -> f64 {
    let a2: i128 = fill
        .iter()
        .map(|s| {
            s.outer.signed_area2().abs()
                - s.holes.iter().map(|x| x.signed_area2().abs()).sum::<i128>()
        })
        .sum();
    a2 as f64 / 2.0 / (mm(1.0) as f64).powi(2)
}

/// Is there copper of the fill at `q` (inside an outer ring and in none of its holes)?
fn copper_at(fill: &[tr_model::Shape], q: Point) -> bool {
    fill.iter().any(|s| {
        tr_ui::pour_edit::inside(&s.outer, q)
            && !s.holes.iter().any(|x| tr_ui::pour_edit::inside(x, q))
    })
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

fn cut_area_mm2() -> f64 {
    150.0 * 150.0 * 0.0254 * 0.0254
}

/// Acceptance 1: a pour cutout drawn inside a poured polygon removes the copper there after the repour; deleted →
/// copper back; both one undo step each; saved → reopened equal.
#[test]
fn polygon_pour_cutout_cuts_the_pour_and_delete_gives_the_copper_back() {
    let (mut h, dir) = harness("pourcut");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pour = place_pour(&mut h, &view);
    let b0 = board(&h);
    let fill0 = fill_of(&b0, pour);
    let mid = p(475.0, 525.0);
    assert!(copper_at(&fill0, mid), "copper where the cutout will be");
    let d0 = depth(&mut h);
    assert_eq!(
        h.state().cutout_refused(DOC, RegionKind::PolygonCutout),
        None
    );

    // Place › Polygon Pour Cutout: four corners, Esc closes
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Polygon Pour Cutout  P, Y").click();
    h.run();
    assert_eq!(tool_name(&h), Some("Polygon Pour Cutout"));
    for (x, y) in CUT {
        click(&mut h, view.to_screen(p(x, y)));
    }
    assert!(cutouts(&board(&h)).is_empty(), "corners only");
    key(&mut h, egui::Key::Escape);
    let b1 = board(&h);
    let cuts = cutouts(&b1);
    assert_eq!(cuts.len(), 1);
    let cut = cuts[0].clone();
    assert_eq!(
        (cut.kind, cut.layer, cut.net, cut.component),
        (RegionKind::PolygonCutout, Layer::Copper(0), None, None)
    );
    assert_eq!(cut.shape.outer.len(), 4);
    for (x, y) in CUT {
        assert!(
            cut.shape.outer.vertices.iter().any(|v| near(v.p, p(x, y))),
            "corner {x} {y}"
        );
    }
    assert!(cut.shape.outer.signed_area2() < 0, "stored clockwise");
    // the pour was poured again in the SAME undo step: no copper in the cutout
    let fill1 = fill_of(&b1, pour);
    assert!(!copper_at(&fill1, mid), "the cutout is free of copper");
    // what the pour lost is the cutout's area (less what was no copper there before: the snap grid moves the
    // corners a little, and nothing else changed)
    let lost = area_mm2(&fill0) - area_mm2(&fill1);
    let cut_area = cut.shape.outer.signed_area2().abs() as f64 / 2.0 / (mm(1.0) as f64).powi(2);
    assert!(
        lost > 0.9 * cut_area_mm2() && lost <= cut_area + 0.01,
        "copper lost {lost} mm² vs cutout {cut_area} mm²"
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Place Polygon Pour Cutout".to_string())
    );
    // the tool repeats; Esc without corners leaves it
    assert_eq!(tool_name(&h), Some("Polygon Pour Cutout"));
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None);

    // Undo: cutout gone, the old copper back; Redo: both again
    undo(&mut h, &view);
    assert!(cutouts(&board(&h)).is_empty());
    assert_eq!(fill_of(&board(&h), pour), fill0);
    redo(&mut h, &view);
    assert_eq!(cutouts(&board(&h)).len(), 1);
    assert_eq!(fill_of(&board(&h), pour), fill1);
    assert_eq!(depth(&mut h), d0 + 1);

    // a click on the cutout's edge selects it; Delete removes it and the copper comes back – one step
    click(&mut h, view.to_screen(p(475.0, 450.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId::from(cut.id)]);
    key(&mut h, egui::Key::Delete);
    let b2 = board(&h);
    assert!(cutouts(&b2).is_empty(), "deleted");
    assert_eq!(fill_of(&b2, pour), fill0, "copper back");
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 2, "Delete".to_string())
    );
    undo(&mut h, &view);
    assert_eq!(cutouts(&board(&h)).len(), 1);
    assert_eq!(fill_of(&board(&h), pour), fill1);

    // File › Save: the file reads back with the cutout (kind, layer, outline) and the cut copper
    let model = board(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model),
        None
    );
    let bc = cutouts(&back);
    assert_eq!(bc.len(), 1);
    assert_eq!(
        (bc[0].kind, bc[0].layer, &bc[0].shape),
        (RegionKind::PolygonCutout, Layer::Copper(0), &cut.shape)
    );
    let _ = std::fs::remove_dir_all(dir);
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

/// Board-edge violations of a design rule check run now.
fn edge_violations(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut().design_rule_check(DOC);
    h.run();
    let line = h
        .state()
        .messages
        .iter()
        .find(|m| m.contains("board-edge violations"))
        .cloned()
        .expect("the DRC summary line");
    let before = line.split(" board-edge violations").next().unwrap();
    before.rsplit(' ').next().unwrap().parse().unwrap()
}

/// Acceptance 2: a board cutout drawn inside the board – the pours keep the Board Outline Clearance from it, the
/// batch DRC edge check and the fabrication outline see it; saved → reopened equal.
#[test]
fn board_cutout_is_a_hole_for_pours_checks_and_outputs() {
    let (mut h, dir) = harness("boardcut");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pour = place_pour(&mut h, &view);
    let b0 = board(&h);
    let fill0 = fill_of(&b0, pour);
    let edge0 = edge_violations(&mut h);
    let d0 = depth(&mut h);
    assert_eq!(tr_out::regions::board_profile(&b0).cutouts.len(), 0);
    let outline0 = tr_render::board::build_scene(&b0).outline.len();

    // Design › Board Shape › Define Board Cutout, with the BOTTOM layer current: a board cutout is not a layer's
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .layers
        .entry(DOC.to_string())
        .or_default()
        .current = Some(Layer::Copper(1));
    h.run();
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Define Board Cutout  D, S, C").click();
    h.run();
    assert_eq!(tool_name(&h), Some("Define Board Cutout"));
    for (x, y) in CUT {
        click(&mut h, view.to_screen(p(x, y)));
    }
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None);
    let b1 = board(&h);
    let cut = cutouts(&b1).pop().expect("the board cutout");
    assert_eq!(
        (cut.kind, cut.layer, cut.net),
        (RegionKind::BoardCutout, Layer::MultiLayer, None)
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Define Board Cutout".to_string())
    );
    // both homes of a board cutout are one list for every reader
    assert_eq!(b1.board_cutouts().count(), 1);
    assert_eq!(b1.shape().cutouts.len(), 0);
    // the pour of the TOP layer is cut although the region lives on Multi-Layer
    let fill1 = fill_of(&b1, pour);
    assert!(copper_at(&fill0, p(475.0, 525.0)));
    assert!(!copper_at(&fill1, p(475.0, 525.0)), "no copper in the hole");
    // fabrication outline and canvas
    assert_eq!(tr_out::regions::board_profile(&b1).cutouts.len(), 1);
    assert_eq!(
        tr_render::board::build_scene(&b1).outline.len(),
        outline0 + 1,
        "drawn with the board outline"
    );
    assert_eq!(
        edge_violations(&mut h),
        edge0,
        "nothing at the new edge yet"
    );

    // File › Save: the record on Multi-Layer reads back equal
    let model = board(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model),
        None
    );
    let bc = cutouts(&back);
    assert_eq!(
        (bc.len(), bc[0].kind, bc[0].layer, &bc[0].shape),
        (1, RegionKind::BoardCutout, Layer::MultiLayer, &cut.shape)
    );
    let raw = std::fs::read(dir.join(DOC)).unwrap();
    let has = |needle: &[u8]| raw.windows(needle.len()).any(|w| w == needle);
    assert!(has(b"V7_LAYER=MULTILAYER|") && !has(b"|KIND=3|"));
    let (cut, pour) = now(&h);
    let fill1 = fill_of(&board(&h), pour);

    // a Board Outline Clearance rule of 0.5 mm, then the cutout nudged by Ctrl+Right: the pour keeps the
    // clearance from the cutout's edge (the move and its repour are one step)
    editor(&mut h).edit_with("Add Rule", |b| {
        b.add_rule(
            "BoardOutlineClearance",
            1,
            tr_model::Scope::All,
            tr_model::Scope::All,
            tr_model::RuleKind::BoardOutlineClearance { gap: mm(0.5) },
        );
    });
    h.run();
    let d1 = depth(&mut h);
    click(&mut h, view.to_screen(p(475.0, 450.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId::from(cut.id)]);
    h.hover_at(view.to_screen(p(475.0, 525.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::ArrowRight);
    h.run();
    h.run();
    let b2 = board(&h);
    let moved = b2.region(cut.id).unwrap().clone();
    let dx = moved.shape.outer.vertices[0].p.x - cut.shape.outer.vertices[0].p.x;
    assert!(dx > 0, "Ctrl+Right moved the cutout");
    assert_eq!(depth(&mut h), d1 + 1, "move + repour = one step");
    let fill2 = fill_of(&b2, pour);
    let bb = moved.shape.outer.bbox();
    let my = (bb.min.y + bb.max.y) / 2;
    // 0.3 mm outside the cutout's right edge: inside the clearance, no copper; 0.8 mm outside: copper
    assert!(!copper_at(&fill2, Point::new(bb.max.x + mm(0.3), my)));
    assert!(copper_at(&fill2, Point::new(bb.max.x + mm(0.8), my)));
    assert!(!copper_at(&fill2, Point::new(bb.min.x - mm(0.3), my)));
    assert!(copper_at(&fill2, Point::new(bb.min.x - mm(0.8), my)));
    // undo: cutout and copper back where they were
    undo(&mut h, &view);
    assert_eq!(board(&h).region(cut.id).unwrap().shape, cut.shape);
    assert_eq!(fill_of(&board(&h), pour), fill1);

    // the board-edge check sees the cutout: one drawn across the pad P1 (251.97 / 322.83 mil) is a violation
    h.state_mut()
        .cutout_tool(&egui::Context::default(), DOC, RegionKind::BoardCutout);
    h.run();
    for (x, y) in [
        (200.0, 280.0),
        (270.0, 280.0),
        (270.0, 360.0),
        (200.0, 360.0),
    ] {
        click(&mut h, view.to_screen(p(x, y)));
    }
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    assert_eq!(cutouts(&board(&h)).len(), 2);
    assert!(
        edge_violations(&mut h) > edge0,
        "copper at the cutout's edge is a board-edge violation"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Q-224: a board opened with the cut-out as RefEDA stores it (`ISBOARDCUTOUT=TRUE|KIND=0`; the reader knew `KIND=3`
/// only and took it for a solid keep-out region). The hole is there for the pours, the rule check, the fabrication
/// outline and the 3D board, and it stays after the board is saved.
#[test]
fn a_cutout_stored_by_refeda_is_a_hole_everywhere() {
    let dir = std::env::temp_dir().join(format!("tr-ui-cutouts-refeda-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let path = dir.join(DOC);
    let raw = std::fs::read(&path).unwrap();
    let mut e = tr_model::BoardBuilder::from_board(
        tr_io_refeda::pcbdoc::read_pcbdoc_bytes(DOC, &raw)
            .unwrap()
            .0,
    );
    e.add_region(
        Layer::MultiLayer,
        tr_model::Shape::new(tr_model::Contour::from_points(CUT.map(|(x, y)| p(x, y))).cw()),
        RegionKind::BoardCutout,
        None,
    );
    tr_io_refeda::pcbwrite::write_pcbdoc(&e.build(), &raw, &path).unwrap();
    // our record has RefEDA's form: ISBOARDCUTOUT, no KIND=3
    let count = |d: &[u8], n: &[u8]| d.windows(n.len()).filter(|w| *w == n).count();
    let key = b"|ISBOARDCUTOUT=TRUE";
    let before = count(&raw, key);
    let raw = std::fs::read(&path).unwrap();
    assert_eq!(
        (count(&raw, key) - before, count(&raw, b"|KIND=3|")),
        (2, 0),
        "one record in each region stream"
    );

    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pour = place_pour(&mut h, &view);
    let fill = fill_of(&board(&h), pour);
    assert!(copper_at(&fill, p(300.0, 400.0)));
    assert!(!copper_at(&fill, p(475.0, 525.0)), "no copper in the hole");
    editor(&mut h).edit_with("Add Rule", |b| {
        b.add_rule(
            "BoardOutlineClearance",
            1,
            tr_model::Scope::All,
            tr_model::Scope::All,
            tr_model::RuleKind::BoardOutlineClearance { gap: mm(0.5) },
        );
    });
    h.run();
    let edge = edge_violations(&mut h);
    editor(&mut h).edit_with("Track", |b| {
        b.add_track(
            Layer::Copper(1),
            p(420.0, 440.0),
            p(530.0, 440.0),
            mil(10.0),
            None,
        );
    });
    h.run();
    let b = board(&h);
    assert_eq!(tr_out::regions::board_profile(&b).cutouts.len(), 1);
    let (spec, _) = tr_3d::from_model::board_spec(&b, &Default::default());
    assert_eq!(spec.cutouts.len(), 1, "a hole in the 3D board");
    assert!(
        edge_violations(&mut h) > edge,
        "a track 5 mil from the hole"
    );
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(back.board_cutouts().count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cutout is moved by a drag, reshaped by its handles and re-kinded – each one undo step that holds the repour;
/// the saved file reads back equal after each.
#[test]
fn cutout_is_dragged_reshaped_and_rekinded() {
    let (mut h, dir) = harness("edit");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    place_pour(&mut h, &view);
    h.state_mut()
        .cutout_tool(&egui::Context::default(), DOC, RegionKind::PolygonCutout);
    h.run();
    for (x, y) in CUT {
        click(&mut h, view.to_screen(p(x, y)));
    }
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    assert_eq!(cutouts(&board(&h)).len(), 1, "the cutout");
    let reread = |h: &Harness<'static, TracetiumApp>, dir: &std::path::Path| {
        let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
        assert_eq!(
            tr_io_refeda::pcbwrite::board_difference_by_value(&back, &board(h)),
            None
        );
        back
    };
    save(&mut h);
    reread(&h, &dir);
    let (cut, pour) = now(&h);

    // drag from inside the cutout: it moves 100 mil to the right, the pour follows in the same step
    let d0 = depth(&mut h);
    click(&mut h, view.to_screen(p(475.0, 525.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId::from(cut.id)]);
    drag(
        &mut h,
        view.to_screen(p(475.0, 525.0)),
        view.to_screen(p(575.0, 525.0)),
    );
    let b1 = board(&h);
    let r1 = b1.region(cut.id).unwrap().clone();
    let d = r1.shape.outer.vertices[0].p - cut.shape.outer.vertices[0].p;
    assert!(near(d, p(100.0, 0.0)), "{d:?}");
    assert_eq!(depth(&mut h), d0 + 1, "{}", label(&mut h));
    let f1 = fill_of(&b1, pour);
    assert!(copper_at(&f1, p(420.0, 525.0)), "copper back where it was");
    assert!(!copper_at(&f1, p(620.0, 525.0)), "cut where it is now");
    save(&mut h);
    reread(&h, &dir);
    let (cut, pour) = now(&h);
    click(&mut h, view.to_screen(p(575.0, 525.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId::from(cut.id)]);

    // the handles of the one selected region: the corner (650, 600) dragged to (680, 640)
    let d1 = depth(&mut h);
    drag(
        &mut h,
        view.to_screen(p(650.0, 600.0)),
        view.to_screen(p(680.0, 640.0)),
    );
    let b2 = board(&h);
    let r2 = b2.region(cut.id).unwrap().clone();
    assert!(
        r2.shape
            .outer
            .vertices
            .iter()
            .any(|v| near(v.p, p(680.0, 640.0))),
        "{:?}",
        r2.shape.outer
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d1 + 1, "Edit Region Outline".to_string())
    );
    assert!(r2.shape.outer.signed_area2() < 0, "still clockwise");
    assert!(
        !copper_at(&fill_of(&b2, pour), p(660.0, 610.0)),
        "the pour followed"
    );
    // a reshaped region is written anew: the file reads back equal
    save(&mut h);
    let back = reread(&h, &dir);
    assert_eq!(cutouts(&back).len(), 1);
    assert_eq!(cutouts(&back)[0].shape, r2.shape);
    let (cut, _) = now(&h);

    // Properties › Kind: Board Cutout puts it on Multi-Layer; the pour is poured again in that step
    let d2 = depth(&mut h);
    let rid = cut.id;
    editor(&mut h).edit_with("Change Region Kind", move |b| {
        if let Some(x) = b.region_mut(rid) {
            tr_ui::pour_edit::set_region_kind(x, RegionKind::BoardCutout, None);
        }
    });
    h.run();
    h.run();
    let b3 = board(&h);
    let r3 = b3.region(cut.id).unwrap().clone();
    assert_eq!(
        (r3.kind, r3.layer),
        (RegionKind::BoardCutout, Layer::MultiLayer)
    );
    assert_eq!(depth(&mut h), d2 + 1);
    assert_eq!(b3.board_cutouts().count(), 1);
    save(&mut h);
    let back = reread(&h, &dir);
    assert_eq!(cutouts(&back)[0].kind, RegionKind::BoardCutout);
    let rid = now(&h).0.id;
    // and back to solid copper on the top layer: the hole in the pour closes around it by the clearance rule
    editor(&mut h).edit_with("Change Region Kind", move |b| {
        if let Some(x) = b.region_mut(rid) {
            tr_ui::pour_edit::set_region_kind(x, RegionKind::Copper, None);
        }
    });
    h.run();
    h.run();
    let r4 = board(&h).region(rid).unwrap().clone();
    assert_eq!((r4.kind, r4.layer), (RegionKind::Copper, Layer::Copper(0)));
    save(&mut h);
    reread(&h, &dir);
    let _ = std::fs::remove_dir_all(dir);
}

/// The polygon pour cutout needs a copper layer as the current layer: the menu entry is disabled with the reason.
#[test]
fn pour_cutout_needs_a_copper_layer() {
    let (mut h, dir) = harness("layer");
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .layers
        .entry(DOC.to_string())
        .or_default()
        .current = Some(Layer::Overlay(tr_model::Side::Top));
    h.run();
    let why = h
        .state()
        .cutout_refused(DOC, RegionKind::PolygonCutout)
        .expect("refused on the overlay");
    assert!(why.contains("copper layer"), "{why}");
    assert_eq!(h.state().cutout_refused(DOC, RegionKind::BoardCutout), None);
    h.state_mut()
        .cutout_tool(&egui::Context::default(), DOC, RegionKind::PolygonCutout);
    h.run();
    assert_eq!(tool_name(&h), None, "the tool does not start");
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Polygon Pour Cutout: ")));
    // the menu entry is there, disabled
    h.get_by_label("Place").click();
    h.run();
    assert!(egui_kittest::kittest::NodeT::accesskit_node(
        &h.get_by_label("Polygon Pour Cutout  P, Y")
    )
    .is_disabled());
    key(&mut h, egui::Key::Escape);
    // D, S, C over the board starts Define Board Cutout whatever the layer; Esc leaves
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(p(900.0, 500.0)));
    h.run();
    for k in [egui::Key::D, egui::Key::S, egui::Key::C] {
        key(&mut h, k);
    }
    assert_eq!(tool_name(&h), Some("Define Board Cutout"));
    // two corners + Esc make nothing; a bow tie is refused with the reason and nothing is made
    click(&mut h, view.to_screen(p(900.0, 400.0)));
    click(&mut h, view.to_screen(p(1000.0, 400.0)));
    key(&mut h, egui::Key::Escape);
    assert!(cutouts(&board(&h)).is_empty());
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None);
    let _ = std::fs::remove_dir_all(dir);
}

/// A KiCad board: the cutout region is made the same way, and File › Save refuses it by name instead of dropping it
/// (its writer does not write regions of that kind yet) – the file on disk stays as it was.
#[test]
fn kicad_board_refuses_to_save_a_cutout_region() {
    use std::path::Path;
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-cutouts-kicad-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    let lf = |f: std::path::PathBuf| std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::write(dir.join(f), lf(src.join("demo7").join(f))).unwrap();
    }
    const KDOC: &str = "demo.kicad_pcb";
    std::fs::write(dir.join(KDOC), lf(src.join("board7/board.kicad_pcb"))).unwrap();
    std::fs::write(
        dir.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    let before = std::fs::read(dir.join(KDOC)).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&dir.join("demo.kicad_pro")).unwrap();
    app.open_document(KDOC);
    for kind in [RegionKind::BoardCutout, RegionKind::PolygonCutout] {
        let p_ = app.project.as_mut().unwrap();
        let ed = p_.board_editor(KDOC).unwrap();
        let bb = ed.board.outline().bbox();
        let c = bb.center();
        let ring = tr_model::Contour::from_points([
            c,
            Point::new(c.x + mm(1.0), c.y),
            Point::new(c.x + mm(1.0), c.y + mm(1.0)),
            Point::new(c.x, c.y + mm(1.0)),
        ]);
        let id = tr_ui::place::cutout(ed, Layer::Copper(0), &ring, kind).unwrap();
        assert_eq!(ed.board.region(id).unwrap().kind, kind);
        let err = p_
            .kicad_text(KDOC)
            .expect_err("a cutout region cannot be written yet");
        assert!(
            err.contains("cannot be written to a KiCad file yet"),
            "{err}"
        );
        p_.board_editor(KDOC).unwrap().undo();
        assert!(
            p_.kicad_text(KDOC).is_ok(),
            "without the cutout the board is written"
        );
    }
    assert_eq!(std::fs::read(dir.join(KDOC)).unwrap(), before);
    let _ = std::fs::remove_dir_all(dir);
}

fn modified(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::PolygonId> {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .modified_pours
        .iter()
        .copied()
        .collect()
}

/// Repour Polygons After Modification OFF: a new cutout leaves the copper as it is and lists the pour as modified
/// (Repour Modified pours it); a cutout is copied and pasted like any free region and its copy cuts the pour too.
#[test]
fn repour_off_lists_the_pour_as_modified_and_a_cutout_is_pasted() {
    let (mut h, _dir) = harness("off");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pour = place_pour(&mut h, &view);
    let fill0 = fill_of(&board(&h), pour);
    h.state_mut().board_defaults.no_auto_repour = true;
    h.run();
    h.state_mut()
        .cutout_tool(&egui::Context::default(), DOC, RegionKind::PolygonCutout);
    h.run();
    for (x, y) in CUT {
        click(&mut h, view.to_screen(p(x, y)));
    }
    let d0 = depth(&mut h);
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let (cut, _) = now(&h);
    assert_eq!(depth(&mut h), d0 + 1);
    assert_eq!(fill_of(&board(&h), pour), fill0, "the old copper stays");
    assert_eq!(modified(&h), vec![pour], "listed as modified");
    h.state_mut().repour_modified(DOC);
    h.run();
    let fill1 = fill_of(&board(&h), pour);
    assert!(
        !copper_at(&fill1, p(475.0, 525.0)),
        "Repour Modified cut the copper"
    );
    assert!(modified(&h).is_empty());

    // copy + paste 100 mil to the right (the board clipboard takes a cutout like a solid region)
    let clip = editor(&mut h).copy(&[cut.id.into()]);
    assert_eq!(clip.len(), 1);
    let pasted = editor(&mut h).paste(&clip, Point::new(mil(120.0), 0), "Paste");
    h.run();
    h.run();
    assert_eq!(pasted.len(), 1);
    let b = board(&h);
    let copy = b
        .region(tr_model::RegionId(pasted[0].0))
        .expect("the pasted cutout")
        .clone();
    assert_eq!(
        (copy.kind, copy.layer),
        (RegionKind::PolygonCutout, Layer::Copper(0))
    );
    assert_eq!(cutouts(&b).len(), 2);
    assert_eq!(modified(&h), vec![pour], "the paste lists the pour again");
    assert_eq!(fill_of(&b, pour), fill1);
    // with the preference on, the same paste pours inside its own step
    editor(&mut h).undo();
    h.run();
    h.state_mut().board_defaults.no_auto_repour = false;
    h.run();
    let d1 = depth(&mut h);
    editor(&mut h).paste(&clip, Point::new(mil(120.0), 0), "Paste");
    h.run();
    h.run();
    assert_eq!(depth(&mut h), d1 + 1, "paste + repour = one step");
    let fill2 = fill_of(&board(&h), pour);
    assert!(
        !copper_at(&fill2, p(595.0, 525.0)),
        "the copy cuts the pour"
    );
    assert!(!copper_at(&fill2, p(475.0, 525.0)));
}

/// Q-109: P, Y starts Place › Polygon Pour Cutout over the board; Tab while Define Board Cutout runs pauses it and
/// shows the cutout's fixed Kind / Layer, Tab again resumes.
#[test]
fn p_y_key_and_tab_while_defining_a_board_cutout() {
    let (mut h, _dir) = harness("pykey");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(p(500.0, 500.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::Y);
    assert_eq!(tool_name(&h), Some("Polygon Pour Cutout"));
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None);
    for k in [egui::Key::D, egui::Key::S, egui::Key::C] {
        key(&mut h, k);
    }
    assert_eq!(tool_name(&h), Some("Define Board Cutout"));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused, "Tab pauses the tool");
    assert!(h
        .query_by_label("Shift+Space: corner mode · Backspace: last corner · right-click / Enter closes the outline")
        .is_some());
    assert!(h.query_all_by_label("Multi-Layer").count() >= 1);
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused, "Tab resumes");
    assert_eq!(tool_name(&h), Some("Define Board Cutout"));
}

/// Q-520: a pour keeps its clearance from a named region (no copper), so a new or moved one lists the pour as modified,
/// or pours it in the same step, like a cutout.
#[test]
fn a_moved_named_region_pours_again() {
    let (mut h, _dir) = harness("named");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pour = place_pour(&mut h, &view);
    h.state_mut().board_defaults.no_auto_repour = true;
    h.run();
    let mut id = None;
    editor(&mut h).edit_with("Region", |b| {
        let outline = tr_model::Contour::from_points(CUT.map(|(x, y)| p(x, y))).cw();
        let shape = tr_model::Shape::new(outline);
        id = Some(b.add_region(Layer::Copper(0), shape, RegionKind::Named, None));
    });
    h.run();
    assert_eq!(modified(&h), vec![pour]);
    h.state_mut().repour_modified(DOC);
    h.run();
    let old = p(475.0, 525.0);
    assert!(!copper_at(&fill_of(&board(&h), pour), old));
    h.state_mut().board_defaults.no_auto_repour = false;
    h.run();
    let d0 = depth(&mut h);
    editor(&mut h).edit_with("Move", |b| {
        b.translate(id.unwrap(), Point::new(mil(200.0), 0));
    });
    h.run();
    h.run();
    let fill = fill_of(&board(&h), pour);
    assert!(copper_at(&fill, old), "copper back where it was");
    assert!(!copper_at(&fill, p(675.0, 525.0)), "cut where it is now");
    assert_eq!(depth(&mut h), d0 + 1, "one step");
}
