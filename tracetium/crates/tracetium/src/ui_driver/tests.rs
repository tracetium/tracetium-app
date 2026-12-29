//! Unit tests of ui_driver.rs (moved out of the file for the G23 size ceiling).
use super::*;

/// Q-229 Ph3: the stem-edge measure of Step::StemEdge – a hard edge is 0.6 px wide (20 % → 80 % of one pixel
/// step), a ramp of 20 % per pixel 3 px; a row without dark ink has no edge.
#[test]
fn stem_edge_measures_the_first_rising_ink_edge() {
    let row = |v: &[u8]| {
        egui::ColorImage::new(
            [v.len(), 1],
            v.iter().map(|&g| egui::Color32::from_gray(g)).collect(),
        )
    };
    let hard = row(&[255, 255, 255, 0, 0, 0, 255, 255]);
    let w = stem_edge(&hard, 0.0, 7.0, 0.5).unwrap();
    assert!((w - 0.6).abs() < 1e-4, "{w}");
    let ramp = row(&[255, 255, 204, 153, 102, 51, 0, 0, 255]);
    let w = stem_edge(&ramp, 0.0, 8.0, 0.0).unwrap();
    assert!((w - 3.0).abs() < 1e-4, "{w}");
    assert_eq!(stem_edge(&row(&[255, 250, 240, 255]), 0.0, 3.0, 0.0), None);
    assert_eq!(
        stem_edge(&hard, 0.0, 7.0, 3.0),
        None,
        "row outside the image"
    );
}

fn node(id: u64, role: Role, rect: [f32; 4], disabled: bool, in_window: bool) -> NodeInfo {
    NodeInfo {
        id: NodeId(id),
        role,
        label: String::new(),
        value: String::new(),
        rect: egui::Rect::from_min_max(egui::pos2(rect[0], rect[1]), egui::pos2(rect[2], rect[3])),
        disabled,
        order: id as usize,
        in_window,
    }
}

fn moved_to(ev: &[egui::Event]) -> Option<egui::Pos2> {
    ev.iter().find_map(|e| match e {
        egui::Event::PointerMoved(p) => Some(*p),
        _ => None,
    })
}

/// Windows run 43410709803 (sheetdoc / inplace): the Open Project window was in egui's sizing frame (drawn
/// invisible and disabled, maybe elsewhere) when the path field was picked – the click went to the wrong spot and
/// the path was typed nowhere. The field step now waits for the window's field to become enabled and never falls
/// back to the command palette field behind it.
#[test]
fn click_text_input_waits_for_a_dialog_in_its_sizing_frame() {
    let mut st = DriverState::new(vec![("path field".into(), Step::ClickTextInput)]);
    st.nodes = vec![
        node(1, Role::TextInput, [800.0, 0.0, 900.0, 20.0], false, false), // command palette
        node(2, Role::TextInput, [0.0, 0.0, 10.0, 10.0], true, true), // dialog field, sizing frame
    ];
    for _ in 0..5 {
        assert!(
            st.tick().is_empty(),
            "no click while the dialog is in its sizing frame"
        );
    }
    assert!(st.log.is_empty());
    st.nodes[1] = node(
        2,
        Role::TextInput,
        [100.0, 100.0, 300.0, 120.0],
        false,
        true,
    );
    st.tick(); // the step picks the field and queues the click
    let ev = st.tick();
    assert_eq!(
        moved_to(&ev),
        Some(egui::pos2(200.0, 110.0)),
        "the dialog's field"
    );
    assert!(st.log[0].ok);
}

fn submenu_tree(open: bool) -> Vec<NodeInfo> {
    let mut b = node(1, Role::Button, [300.0, 100.0, 340.0, 116.0], false, true);
    b.label = "Annotation ⏵".into();
    let mut v = vec![b];
    if open {
        let mut i = node(2, Role::Button, [500.0, 130.0, 620.0, 146.0], false, true);
        i.label = "Reset Schematic Designators…".into();
        v.push(i);
    }
    v
}

fn clicked(ev: &[egui::Event]) -> bool {
    ev.iter()
        .any(|e| matches!(e, egui::Event::AccessKitActionRequest(_)))
}

/// Windows run 43410709803 (m1_small_board): a submenu that the hover already opened was closed again by the
/// click. A submenu button is hovered first; when the submenu opens on hover there is no click.
#[test]
fn a_submenu_opened_by_hover_gets_no_click() {
    let mut st = DriverState::new(vec![(
        "Tools › Annotation".into(),
        Step::ClickContains("Annotation".into()),
    )]);
    st.nodes = submenu_tree(false);
    assert!(st.tick().is_empty()); // the step hovers
    assert_eq!(moved_to(&st.tick()), Some(egui::pos2(320.0, 108.0)));
    st.nodes = submenu_tree(true); // egui opened it on hover
    let mut all = Vec::new();
    for _ in 0..8 {
        all.extend(st.tick());
    }
    assert!(st.log[0].ok, "{:?}", st.log);
    assert!(st.log[0].detail.contains("opened on hover"));
    assert!(
        !clicked(&all),
        "an AccessKit click would close the open submenu"
    );
}

/// When the hover does not open the submenu (another one was open), the click opens it.
#[test]
fn a_submenu_not_opened_by_hover_is_clicked() {
    let mut st = DriverState::new(vec![(
        "Tools › Annotation".into(),
        Step::Click("Annotation ⏵".into()),
    )]);
    st.nodes = submenu_tree(false);
    let mut all = Vec::new();
    for _ in 0..10 {
        all.extend(st.tick());
    }
    assert!(st.log[0].ok, "{:?}", st.log);
    assert!(st.log[0].detail.contains("clicked"));
    assert!(clicked(&all));
}

/// A field that stays read-only is still clicked after 30 frames (the old behaviour, only later).
#[test]
fn a_disabled_field_is_taken_after_thirty_frames() {
    let mut st = DriverState::new(vec![("field".into(), Step::ClickTextInput)]);
    st.nodes = vec![node(
        2,
        Role::TextInput,
        [100.0, 100.0, 300.0, 120.0],
        true,
        true,
    )];
    let mut frames = 0;
    loop {
        frames += 1;
        let ev = st.tick();
        if let Some(p) = moved_to(&ev) {
            assert_eq!(p, egui::pos2(200.0, 110.0));
            break;
        }
        assert!(frames < 40, "never clicked");
    }
    assert_eq!(
        frames, 32,
        "picked in frame 31, its pointer events go out in the next frame"
    );
}

/// pdnz on Windows: the list still scrolled to the field when the click went out, and it hit what was there before.
#[test]
fn a_field_that_still_moves_is_clicked_where_it_stops() {
    let field = |y: f32| {
        node(
            1,
            Role::TextInput,
            [100.0, y, 200.0, y + 20.0],
            false,
            false,
        )
    };
    let mut st = DriverState::new(vec![("from".into(), Step::ClickField("n1".into()))]);
    for y in [500.0, 460.0, 380.0, 340.0] {
        st.nodes = vec![field(y)];
        st.nodes[0].label = "n1".into();
        assert!(st.tick().is_empty());
        assert!(st.log.is_empty() && st.queue.is_empty(), "clicked at {y}");
    }
    for _ in 0..STILL_FRAMES {
        st.tick();
    }
    assert!(st.log[0].ok, "{:?}", st.log);
    assert_eq!(
        st.queue.iter().find_map(|e| moved_to(e)),
        Some(egui::pos2(150.0, 350.0))
    );
}

fn windowed(steps: Vec<Step>) -> DriverState {
    let mut st = DriverState::new(steps.into_iter().map(|s| (String::new(), s)).collect());
    st.windows = vec![(7, "Messages – Tracetium".into(), vec!["Messages".into()])];
    st
}

/// Q-232 ph2: InWindow moves the script into the window holding the tab; a closed window hands it back.
#[test]
fn in_window_acts_in_that_window_until_it_closes() {
    let mut st = windowed(vec![
        Step::InWindow("Messages".into()),
        Step::WaitWindows(0),
    ]);
    assert_eq!(st.acting_viewport(), egui::ViewportId::ROOT);
    st.tick();
    assert_eq!(st.acting_viewport(), tr_ui::windows::viewport_of(7));
    assert!(st.log[0].ok);
    // the window ran its pass: it stays the acting one
    st.acting_ran = true;
    st.drop_closed_window();
    assert_eq!(st.acting.map(|a| a.0), Some(7));
    // the window closed
    st.windows.clear();
    st.drop_closed_window();
    assert_eq!(st.acting_viewport(), egui::ViewportId::ROOT);
    st.tick();
    assert!(st.done && !st.failed, "{:?}", st.log);
}

/// Q-232 ph2: a window drawn embedded (no pass of its own) hands the script back to the main window.
#[test]
fn an_embedded_window_hands_the_script_back_after_thirty_frames() {
    let mut st = windowed(vec![Step::InWindow("Messages".into())]);
    st.tick();
    for _ in 0..30 {
        st.drop_closed_window();
        assert!(st.acting.is_some());
    }
    st.drop_closed_window();
    assert!(st.acting.is_none());
}

/// Q-232 ph2: WaitTabInWindow tells an extra window from the main window; InWindow of an unknown tab times out.
#[test]
fn tab_in_window_and_unknown_window() {
    let mut st = windowed(vec![
        Step::WaitTabInWindow("Messages".into(), true),
        Step::WaitTabInWindow("Top.SchDoc".into(), false),
        Step::InWindow("Top.SchDoc".into()),
    ]);
    st.tabs = vec!["Messages".into(), "Top.SchDoc".into()];
    st.timeout_frames = 3;
    for _ in 0..10 {
        st.tick();
    }
    assert!(st.log[0].ok && st.log[1].ok, "{:?}", st.log);
    assert!(st.failed && !st.log[2].ok);
}

/// A name that two lists answer for would run whichever comes first; a step without a script would fail only in the
/// install test. The `mcp_*` steps are no ui-scripts of this driver.
#[test]
fn every_install_step_has_its_script_in_exactly_one_list() {
    let steps = include_str!("../../../../tools/install_steps.json");
    let names: Vec<&str> = steps
        .split("{\"script\": \"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .filter(|n| !n.starts_with("mcp_"))
        .collect();
    assert!(names.len() > 300, "{} steps read", names.len());
    let lists = move || {
        for name in names {
            let mut found = usize::from(listed_here(name, "Demo.PrjPcb").is_some());
            for lookup in scripts::MODULES {
                found += usize::from(lookup(name, "Demo.PrjPcb").is_some());
            }
            assert_eq!(found, 1, "{name}");
        }
    };
    // unoptimised, the match of ui_driver.rs needs more stack than a test thread has
    let thread = std::thread::Builder::new().stack_size(256 << 20);
    thread.spawn(lists).unwrap().join().unwrap();
}
