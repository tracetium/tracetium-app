//! Review R-Q-136 (S1-1 / S2 / S3 of the Q-136 review): with Selection Filter "Other" off a press-drag on a point or a
//! linear snap guide neither selects nor moves it and the pointer over a guide shows no guide hover; Ctrl+A takes the
//! enabled guides only; Ctrl+R with a dimension selected beside a guide duplicates nothing; Edit › Delete is offered
//! for a guide-only selection (it asks like Delete on the canvas).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_model::{GuideKind, Layer, SnapGuide};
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

fn cmd(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, k);
    h.run_steps(6);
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

fn drag(h: &mut Harness<'static, TracetiumApp>, a: Point, b: Point) {
    let (from, to) = (view(h).to_screen(a), view(h).to_screen(b));
    h.hover_at(from);
    h.run_steps(6);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    h.run();
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(6);
}

fn other(h: &mut Harness<'static, TracetiumApp>, on: bool) {
    h.state_mut()
        .sel_filter
        .set_board(tr_render::selfilter::B_OTHER, on);
    h.run_steps(6);
}

/// S1-1: "Other" off – dragging the point guide or the vertical guide moves neither and selects neither; hovering a
/// guide gives no guide hint. With "Other" on the same drag moves the point guide (the control).
#[test]
fn other_off_guides_are_not_dragged_or_hovered() {
    let mut h = harness("rq136drag");
    let (a, b) = two_guides(&mut h);
    let g0 = board(&h).guides().to_vec();
    other(&mut h, false);
    drag(&mut h, a, Point::new(a.x + mm(4.0), a.y + mm(3.0)));
    // the vertical guide away from any object of the sample (35, 25) mm
    let bv = Point::new(b.x, b.y + mm(10.0));
    drag(&mut h, bv, Point::new(bv.x + mm(2.0), bv.y));
    assert_eq!(board(&h).guides(), &g0[..], "no guide moved");
    assert!(gsel(&h).is_empty(), "{:?}", gsel(&h));
    let hovered = |h: &Harness<'static, TracetiumApp>| {
        h.ctx.memory(|m| {
            m.data
                .get_temp::<usize>(egui::Id::new(("bguide_hover", DOC)))
        })
    };
    hover(&mut h, bv);
    assert_eq!(hovered(&h), None, "no guide hover with Other off");
    other(&mut h, true);
    hover(&mut h, bv);
    assert_eq!(
        hovered(&h),
        Some(1),
        "with Other on the vertical guide is hovered"
    );
    drag(&mut h, a, Point::new(a.x + mm(4.0), a.y + mm(3.0)));
    assert_ne!(
        board(&h).guides()[0].at,
        g0[0].at,
        "with Other on the point guide moves"
    );
}

/// S2-1: Ctrl+A selects the enabled guides only – a disabled guide is hidden and picked nowhere else.
#[test]
fn ctrl_a_skips_disabled_guides() {
    let mut h = harness("rq136all");
    let (a, b) = two_guides(&mut h);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .edit_with("Guides", move |bb| {
            let mut off = SnapGuide::new(GuideKind::Horizontal, b);
            off.enabled = false;
            bb.set_guides(vec![
                SnapGuide::new(GuideKind::Point, a),
                off,
                SnapGuide::new(GuideKind::Vertical, b),
            ]);
        });
    h.run_steps(6);
    let o = board(&h).outline().bbox().min;
    hover(&mut h, Point::new(o.x + mm(20.0), o.y + mm(25.0)));
    cmd(&mut h, egui::Key::A);
    assert_eq!(gsel(&h), vec![0, 2], "the disabled guide 1 stays out");
    // Edit › Select › All the same
    tr_ui::grids::set_guide_selection(&h.ctx, DOC, Vec::new());
    h.get_by_label("Edit").click();
    h.run_steps(6);
    h.get_by_label("Select ⏵").click();
    h.run_steps(6);
    h.get_by_label("All  Ctrl+A").click();
    h.run_steps(6);
    assert_eq!(gsel(&h), vec![0, 2]);
}

/// S2-2: a dimension and a guide selected – Ctrl+R on the canvas duplicates nothing (Edit › Duplicate is off for
/// this selection too) and keeps the dimension selected.
#[test]
fn ctrl_r_with_a_dimension_beside_a_guide_does_nothing() {
    let mut h = harness("rq136dup");
    let (a, _) = two_guides(&mut h);
    let o = board(&h).outline().bbox().min;
    let k = {
        let ed = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(DOC)
            .unwrap();
        tr_ui::place::linear_dimension(
            ed,
            Layer::Mechanical(1),
            Point::new(o.x + mm(10.0), o.y + mm(26.0)),
            Point::new(o.x + mm(20.0), o.y + mm(26.0)),
            Point::new(o.x + mm(15.0), o.y + mm(28.0)),
            0.0,
        )
        .expect("a dimension")
    };
    h.run_steps(6);
    let nd = board(&h).dimensions().len();
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_dim_selection
        .insert(DOC.to_string(), (nd, vec![k]));
    tr_ui::grids::set_guide_selection(&h.ctx, DOC, vec![0]);
    h.run_steps(6);
    let n0 = board(&h).guides().len();
    hover(&mut h, Point::new(a.x + mm(10.0), a.y + mm(10.0)));
    cmd(&mut h, egui::Key::R);
    assert_eq!(board(&h).guides().len(), n0, "no guide duplicated");
    assert_eq!(
        h.state().project.as_ref().unwrap().dim_selection(DOC),
        vec![k],
        "the dimension stays selected"
    );
}

/// S3-1: Edit › Delete is offered with only guides selected and asks like Delete on the canvas.
#[test]
fn edit_delete_offers_a_guide_only_selection() {
    let mut h = harness("rq136del");
    two_guides(&mut h);
    tr_ui::grids::set_guide_selection(&h.ctx, DOC, vec![0, 1]);
    h.run_steps(6);
    h.get_by_label("Edit").click();
    h.run_steps(6);
    h.get_by_label("Delete  Del").click();
    h.run_steps(6);
    let ask = h.state().guide_delete.clone().expect("the delete question");
    assert_eq!(ask.indices, vec![0, 1]);
}
