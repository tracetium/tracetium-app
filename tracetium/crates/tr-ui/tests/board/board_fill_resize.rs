//! RUNBOOK §4g gap 8b [UX-BASE board fill edit] slice 3 – a selected free fill shows 8 resize handles (corners + side
//! middles); dragging a corner moves both of its sides, a side handle only that side, the opposite sides stay; the
//! drop is ONE undo step "Resize Fill" (Ctrl+Z / Ctrl+Y), Esc during the drag puts the fill back, File › Save writes
//! the new corners (read back equal).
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

/// Press at `a`, move in steps to `b`; `release` = drop, otherwise Esc while still held.
fn drag(h: &mut Harness<'static, TracetiumApp>, a: egui::Pos2, b: egui::Pos2, release: bool) {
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
        let t = k as f32 / 10.0;
        h.hover_at(a + (b - a) * t);
        let _ = h.try_run();
    }
    if !release {
        h.key_press(egui::Key::Escape);
        let _ = h.try_run();
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.1) && (a.y - b.y).abs() <= mm(0.1)
}

fn free_fill(h: &Harness<'static, TracetiumApp>) -> tr_model::Fill {
    board(h)
        .fills()
        .iter()
        .filter(|f| f.component.is_none() && !f.flags.polygon_fill)
        .max_by_key(|f| f.id.0)
        .expect("the placed fill")
        .clone()
}

#[test]
fn drag_fill_handles_resize_undo_save() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fill-resize-{}", std::process::id()));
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
    // P, F: fill (500,1000)-(700,1100) mil
    h.hover_at(view.to_screen(p(500.0, 1000.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::F);
    click(&mut h, view.to_screen(p(500.0, 1000.0)));
    click(&mut h, view.to_screen(p(700.0, 1100.0)));
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    let f0 = free_fill(&h);
    let (c1, c2) = (f0.corner1, f0.corner2);
    // select it (click inside)
    click(&mut h, view.to_screen(p(600.0, 1050.0)));
    let d0 = depth(&mut h);
    // corner handle (max x, max y) → (800,1200): both sides of that corner move, the opposite corner stays
    drag(
        &mut h,
        view.to_screen(c2),
        view.to_screen(p(800.0, 1200.0)),
        true,
    );
    let f1 = free_fill(&h);
    assert_eq!(f1.corner1, c1, "opposite corner stays");
    assert!(near(f1.corner2, p(800.0, 1200.0)), "{:?}", f1.corner2);
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // right side middle → x 900 mil: only x of corner 2 changes
    let mid = Point::new(f1.corner2.x, (f1.corner1.y + f1.corner2.y) / 2);
    drag(
        &mut h,
        view.to_screen(mid),
        view.to_screen(Point::new(mil(900.0), mid.y + mil(80.0))),
        true,
    );
    let f2 = free_fill(&h);
    assert_eq!(f2.corner1, c1);
    assert_eq!(
        f2.corner2.y, f1.corner2.y,
        "a side handle moves one side only"
    );
    assert!(
        (f2.corner2.x - mil(900.0)).abs() <= mm(0.1),
        "{:?}",
        f2.corner2
    );
    assert_eq!(depth(&mut h), d0 + 2);
    // Esc during a drag puts it back (no undo step)
    drag(
        &mut h,
        view.to_screen(f2.corner1),
        view.to_screen(p(300.0, 800.0)),
        false,
    );
    let f3 = free_fill(&h);
    assert_eq!(
        (f3.corner1, f3.corner2),
        (f2.corner1, f2.corner2),
        "Esc cancels"
    );
    assert_eq!(depth(&mut h), d0 + 2);
    // Ctrl+Z ×2 = original, Ctrl+Y = first resize
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    let fu = free_fill(&h);
    assert_eq!((fu.corner1, fu.corner2), (c1, c2), "undone");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    let fr = free_fill(&h);
    assert_eq!((fr.corner1, fr.corner2), (f2.corner1, f2.corner2), "redone");
    // save → read back
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let mut got: Vec<_> = back
        .fills()
        .iter()
        .filter(|f| f.component.is_none() && !f.flags.polygon_fill)
        .map(|f| (f.corner1, f.corner2))
        .collect();
    got.retain(|g| near(g.0, f2.corner1) && near(g.1, f2.corner2));
    assert_eq!(got.len(), 1, "resized fill saved and read back");
    let _ = std::fs::remove_dir_all(&dir);
}

/// World position of the unrotated-frame point (`x`, `y`) of a fill turned by `rot` about its centre.
fn world(f: &tr_model::Fill, x: i64, y: i64) -> Point {
    let c = (
        (f.corner1.x + f.corner2.x) as f64 / 2.0,
        (f.corner1.y + f.corner2.y) as f64 / 2.0,
    );
    let (s, co) = f.rotation.to_radians().sin_cos();
    let (dx, dy) = (x as f64 - c.0, y as f64 - c.1);
    Point::new(
        (c.0 + dx * co - dy * s).round() as i64,
        (c.1 + dx * s + dy * co).round() as i64,
    )
}

/// The 4 corners of a fill on the board: min/min, max/min, max/max, min/max of its own frame, turned.
fn corners(f: &tr_model::Fill) -> [Point; 4] {
    let (x0, x1) = (f.corner1.x.min(f.corner2.x), f.corner1.x.max(f.corner2.x));
    let (y0, y1) = (f.corner1.y.min(f.corner2.y), f.corner1.y.max(f.corner2.y));
    [
        world(f, x0, y0),
        world(f, x1, y0),
        world(f, x1, y1),
        world(f, x0, y1),
    ]
}

fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.15) && (a.y - b.y).abs() <= mm(0.15)
}

/// Gap 8b slice 3b – a ROTATED fill shows its handles in its own rotated frame; dragging the far corner moves both of
/// its sides along the fill's axes (the opposite corner stays on the board), a side handle moves only that side (the
/// two corners of the opposite side stay), rotation unchanged, one undo step each, saved and read back.
#[test]
fn rotated_fill_handles_resize_in_the_fill_frame() {
    let dir = std::env::temp_dir().join(format!("tr-ui-fill-resize-rot-{}", std::process::id()));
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
    h.hover_at(view.to_screen(p(500.0, 1000.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::F);
    click(&mut h, view.to_screen(p(500.0, 1000.0)));
    click(&mut h, view.to_screen(p(700.0, 1100.0)));
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let fid = free_fill(&h).id;
    // turn it by 30° (the Properties › Rotation path is covered by board_fill_props)
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .edit_with("Rotation", |bb| {
            if let Some(f) = bb.fill_mut(fid) {
                f.rotation = 30.0;
            }
        });
    h.run();
    let f0 = free_fill(&h);
    assert_eq!(f0.rotation, 30.0);
    let k0 = corners(&f0);
    // select it (click at its centre)
    click(&mut h, view.to_screen(p(600.0, 1050.0)));
    let d0 = depth(&mut h);
    // far corner (own max/max) dragged 100 mil further along the fill's x axis and 50 mil along its y axis
    let (s, co) = 30f64.to_radians().sin_cos();
    let along = |dx: f64, dy: f64| {
        Point::new(
            k0[2].x + mil(dx * co - dy * s),
            k0[2].y + mil(dx * s + dy * co),
        )
    };
    let target = along(100.0, 50.0);
    drag(&mut h, view.to_screen(k0[2]), view.to_screen(target), true);
    let f1 = free_fill(&h);
    let k1 = corners(&f1);
    assert_eq!(f1.rotation, 30.0, "rotation unchanged");
    assert!(
        close(k1[0], k0[0]),
        "opposite corner stays: {:?} vs {:?}",
        k1[0],
        k0[0]
    );
    assert!(
        close(k1[2], target),
        "dragged corner follows: {:?} vs {:?}",
        k1[2],
        target
    );
    let w = (f1.corner2.x - f1.corner1.x).abs();
    let hgt = (f1.corner2.y - f1.corner1.y).abs();
    assert!(
        (w - mil(300.0)).abs() <= mm(0.15),
        "width along the fill axis {w}"
    );
    assert!(
        (hgt - mil(150.0)).abs() <= mm(0.15),
        "height along the fill axis {hgt}"
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // own left side middle (grip 7) dragged 60 mil outwards along -x of the fill: only that side moves
    let mid = Point::new((k1[0].x + k1[3].x) / 2, (k1[0].y + k1[3].y) / 2);
    let out = Point::new(mid.x - mil(60.0 * co), mid.y - mil(60.0 * s));
    drag(&mut h, view.to_screen(mid), view.to_screen(out), true);
    let f2 = free_fill(&h);
    let k2 = corners(&f2);
    assert!(
        close(k2[1], k1[1]) && close(k2[2], k1[2]),
        "opposite side stays"
    );
    let w2 = (f2.corner2.x - f2.corner1.x).abs();
    assert!((w2 - mil(360.0)).abs() <= mm(0.15), "width {w2}");
    assert_eq!(
        (f2.corner2.y - f2.corner1.y).abs(),
        hgt,
        "a side handle moves one side only"
    );
    assert_eq!(depth(&mut h), d0 + 2);
    // Ctrl+Z ×2 = the rotated original
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    let fu = free_fill(&h);
    assert_eq!((fu.corner1, fu.corner2), (f0.corner1, f0.corner2), "undone");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    // save → read back: corners + rotation
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(4).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let got: Vec<_> = back
        .fills()
        .iter()
        .filter(|f| {
            f.component.is_none()
                && !f.flags.polygon_fill
                && near(f.corner1, f2.corner1)
                && near(f.corner2, f2.corner2)
                && (f.rotation - 30.0).abs() < 1e-6
        })
        .collect();
    assert_eq!(got.len(), 1, "rotated resized fill saved and read back");
    let _ = std::fs::remove_dir_all(&dir);
}
