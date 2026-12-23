//! RUNBOOK §4g gap 8 [UX-BASE board place] – Place › Fill on a board: Place › Fill (menu, Active Bar, P, F), first
//! click = one corner, second click = the opposite corner → a rectangular fill on the current layer, no net, one undo
//! step "Place Fill"; the tool repeats, Esc drops a started corner, a second Esc leaves the tool. A click on the fill
//! selects it; Ctrl+C / Ctrl+V copies it, Delete removes it (one undo step each); File › Save writes the fills (the
//! synthetic sample has no `Fills6` storage – the writer creates it) and the file reads back with them.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn fills(b: &tr_model::Board) -> Vec<tr_model::Fill> {
    b.fills().iter().cloned().collect()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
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

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-place-fill-{tag}-{}-{:?}",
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

fn tool_name(h: &Harness<'static, TracetiumApp>) -> Option<&'static str> {
    h.state().tool.as_ref().map(|t| t.name())
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.1) && (a.y - b.y).abs() <= mm(0.1)
}

#[test]
fn place_fill_from_the_menu_and_the_keyboard_then_save() {
    let (mut h, dir) = harness("place");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    assert!(fills(&board(&h)).is_empty(), "the sample has no fill");
    let d0 = depth(&mut h);
    // Place › Fill, two corner clicks (second corner lower-left of the first – the fill is normalised)
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Fill  P, F").click();
    h.run();
    assert_eq!(tool_name(&h), Some("Fill"));
    click(&mut h, view.to_screen(p(450.0, 1100.0)));
    assert!(
        fills(&board(&h)).is_empty(),
        "first click only fixes a corner"
    );
    click(&mut h, view.to_screen(p(250.0, 1000.0)));
    let f = fills(&board(&h));
    assert_eq!(f.len(), 1, "second click places the fill");
    assert!(near(f[0].corner1, p(250.0, 1000.0)), "{:?}", f[0].corner1);
    assert!(near(f[0].corner2, p(450.0, 1100.0)), "{:?}", f[0].corner2);
    assert_eq!((f[0].rotation, f[0].net, f[0].component), (0.0, None, None));
    assert_eq!(
        f[0].layer,
        tr_model::Layer::Copper(0),
        "current layer (top)"
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // the tool repeats; a started corner is dropped by Esc, a second Esc leaves the tool
    assert_eq!(tool_name(&h), Some("Fill"));
    click(&mut h, view.to_screen(p(600.0, 1000.0)));
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), Some("Fill"), "first Esc drops the corner");
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None, "second Esc leaves the tool");
    assert_eq!(fills(&board(&h)).len(), 1);
    // P, F over the board: a second fill
    h.hover_at(view.to_screen(p(700.0, 1000.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::F);
    assert_eq!(tool_name(&h), Some("Fill"), "P, F starts Place Fill");
    click(&mut h, view.to_screen(p(700.0, 1000.0)));
    click(&mut h, view.to_screen(p(800.0, 1080.0)));
    assert_eq!(fills(&board(&h)).len(), 2);
    key(&mut h, egui::Key::Escape);
    // Edit › Undo / Redo
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(fills(&board(&h)).len(), 1, "Ctrl+Z removes the second fill");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(fills(&board(&h)).len(), 2, "Ctrl+Y brings it back");
    // File › Save → the file reads back with both fills (Fills6 created)
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let bf = fills(&back);
    assert_eq!(bf.len(), 2, "saved file has both fills");
    assert!(bf
        .iter()
        .any(|x| near(x.corner1, p(250.0, 1000.0)) && near(x.corner2, p(450.0, 1100.0))));
    assert!(bf
        .iter()
        .all(|x| x.layer == tr_model::Layer::Copper(0) && x.net.is_none()));
}

#[test]
fn click_selects_a_fill_copy_paste_delete_and_save() {
    let (mut h, dir) = harness("edit");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Fill  P, F").click();
    h.run();
    click(&mut h, view.to_screen(p(250.0, 1000.0)));
    click(&mut h, view.to_screen(p(450.0, 1100.0)));
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let f0 = fills(&board(&h))[0].clone();
    // a click inside the fill selects it
    click(&mut h, view.to_screen(p(350.0, 1050.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(f0.id.0)]);
    let d0 = depth(&mut h);
    // Ctrl+C, pointer 5 mm right, Ctrl+V: a copy with its first corner at the cursor
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::C);
    h.run();
    let target = Point::new(f0.corner1.x + mm(5.0), f0.corner1.y);
    h.hover_at(view.to_screen(target));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    h.run();
    // QUEUE Q-022: the paste floats on the cursor until a click places it
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: view.to_screen(target),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let f = fills(&board(&h));
    assert_eq!(f.len(), 2, "Ctrl+V pastes the fill");
    let new = f.iter().find(|x| x.id != f0.id).unwrap().clone();
    assert!(
        near(new.corner1, target),
        "{:?} vs {:?}",
        new.corner1,
        target
    );
    assert_eq!(
        new.corner2 - new.corner1,
        f0.corner2 - f0.corner1,
        "same size"
    );
    assert_eq!(depth(&mut h), d0 + 1);
    assert_eq!(selection(&h), vec![tr_model::ObjectId(new.id.0)]);
    // Delete removes the selected copy (one undo step)
    key(&mut h, egui::Key::Delete);
    assert_eq!(fills(&board(&h)).len(), 1, "Delete removes the fill");
    assert_eq!(depth(&mut h), d0 + 2);
    // save; then delete the first fill too and save again: the storage reads back empty
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(fills(&back).len(), 1);
    // (a structural save re-reads the board – object ids are assigned anew)
    let f1 = fills(&board(&h));
    assert_eq!(f1.len(), 1);
    click(&mut h, view.to_screen(p(350.0, 1050.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(f1[0].id.0)]);
    key(&mut h, egui::Key::Delete);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC));
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(
        fills(&back).is_empty(),
        "deleted fill is gone from the file"
    );
}

fn start_fill(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Fill  P, F").click();
    h.run();
}

fn fixture(h: &mut Harness<'static, TracetiumApp>, f: impl FnOnce(&mut tr_model::BoardBuilder)) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .edit_with("Fixture", f);
    h.run();
}

#[test]
fn a_fill_adopts_copper_between_its_corners_in_one_undo_and_survives_save() {
    let (mut h, dir) = harness("net");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let net = board(&h).net_by_name("GND").unwrap().id;
    start_fill(&mut h);
    let d = depth(&mut h);
    click(&mut h, view.to_screen(p(540.0, 570.0)));
    click(&mut h, view.to_screen(p(595.0, 630.0)));
    assert_eq!(
        fills(&board(&h))[0].net,
        Some(net),
        "pad is wholly inside, away from both corners"
    );
    assert_eq!(depth(&mut h), d + 1);
    assert!(h.state().project.as_ref().unwrap().is_dirty(DOC));
    key(&mut h, egui::Key::Escape);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert!(fills(&board(&h)).is_empty());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(fills(&board(&h))[0].net, Some(net));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.net_name(fills(&back)[0].net), Some("GND"));
    assert_eq!(fills(&back)[0].layer, tr_model::Layer::Copper(0));
}

#[test]
fn a_fill_touching_two_nets_is_unnetted_and_reports_the_ambiguity() {
    let (mut h, _) = harness("ambiguous");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start_fill(&mut h);
    click(&mut h, view.to_screen(p(540.0, 570.0)));
    click(&mut h, view.to_screen(p(660.0, 630.0)));
    assert_eq!(fills(&board(&h))[0].net, None);
    assert_eq!(
        h.state()
            .messages
            .iter()
            .filter(|s| s.contains("touches 2 nets"))
            .count(),
        1
    );
}

#[test]
fn fills_ignore_other_layers_and_drill_interiors() {
    let (mut h, _) = harness("layers-holes");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let net = board(&h).net_by_name("GND").unwrap().id;
    fixture(&mut h, |b| {
        b.add_fill(
            tr_model::Layer::Copper(1),
            p(850.0, 850.0),
            p(950.0, 950.0),
            0.0,
            Some(net),
        );
    });
    start_fill(&mut h);
    click(&mut h, view.to_screen(p(800.0, 800.0)));
    click(&mut h, view.to_screen(p(1000.0, 1000.0)));
    assert_eq!(
        fills(&board(&h)).last().unwrap().net,
        None,
        "no any-layer fallback"
    );
    // The sample's through pad has a 40 mil drill at (300,900).
    click(&mut h, view.to_screen(p(295.0, 895.0)));
    click(&mut h, view.to_screen(p(305.0, 905.0)));
    assert_eq!(
        fills(&board(&h)).last().unwrap().net,
        None,
        "hole is not copper"
    );
    assert!(!h.state().messages.iter().any(|s| s.contains("touches")));
}

#[test]
fn l_flips_only_before_the_first_corner_and_tab_pauses_layer_selection() {
    let (mut h, dir) = harness("flip-tab");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start_fill(&mut h);
    h.hover_at(view.to_screen(p(800.0, 800.0)));
    h.run();
    key(&mut h, egui::Key::L);
    assert_eq!(
        h.state().project.as_ref().unwrap().layers[DOC].current,
        Some(tr_model::Layer::Copper(1))
    );
    click(&mut h, view.to_screen(p(800.0, 800.0)));
    key(&mut h, egui::Key::L);
    click(&mut h, view.to_screen(p(1000.0, 1000.0)));
    assert_eq!(fills(&board(&h))[0].layer, tr_model::Layer::Copper(1));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    click(&mut h, view.to_screen(p(1100.0, 1000.0)));
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::BoardFill(None))));
    // Fill has Layer only; select top using its placement Properties combo.
    h.query_all_by_label("Bottom Layer").last().unwrap().click();
    h.run();
    h.query_all_by_label("Top Layer").last().unwrap().click();
    h.run();
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, view.to_screen(p(1100.0, 950.0)));
    click(&mut h, view.to_screen(p(1200.0, 1050.0)));
    assert_eq!(fills(&board(&h))[1].layer, tr_model::Layer::Copper(0));
    key(&mut h, egui::Key::Escape);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        fills(&back).iter().map(|f| f.layer).collect::<Vec<_>>(),
        vec![tr_model::Layer::Copper(1), tr_model::Layer::Copper(0)]
    );
}

fn alt_move(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, alt: bool) {
    // The harness gives each queued event its own frame: move freely before pressing Alt at that point.
    h.hover_at(pos);
    h.run();
    h.event(egui::Event::ModifiersChanged(if alt {
        egui::Modifiers::ALT
    } else {
        egui::Modifiers::NONE
    }));
    h.run();
}

fn alt_click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::ALT,
        });
    }
    h.run();
}

#[test]
fn alt_locks_the_initial_axis_releases_and_resets_after_repeat_and_cancel() {
    let (mut h, _) = harness("axis");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start_fill(&mut h);
    click(&mut h, view.to_screen(p(800.0, 800.0)));
    alt_move(&mut h, view.to_screen(p(850.0, 850.0)), true);
    alt_move(&mut h, view.to_screen(p(950.0, 860.0)), true);
    alt_click(&mut h, view.to_screen(p(950.0, 860.0)));
    assert_eq!(
        fills(&board(&h)).len(),
        1,
        "Alt second click must place a nonzero rectangle; tool={:?}",
        h.state().tool.as_ref().map(|t| match t {
            tr_ui::Tool::BoardFill(c) => format!("Fill {c:?}"),
            _ => t.name().to_owned(),
        })
    );
    let first = fills(&board(&h))[0].clone();
    assert!(
        near(first.corner2, p(950.0, 850.0)),
        "horizontal: {:?}",
        first.corner2
    );
    // Repeat with Alt held: the new movement starts from the raw pointer, not the old locked Y.
    alt_move(&mut h, view.to_screen(p(1100.0, 800.0)), true);
    alt_click(&mut h, view.to_screen(p(1100.0, 800.0)));
    let Some(tr_ui::Tool::BoardFill(Some(anchor))) = h.state().tool.as_ref() else {
        panic!("repeat anchor");
    };
    assert!(
        near(*anchor, p(1100.0, 860.0)),
        "repeat resets the old horizontal axis: {anchor:?}"
    );
    alt_move(&mut h, view.to_screen(p(1150.0, 850.0)), false);
    alt_move(&mut h, view.to_screen(p(1150.0, 850.0)), true);
    alt_move(&mut h, view.to_screen(p(1160.0, 950.0)), true);
    alt_click(&mut h, view.to_screen(p(1160.0, 950.0)));
    assert!(
        near(fills(&board(&h))[1].corner2, p(1150.0, 950.0)),
        "vertical"
    );
    alt_move(&mut h, view.to_screen(p(1200.0, 800.0)), false);
    click(&mut h, view.to_screen(p(1200.0, 800.0)));
    alt_move(&mut h, view.to_screen(p(1250.0, 850.0)), true);
    alt_move(&mut h, view.to_screen(p(1350.0, 860.0)), true);
    alt_move(&mut h, view.to_screen(p(1360.0, 950.0)), false);
    click(&mut h, view.to_screen(p(1360.0, 950.0)));
    assert!(
        near(fills(&board(&h))[2].corner2, p(1360.0, 950.0)),
        "release restores both axes"
    );
    click(&mut h, view.to_screen(p(1100.0, 700.0)));
    alt_move(&mut h, view.to_screen(p(1150.0, 750.0)), true);
    alt_move(&mut h, view.to_screen(p(1250.0, 760.0)), true);
    key(&mut h, egui::Key::Escape);
    alt_move(&mut h, view.to_screen(p(1100.0, 700.0)), false);
    click(&mut h, view.to_screen(p(1100.0, 700.0)));
    click(&mut h, view.to_screen(p(1150.0, 800.0)));
    assert_eq!(fills(&board(&h)).len(), 4, "cancelled corner did not place");
    assert!(
        near(fills(&board(&h))[3].corner2, p(1150.0, 800.0)),
        "cancel clears axis"
    );
}

#[test]
fn plus_and_minus_cycle_visible_layers_during_fill_placement_and_zero_area_waits() {
    let (mut h, _) = harness("cycle");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    start_fill(&mut h);
    h.hover_at(view.to_screen(p(800.0, 800.0)));
    h.run();
    let first = h.state().project.as_ref().unwrap().layers[DOC].current;
    key(&mut h, egui::Key::Plus);
    assert_ne!(
        h.state().project.as_ref().unwrap().layers[DOC].current,
        first
    );
    key(&mut h, egui::Key::Minus);
    assert_eq!(
        h.state().project.as_ref().unwrap().layers[DOC].current,
        first
    );
    click(&mut h, view.to_screen(p(800.0, 800.0)));
    click(&mut h, view.to_screen(p(800.0, 1000.0)));
    assert!(fills(&board(&h)).is_empty(), "zero width does not commit");
    assert!(matches!(
        h.state().tool,
        Some(tr_ui::Tool::BoardFill(Some(_)))
    ));
    click(&mut h, view.to_screen(p(1000.0, 1000.0)));
    assert_eq!(fills(&board(&h)).len(), 1);
}
