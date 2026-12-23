//! QUEUE Q-147 (P-env-0136 + P-shortcuts-0034): the View zoom commands of sheets and boards – Fit Document, Fit All
//! Objects, Area, Around Point, Selected Objects, Zoom In / Out, Zoom Last – from the View menu and the Z menu at the
//! pointer, and the keys Shift+PgUp / Shift+PgDn (finer in / larger out), Ctrl+PgUp (400 %), Home (centre at cursor).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::zoom;
use tr_ui::TracetiumApp;

const TOP: &str = "Top.SchDoc";
const PCB: &str = "Demo.PcbDoc";

fn harness(doc: &str, tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-zoom-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dir = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&dir).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

fn view(h: &Harness<'static, TracetiumApp>, doc: &str) -> tr_render::View {
    h.state().project.as_ref().unwrap().views[doc]
}

fn screen(h: &Harness<'static, TracetiumApp>, doc: &str, x_mil: f64, y_mil: f64) -> egui::Pos2 {
    view(h, doc).to_screen(Point::new(mil(x_mil), mil(y_mil)))
}

fn hover(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run();
    h.run();
}

fn press(
    h: &mut Harness<'static, TracetiumApp>,
    at: egui::Pos2,
    pressed: bool,
    button: egui::PointerButton,
) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    hover(h, at);
    press(h, at, true, egui::PointerButton::Primary);
    press(h, at, false, egui::PointerButton::Primary);
    h.run();
}

fn drag(h: &mut Harness<'static, TracetiumApp>, a: egui::Pos2, b: egui::Pos2) {
    hover(h, a);
    press(h, a, true, egui::PointerButton::Primary);
    for i in 1..=6 {
        h.hover_at(a + (b - a) * (i as f32 / 6.0));
        h.run();
    }
    press(h, b, false, egui::PointerButton::Primary);
    h.run();
}

fn menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("View").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
    h.run();
}

/// The world point (mil) at the centre of the view.
fn centre_mil(h: &Harness<'static, TracetiumApp>, doc: &str) -> (f64, f64) {
    let v = view(h, doc);
    (v.center.0 / mil(1.0) as f64, v.center.1 / mil(1.0) as f64)
}

/// The visible world rectangle (mil): x0, y0, x1, y1.
fn visible_mil(h: &Harness<'static, TracetiumApp>, doc: &str) -> [f64; 4] {
    let r = view(h, doc).visible();
    let m = mil(1.0) as f64;
    let (x0, x1) = (r.min.x.min(r.max.x), r.min.x.max(r.max.x));
    let (y0, y1) = (r.min.y.min(r.max.y), r.min.y.max(r.max.y));
    [x0 as f64 / m, y0 as f64 / m, x1 as f64 / m, y1 as f64 / m]
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// View › Area by a drag and by two clicks shows that area; Zoom Last goes back and forth; Esc and a right-click
/// cancel the pick without zooming and without selecting anything.
#[test]
fn area_by_drag_and_by_two_clicks_and_zoom_last() {
    let mut h = harness(TOP, "area");
    let fitted = view(&h, TOP);
    // the menu lists every command; Selected Objects is greyed while nothing is selected
    h.get_by_label("View").click();
    h.run();
    for cmd in zoom::ZoomCmd::ALL {
        assert!(h.query_by_label(cmd.label()).is_some(), "{}", cmd.label());
    }
    h.key_press(egui::Key::Escape);
    h.run();
    menu(&mut h, "Area");
    assert_eq!(
        zoom::waiting(&h.ctx, TOP),
        Some("Zoom Area: click or drag from the first corner")
    );
    assert!(h
        .query_by_label("Zoom Area: click or drag from the first corner")
        .is_some());
    let (a, b) = (
        screen(&h, TOP, 1000.0, 4000.0),
        screen(&h, TOP, 3000.0, 5000.0),
    );
    drag(&mut h, a, b);
    assert_eq!(zoom::waiting(&h.ctx, TOP), None, "the drag ends the pick");
    let v = visible_mil(&h, TOP);
    // the area fills the view: the wider side (2000 mil across) spans the width of the canvas
    let (cx, cy) = centre_mil(&h, TOP);
    assert!(near(cx, 2000.0, 5.0) && near(cy, 4500.0, 5.0), "{cx} {cy}");
    assert!(
        v[0] <= 1000.5 && v[2] >= 2999.5 && v[1] <= 4000.5 && v[3] >= 4999.5,
        "{v:?}"
    );
    assert!(
        near(v[2] - v[0], 2000.0, 2.0) || near(v[3] - v[1], 1000.0, 2.0),
        "one side fits exactly: {v:?}"
    );
    assert!(h
        .state()
        .project
        .as_ref()
        .unwrap()
        .selection
        .get(TOP)
        .is_none_or(|s| s.is_empty()));
    let zoomed = view(&h, TOP);
    // Zoom Last: back to the fitted view, and again: forth
    menu(&mut h, "Zoom Last");
    assert_eq!(
        (view(&h, TOP).scale, view(&h, TOP).center),
        (fitted.scale, fitted.center)
    );
    menu(&mut h, "Zoom Last");
    assert_eq!(
        (view(&h, TOP).scale, view(&h, TOP).center),
        (zoomed.scale, zoomed.center)
    );
    // two clicks
    menu(&mut h, "Fit Document  V, D");
    menu(&mut h, "Area");
    let (a, b) = (
        screen(&h, TOP, 500.0, 500.0),
        screen(&h, TOP, 1500.0, 1500.0),
    );
    click(&mut h, a);
    assert_eq!(
        zoom::waiting(&h.ctx, TOP),
        Some("Zoom Area: click the opposite corner")
    );
    click(&mut h, b);
    assert_eq!(zoom::waiting(&h.ctx, TOP), None);
    let (cx, cy) = centre_mil(&h, TOP);
    assert!(near(cx, 1000.0, 5.0) && near(cy, 1000.0, 5.0), "{cx} {cy}");
    let v = visible_mil(&h, TOP);
    assert!(
        near(v[3] - v[1], 1000.0, 2.0),
        "the 1000 mil square fills the height: {v:?}"
    );
    // Esc cancels: no zoom
    let before = view(&h, TOP);
    menu(&mut h, "Area");
    let at = screen(&h, TOP, 800.0, 800.0);
    click(&mut h, at);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(zoom::waiting(&h.ctx, TOP), None);
    let at = screen(&h, TOP, 1200.0, 1200.0);
    hover(&mut h, at);
    let at = screen(&h, TOP, 1200.0, 1200.0);
    press(&mut h, at, true, egui::PointerButton::Primary);
    let at = screen(&h, TOP, 1200.0, 1200.0);
    press(&mut h, at, false, egui::PointerButton::Primary);
    assert_eq!(
        (view(&h, TOP).scale, view(&h, TOP).center),
        (before.scale, before.center)
    );
    // a right-click cancels too
    menu(&mut h, "Around Point");
    let p = screen(&h, TOP, 900.0, 900.0);
    hover(&mut h, p);
    press(&mut h, p, true, egui::PointerButton::Secondary);
    press(&mut h, p, false, egui::PointerButton::Secondary);
    assert_eq!(zoom::waiting(&h.ctx, TOP), None);
    assert_eq!(view(&h, TOP).scale, before.scale);
}

/// Around Point: the centre, then how far the view reaches; Fit All Objects (V, F and Ctrl+PgDn) shows the objects,
/// Fit Document the whole sheet; Zoom In / Out from the menu zoom about the last pointer position.
#[test]
fn around_point_fit_all_and_menu_zoom_in_out() {
    let mut h = harness(TOP, "around");
    let doc_scale = view(&h, TOP).scale;
    menu(&mut h, "Around Point");
    let at = screen(&h, TOP, 2000.0, 3000.0);
    click(&mut h, at);
    assert_eq!(
        zoom::waiting(&h.ctx, TOP),
        Some("Zoom Around Point: click how far the view reaches")
    );
    let at = screen(&h, TOP, 2300.0, 3100.0);
    click(&mut h, at);
    let (cx, cy) = centre_mil(&h, TOP);
    assert!(near(cx, 2000.0, 5.0) && near(cy, 3000.0, 5.0), "{cx} {cy}");
    let v = visible_mil(&h, TOP);
    // the 600 × 600 mil square around the centre fills the height of the canvas
    assert!(near(v[3] - v[1], 600.0, 2.0), "{v:?}");
    // Fit All Objects: the box of the sheet's objects, inside the sheet
    menu(&mut h, "Fit All Objects  V, F / Ctrl+PgDn");
    let all = view(&h, TOP);
    assert!(all.scale >= doc_scale, "{} {doc_scale}", all.scale);
    h.key_press(egui::Key::PageUp);
    h.run();
    h.key_press(egui::Key::V);
    h.run();
    h.key_press(egui::Key::F);
    h.run();
    h.run();
    assert_eq!(
        (view(&h, TOP).scale, view(&h, TOP).center),
        (all.scale, all.center),
        "V, F"
    );
    let at = screen(&h, TOP, 2000.0, 3000.0);
    hover(&mut h, at);
    h.key_press(egui::Key::PageUp);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::PageDown);
    h.run();
    assert_eq!(
        (view(&h, TOP).scale, view(&h, TOP).center),
        (all.scale, all.center),
        "Ctrl+PgDn"
    );
    menu(&mut h, "Fit Document  V, D");
    assert!(near(view(&h, TOP).scale, doc_scale, doc_scale * 1e-9));
    // Zoom In / Out from the menu: one PgUp step about where the pointer last was on the canvas
    let p = screen(&h, TOP, 1500.0, 2000.0);
    hover(&mut h, p);
    menu(&mut h, "Zoom In  PgUp");
    assert!(near(
        view(&h, TOP).scale,
        doc_scale * zoom::STEP,
        doc_scale * 1e-9
    ));
    let w = view(&h, TOP).to_world(p);
    assert!(
        (w.x - mil(1500.0)).abs() <= mil(2.0) && (w.y - mil(2000.0)).abs() <= mil(2.0),
        "the point under the pointer stays: {w:?}"
    );
    menu(&mut h, "Zoom Out  PgDn");
    assert!(near(view(&h, TOP).scale, doc_scale, doc_scale * 1e-9));
}

/// Keys: Shift+PgUp a finer step in, Shift+PgDn a larger step out, Ctrl+PgUp 400 % (the status bar says so), Home
/// moves the point under the cursor to the centre without zooming.
#[test]
fn fine_and_coarse_steps_400_percent_and_home_on_a_board() {
    let mut h = harness(PCB, "keys");
    let s0 = view(&h, PCB).scale;
    let p = view(&h, PCB).screen.center() + egui::vec2(120.0, -60.0);
    hover(&mut h, p);
    let w = view(&h, PCB).to_world(p);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::PageUp);
    h.run();
    assert!(near(view(&h, PCB).scale, s0 * zoom::FINE_IN, s0 * 1e-9));
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::PageDown);
    h.run();
    assert!(near(
        view(&h, PCB).scale,
        s0 * zoom::FINE_IN * zoom::COARSE_OUT,
        s0 * 1e-9
    ));
    let w2 = view(&h, PCB).to_world(p);
    assert!((w2.x - w.x).abs() <= mil(1.0) && (w2.y - w.y).abs() <= mil(1.0));
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::PageUp);
    h.run();
    h.run();
    assert!(near(zoom::percent(view(&h, PCB).scale), 400.0, 1e-6));
    assert!(h.query_by_label("Zoom 400%").is_some());
    // Home: centre at the cursor, scale kept
    let s = view(&h, PCB).scale;
    let q = view(&h, PCB).screen.center() + egui::vec2(-200.0, 100.0);
    hover(&mut h, q);
    let wq = view(&h, PCB).to_world(q);
    h.key_press(egui::Key::Home);
    h.run();
    let v = view(&h, PCB);
    assert_eq!(v.scale, s);
    assert!(near(v.center.0, wq.x as f64, 1.0) && near(v.center.1, wq.y as f64, 1.0));
    // Zoom Last after a key zoom: the view before Home
    menu(&mut h, "Zoom Last");
    let back = view(&h, PCB).to_world(q);
    assert!((back.x - wq.x).abs() <= mil(1.0) && (back.y - wq.y).abs() <= mil(1.0));
}

/// The Z menu opens at the pointer with the zoom commands (Selected Objects greyed without a selection); a pick
/// runs it; Esc closes it. Selected Objects shows the selection.
#[test]
fn z_menu_and_selected_objects() {
    let mut h = harness(TOP, "zmenu");
    let fitted = view(&h, TOP);
    let at = screen(&h, TOP, 2000.0, 3000.0);
    hover(&mut h, at);
    h.key_press(egui::Key::Z);
    h.run();
    h.run();
    assert!(h.query_by_label("Zoom").is_some(), "the menu's title");
    assert!(h.query_by_label("Area").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.query_by_label("Around Point").is_none(),
        "Esc closes the menu"
    );
    h.key_press(egui::Key::Z);
    h.run();
    h.run();
    h.get_by_label("Zoom In  PgUp").click();
    h.run();
    h.run();
    assert!(near(
        view(&h, TOP).scale,
        fitted.scale * zoom::STEP,
        fitted.scale * 1e-9
    ));
    assert!(
        h.query_by_label("Around Point").is_none(),
        "a pick closes the menu"
    );
    // select the sheet symbol (click its body) and show it
    menu(&mut h, "Fit Document  V, D");
    let sheet = h.state().project.as_ref().unwrap().sheets[TOP]
        .as_ref()
        .unwrap()
        .sheet
        .clone();
    let symbol = sheet
        .objects
        .iter()
        .find(|o| o.kind == tr_model::sch::SchKind::SheetSymbol)
        .expect("the sample's sheet symbol");
    let r = tr_render::pick::object_box(&sheet, symbol.id);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(TOP.to_string(), vec![symbol.id]);
    h.run();
    menu(&mut h, "Selected Objects");
    let v = view(&h, TOP);
    let c = r.center();
    assert!(near(v.center.0, c.x as f64, 2.0) && near(v.center.1, c.y as f64, 2.0));
    let vis = v.visible();
    assert!(vis.min.x.min(vis.max.x) <= r.min.x && vis.min.x.max(vis.max.x) >= r.max.x);
    assert!(v.scale > fitted.scale * 1.5, "zoomed onto the symbol");
}
