//! Brand item 4: the board's 2D / 3D switch (layer bar 2D | 3D, View › 2D / 3D Layout Mode, keys 2 / 3 – RefEDA).
//! Synthetic sample project; the 3D scene is built on a worker thread.
use egui_kittest::kittest::{By, NodeT, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-view3d-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.01)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn label_with(h: &Harness<'static, TracetiumApp>, prefix: &str) -> Option<String> {
    h.query_all(By::new().label_contains(prefix))
        .next()
        .and_then(|n| n.accesskit_node().label())
}

fn wait_scene(h: &mut Harness<'static, TracetiumApp>) -> String {
    for _ in 0..400 {
        h.run_steps(2);
        if let Some(l) = label_with(h, "3D view · ") {
            if !l.contains("building") {
                return l;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no 3D scene");
}

#[test]
fn layer_bar_3d_shows_the_board_in_3d_and_2d_goes_back() {
    let mut h = harness();
    assert!(label_with(&h, "3D view · ").is_none());
    assert!(h
        .query_by_label("Active Bar: Interactive Routing")
        .is_some());
    h.get_by_label("3D").click();
    let l = wait_scene(&mut h);
    // "3D view · <n> triangles · 0 bodies" – the sample board solid + copper / silk art
    let n: usize = l
        .split(" · ")
        .nth(1)
        .and_then(|t| t.split(' ').next())
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    assert!(n > 12, "{l}");
    // no wgpu render state in kittest: the painter fallback draws
    assert!(l.contains("0 bodies · CPU · yaw +0° pitch +0°"), "{l}");
    // the Active Bar edits the 2D board: not shown in 3D
    assert!(h
        .query_by_label("Active Bar: Interactive Routing")
        .is_none());
    h.get_by_label("2D").click();
    h.run();
    h.run();
    assert!(label_with(&h, "3D view · ").is_none());
    assert!(h
        .query_by_label("Active Bar: Interactive Routing")
        .is_some());
}

#[test]
fn the_sample_board_has_smooth_shaded_curved_surfaces() {
    // QUEUE Q-226 (owner report 18e: striped cylinders): the round drill walls of the sample board carry vertex
    // normals, so the 3D view shades them smoothly; the label counts these triangles
    let mut h = harness();
    h.get_by_label("3D").click();
    let l = wait_scene(&mut h);
    let count = |suffix: &str| -> usize {
        l.split(" · ")
            .find_map(|t| t.strip_suffix(suffix))
            .and_then(|t| t.parse().ok())
            .unwrap_or_else(|| panic!("{suffix}: {l}"))
    };
    let smooth = count(" smooth-shaded");
    // QUEUE Q-226 (owner report 18d): the copper lies under the solder-mask sheets, counted in the label too
    let mask = count(" solder-mask");
    let total: usize = l
        .split(" · ")
        .nth(1)
        .and_then(|t| t.split(' ').next())
        .and_then(|t| t.parse().ok())
        .unwrap();
    eprintln!("{l}");
    assert!(smooth > 0 && smooth < total, "{l}");
    assert!(mask > 0 && mask < total, "{l}");
}

#[test]
fn view_menu_and_keys_switch_the_mode() {
    let mut h = harness();
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("3D Layout Mode  3").click();
    h.run();
    wait_scene(&mut h);
    // key 2 over the canvas = 2D, key 3 = 3D again
    h.hover_at(egui::pos2(640.0, 400.0));
    h.run();
    h.key_press(egui::Key::Num2);
    h.run();
    h.run();
    assert!(label_with(&h, "3D view · ").is_none());
    h.hover_at(egui::pos2(640.0, 400.0));
    h.key_press(egui::Key::Num3);
    h.run();
    wait_scene(&mut h);
}

/// Corpus timing (local only, `TR_VIEW3D_BOARD=<PcbDoc>`; skipped without it): worker build time and one paint of
/// the whole board in 3D. Prints the numbers; asserts only that the scene is not empty.
#[test]
fn corpus_board_scene_timing() {
    let Some(path) = std::env::var_os("TR_VIEW3D_BOARD").map(std::path::PathBuf::from) else {
        eprintln!("TR_VIEW3D_BOARD not set – skipped");
        return;
    };
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let t0 = std::time::Instant::now();
    let s = tr_ui::view3d::build_scene(&b, Some(&path));
    let build = t0.elapsed();
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 1000.0));
    let mut cam = tr_ui::view3d::Camera::fit(&s, rect);
    cam.orbit(egui::vec2(40.0, 60.0));
    let ctx = egui::Context::default();
    let mut times = vec![];
    for _ in 0..5 {
        let t1 = std::time::Instant::now();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            tr_ui::view3d::paint(ui.painter(), &s, &cam, rect);
        });
        times.push(t1.elapsed().as_secs_f64() * 1000.0);
        out.textures_delta.clear();
    }
    eprintln!(
        "VIEW3D tris={} bodies={} models_ok={} models_failed={} build_s={:.2} paint_ms={:?}",
        s.tris.len(),
        s.bodies,
        s.models_ok,
        s.models_failed,
        build.as_secs_f64(),
        times
    );
    assert!(!s.tris.is_empty());
}

/// Yaw / pitch (degrees) from the 3D view's label `… · yaw <+d>° pitch <+d>°`.
fn orientation(l: &str) -> (f32, f32) {
    let num = |key: &str| -> f32 {
        let t = l
            .split(key)
            .nth(1)
            .unwrap_or_else(|| panic!("{key} in {l}"));
        t.split('°').next().unwrap().trim().parse().unwrap()
    };
    (num("yaw "), num("pitch "))
}

/// Middle-button drag on the canvas by `d` pixels (ten pointer moves, RefEDA's orbit button).
fn middle_drag(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, d: egui::Vec2) {
    let btn = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.run_steps(2);
    h.event(btn(from, true));
    h.run_steps(1);
    for k in 1..=10 {
        h.event(egui::Event::PointerMoved(from + d * (k as f32 / 10.0)));
        h.run_steps(1);
    }
    h.event(btn(from + d, false));
    h.run_steps(2);
}

/// QUEUE Q-057 (owner bug 2026-11-12): orbit turned the wrong way. A middle drag in the board's 3D view moves the
/// surface under the cursor with the pointer: dragging up tilts the front edge towards the viewer (pitch > 0, the
/// near front-top edge moves up on the screen), dragging right then moves that near edge to the right.
#[test]
fn orbit_drag_moves_the_surface_under_the_cursor_with_the_pointer() {
    let mut h = harness();
    h.get_by_label("3D").click();
    let l = wait_scene(&mut h);
    assert_eq!(orientation(&l), (0.0, 0.0), "{l}");
    let centre = egui::pos2(640.0, 420.0);
    middle_drag(&mut h, centre, egui::vec2(0.0, -60.0));
    let l = label_with(&h, "3D view · ").unwrap();
    let (yaw, pitch) = orientation(&l);
    assert!(pitch > 5.0 && yaw == 0.0, "drag up: {l}");
    middle_drag(&mut h, centre, egui::vec2(60.0, 0.0));
    let l2 = label_with(&h, "3D view · ").unwrap();
    let (yaw2, pitch2) = orientation(&l2);
    assert!(yaw2 < -5.0 && pitch2 == pitch, "drag right: {l2}");
    // the projected point: the board's near (front-top) edge moved with both drags on the screen
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
    let cam = |yaw: f32, pitch: f32| tr_ui::view3d::Camera {
        yaw: yaw.to_radians(),
        pitch: pitch.to_radians(),
        target: [0.0; 3],
        scale: 2.0,
    };
    let near = [0.0, -20.0, 1.0];
    let p0 = cam(0.0, 0.0).project(near, rect).0;
    let p1 = cam(yaw, pitch).project(near, rect).0;
    let p2 = cam(yaw2, pitch2).project(near, rect).0;
    assert!(p1.y < p0.y, "up: {p0:?} → {p1:?}");
    assert!(p2.x > p1.x, "right: {p1:?} → {p2:?}");
    // key 0 = top view again
    h.hover_at(centre);
    h.run();
    h.key_press(egui::Key::Num0);
    h.run_steps(3);
    let l3 = label_with(&h, "3D view · ").unwrap();
    assert_eq!(orientation(&l3), (0.0, 0.0), "{l3}");
}

fn preset_shown(h: &Harness<'static, TracetiumApp>) -> (f32, f32) {
    orientation(&label_with(h, "3D view · ").unwrap())
}

/// View › 3D View Control › `entry`.
fn view_control(h: &mut Harness<'static, TracetiumApp>, entry: &str) {
    h.get_by_label("View").click();
    h.run();
    h.get_by_label_contains("3D View Control").click();
    h.run();
    h.get_by_label(entry).click();
    h.run_steps(3);
}

/// Every preset of View › 3D View Control turns the 3D view; the first one is chosen on the 2D board and shows it in 3D.
#[test]
fn the_view_menu_turns_the_board_to_every_preset_view() {
    let mut h = harness();
    view_control(&mut h, "Front  7");
    let l = wait_scene(&mut h);
    assert_eq!(orientation(&l), (0.0, 90.0), "{l}");
    for (entry, want) in [
        ("Back  Ctrl+7", (180.0, 90.0)),
        ("Left", (-90.0, 90.0)),
        ("Right  Ctrl+3", (90.0, 90.0)),
        ("Bottom  Ctrl+1", (180.0, 180.0)),
        ("Isometric  8", (45.0, 55.0)),
        ("Isometric from Below  Ctrl+8", (45.0, 125.0)),
        ("Top, Turned 90°  9", (90.0, 0.0)),
        ("Top  0", (0.0, 0.0)),
    ] {
        view_control(&mut h, entry);
        assert_eq!(preset_shown(&h), want, "{entry}");
    }
}

/// The keys of the preset views, and the keys that keep their meaning: 3 stays 3D Layout Mode, 2 goes back to 2D.
#[test]
fn keys_over_the_3d_view_turn_it_to_the_preset_views() {
    use egui::{Key, Modifiers};
    let mut h = harness();
    h.get_by_label("3D").click();
    wait_scene(&mut h);
    h.hover_at(egui::pos2(640.0, 420.0));
    h.run_steps(2);
    let (none, ctrl) = (Modifiers::NONE, Modifiers::COMMAND);
    for (m, key, want) in [
        (none, Key::Num7, (0.0, 90.0)),
        (none, Key::Num3, (0.0, 90.0)),
        (ctrl, Key::Num7, (180.0, 90.0)),
        (none, Key::Num1, (0.0, 0.0)),
        (ctrl, Key::Num3, (90.0, 90.0)),
        (none, Key::Num9, (90.0, 0.0)),
        (ctrl, Key::Num1, (180.0, 180.0)),
        (none, Key::Num8, (45.0, 55.0)),
        (ctrl, Key::Num8, (45.0, 125.0)),
        (none, Key::Num0, (0.0, 0.0)),
    ] {
        h.key_press_modifiers(m, key);
        h.run_steps(3);
        assert_eq!(preset_shown(&h), want, "{m:?} {key:?}");
    }
    h.key_press(Key::Num2);
    h.run_steps(3);
    assert!(label_with(&h, "3D view · ").is_none());
}

#[test]
fn the_right_click_menu_of_the_3d_view_has_the_preset_views() {
    let mut h = harness();
    h.get_by_label("3D").click();
    wait_scene(&mut h);
    let at = egui::pos2(640.0, 420.0);
    h.hover_at(at);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_steps(3);
    h.get_by_label("Isometric  8").click();
    h.run_steps(3);
    assert_eq!(preset_shown(&h), (45.0, 55.0));
}

/// Without a board the menu stays listed, disabled.
#[test]
fn the_3d_view_control_menu_is_disabled_without_a_board() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    h.get_by_label("View").click();
    h.run();
    let menu = h.get_by_label_contains("3D View Control");
    assert!(menu.accesskit_node().is_disabled());
}
