//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 5 (board Place › Arc / Fill / Solid Region / Polygon Pour): Tab
//! during the placement pauses it – Properties shows Layer (the current layer, where the next object goes) and for the
//! arc Width; a click while paused places nothing / adds no corner; Resume placement (or Tab again) continues and the
//! next object uses the edited layer / width.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-placetabs-{}-{:?}",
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
    h
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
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

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn close(a: i64, b: i64) -> bool {
    (a - b).abs() <= mil(0.01)
}

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
    // the popup's entry is the node with that label nearest to the combo box (the layer tabs below the board carry
    // layer names too)
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    h.run();
    h.run();
}

fn layer_name(h: &Harness<'static, TracetiumApp>, l: tr_model::Layer) -> String {
    board(h).stackup().layer_name(l)
}

#[test]
fn tab_pauses_arc_placement_and_properties_set_width_and_layer() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let o = view.to_screen(Point::new(mil(400.0), mil(250.0)));
    let r = view.to_screen(Point::new(mil(500.0), mil(250.0)));
    let e = view.to_screen(Point::new(mil(400.0), mil(350.0)));
    let n0 = board(&h).arcs().len();
    h.hover_at(o);
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::A);
    assert!(matches!(h.state().tool, Some(Tool::BoardArc(None, None))));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h
        .query_by_label("PLACEMENT · PAUSED (Tab resumes)")
        .is_some());
    // a click while paused does not start the arc
    click(&mut h, o);
    assert!(matches!(h.state().tool, Some(Tool::BoardArc(None, None))));
    retype(&mut h, "0.254mm", "0.4mm");
    assert!(close(h.state().board_defaults.arc_width.unwrap(), mm(0.4)));
    let top = layer_name(&h, tr_model::Layer::Copper(0));
    let ovl = layer_name(&h, tr_model::Layer::Overlay(tr_model::Side::Top));
    pick(&mut h, &top, &ovl);
    let cur = h.state().project.as_ref().unwrap().layers[DOC].current;
    assert_eq!(cur, Some(tr_model::Layer::Overlay(tr_model::Side::Top)));
    // Tab resumes; three clicks place the arc with the edited width on the picked layer
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    click(&mut h, o);
    click(&mut h, r);
    click(&mut h, e);
    let b = board(&h);
    assert_eq!(b.arcs().len(), n0 + 1);
    let a = b.arcs().iter().last().unwrap();
    assert!(close(a.width, mm(0.4)), "width {}", a.width);
    assert_eq!(a.layer, tr_model::Layer::Overlay(tr_model::Side::Top));
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    assert_eq!(h.state().tool, None);
}

#[test]
fn tab_pauses_fill_and_region_placement_and_layer_applies() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let a = view.to_screen(Point::new(mil(300.0), mil(150.0)));
    let b = view.to_screen(Point::new(mil(400.0), mil(250.0)));
    let c = view.to_screen(Point::new(mil(300.0), mil(250.0)));
    let nf = board(&h).fills().len();
    let nr = board(&h).regions().len();
    h.hover_at(a);
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::F);
    assert!(matches!(h.state().tool, Some(Tool::BoardFill(None))));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    click(&mut h, a);
    assert!(
        matches!(h.state().tool, Some(Tool::BoardFill(None))),
        "no corner while paused"
    );
    let top = layer_name(&h, tr_model::Layer::Copper(0));
    let m1 = layer_name(&h, tr_model::Layer::Mechanical(1));
    pick(&mut h, &top, &m1);
    if let Some(bt) = h.query_all(by().label("Resume placement")).next() {
        bt.click();
    }
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, a);
    click(&mut h, b);
    let bd = board(&h);
    assert_eq!(bd.fills().len(), nf + 1);
    assert_eq!(
        bd.fills().iter().last().unwrap().layer,
        tr_model::Layer::Mechanical(1)
    );
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    assert_eq!(h.state().tool, None);
    // Solid Region: paused clicks add no corner, the layer picked while paused is used
    h.hover_at(a);
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::R);
    assert!(matches!(h.state().tool, Some(Tool::BoardRegion(..))));
    key(&mut h, egui::Key::Tab);
    click(&mut h, a);
    match &h.state().tool {
        Some(Tool::BoardRegion(pts, _)) => assert!(pts.is_empty(), "no corner while paused"),
        t => panic!("tool {t:?}"),
    }
    let bot = layer_name(&h, tr_model::Layer::Copper(board(&h).copper_count() - 1));
    pick(&mut h, &m1, &bot);
    key(&mut h, egui::Key::Tab);
    click(&mut h, a);
    click(&mut h, b);
    click(&mut h, c);
    key(&mut h, egui::Key::Escape);
    let bd = board(&h);
    assert_eq!(bd.regions().len(), nr + 1);
    assert_eq!(
        bd.regions().iter().last().unwrap().layer,
        tr_model::Layer::Copper(bd.copper_count() - 1)
    );
}
