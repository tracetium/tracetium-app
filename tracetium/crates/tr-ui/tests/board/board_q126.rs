//! Q-126 (Q-109 leftovers): Properties of several free regions at once – Kind, Cavity Height, Layer, Net and Locked
//! shared by the selection (mixed values "*"), every edit ONE undo step for all of them, saved → reopened equal.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_model::{Layer, ObjectId, RegionKind};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[ObjectId]) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), ids.to_vec());
    h.run_steps(6);
    h.run_steps(6);
}

fn combo(h: &Harness<'static, TracetiumApp>, value: &str) -> bool {
    h.query_all(by().role(Role::ComboBox))
        .any(|n| n.value().as_deref() == Some(value))
}

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run_steps(6);
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    h.run_steps(6);
    h.run_steps(6);
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run_steps(6);
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run_steps(6);
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run_steps(6);
    h.key_press(egui::Key::Enter);
    h.run_steps(6);
    h.run_steps(6);
}

fn save_and_compare(h: &mut Harness<'static, TracetiumApp>, dir: &std::path::Path) {
    let model = board(h);
    h.get_by_label("File").click();
    h.run_steps(6);
    h.get_by_label("Save  Ctrl+S").click();
    h.run_steps(6);
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model),
        None
    );
}

fn square(x: f64, y: f64) -> tr_model::Shape {
    let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
    tr_model::Shape::new(
        tr_model::Contour::from_points([
            Point::new(g(x), g(y)),
            Point::new(g(x + 2.0), g(y)),
            Point::new(g(x + 2.0), g(y + 2.0)),
            Point::new(g(x), g(y + 2.0)),
        ])
        .cw(),
    )
}

#[test]
fn several_regions_share_their_properties() {
    let dir = std::env::temp_dir().join(format!("tr-ui-q126-regions-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(6);
    let top = Layer::Copper(0);
    let (a, b, c) = editor(&mut h).edit_with("Regions", move |bb| {
        (
            bb.add_region(top, square(12.0, 18.0), RegionKind::Copper, None),
            bb.add_region(top, square(15.0, 18.0), RegionKind::Copper, None),
            bb.add_region(top, square(18.0, 18.0), RegionKind::Cavity, None),
        )
    });
    h.run_steps(6);
    let reg = |h: &Harness<'static, TracetiumApp>, id| board(h).region(id).unwrap().clone();
    let depth = |h: &mut Harness<'static, TracetiumApp>| editor(h).undo_depth();
    // two copper regions: one form, Kind "Copper", Net picked once for both = one undo step
    select(&mut h, &[a.into(), b.into()]);
    assert!(h.query_by_label("2 objects selected").is_some());
    assert!(combo(&h, "Copper"), "Kind of both");
    let gnd = board(&h).net_by_name("GND").expect("sample GND").clone();
    let d0 = depth(&mut h);
    pick(&mut h, "No Net", "GND");
    assert_eq!(
        (reg(&h, a).net, reg(&h, b).net),
        (Some(gnd.id), Some(gnd.id))
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step for both");
    // Layer for both
    let tn = board(&h).stackup().layer_name(top);
    let bn = board(&h).stackup().layer_name(Layer::Copper(1));
    pick(&mut h, &tn, &bn);
    assert_eq!(
        (reg(&h, a).layer, reg(&h, b).layer),
        (Layer::Copper(1), Layer::Copper(1))
    );
    // Locked for both
    h.get_by_label("Locked").click();
    h.run_steps(6);
    assert!(reg(&h, a).flags.locked && reg(&h, b).flags.locked);
    assert_eq!(depth(&mut h), d0 + 3);
    // undo takes the lock back from both at once
    editor(&mut h).undo();
    h.run_steps(6);
    assert!(!reg(&h, a).flags.locked && !reg(&h, b).flags.locked);
    // copper + cavity: Kind "*", no Net row (not every region is copper); Kind → Cavity for both, then the shared
    // Cavity Height is typed once
    select(&mut h, &[a.into(), c.into()]);
    assert!(combo(&h, "*"), "mixed kinds show *");
    pick(&mut h, "*", "Cavity");
    assert_eq!(
        (reg(&h, a).kind, reg(&h, c).kind),
        (RegionKind::Cavity, RegionKind::Cavity)
    );
    assert_eq!(reg(&h, a).net, None, "a cavity has no net");
    h.run_steps(6);
    retype(&mut h, "0mm", "0.5mm");
    let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    assert_eq!(
        (reg(&h, a).cavity_height, reg(&h, c).cavity_height),
        (g(mm(0.5)), g(mm(0.5))),
        "on the file grid"
    );
    // mixed heights show "*"
    select(&mut h, &[a.into(), c.into()]);
    editor(&mut h).edit_with("Change Cavity Height", move |bb| {
        if let Some(x) = bb.region_mut(c) {
            x.cavity_height = mm(0.3);
        }
    });
    h.run_steps(6);
    h.run_steps(6);
    assert!(
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some("*")),
        "mixed cavity heights show *"
    );
    // back to copper for both (a cavity is not saved – Q-109), the file reads back equal
    pick(&mut h, "Cavity", "Copper");
    assert_eq!(
        (reg(&h, a).kind, reg(&h, c).kind),
        (RegionKind::Copper, RegionKind::Copper)
    );
    save_and_compare(&mut h, &dir);
    let _ = std::fs::remove_dir_all(&dir);
}
