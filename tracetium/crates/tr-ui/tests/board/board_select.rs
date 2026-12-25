//! Edit › Select › All on Layer / Free Objects / All Locked / Off Grid Pads / Toggle Selection (Q-373) and Edit ›
//! Deselect (Q-385): every command with the exact list of what is selected after it.
use super::board_arrange::{click, harness, lb, pt, select};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::{mil, Contour, Hole, Layer, ObjectId, PadShape, Rect, Side};
use tr_ui::{AreaMode, PickCmd, TracetiumApp};

type H = Harness<'static, TracetiumApp>;
const DOC: &str = "Demo.PcbDoc";
const TOP: Layer = Layer::Copper(0);
const BOTTOM: Layer = Layer::Copper(1);

/// The objects of the test board by name.
struct Parts(Vec<(&'static str, ObjectId)>);

impl Parts {
    fn id(&self, name: &str) -> ObjectId {
        self.0.iter().find(|(n, _)| *n == name).unwrap().1
    }
    fn ids(&self, names: &[&str]) -> Vec<ObjectId> {
        names.iter().map(|n| self.id(n)).collect()
    }
}

/// An empty board but for: C1 (top, with one pad off the grid), C2 (bottom, locked), and free objects in a row at
/// y = 800 mil, x = 200, 300 … mil. The snap grid is 0.1 mm, so the pads are placed in mm.
fn board(tag: &str) -> (H, Parts) {
    let (mut h, _) = harness(&format!("select-{tag}"));
    let mm = |x: f64, y: f64| tr_model::Point::new(tr_model::units::mm(x), tr_model::units::mm(y));
    let square = PadShape::rect(mil(30.0), mil(30.0));
    let parts = lb(&mut h).ed.edit_with("Test board", |b| {
        let old: Vec<ObjectId> = (b.board().components().iter().map(|x| x.id.into()))
            .chain(b.board().pads().iter().map(|x| x.id.into()))
            .chain(b.board().vias().iter().map(|x| x.id.into()))
            .chain(b.board().tracks().iter().map(|x| x.id.into()))
            .chain(b.board().texts().iter().map(|x| x.id.into()))
            .chain(b.board().regions().iter().map(|x| x.id.into()))
            .chain(b.board().polygons().iter().map(|x| x.id.into()))
            .collect();
        for id in old {
            b.remove(id);
        }
        let mut v: Vec<(&'static str, ObjectId)> = Vec::new();
        let c1 = b.add_component("C1", "X", mm(10.0, 10.0), 0.0, Side::Top);
        v.push(("C1", c1.into()));
        let on = b.add_smd_pad(Some(c1), "1", mm(10.0, 10.0), TOP, square.clone(), None);
        v.push(("C1-1", on.into()));
        let off = b.add_smd_pad(Some(c1), "2", mm(12.03, 10.0), TOP, square.clone(), None);
        v.push(("C1-2", off.into()));
        let c2 = b.add_component("C2", "X", mm(20.0, 10.0), 0.0, Side::Bottom);
        b.add_smd_pad(Some(c2), "1", mm(20.0, 10.0), BOTTOM, square.clone(), None);
        b.component_mut(c2).unwrap().locked = true;
        v.push(("C2", c2.into()));

        let row = |k: usize| pt(200.0 + 100.0 * k as f64, 800.0);
        let along = |k: usize| (row(k), row(k) + pt(40.0, 0.0));
        let (p, q) = along(0);
        v.push(("track top", b.add_track(TOP, p, q, mil(10.0), None).into()));
        let (p, q) = along(1);
        let t = b.add_track(BOTTOM, p, q, mil(10.0), None);
        b.track_mut(t).unwrap().flags.locked = true;
        v.push(("track bottom", t.into()));
        v.push(("via", b.add_via(row(2), mil(24.0), mil(12.0), None).into()));
        let at = mm(20.0, 25.0);
        let pad = b.add_smd_pad(None, "T", at, TOP, square.clone(), None);
        v.push(("pad top", pad.into()));
        let pad = b.add_smd_pad(None, "B", mm(23.05, 25.0), BOTTOM, square.clone(), None);
        v.push(("pad bottom", pad.into()));
        let hole = Hole::round(mil(20.0), true);
        let pad = b.add_th_pad(None, "M", mm(26.0, 25.0), square, hole, None);
        v.push(("pad through", pad.into()));
        let area = Contour::rect(Rect::new(pt(1200.0, 100.0), pt(1400.0, 300.0)));
        let pour = b.add_polygon("P", TOP, area, None, Default::default());
        v.push(("pour top", pour.into()));
        Parts(v)
    });
    h.run();
    (h, parts)
}

fn selected(h: &H) -> Vec<ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    let mut v = p.board_selection.get(DOC).cloned().unwrap_or_default();
    v.sort();
    v
}

fn assert_selected(h: &H, parts: &Parts, names: &[&str]) {
    let of = |ids: Vec<ObjectId>| -> Vec<String> {
        let name = |id: &ObjectId| parts.0.iter().find(|(_, i)| i == id).map(|(n, _)| *n);
        ids.iter()
            .map(|id| name(id).map_or(format!("{id:?}"), str::to_string))
            .collect()
    };
    let mut want = parts.ids(names);
    want.sort();
    assert_eq!(of(selected(h)), of(want));
}

fn open(h: &mut H, submenu: &str) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label(&format!("{submenu} ⏵")).click();
    h.run();
}

fn menu(h: &mut H, submenu: &str, item: &str) {
    open(h, submenu);
    h.get_by_label(item).click();
    h.run();
}

fn enabled(h: &H, item: &str) -> bool {
    !h.get_by_label(item).accesskit_node().is_disabled()
}

fn current(h: &mut H, layer: Layer) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.layers.get_mut(DOC).unwrap().current = Some(layer);
    h.run();
}

fn drag(h: &mut H, a: tr_model::Point, b: tr_model::Point) {
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let (from, to) = (view.to_screen(a), view.to_screen(b));
    h.hover_at(from);
    h.run();
    let press = |h: &mut H, pos, pressed| {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    };
    press(h, from, true);
    h.step();
    for k in 1..=8 {
        let at = from + (to - from) * (k as f32 / 8.0);
        h.event(egui::Event::PointerMoved(at));
        h.step();
    }
    press(h, to, false);
    h.run();
}

fn right_click(h: &mut H, at: tr_model::Point) {
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let pos = view.to_screen(at);
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn last_message(h: &H) -> &str {
    h.state().messages.last().map_or("", String::as_str)
}

#[test]
fn all_on_layer_takes_the_objects_of_the_current_layer() {
    let (mut h, parts) = board("layer");
    let depth = lb(&mut h).ed.undo_depth();
    select(&mut h, &[parts.id("via")]);
    menu(&mut h, "Select", "All on Layer");
    assert_selected(&h, &parts, &["C1", "track top", "pad top", "pour top"]);
    assert_eq!(
        last_message(&h),
        "Select All on Layer: 4 object(s) selected on Top Layer"
    );
    current(&mut h, BOTTOM);
    menu(&mut h, "Select", "All on Layer");
    assert_selected(&h, &parts, &["C2", "track bottom", "pad bottom"]);
    current(&mut h, Layer::MultiLayer);
    menu(&mut h, "Select", "All on Layer");
    assert_selected(&h, &parts, &["via", "pad through"]);
    assert_eq!(lb(&mut h).ed.undo_depth(), depth, "no undo step");
}

const FREE: [&str; 7] = [
    "track top",
    "track bottom",
    "via",
    "pad top",
    "pad bottom",
    "pad through",
    "pour top",
];

#[test]
fn free_objects_are_everything_but_components() {
    let (mut h, parts) = board("free");
    select(&mut h, &[parts.id("C1")]);
    menu(&mut h, "Select", "Free Objects");
    assert_selected(&h, &parts, &FREE);
}

#[test]
fn a_hidden_layer_keeps_its_objects_out() {
    let (mut h, parts) = board("hidden");
    let p = h.state_mut().project.as_mut().unwrap();
    p.layers.get_mut(DOC).unwrap().hidden.insert(BOTTOM);
    h.run();
    menu(&mut h, "Select", "Free Objects");
    assert_selected(
        &h,
        &parts,
        &["track top", "via", "pad top", "pad through", "pour top"],
    );
}

#[test]
fn all_locked_and_the_selection_filter() {
    let (mut h, parts) = board("locked");
    menu(&mut h, "Select", "All Locked");
    assert_selected(&h, &parts, &["C2", "track bottom"]);
    // Tracks off
    h.state_mut().sel_filter.set_board(2, false);
    menu(&mut h, "Select", "All Locked");
    assert_selected(&h, &parts, &["C2"]);
    assert_eq!(
        last_message(&h),
        "Select All Locked: 1 object(s) selected; 1 more kept out by the filter"
    );
}

#[test]
fn off_grid_pads_ask_the_snap_grid_of_the_board() {
    let (mut h, parts) = board("grid");
    menu(&mut h, "Select", "Off Grid Pads");
    assert_selected(&h, &parts, &["C1-2", "pad bottom"]);
}

#[test]
fn toggle_selection_adds_and_takes_out_until_escape() {
    let (mut h, parts) = board("toggle");
    select(&mut h, &[parts.id("C1")]);
    menu(&mut h, "Select", "Toggle Selection");
    assert_eq!(h.state().pick_cmd, Some(PickCmd::ToggleSelection));
    assert!(h
        .query_by_label_contains("Toggle Selection · click an object")
        .is_some());
    let track = pt(220.0, 800.0);
    click(&mut h, track);
    assert_selected(&h, &parts, &["C1", "track top"]);
    click(&mut h, pt(400.0, 800.0));
    assert_selected(&h, &parts, &["C1", "track top", "via"]);
    click(&mut h, track);
    assert_selected(&h, &parts, &["C1", "via"]);
    // a click beside everything changes nothing, a frame adds and moves nothing
    click(&mut h, pt(100.0, 1100.0));
    assert_selected(&h, &parts, &["C1", "via"]);
    let depth = lb(&mut h).ed.undo_depth();
    drag(&mut h, pt(220.0, 800.0), pt(190.0, 780.0));
    assert_selected(&h, &parts, &["C1", "track top", "via"]);
    assert_eq!(lb(&mut h).ed.undo_depth(), depth);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().pick_cmd, None);
    assert_selected(&h, &parts, &["C1", "track top", "via"]);
    click(&mut h, track);
    assert_selected(&h, &parts, &["track top"]);
}

#[test]
fn deselect_on_layer_and_free_objects() {
    let (mut h, parts) = board("deselect");
    let some = ["C1", "C2", "track top", "track bottom", "via", "pour top"];
    select(&mut h, &parts.ids(&some));
    // the Selection Filter does not keep an object selected
    h.state_mut().sel_filter.set_board(2, false);
    menu(&mut h, "Deselect", "All on Layer");
    assert_selected(&h, &parts, &["C2", "track bottom", "via"]);
    assert_eq!(
        last_message(&h),
        "Deselect All on Layer: 3 object(s) taken out, 3 stay selected"
    );
    menu(&mut h, "Deselect", "Free Objects");
    assert_selected(&h, &parts, &["C2"]);
}

#[test]
fn deselect_inside_and_outside_area() {
    let (mut h, parts) = board("area");
    let some = ["C1", "track top", "track bottom", "via", "pour top"];
    let corners = (pt(180.0, 850.0), pt(350.0, 750.0));
    select(&mut h, &parts.ids(&some));
    menu(&mut h, "Deselect", "Inside Area");
    drag(&mut h, corners.0, corners.1);
    assert_selected(&h, &parts, &["C1", "via", "pour top"]);
    assert_eq!(h.state().area_mode, None, "one frame ends the command");

    select(&mut h, &parts.ids(&some));
    menu(&mut h, "Deselect", "Outside Area");
    drag(&mut h, corners.0, corners.1);
    assert_selected(&h, &parts, &["track top", "track bottom"]);
}

#[test]
fn the_right_click_menu_deselects() {
    let (mut h, parts) = board("context");
    select(&mut h, &parts.ids(&["C1", "track top", "via"]));
    let track = pt(220.0, 800.0);
    right_click(&mut h, track);
    h.get_by_label("Deselect ⏵").click();
    h.run();
    h.get_by_label("Free Objects").click();
    h.run();
    h.run();
    assert_selected(&h, &parts, &["C1"]);
    right_click(&mut h, track);
    h.get_by_label("Deselect ⏵").click();
    h.run();
    h.get_by_label("Inside Area").click();
    h.run();
    h.run();
    assert_eq!(h.state().area_mode, Some(AreaMode::DeselectInside));
    // a right-click ends the waiting area and opens no menu
    right_click(&mut h, track);
    assert_eq!(h.state().area_mode, None);
    assert!(h.query_by_label("Deselect ⏵").is_none());
    assert_selected(&h, &parts, &["C1"]);
}

/// Escape, a right-click and another document end a waiting area; the next drag is a plain one again.
#[test]
fn a_waiting_area_ends() {
    let (mut h, parts) = board("wait");
    for item in ["Inside Area", "Outside Area", "Touching Rectangle"] {
        menu(&mut h, "Select", item);
        assert!(h.state().area_mode.is_some());
        assert!(h
            .query_by_label_contains(&format!("Select {item} · drag"))
            .is_some());
        h.key_press(egui::Key::Escape);
        h.run();
        assert_eq!(h.state().area_mode, None, "{item}: Escape");
        menu(&mut h, "Select", item);
        right_click(&mut h, pt(100.0, 1100.0));
        assert_eq!(h.state().area_mode, None, "{item}: right-click");
    }
    select(&mut h, &[parts.id("C1")]);
    for (submenu, item) in [
        ("Select", "Outside Area"),
        ("Deselect", "Inside Area"),
        ("Select", "Toggle Selection"),
    ] {
        h.state_mut().open_document(DOC);
        h.run();
        menu(&mut h, submenu, item);
        assert!(h.state().area_mode.is_some() || h.state().pick_cmd.is_some());
        h.state_mut().open_document("Child.SchDoc");
        h.run();
        assert_eq!(h.state().area_mode, None, "{item}: another document");
        assert_eq!(h.state().pick_cmd, None, "{item}: another document");
    }
}

#[test]
fn what_cannot_run_is_off() {
    let (mut h, parts) = board("off");
    select(&mut h, &[]);
    open(&mut h, "Deselect");
    for item in [
        "All on Layer",
        "Free Objects",
        "Inside Area",
        "Outside Area",
    ] {
        assert!(!enabled(&h, item), "nothing selected: {item}");
    }
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    select(&mut h, &[parts.id("C1")]);
    h.state_mut().open_document("Child.SchDoc");
    h.run();
    open(&mut h, "Select");
    let board_only = [
        "All on Layer",
        "Free Objects",
        "All Locked",
        "Off Grid Pads",
        "Toggle Selection",
    ];
    for item in board_only {
        assert!(!enabled(&h, item), "a sheet in front: {item}");
    }
    assert!(enabled(&h, "Inside Area"), "works on a sheet");
}
