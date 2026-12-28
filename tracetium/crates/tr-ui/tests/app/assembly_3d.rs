//! QUEUE Q-215 ph5 step (c) (spec docs/features Q-215 §7f.5): the 3D view of a multi-board assembly tab –
//! Show: 3D draws every board that is read where Properties › Placement puts it; a placement edit places the kept
//! triangles again (nothing is meshed); a board that is not read is named under the view and drawn as nothing; a
//! click selects the board; Both keeps the view shown last; the frame-time budget. Synthetic board files only.
use super::assembly_props::{two_boards, type_into};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::assembly::{Axis, Transform};
use tr_ui::assembly_3d::{bounds_text, place, FIRST_PITCH, FIRST_YAW, VIEW_LABEL};
use tr_ui::assembly_canvas::ViewMode;
use tr_ui::TracetiumApp;

const MM: i64 = tr_model::units::UNITS_PER_MM;

/// The value a screen reader (and the ui-script step WaitValue) reads from the 3D view.
pub(super) fn value(h: &Harness<'static, TracetiumApp>) -> String {
    egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(VIEW_LABEL))
        .value()
        .unwrap_or_default()
}

/// Runs frames until the worker has built every board scene; returns the view's value.
pub(super) fn wait_built(h: &mut Harness<'static, TracetiumApp>) -> String {
    for _ in 0..600 {
        h.run_steps(2);
        let v = value(h);
        if !v.contains("building") {
            return v;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the 3D view is still building: {}", value(h));
}

/// Show: 3D on the tab of the assembly, built.
pub(super) fn show_3d(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.get_by_label("3D").click();
    h.run_steps(3);
    wait_built(h)
}

/// The three numbers pairs of `… bounds X a..b Y c..d Z e..f mm …`.
fn bounds(value: &str) -> [(f32, f32); 3] {
    let rest = value.split("bounds ").nth(1).expect(value);
    let rest = rest.split(" mm").next().unwrap();
    let w: Vec<&str> = rest.split(' ').collect();
    assert_eq!((w[0], w[2], w[4]), ("X", "Y", "Z"), "{value}");
    [w[1], w[3], w[5]].map(|r| {
        let (a, b) = r.split_once("..").expect(r);
        (a.parse().unwrap(), b.parse().unwrap())
    })
}

/// The folder of the synthetic board projects of [`two_boards`].
fn boards_dir(app: &TracetiumApp, k: &str) -> std::path::PathBuf {
    let d = &app.assembly_docs[k];
    let b = d.assembly().boards().next().unwrap();
    d.project_path(&b.project).parent().unwrap().to_path_buf()
}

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

pub(super) fn click_at(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(2);
    }
}

#[test]
fn show_3d_draws_the_boards_where_their_placement_puts_them_and_a_placement_edit_meshes_nothing() {
    let (mut app, k, _b1, b2) = two_boards("3d-place");
    app.assembly_docs.get_mut(&k).unwrap().select_board(b2);
    let mut h = super::assembly_connect::harness(app);
    // the switch of the tab: Tables | Block View | 3D | Both
    for l in ["Tables", "Block View", "3D", "Both"] {
        assert!(h.query_by_label(l).is_some(), "{l}");
    }
    assert!(h.query_by_label(VIEW_LABEL).is_none());
    let v = show_3d(&mut h);
    assert_eq!(h.state().assembly_docs[&k].view_mode, ViewMode::View3d);
    assert!(h.query_by_label("Block view canvas").is_none());

    // both boards lie where their files have them: the same bounds as ONE board (same outline in both files)
    let dir = boards_dir(h.state(), &k);
    let one = tr_ui::assembly_3d::board_scene(&dir.join("Psu.kicad_pro"), "Psu.kicad_pcb").unwrap();
    assert!(!one.tris.is_empty());
    assert!(
        (one.max[0] - one.min[0] - 80.0).abs() < 0.2,
        "{:?} {:?}",
        one.min,
        one.max
    );
    assert!((one.max[1] - one.min[1] - 30.0).abs() < 0.2);
    let main =
        tr_ui::assembly_3d::board_scene(&dir.join("Main.kicad_pro"), "Main.kicad_pcb").unwrap();
    let flat = place(&[(Transform::IDENTITY, &main), (Transform::IDENTITY, &one)]);
    assert_eq!(
        v,
        format!(
            "2 boards, bounds {} · yaw -30° pitch +55°",
            bounds_text(&flat)
        )
    );
    let scene0 = h.state().assembly_docs[&k].view3d.scene().unwrap();
    assert_eq!(scene0.tris.len(), main.tris.len() + one.tris.len());
    assert_eq!(scene0.parts.len(), 2);

    // the sequence of the ui-script mb3d: MB2 20 mm up, then +90° about X twice (bottom side up)
    type_into(&mut h, "Placement Z", "20");
    let up = value(&h);
    assert!(
        !up.contains("building"),
        "a placement edit meshes nothing: {up}"
    );
    let [x, y, z] = bounds(&up);
    let [x0, y0, z0] = bounds(&v);
    assert_eq!((x, y), (x0, y0));
    assert_eq!(z.0, z0.0);
    assert!((z.1 - (z0.1 + 20.0)).abs() < 0.002, "{up}");
    for _ in 0..2 {
        h.get_by_label("Rotate +90° about X").click();
        h.run_steps(3);
    }
    let turned = value(&h);
    assert!(!turned.contains("building"), "{turned}");
    let t = Transform {
        origin: [0, 0, 20 * MM],
        ..Transform::IDENTITY
    }
    .quarter_turned(Axis::X, 2);
    assert_eq!(
        h.state().assembly_docs[&k]
            .assembly()
            .board(b2)
            .unwrap()
            .transform,
        t
    );
    let want = place(&[(Transform::IDENTITY, &main), (t, &one)]);
    assert_eq!(
        turned,
        format!(
            "2 boards, bounds {} · yaw -30° pitch +55°",
            bounds_text(&want)
        )
    );
    // half a turn about X through the board's origin mirrors Y and Z: the board now hangs below its origin plane
    let [_, y2, z2] = bounds(&turned);
    assert!((y2.0 + y0.1).abs() < 0.002 || y2.0 <= y0.0, "{turned}");
    assert!((z2.1 - (20.0 - z0.0)).abs() < 0.002, "{turned}");
    // the triangles of the first board are the very same numbers; nothing was built again
    let scene = h.state().assembly_docs[&k].view3d.scene().unwrap();
    assert_eq!(scene.tris.len(), scene0.tris.len());
    for (a, b) in scene.tris[..main.tris.len()].iter().zip(&scene0.tris) {
        assert_eq!(a.p, b.p);
    }
    assert!(!h.state().assembly_docs[&k].view3d.building());

    // Undo takes the board back, the view follows
    for _ in 0..2 {
        h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
        h.run_steps(3);
    }
    assert_eq!(value(&h), up);
}

#[test]
fn a_board_that_is_not_read_is_named_under_the_view_and_drawn_as_nothing() {
    let (app, k, _b1, _b2) = two_boards("3d-missing");
    let dir = boards_dir(&app, &k);
    let mut h = super::assembly_connect::harness(app);
    let both = show_3d(&mut h);
    assert!(both.starts_with("2 boards, bounds "), "{both}");
    assert!(h.query_by_label("MB2: board not read").is_none());
    // the board file of MB2 goes away; Reload Boards reads again
    std::fs::rename(dir.join("Psu.kicad_pcb"), dir.join("Psu.kicad_pcb.away")).unwrap();
    h.state_mut().assembly_reload(&k);
    let v = wait_built(&mut h);
    let main =
        tr_ui::assembly_3d::board_scene(&dir.join("Main.kicad_pro"), "Main.kicad_pcb").unwrap();
    let alone = place(&[(Transform::IDENTITY, &main)]);
    assert_eq!(
        v,
        format!(
            "1 board, bounds {}, 1 not read · yaw -30° pitch +55°",
            bounds_text(&alone)
        )
    );
    assert!(h.query_by_label("MB2: board not read").is_some());
    // the line carries the command that reads the boards again
    assert!(h.query_by_label("Reload Boards").is_some());
    let d = &h.state().assembly_docs[&k];
    assert_eq!(d.view3d.scene().unwrap().tris.len(), main.tris.len());
    assert_eq!(d.view3d.boxes().len(), 1);
    assert_eq!(d.view3d.notes().len(), 1);
    // the file is back: Reload Boards shows the board again
    std::fs::rename(dir.join("Psu.kicad_pcb.away"), dir.join("Psu.kicad_pcb")).unwrap();
    h.state_mut().assembly_reload(&k);
    assert_eq!(wait_built(&mut h), both);
    assert!(h.query_by_label("MB2: board not read").is_none());
}

#[test]
fn a_click_selects_the_board_and_the_view_turns_fits_and_goes_back_to_the_top_view() {
    let (mut app, k, b1, b2) = two_boards("3d-click");
    {
        // MB2 stands 100 mm to the right of MB1: both are in sight side by side
        let d = app.assembly_docs.get_mut(&k).unwrap();
        d.ed.set_origin(b2, [100 * MM, 0, 0]).unwrap();
        d.clear_selection();
    }
    let mut h = super::assembly_connect::harness(app);
    show_3d(&mut h);
    let rect = h.get_by_label(VIEW_LABEL).rect();
    let screen = |h: &Harness<'static, TracetiumApp>, id| {
        let d = &h.state().assembly_docs[&k];
        let cam = d.view3d.camera.unwrap();
        let b = d.view3d.boxes().iter().find(|b| b.id == id).unwrap();
        let c = b.corners();
        let mid = [0, 1, 2].map(|i| (c[0][i] + c[7][i]) / 2.0);
        cam.project(mid, rect).0
    };
    assert_eq!(h.state().assembly_docs[&k].selected, None);
    let p2 = screen(&h, b2);
    click_at(&mut h, p2);
    assert_eq!(h.state().assembly_docs[&k].selected, Some(b2));
    // the selection is the tab's one selection: Properties shows that board
    assert!(h.query_by_label("Board MB2").is_some());
    let p1 = screen(&h, b1);
    click_at(&mut h, p1);
    assert_eq!(h.state().assembly_docs[&k].selected, Some(b1));
    // empty space selects nothing
    click_at(&mut h, rect.left_top() + egui::vec2(6.0, 6.0));
    assert_eq!(h.state().assembly_docs[&k].selected, None);

    // a middle drag turns the view; the value text says where it looks
    assert!(
        value(&h).ends_with("· yaw -30° pitch +55°"),
        "{}",
        value(&h)
    );
    assert!(!h.state().assembly_docs[&k].view3d.touched);
    middle_drag(&mut h, rect.center(), egui::vec2(60.0, 40.0));
    let d = &h.state().assembly_docs[&k];
    assert!(d.view3d.touched);
    let turned = d.view3d.camera.unwrap();
    assert!(turned.yaw != FIRST_YAW && turned.pitch < FIRST_PITCH);
    assert!(!value(&h).ends_with("· yaw -30° pitch +55°"));
    // Fit keeps the direction and shows every corner; Top View looks straight down
    h.get_by_label("Fit").click();
    h.run_steps(3);
    let d = &h.state().assembly_docs[&k];
    let cam = d.view3d.camera.unwrap();
    assert_eq!((cam.yaw, cam.pitch), (turned.yaw, turned.pitch));
    for b in d.view3d.boxes() {
        for c in b.corners() {
            assert!(rect.contains(cam.project(c, rect).0));
        }
    }
    h.get_by_label("Top View").click();
    h.run_steps(3);
    assert!(value(&h).ends_with("· yaw +0° pitch +0°"), "{}", value(&h));
}

#[test]
fn both_keeps_the_view_shown_last_beside_the_tables() {
    let (app, k, _b1, _b2) = two_boards("3d-both");
    let mut h = super::assembly_connect::harness(app);
    // a new tab: tables and the block view
    assert_eq!(h.state().assembly_docs[&k].view_mode, ViewMode::Both);
    assert!(h.query_by_label("Block view canvas").is_some());
    show_3d(&mut h);
    h.get_by_label("Both").click();
    h.run_steps(3);
    assert_eq!(h.state().assembly_docs[&k].view_mode, ViewMode::Both);
    assert!(h.query_by_label(VIEW_LABEL).is_some());
    assert!(h.query_by_label("Block view canvas").is_none());
    assert!(h.query_by_label("Boards (2)").is_some());
    h.get_by_label("Block View").click();
    h.run_steps(3);
    h.get_by_label("Both").click();
    h.run_steps(3);
    assert!(h.query_by_label(VIEW_LABEL).is_none());
    assert!(h.query_by_label("Block view canvas").is_some());
}

/// Budget (ARCHITECTURE §1.7): a frame of the two-board assembly in the painter path, camera orbiting, p95 under
/// 16 ms.
#[test]
fn timing_assembly_3d_frame_budget_on_two_boards() {
    let (mut app, k, _b1, b2) = two_boards("3d-budget");
    {
        let d = app.assembly_docs.get_mut(&k).unwrap();
        d.ed.set_origin(b2, [0, 0, 20 * MM]).unwrap();
        d.turn_board(b2, Axis::X, 2).unwrap();
    }
    let mut h = super::assembly_connect::harness(app);
    show_3d(&mut h);
    let scene = h.state().assembly_docs[&k].view3d.scene().unwrap();
    assert_eq!(scene.parts.len(), 2);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 1000.0));
    let mut cam = h.state().assembly_docs[&k].view3d.camera.unwrap();
    let ctx = egui::Context::default();
    let mut ms = Vec::new();
    for _ in 0..40 {
        cam.orbit(egui::vec2(9.0, 4.0));
        let t = std::time::Instant::now();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let drawn = tr_ui::view3d::paint(ui.painter(), &scene, &cam, rect);
            assert!(drawn > 0);
        });
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
        out.textures_delta.clear();
    }
    ms.sort_by(f64::total_cmp);
    let p95 = ms[ms.len() * 95 / 100];
    eprintln!("ASSEMBLY3D tris={} p95_ms={p95:.3}", scene.tris.len());
    assert!(p95 < 16.0, "frame p95 {p95:.2} ms over the 16 ms budget");
}

/// desktop-ux-review D2: the empty view carries the button that fills it.
#[test]
fn the_empty_3d_view_offers_add_board_project() {
    let dir = super::assembly_connect::temp("3d-empty");
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let mut h = super::assembly_connect::harness(app);
    h.get_by_label("3D").click();
    h.run_steps(3);
    assert_eq!(value(&h), "0 boards");
    assert!(super::assembly_connect::disabled(&h, "Fit"));
    assert!(super::assembly_connect::disabled(&h, "Top View"));
    assert!(h.state().assembly_docs[&k]
        .view3d
        .scene()
        .unwrap()
        .tris
        .is_empty());
    h.get_by_label("+ Add Board Project…").click();
    h.run_steps(3);
    // the window of Assembly › Add Board Project… is open
    assert!(h.query_by_label("Add Board Project").is_some());
}

/// QUEUE Q-215 ph5 step (d): the four values the installed ui-script `mb3d` waits for (tracetium
/// ui_driver/assembly_scripts.rs) are what the view reads out on the fixture boards of its install step
/// (tools/install_steps.json) – both boards as their files have them, MB2 20 mm up, a quarter turn about X, half a
/// turn. The numbers are written out here and the script must hold the very same texts.
#[test]
fn the_mb3d_values_on_the_install_fixtures() {
    let dir = super::assembly_connect::temp("mb3d-values");
    let steps: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/install_steps.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let step = steps["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["script"] == "mb3d")
        .expect("install step `mb3d`");
    for f in step["fixtures"].as_array().unwrap() {
        let name = f["path"]
            .as_str()
            .unwrap()
            .strip_prefix("sample_mb3d/")
            .expect("a file of the step's sample folder");
        let text: String = f["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| format!("{}\n", l.as_str().unwrap()))
            .collect();
        std::fs::write(dir.join(name), text).unwrap();
    }
    let main =
        tr_ui::assembly_3d::board_scene(&dir.join("main.kicad_pro"), "main.kicad_pcb").unwrap();
    let psu = tr_ui::assembly_3d::board_scene(&dir.join("psu.kicad_pro"), "psu.kicad_pcb").unwrap();
    let up = Transform {
        origin: [0, 0, 20 * MM],
        ..Transform::IDENTITY
    };
    let right = Transform {
        origin: [5 * MM, 0, 20 * MM],
        ..Transform::IDENTITY
    };
    let placements = [
        Transform::IDENTITY,
        up,
        up.quarter_turned(Axis::X, 1),
        up.quarter_turned(Axis::X, 2),
        right,
    ];
    let texts = placements.map(|t| {
        format!(
            "2 boards, bounds {} · yaw -30° pitch +55°",
            bounds_text(&place(&[(Transform::IDENTITY, &main), (t, &psu)]))
        )
    });
    assert_eq!(
        texts,
        [
            "2 boards, bounds X 100..180 Y -80..-50 Z -0.035..1.67 mm · yaw -30° pitch +55°",
            "2 boards, bounds X 100..180 Y -80..-50 Z -0.035..21.67 mm · yaw -30° pitch +55°",
            "2 boards, bounds X 100..180 Y -80..0.035 Z -60..1.67 mm · yaw -30° pitch +55°",
            "2 boards, bounds X 100..180 Y -80..80 Z -0.035..20.035 mm · yaw -30° pitch +55°",
            "2 boards, bounds X 100..185 Y -80..-50 Z -0.035..21.67 mm · yaw -30° pitch +55°",
        ]
    );
    let script = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tracetium/src/ui_driver/assembly_scripts.rs"
    ))
    .unwrap();
    // one line however the formatter broke the constants
    let script = script.split_whitespace().collect::<Vec<_>>().join(" ");
    for (name, text) in [
        "MB3D_FLAT",
        "MB3D_UP",
        "MB3D_QUARTER",
        "MB3D_TURNED",
        "MB3D_RIGHT",
    ]
    .iter()
    .zip(&texts)
    {
        assert!(
            script.contains(&format!("const {name}: &str = \"{text}\";")),
            "the ui-script mb3d waits for another {name} than {text}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-215 ph5 step (d) (found by the installed ui-script `mb3d`; ux review ph5-b #9): a placement made in the
/// Properties panel is undone by Ctrl+Z and by Edit › Undo, and saved by File › Save, while the keyboard is still
/// in the panel – nobody has to click the assembly tab first. Ctrl+Z typed into a placement field stays with the
/// field's text.
#[test]
fn undo_and_save_act_on_the_assembly_while_the_properties_panel_has_the_keyboard() {
    let (mut app, k, _b1, b2) = two_boards("3d-props-keys");
    app.assembly_docs.get_mut(&k).unwrap().select_board(b2);
    app.save_assembly(&k);
    let mut h = super::assembly_connect::harness(app);
    let depth = |h: &Harness<'static, TracetiumApp>| h.state().assembly_docs[&k].ed.undo_depth();
    let turns = |h: &Harness<'static, TracetiumApp>| {
        h.state().assembly_docs[&k]
            .assembly()
            .board(b2)
            .unwrap()
            .transform
    };
    let d0 = depth(&h);
    assert!(!h.state().assembly_docs[&k].is_dirty());
    // a pointer click on the quarter-turn button: the Properties panel takes the keyboard from the assembly tab
    let at = h.get_by_label("Rotate +90° about X").rect().center();
    click_at(&mut h, at);
    assert_eq!(depth(&h), d0 + 1);
    assert_eq!(h.state().focused_assembly(), None, "Properties is focused");
    assert_eq!(h.state().edit_assembly().as_deref(), Some(k.as_str()));
    let turned = turns(&h);
    assert_eq!(turned, Transform::IDENTITY.quarter_turned(Axis::X, 1));

    // Edit › Undo names the step of the assembly, File › Save is enabled
    h.get_by_label("Edit").click();
    h.run_steps(3);
    assert!(h
        .query_by_label("Undo Rotate MB2 90° about X  Ctrl+Z")
        .is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    // Ctrl+Z undoes it, Ctrl+Y makes it again
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(turns(&h), Transform::IDENTITY);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run_steps(3);
    assert_eq!(turns(&h), turned);

    // typing in a placement field: Ctrl+Z belongs to the text, the assembly keeps its steps
    h.get_by_label("Placement Z").focus();
    h.run_steps(2);
    h.get_by_label("Placement Z").type_text("7");
    h.run_steps(2);
    let before = depth(&h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(depth(&h), before);
    assert_eq!(turns(&h), turned);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);

    // File › Save writes the assembly
    assert!(h.state().assembly_docs[&k].is_dirty());
    let at = h.get_by_label("Rotate +90° about X").rect().center();
    click_at(&mut h, at);
    h.get_by_label("File").click();
    h.run_steps(3);
    h.get_by_label("Save  Ctrl+S").click();
    h.run_steps(3);
    assert!(!h.state().assembly_docs[&k].is_dirty());
    let text = std::fs::read_to_string(&h.state().assembly_docs[&k].path).unwrap();
    assert!(text.contains("\"side_up\": \"bottom\""), "{text}");
}
