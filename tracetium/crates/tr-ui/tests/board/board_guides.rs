//! QUEUE Q-075 (P-pcb-0324..0330) – the Q-071 grid leftovers on the sample board:
//! - Grid Manager › Add Polar Grid → Polar Grid Editor; "Set Origin in PCB View" / "Set Radial Step in PCB View" hide
//!   the editor, the clicks on the board give the values (the editor comes back), OK adds the grid (priority 1); the
//!   status bar over it shows "15° / 2mm"; Esc during a pick goes back to the editor unchanged;
//! - a component dragged onto the polar grid lands on it and turns to face its origin (one undo step);
//! - Place › Work Guides: clicks place guides through the snapped cursor (one undo step each), Esc ends; a guide pulls
//!   the cursor of a placement within 8 px where it crosses the grid (pad placed on the guide line);
//! - G during a placement opens the grid menu, the tool keeps running;
//! - Guide Manager lists the guides; Enabled off = no pull; the bin asks first, Yes deletes (one undo step);
//! - View › Grids › Toggle Visible Grid Kind: the global grid's fine level Lines ↔ Dots;
//! - the Cartesian editor's colour row: Reset to Default; File › Save writes polar grid + guides and they read back.
//! - QUEUE Q-110: the turn over a polar grid is shown while the drag runs; Tab pauses Place › Work Guides (kind,
//!   colour, Enabled in Properties); a guide is selected by a click on it, dragged across on the grid (one undo step
//!   "Move Guide", Esc puts it back) and deleted with Delete (asks first).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_model::{GridDraw, GuideKind};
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
        "tr-ui-guides-{tag}-{}-{:?}",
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
    (h, prj)
}

fn hover(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run();
}

fn press(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    hover(h, pos);
    press(h, pos, true);
    press(h, pos, false);
    h.run();
}

fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new().label_contains(t))
        .next()
        .is_some()
}

fn view(h: &Harness<'static, TracetiumApp>) -> tr_render::View {
    *h.state().project.as_ref().unwrap().views.get(DOC).unwrap()
}

fn tool(h: &Harness<'static, TracetiumApp>) -> Option<&'static str> {
    h.state().tool.as_ref().map(|t| t.name())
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

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    view(h).to_screen(Point::new(mm(x), mm(y)))
}

fn clickw(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let p = at(h, x, y);
    click(h, p);
}

fn hoverw(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let p = at(h, x, y);
    hover(h, p);
}

fn near(a: Point, b: Point, tol: i64) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol
}

#[test]
fn polar_grid_picked_in_the_view_turns_a_dropped_component() {
    let (mut h, prj) = harness("polar");
    h.get_by_label("Add Polar Grid").click();
    h.run();
    h.run();
    h.get_by_label("Polar Grid Editor");
    // Set Origin in PCB View: the editor steps aside, one click on the board gives the origin
    h.get_by_label("Set Origin in PCB View").click();
    h.run();
    h.run();
    assert_eq!(tool(&h), Some("Pick in PCB View"));
    assert!(
        !has_text(&h, "Polar Grid Editor"),
        "the editor stepped aside"
    );
    clickw(&mut h, 30.0, 15.0);
    h.run();
    assert_eq!(tool(&h), None);
    h.get_by_label("Polar Grid Editor");
    let o = h.state().grid_editor.as_ref().unwrap().grid.origin;
    assert!(near(o, Point::new(mm(30.0), mm(15.0)), 300), "{o:?}");
    // Esc during a pick: back to the editor, nothing changed
    h.get_by_label("Set Radial Step in PCB View").click();
    h.run();
    clickw(&mut h, 30.0, 15.0);
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    h.get_by_label("Polar Grid Editor");
    let e = h.state().grid_editor.as_ref().unwrap();
    assert!(e.pick.is_none() && e.picked.is_empty());
    assert_eq!(e.grid.polar.as_ref().unwrap().radial_step, mm(1.0));
    // Set Radial Step in PCB View: two points 2 mm apart
    h.get_by_label("Set Radial Step in PCB View").click();
    h.run();
    clickw(&mut h, 30.0, 15.0);
    assert_eq!(
        h.state().grid_editor.as_ref().unwrap().picked.len(),
        1,
        "first point kept"
    );
    clickw(&mut h, 32.0, 15.0);
    h.run();
    let rs = h
        .state()
        .grid_editor
        .as_ref()
        .unwrap()
        .grid
        .polar
        .as_ref()
        .unwrap()
        .radial_step;
    assert!((rs - mm(2.0)).abs() <= 300, "{rs}");
    h.get_by_label("OK").click();
    h.run();
    h.run();
    let b = board(&h);
    let g = b.grids().last().unwrap().clone();
    assert_eq!((g.name.as_str(), g.priority), ("New Polar Grid", 1));
    assert!(g.polar.is_some());
    assert!(has_text(&h, "New Polar Grid"), "Grid Manager lists it");
    // the status bar over the polar grid
    hoverw(&mut h, 33.0, 16.0);
    h.get_by_label("Grid 15° / 2mm");
    // drag R1 (pad 1 at 570,600 mil) onto the polar grid: it lands on it and faces the origin, one undo step
    let d0 = depth(&mut h);
    let from = view(&h).to_screen(Point::new(mil(570.0), mil(600.0)));
    let to = at(&h, 22.2, 21.9);
    hover(&mut h, from);
    h.run_steps(150);
    press(&mut h, from, true);
    h.step();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    // Q-110: before the release the turn is shown – the status bar names it (the box is drawn turned)
    h.run();
    assert!(
        has_text(&h, "Polar grid: R1 turns to"),
        "live turn shown while dragging"
    );
    assert_eq!(depth(&mut h), d0, "nothing stored before the release");
    press(&mut h, to, false);
    h.run();
    assert!(
        !has_text(&h, "Polar grid: R1 turns to"),
        "hint gone after the drop"
    );
    assert_eq!(depth(&mut h), d0 + 1, "move + turn = one step");
    let b = board(&h);
    let r1 = b
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap();
    let want = tr_model::grid::polar_rotation_at(&b.grids_or_default(), r1.position).unwrap();
    // on 0.001° (the record's text holds it exactly)
    assert!(
        (r1.rotation - want).abs() < 1e-3,
        "{} vs {want}",
        r1.rotation
    );
    assert!(r1.rotation > 90.0 && r1.rotation < 180.0, "{}", r1.rotation);
    // save and read back
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    // the file holds the polar part exactly; a polar grid stores no Cartesian step (N-055), so the comparison is
    // with the form the file can hold
    assert_eq!(
        back.grids(),
        tr_io_refeda::pcbgrid::stored_grids(b.grids()).as_slice(),
        "{:?}",
        h.state().messages
    );
    assert_eq!(back.grids()[1].polar, b.grids()[1].polar);
}

#[test]
fn work_guides_pull_the_cursor_and_the_guide_manager_edits_them() {
    let (mut h, prj) = harness("guides");
    // Place › Work Guides › horizontal: a click at (2, 7.3) mm on the 0.1 mm grid
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Work Guides ⏵").click();
    h.run();
    h.get_by_label("Place Horizontal Linear Guide").click();
    h.run();
    assert_eq!(tool(&h), Some("Work Guide"));
    let d0 = depth(&mut h);
    clickw(&mut h, 2.0, 7.3);
    assert_eq!(depth(&mut h), d0 + 1);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(tool(&h), None);
    let gd = board(&h).guides().to_vec();
    assert_eq!(gd.len(), 1);
    assert_eq!(gd[0].kind, GuideKind::Horizontal);
    assert!((gd[0].at.y - mm(7.3)).abs() <= 300, "{:?}", gd[0]);
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Place Guide: guide 1 Horizontal at")));
    // a point guide too
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Work Guides ⏵").click();
    h.run();
    h.get_by_label("Place Point Guide").click();
    h.run();
    clickw(&mut h, 3.0, 26.0);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(board(&h).guides().len(), 2);
    // grid 1 mm (G menu), then Place › Pad near the guide: the pad sits on the guide line where it crosses the grid
    hoverw(&mut h, 10.0, 10.0);
    h.key_press(egui::Key::G);
    h.run();
    h.run();
    h.get_by_label("1 mm").click();
    h.run();
    h.run();
    assert_eq!(board(&h).grids()[0].step_x, mm(1.0));
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Pad  P, P").click();
    h.run();
    assert_eq!(tool(&h), Some("Pad"));
    let pads0 = board(&h).pads().len();
    clickw(&mut h, 12.2, 7.36);
    let b = board(&h);
    assert_eq!(b.pads().len(), pads0 + 1);
    let want = Point::new(mm(12.0), gd[0].at.y);
    assert!(
        b.pads().iter().any(|p| near(p.position, want, 300)),
        "a pad on the guide at {want:?}"
    );
    // G while the pad tool runs: the grid menu opens, the tool stays
    hoverw(&mut h, 15.0, 5.0);
    h.key_press(egui::Key::G);
    h.run();
    h.run();
    h.get_by_label("Snap Grid X");
    assert_eq!(tool(&h), Some("Pad"));
    h.get_by_label("0.5 mm").click();
    h.run();
    h.run();
    assert_eq!(board(&h).grids()[0].step_x, mm(0.5));
    assert_eq!(tool(&h), Some("Pad"), "the placement keeps running");
    h.key_press(egui::Key::Escape);
    h.run();
    // Guide Manager (Properties, nothing selected): both guides; Enabled off → no pull
    h.get_by_label("GUIDE MANAGER");
    h.get_by_label("Horizontal");
    h.get_by_label("Point");
    let mut g0 = board(&h).guides()[0].clone();
    g0.enabled = false;
    h.state_mut()
        .guide_cmd(DOC, tr_ui::grids::GuideCmd::Set(0, g0));
    h.run();
    assert!(!board(&h).guides()[0].enabled);
    assert_eq!(
        board(&h).snap_guided(Point::new(mm(12.2), mm(7.36)), false, mm(0.5)),
        board(&h).snap(Point::new(mm(12.2), mm(7.36)), false),
        "a disabled guide does not pull"
    );
    // the bin of the point guide asks first; Yes deletes it (one undo step), Undo brings it back
    let bins: Vec<_> = h.get_all_by_label("Delete…").collect();
    assert_eq!(bins.len(), 2);
    // the Properties panel scrolls: bring the row into view, then click it
    bins[1].scroll_to_me();
    h.run();
    h.run();
    let bins: Vec<_> = h.get_all_by_label("Delete…").collect();
    bins[1].click();
    h.run();
    h.run();
    h.get_by_label("Delete snap guide 2?");
    let d1 = depth(&mut h);
    h.get_by_label("Yes").click();
    h.run();
    assert_eq!(board(&h).guides().len(), 1);
    assert_eq!(depth(&mut h), d1 + 1);
    // View › Grids › Toggle Visible Grid Kind
    let k0 = board(&h).grids()[0].fine;
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("Grids ⏵").click();
    h.run();
    h.get_by_label("Toggle Visible Grid Kind").click();
    h.run();
    let k1 = board(&h).grids()[0].fine;
    assert_ne!(k0, k1);
    assert!(matches!(k1, GridDraw::Lines | GridDraw::Dots));
    // save: guides + grids read back
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    h.run();
    let b = board(&h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    assert_eq!(back.guides(), b.guides(), "{:?}", h.state().messages);
    assert_eq!(back.grids(), b.grids());
}

#[test]
fn guides_paused_by_tab_selected_dragged_and_deleted_on_the_canvas() {
    let (mut h, _prj) = harness("canvas");
    // 1 mm global grid so the expected points are plain
    hoverw(&mut h, 10.0, 10.0);
    h.key_press(egui::Key::G);
    h.run();
    h.run();
    h.get_by_label("1 mm").click();
    h.run();
    h.run();
    // Place › Work Guides › horizontal, then Tab: paused – Properties shows the guide being placed, clicks place none
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Work Guides ⏵").click();
    h.run();
    h.get_by_label("Place Horizontal Linear Guide").click();
    h.run();
    assert_eq!(tool(&h), Some("Work Guide"));
    hoverw(&mut h, 20.0, 1.0);
    h.key_press(egui::Key::Tab);
    h.run();
    h.run();
    assert!(h.state().placement_paused, "Tab pauses the placement");
    h.get_by_label("Work Guide");
    h.get_by_label("PLACEMENT · PAUSED (Tab resumes)");
    let d0 = depth(&mut h);
    clickw(&mut h, 20.0, 1.0);
    assert_eq!(depth(&mut h), d0, "paused: the click places nothing");
    // the kind: vertical; the colour (as the swatch would set it)
    h.get_by_label("Vertical").click();
    h.run();
    h.state_mut().board_defaults.guide_color = Some(0x0000ff);
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    assert_eq!(tool(&h), Some("Work Guide"));
    clickw(&mut h, 20.0, 1.0);
    assert_eq!(depth(&mut h), d0 + 1);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(tool(&h), None);
    let g = board(&h).guides()[0].clone();
    assert_eq!(g.kind, GuideKind::Vertical);
    assert_eq!(g.color, 0x0000ff);
    assert!(g.enabled);
    assert!((g.at.x - mm(20.0)).abs() <= 300, "{g:?}");
    // a click on the line (near the lower board edge, nothing else there) selects it
    clickw(&mut h, 20.1, 1.5);
    h.run();
    h.get_by_label("Selected: guide 1 (Vertical)");
    // a press-drag on it moves it across onto the grid: one undo step
    let d1 = depth(&mut h);
    let from = at(&h, 20.0, 1.5);
    let to = at(&h, 25.3, 2.5);
    hover(&mut h, from);
    press(&mut h, from, true);
    h.step();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    h.run();
    assert_eq!(depth(&mut h), d1, "nothing stored while dragging");
    press(&mut h, to, false);
    h.run();
    assert_eq!(depth(&mut h), d1 + 1, "one undo step");
    let g = board(&h).guides()[0].clone();
    let want = tr_model::grid::snap_point(
        &board(&h).grids_or_default(),
        Point::new(mm(25.0), mm(1.0)),
        false,
    );
    assert!((g.at.x - want.x).abs() <= 300, "{g:?} vs {want:?}");
    assert!((g.at.x - mm(25.0)).abs() <= 300, "{g:?}");
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Move Guide: guide 1 Vertical at")));
    // Esc during the drag puts it back (nothing stored)
    let from = at(&h, 25.0, 1.5);
    let to = at(&h, 30.0, 1.5);
    hover(&mut h, from);
    press(&mut h, from, true);
    h.step();
    for k in 1..=5 {
        let t = k as f32 / 5.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    h.key_press(egui::Key::Escape);
    h.run();
    press(&mut h, to, false);
    h.run();
    assert_eq!(depth(&mut h), d1 + 1, "Esc: nothing stored");
    assert_eq!(board(&h).guides()[0].at, g.at);
    // Delete with the guide selected asks first; Yes deletes it
    clickw(&mut h, 25.0, 1.5);
    h.get_by_label("Selected: guide 1 (Vertical)");
    hoverw(&mut h, 25.0, 1.5);
    h.key_press(egui::Key::Delete);
    h.run();
    h.run();
    h.get_by_label("Delete snap guide 1?");
    h.get_by_label("Yes").click();
    h.run();
    h.run();
    assert!(board(&h).guides().is_empty());
    assert!(!has_text(&h, "Selected: guide"));
    // a click beside any guide clears nothing that is not there – and a click away deselects a guide
    clickw(&mut h, 20.0, 1.0);
    assert!(!has_text(&h, "Selected: guide"));
}

/// Retype the field showing `old` in the row labelled `label` (the text input nearest to that label).
pub(crate) fn retype(h: &mut Harness<'static, TracetiumApp>, label: &str, old: &str, new: &str) {
    use egui::accesskit::Role;
    use egui_kittest::kittest::By;
    let at = h.get_by_label(label).rect().center();
    h.query_all(By::new().role(Role::TextInput))
        .filter(|n| n.value().as_deref() == Some(old))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| (n.rect().center().y - at.y).abs();
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(By::new().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn drag(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    hover(h, from);
    press(h, from, true);
    h.step();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    h.run();
    press(h, to, false);
    h.run();
    h.run();
}

fn dragw(h: &mut Harness<'static, TracetiumApp>, a: (f64, f64), b: (f64, f64)) {
    let (from, to) = (at(h, a.0, a.1), at(h, b.0, b.1));
    drag(h, from, to);
}

fn paint(h: &Harness<'static, TracetiumApp>) -> tr_ui::grids::GridPaint {
    tr_ui::grids::grid_paint(&h.ctx, DOC).unwrap_or_default()
}

fn place_guide(h: &mut Harness<'static, TracetiumApp>, item: &str, x: f64, y: f64) {
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Work Guides ⏵").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
    clickw(h, x, y);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(tool(h), None);
}

/// QUEUE Q-128: hover highlight + status bar name, Shift+click adds a guide, Ctrl+arrow moves the selected guides
/// (one undo step each, a vertical guide only sideways), area selection (inside: point guides; touching: also the
/// lines crossing the frame), a double-click opens Properties › Snap Guide where Guide X / Kind / Enabled are edited
/// for one or several guides (one undo step each), Delete of two guides asks once; saved and read back.
#[test]
fn q128_guides_hover_multi_select_nudge_area_and_properties() {
    let (mut h, prj) = harness("q128");
    hoverw(&mut h, 10.0, 10.0);
    h.key_press(egui::Key::G);
    h.run();
    h.run();
    h.get_by_label("1 mm").click();
    h.run();
    h.run();
    place_guide(&mut h, "Place Vertical Linear Guide", 8.0, 1.0);
    place_guide(&mut h, "Place Point Guide", 3.0, 26.0);
    let g = board(&h).guides().to_vec();
    assert_eq!(g.len(), 2, "{g:?}");
    assert!(near(g[0].at, Point::new(mm(8.0), mm(1.0)), 300), "{g:?}");
    // hover: the guide is highlighted and named in the status bar
    hoverw(&mut h, 8.05, 1.5);
    assert_eq!(paint(&h).hovered, Some(0));
    assert!(has_text(&h, "Snap guide 1 (Vertical): click selects"));
    hoverw(&mut h, 20.0, 1.0);
    assert_eq!(paint(&h).hovered, None);
    assert!(!has_text(&h, "Snap guide 1 (Vertical)"));
    // click selects guide 1, Shift+click adds the point guide
    clickw(&mut h, 8.05, 1.5);
    h.get_by_label("Selected: guide 1 (Vertical)");
    let p = at(&h, 3.0, 26.0);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    hover(&mut h, p);
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    h.get_by_label("Selected: 2 guides");
    assert_eq!(paint(&h).selected, vec![0, 1]);
    // Ctrl+Right twice: both move 2 mm right, one undo step per press
    let d0 = depth(&mut h);
    for _ in 0..2 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::ArrowRight);
        h.run();
    }
    assert_eq!(depth(&mut h), d0 + 2);
    let g = board(&h).guides().to_vec();
    assert!(near(g[0].at, Point::new(mm(10.0), mm(1.0)), 300), "{g:?}");
    assert!(near(g[1].at, Point::new(mm(5.0), mm(26.0)), 300), "{g:?}");
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m == "Move Guide: 2 guides by (1mm, 0mm)"));
    // Ctrl+Up: only the point guide moves (a vertical guide does not move up / down)
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::ArrowUp);
    h.run();
    let g = board(&h).guides().to_vec();
    assert_eq!(depth(&mut h), d0 + 3);
    assert!(near(g[1].at, Point::new(mm(5.0), mm(27.0)), 300), "{g:?}");
    assert!(near(g[0].at, Point::new(mm(10.0), mm(1.0)), 300), "{g:?}");
    // a click on empty board deselects the guides
    clickw(&mut h, 20.0, 1.0);
    assert!(paint(&h).selected.is_empty());
    assert!(!has_text(&h, "Selected: 2 guides"));
    // area left→right (inside): the point guide only
    dragw(&mut h, (1.0, 29.5), (7.0, 25.0));
    assert_eq!(paint(&h).selected, vec![1], "{:?}", h.state().messages);
    h.get_by_label("Selected: guide 2 (Point)");
    // area right→left (touching): the vertical line crossing it
    dragw(&mut h, (12.0, 3.0), (9.0, 0.5));
    assert_eq!(paint(&h).selected, vec![0]);
    // double-click on guide 1: Properties › Snap Guide; Guide X typed = one undo step
    let p = at(&h, 10.05, 1.5);
    hover(&mut h, p);
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();
    h.get_by_label("SNAP GUIDE");
    h.get_by_label("Selected: guide 1 (Vertical)");
    let d1 = depth(&mut h);
    retype(&mut h, "Guide X", "10mm", "15");
    assert_eq!(depth(&mut h), d1 + 1);
    let g = board(&h).guides().to_vec();
    assert!(near(g[0].at, Point::new(mm(15.0), mm(1.0)), 300), "{g:?}");
    // both selected (touching frame over the two): Enabled off for both = one undo step; mixed X shows "*"
    dragw(&mut h, (16.0, 28.0), (4.0, 26.5));
    assert_eq!(paint(&h).selected, vec![0, 1]);
    h.get_by_label("Selected: 2 guides");
    assert!(h
        .query_all(egui_kittest::kittest::By::new().role(egui::accesskit::Role::TextInput))
        .any(|n| n.value().as_deref() == Some("*")));
    let d2 = depth(&mut h);
    // the colour swatch of Properties › Snap Guide hands this command for the selection
    let cmd = tr_ui::grids::GuideCmd::SetMany(
        board(&h)
            .guides()
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, mut g)| {
                g.color = 0x00ff00;
                (i, g)
            })
            .collect(),
    );
    h.state_mut().guide_cmd(DOC, cmd);
    h.run();
    assert_eq!(depth(&mut h), d2 + 1, "both colours in one step");
    assert!(board(&h).guides().iter().all(|g| g.color == 0x00ff00));
    // Delete with both selected asks once, No keeps them
    hoverw(&mut h, 20.0, 15.0);
    h.key_press(egui::Key::Delete);
    h.run();
    h.run();
    h.get_by_label("Delete 2 snap guides?");
    h.get_by_label("No").click();
    h.run();
    assert_eq!(board(&h).guides().len(), 2);
    // save and read back
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    h.run();
    let b = board(&h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    assert_eq!(back.guides(), b.guides(), "{:?}", h.state().messages);
}

/// QUEUE Q-128: Lines of a local grid give way to a local grid of higher priority (paint report), and change sides
/// when the priority is changed in the Grid Manager.
#[test]
fn q128_local_grid_lines_yield_to_higher_priority() {
    let (mut h, _prj) = harness("q128grid");
    hoverw(&mut h, 10.0, 10.0);
    // grid A: Lines
    h.get_by_label("Add Cartesian Grid").click();
    h.run();
    h.run();
    h.get_by_label("Cartesian Grid Editor");
    h.query_all(egui_kittest::kittest::By::new().role(egui::accesskit::Role::ComboBox))
        .find(|n| n.value().as_deref() == Some("Dots"))
        .expect("the Fine combo")
        .click();
    h.run();
    h.get_by_label("Lines").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run();
    // grid B: Dots, same place; a new grid comes in at priority 1 above the others – A's lines give way to it
    h.get_by_label("Add Cartesian Grid").click();
    h.run();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run();
    hoverw(&mut h, 10.0, 10.0);
    let g = board(&h).grids_or_default();
    assert_eq!(g.len(), 3);
    assert_eq!(g[1].fine, GridDraw::Lines);
    assert!(
        g[2].priority < g[1].priority,
        "{:?}",
        (g[1].priority, g[2].priority)
    );
    let y = paint(&h).yielded;
    assert!(y.get(1).is_some_and(|n| *n > 0), "A gives way: {y:?}");
    assert_eq!(y.get(2), Some(&0), "B is on top: {y:?}");
    // B down in the Grid Manager: A's lines are drawn whole, B's dots give way
    h.get_by_label("New Cartesian Grid 2").click();
    h.run();
    h.get_by_label("Down").click();
    h.run();
    h.run();
    hoverw(&mut h, 10.0, 10.0);
    let y = paint(&h).yielded;
    assert_eq!(y.get(1), Some(&0), "A wins: {y:?}");
    assert!(y.get(2).is_some_and(|n| *n > 0), "B gives way: {y:?}");
}
