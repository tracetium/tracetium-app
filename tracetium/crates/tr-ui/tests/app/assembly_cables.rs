//! The cables of harnesses in the 3D view of an assembly: laid by the program, selected by a click, and led through
//! points that are put, dragged and removed in the view and in Properties.
use super::assembly_3d::{click_at, show_3d, value};
use super::assembly_harness::joined;
use super::assembly_props::type_into;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::assembly_3d::VIEW_LABEL;
use tr_ui::assembly_cables::Tube;
use tr_ui::TracetiumApp;

const MM: i64 = tr_model::units::UNITS_PER_MM;

/// Two boards beside each other, J1 of the first and J2 of the second joined by the harness W1, shown in 3D.
pub(super) fn cabled(tag: &str) -> (Harness<'static, TracetiumApp>, String) {
    let (mut app, k, ends) = joined(tag);
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let b2 = doc.assembly().connector(ends[1]).unwrap().board();
    doc.ed.set_origin(b2, [0, 60 * MM, 0]).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    doc.clear_selection();
    let mut h = super::assembly_connect::harness(app);
    show_3d(&mut h);
    laid(&mut h, &k);
    (h, k)
}

/// The cable once it is laid.
pub(super) fn laid(h: &mut Harness<'static, TracetiumApp>, k: &str) -> Tube {
    for _ in 0..600 {
        h.run_steps(2);
        if value(h).contains("1 cable") && !value(h).contains("laying") {
            return h.state().assembly_docs[k].view3d.tubes()[0].clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no cable: {}", value(h));
}

/// Where `p` (mm) is on the screen.
pub(super) fn on_screen(h: &Harness<'static, TracetiumApp>, k: &str, p: [f64; 3]) -> egui::Pos2 {
    let rect = h.get_by_label(VIEW_LABEL).rect();
    let cam = h.state().assembly_docs[k].view3d.camera.unwrap();
    cam.project(p.map(|v| v as f32), rect).0
}

fn middle(t: &Tube) -> [f64; 3] {
    let long = |w: &[[f64; 3]]| (0..3).map(|k| (w[1][k] - w[0][k]).powi(2)).sum::<f64>();
    let w = t
        .points
        .windows(2)
        .max_by(|a, b| long(a).total_cmp(&long(b)));
    let w = w.unwrap();
    [0, 1, 2].map(|k| (w[0][k] + w[1][k]) / 2.0)
}

#[test]
fn a_cable_is_laid_and_a_click_selects_its_harness() {
    let (mut h, k) = cabled("cab-laid");
    let t = laid(&mut h, &k);
    assert!(t.free && t.via.is_empty());
    assert_eq!(t.name, "W1");
    let v = value(&h);
    assert!(
        v.starts_with("2 boards, bounds") && v.contains(", 1 cable"),
        "{v}"
    );
    let at = on_screen(&h, &k, middle(&t));
    let view = h.get_by_label(VIEW_LABEL).rect();
    click_at(&mut h, at);
    assert_eq!(h.get_by_label(VIEW_LABEL).rect(), view, "the view stays");
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(
        doc.sel_harness.as_ref().map(|s| s.harness),
        Some(t.id.harness)
    );
    assert!(doc.selected.is_none());
    assert!(h.query_by_label("Laid by the program").is_some());
}

#[test]
fn points_of_a_cable_are_put_dragged_typed_and_removed() {
    let (mut h, k) = cabled("cab-points");
    let t = laid(&mut h, &k);
    let at = on_screen(&h, &k, middle(&t));
    click_at(&mut h, at);
    // Properties: a point in the middle, one undo step
    h.get_by_label("Add Point").click();
    h.run_steps(3);
    let points =
        |h: &Harness<'static, TracetiumApp>| h.state().assembly_docs[&k].route_points(t.id);
    assert_eq!(points(&h).len(), 1);
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Add Route Point of W1")
    );
    let one = laid(&mut h, &k);
    assert_eq!(one.via.len(), 1);
    assert!(one.free);

    // dragged in the plane of the screen
    let from = on_screen(&h, &k, one.via[0]);
    let to = from + egui::vec2(50.0, -30.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.run_steps(2);
    h.event(button(from, true));
    h.run_steps(1);
    for i in 1..=10 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (i as f32 / 10.0),
        ));
        h.run_steps(1);
    }
    h.event(button(to, false));
    h.run_steps(3);
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(doc.undo_label(), Some("Move Route Point of W1"));
    let moved = points(&h)[0].map(tr_model::units::to_mm);
    let off = on_screen(&h, &k, moved).distance(to);
    assert!(off < 2.0, "{off} points beside the pointer");
    // the cable goes there: rounded off at most by its own size
    let led = laid(&mut h, &k);
    let near = |t: &Tube, p: [f64; 3]| {
        let d = |q: &[f64; 3]| (0..3).map(|i| (q[i] - p[i]).powi(2)).sum::<f64>().sqrt();
        t.points.iter().map(d).fold(f64::INFINITY, f64::min)
    };
    assert!(led.free);
    assert!(
        near(&led, moved) < 4.0 * led.radius,
        "{}",
        near(&led, moved)
    );

    // typed
    type_into(&mut h, "W1 point 1 Z", "25");
    assert_eq!(points(&h)[0][2], 25 * MM);

    // undone one by one, and removed
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.undo();
    assert_ne!(doc.route_points(t.id)[0][2], 25 * MM);
    h.run_steps(3);
    h.get_by_label("Remove All Points").click();
    h.run_steps(3);
    assert!(points(&h).is_empty());
    assert_eq!(laid(&mut h, &k).points, t.points, "laid as before");
}
