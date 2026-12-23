//! R3 (W97 keymap): Ctrl+arrow moves the selection one snap grid step, Ctrl+Shift+arrow ten steps – RefEDA PCB
//! MoveSelection* / Sch MoveSelectedObjectsByIncrement (keymap dump oracle/work/R20261026T1941_W97, local).
//! One undo step per key; plain arrows do not move anything; on the board a locked part stays where it is.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

fn harness(doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-nudge-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
}

const CTRL_SHIFT: egui::Modifiers = egui::Modifiers {
    ctrl: true,
    shift: true,
    ..egui::Modifiers::NONE
};

fn sch_comp(h: &Harness<'static, TracetiumApp>) -> Point {
    h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(tr_model::sch::SchKind::Component)
        .next()
        .unwrap()
        .location
}

#[test]
fn ctrl_arrows_move_the_selected_part_on_a_sheet() {
    let mut h = harness("Child.SchDoc");
    let grid = {
        let s = &h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet;
        if s.snap_grid > 0 {
            s.snap_grid
        } else {
            mil(100.0)
        }
    };
    let p0 = sch_comp(&h);
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    click(&mut h, view.to_screen(Point::new(mil(3000.0), mil(3050.0))));
    key(&mut h, egui::Modifiers::NONE, egui::Key::ArrowRight);
    assert_eq!(
        sch_comp(&h),
        p0,
        "a plain arrow does not move the selection"
    );
    key(&mut h, egui::Modifiers::CTRL, egui::Key::ArrowRight);
    assert_eq!(
        sch_comp(&h),
        p0 + Point::new(grid, 0),
        "Ctrl+Right = one grid step"
    );
    key(&mut h, CTRL_SHIFT, egui::Key::ArrowUp);
    assert_eq!(
        sch_comp(&h),
        p0 + Point::new(grid, 10 * grid),
        "Ctrl+Shift+Up = ten steps up"
    );
    key(&mut h, egui::Modifiers::CTRL, egui::Key::ArrowDown);
    key(&mut h, egui::Modifiers::CTRL, egui::Key::ArrowLeft);
    assert_eq!(sch_comp(&h), p0 + Point::new(0, 9 * grid));
    // one undo step per key
    for _ in 0..4 {
        key(&mut h, egui::Modifiers::CTRL, egui::Key::Z);
    }
    assert_eq!(sch_comp(&h), p0, "four undo steps bring it back");
}

fn r1(h: &Harness<'static, TracetiumApp>) -> tr_model::Component {
    h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board()
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap()
        .clone()
}

#[test]
fn ctrl_arrows_move_the_selected_part_on_the_board_and_keep_a_locked_part() {
    let mut h = harness("Demo.PcbDoc");
    let p0 = r1(&h).position;
    let q = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let view = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"];
    click(&mut h, view.to_screen(Point::new(mil(570.0), mil(600.0)))); // pad 1 of R1
    h.get_by_label("Component");
    key(&mut h, egui::Modifiers::NONE, egui::Key::ArrowLeft);
    assert_eq!(
        r1(&h).position,
        p0,
        "a plain arrow does not move the selection"
    );
    key(&mut h, egui::Modifiers::CTRL, egui::Key::ArrowRight);
    assert_eq!(
        r1(&h).position,
        p0 + Point::new(q(mm(0.1)), 0),
        "Ctrl+Right = 0.1 mm"
    );
    key(&mut h, CTRL_SHIFT, egui::Key::ArrowDown);
    assert_eq!(
        r1(&h).position,
        p0 + Point::new(q(mm(0.1)), q(-mm(1.0))),
        "Ctrl+Shift+Down = 1 mm down"
    );
    key(&mut h, egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(
        r1(&h).position,
        p0 + Point::new(q(mm(0.1)), 0),
        "one undo step per key"
    );
    // a locked part stays and the Messages panel says why
    h.get_by_label("Locked").click();
    h.run();
    assert!(r1(&h).locked);
    let before = r1(&h).position;
    // keys act on the canvas under the pointer: back over the board (not a click – that would change the selection)
    h.hover_at(view.to_screen(Point::new(mil(570.0), mil(600.0))));
    h.run();
    key(&mut h, egui::Modifiers::CTRL, egui::Key::ArrowUp);
    assert_eq!(
        r1(&h).position,
        before,
        "locked part not moved by the keyboard"
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("Component R1: locked – not moved")),
        "messages: {:?}",
        h.state().messages
    );
}

/// RefEDA probe R20261105T1708: with the sheet's snap OFF Ctrl+arrow moves 10 mil and Ctrl+Shift+arrow 100 mil
/// (independent of the grid size); with snap ON one / ten grid steps (test above – the sample sheets have snap on).
#[test]
fn ctrl_arrows_on_a_sheet_with_snap_off_move_10_and_100_mil() {
    let mut h = harness("Child.SchDoc");
    {
        let st = h.state_mut();
        let s = &mut st
            .project
            .as_mut()
            .unwrap()
            .sheets
            .get_mut("Child.SchDoc")
            .unwrap()
            .as_mut()
            .unwrap()
            .sheet;
        assert!(
            s.objects[0].props.flag("SnapGridOn"),
            "sample sheet has snap on"
        );
        s.objects[0].props.set("SnapGridOn", "F");
    }
    h.run();
    let p0 = sch_comp(&h);
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    click(&mut h, view.to_screen(Point::new(mil(3000.0), mil(3050.0))));
    key(&mut h, egui::Modifiers::CTRL, egui::Key::ArrowRight);
    assert_eq!(
        sch_comp(&h),
        p0 + Point::new(mil(10.0), 0),
        "Ctrl+Right = 10 mil"
    );
    key(&mut h, CTRL_SHIFT, egui::Key::ArrowRight);
    assert_eq!(
        sch_comp(&h),
        p0 + Point::new(mil(110.0), 0),
        "Ctrl+Shift+Right = 100 mil"
    );
}
