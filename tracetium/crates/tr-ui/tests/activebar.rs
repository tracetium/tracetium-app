//! Brand slice 4b: the floating tool bar ("Active Bar") over the focused document canvas – a face click runs the
//! tool, right-click opens the group list, the picked tool becomes the group's face; board and library tabs get
//! their own groups.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::{Tool, TracetiumApp};

#[test]
fn settled_harness_keeps_theme_fonts_and_sample_sheet_faces() {
    let mut h = harness("Demo.PcbDoc");
    let expected = tr_ui::theme::fonts();
    h.ctx.fonts(|fonts| {
        for (family, faces) in &expected.families {
            assert_eq!(
                fonts.definitions().families.get(family),
                Some(faces),
                "theme family {family:?} survives sheet font binding"
            );
        }
    });
    let mut style = egui::Style::default();
    tr_ui::theme::text_styles(&mut style);
    assert_eq!(h.ctx.global_style().text_styles, style.text_styles);
    let ctx = h.ctx.clone();
    for name in ["Top.SchDoc", "Child.SchDoc"] {
        let sheet = h.state_mut().project.as_mut().unwrap().load(name).unwrap();
        assert!(tr_render::sheet_fonts::sheet_ready(&ctx, sheet), "{name}");
    }
}

/// A sequential late-request guard: the second thread finishes before run().
/// It does not reproduce a request arriving during settling or the historical flake.
/// The child excludes other publishers. No sleeps or larger settling budget.
#[test]
fn a_late_face_from_another_thread_settles_with_the_default_budget() {
    const NAME: &str = "a_late_face_from_another_thread_settles_with_the_default_budget";
    const SENTINEL: &str = "TR_ACTIVEBAR_LATE_FACE_CHILD";
    if std::env::var_os(SENTINEL).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([NAME, "--exact", "--nocapture"])
            .env(SENTINEL, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(stdout.contains("late-face-child-ran"), "{stdout}");
        print!("{stdout}");
        eprint!("{}", String::from_utf8_lossy(&out.stderr));
        return;
    }
    let mut h = harness("Demo.PcbDoc");
    const FACE: &str = "activebar late synthetic face";
    let family = tr_render::sheet_fonts::family(FACE, false);
    assert!(!tr_render::sheet_fonts::bound(&h.ctx).contains(&family));
    std::thread::spawn(|| tr_render::sheet_fonts::request(FACE, false))
        .join()
        .unwrap();
    let steps = h.run();
    assert!(tr_render::sheet_fonts::bound(&h.ctx).contains(&family));
    assert!(h.state().tool.is_none());
    println!("late-face-child-ran: steps={steps}");
}

fn harness(doc: &str) -> Harness<'static, TracetiumApp> {
    // Fixture directories remain available for failure inspection. The runner
    // archives its logged owned paths after all harnesses and child processes
    // have exited; CI fixture cleanup remains a separate infrastructure concern.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // The start time is part of the name: fixtures stay after the run, and on the build machine a later run got the
    // same process id + thread id + serial, so create_dir hit the old directory (desktop run 50460779559, os 183).
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-abar-{}-{:?}-{serial}-{started}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&dir).expect("unique fixture owned by this test");
    eprintln!("activebar fixture: {}", dir.display());
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    // This binary opens only this sample. Other integration binaries have their
    // own pending sets. Request every loaded sheet face before the first h.run();
    // app.ui installs the theme first and binds sheet faces on later passes.
    for name in ["Top.SchDoc", "Child.SchDoc"] {
        let sheet = app.project.as_mut().unwrap().load(name).unwrap();
        tr_render::sheet_fonts::request_sheet(sheet);
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

#[test]
fn sheet_bar_face_click_group_list_and_new_face() {
    let mut h = harness("Top.SchDoc");
    assert!(h.state().tool.is_none());
    h.get_by_label("Active Bar: Wire").click();
    h.run();
    assert!(
        matches!(h.state().tool, Some(Tool::Wire(_))),
        "face click runs Wire"
    );
    h.get_by_label("Active Bar: Select").click();
    h.run();
    assert!(h.state().tool.is_none(), "Select face = select tool");
    h.get_by_label("Active Bar: Wire").click_secondary();
    h.run();
    h.get_by_label("Active Bar › Bus").click();
    h.run();
    assert!(
        matches!(h.state().tool, Some(Tool::Bus(_))),
        "group list runs Bus"
    );
    assert!(
        h.query_by_label("Active Bar: Bus").is_some(),
        "Bus is the face now"
    );
    assert!(h.query_by_label("Active Bar: Wire").is_none());
    assert!(
        h.query_by_label("Active Bar › Bus").is_none(),
        "the list closed"
    );
    // every tool of the bar is still in the menus (Place menu labels)
    h.get_by_label("Place").click();
    h.run();
    for l in [
        "Wire  P, W",
        "Bus  P, B",
        "Net Label  P, N",
        "Port  P, R",
        "Junction  P, J",
    ] {
        assert!(h.query_by_label(l).is_some(), "{l} in Place");
    }
}

#[test]
fn board_bar_has_routing_and_via_groups() {
    let mut h = harness("Demo.PcbDoc");
    h.get_by_label("Active Bar: Via").click();
    h.run();
    assert!(matches!(h.state().tool, Some(Tool::BoardVia)));
    h.get_by_label("Active Bar: Interactive Routing")
        .click_secondary();
    h.run();
    h.get_by_label("Active Bar › Interactive Length Tuning")
        .click();
    h.run();
    assert!(matches!(h.state().tool, Some(Tool::BoardTune)));
    assert!(h
        .query_by_label("Active Bar: Interactive Length Tuning")
        .is_some());
    assert!(
        h.query_by_label("Active Bar: Wire").is_none(),
        "no sheet tools on a board"
    );
}

/// Q-109: the two cutout tools sit in the board's placement group next to Polygon Pour; P, Y starts Place › Polygon
/// Pour Cutout; a footprint's bar has no cutout tools.
#[test]
fn board_bar_has_the_cutout_tools() {
    let mut h = harness("Demo.PcbDoc");
    let grp = tr_ui::activebar::groups(tr_ui::activebar::BarKind::Board)
        .into_iter()
        .find(|g| g.iter().any(|t| t.label.starts_with("Polygon Pour  ")))
        .expect("the placement group");
    // the group's face shows the tool last taken from it
    let mut face = tr_ui::activebar::face_name(&grp[0]);
    for (item, kind) in [
        (
            "Active Bar › Polygon Pour Cutout",
            tr_model::RegionKind::PolygonCutout,
        ),
        (
            "Active Bar › Board Cutout",
            tr_model::RegionKind::BoardCutout,
        ),
    ] {
        h.get_by_label(&face).click_secondary();
        h.run();
        h.get_by_label(item).click();
        h.run();
        assert!(
            matches!(h.state().tool, Some(Tool::BoardCutout(_, k)) if k == kind),
            "{item}"
        );
        h.state_mut().tool = None;
        h.run();
        face = item.replace("Active Bar › ", "Active Bar: ");
    }
    assert!(
        tr_ui::activebar::groups(tr_ui::activebar::BarKind::Footprint)
            .iter()
            .flatten()
            .all(|t| !t.label.contains("Cutout"))
    );
}

/// QUEUE Q-171: Parameter Set / Differential Pair are on the sheet bar (the directives group); X / Y mirror the
/// directive on the cursor, and Edit › Mirror turns a placed one by the same rule.
#[test]
fn directives_on_the_sheet_bar_and_x_y_mirror_them() {
    let mut h = harness("Child.SchDoc");
    h.get_by_label("Active Bar: Generic No ERC")
        .click_secondary();
    h.run();
    h.get_by_label("Active Bar › Parameter Set").click();
    h.run();
    assert!(matches!(h.state().tool, Some(Tool::Directive(false, 0))));
    assert!(h.query_by_label("Active Bar: Parameter Set").is_some());
    let turn = |h: &Harness<'static, TracetiumApp>| match h.state().tool {
        Some(Tool::Directive(_, o)) => o,
        ref t => panic!("directive tool, not {:?}", t.is_some()),
    };
    // pointing right: X turns it round, Y (mirror about a horizontal line) keeps it
    h.key_press(egui::Key::X);
    h.run();
    assert_eq!(turn(&h), 2, "X turns a flag pointing right round");
    h.key_press(egui::Key::Y);
    h.run();
    assert_eq!(turn(&h), 2, "Y keeps a flag pointing left");
    h.key_press(egui::Key::Space);
    h.run();
    assert_eq!(turn(&h), 3);
    h.key_press(egui::Key::X);
    h.run();
    assert_eq!(turn(&h), 3, "X keeps a flag pointing down");
    h.key_press(egui::Key::Y);
    h.run();
    assert_eq!(turn(&h), 1, "Y turns a flag pointing down round");
    // the Differential Pair item of the same group
    h.get_by_label("Active Bar: Parameter Set")
        .click_secondary();
    h.run();
    h.get_by_label("Active Bar › Differential Pair").click();
    h.run();
    assert!(matches!(h.state().tool, Some(Tool::Directive(true, 0))));
    // Edit › Mirror of a placed directive (the editor's mirror – X / Y of a selection)
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor("Child.SchDoc").unwrap();
    let at =
        tr_model::units::Point::new(tr_model::units::mil(3000.0), tr_model::units::mil(2000.0));
    let d = tr_ui::place::directive(ed, at, false, 0, "", "").unwrap();
    ed.mirror(&[d], at, true, "Mirror");
    assert_eq!(ed.sheet.get(d).unwrap().orientation, 2);
    ed.mirror(&[d], at, false, "Mirror");
    assert_eq!(ed.sheet.get(d).unwrap().orientation, 2);
}
