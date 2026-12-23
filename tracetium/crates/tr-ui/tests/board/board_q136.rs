//! Q-136 (Q-128 leftovers, UX baseline for the snap guide kind) – OUR behaviour, the reference documents none of it:
//! - Ctrl+A selects the snap guides with the objects; guides count as Selection Filter "Other" (like dimensions): with
//!   "Other" off neither Ctrl+A nor a click picks a guide;
//! - Ctrl+C with only guides selected copies them, Ctrl+V pastes them at the pointer (the first copied guide's point
//!   on it) – ONE undo step "Paste Guides", the copies become the selection; Ctrl+R (Duplicate) puts copies 1 mm
//!   right / 1 mm down – ONE undo step "Duplicate Guides"; Ctrl+X copies and removes them ("Cut Guides"); a copy of
//!   objects empties the guide clipboard;
//! - Space while placing a guide turns its kind by 90° (horizontal ↔ vertical, +45° ↔ −45°), X / Y mirror it.
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_model::{GuideKind, SnapGuide};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-q136-{tag}-{}-{:?}",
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
    h.run_steps(6);
    h
}

fn view(h: &Harness<'static, TracetiumApp>) -> tr_render::View {
    *h.state().project.as_ref().unwrap().views.get(DOC).unwrap()
}

fn hover(h: &mut Harness<'static, TracetiumApp>, q: Point) {
    let pos = view(h).to_screen(q);
    h.hover_at(pos);
    h.run_steps(6);
}

fn click(h: &mut Harness<'static, TracetiumApp>, q: Point) {
    let pos = view(h).to_screen(q);
    h.hover_at(pos);
    h.run_steps(6);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_steps(6);
}

fn cmd(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, k);
    h.run_steps(6);
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run_steps(6);
}

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_label()
        .unwrap_or("")
        .to_string()
}

fn gsel(h: &Harness<'static, TracetiumApp>) -> Vec<usize> {
    tr_ui::grids::guide_selection(&h.ctx, DOC)
}

/// Two guides at known places: a point guide and a vertical one.
fn two_guides(h: &mut Harness<'static, TracetiumApp>) -> (Point, Point) {
    let o = board(h).outline().bbox().min;
    let (a, b) = (
        Point::new(o.x + mm(5.0), o.y + mm(5.0)),
        Point::new(o.x + mm(35.0), o.y + mm(15.0)),
    );
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .edit_with("Guides", move |bb| {
            bb.set_guides(vec![
                SnapGuide::new(GuideKind::Point, a),
                SnapGuide::new(GuideKind::Vertical, b),
            ]);
        });
    h.run_steps(6);
    (a, b)
}

#[test]
fn ctrl_a_and_the_selection_filter_take_the_guides() {
    let mut h = harness("all");
    let (a, _) = two_guides(&mut h);
    let o = board(&h).outline().bbox().min;
    hover(&mut h, Point::new(o.x + mm(20.0), o.y + mm(25.0)));
    cmd(&mut h, egui::Key::A);
    assert_eq!(gsel(&h), vec![0, 1], "Ctrl+A selects both guides");
    let objs = h.state().project.as_ref().unwrap().board_selection[DOC].len();
    assert!(objs > 0, "and the objects");
    // Selection Filter "Other" off: Ctrl+A leaves the guides out, a click on the point guide does not pick it
    h.state_mut()
        .sel_filter
        .set_board(tr_render::selfilter::B_OTHER, false);
    cmd(&mut h, egui::Key::A);
    assert!(gsel(&h).is_empty(), "{:?}", gsel(&h));
    click(&mut h, a);
    assert!(gsel(&h).is_empty(), "the click does not pick a guide");
    h.state_mut()
        .sel_filter
        .set_board(tr_render::selfilter::B_OTHER, true);
    click(&mut h, a);
    assert_eq!(gsel(&h), vec![0], "with Other on it does");
}

#[test]
fn guides_are_copied_pasted_and_duplicated() {
    let mut h = harness("clip");
    let (a, b) = two_guides(&mut h);
    let o = board(&h).outline().bbox().min;
    // select both guides, Ctrl+C
    tr_ui::grids::set_guide_selection(&h.ctx, DOC, vec![0, 1]);
    hover(&mut h, Point::new(o.x + mm(20.0), o.y + mm(25.0)));
    cmd(&mut h, egui::Key::C);
    assert_eq!(h.state().guide_clipboard.len(), 2);
    assert!(h.state().board_clipboard.is_empty());
    // Ctrl+V at the pointer: the first copied guide's point lands on the (snapped) pointer
    let at = Point::new(o.x + mm(10.0), o.y + mm(20.0));
    hover(&mut h, at);
    cmd(&mut h, egui::Key::V);
    let g = board(&h).guides().to_vec();
    assert_eq!(g.len(), 4, "{g:?}");
    assert_eq!(label(&mut h), "Paste Guides");
    assert_eq!(gsel(&h), vec![2, 3], "the copies are the selection");
    let off = Point::new(g[2].at.x - a.x, g[2].at.y - a.y);
    assert!(
        (g[2].at.x - at.x).abs() <= mm(0.2) && (g[2].at.y - at.y).abs() <= mm(0.2),
        "pasted at the pointer: {:?} vs {at:?}",
        g[2].at
    );
    assert_eq!(
        (g[2].kind, g[3].kind),
        (GuideKind::Point, GuideKind::Vertical)
    );
    let fg0 = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    assert_eq!(
        g[3].at,
        Point::new(fg0(b.x + off.x), fg0(b.y + off.y)),
        "the pair keeps its offset"
    );
    // Ctrl+R with the two copies selected: two more, 1 mm right / 1 mm down
    cmd(&mut h, egui::Key::R);
    let g2 = board(&h).guides().to_vec();
    assert_eq!(g2.len(), 6);
    assert_eq!(label(&mut h), "Duplicate Guides");
    let fg = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    assert_eq!(
        g2[4].at,
        Point::new(fg(g[2].at.x + mm(1.0)), fg(g[2].at.y - mm(1.0))),
        "1 mm right / 1 mm down, on the file grid"
    );
    assert_eq!(gsel(&h), vec![4, 5]);
    // undo takes the duplicate back in one step
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo();
    h.run_steps(6);
    assert_eq!(board(&h).guides().len(), 4);
    // Ctrl+X with guide 1 selected: copied and removed in ONE step "Cut Guides"
    tr_ui::grids::set_guide_selection(&h.ctx, DOC, vec![0]);
    hover(&mut h, Point::new(o.x + mm(20.0), o.y + mm(25.0)));
    cmd(&mut h, egui::Key::X);
    let g3 = board(&h).guides().to_vec();
    assert_eq!(g3.len(), 3);
    assert_eq!(label(&mut h), "Cut Guides");
    assert_eq!(h.state().guide_clipboard.len(), 1);
    assert_eq!(h.state().guide_clipboard[0].at, a);
    assert!(gsel(&h).is_empty());
}

#[test]
fn space_x_y_turn_the_guide_being_placed() {
    let mut h = harness("place");
    let o = board(&h).outline().bbox().min;
    h.state_mut()
        .guide_cmd(DOC, tr_ui::grids::GuideCmd::Place(GuideKind::Plus45));
    h.run_steps(6);
    let kind = |h: &Harness<'static, TracetiumApp>| match h.state().tool.as_ref() {
        Some(tr_ui::Tool::WorkGuide(k)) => Some(*k),
        _ => None,
    };
    hover(&mut h, Point::new(o.x + mm(20.0), o.y + mm(20.0)));
    key(&mut h, egui::Key::Space);
    assert_eq!(kind(&h), Some(GuideKind::Minus45), "Space turns +45 → −45");
    key(&mut h, egui::Key::X);
    assert_eq!(kind(&h), Some(GuideKind::Plus45), "X mirrors −45 → +45");
    key(&mut h, egui::Key::Y);
    assert_eq!(kind(&h), Some(GuideKind::Minus45), "Y mirrors +45 → −45");
    click(&mut h, Point::new(o.x + mm(20.0), o.y + mm(20.0)));
    let g = board(&h).guides().to_vec();
    assert_eq!(g.last().map(|g| g.kind), Some(GuideKind::Minus45));
    // a horizontal guide turns into a vertical one
    h.state_mut()
        .guide_cmd(DOC, tr_ui::grids::GuideCmd::Place(GuideKind::Horizontal));
    h.run_steps(6);
    key(&mut h, egui::Key::Space);
    assert_eq!(kind(&h), Some(GuideKind::Vertical));
    key(&mut h, egui::Key::X);
    assert_eq!(
        kind(&h),
        Some(GuideKind::Vertical),
        "X leaves a vertical guide"
    );
}
