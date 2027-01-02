//! Q-232 ph2 (spec docs/features/Q-232-native-windows-dock.md §5.1–5.4, 5.6, acceptance Ph2 (b)): panels and
//! document tabs move to extra windows through the tab menu and back; closing an extra window brings its documents
//! back to the main window without a prompt; edits and Undo work in any window. The test harness embeds viewports,
//! so an extra window is drawn by egui's fallback (an in-app window, `ViewportClass::EmbeddedWindow`) – the same
//! code path as the native window. Synthetic sample.
use egui_kittest::kittest::{By, NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::mil;
use tr_ui::windows::{MoveTo, WinRef};
use tr_ui::{Tab, TracetiumApp};

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-natwin-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn doc_tab(h: &Harness<'static, TracetiumApp>, name: &str) -> Tab {
    h.state()
        .open_tabs()
        .into_iter()
        .find(|t| t.title() == name)
        .unwrap_or_else(|| panic!("{name} open"))
}

fn click_at(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2, button: egui::PointerButton) {
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

/// Right-click the tab button "<title> tab" (the last one when two windows show it) and pick a menu entry.
fn tab_menu(h: &mut Harness<'static, TracetiumApp>, title: &str, entry: &str) {
    let label = format!("{title} tab");
    let at = h
        .get_all_by_label(&label)
        .last()
        .unwrap_or_else(|| panic!("{label}"))
        .rect()
        .center();
    click_at(h, at, egui::PointerButton::Secondary);
    h.get_by_label(entry).click();
    h.run();
    h.run();
}

fn windows(h: &Harness<'static, TracetiumApp>) -> Vec<(u64, String)> {
    h.state().extra_windows()
}

/// 5.1 + 5.3: Messages to a new window (titled "Messages – Tracetium", gone from the main window) and back into its
/// main-window column.
#[test]
fn a_panel_moves_to_its_own_window_and_back() {
    let mut h = harness("panel");
    assert_eq!(windows(&h).len(), 0);
    tab_menu(&mut h, "Messages", "Move to New Window");
    let w = windows(&h);
    assert_eq!(w.len(), 1, "one extra window");
    assert_eq!(w[0].1, "Messages – Tracetium");
    assert_eq!(
        h.state().tab_window(&Tab::Messages),
        Some(WinRef::Extra(w[0].0))
    );
    assert!(h.state().dock().find_tab(&Tab::Messages).is_none());
    // the window is drawn: its tab button exists once, the main window's Properties still there
    assert_eq!(h.get_all_by_label("Messages tab").count(), 1);
    h.get_by_label("Properties tab");
    // back through the tab menu of the extra window
    tab_menu(&mut h, "Messages", "Move to Main Window");
    assert!(windows(&h).is_empty(), "the empty window disappears");
    assert_eq!(h.state().tab_window(&Tab::Messages), Some(WinRef::Main));
    assert!(tr_ui::layout_ok(h.state().dock()));
}

/// 5.2 + 5.3: a document in its own window – edits mark the project modified; Move to Main Window puts it back into
/// the document area.
#[test]
fn a_document_moves_to_its_own_window_edits_and_returns() {
    let mut h = harness("doc");
    let t = doc_tab(&h, DOC);
    tab_menu(&mut h, DOC, "Move to New Window");
    let w = windows(&h);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].1, format!("{DOC} – Tracetium"));
    assert_eq!(h.state().tab_window(&t), Some(WinRef::Extra(w[0].0)));
    assert!(
        tr_ui::layout_ok(h.state().dock()),
        "main keeps its document area"
    );
    assert!(h
        .state()
        .dock()
        .find_tab(&doc_tab(&h, "Top.SchDoc"))
        .is_some());
    // an edit of the document shown in the extra window
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
        ed.move_by(&[f.id], tr_model::units::Point::new(mil(100.0), 0), "Move");
    }
    h.run();
    assert!(h.state().project.as_ref().unwrap().is_dirty(DOC));
    tab_menu(&mut h, DOC, "Move to Main Window");
    assert!(windows(&h).is_empty());
    assert_eq!(h.state().tab_window(&t), Some(WinRef::Main));
    let dock = h.state().dock();
    let (path, _) = dock
        .iter_leaves()
        .find(|(_, l)| l.tabs().contains(&t))
        .unwrap();
    let leaf = dock.leaf(path).unwrap();
    assert!(
        leaf.tabs().iter().all(Tab::is_document_area),
        "back in the document area"
    );
    assert!(
        h.state().project.as_ref().unwrap().is_dirty(DOC),
        "nothing lost"
    );
}

/// 5.4: closing an extra document window moves the document back – no Save prompt, nothing closed.
#[test]
fn closing_a_document_window_keeps_the_document() {
    let mut h = harness("close");
    let t = doc_tab(&h, DOC);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
        ed.move_by(&[f.id], tr_model::units::Point::new(mil(100.0), 0), "Move");
    }
    tab_menu(&mut h, DOC, "Move to New Window");
    let id = windows(&h)[0].0;
    h.state_mut().close_extra_window(id);
    h.run();
    h.run();
    assert!(windows(&h).is_empty());
    assert_eq!(h.state().tab_window(&t), Some(WinRef::Main));
    assert!(
        h.query_by_label("Save changes to Child.SchDoc?").is_none(),
        "no prompt"
    );
    assert!(h.state().project.as_ref().unwrap().is_dirty(DOC));
}

/// Tabs move between two extra windows ("Move to Window ▸ <title>"); a panel joins the other window in a column of
/// its own, never in its document leaf.
#[test]
fn tabs_move_between_extra_windows() {
    let mut h = harness("between");
    tab_menu(&mut h, DOC, "Move to New Window");
    tab_menu(&mut h, "Properties", "Move to New Window");
    let w = windows(&h);
    assert_eq!(w.len(), 2);
    let (doc_win, props_win) = (w[0].0, w[1].0);
    // Properties › Move to Window › "Child.SchDoc – Tracetium"
    let label = "Properties tab";
    let at = h.get_all_by_label(label).last().unwrap().rect().center();
    click_at(&mut h, at, egui::PointerButton::Secondary);
    // egui labels a submenu button with its arrow
    h.get_by_label("Move to Window ⏵").hover();
    h.run();
    // the menu entry (the embedded window's title bar carries the same text)
    h.get_by_role_and_label(egui::accesskit::Role::Button, &format!("{DOC} – Tracetium"))
        .click();
    h.run();
    h.run();
    assert_eq!(
        windows(&h).len(),
        1,
        "the Properties window was left empty and closed"
    );
    assert_eq!(
        h.state().tab_window(&Tab::Properties),
        Some(WinRef::Extra(doc_win))
    );
    let d = h.state().extra_window_dock(doc_win).unwrap();
    assert!(tr_ui::layout_ok(d));
    assert_eq!(d.iter_leaves().count(), 2, "document leaf + panel column");
    assert!(h.state().extra_window_dock(props_win).is_none());
}

/// 5.6: Undo pressed while the extra window has focus undoes the edit of the document shown there (the active
/// document follows the focused window, spec §3.9).
#[test]
fn undo_acts_on_the_document_of_the_focused_window() {
    let mut h = harness("undo");
    tab_menu(&mut h, DOC, "Move to New Window");
    let frame = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets.get(DOC).unwrap().as_ref().unwrap();
        ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone()
    };
    let f0 = frame(&h);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        ed.move_by(&[f0.id], tr_model::units::Point::new(mil(100.0), 0), "Move");
    }
    h.run();
    assert_ne!(frame(&h), f0);
    // focus the extra window: a click on its document tab
    let at = h
        .get_all_by_label(&format!("{DOC} tab"))
        .last()
        .unwrap()
        .rect()
        .center();
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(DOC));
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    h.run();
    assert_eq!(frame(&h), f0, "Ctrl+Z undid the move");
    // a click into the main window's document gives the focus back
    let at = h.get_by_label("Top.SchDoc tab").rect().center();
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some("Top.SchDoc"));
}

const BOARD: &str = "Demo.PcbDoc";

/// The "3D view · …" label of the board's 3D view once its scene is built (triangles, bodies, renderer,
/// orientation, smooth-shaded and solder-mask counts).
fn scene_label(h: &mut Harness<'static, TracetiumApp>) -> String {
    for _ in 0..400 {
        h.run_steps(2);
        let l = h
            .query_all(By::new().label_contains("3D view · "))
            .next()
            .and_then(|n| n.accesskit_node().label());
        if let Some(l) = l {
            if !l.contains("building") {
                return l;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no 3D scene");
}

/// Acceptance Ph2 (c), risk §6 (3D resources tied to one window): a board shown in 3D moved to an extra window and
/// back draws the same mesh statistics in every place; the 3D mode stays on.
#[test]
fn a_board_in_3d_moves_to_its_own_window_and_back_with_the_same_mesh() {
    let dir = std::env::temp_dir().join(format!("tr-ui-natwin-3d-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 950.0))
        .with_step_dt(0.01)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    let t = doc_tab(&h, BOARD);
    h.get_by_label("3D").click();
    let in_main = scene_label(&mut h);
    assert!(in_main.contains(" triangles · "), "{in_main}");
    tab_menu(&mut h, BOARD, "Move to New Window");
    let w = windows(&h);
    assert_eq!(w.len(), 1, "one extra window");
    assert_eq!(h.state().tab_window(&t), Some(WinRef::Extra(w[0].0)));
    let in_window = scene_label(&mut h);
    assert_eq!(in_window, in_main, "same mesh in the extra window");
    tab_menu(&mut h, BOARD, "Move to Main Window");
    assert!(windows(&h).is_empty());
    assert_eq!(h.state().tab_window(&t), Some(WinRef::Main));
    let back = scene_label(&mut h);
    assert_eq!(back, in_main, "same mesh back in the main window");
}

/// Acceptance Ph2 (d), risk §6 (immediate viewports repaint every window): the largest synthetic board (the dense
/// field of the router budget, > 10 000 items) in an extra window and a schematic in the main window; 200 pan frames
/// on the board (wheel over the canvas, one event and one frame each). The 95th percentile of the frame time stays
/// within the canvas budget (16 ms, tr-render) × `TR_PERF_SLACK` in a RELEASE build (`cargo test --release -p tr-ui
/// --test app native_windows -- --nocapture` prints the numbers); a debug build makes 30 frames and checks only that
/// both windows stay and the view pans. The harness draws no pixels (no GPU), so this is the cost of the app's own
/// frame code for both windows.
#[test]
fn timing_panning_a_large_board_in_an_extra_window_beside_a_schematic_stays_within_the_frame_budget(
) {
    let release = !cfg!(debug_assertions);
    let frames = if release { 200 } else { 30 };
    let dir = std::env::temp_dir().join(format!("tr-ui-natwin-budget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let board = tr_ui::route::budget::board();
    let items = board.tracks().len() + board.vias().len() + board.pads().len();
    assert!(items > 10_000, "the dense board: {items} items");
    let scene = tr_render::board::build_scene(&board);
    let ed = tr_edit::BoardEditor::new(board);
    let lb = tr_ui::project::LoadedBoard {
        scene_rev: ed.revision,
        modified_pours: Default::default(),
        cutout_watch: Default::default(),
        ghost: Vec::new(),
        ghost_meshes: Vec::new(),
        cursor_info: Default::default(),
        route_sizes: Default::default(),
        ed,
        scene,
        stats: Default::default(),
    };
    // the synthetic board stands in for the sample board of the project (loaded once, before its tab opens)
    app.project
        .as_mut()
        .unwrap()
        .boards
        .insert(BOARD.to_string(), Ok(lb));
    app.open_document("Top.SchDoc");
    app.open_document(BOARD);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 950.0))
        .with_step_dt(0.01)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board_tab = doc_tab(&h, BOARD);
    let sheet_tab = doc_tab(&h, "Top.SchDoc");
    tab_menu(&mut h, BOARD, "Move to New Window");
    let w = windows(&h);
    assert_eq!(w.len(), 1, "one extra window");
    assert_eq!(
        h.state().tab_window(&board_tab),
        Some(WinRef::Extra(w[0].0))
    );
    assert_eq!(h.state().tab_window(&sheet_tab), Some(WinRef::Main));
    h.run();
    let view =
        |h: &Harness<'static, TracetiumApp>| h.state().project.as_ref().unwrap().views[BOARD];
    let mid = tr_model::units::Point::new(mil(1968.5), mil(1968.5));
    let at = view(&h).to_screen(mid);
    let before = at;
    h.hover_at(at);
    h.run();
    let mut times = Vec::with_capacity(frames);
    for i in 0..frames {
        // down then up in turns of 25 frames, so the board stays under the pointer
        let dy = if (i / 25) % 2 == 0 { -6.0 } else { 6.0 };
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        });
        let t = std::time::Instant::now();
        h.step();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        if i == 12 {
            assert_ne!(view(&h).to_screen(mid), before, "the wheel pans the board");
        }
    }
    assert_eq!(windows(&h).len(), 1, "the extra window stays");
    assert_eq!(
        h.state().tab_window(&board_tab),
        Some(WinRef::Extra(w[0].0))
    );
    assert_eq!(h.state().tab_window(&sheet_tab), Some(WinRef::Main));
    times.sort_by(f64::total_cmp);
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    let max = *times.last().unwrap();
    let budget = tr_3d::perf::budget_ms(16.0);
    println!(
        "NATWIN_BUDGET items={items} frames={frames} p50_ms={p50:.2} p95_ms={p95:.2} max_ms={max:.2} budget_ms={budget:.1} release={release}"
    );
    if release {
        assert!(
            p95 < budget,
            "pan frame p95 {p95:.2} ms over {budget:.1} ms"
        );
    }
}

/// Q-232 ph3 (spec §3.10–3.11, acceptance Ph3): Messages and View Configuration in one extra window survive a restart
/// (layout version 2, own config folder) with their size; a window holding only a document is not restored; F4 hides
/// the panel window and shows it again, never the document window; View › Reset Layout closes every extra window.
#[test]
fn extra_windows_survive_a_restart_and_f4_hides_them() {
    let cfg = std::env::temp_dir().join(format!("tr-ui-natwin-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cfg);
    let mut h = harness("layout");
    h.state_mut().config_dir = Some(cfg.clone());
    tab_menu(&mut h, "Messages", "Move to New Window");
    let panels = windows(&h)[0].0;
    h.state_mut().show_panel(Tab::ViewConfiguration);
    h.run();
    assert!(h
        .state_mut()
        .move_tab(&Tab::ViewConfiguration, MoveTo::Window(panels)));
    h.run();
    // the embedded panel window covers the document tab buttons in the harness: the tab menu's own call
    let t = doc_tab(&h, DOC);
    assert!(h.state_mut().move_tab(&t, MoveTo::New));
    h.run();
    h.run();
    assert_eq!(windows(&h).len(), 2);
    assert_eq!(h.state().shown_extra_windows(), 2);
    // F4: the panel window disappears, the document window stays; F4 again shows it
    h.key_press(egui::Key::F4);
    h.run();
    h.run();
    assert_eq!(windows(&h).len(), 2, "hidden, not closed");
    assert_eq!(h.state().shown_extra_windows(), 1);
    assert_eq!(h.query_all_by_label("Messages tab").count(), 0);
    h.get_by_label(&format!("{DOC} tab"));
    h.key_press(egui::Key::F4);
    h.run();
    h.run();
    assert_eq!(h.state().shown_extra_windows(), 2);
    assert_eq!(h.get_all_by_label("Messages tab").count(), 1);
    let size = h.state().extra_window_size(panels).unwrap();
    h.state_mut().store_layout(None);
    // a new process with the same config folder
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    assert!(app.restore_layout(), "stored layout applied");
    let w = app.extra_windows();
    assert_eq!(
        w.len(),
        1,
        "the document-only window is not restored: {w:?}"
    );
    assert_eq!(app.tab_window(&Tab::Messages), Some(WinRef::Extra(w[0].0)));
    assert_eq!(
        app.tab_window(&Tab::ViewConfiguration),
        Some(WinRef::Extra(w[0].0))
    );
    assert_eq!(app.extra_window_size(w[0].0), Some(size));
    assert!(app.dock().find_tab(&Tab::Messages).is_none());
    let mut h2 = Harness::builder()
        .with_size(egui::vec2(1400.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h2.run();
    h2.run();
    assert_eq!(h2.query_all_by_label("Messages tab").count(), 1);
    // the restored embedded window lies over the menu bar in the harness: the menu command's own call (the menu path
    // is the installed ui-script winlayout2)
    h2.state_mut().reset_layout();
    h2.run();
    h2.run();
    assert!(h2.state().extra_windows().is_empty());
    assert_eq!(h2.state().tab_window(&Tab::Messages), Some(WinRef::Main));
    assert!(tr_ui::layout_ok(h2.state().dock()));
    let _ = std::fs::remove_dir_all(&cfg);
}

/// Q-298: the Active Bar is painted on the main window only, so a document focused in an extra window gets none
/// there (never a bar at its coordinates over the main window); the main window's document tab brings it back.
#[test]
fn no_active_bar_for_a_document_in_an_extra_window() {
    let mut h = harness("abar");
    let bar = |h: &Harness<'static, TracetiumApp>| h.query_by_label("Active Bar: Select").is_some();
    assert!(bar(&h), "sheet in front of the main window: bar shown");
    let t = doc_tab(&h, DOC);
    assert!(h.state_mut().move_tab(&t, MoveTo::New));
    h.run();
    h.run();
    assert_eq!(windows(&h).len(), 1);
    let at = h
        .get_all_by_label(&format!("{DOC} tab"))
        .last()
        .unwrap()
        .rect()
        .center();
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some(DOC));
    assert!(!bar(&h), "document focused in the extra window: no bar");
    let at = h.get_by_label("Top.SchDoc tab").rect().center();
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().active_doc.as_deref(), Some("Top.SchDoc"));
    assert!(bar(&h), "main window's sheet focused: bar back");
}
