//! QUEUE Q-348 steps 1-2 (PARITY P-schematic-0282): sheet snap grid – G / Shift+G cycle the snap step (10 / 50 / 100 mil,
//! one undo step each), the status-bar `Snap On` / `Snap Off` button switches snapping (one undo step), the status
//! bar follows undo in the same frame; snap off is saved by removing `SnapGridOn`; an undo back to a sheet record with
//! no (or a zero) snap size restores the 100 mil default (review Q-348-p2-1); library symbols store no snap grid;
//! View › Grids › Set Snap Grid… types the step (mil default, mm accepted, 0 < step <= 1000 mil), one undo step.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-sheetsnap-{}-{:?}",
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
    h.run();
    h
}

fn ed<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::SheetEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .sheets
        .get_mut(DOC)
        .unwrap()
        .as_mut()
        .unwrap()
}

fn hover_canvas(h: &mut Harness<'static, TracetiumApp>) {
    let view = h.state().project.as_ref().unwrap().views[DOC];
    h.hover_at(view.to_screen(Point::new(mil(1000.0), mil(1000.0))));
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
}

fn has_label(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new().label(t))
        .next()
        .is_some()
}

#[test]
fn g_and_shift_g_cycle_the_snap_step_one_undo_step_each() {
    let mut h = harness();
    assert!(has_label(&h, "Grid 100mil"), "sample sheet 100 mil");
    hover_canvas(&mut h);
    for (shift, want) in [(false, 10.0), (false, 50.0), (true, 10.0), (true, 100.0)] {
        let m = if shift {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        };
        key(&mut h, m, egui::Key::G);
        assert_eq!(ed(&mut h).sheet.snap().step, mil(want), "G shift={shift}");
        let label = format!("Grid {want}mil");
        assert!(has_label(&h, &label), "status bar shows {label}");
        assert!(
            h.state()
                .messages
                .iter()
                .any(|l| l == &format!("Snap grid: {want}mil")),
            "Messages line for {want} mil"
        );
    }
    assert_eq!(ed(&mut h).undo_label(), Some("Set Snap Grid"));
    key(&mut h, egui::Modifiers::CTRL, egui::Key::Z);
    assert!(
        has_label(&h, "Grid 10mil"),
        "Ctrl+Z: one step back, status bar in the same frame"
    );
    key(&mut h, egui::Modifiers::CTRL, egui::Key::Z);
    assert!(has_label(&h, "Grid 50mil"), "second Ctrl+Z");
}

#[test]
fn snap_button_switches_snap_off_saved_without_the_flag_and_undo_switches_it_on() {
    let mut h = harness();
    assert!(ed(&mut h).sheet.snap().on, "sample sheet has snap on");
    h.get_by_label("Snap On").click();
    h.run();
    h.run();
    assert!(has_label(&h, "Snap Off"), "button shows Snap Off");
    let s = ed(&mut h).sheet.snap();
    assert!(!s.on && s.stored);
    assert_eq!(
        tr_ui::sheetgrid::cursor_step(&s),
        mil(1.0),
        "snap off: 1 mil cursor"
    );
    assert_eq!(
        ed(&mut h).sheet.snap().step,
        mil(100.0),
        "step kept while off"
    );
    // saved and read back: off = SnapGridOn removed
    let path =
        std::env::temp_dir().join(format!("tr-ui-sheetsnap-off-{}.SchDoc", std::process::id()));
    tr_io_refeda::schdoc::write_schdoc(&ed(&mut h).sheet, None, &path).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    assert!(back.objects[0].props.get("SnapGridOn").is_none());
    assert!(!back.snap().on && back.snap().stored, "read back off");
    key(&mut h, egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(has_label(&h, "Snap On"), "Ctrl+Z: Snap On again");
    assert!(ed(&mut h).sheet.snap().on);
}

#[test]
fn undo_back_to_an_absent_or_zero_snap_size_restores_the_100_mil_default() {
    for zero in [false, true] {
        let mut h = harness();
        {
            let e = ed(&mut h);
            let p = &mut e.sheet.objects[0].props;
            p.remove("SnapGridSize");
            p.remove("SnapGridSize_Frac");
            if zero {
                p.set("SnapGridSize", "0");
            }
            e.sheet.refresh_grids();
            assert_eq!(e.sheet.snap_grid, 0, "zero={zero}: as a fresh read gives");
            assert_eq!(e.sheet.snap().step, mil(100.0));
        }
        h.run();
        assert!(has_label(&h, "Grid 100mil"));
        hover_canvas(&mut h);
        key(&mut h, egui::Modifiers::NONE, egui::Key::G);
        assert_eq!(
            ed(&mut h).sheet.snap().step,
            mil(10.0),
            "zero={zero}: G -> 10"
        );
        assert!(ed(&mut h).undo());
        h.run();
        let e = ed(&mut h);
        assert_eq!(
            e.sheet.snap().step,
            mil(100.0),
            "zero={zero}: undo -> 100 mil default"
        );
        assert_eq!(
            e.sheet.objects[0].props.get("SnapGridSize"),
            zero.then_some("0")
        );
        assert!(
            has_label(&h, "Grid 100mil"),
            "zero={zero}: status bar after undo"
        );
        assert!(ed(&mut h).redo());
        h.run();
        assert_eq!(
            ed(&mut h).sheet.snap().step,
            mil(10.0),
            "zero={zero}: redo -> 10"
        );
        assert!(has_label(&h, "Grid 10mil"));
    }
}

#[test]
fn a_library_symbol_tab_stores_no_snap_grid_and_g_is_refused() {
    let mut h = harness();
    let sheet = ed(&mut h).sheet.clone();
    let s = tr_ui::sheetgrid::sheet_snap_of("Lib.SchLib|R", &sheet);
    assert!(!s.stored && s.on, "library symbol: not stored, snap on");
    let mut e = tr_edit::SheetEditor::new(sheet);
    let before = e.sheet.snap_grid;
    assert_eq!(
        tr_ui::sheetgrid::cycle_snap_grid(&mut e, "Lib.SchLib|R", true),
        tr_ui::sheetgrid::NOT_EDITABLE
    );
    assert!(!tr_ui::sheetgrid::toggle_snap_grid(&mut e, "Lib.SchLib|R"));
    assert_eq!(e.sheet.snap_grid, before, "step unchanged");
    assert_eq!(e.undo_depth(), 0, "no undo step");
    // a sheet that was not read from a sheet file (no HEADER record) does not store it either
    let mut k = e.sheet.clone();
    k.header = Default::default();
    assert!(!k.snap().stored && k.snap().on);
}

#[test]
fn view_grids_lists_the_snap_commands_and_toggle_switches_snap() {
    let mut h = harness();
    h.get_by_label("View").click();
    h.run();
    h.query_all(egui_kittest::kittest::By::new().label_contains("Grids"))
        .next()
        .expect("View › Grids")
        .click();
    h.run();
    h.run();
    assert!(has_label(&h, "Cycle Snap Grid  G"));
    assert!(has_label(&h, "Cycle Snap Grid (Backward)  Shift+G"));
    h.get_by_label("Toggle Snap Grid").click();
    h.run();
    h.run();
    assert!(
        !ed(&mut h).sheet.snap().on,
        "View › Grids › Toggle Snap Grid: off"
    );
    assert_eq!(ed(&mut h).undo_label(), Some("Toggle Snap Grid"));
    assert!(has_label(&h, "Snap Off"));
}

/// View › Grids › Set Snap Grid… (step 2): the Snap Grid dialog of the sheet; the field is pre-filled with the current
/// step and selected-all before typing.
fn open_snap_dialog(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("View").click();
    h.run();
    h.query_all(egui_kittest::kittest::By::new().label_contains("Grids"))
        .next()
        .expect("View › Grids")
        .click();
    h.run();
    h.run();
    h.get_by_label("Set Snap Grid…").click();
    h.run();
    h.run();
    h.get_by_label("Snap grid step of this sheet (mil, or type mm):");
}

fn type_step(h: &mut Harness<'static, TracetiumApp>, t: &str) {
    // the dialog's field (panels show search fields too)
    h.ctx
        .memory_mut(|m| m.request_focus(egui::Id::new("snap_grid_value")));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text(t.into()));
    h.run();
}

#[test]
fn set_snap_grid_dialog_sets_25_mil_as_one_undo_step_and_saves_the_frac_key() {
    let mut h = harness();
    // snap off first: OK switches it on again (same undo step)
    assert!(tr_ui::sheetgrid::toggle_snap_grid(ed(&mut h), DOC));
    h.run();
    open_snap_dialog(&mut h);
    type_step(&mut h, "25");
    h.get_by_label("OK").click();
    h.run();
    h.run();
    let s = ed(&mut h).sheet.snap();
    assert_eq!((s.step, s.on), (mil(25.0), true));
    assert_eq!(ed(&mut h).undo_label(), Some("Set Snap Grid"));
    let rec = ed(&mut h).sheet.objects[0].props.clone();
    assert_eq!(rec.get("SnapGridSize"), Some("2"));
    assert_eq!(rec.get("SnapGridSize_Frac"), Some("50000"));
    assert!(has_label(&h, "Grid 25mil"), "status bar follows");
    assert!(
        !has_label(&h, "Snap grid step of this sheet (mil, or type mm):"),
        "dialog closed"
    );
    assert!(h.state().messages.iter().any(|m| m == "Snap grid: 25mil"));
    // one undo step: 100 mil and snap off again
    ed(&mut h).undo();
    let s = ed(&mut h).sheet.snap();
    assert_eq!((s.step, s.on), (mil(100.0), false));
}

#[test]
fn set_snap_grid_dialog_accepts_mm_and_keeps_open_on_bad_input() {
    let mut h = harness();
    open_snap_dialog(&mut h);
    for bad in ["abc", "0", "2000"] {
        type_step(&mut h, bad);
        h.get_by_label("OK").click();
        h.run();
        h.run();
        assert!(
            has_label(&h, "Enter a step between 0 and 1000 mil (e.g. 25, 1.27mm)"),
            "{bad}: error line"
        );
        h.get_by_label("Snap grid step of this sheet (mil, or type mm):");
        assert_eq!(ed(&mut h).sheet.snap().step, mil(100.0), "{bad}: unchanged");
    }
    type_step(&mut h, "1.27mm");
    h.get_by_label("OK").click();
    h.run();
    h.run();
    assert_eq!(ed(&mut h).sheet.snap().step, mil(50.0));
}

#[test]
fn set_snap_grid_dialog_cancel_and_escape_change_nothing() {
    let mut h = harness();
    open_snap_dialog(&mut h);
    type_step(&mut h, "25");
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert!(!has_label(
        &h,
        "Snap grid step of this sheet (mil, or type mm):"
    ));
    open_snap_dialog(&mut h);
    type_step(&mut h, "25");
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    h.run();
    assert!(!has_label(
        &h,
        "Snap grid step of this sheet (mil, or type mm):"
    ));
    assert_eq!(ed(&mut h).sheet.snap().step, mil(100.0));
    assert_eq!(ed(&mut h).undo_label(), None, "no undo step");
}
