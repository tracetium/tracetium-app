//! RUNBOOK §4g gap 16 [UX-BASE selection filter] (parity P-env-0183 / P-pcb-0323 / P-schematic-0294): the Selection
//! Filter in Properties (nothing selected) and in the Active Bar pop-up decides which object kinds a click, a drag,
//! a selection frame and Edit › Select › All may pick; locked-out kinds stay drawn but are skipped (a click goes to the
//! next object under the pointer). All - On / All - Off.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
const SCH: &str = "Child.SchDoc";

fn harness(tag: &str, doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-selfilter-{tag}-{}-{:?}",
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

fn board_sel(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjKind> {
    let p = h.state().project.as_ref().unwrap();
    let b = p.boards[PCB].as_ref().unwrap().board();
    p.board_selection
        .get(PCB)
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|id| b.kind_of(*id))
        .collect()
}

fn menu_select_all(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Select ⏵").click();
    h.run();
    h.get_by_label("All  Ctrl+A").click();
    h.run();
}

#[test]
fn board_filter_skips_locked_out_kinds_for_click_frame_and_select_all() {
    let mut h = harness("pcb", PCB);
    let view = *h.state().project.as_ref().unwrap().views.get(PCB).unwrap();
    let track = view.to_screen(Point::new(mil(815.0), mil(600.0)));
    // nothing selected: Properties shows the filter, everything selectable
    assert!(h.query_by_label("SELECTION FILTER").is_some());
    assert!(h.state().sel_filter.board_is_all());
    // Tracks off: a click on the free track selects nothing
    h.get_by_label("Tracks").click();
    h.run();
    assert!(!h.state().sel_filter.board_on(2));
    // Polygons off too (the GND pour on the bottom layer lies under the track): nothing there is selectable
    h.get_by_label("Polygons").click();
    h.run();
    assert!(!h.state().sel_filter.board_on(7));
    click(&mut h, track);
    assert!(board_sel(&h).is_empty(), "{:?}", board_sel(&h));
    // Edit › Select › All takes everything but tracks
    menu_select_all(&mut h);
    let all = board_sel(&h);
    assert!(!all.is_empty());
    assert!(!all.contains(&tr_model::ObjKind::Track), "{all:?}");
    assert!(!all.contains(&tr_model::ObjKind::Polygon), "{all:?}");
    assert!(all.contains(&tr_model::ObjKind::Component), "{all:?}");
    // click on empty space clears; All - Off, then only Components on
    click(&mut h, view.to_screen(Point::new(mil(40.0), mil(40.0))));
    assert!(board_sel(&h).is_empty());
    h.get_by_label("All - Off").click();
    h.run();
    assert_eq!(h.state().sel_filter.board, 0);
    menu_select_all(&mut h);
    assert!(board_sel(&h).is_empty(), "All - Off: {:?}", board_sel(&h));
    // a click on the empty canvas leaves Properties on the filter (nothing was selected)
    click(&mut h, view.to_screen(Point::new(mil(40.0), mil(40.0))));
    h.get_by_label("Components").click();
    h.run();
    menu_select_all(&mut h);
    let comps = board_sel(&h);
    assert!(
        !comps.is_empty() && comps.iter().all(|k| *k == tr_model::ObjKind::Component),
        "{comps:?}"
    );
    // All - On again: the track is clickable
    click(&mut h, view.to_screen(Point::new(mil(40.0), mil(40.0))));
    h.get_by_label("All - On").click();
    h.run();
    assert!(h.state().sel_filter.board_is_all());
    click(&mut h, track);
    assert_eq!(board_sel(&h), vec![tr_model::ObjKind::Track]);
    // Tracks off alone: the click goes to the next object under the pointer – the pour
    click(&mut h, view.to_screen(Point::new(mil(40.0), mil(40.0))));
    assert!(board_sel(&h).is_empty());
    h.get_by_label("Tracks").click();
    h.run();
    click(&mut h, track);
    assert_eq!(board_sel(&h), vec![tr_model::ObjKind::Polygon]);
}

#[test]
fn active_bar_filter_popup_edits_the_same_filter() {
    let mut h = harness("bar", PCB);
    h.get_by_label("Selection Filter").click();
    h.run();
    // Properties (nothing selected) + the pop-up: two "All - Off" buttons, both edit the one filter
    let n = h.query_all_by_label("All - Off").count();
    assert_eq!(n, 2);
    h.query_all_by_label("Vias").last().unwrap().click();
    h.run();
    assert!(!h.state().sel_filter.board_on(5));
    assert!(h.state().sel_filter.board_on(2));
    // Escape closes the pop-up
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.query_all_by_label("All - Off").count(), 1);
}

#[test]
fn sheet_filter_keeps_wires_out_of_select_all() {
    let mut h = harness("sch", SCH);
    assert!(h.query_by_label("SELECTION FILTER").is_some());
    h.get_by_label("Wires").click();
    h.run();
    menu_select_all(&mut h);
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets[SCH].as_ref().unwrap();
    let kinds: Vec<SchKind> = p.selection[SCH]
        .iter()
        .filter_map(|id| ed.sheet.get(*id).map(|o| o.kind))
        .collect();
    let wires_on_sheet = ed
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Wire && !o.deleted)
        .count();
    assert!(wires_on_sheet > 0);
    assert!(!kinds.is_empty());
    assert!(!kinds.contains(&SchKind::Wire), "{kinds:?}");
}
