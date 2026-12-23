//! UX baseline gap 4 (RUNBOOK §4g "edit vertices (polylines, polygons, regions)"): on a selected graphic line /
//! polygon a drag at a vertex moves that vertex, a drag on an edge moves the edge (a polygon's closing edge too), a
//! held vertex + Delete removes it; one undo step each, saved. Synthetic sample, no private data.
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

fn project(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-vtx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn harness(prj: &std::path::Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn press(
    h: &mut Harness<'static, TracetiumApp>,
    at: egui::Pos2,
    b: egui::PointerButton,
    down: bool,
) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: b,
        pressed: down,
        modifiers: egui::Modifiers::NONE,
    });
}

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2, b: egui::PointerButton) {
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    press(h, at, b, true);
    press(h, at, b, false);
    h.run();
}

fn drag(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2, delete: bool) {
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    press(h, from, egui::PointerButton::Primary, true);
    h.step();
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
    if delete {
        h.key_press(egui::Key::Delete);
        h.step();
    }
    press(h, to, egui::PointerButton::Primary, false);
    h.run();
}

fn last(h: &Harness<'static, TracetiumApp>, k: SchKind) -> tr_model::sch::SchObject {
    h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(k)
        .filter(|o| !o.deleted)
        .last()
        .unwrap()
        .clone()
}

fn keys(h: &mut Harness<'static, TracetiumApp>, ks: &[egui::Key]) {
    for k in ks {
        h.key_press(*k);
        h.run();
    }
}

#[test]
fn line_and_polygon_vertices_move_by_handles_and_delete() {
    let prj = project("lp");
    let mut h = harness(&prj);
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    h.hover_at(at(6000.0, 6000.0));
    h.run();
    // a 3-vertex any-angle line
    keys(
        &mut h,
        &[egui::Key::P, egui::Key::D, egui::Key::L, egui::Key::Space],
    );
    for (x, y) in [(6000.0, 6000.0), (7000.0, 6500.0), (8000.0, 6000.0)] {
        click(&mut h, at(x, y), egui::PointerButton::Primary);
    }
    click(&mut h, at(8000.0, 6000.0), egui::PointerButton::Secondary);
    keys(&mut h, &[egui::Key::Escape]);
    // a triangle polygon
    keys(&mut h, &[egui::Key::P, egui::Key::D, egui::Key::Y]);
    for (x, y) in [(6000.0, 3000.0), (8000.0, 3000.0), (7000.0, 4000.0)] {
        click(&mut h, at(x, y), egui::PointerButton::Primary);
    }
    click(&mut h, at(7000.0, 4000.0), egui::PointerButton::Secondary);
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.state().tool.is_none());
    let l0 = last(&h, SchKind::Polyline).points;
    assert_eq!(
        l0,
        vec![p(6000.0, 6000.0), p(7000.0, 6500.0), p(8000.0, 6000.0)]
    );

    // select the line (click on its first segment), drag its middle vertex up 500 mil
    click(&mut h, at(6500.0, 6250.0), egui::PointerButton::Primary);
    drag(&mut h, at(7000.0, 6500.0), at(7000.0, 7000.0), false);
    assert_eq!(
        last(&h, SchKind::Polyline).points,
        vec![p(6000.0, 6000.0), p(7000.0, 7000.0), p(8000.0, 6000.0)],
        "only the held vertex moved"
    );
    // hold the middle vertex and press Delete: it is removed (one step)
    drag(&mut h, at(7000.0, 7000.0), at(7000.0, 7200.0), true);
    assert_eq!(
        last(&h, SchKind::Polyline).points,
        vec![p(6000.0, 6000.0), p(8000.0, 6000.0)],
        "vertex deleted"
    );
    let n_lines = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(SchKind::Polyline)
            .filter(|o| !o.deleted)
            .count()
    };
    assert!(n_lines(&h) >= 1, "the line itself is not deleted");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        last(&h, SchKind::Polyline).points.len(),
        3,
        "Ctrl+Z brings the vertex back"
    );

    // polygon: select it, drag its closing edge (7000,4000)-(6000,3000) midpoint 500 mil left
    click(&mut h, at(7000.0, 3500.0), egui::PointerButton::Primary);
    drag(&mut h, at(6500.0, 3500.0), at(6000.0, 3500.0), false);
    assert_eq!(
        last(&h, SchKind::Polygon).points,
        vec![p(5500.0, 3000.0), p(8000.0, 3000.0), p(6500.0, 4000.0)],
        "closing edge moved (both its vertices)"
    );
    // a vertex of a triangle cannot be deleted (3 is the minimum)
    drag(&mut h, at(8000.0, 3000.0), at(8000.0, 3200.0), true);
    assert_eq!(last(&h, SchKind::Polygon).points.len(), 3);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let poly = back.of_kind(SchKind::Polygon).last().unwrap();
    assert_eq!(poly.points[0], p(5500.0, 3000.0));
}
