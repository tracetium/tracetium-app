//! QUEUE Q-056 (P-schematic-0060): Place › Power Port GND / VCC place pre-assigned power ports (GND = Power Ground
//! pointing down, VCC = Bar pointing up); the Style of a placed power port is editable in Properties (11 styles, one
//! undo step) and saved; Tab-paused Place › Power Port has the Style too. Synthetic sample project.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-pwrstyle-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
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

fn ports(h: &Harness<'static, TracetiumApp>) -> Vec<SchObject> {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::PowerPort && !o.deleted)
        .cloned()
        .collect()
}

/// Pick `item` in the combo box showing `combo_value` (the popup entry nearest to the combo box).
fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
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

fn menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

#[test]
fn gnd_and_vcc_presets_and_style_in_properties() {
    let (mut h, dir) = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let n0 = ports(&h).len();
    // Place › Power Port GND: Power Ground (4), pointing down (orientation 3), name GND
    menu(&mut h, "Power Port GND");
    click(&mut h, at(2000.0, 1500.0));
    h.key_press(egui::Key::Escape);
    h.run();
    // Place › Power Port VCC: Bar (2), pointing up (orientation 1), name VCC
    menu(&mut h, "Power Port VCC");
    click(&mut h, at(2600.0, 1500.0));
    h.key_press(egui::Key::Escape);
    h.run();
    let ps = ports(&h);
    assert_eq!(ps.len(), n0 + 2);
    let gnd = ps
        .iter()
        .find(|o| o.location == Point::new(mil(2000.0), mil(1500.0)))
        .expect("GND placed");
    assert_eq!(
        (gnd.text.as_str(), gnd.style, gnd.orientation),
        ("GND", 4, 3)
    );
    assert_eq!(gnd.props.get("Style"), Some("4"));
    let vcc = ps
        .iter()
        .find(|o| o.location == Point::new(mil(2600.0), mil(1500.0)))
        .expect("VCC placed");
    assert_eq!(
        (vcc.text.as_str(), vcc.style, vcc.orientation),
        ("VCC", 2, 1)
    );
    let gid = gnd.id;
    // select the GND port on its third bar (130 mil below the hot spot): Properties › Style shows Power Ground
    click(&mut h, at(2000.0, 1370.0));
    assert_eq!(
        h.state().project.as_ref().unwrap().selection[DOC],
        vec![gid]
    );
    assert!(h.query_by_label("Style").is_some());
    pick(&mut h, "Power Ground", "Earth");
    let g = ports(&h).into_iter().find(|o| o.id == gid).unwrap();
    assert_eq!((g.style, g.props.get("Style")), (6, Some("6")));
    // one undo step back to Power Ground
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    let g = ports(&h).into_iter().find(|o| o.id == gid).unwrap();
    assert_eq!(g.style, 4);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(
        ports(&h).into_iter().find(|o| o.id == gid).unwrap().style,
        6
    );
    // saved: the file keeps Style=6 for GND and 2 for VCC
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    h.run();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let saved: Vec<(String, i32)> = sheet
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::PowerPort && (o.text == "GND" || o.text == "VCC"))
        .map(|o| (o.text.clone(), o.style))
        .collect();
    assert!(saved.contains(&("GND".into(), 6)), "{saved:?}");
    assert!(saved.contains(&("VCC".into(), 2)), "{saved:?}");
}

#[test]
fn paused_power_port_placement_has_the_style() {
    let (mut h, _dir) = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(1800.0, 1200.0));
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    h.key_press(egui::Key::O);
    h.run();
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.state().placement_paused);
    // factory style of Place › Power Port is Bar
    pick(&mut h, "Bar", "Signal Ground");
    assert_eq!(h.state().sheet_defaults.power_style, 5);
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, at(1800.0, 1200.0));
    let p = ports(&h)
        .into_iter()
        .find(|o| o.location == Point::new(mil(1800.0), mil(1200.0)))
        .expect("placed");
    assert_eq!(p.style, 5);
}

#[test]
fn multi_selection_style_shows_mixed_and_changes_all_in_one_step() {
    let (mut h, _dir) = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    menu(&mut h, "Power Port GND");
    click(&mut h, at(2000.0, 1500.0));
    h.key_press(egui::Key::Escape);
    h.run();
    menu(&mut h, "Power Port VCC");
    click(&mut h, at(2600.0, 1500.0));
    h.key_press(egui::Key::Escape);
    h.run();
    let ids: Vec<_> = ports(&h)
        .iter()
        .filter(|o| o.text == "GND" || o.text == "VCC")
        .filter(|o| o.location.y == mil(1500.0))
        .map(|o| o.id)
        .collect();
    assert_eq!(ids.len(), 2);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.to_string(), ids.clone());
    h.run();
    h.run();
    // GND (Power Ground) + VCC (Bar): the Style shows "*"; Wave applies to both as one undo step
    pick(&mut h, "*", "Wave");
    let st = |h: &Harness<'static, TracetiumApp>| -> Vec<i32> {
        ports(h)
            .into_iter()
            .filter(|o| ids.contains(&o.id))
            .map(|o| o.style)
            .collect()
    };
    assert_eq!(st(&h), vec![3, 3]);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    let mut back = st(&h);
    back.sort();
    assert_eq!(back, vec![2, 4]);
}

/// The record of the sample's power port on Child.SchDoc as an Off Sheet Connector with the stored `style`.
fn as_connector(h: &mut Harness<'static, TracetiumApp>, style: i32) -> SchObject {
    let id = ports(h)[0].id;
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
    ed.modify(id, "test", |o| {
        o.style = style;
        o.orientation = 0;
        o.props.remove("Orientation");
        o.props.set("Style", style.to_string());
        o.props.set("IsCrossSheetConnector", "T");
    });
    h.run();
    ports(h).into_iter().find(|o| o.id == id).unwrap()
}

/// QUEUE Q-400 step 2: Properties names an Off Sheet Connector and offers its two styles, not the power symbols.
#[test]
fn an_off_sheet_connector_has_its_own_name_and_styles() {
    let (mut h, _dir) = harness();
    let o = as_connector(&mut h, 7); // drawn as Left
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let chevron = view.to_screen(o.location + Point::new(mil(110.0), 0));
    click(&mut h, chevron);
    assert_eq!(
        h.state().project.as_ref().unwrap().selection[DOC],
        vec![o.id]
    );
    assert!(h.query_by_label("Off Sheet Connector").is_some());
    let now = |h: &Harness<'static, TracetiumApp>| {
        let c = ports(h).into_iter().find(|p| p.id == o.id).unwrap();
        (c.style, c.props.get("Style").map(str::to_string))
    };
    // the style it draws as is no change: the stored value stays
    pick(&mut h, "Left", "Left");
    assert_eq!(now(&h), (7, Some("7".into())));
    pick(&mut h, "Left", "Right");
    assert_eq!(now(&h), (1, Some("1".into())));
    pick(&mut h, "Right", "Left");
    assert_eq!(now(&h), (0, None));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(now(&h), (1, Some("1".into())));
}

/// A connector and a power port share no style: their selection offers none.
#[test]
fn a_connector_and_a_power_port_have_no_common_style() {
    let (mut h, _dir) = harness();
    let connector = as_connector(&mut h, 1).id;
    menu(&mut h, "Power Port GND");
    let view = h.state().project.as_ref().unwrap().views[DOC];
    click(&mut h, view.to_screen(Point::new(mil(2000.0), mil(1500.0))));
    h.key_press(egui::Key::Escape);
    h.run();
    let gnd = ports(&h).into_iter().find(|o| o.id != connector).unwrap();
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(DOC.into(), vec![connector, gnd.id]);
    h.run();
    assert!(h.query_by_label("2 objects selected").is_some());
    assert!(h.query_by_label("Style").is_none());
}

/// QUEUE Q-400 step 3: Place › Off Sheet Connector – Tab offers the name and the two styles, Space turns it, a typed
/// name counts up like that of a port, each click is one undo step.
#[test]
fn place_off_sheet_connector_from_the_menu() {
    let (mut h, dir) = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let before = ports(&h).len();
    menu(&mut h, "Off Sheet Connector");
    click(&mut h, at(1800.0, 1200.0));
    h.key_press(egui::Key::Space);
    h.run();
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.state().placement_paused);
    assert!(h.query_by_label("Off Sheet Connector").is_some());
    pick(&mut h, "Left", "Right");
    h.state_mut().sheet_defaults.off_sheet = Some("OS7".into());
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, at(2200.0, 1200.0));
    click(&mut h, at(2600.0, 1200.0));
    h.key_press(egui::Key::Escape);
    h.run();
    let placed: Vec<_> = ports(&h)[before..]
        .iter()
        .map(|o| {
            assert!(o.is_off_sheet_connector());
            (o.text.clone(), o.style, o.orientation)
        })
        .collect();
    assert_eq!(
        placed,
        [
            ("OffSheet1".into(), 0, 0),
            ("OS7".into(), 1, 1),
            ("OS8".into(), 1, 1)
        ]
    );
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
    assert_eq!(ed.undo_label(), Some("Place Off Sheet Connector"));
    p.save(DOC).unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let names: Vec<&str> = sheet
        .objects
        .iter()
        .filter(|o| o.is_off_sheet_connector())
        .map(|o| o.text.as_str())
        .collect();
    assert_eq!(names, ["OffSheet1", "OS7", "OS8"]);
    let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
    assert!(ed.undo());
    assert_eq!(ports(&h).len(), before + 2);
}
