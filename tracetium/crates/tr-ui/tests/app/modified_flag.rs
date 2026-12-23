//! Modified flag: opening documents and changing only what is shown (layer visibility, single layer mode, layer sets,
//! the current layer, zoom) never marks a document modified; a real edit does. Synthetic sample project (no customer
//! data). A fitted / not-fitted toggle does not exist in the editor yet, so it is not tested here.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::Point;
use tr_ui::TracetiumApp;

const BOARD: &str = "Demo.PcbDoc";
const SHEETS: [&str; 2] = ["Top.SchDoc", "Child.SchDoc"];

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-modified-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    for d in SHEETS {
        app.open_document(d);
    }
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn dirty(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    let mut v = h.state().dirty_documents();
    if h.state().any_harness_dirty() {
        v.push("<harness document>".into());
    }
    v
}

fn click_label(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    h.get_by_label(label).click();
    h.run();
    h.run();
}

fn view_menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    click_label(h, "View");
    click_label(h, item);
}

fn hidden_count(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().layers[BOARD]
        .hidden
        .len()
}

fn single_layer_mode(h: &Harness<'static, TracetiumApp>) -> bool {
    h.state().project.as_ref().unwrap().layers[BOARD].single
}

#[test]
fn opening_documents_does_not_mark_them_modified() {
    let h = harness("open");
    let p = h.state().project.as_ref().unwrap();
    for d in SHEETS {
        assert!(
            matches!(p.sheets.get(d), Some(Ok(_))),
            "{d} is open and loaded"
        );
    }
    assert!(
        matches!(p.boards.get(BOARD), Some(Ok(_))),
        "the board is open and loaded"
    );
    assert_eq!(
        dirty(&h),
        Vec::<String>::new(),
        "nothing modified after opening"
    );
}

#[test]
fn visibility_only_changes_do_not_mark_the_board_modified_and_an_edit_does() {
    let mut h = harness("visibility");
    assert_eq!(dirty(&h), Vec::<String>::new());

    // single layer mode on and off again
    assert!(!single_layer_mode(&h));
    click_label(&mut h, "LS");
    assert!(single_layer_mode(&h), "single layer mode is on");
    assert_eq!(dirty(&h), Vec::<String>::new(), "single layer mode");
    click_label(&mut h, "LS");
    assert!(!single_layer_mode(&h));

    // a layer set hides layers; All Layers shows them again
    let before = hidden_count(&h);
    click_label(&mut h, "Layer Sets");
    click_label(&mut h, "Signal Layers");
    assert_ne!(
        hidden_count(&h),
        before,
        "the layer set changed what is shown"
    );
    assert_eq!(dirty(&h), Vec::<String>::new(), "layer set");
    click_label(&mut h, "Set: Signal Layers");
    click_label(&mut h, "All Layers");
    assert_eq!(dirty(&h), Vec::<String>::new(), "all layers");

    // another layer tab becomes the current layer
    let (current, other) = {
        let p = h.state().project.as_ref().unwrap();
        let lb = p.boards[BOARD].as_ref().unwrap();
        let st = &p.layers[BOARD];
        let other = lb
            .scene
            .present_layers()
            .into_iter()
            .find(|l| !st.hidden.contains(l) && Some(*l) != st.current)
            .expect("a second visible layer");
        (st.current, lb.board().stackup().layer_name(other))
    };
    click_label(&mut h, &other);
    assert_ne!(
        h.state().project.as_ref().unwrap().layers[BOARD].current,
        current,
        "the clicked layer is current"
    );
    assert_eq!(dirty(&h), Vec::<String>::new(), "current layer");

    // Hide Layer from the tab's context menu
    let before = hidden_count(&h);
    h.get_by_label(&other).click_secondary();
    h.run();
    h.run();
    click_label(&mut h, "Hide Layer");
    assert_eq!(hidden_count(&h), before + 1, "the layer is hidden");
    assert_eq!(dirty(&h), Vec::<String>::new(), "hide layer");

    // zoom
    view_menu(&mut h, "Fit Document  V, D");
    view_menu(&mut h, "Zoom Last");
    assert_eq!(dirty(&h), Vec::<String>::new(), "zoom");

    // a real edit marks the board modified (the flag works at all)
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(BOARD).unwrap();
        let comp = ed.board.components().iter().next().expect("a component").id;
        ed.move_by(&[comp.into()], Point::new(10_000, 0), "Move");
    }
    h.run();
    assert_eq!(
        dirty(&h),
        vec![BOARD.to_string()],
        "a move marks the board modified"
    );
}

#[test]
fn zooming_a_sheet_does_not_mark_it_modified() {
    let mut h = harness("sheet-zoom");
    for d in SHEETS {
        h.state_mut().open_document(d);
        h.run();
        h.run();
        view_menu(&mut h, "Fit Document  V, D");
        view_menu(&mut h, "Zoom Last");
        assert_eq!(dirty(&h), Vec::<String>::new(), "{d}: zoom");
    }
}
