//! Q-051 spec §4: follow mode of Interactive Routing. A GND route is started on the sample board; Shift+F arms follow
//! mode, a click on the SIG track picks it (nothing is placed), the head then runs along that track at the rule
//! clearance up to the point beside the cursor; Backspace leaves follow mode without placing; a click places the
//! followed copper as one undo step and normal routing goes on from its end.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_ui::route::FollowState;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-follow-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn screen(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    view.to_screen(Point::new(mm(x), mm(y)))
}

fn hover(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let at = screen(h, x, y);
    h.hover_at(at);
    h.run();
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let at = screen(h, x, y);
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth()
}

fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(By::new().label_contains(t)).next().is_some()
}

fn drc(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut().design_rule_check(DOC);
    h.state().messages[0]
        .split(" (")
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn shift_f_follows_a_picked_track_at_the_rule_clearance() {
    let mut h = harness();
    let clean = drc(&mut h);
    // the sample's SIG track runs from (16.002, 15.24) to the via at (25.4, 15.24) mm, 0.254 mm wide
    let (ty, tw) = (mm(15.24), mm(0.254));
    hover(&mut h, 14.478, 15.24);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    // Shift+F before a route is started: said, nothing armed
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    assert!(h.state().route.as_ref().unwrap().follow.is_none());
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .contains("follow mode needs a route in progress"));
    click(&mut h, 14.478, 15.24);
    click(&mut h, 18.0, 17.0);
    let b0 = board(&h);
    let d0 = depth(&h);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    h.run();
    assert_eq!(
        h.state().route.as_ref().unwrap().follow,
        Some(FollowState::Armed)
    );
    assert!(has_text(&h, "click the object the route shall run along"));
    // a click on empty board picks nothing and places nothing
    click(&mut h, 20.0, 20.0);
    assert_eq!(
        h.state().route.as_ref().unwrap().follow,
        Some(FollowState::Armed)
    );
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .contains("nothing to follow here"));
    // the click on the SIG track picks it – still nothing placed
    click(&mut h, 20.0, 15.24);
    assert!(matches!(
        h.state().route.as_ref().unwrap().follow,
        Some(FollowState::On { .. })
    ));
    assert_eq!(depth(&h), d0);
    assert_eq!(board(&h).tracks().len(), b0.tracks().len());
    // the head runs along the track on the cursor's side
    hover(&mut h, 24.0, 16.5);
    let (gnd, cl) = {
        let st = h.state();
        let rs = st.route.as_ref().unwrap();
        assert!(
            rs.reached,
            "the followed head reaches the point beside the cursor"
        );
        let (_, _, n) = rs.start.unwrap();
        let b = st.project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap()
            .board();
        let sig = b.net_by_name("SIG").map(|x| x.id);
        let cl = b.clearance(n, sig, tr_model::Layer::Copper(0));
        let end = rs.preview.last().expect("a head").1;
        assert!((end.x - mm(24.0)).abs() <= mm(0.002), "{end:?}");
        let gap = end.y - ty - tw / 2 - rs.preview.last().unwrap().2 / 2;
        assert!(
            gap >= cl && gap <= cl + mm(0.002),
            "the head keeps the clearance: gap {gap}, rule {cl}"
        );
        (n, cl)
    };
    assert!(has_text(&h, "Following a contour"));
    // Backspace leaves follow mode: nothing placed, normal routing again
    h.key_press(egui::Key::Backspace);
    h.run();
    assert!(h.state().route.as_ref().unwrap().follow.is_none());
    assert_eq!(depth(&h), d0, "Backspace in follow mode takes nothing back");
    assert_eq!(board(&h).tracks().len(), b0.tracks().len());
    // again, and this time the click places the followed copper
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    click(&mut h, 20.0, 15.24);
    hover(&mut h, 24.0, 16.5);
    click(&mut h, 24.0, 16.5);
    let b1 = board(&h);
    assert_eq!(depth(&h), d0 + 1, "one undo step: {:?}", h.state().messages);
    assert!(b1.tracks().len() > b0.tracks().len());
    assert!(
        h.state().route.as_ref().unwrap().follow.is_none(),
        "follow mode ends with the click"
    );
    let (start, _, _) = h.state().route.as_ref().unwrap().start.unwrap();
    assert!(
        (start.x - mm(24.0)).abs() <= mm(0.002),
        "routing goes on from the end: {start:?}"
    );
    // the placed piece beside the SIG track: a GND track parallel to it at the clearance
    let along: Vec<_> = b1
        .tracks()
        .iter()
        .filter(|t| {
            t.net == gnd
                && (t.start.y - t.end.y).abs() <= 300
                && t.start.y > ty
                && t.start.y < ty + mm(1.0)
        })
        .collect();
    assert_eq!(along.len(), 1, "{along:?}");
    let gap = along[0].start.y - ty - tw / 2 - along[0].width / 2;
    assert!(
        gap >= cl && gap <= cl + mm(0.002),
        "placed gap {gap}, rule {cl}"
    );
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .contains("placed along the contour"));
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(drc(&mut h), clean, "no new violation");
}
