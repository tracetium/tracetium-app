//! QUEUE Q-071 (P-pcb-0034, P-pcb-0479) – board snap grids and Place › Pad on a board:
//! - the status bar shows the grid under the cursor (the sample has no grid records: metric 0.100 mm);
//! - G over the board opens the grid menu; 0.5 mm sets the Global Board Snap Grid (one undo step, saved);
//! - Ctrl+Shift+G opens Snap Grid, a typed "25mil" sets the step and the board units;
//! - Properties with nothing selected: Grid Manager › Add Cartesian Grid → Cartesian Grid Editor → OK adds a local
//!   grid (priority 1) that wins inside its area; Delete asks first;
//! - Place › Pad (menu) on the board: clicks place free round pads on the grid, the pad dropped on GND copper adopts
//!   GND, the next one counts up; Esc ends; Alt keeps the axis; File › Save writes the pads and the grid.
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

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-grids-{tag}-{}-{:?}",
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
    (h, dir)
}

fn hover(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run();
}

fn click_mods(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, modifiers: egui::Modifiers) {
    hover(h, pos);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    click_mods(h, pos, egui::Modifiers::NONE);
}

fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new().label_contains(t))
        .next()
        .is_some()
}

fn view(h: &Harness<'static, TracetiumApp>) -> tr_render::View {
    *h.state().project.as_ref().unwrap().views.get(DOC).unwrap()
}

#[test]
fn g_menu_snap_dialog_and_status_bar() {
    let (mut h, _dir) = harness("gmenu");
    let v = view(&h);
    hover(&mut h, v.to_screen(Point::new(mm(10.0), mm(10.0))));
    h.get_by_label("Grid 0.100mm");
    // G: the grid menu at the pointer, 0.5 mm
    h.key_press(egui::Key::G);
    h.run();
    h.run();
    h.get_by_label("Snap Grid");
    h.get_by_label("0.5 mm").click();
    h.run();
    h.run();
    let g = board(&h).grids()[0].clone();
    assert_eq!((g.step_x, g.step_y, g.metric), (mm(0.5), mm(0.5), true));
    assert_eq!(g.priority, 50);
    assert!(!has_text(&h, "Snap Grid X"), "the menu closed");
    hover(&mut h, v.to_screen(Point::new(mm(11.0), mm(10.0))));
    h.get_by_label("Grid 0.500mm");
    // one undo step
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert!(
        board(&h).grids().is_empty(),
        "Undo gives the board without grid records back"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(board(&h).grids()[0].step_x, mm(0.5));
    // Ctrl+Shift+G: Snap Grid dialog, "25mil" + Enter
    hover(&mut h, v.to_screen(Point::new(mm(10.0), mm(10.0))));
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::G,
    );
    h.run();
    h.run();
    h.get_by_label("Global snap grid step (a unit typed – mm / mil – also sets the board units):");
    let f = h.get_by_role(egui::accesskit::Role::TextInput);
    f.click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("25mil".into()));
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run();
    let g = board(&h).grids()[0].clone();
    assert_eq!((g.step_x, g.metric), (mil(25.0), false));
    assert!(
        tr_ui::board_units_mil(&h.ctx),
        "a typed unit sets the board units"
    );
    hover(&mut h, v.to_screen(Point::new(mm(12.0), mm(10.0))));
    h.get_by_label("Grid 25mil");
    h.get_by_label("Units mil");
}

#[test]
fn grid_manager_adds_edits_and_deletes_a_local_grid() {
    let (mut h, _dir) = harness("manager");
    // Properties with nothing selected shows the Grid Manager
    h.get_by_label("GRID MANAGER");
    h.get_by_label("Global Board Snap Grid");
    h.get_by_label("Add Cartesian Grid").click();
    h.run();
    h.get_by_label("Cartesian Grid Editor");
    h.get_by_label("OK").click();
    h.run();
    h.run();
    let g = board(&h).grids().to_vec();
    assert_eq!(g.len(), 2, "global + the new local grid");
    assert_eq!(g[1].name, "New Cartesian Grid");
    assert_eq!(g[1].priority, 1);
    assert_eq!(
        g[1].step_x,
        mm(1.0),
        "a metric board gets a 1 mm local grid"
    );
    // inside its area (board origin ± 1000 mil) it wins over the global grid, outside the global one applies
    let b = board(&h);
    let o = b.origin();
    assert_eq!(
        b.grid_at(Point::new(o.x + mm(3.0), o.y + mm(3.0)), false)
            .name,
        "New Cartesian Grid"
    );
    assert_eq!(
        b.grid_at(Point::new(o.x + mm(300.0), o.y), false).priority,
        50
    );
    // Delete asks first; No keeps it, Yes deletes
    h.get_by_label("New Cartesian Grid").click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    h.get_by_label("Delete the grid \"New Cartesian Grid\"?");
    h.get_by_label("No").click();
    h.run();
    assert_eq!(board(&h).grids().len(), 2);
    h.get_by_label("Delete").click();
    h.run();
    h.get_by_label("Yes").click();
    h.run();
    assert_eq!(board(&h).grids().len(), 1);
}

#[test]
fn place_pad_on_the_board_adopts_the_net_and_saves() {
    let (mut h, dir) = harness("pad");
    // zoomed out so the free space left of the board is on the canvas
    {
        let v = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .views
            .get_mut(DOC)
            .unwrap();
        v.fit(
            tr_model::units::Rect::new(
                Point::new(mm(-20.0), mm(-10.0)),
                Point::new(mm(60.0), mm(40.0)),
            ),
            0.03,
        );
    }
    h.run();
    let v = view(&h);
    let n0 = board(&h).pads().len();
    // the sample's free through-hole pad "1" is on GND
    let gnd_pad = board(&h)
        .pads()
        .iter()
        .find(|p| p.component.is_none() && p.name == "1")
        .cloned()
        .unwrap();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Pad  P, P").click();
    h.run();
    assert_eq!(h.state().tool.as_ref().map(|t| t.name()), Some("Pad"));
    // free space left of the board (no copper; on the 0.1 mm grid) and on the GND pad
    let free = Point::new(mm(-5.03), mm(25.07));
    click(&mut h, v.to_screen(free));
    click(&mut h, v.to_screen(gnd_pad.position));
    let b = board(&h);
    let new: Vec<tr_model::Pad> = b
        .pads()
        .iter()
        .filter(|p| {
            p.component.is_none() && !["1", "P1", "N1", "P2", "N2"].contains(&p.name.as_str())
        })
        .cloned()
        .collect();
    assert_eq!(
        new.len(),
        2,
        "{:?}",
        new.iter().map(|p| &p.name).collect::<Vec<_>>()
    );
    assert_eq!(new[0].position, b.snap(free, false), "on the grid");
    assert!(
        (new[0].position.x - mm(-5.0)).abs() < 300 && (new[0].position.y - mm(25.1)).abs() < 300
    );
    assert_eq!(new[0].net, None);
    assert_eq!(b.net_name(new[1].net), Some("GND"), "dropped on GND copper");
    assert_eq!(new[1].position, gnd_pad.position);
    // designators count up from the free pads
    assert_eq!(new[0].name, "2");
    assert_eq!(new[1].name, "3");
    assert!(matches!(new[0].stack, tr_model::PadStack::Through { .. }));
    assert_eq!(new[0].hole.as_ref().map(|x| x.diameter), Some(mil(30.0)));
    // Esc ends the tool
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none());
    // a 0.5 mm grid too, then save: pads + grid read back
    hover(&mut h, v.to_screen(Point::new(mm(10.0), mm(10.0))));
    h.key_press(egui::Key::G);
    h.run();
    h.run();
    h.get_by_label("0.5 mm").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    h.run();
    let bytes = std::fs::read(dir.join(DOC)).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", &bytes).unwrap();
    assert_eq!(back.pads().len(), n0 + 2);
    assert_eq!(back.grids()[0].step_x, mm(0.5));
    let q = back
        .pads()
        .iter()
        .find(|p| p.name == "3" && p.component.is_none())
        .unwrap();
    assert_eq!(back.net_name(q.net), Some("GND"));
}

#[test]
fn alt_keeps_the_axis_while_placing() {
    let (mut h, _dir) = harness("alt");
    let v = view(&h);
    h.state_mut().tool = Some(tr_ui::Tool::BoardPad);
    h.run();
    let a0 = Point::new(mm(8.0), mm(22.0));
    let alt = egui::Modifiers::ALT;
    // Alt held from a0, the pointer moves mostly right, then up: the pad stays on y = 22 mm
    for p in [
        a0,
        Point::new(mm(9.0), mm(22.2)),
        Point::new(mm(12.0), mm(24.0)),
    ] {
        h.event(egui::Event::PointerMoved(v.to_screen(p)));
        h.event(egui::Event::ModifiersChanged(alt));
        h.run();
    }
    let pos = v.to_screen(Point::new(mm(12.0), mm(24.0)));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: alt,
        });
        h.event(egui::Event::ModifiersChanged(alt));
    }
    h.run();
    let b = board(&h);
    let p = b
        .pads()
        .iter()
        .filter(|p| p.component.is_none())
        .max_by_key(|p| tr_model::ObjectId::from(p.id).0)
        .unwrap();
    let want = b.snap(Point::new(mm(12.0), mm(22.0)), false);
    assert_eq!(p.position, want, "Alt kept the horizontal axis");
}
