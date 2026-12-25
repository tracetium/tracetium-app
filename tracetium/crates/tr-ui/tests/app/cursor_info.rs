//! QUEUE Q-495: Shift+H shows the data at the pointer on a board, View › Highlight Net Under Cursor brightens the net
//! there. Neither changes the selection or the nets highlighted by Ctrl + click, and both rest while something is
//! dragged, routed or chosen in a window.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_model::{Layer, NetId, ObjectId};
use tr_ui::cursor_info::{shown, Shown};
use tr_ui::{Tool, TracetiumApp};

const PCB: &str = "Demo.PcbDoc";
/// Bare board: the bottom pour only.
const AT: (f64, f64) = (1150.0, 700.0);
const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;

type Ui = Harness<'static, TracetiumApp>;

fn at(dx: f64, dy: f64) -> Point {
    Point::new(mil(AT.0 + dx), mil(AT.1 + dy))
}

/// The sample board with two tracks crossing at [`AT`]: the first net on top, 20 mil, the second on the bottom.
fn harness(tag: &str) -> (Ui, [ObjectId; 2], [NetId; 2]) {
    let dir = std::env::temp_dir().join(format!("tr-ui-cursorinfo-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(PCB);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let ed = h.state_mut().project.as_mut().unwrap();
    let ed = ed.board_editor(PCB).unwrap();
    let nets: Vec<NetId> = ed.board.nets().iter().map(|n| n.id).take(2).collect();
    let (top, bottom) = (Layer::Copper(0), Layer::Copper(1));
    let ids = ed.add_tracks(
        &[
            (top, at(-80.0, 0.0), at(80.0, 0.0), mil(20.0), Some(nets[0])),
            (
                bottom,
                at(0.0, -80.0),
                at(0.0, 80.0),
                mil(10.0),
                Some(nets[1]),
            ),
        ],
        "test",
    );
    h.run();
    (h, [ids[0].into(), ids[1].into()], [nets[0], nets[1]])
}

fn name(h: &Ui, net: NetId) -> String {
    let p = h.state().project.as_ref().unwrap();
    let board = p.boards[PCB].as_ref().unwrap().board();
    board.net_name(Some(net)).unwrap().to_string()
}

fn screen(h: &Ui, p: Point) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[PCB].to_screen(p)
}

fn hover(h: &mut Ui, p: Point) {
    let pos = screen(h, p);
    h.hover_at(pos);
    h.run();
}

fn button(h: &mut Ui, p: Point, pressed: bool, modifiers: egui::Modifiers) {
    let pos = screen(h, p);
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    });
    h.run();
}

fn click(h: &mut Ui, p: Point, m: egui::Modifiers) {
    hover(h, p);
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(m));
    button(h, p, true, m);
    button(h, p, false, m);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

fn shift_h(h: &mut Ui) {
    h.key_press_modifiers(SHIFT, egui::Key::H);
    h.run();
}

fn now(h: &Ui) -> Shown {
    shown(&h.ctx, PCB)
}

fn sel(h: &Ui) -> Vec<ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    p.board_selection.get(PCB).cloned().unwrap_or_default()
}

fn has(s: &Shown, row: &str) -> bool {
    s.rows.iter().any(|r| r == row)
}

#[test]
fn shift_h_shows_and_hides_the_data_at_the_pointer() {
    let (mut h, [top, _], [first, second]) = harness("panel");
    click(&mut h, at(-60.0, 0.0), egui::Modifiers::NONE);
    assert_eq!(sel(&h), [top]);
    assert_eq!(now(&h), Shown::default(), "off until it is asked for");
    shift_h(&mut h);
    let s = now(&h);
    assert!(s.rows[0].starts_with("X ") && s.rows[0].contains("  Y "));
    assert_eq!(s.rows[1], "dX 0.000 mm  dY 0.000 mm from the last click");
    assert!(s.rows[2].starts_with("Grid ") && s.rows[3].starts_with("Layer "));
    assert!(has(&s, &format!("Net {}", name(&h, first))), "{s:?}");
    assert!(has(&s, "Track width 0.508mm on Top Layer"), "{s:?}");
    // every row is on the screen, in the upper left corner of the canvas
    let corner = h.state().project.as_ref().unwrap().views[PCB].screen.min;
    for r in &s.rows {
        let area = egui::Rect::from_min_size(corner, egui::vec2(200.0, 200.0));
        let mut found = h.query_all_by_label(r);
        assert!(found.any(|n| area.contains(n.rect().min)), "{r}");
    }
    // it leaves the tool bar and the beta notice free
    let all = tr_ui::overlay::last(&h.ctx);
    assert!(all.iter().any(|o| o.name == "beta notice"), "{all:?}");
    assert!(all.iter().any(|o| o.name == "cursor information"));
    assert_eq!(tr_ui::overlay::problems(&all, 0.5), Vec::<String>::new());
    // 60 mil to the right and 60 up, on the 0.1 mm grid: the distance from the click, in the units of the board
    hover(&mut h, at(0.0, 60.0));
    let s = now(&h);
    assert!(s.rows[1].starts_with("dX 1.500 mm  dY 1.500 mm"), "{s:?}");
    assert!(has(&s, &format!("Net {}", name(&h, second))), "{s:?}");
    h.key_press(egui::Key::Q);
    h.run();
    hover(&mut h, at(0.0, 61.0));
    assert!(has(&now(&h), "Track width 10mil on Bottom Layer"));
    assert_eq!(sel(&h), [top], "the selection stays");
    // the panel takes no click: one on it reaches the board and is the new point to measure from
    let under = {
        let view = h.state().project.as_ref().unwrap().views[PCB];
        view.to_world(corner + egui::vec2(20.0, 20.0))
    };
    click(&mut h, under, egui::Modifiers::NONE);
    let s = now(&h);
    assert_eq!(s.rows[1], "dX 0.0 mil  dY 0.0 mil from the last click");
    shift_h(&mut h);
    assert!(now(&h).rows.is_empty());
    assert!(!h.state().board_defaults.cursor_info);
}

#[test]
fn a_component_and_a_pour_are_named_and_a_gap_has_no_net() {
    let (mut h, _, _) = harness("objects");
    h.state_mut().board_defaults.cursor_info = true;
    h.state_mut().board_defaults.hover_net = true;
    let (pad, part, net, gap) = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        let r1 = b.components().iter().find(|c| c.designator == "R1");
        let r1 = r1.unwrap();
        let pad = b.pads_of(r1.id).next().unwrap();
        // outside of every copper, on the board
        (
            (pad.position, pad.name.clone()),
            format!("Component R1 – {}", r1.comment),
            pad.net,
            Point::new(mil(1490.0), mil(20.0)),
        )
    };
    hover(&mut h, pad.0);
    let s = now(&h);
    assert!(has(&s, &part), "{s:?}");
    assert!(has(&s, &format!("Pad {}", pad.1)), "{s:?}");
    assert_eq!(s.net, net);
    hover(&mut h, gap);
    let s = now(&h);
    assert_eq!(s.net, None);
    assert!(has(&s, "Nothing under the pointer"), "{s:?}");
}

#[test]
fn the_net_under_the_pointer_follows_it_and_leaves_the_highlight_alone() {
    let (mut h, [top, _], [first, second]) = harness("net");
    click(&mut h, at(-60.0, 0.0), egui::Modifiers::NONE);
    h.state_mut().board_defaults.hover_net = true;
    hover(&mut h, at(-50.0, 0.0));
    assert_eq!(now(&h).net, Some(first));
    hover(&mut h, at(0.0, 50.0));
    assert_eq!(now(&h).net, Some(second));
    assert!(now(&h).rows.is_empty(), "the panel has a switch of its own");
    // the pointer leaves the canvas
    h.hover_at(egui::pos2(5.0, 795.0));
    h.run();
    assert_eq!(now(&h).net, None);
    // Ctrl + click keeps its net while the pointer goes over another one
    click(&mut h, at(-60.0, 0.0), egui::Modifiers::CTRL);
    hover(&mut h, at(0.0, 50.0));
    let lit = |h: &Ui| {
        let p = h.state().project.as_ref().unwrap();
        p.connections[PCB].highlight().clone()
    };
    assert_eq!(lit(&h), [first].into());
    assert_eq!(now(&h).net, None);
    assert_eq!(sel(&h), [top]);
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(lit(&h).is_empty());
    hover(&mut h, at(0.0, 51.0));
    assert_eq!(now(&h).net, Some(second));
}

#[test]
fn a_faded_pour_and_a_picture_of_the_board_have_no_bright_net() {
    let (mut h, _, _) = harness("faded");
    h.state_mut().board_defaults.hover_net = true;
    let (on, pour) = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        let g = b.polygons().iter().next().unwrap();
        (Point::new(mil(400.0), mil(400.0)), (g.id, g.net))
    };
    hover(&mut h, on);
    assert_eq!(now(&h).net, pour.1);
    h.state_mut().capture_canvas = true;
    h.run();
    assert_eq!(now(&h).net, None);
    h.state_mut().capture_canvas = false;
    h.run();
    assert_eq!(now(&h).net, pour.1);
    // the pour is dragged by its body
    click(&mut h, on, egui::Modifiers::NONE);
    assert_eq!(sel(&h), [pour.0.into()]);
    h.run_steps(150);
    button(&mut h, on, true, egui::Modifiers::NONE);
    for d in [10.0, 20.0, 40.0] {
        hover(&mut h, Point::new(on.x + mil(d), on.y));
    }
    let ghost = |h: &Ui| {
        let p = h.state().project.as_ref().unwrap();
        p.boards[PCB].as_ref().unwrap().ghost.clone()
    };
    assert_eq!(ghost(&h), [pour.0]);
    assert_eq!(now(&h).net, None);
    button(
        &mut h,
        Point::new(on.x + mil(40.0), on.y),
        false,
        egui::Modifiers::NONE,
    );
    h.run();
    assert_eq!(ghost(&h), []);
}

#[test]
fn nothing_changes_during_a_drag_or_behind_a_window() {
    let (mut h, [top, _], [first, second]) = harness("held");
    h.state_mut().board_defaults.hover_net = true;
    h.state_mut().board_defaults.cursor_info = true;
    click(&mut h, at(-60.0, 0.0), egui::Modifiers::NONE);
    let selected = sel(&h);
    assert_eq!(selected, [top]);
    // the first track dragged over the second one: the net stays the one before the press
    hover(&mut h, at(-60.0, 1.0));
    assert_eq!(now(&h).net, Some(first));
    let from = at(-60.0, 0.0);
    button(&mut h, from, true, egui::Modifiers::NONE);
    for x in [-40.0, -20.0, 0.0] {
        hover(&mut h, at(x, 60.0));
        assert_eq!(now(&h).net, Some(first));
    }
    h.key_press(egui::Key::Escape);
    h.run();
    button(&mut h, at(0.0, 60.0), false, egui::Modifiers::NONE);
    hover(&mut h, at(0.0, 65.0));
    assert_eq!(now(&h).net, Some(second));
    // a dialog in front
    h.state_mut().open_drc_dialog(PCB);
    h.run();
    hover(&mut h, at(-70.0, 0.0));
    assert_eq!(now(&h).net, Some(second), "frozen behind the dialog");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().drc_dialog.is_none());
    hover(&mut h, at(-71.0, 0.0));
    assert_eq!(now(&h).net, Some(first));
}

#[test]
fn a_routing_command_keeps_its_own_shift_h() {
    let (mut h, _, _) = harness("route");
    h.state_mut().tool = Some(Tool::BoardRoute);
    hover(&mut h, at(-50.0, 0.0));
    let hidden = h.state().board_defaults.route_hud_hidden;
    shift_h(&mut h);
    assert_eq!(h.state().board_defaults.route_hud_hidden, !hidden);
    assert!(!h.state().board_defaults.cursor_info);
}

#[test]
fn the_view_menu_has_both_switches_and_says_why_they_are_grey() {
    let (mut h, _, _) = harness("menu");
    let rows = ["Cursor Information  Shift+H", "Highlight Net Under Cursor"];
    for (k, row) in rows.into_iter().enumerate() {
        h.get_by_label("View").click();
        h.run();
        h.get_by_label(row).click();
        h.run();
        let d = &h.state().board_defaults;
        assert_eq!([d.cursor_info, d.hover_net], [true, k == 1]);
    }
    h.state_mut().open_document("Child.SchDoc");
    h.run();
    h.get_by_label("View").click();
    h.run();
    for row in rows {
        assert!(h.get_by_label(row).accesskit_node().is_disabled(), "{row}");
    }
}

/// WCAG contrast of two opaque colours.
fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
    let lum = |c: egui::Color32| {
        let c = egui::Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn the_panel_is_readable_in_the_dark_and_in_the_light_theme() {
    let (mut h, _, _) = harness("theme");
    h.state_mut().board_defaults.cursor_info = true;
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        tr_ui::theme::set(&h.ctx, theme);
        hover(&mut h, at(-50.0, 0.0));
        let v = h.ctx.global_style().visuals.clone();
        assert_eq!(v.dark_mode, theme == egui::Theme::Dark);
        assert_eq!(v.window_fill().a(), 255, "the board does not shine through");
        let c = contrast(v.text_color(), v.window_fill());
        assert!(c >= 4.5, "{theme:?}: contrast {c}");
        assert!(!now(&h).rows.is_empty());
    }
}
