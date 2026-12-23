//! QUEUE Q-043 (spec §4.1, acceptance 2): the Properties of a polygon pour are editable – Net, Layer, Name, Pour
//! Over, Remove Dead Copper, Remove Islands / Necks Less Than, Arc Approximation, the Outline Vertices grid, Repour –
//! each change ONE undo step that also pours the copper again, for several selected pours at once, and the saved
//! file reads back equal.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

/// First corner on the sample's top pad P1 (net of index 2): the pour takes that net and is poured.
const OUTLINE: [(f64, f64); 4] = [
    (245.0, 315.0),
    (700.0, 315.0),
    (700.0, 700.0),
    (245.0, 700.0),
];

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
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

fn undo(h: &mut Harness<'static, TracetiumApp>, view: &tr_render::view::View) {
    h.hover_at(view.to_screen(p(1300.0, 1000.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
}

fn click_mods(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, m: egui::Modifiers) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(m));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: m,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    click_mods(h, pos, egui::Modifiers::NONE);
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-pour-props-{tag}-{}-{:?}",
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

/// Place the pour of [`OUTLINE`], leave the tool, select the pour by a click inside. Returns its id.
fn placed(
    h: &mut Harness<'static, TracetiumApp>,
    view: &tr_render::view::View,
) -> tr_model::PolygonId {
    let before: Vec<tr_model::PolygonId> = board(h).polygons().iter().map(|x| x.id).collect();
    h.hover_at(view.to_screen(p(500.0, 500.0)));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::G);
    for (x, y) in OUTLINE {
        click(h, view.to_screen(p(x, y)));
    }
    key(h, egui::Key::Escape);
    key(h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    let id = board(h)
        .polygons()
        .iter()
        .map(|x| x.id)
        .find(|id| !before.contains(id))
        .expect("the pour was placed");
    select(h, view, id);
    id
}

fn select(
    h: &mut Harness<'static, TracetiumApp>,
    view: &tr_render::view::View,
    id: tr_model::PolygonId,
) {
    click(h, view.to_screen(p(300.0, 650.0)));
    let sel = h.state().project.as_ref().unwrap().board_selection[DOC].clone();
    assert_eq!(sel, vec![id.into()], "a click inside the pour selects it");
}

fn poly(h: &Harness<'static, TracetiumApp>, id: tr_model::PolygonId) -> tr_model::Polygon {
    board(h).polygon(id).expect("the pour").clone()
}

fn pts(c: &tr_model::Contour) -> Vec<Point> {
    c.vertices.iter().map(|v| v.p).collect()
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.15) && (a.y - b.y).abs() <= mm(0.15)
}

fn mm_text(c: i64) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mm", if s == "-0" { "0" } else { s })
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .scroll_to_me();
    h.run();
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

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"))
        .scroll_to_me();
    h.run();
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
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

fn press(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    // the Properties form of a pour is taller than the panel: bring the control into view first
    h.query_all(by().label(label))
        .next()
        .unwrap_or_else(|| panic!("a control labelled {label:?}"))
        .scroll_to_me();
    h.run();
    h.query_all(by().label(label))
        .next()
        .unwrap_or_else(|| panic!("a control labelled {label:?}"))
        .click();
    h.run();
    h.run();
}

#[test]
fn pour_properties_edit_undo_multi_save() {
    let (mut h, dir) = harness("props");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let id = placed(&mut h, &view);
    let p0 = poly(&h, id);
    let b0 = board(&h);
    let net_name = b0
        .net_name(p0.net)
        .expect("the pour has the pad's net")
        .to_string();
    assert!(
        h.query_by_label("Polygon Pour").is_some(),
        "Properties shows the pour"
    );
    // a new pour is named automatically: the name can be typed once Auto Naming is off
    assert!(p0.auto_name);
    press(&mut h, "Auto Naming");
    assert!(!poly(&h, id).auto_name);
    let d0 = depth(&mut h);

    // Name
    retype(&mut h, &p0.name, "MY_POUR");
    assert_eq!(poly(&h, id).name, "MY_POUR");
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Rename Polygon".to_string())
    );

    // Net → No Net: a pour without a net is all dead copper – nothing is poured; undo brings net and copper back
    pick(&mut h, &net_name, "No Net");
    let q = poly(&h, id);
    assert_eq!((q.net, q.fill.clone()), (None, None));
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 2, "Change Polygon Net".to_string())
    );
    undo(&mut h, &view);
    assert_eq!(poly(&h, id).fill, p0.fill);

    // Remove Dead Copper / Pour Over: tick boxes, one step each, poured again
    press(&mut h, "Remove Dead Copper");
    assert!(!poly(&h, id).settings.remove_dead_copper);
    assert_eq!(label(&mut h), "Change Remove Dead Copper");
    // Pour Over Same Net: a drop-down with the three states (Q-099)
    pick(
        &mut h,
        "Pour Over All Same Net Objects",
        "Pour Over Same Net Polygons Only",
    );
    assert_eq!(
        poly(&h, id).settings.pour_over(),
        tr_model::PourOver::SameNetPolygonsOnly
    );
    assert_eq!(label(&mut h), "Change Pour Over");

    // Remove Necks Less Than / Remove Islands Less Than / Arc Approximation: typed, any unit
    retype(&mut h, "0mm", "12mil");
    assert_eq!(poly(&h, id).settings.min_neck, mil(12.0));
    assert_eq!(label(&mut h), "Change Remove Necks");
    retype(&mut h, "0", "0.5");
    let a = poly(&h, id).settings.min_island_area;
    let mm2 = (tr_model::units::UNITS_PER_MM as f64).powi(2);
    assert!((a / mm2 - 0.5).abs() < 1e-6, "0.5 mm²: {}", a / mm2);
    assert_eq!(label(&mut h), "Change Remove Islands");
    retype(&mut h, &mm_text(p0.settings.arc_tolerance), "1mil");
    assert_eq!(poly(&h, id).settings.arc_tolerance, mil(1.0));
    assert_eq!(label(&mut h), "Change Arc Approximation");

    // Outline Vertices: a typed X moves that corner (the copper follows); "+" adds a corner on an edge
    let org = b0.origin();
    let low = p0
        .outline
        .vertices
        .iter()
        .map(|v| v.p)
        .find(|q| near(*q, p(700.0, 315.0)))
        .unwrap();
    let fill_before = poly(&h, id).fill.clone();
    retype(
        &mut h,
        &mm_text(low.y - org.y),
        &mm_text(low.y - org.y - mil(100.0)),
    );
    let q = poly(&h, id);
    assert!(
        q.outline
            .vertices
            .iter()
            .any(|v| (v.p.y - (low.y - mil(100.0))).abs() < 300),
        "{:?}",
        pts(&q.outline)
    );
    assert_ne!(q.fill, fill_before, "poured again");
    assert_eq!(label(&mut h), "Edit Polygon Outline");
    let n = q.outline.len();
    press(&mut h, "+");
    assert_eq!(poly(&h, id).outline.len(), n + 1);
    undo(&mut h, &view);
    assert_eq!(poly(&h, id).outline.len(), n);
    // Arc: a typed sweep angle bends the edge that leaves the first corner; 0 makes it straight again
    retype(&mut h, "0°", "90");
    let s = poly(&h, id).outline.edge_sweep(0).expect("an arc edge");
    assert!((s.to_degrees() - 90.0).abs() < 0.01, "{}", s.to_degrees());
    assert_eq!(label(&mut h), "Edit Polygon Outline");
    retype(&mut h, "90°", "0");
    assert!(poly(&h, id).outline.edge_sweep(0).is_none());

    // Layer: to the bottom side – the copper is poured there
    let (top, bottom) = (
        b0.stackup().layer_name(tr_model::Layer::Copper(0)),
        b0.stackup()
            .layer_name(tr_model::Layer::Copper(b0.copper_count() - 1)),
    );
    pick(&mut h, &top, &bottom);
    assert_eq!(
        poly(&h, id).layer,
        tr_model::Layer::Copper(b0.copper_count() - 1)
    );
    assert_eq!(label(&mut h), "Change Polygon Layer");
    undo(&mut h, &view);
    assert_eq!(poly(&h, id).layer, tr_model::Layer::Copper(0));

    // a second pour in the free area; both selected: one tick changes both in ONE undo step
    let before: Vec<tr_model::PolygonId> = board(&h).polygons().iter().map(|x| x.id).collect();
    h.hover_at(view.to_screen(p(1200.0, 900.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::G);
    for (x, y) in [
        (1050.0, 800.0),
        (1500.0, 800.0),
        (1500.0, 1150.0),
        (1050.0, 1150.0),
    ] {
        click(&mut h, view.to_screen(p(x, y)));
    }
    key(&mut h, egui::Key::Escape);
    key(&mut h, egui::Key::Escape);
    let id2 = board(&h)
        .polygons()
        .iter()
        .map(|x| x.id)
        .find(|x| !before.contains(x))
        .expect("second pour");
    assert!(poly(&h, id2).settings.remove_dead_copper);
    click(&mut h, view.to_screen(p(300.0, 650.0)));
    click_mods(
        &mut h,
        view.to_screen(p(1300.0, 1000.0)),
        egui::Modifiers::SHIFT,
    );
    let sel = h.state().project.as_ref().unwrap().board_selection[DOC].clone();
    assert_eq!(sel.len(), 2, "both pours selected: {sel:?}");
    assert!(h.query_by_label("2 Polygon Pours").is_some());
    let d1 = depth(&mut h);
    // mixed (off / on): the click sets both
    press(&mut h, "Remove Dead Copper");
    let (s1, s2) = (
        poly(&h, id).settings.remove_dead_copper,
        poly(&h, id2).settings.remove_dead_copper,
    );
    assert_eq!(s1, s2, "both pours carry the same value");
    assert_eq!(depth(&mut h), d1 + 1, "one undo step for both");

    // File › Save: read back equal
    let model = board(&h);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.polygons().len(), model.polygons().len());
    for (a, b) in back.polygons().iter().zip(model.polygons().iter()) {
        let (mut a, mut b) = (a.clone(), b.clone());
        a.id = tr_model::PolygonId(0);
        b.id = tr_model::PolygonId(0);
        assert_eq!(a, b, "read back equal");
    }
}

/// A pour of the FILE edited in Properties is saved by patching its record (writer v7): name, net, order, settings.
#[test]
fn file_pour_edited_in_properties_is_saved() {
    let (mut h, dir) = harness("file");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let g = b0
        .polygons()
        .iter()
        .next()
        .expect("the sample has a pour")
        .clone();
    // select the sample's pour through the model (its copper is on the bottom side)
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), vec![g.id.into()]);
    h.run();
    retype(&mut h, &g.name, "GROUND");
    press(&mut h, "Remove Dead Copper");
    retype(&mut h, "0mm", "0.2mm");
    let _ = view;
    let q = poly(&h, g.id);
    assert_eq!(q.name, "GROUND");
    assert_eq!(
        q.settings.remove_dead_copper,
        !g.settings.remove_dead_copper
    );
    let model = board(&h);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let bq = back.polygons().iter().next().unwrap().clone();
    let mq = model.polygon(g.id).unwrap().clone();
    assert_eq!(
        (bq.name, bq.net.is_some(), bq.settings, bq.outline, bq.fill),
        (mq.name, mq.net.is_some(), mq.settings, mq.outline, mq.fill)
    );
}
