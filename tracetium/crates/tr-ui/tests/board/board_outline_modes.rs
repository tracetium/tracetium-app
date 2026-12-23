//! QUEUE Q-043 (spec §3.1, acceptance 1): Place › Polygon Pour through the outline editor – every corner mode gives
//! the expected vertex list (arcs as arc vertices), Space flips the start leg, `,` / `.` change the arc radius, key 1
//! is the look-ahead, Backspace steps back one click, and an outline that crosses itself is never created. Pours with
//! arc corners are saved and read back equal.
//!
//! The clicks are whole tenths of a millimetre (the board's snap grid) in the free area of the sample board;
//! placed corners go onto the file grid of 1e-4 mil, so every comparison allows one µm.
use egui_kittest::Harness;
use tr_model::units::{mm, to_mm, Point};
use tr_ui::outline_edit::{CornerMode, OutlinePlace, RADIUS_STEP};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";
/// One µm – the error the file grid (1e-4 mil = 0.254 µm) leaves on a corner given in mm.
const TOL: f64 = 0.001;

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

fn shift(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::SHIFT, k);
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-outline-modes-{tag}-{}-{:?}",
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

fn p(x: f64, y: f64) -> Point {
    Point::mm(x, y)
}

/// The outline being placed (the tool's state).
fn placing(h: &Harness<'static, TracetiumApp>) -> OutlinePlace {
    match h.state().tool.as_ref() {
        Some(Tool::BoardPolygon(op, _)) => op.clone(),
        t => panic!("Polygon Pour is not the tool: {t:?}"),
    }
}

/// P, G over the free area of the sample board, the corner mode reached by Shift+Space.
fn start(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View, mode: CornerMode) {
    h.hover_at(view.to_screen(p(30.0, 23.0)));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::G);
    assert_eq!(placing(h).mode, CornerMode::Deg45, "the tool starts at 45°");
    let mut n = 0;
    while placing(h).mode != mode {
        shift(h, egui::Key::Space);
        n += 1;
        assert!(n < 6, "Shift+Space never reaches {mode:?}");
    }
}

/// Vertices in mm with the arc flag.
fn verts(c: &tr_model::Contour) -> Vec<(f64, f64, bool)> {
    c.vertices
        .iter()
        .map(|v| (to_mm(v.p.x), to_mm(v.p.y), v.arc.is_some()))
        .collect()
}

#[track_caller]
fn same(got: &[(f64, f64, bool)], want: &[(f64, f64, bool)]) {
    assert_eq!(got.len(), want.len(), "got {got:?}\nwant {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g.0 - w.0).abs() < TOL && (g.1 - w.1).abs() < TOL && g.2 == w.2,
            "got {got:?}\nwant {want:?}"
        );
    }
}

/// Click the corners, close with Esc, return the one new pour.
fn place(
    h: &mut Harness<'static, TracetiumApp>,
    view: &tr_render::view::View,
    clicks: &[(f64, f64)],
) -> tr_model::Polygon {
    let before = polys(&board(h));
    for (x, y) in clicks {
        click(h, view.to_screen(p(*x, *y)));
    }
    key(h, egui::Key::Escape);
    let after = polys(&board(h));
    assert_eq!(
        after.len(),
        before.len() + 1,
        "Esc closes the outline: {:?}",
        h.state().messages.iter().rev().take(2).collect::<Vec<_>>()
    );
    after
        .into_iter()
        .find(|x| !before.iter().any(|b| b.id == x.id))
        .unwrap()
}

fn save_and_compare(h: &mut Harness<'static, TracetiumApp>, dir: &std::path::Path) {
    use egui_kittest::kittest::Queryable;
    key(h, egui::Key::Escape);
    let model = board(h);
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
    assert_eq!(bp.len(), model.polygons().len());
    for (a, b) in bp.iter().zip(model.polygons().iter()) {
        let (mut a, mut b) = (a.clone(), b.clone());
        a.id = tr_model::PolygonId(0);
        b.id = tr_model::PolygonId(0);
        assert_eq!(a, b, "read back equal");
    }
}

#[test]
fn deg45_and_the_flipped_start_leg() {
    let (mut h, dir) = harness("45");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start(&mut h, &view, CornerMode::Deg45);
    let a = place(
        &mut h,
        &view,
        &[(26.0, 20.0), (34.0, 22.0), (34.0, 28.0), (26.0, 28.0)],
    );
    same(
        &verts(&a.outline),
        &[
            (26.0, 20.0, false),
            (32.0, 20.0, false),
            (34.0, 22.0, false),
            (34.0, 28.0, false),
            (26.0, 28.0, false),
        ],
    );
    // no copper under the first corner: the pour has no net and pours nothing (a net-less pour is all dead
    // copper). The poured copper of a pour WITH a net is proven by tests/board_place_polygon.rs.
    assert_eq!((a.net, a.fill.clone()), (None, None));
    // undo, then the same clicks with Space pressed: the diagonal comes first
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    key(&mut h, egui::Key::Space);
    assert!(placing(&h).flip);
    let b = place(
        &mut h,
        &view,
        &[(26.0, 20.0), (34.0, 22.0), (34.0, 28.0), (26.0, 28.0)],
    );
    same(
        &verts(&b.outline),
        &[
            (26.0, 20.0, false),
            (28.0, 22.0, false),
            (34.0, 22.0, false),
            (34.0, 28.0, false),
            (26.0, 28.0, false),
        ],
    );
    // the tool repeats and keeps the mode and the flip
    assert!(placing(&h).flip && placing(&h).is_empty());
    save_and_compare(&mut h, &dir);
}

#[test]
fn deg45_with_arc() {
    let (mut h, dir) = harness("45arc");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start(&mut h, &view, CornerMode::Deg45Arc);
    let a = place(
        &mut h,
        &view,
        &[(26.0, 20.0), (36.0, 24.0), (36.0, 29.0), (26.0, 29.0)],
    );
    // bend at (32, 20); the default radius is 100 mil = 2.54 mm → tangent length 2.54 · tan 22.5° = 1.0518 mm
    let r = to_mm(tr_model::mil(100.0));
    let t = r * std::f64::consts::FRAC_PI_8.tan();
    let d = t * std::f64::consts::FRAC_1_SQRT_2;
    same(
        &verts(&a.outline),
        &[
            (26.0, 20.0, false),
            (32.0 - t, 20.0, true),
            (32.0 + d, 20.0 + d, false),
            (36.0, 24.0, false),
            (36.0, 29.0, false),
            (26.0, 29.0, false),
        ],
    );
    let arc = a.outline.vertices[1].arc.unwrap();
    assert!(arc.ccw);
    assert!((arc.center - p(32.0 - t, 20.0 + r)).len() < mm(TOL) as f64);
    let sweep = a.outline.edge_sweep(1).unwrap();
    assert!(
        (sweep - std::f64::consts::FRAC_PI_4).abs() < 1e-4,
        "{sweep}"
    );
    assert_eq!(a.net, None, "no copper under the first corner");
    save_and_compare(&mut h, &dir);
}

#[test]
fn deg90_and_deg90_with_arc_and_the_radius_keys() {
    let (mut h, dir) = harness("90");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start(&mut h, &view, CornerMode::Deg90);
    let a = place(&mut h, &view, &[(26.0, 20.0), (34.0, 25.0), (26.0, 25.0)]);
    same(
        &verts(&a.outline),
        &[
            (26.0, 20.0, false),
            (34.0, 20.0, false),
            (34.0, 25.0, false),
            (26.0, 25.0, false),
        ],
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    shift(&mut h, egui::Key::Space);
    assert_eq!(placing(&h).mode, CornerMode::Deg90Arc);
    // `.` grows the radius one step, Shift+`,` shrinks it ten, `.` × 9 brings the 100 mil back
    let r0 = placing(&h).radius;
    assert_eq!(r0, tr_model::mil(100.0));
    key(&mut h, egui::Key::Period);
    assert_eq!(placing(&h).radius, r0 + RADIUS_STEP);
    shift(&mut h, egui::Key::Comma);
    assert_eq!(placing(&h).radius, r0 - 9 * RADIUS_STEP);
    for _ in 0..9 {
        key(&mut h, egui::Key::Period);
    }
    assert_eq!(placing(&h).radius, r0);
    let b = place(&mut h, &view, &[(26.0, 20.0), (34.0, 25.0), (26.0, 25.0)]);
    let r = to_mm(tr_model::mil(100.0));
    same(
        &verts(&b.outline),
        &[
            (26.0, 20.0, false),
            (34.0 - r, 20.0, true),
            (34.0, 20.0 + r, false),
            (34.0, 25.0, false),
            (26.0, 25.0, false),
        ],
    );
    let arc = b.outline.vertices[1].arc.unwrap();
    assert!(arc.ccw);
    assert!((arc.center - p(34.0 - r, 20.0 + r)).len() < mm(TOL) as f64);
    // the pour outline is rounded too: the rectangle minus the corner's r² (1 − π / 4)
    let rect = (mm(8.0) as f64) * (mm(5.0) as f64);
    let corner = (mm(r) as f64).powi(2) * (1.0 - std::f64::consts::FRAC_PI_4);
    assert!(
        (b.outline.signed_area().abs() - (rect - corner)).abs() < rect * 1e-5,
        "{} vs {}",
        b.outline.signed_area().abs(),
        rect - corner
    );
    save_and_compare(&mut h, &dir);
}

#[test]
fn any_angle_and_a_crossing_outline_is_refused() {
    let (mut h, _dir) = harness("any");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start(&mut h, &view, CornerMode::Any);
    let n0 = polys(&board(&h)).len();
    // a bow tie: Esc does not create it, the corners stay and Messages says why
    for (x, y) in [(26.0, 20.0), (34.0, 28.0), (34.0, 20.0), (26.0, 28.0)] {
        click(&mut h, view.to_screen(p(x, y)));
    }
    assert_eq!(placing(&h).len(), 4);
    assert_eq!(placing(&h).preview(None).bad, vec![0, 2]);
    key(&mut h, egui::Key::Escape);
    assert_eq!(
        polys(&board(&h)).len(),
        n0,
        "never an outline that crosses itself"
    );
    assert_eq!(placing(&h).len(), 4, "the corners stay");
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("Place Polygon Pour: the outline crosses itself")),
        "{:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    // Backspace takes the last corner back: a triangle closes
    key(&mut h, egui::Key::Backspace);
    assert_eq!(placing(&h).len(), 3);
    key(&mut h, egui::Key::Escape);
    let ps = polys(&board(&h));
    assert_eq!(ps.len(), n0 + 1);
    same(
        &verts(&ps.last().unwrap().outline),
        &[
            (26.0, 20.0, false),
            (34.0, 28.0, false),
            (34.0, 20.0, false),
        ],
    );
    // Space has no start leg to flip here
    key(&mut h, egui::Key::Space);
    assert!(!placing(&h).flip);
}

#[test]
fn look_ahead_places_one_leg_per_click() {
    let (mut h, _dir) = harness("look");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start(&mut h, &view, CornerMode::Deg90);
    key(&mut h, egui::Key::Num1);
    assert!(placing(&h).look_ahead);
    click(&mut h, view.to_screen(p(26.0, 20.0)));
    click(&mut h, view.to_screen(p(34.0, 25.0)));
    same(
        &verts(&tr_model::Contour {
            vertices: placing(&h).corners,
        }),
        &[(26.0, 20.0, false), (34.0, 20.0, false)],
    );
    click(&mut h, view.to_screen(p(34.0, 25.0)));
    click(&mut h, view.to_screen(p(26.0, 25.0)));
    assert_eq!(placing(&h).len(), 4);
    // Backspace = one click back
    key(&mut h, egui::Key::Backspace);
    assert_eq!(placing(&h).len(), 3);
    click(&mut h, view.to_screen(p(26.0, 25.0)));
    let n0 = polys(&board(&h)).len();
    key(&mut h, egui::Key::Escape);
    let ps = polys(&board(&h));
    assert_eq!(ps.len(), n0 + 1);
    same(
        &verts(&ps.last().unwrap().outline),
        &[
            (26.0, 20.0, false),
            (34.0, 20.0, false),
            (34.0, 25.0, false),
            (26.0, 25.0, false),
        ],
    );
    // off again: one click places both legs
    key(&mut h, egui::Key::Num1);
    assert!(!placing(&h).look_ahead);
    click(&mut h, view.to_screen(p(26.0, 20.0)));
    click(&mut h, view.to_screen(p(34.0, 25.0)));
    assert_eq!(placing(&h).len(), 3);
    // the status bar names the mode
    assert!(tr_ui::mode_hint(h.state().tool.as_ref(), true).contains("Polygon Pour · 90°"));
}

fn click_mods(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, m: egui::Modifiers) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(m));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: m,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

/// QUEUE Q-099 (Q-043 spec §3.1): while an outline is placed, a pointer within 6 px of the X / Y of a corner already
/// placed takes that X / Y (alignment guide); Shift = no guide; Ctrl = no snapping at all; Enter places a corner.
#[test]
fn alignment_guides_ctrl_unsnapped_and_enter() {
    let (mut h, _dir) = harness("guides");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start(&mut h, &view, CornerMode::Any);
    // 4 px on the screen in board units: more than half a snap step, less than the 6 px of a guide
    let px4 = 4.0 / view.scale;
    assert!(
        to_mm(px4 as i64) > 0.06 && to_mm(px4 as i64) < 5.0,
        "the fitted view of the sample board: 4 px = {} mm",
        to_mm(px4 as i64)
    );
    click(&mut h, view.to_screen(p(26.0, 20.0)));
    click(&mut h, view.to_screen(p(34.0, 20.0)));
    let c = placing(&h).corners;
    assert_eq!(c.len(), 2);
    // 4 px to the right of the X of corner 1, far from its Y: the guide takes the X exactly
    let off = egui::vec2(4.0, 0.0);
    click(&mut h, view.to_screen(p(34.0, 26.0)) + off);
    let c = placing(&h).corners;
    assert_eq!(c.len(), 3);
    assert_eq!(c[2].p.x, c[1].p.x, "aligned with the X of corner 1");
    assert!((to_mm(c[2].p.y) - 26.0).abs() < 0.3);
    // both axes at once: near the X of corner 0 and the Y of corner 2
    click(
        &mut h,
        view.to_screen(p(26.0, 26.0)) + egui::vec2(-4.0, 4.0),
    );
    let c = placing(&h).corners;
    assert_eq!(c.len(), 4);
    assert_eq!((c[3].p.x, c[3].p.y), (c[0].p.x, c[2].p.y));
    // Backspace, the same click with Shift held: no guide – the corner is where the snap grid puts the pointer
    key(&mut h, egui::Key::Backspace);
    click_mods(
        &mut h,
        view.to_screen(p(26.0, 26.0)) + egui::vec2(-4.0, 4.0),
        egui::Modifiers::SHIFT,
    );
    let c = placing(&h).corners;
    assert_eq!(c.len(), 4);
    assert_ne!(
        c[3].p.x, c[0].p.x,
        "Shift: not pulled onto the X of corner 0"
    );
    assert_ne!(
        c[3].p.y, c[2].p.y,
        "Shift: not pulled onto the Y of corner 2"
    );
    let on_grid = |v: i64| ((to_mm(v) * 10.0).round() / 10.0 - to_mm(v)).abs() < TOL;
    assert!(
        on_grid(c[3].p.x) && on_grid(c[3].p.y),
        "still on the 0.1 mm snap grid"
    );
    // Backspace, then Ctrl held: neither grid nor guide – the corner is the pointer's own place (off the grid)
    key(&mut h, egui::Key::Backspace);
    let free = view.to_screen(p(26.0, 26.0)) + egui::vec2(-4.3, 3.7);
    click_mods(&mut h, free, egui::Modifiers::CTRL);
    let c = placing(&h).corners;
    assert_eq!(c.len(), 4);
    let want = tr_ui::outline_edit::file_grid_point(view.to_world(free));
    assert_eq!(
        c[3].p, want,
        "Ctrl: the unsnapped pointer, on the file grid"
    );
    assert!(!(on_grid(c[3].p.x) && on_grid(c[3].p.y)));
    // Backspace; Enter places a corner at the pointer like a click
    key(&mut h, egui::Key::Backspace);
    h.hover_at(view.to_screen(p(27.0, 27.0)));
    h.run();
    key(&mut h, egui::Key::Enter);
    let c = placing(&h).corners;
    assert_eq!(c.len(), 4, "Enter placed the corner");
    same(
        &[(to_mm(c[3].p.x), to_mm(c[3].p.y), false)],
        &[(27.0, 27.0, false)],
    );
    // Esc closes: the pour has the four corners
    key(&mut h, egui::Key::Escape);
    let b = board(&h);
    let made = b.polygons().iter().last().unwrap();
    assert_eq!(made.outline.len(), 4);
}

/// Q-115 (finding of docs/IDEAS.md): on a KiCad board the window's placement paths keep points on the board file's
/// own grid of 1 nm – `route::file_len` is the one function for "onto the file grid" and follows the document the
/// window works on. A pour whose corners are whole tenths of a millimetre (the snap grid) keeps exactly those
/// values; a via 0.7 / 0.3 mm is written as 0.7 / 0.3 (not 0.699999); the same length on a PcbDoc goes to the nearest
/// 1e-4 mil.
#[test]
fn kicad_board_keeps_placed_points_on_the_nanometre_grid() {
    use std::path::Path;
    use tr_ui::route::{file_len, set_file_unit_for};
    struct RestoreFileUnit(i64);
    impl Drop for RestoreFileUnit {
        fn drop(&mut self) {
            tr_model::units::set_file_unit(self.0);
        }
    }
    let _restore_file_unit = RestoreFileUnit(tr_model::units::file_unit());
    // the function itself: 105.1 mm is 105 100 000 nm, but not a whole number of 1e-4 mil
    set_file_unit_for(Some("a.kicad_pcb"));
    assert_eq!(file_len(30_000_000), 30_000_000, "0.3 mm stays exact");
    assert_eq!(file_len(mm(105.1)), mm(105.1));
    assert_eq!(
        file_len(mm(105.1) + 49),
        mm(105.1),
        "rounds to the nanometre"
    );
    set_file_unit_for(Some("a.PcbDoc"));
    assert_eq!(file_len(30_000_000), 29_999_940, "0.3 mm rounds down");
    assert_eq!(file_len(-30_000_000), -29_999_940);
    assert_ne!(file_len(mm(105.1)), mm(105.1));
    assert_eq!(file_len(mm(105.1)), 10_510_000_062, "105.1 mm rounds up");
    // the snap grid a click goes through uses the same grid: a pointer near (105.1, 60.3) mm on a 0.1 mm grid
    let grids = [tr_model::grid::BoardGrid::global(mm(0.1))];
    let near = Point::new(mm(105.1) + mm(0.03), mm(60.3) - mm(0.02));
    set_file_unit_for(Some("a.kicad_pcb"));
    assert_eq!(
        tr_model::grid::snap_point(&grids, near, false),
        Point::new(mm(105.1), mm(60.3))
    );
    set_file_unit_for(Some("a.PcbDoc"));
    let snapped = tr_model::grid::snap_point(&grids, near, false);
    assert_ne!(snapped, Point::new(mm(105.1), mm(60.3)));
    assert_eq!((snapped.x % 254, snapped.y % 254), (0, 0));
    set_file_unit_for(None);
    assert_eq!(file_len(30_000_000), 29_999_940);
    assert_eq!(file_len(mm(105.1)), 10_510_000_062);
    assert_ne!(
        file_len(mm(105.1)),
        mm(105.1),
        "no document = the PcbDoc grid"
    );

    let dir = std::env::temp_dir().join(format!(
        "tr-ui-outline-kicad-nm-{}-{:?}",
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
    let mut app = TracetiumApp::new();
    app.open_project(&dir.join("demo.kicad_pro")).unwrap();
    app.open_document(KDOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    // a frame of the window: the KiCad board is the active document, so its grid is the file grid
    h.run();
    let corners = [
        Point::new(mm(105.1), mm(60.3)),
        Point::new(mm(107.7), mm(60.3)),
        Point::new(mm(107.7), mm(62.9)),
        Point::new(mm(105.1), mm(62.9)),
    ];
    assert!(corners.iter().all(|c| c.x % 254 != 0 || c.y % 254 != 0));
    let id = {
        let p_ = h.state_mut().project.as_mut().unwrap();
        let ed = p_.board_editor(KDOC).unwrap();
        tr_ui::place::polygon_pour(
            ed,
            tr_model::Layer::Copper(0),
            &tr_model::Contour::from_points(corners),
            None,
        )
    };
    let p_ = h.state_mut().project.as_mut().unwrap();
    let got: Vec<Point> = p_
        .board_editor(KDOC)
        .unwrap()
        .board
        .polygons()
        .get(id)
        .unwrap()
        .outline
        .vertices
        .iter()
        .map(|v| v.p)
        .collect();
    for c in corners {
        assert!(got.contains(&c), "{c:?} not in {got:?}");
    }
    // a new pour is not written to a KiCad file yet (it is refused by name), so the file proof is a via: its size
    // and hole go through the length snap the canvas hands the tool (the same function)
    let ed = p_.board_editor(KDOC).unwrap();
    assert!(ed.undo());
    tr_ui::place::via(
        ed,
        Point::new(mm(105.1), mm(60.3)),
        None,
        Some(mm(0.7)),
        Some(mm(0.3)),
        file_len,
    );
    let (text, _) = p_.kicad_text(KDOC).unwrap();
    let via = text
        .lines()
        .find(|l| l.contains("(via") && l.contains("(at 105.1 -60.3)"))
        .expect("the via at 105.1 / 60.3 mm (KiCad counts y downwards) is in the written board");
    assert!(
        via.contains("(size 0.7)") && via.contains("(drill 0.3)"),
        "{via}"
    );
    assert!(!text.contains("0.699999") && !text.contains("0.700001"));
    // a frame later the unit is still the active document's
    h.run();
    assert_eq!(file_len(mm(105.1)), mm(105.1));
    let _ = std::fs::remove_dir_all(dir);
}
