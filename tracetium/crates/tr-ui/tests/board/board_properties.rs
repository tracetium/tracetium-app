//! Owner click-test #4 item 2 on the board: the PCB Properties panel edits a component (X / Y in mm, Rotation, Top /
//! Bottom), a free track (Width, Layer, Net), a via (Diameter, Hole Size) and a multi-selection of tracks (common
//! Width, mixed = "*"), a component's Designator / Comment (writer v4); every change is one undo step; File › Save writes them (PcbDoc writer v3) and the file reads
//! back with the same values.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::mm;
use tr_model::{ObjectId, Side};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-bprops-{}-{:?}",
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

fn select(h: &mut Harness<'static, TracetiumApp>, ids: Vec<ObjectId>) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.into(), ids);
    h.run();
}

/// What the panel shows for a length (same format as the app).
fn mm_text(c: i64) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mm", if s == "-0" { "0" } else { s })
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

#[test]
fn board_properties_edit_save_and_read_back() {
    let (mut h, dir) = harness();
    let b0 = board(&h);
    let org = b0.origin();
    // component: X → +2 mm, Rotation → +90, Layer → Bottom
    let c = b0
        .components()
        .iter()
        .next()
        .expect("sample has a component")
        .clone();
    select(&mut h, vec![c.id.into()]);
    let d0 = depth(&mut h);
    let x_new = c.position.x - org.x + mm(2.0);
    retype(&mut h, &mm_text(c.position.x - org.x), &mm_text(x_new));
    let c1 = board(&h).component(c.id).unwrap().clone();
    // typed lengths snap to the file resolution (0.0001 mil)
    let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    assert_eq!(c1.position.x, org.x + g(x_new), "X moved by 2 mm");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    let rot_old = format!("{}", c.rotation.round() as i64);
    let rot_new = (c.rotation + 90.0).rem_euclid(360.0);
    retype(&mut h, &rot_old, &format!("{rot_new}"));
    let c2 = board(&h).component(c.id).unwrap().clone();
    assert!(
        (c2.rotation - rot_new).abs() < 1e-6,
        "rotation {} vs {rot_new}",
        c2.rotation
    );
    let side_txt = if c.side == Side::Top {
        "Top Layer"
    } else {
        "Bottom Layer"
    };
    let other = if c.side == Side::Top {
        "Bottom Layer"
    } else {
        "Top Layer"
    };
    pick(&mut h, side_txt, other);
    assert_ne!(board(&h).component(c.id).unwrap().side, c.side, "flipped");
    assert_eq!(depth(&mut h), d0 + 3);
    // free track: Width → 0.5 mm, Layer → the other outer layer, Net → another net
    let t = b0
        .tracks()
        .iter()
        .find(|t| t.component.is_none() && !t.flags.polygon_fill)
        .expect("sample has a free track")
        .clone();
    select(&mut h, vec![t.id.into()]);
    retype(&mut h, &mm_text(t.width), "0.5mm");
    assert_eq!(board(&h).track(t.id).unwrap().width, g(mm(0.5)));
    let n_cu = b0.copper_count();
    let other_layer = if t.layer == tr_model::Layer::Copper(0) {
        tr_model::Layer::Copper(n_cu - 1)
    } else {
        tr_model::Layer::Copper(0)
    };
    pick(
        &mut h,
        &b0.stackup().layer_name(t.layer),
        &b0.stackup().layer_name(other_layer),
    );
    assert_eq!(board(&h).track(t.id).unwrap().layer, other_layer);
    let new_net = b0
        .nets()
        .iter()
        .find(|n| Some(n.id) != t.net)
        .expect("another net")
        .clone();
    pick(
        &mut h,
        b0.net_name(t.net).unwrap_or("No Net"),
        &new_net.name,
    );
    assert_eq!(board(&h).track(t.id).unwrap().net, Some(new_net.id));
    // via: Diameter + Hole Size
    let v = b0.vias().iter().next().expect("sample has a via").clone();
    select(&mut h, vec![v.id.into()]);
    retype(&mut h, &mm_text(v.diameter), "1.2mm");
    retype(&mut h, &mm_text(v.hole), "24mil");
    let v1 = board(&h).via(v.id).unwrap().clone();
    assert_eq!(
        (v1.diameter, v1.hole),
        (g(mm(1.2)), tr_model::units::mil(24.0))
    );
    // a rotation that is not a multiple of 90° is applied since R20261102T1725 (snapped to the file resolution);
    // Undo restores the part exactly (snapshot step)
    select(&mut h, vec![c.id.into()]);
    let before45 = board(&h);
    let r_now = before45.component(c.id).unwrap().rotation;
    retype(&mut h, &format!("{}", r_now.round() as i64), "45");
    assert_eq!(board(&h).component(c.id).unwrap().rotation, 45.0);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo();
    h.run();
    assert_eq!(board(&h).component(c.id), before45.component(c.id));
    // multi-selection: every free track – mixed widths show "*", a typed width applies to all as one step
    let free: Vec<ObjectId> = board(&h)
        .tracks()
        .iter()
        .filter(|t| t.component.is_none() && !t.flags.polygon_fill)
        .map(|t| t.id.into())
        .collect();
    if free.len() >= 2 {
        select(&mut h, free.clone());
        let widths: std::collections::BTreeSet<i64> = free
            .iter()
            .map(|i| board(&h).track(tr_model::TrackId(i.0)).unwrap().width)
            .collect();
        let shown = if widths.len() == 1 {
            mm_text(*widths.iter().next().unwrap())
        } else {
            "*".into()
        };
        let d1 = depth(&mut h);
        retype(&mut h, &shown, "0.3mm");
        assert_eq!(depth(&mut h), d1 + 1, "one undo step for all");
        for i in &free {
            assert_eq!(
                board(&h).track(tr_model::TrackId(i.0)).unwrap().width,
                g(mm(0.3))
            );
        }
    }
    // undo / redo of the last step
    let before = board(&h);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo();
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .redo();
    assert_eq!(board(&h).tracks().len(), before.tracks().len());
    // component Designator / Comment typed (writer v4): one undo step each, the texts follow
    select(&mut h, vec![c.id.into()]);
    let d1 = depth(&mut h);
    retype(&mut h, &c.designator, "R7");
    retype(&mut h, &c.comment, "4k7");
    assert_eq!(depth(&mut h), d1 + 2, "one undo step per field");
    let ct = board(&h).component(c.id).unwrap().clone();
    assert_eq!((ct.designator.as_str(), ct.comment.as_str()), ("R7", "4k7"));
    assert!(board(&h)
        .texts()
        .iter()
        .any(|t| t.component == Some(c.id) && t.text == "R7"));
    assert_eq!(
        h.state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(DOC)
            .unwrap()
            .undo_label(),
        Some("Change Comment")
    );
    // Rotation by an angle that is not a 90° step (R20261102T1725): coordinates snapped to the file resolution,
    // one undo step, saved
    let r0 = board(&h).component(c.id).unwrap().rotation;
    let r_new = (r0 + 30.5).rem_euclid(360.0);
    let d2 = depth(&mut h);
    retype(
        &mut h,
        &format!("{}", r0.round() as i64),
        &format!("{r_new}"),
    );
    assert!((board(&h).component(c.id).unwrap().rotation - r_new).abs() < 1e-6);
    assert_eq!(depth(&mut h), d2 + 1);
    // File › Save → read the written file back
    let edited = board(&h);
    let msg = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(DOC)
        .unwrap();
    let path = dir.join(DOC);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", &std::fs::read(&path).unwrap())
        .unwrap_or_else(|e| panic!("{msg}: {e}"));
    let bc = back.component(c.id).expect("same ids – no record added");
    assert_eq!(bc.side, edited.component(c.id).unwrap().side);
    assert_eq!(bc.position, edited.component(c.id).unwrap().position);
    assert_eq!((bc.designator.as_str(), bc.comment.as_str()), ("R7", "4k7"));
    assert!((bc.rotation - edited.component(c.id).unwrap().rotation).abs() < 1e-9);
    for p in edited.pads().iter().filter(|p| p.component == Some(c.id)) {
        assert_eq!(
            back.pad(p.id).unwrap().position,
            p.position,
            "pad saved at the snapped position"
        );
    }
    let bt = back.track(t.id).unwrap();
    let et = edited.track(t.id).unwrap();
    assert_eq!(
        (bt.width, bt.layer, bt.net),
        (g(et.width), et.layer, et.net)
    );
    let bv = back.via(v.id).unwrap();
    assert_eq!(
        (bv.diameter, bv.hole),
        (g(mm(1.2)), g(tr_model::units::mil(24.0)))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-099: a FREE pad takes its net in Properties › Net (one undo step "Change Pad Net"), the net is written
/// into the pad's record and read back; a component's pad shows its net as text only (it comes from the schematic).
#[test]
fn free_pad_net_is_edited_saved_and_read_back() {
    let (mut h, dir) = harness();
    let b0 = board(&h);
    let free = b0
        .pads()
        .iter()
        .find(|p| p.component.is_none())
        .expect("the sample board has a free pad")
        .clone();
    let old = b0.net_name(free.net).unwrap_or("No Net").to_string();
    let other = b0
        .nets()
        .iter()
        .find(|n| Some(n.id) != free.net)
        .expect("another net")
        .clone();
    let d0 = depth(&mut h);
    select(&mut h, vec![free.id.into()]);
    pick(&mut h, &old, &other.name);
    let b1 = board(&h);
    assert_eq!(b1.pad(free.id).unwrap().net, Some(other.id));
    assert_eq!(depth(&mut h), d0 + 1);
    assert_eq!(
        h.state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(DOC)
            .unwrap()
            .undo_label(),
        Some("Change Pad Net")
    );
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
    let p = back
        .pads()
        .iter()
        .find(|p| p.component.is_none() && p.position == free.position)
        .expect("the free pad is in the file");
    assert_eq!(back.net_name(p.net), Some(other.name.as_str()));
    // a component's pad: no net picker
    let cp = b1.pads().iter().find(|p| p.component.is_some()).unwrap();
    let shown = b1.net_name(cp.net).unwrap_or("No Net").to_string();
    select(&mut h, vec![cp.id.into()]);
    assert!(
        !h.query_all(by().role(Role::ComboBox))
            .any(|n| n.value().as_deref() == Some(shown.as_str())),
        "the net of a component's pad is not edited here"
    );
}
