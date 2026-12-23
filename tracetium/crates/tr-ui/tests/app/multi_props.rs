//! QUEUE Q-026 (UX baseline 6b / 8b / 8c): Properties of a multi-selection – several free fills (Rotation, Layer, Net,
//! Locked), several free board strings (Text, Text Height, Stroke Width, Rotation, Mirror, Layer) and several sheet text
//! strings (Text, Rotation) – mixed values show "*", one change is ONE undo step for all, saved and read back.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const SCH: &str = "Child.SchDoc";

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

fn save(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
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

fn open(tag: &str, doc: &str) -> (std::path::PathBuf, Harness<'static, TracetiumApp>) {
    let dir = std::env::temp_dir().join(format!("tr-ui-multi-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (dir, h)
}

#[test]
fn several_fills_share_rotation_layer_net_locked() {
    let (dir, mut h) = open("fills", DOC);
    let (a, b) = {
        let ed = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(DOC)
            .unwrap();
        ed.edit_with("Place Fill", |bb| {
            let top = tr_model::Layer::Copper(0);
            let a = bb.add_fill(top, p(250.0, 1000.0), p(450.0, 1100.0), 0.0, None);
            let b = bb.add_fill(top, p(500.0, 1000.0), p(700.0, 1100.0), 30.0, None);
            (a, b)
        })
    };
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.into(), vec![a.into(), b.into()]);
    h.run();
    assert!(h.query_by_label("2 objects selected").is_some());
    // Rotation differs: "*"; typing 45 sets both in one undo step
    let d0 = depth(&mut h);
    retype(&mut h, "*", "45");
    let bd = board(&h);
    assert_eq!(bd.fills().get(a).unwrap().rotation, 45.0);
    assert_eq!(bd.fills().get(b).unwrap().rotation, 45.0);
    assert_eq!(depth(&mut h), d0 + 1, "one undo step for both");
    // now equal: the field shows 45
    assert!(h
        .query_all(by().role(Role::TextInput))
        .any(|n| n.value().as_deref() == Some("45")));
    // Layer Top → Bottom for both
    let top = bd.stackup().layer_name(tr_model::Layer::Copper(0));
    let bottom = bd.stackup().layer_name(tr_model::Layer::Copper(1));
    pick(&mut h, &top, &bottom);
    let bd = board(&h);
    assert!([a, b]
        .iter()
        .all(|f| bd.fills().get(*f).unwrap().layer == tr_model::Layer::Copper(1)));
    // Net: give one fill a net first → mixed "*", then pick a net for both
    let net = bd.nets().iter().next().unwrap().clone();
    {
        let ed = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(DOC)
            .unwrap();
        let nid = net.id;
        ed.edit_with("Net", move |bb| bb.fill_mut(a).unwrap().net = Some(nid));
    }
    h.run();
    pick(&mut h, "*", &net.name);
    let bd = board(&h);
    assert!([a, b]
        .iter()
        .all(|f| bd.fills().get(*f).unwrap().net == Some(net.id)));
    // Locked: both on with one click
    let d1 = depth(&mut h);
    h.get_by_label("Locked").click();
    h.run();
    let bd = board(&h);
    assert!([a, b]
        .iter()
        .all(|f| bd.fills().get(*f).unwrap().flags.locked));
    assert_eq!(depth(&mut h), d1 + 1);
    // undo the lock (one step unlocks both)
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo();
    h.run();
    let bd = board(&h);
    assert!([a, b]
        .iter()
        .all(|f| !bd.fills().get(*f).unwrap().flags.locked));
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let saved: Vec<_> = back
        .fills()
        .iter()
        .map(|f| (f.rotation, f.layer, back.net_name(f.net).map(String::from)))
        .collect();
    assert_eq!(saved.len(), 2);
    assert!(
        saved
            .iter()
            .all(|s| *s == (45.0, tr_model::Layer::Copper(1), Some(net.name.clone()))),
        "{saved:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn several_free_strings_share_text_height_rotation_mirror_layer() {
    let (dir, mut h) = open("strings", DOC);
    let (a, b) = {
        let ed = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(DOC)
            .unwrap();
        ed.edit_with("Place String", |bb| {
            let ov = tr_model::Layer::Overlay(tr_model::Side::Top);
            let a = bb.add_text(ov, p(300.0, 1000.0), mm(1.5), "ALPHA");
            let b = bb.add_text(ov, p(300.0, 1150.0), mm(2.0), "BETA");
            // the builder's default stroke width is not on the file grid (Place › String snaps it)
            for t in [a, b] {
                let x = bb.text_mut(t).unwrap();
                x.stroke_width =
                    tr_model::units::from_refeda(tr_model::units::to_refeda(x.stroke_width));
            }
            (a, b)
        })
    };
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.into(), vec![a.into(), b.into()]);
    h.run();
    let t = |h: &Harness<'static, TracetiumApp>, id| board(h).texts().get(id).unwrap().clone();
    // Text and Text Height differ ("*" twice): the first "*" field is Text
    let d0 = depth(&mut h);
    retype(&mut h, "*", "REV-D");
    assert_eq!(t(&h, a).text, "REV-D");
    assert_eq!(t(&h, b).text, "REV-D");
    assert_eq!(depth(&mut h), d0 + 1);
    // Text Height (still mixed) → 1.2 mm for both
    retype(&mut h, "*", "1.2mm");
    let h12 = tr_model::units::from_refeda(tr_model::units::to_refeda(mm(1.2)));
    assert_eq!(t(&h, a).height, h12, "snapped to the file resolution");
    assert_eq!(t(&h, b).height, h12);
    // Rotation 0 → 90
    retype(&mut h, "0", "90");
    assert_eq!((t(&h, a).rotation, t(&h, b).rotation), (90.0, 90.0));
    // Mirror on for both
    h.get_by_label("Mirror").click();
    h.run();
    assert!(t(&h, a).mirrored && t(&h, b).mirrored);
    // Layer Top Overlay → Bottom Overlay
    let bd = board(&h);
    let to = bd
        .stackup()
        .layer_name(tr_model::Layer::Overlay(tr_model::Side::Top));
    let bo = bd
        .stackup()
        .layer_name(tr_model::Layer::Overlay(tr_model::Side::Bottom));
    pick(&mut h, &to, &bo);
    assert_eq!(
        t(&h, a).layer,
        tr_model::Layer::Overlay(tr_model::Side::Bottom)
    );
    assert_eq!(
        t(&h, b).layer,
        tr_model::Layer::Overlay(tr_model::Side::Bottom)
    );
    assert_eq!(depth(&mut h), d0 + 5, "five edits, five undo steps");
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let saved: Vec<_> = back
        .texts()
        .iter()
        .filter(|x| x.component.is_none() && x.text == "REV-D")
        .map(|x| (x.height, x.rotation, x.mirrored, x.layer))
        .collect();
    assert_eq!(saved.len(), 2, "{saved:?}");
    assert!(saved.iter().all(|s| *s
        == (
            h12,
            90.0,
            true,
            tr_model::Layer::Overlay(tr_model::Side::Bottom)
        )));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn several_sheet_text_strings_share_text_and_rotation() {
    let (dir, mut h) = open("sheet", SCH);
    let ids = {
        let ed = h.state_mut().project.as_mut().unwrap().editor(SCH).unwrap();
        let mk = |t: &str, x: f64| {
            let mut o = tr_model::sch::SchObject::new(
                tr_model::sch::SchId(0),
                tr_model::sch::SchKind::Label,
            );
            o.props.set("RECORD", "4");
            o.location = Point::new(mil(x), mil(6000.0));
            o.text = t.into();
            o.props.set("Text", t);
            o
        };
        vec![
            ed.add(mk("ONE", 1000.0), "Place"),
            ed.add(mk("TWO", 2000.0), "Place"),
        ]
    };
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(SCH.into(), ids.clone());
    h.run();
    assert!(h.query_by_label("2 objects selected").is_some());
    retype(&mut h, "*", "NOTE");
    let txt = |h: &Harness<'static, TracetiumApp>| -> Vec<String> {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets[SCH].as_ref().unwrap();
        ids.iter()
            .map(|i| ed.sheet.get(*i).unwrap().text.clone())
            .collect()
    };
    assert_eq!(txt(&h), ["NOTE", "NOTE"]);
    assert_eq!(
        h.state().project.as_ref().unwrap().sheets[SCH]
            .as_ref()
            .unwrap()
            .undo_label(),
        Some("Change Text")
    );
    pick(&mut h, "0 Degrees", "90 Degrees");
    let p = h.state().project.as_ref().unwrap();
    let ed = p.sheets[SCH].as_ref().unwrap();
    assert!(ids
        .iter()
        .all(|i| ed.sheet.get(*i).unwrap().orientation == 1));
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(SCH));
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(SCH)).unwrap();
    let notes: Vec<u8> = back
        .objects
        .iter()
        .filter(|o| o.kind == tr_model::sch::SchKind::Label && o.text == "NOTE")
        .map(|o| o.orientation)
        .collect();
    assert_eq!(notes, [1, 1], "saved and read back");
    let _ = std::fs::remove_dir_all(&dir);
}
