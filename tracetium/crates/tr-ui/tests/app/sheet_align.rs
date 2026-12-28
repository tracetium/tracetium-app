//! Q-406 / Q-407: Edit › Align ⏵ and Edit › Move › Move Selection by X, Y… on a sheet – where the objects go, one undo
//! step each, wires stay and the message counts what that did, the windows, the keys, the right-click menu.
//! Synthetic sheet; the expected places are worked out by hand in the comments (mil).
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::sheet_align::{objects, Align, Axis, ITEMS, MOVE_NAME};
use tr_ui::TracetiumApp;

type H = Harness<'static, TracetiumApp>;
const DOC: &str = "Top.SchDoc";

/// A sheet with (10 mil units in the records):
/// A at (1000, 1000), body 900…1100 × 900…1100, pin 1 ends at (1300, 1000);
/// B at (2000, 1500), body 1900…2300 × 1400…1600, no pin;
/// C at (4000, 3000), body 3900…4100 × 2900…3100, no pin; a net label SIG at (2650, 2050);
/// a wire (1300, 1000) – (1300, 500) at the pin of A.
fn sheet(tag: &str) -> H {
    sheet_with(tag, &[])
}

fn sheet_with(tag: &str, more: &[&str]) -> H {
    let d = std::env::temp_dir().join(format!("tr-ui-align-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    let mut records = vec![
        "|RECORD=1|Location.X=100|Location.Y=100|CurrentPartId=1|PartCount=2|LibReference=A",
        "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=90|Location.Y=90|Corner.X=110|Corner.Y=110|Color=128",
        "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=110|Location.Y=100|PinLength=20|PinConglomerate=32|Designator=1|Name=1",
        "|RECORD=34|OwnerIndex=1|Location.X=60|Location.Y=120|Text=A_LONG_DESIGNATOR|Name=Designator|FontID=1",
        "|RECORD=1|Location.X=200|Location.Y=150|CurrentPartId=1|PartCount=2|LibReference=B",
        "|RECORD=14|OwnerIndex=5|OwnerPartId=1|Location.X=190|Location.Y=140|Corner.X=230|Corner.Y=160|Color=128",
        "|RECORD=1|Location.X=400|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=C",
        "|RECORD=14|OwnerIndex=7|OwnerPartId=1|Location.X=390|Location.Y=290|Corner.X=410|Corner.Y=310|Color=128",
        "|RECORD=25|Location.X=265|Location.Y=205|Text=SIG|Color=8388608",
        "|RECORD=27|LocationCount=2|X1=130|Y1=100|X2=130|Y2=50|Color=8388608",
    ];
    records.extend(more);
    tr_io_refeda::sample::write_schdoc_records(&d.join(DOC), &records).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h.state_mut().messages.clear(); // the beta notice of the editors
    h
}

fn ed(h: &mut H) -> &mut tr_edit::SheetEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.sheets.get_mut(DOC).unwrap().as_mut().unwrap()
}

/// The part drawn from library part `name`, else the first object of the kind named.
fn obj(h: &mut H, name: &str) -> SchObject {
    let s = &ed(h).sheet;
    let o = match name {
        "label" => s.of_kind(SchKind::NetLabel).next(),
        "wire" => s.of_kind(SchKind::Wire).next(),
        n => s
            .of_kind(SchKind::Component)
            .find(|o| o.props.get("LibReference") == Some(n)),
    };
    o.unwrap_or_else(|| panic!("{name}")).clone()
}

fn at(h: &mut H, name: &str) -> (f64, f64) {
    let p = obj(h, name).location;
    (tr_model::units::to_mil(p.x), tr_model::units::to_mil(p.y))
}

fn select(h: &mut H, names: &[&str]) {
    let ids: Vec<SchId> = names.iter().map(|n| obj(h, n).id).collect();
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(DOC.into(), ids);
    h.run();
}

/// Edit › Align › `name`.
fn align(h: &mut H, name: &str) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Align ⏵").click();
    h.run();
    h.get_by_label(name).click();
    h.run();
    h.run();
}

fn undo(h: &mut H, name: &str) {
    let e = ed(h);
    assert_eq!(e.undo_label(), Some(name));
    assert!(e.undo());
    assert!(!e.can_undo(), "one undo step");
}

fn last(h: &H) -> String {
    h.state().messages.last().cloned().unwrap_or_default()
}

#[test]
fn each_align_command_moves_the_objects_to_the_outermost_edge_in_one_undo_step() {
    let mut h = sheet("edges");
    // edges (body + pin, no texts): A 900…1300 × 900…1100, B 1900…2300 × 1400…1600, C 3900…4100 × 2900…3100
    for (item, a, b, c) in [
        (
            "Align Left  Ctrl+Shift+L",
            (1000., 1000.),
            (1000., 1500.),
            (1000., 3000.),
        ),
        (
            "Align Right  Ctrl+Shift+R",
            (3800., 1000.),
            (3800., 1500.),
            (4000., 3000.),
        ),
        (
            "Align Top  Ctrl+Shift+T",
            (1000., 3000.),
            (2000., 3000.),
            (4000., 3000.),
        ),
        (
            "Align Bottom  Ctrl+Shift+B",
            (1000., 1000.),
            (2000., 1000.),
            (4000., 1000.),
        ),
        // the middle of 900…4100 is 2500; A's own middle is 1100, B's 2100, C's 4000
        (
            "Align Horizontal Centers",
            (2400., 1000.),
            (2400., 1500.),
            (2500., 3000.),
        ),
        // the middle of 900…3100 is 2000
        (
            "Align Vertical Centers",
            (1000., 2000.),
            (2000., 2000.),
            (4000., 2000.),
        ),
        // sizes 400 + 400 + 200 of 3200: gaps 1100; B's left edge at 1300 + 1100 = 2400
        (
            "Distribute Horizontally  Ctrl+Shift+H",
            (1000., 1000.),
            (2500., 1500.),
            (4000., 3000.),
        ),
        // sizes 3 × 200 of 2200: gaps 800; B's lower edge at 1100 + 800 = 1900
        (
            "Distribute Vertically",
            (1000., 1000.),
            (2000., 2000.),
            (4000., 3000.),
        ),
    ] {
        select(&mut h, &["A", "B", "C"]);
        align(&mut h, item);
        let got = (at(&mut h, "A"), at(&mut h, "B"), at(&mut h, "C"));
        assert_eq!(got, (a, b, c), "{item}: {}", last(&h));
        // the children of a part move along
        let part = obj(&mut h, "A");
        let pin = ed(&mut h)
            .sheet
            .children(part.id)
            .find(|o| o.kind == SchKind::Pin)
            .unwrap()
            .clone();
        assert_eq!(
            pin.pin_end(),
            part.location + Point::new(mil(300.), 0),
            "{item}"
        );
        undo(&mut h, item.split("  ").next().unwrap());
        assert_eq!(at(&mut h, "B"), (2000., 1500.));
    }
}

#[test]
fn wires_stay_and_the_message_counts_torn_and_new_connection_points() {
    let mut h = sheet("wires");
    select(&mut h, &["A", "B"]);
    align(&mut h, "Align Top  Ctrl+Shift+T");
    assert_eq!(at(&mut h, "A"), (1000., 1500.));
    let w = obj(&mut h, "wire");
    assert_eq!(
        w.points,
        [Point::mil(1300., 1000.), Point::mil(1300., 500.)]
    );
    assert_eq!(
        last(&h),
        "Align Top: 1 object moved; 1 connection point came apart (wires do not follow)"
    );
    assert!(
        h.state().toast.is_some(),
        "a torn connection is shown over the sheet too"
    );
    // back by hand: the pin end meets the wire again
    ed(&mut h);
    select(&mut h, &["A"]);
    move_by(&mut h, "", "-500");
    assert_eq!(
        last(&h),
        "Move Selection by X, Y: 1 object moved; 1 new connection point came about, check the nets"
    );
    assert_eq!(at(&mut h, "A"), (1000., 1000.));
    // the wire moves with the part when it is selected too: nothing to report
    select(&mut h, &["A", "wire"]);
    move_by(&mut h, "2.54mm", "0.1in");
    assert_eq!(last(&h), "Move Selection by X, Y: 2 objects moved");
    assert_eq!(at(&mut h, "A"), (1100., 1100.));
    assert_eq!(obj(&mut h, "wire").points[0], Point::mil(1400., 1100.));
}

#[test]
fn align_to_grid_takes_the_nearest_grid_point_and_keeps_a_selected_wire_connected() {
    // snap grid of a sheet without the key: 100 mil
    let mut h = sheet_with(
        "grid",
        &["|RECORD=27|LocationCount=3|X1=265|Y1=205|X2=304|Y2=205|X3=304|Y3=276|Color=8388608"],
    );
    let second = {
        let s = &ed(&mut h).sheet;
        s.of_kind(SchKind::Wire).nth(1).unwrap().id
    };
    let label = obj(&mut h, "label").id;
    let a = obj(&mut h, "A").id;
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![label, second, a]);
    h.run();
    align(&mut h, "Align To Grid  Ctrl+Shift+D");
    // 2650 lies in the middle of two grid points and goes up, 2050 too; every vertex of the wire goes the same way
    assert_eq!(at(&mut h, "label"), (2700., 2100.));
    let w = ed(&mut h).sheet.get(second).unwrap().points.clone();
    assert_eq!(
        w,
        [
            Point::mil(2700., 2100.),
            Point::mil(3000., 2100.),
            Point::mil(3000., 2800.)
        ]
    );
    assert_eq!(
        last(&h),
        "Align To Grid: 2 objects moved",
        "A was on the grid"
    );
    align(&mut h, "Align To Grid  Ctrl+Shift+D");
    assert_eq!(last(&h), "Align To Grid: already there, nothing changed");
    undo(&mut h, "Align To Grid");
}

#[test]
fn an_object_pushed_off_the_grid_is_reported_and_move_objects_to_grid_prevents_it() {
    let mut h = sheet("offgrid");
    // edges 900…1300, 2650…, 3900…4100; the label is not on the grid before, so only a part could count: B between
    select(&mut h, &["A", "B", "C"]);
    ed(&mut h).move_by(&[], Point::ORIGIN, "nothing");
    let c = obj(&mut h, "C").id;
    ed(&mut h).move_by(&[c], Point::mil(100., 0.), "Move");
    // span 900…4200, sizes 1000: gaps 1150; B's left edge at 2450, so B at 2550
    align(&mut h, "Distribute Horizontally  Ctrl+Shift+H");
    assert_eq!(at(&mut h, "B"), (2550., 1500.));
    assert!(
        last(&h).ends_with("; 1 object now off the snap grid (Align To Grid puts them back)"),
        "{}",
        last(&h)
    );
    ed(&mut h).undo();
    align(&mut h, "Align…");
    assert!(
        h.get_by_label("OK").accesskit_node().is_disabled(),
        "nothing chosen yet"
    );
    let distribute = h.get_all_by_label("Distribute Equally").next().unwrap();
    distribute.click();
    h.run();
    h.get_by_label("Move Objects to Grid").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run();
    assert_eq!(at(&mut h, "B"), (2600., 1500.));
    assert_eq!(last(&h), "Align Objects: 1 object moved");
    assert_eq!(ed(&mut h).undo_label(), Some("Align Objects"));
    assert!(
        h.query_by_label("Horizontal Alignment").is_none(),
        "the window is closed"
    );
}

/// Edit › Move › Move Selection by X, Y…, the two fields ("" = left as it is), Enter.
fn move_by(h: &mut H, x: &str, y: &str) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Move ⏵").click();
    h.run();
    h.get_by_label("Move Selection by X, Y…").click();
    h.run();
    h.run();
    for (k, t) in [x, y].into_iter().enumerate() {
        if k == 1 {
            h.key_press(egui::Key::Tab);
            h.run();
            h.run();
        }
        if !t.is_empty() {
            h.event(egui::Event::Text(t.into()));
            h.run();
        }
    }
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

#[test]
fn the_move_window_refuses_what_is_no_length_and_closes_with_esc() {
    let mut h = sheet("window");
    select(&mut h, &["B"]);
    move_by(&mut h, "12 parsecs", "");
    assert!(h.query_by_label_contains("X: unknown unit").is_some());
    assert!(h.get_by_label("OK").accesskit_node().is_disabled());
    assert_eq!(at(&mut h, "B"), (2000., 1500.));
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label_contains("X: unknown unit").is_none());
    assert!(!ed(&mut h).can_undo() && h.state().messages.is_empty());
    move_by(&mut h, "-150", "50mil");
    assert_eq!(at(&mut h, "B"), (1850., 1550.));
    undo(&mut h, "Move Selection by X, Y");
}

#[test]
fn the_items_say_how_many_objects_they_need() {
    let mut h = sheet("needs");
    for (names, on) in [
        (&[][..], [false, false, false]),
        (&["A"], [true, false, false]),
        (&["A", "B"], [true, true, false]),
        (&["A", "B", "C"], [true, true, true]),
    ] {
        select(&mut h, names);
        h.get_by_label("Edit").click();
        h.run();
        h.get_by_label("Align ⏵").click();
        h.run();
        let items = [
            "Align To Grid  Ctrl+Shift+D",
            "Align Left  Ctrl+Shift+L",
            "Distribute Vertically",
        ];
        let got = items.map(|i| !h.get_by_label(i).accesskit_node().is_disabled());
        assert_eq!(got, on, "{names:?}");
        h.key_press(egui::Key::Escape);
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
    }
}

#[test]
fn keys_and_the_right_click_menu_run_the_same_commands() {
    let mut h = sheet("keys");
    select(&mut h, &["A", "B", "C"]);
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::L,
    );
    h.run();
    h.run();
    assert_eq!(at(&mut h, "C"), (1000., 3000.));
    undo(&mut h, "Align Left");
    // right-click on C keeps the selection of three
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let pos = view.to_screen(Point::mil(4000., 3000.));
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
    h.get_by_label("Align ⏵").click();
    h.run();
    h.get_by_label("Align Bottom  Ctrl+Shift+B").click();
    h.run();
    h.run();
    assert_eq!(at(&mut h, "C"), (4000., 1000.));
    undo(&mut h, "Align Bottom");
}

#[test]
fn a_text_moves_alone_only_when_its_part_is_not_selected() {
    let mut h = sheet("texts");
    let a = obj(&mut h, "A").id;
    let s = &ed(&mut h).sheet;
    let text = s
        .children(a)
        .find(|o| o.kind == SchKind::Designator)
        .unwrap()
        .id;
    let pin = s.children(a).find(|o| o.kind == SchKind::Pin).unwrap().id;
    assert_eq!(objects(s, &[text, a, pin]), [a]);
    assert_eq!(objects(s, &[text]), [text]);
}

#[test]
fn an_auto_junction_follows_the_wires_and_sheet_entries_stay_on_their_symbol() {
    // three wire ends at (5000, 1000): the editor's own dot there (no Locked key); a sheet symbol with one entry
    let mut h = sheet_with(
        "dots",
        &[
            "|RECORD=27|LocationCount=2|X1=500|Y1=100|X2=600|Y2=100|Color=8388608",
            "|RECORD=27|LocationCount=2|X1=500|Y1=100|X2=500|Y2=200|Color=8388608",
            "|RECORD=27|LocationCount=2|X1=400|Y1=100|X2=500|Y2=100|Color=8388608",
            "|RECORD=29|Location.X=500|Location.Y=100|Color=128",
            "|RECORD=15|Location.X=700|Location.Y=500|XSize=200|YSize=100|Color=128",
            "|RECORD=16|OwnerIndex=15|Side=0|DistanceFromTop=4|Name=IN|IOType=1",
        ],
    );
    let s = &ed(&mut h).sheet;
    let wires: Vec<SchId> = s.of_kind(SchKind::Wire).skip(1).map(|o| o.id).collect();
    let dot = s.of_kind(SchKind::Junction).next().unwrap().id;
    let entry = s.of_kind(SchKind::SheetEntry).next().unwrap().id;
    assert!(objects(s, &[dot, entry]).is_empty());
    let mut sel = wires.clone();
    sel.push(dot);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), sel);
    h.run();
    move_by(&mut h, "100", "");
    let dots = |h: &mut H| -> Vec<Point> {
        let s = &ed(h).sheet;
        s.live()
            .filter(|o| o.kind == SchKind::Junction)
            .map(|o| o.location)
            .collect()
    };
    assert_eq!(dots(&mut h), [Point::mil(5100., 1000.)]);
    assert_eq!(last(&h), "Move Selection by X, Y: 3 objects moved");
    undo(&mut h, "Move Selection by X, Y");
    assert_eq!(dots(&mut h), [Point::mil(5000., 1000.)]);
}

/// A part and the wire on its pin moved by a length in mm so that the pin lies across the sheet corner (x = 0): the wire
/// is still on the pin after save and open (QUEUE Q-282: the two came back 2.54 nm apart, an open connection).
#[test]
fn a_part_moved_in_mm_across_the_sheet_corner_keeps_its_wire_after_save_and_open() {
    let mut h = sheet("corner");
    select(&mut h, &["A", "wire"]);
    move_by(&mut h, "-30.01mm", "");
    let ends = |s: &tr_model::sch::Sheet| {
        let pin = s.of_kind(SchKind::Pin).next().unwrap();
        let wire = s.of_kind(SchKind::Wire).next().unwrap();
        assert!(pin.location.x < 0 && pin.pin_end().x > 0, "{pin:?}");
        (pin.pin_end(), wire.points[0])
    };
    let (pin, wire) = ends(&ed(&mut h).sheet);
    assert_eq!(pin, wire, "before saving");
    let path = std::env::temp_dir()
        .join(format!("tr-ui-align-corner-{}", std::process::id()))
        .join(DOC);
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let (pin, wire) = ends(&tr_io_refeda::schdoc::read_schdoc(&path).unwrap());
    assert_eq!(pin, wire, "after saving");
}

#[test]
fn aligned_parts_are_saved_at_their_new_place() {
    let mut h = sheet("saved");
    select(&mut h, &["A", "B", "C"]);
    align(&mut h, "Align Left  Ctrl+Shift+L");
    let path = std::env::temp_dir()
        .join(format!("tr-ui-align-saved-{}", std::process::id()))
        .join(DOC);
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let s = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    let mut x: Vec<Point> = s.of_kind(SchKind::Component).map(|o| o.location).collect();
    x.sort_by_key(|p| p.y);
    assert_eq!(
        x,
        [
            Point::mil(1000., 1000.),
            Point::mil(1000., 1500.),
            Point::mil(1000., 3000.)
        ]
    );
}

#[test]
fn distributing_keeps_the_outer_two_and_every_command_is_listed_once() {
    let names: std::collections::BTreeSet<&str> = ITEMS.iter().map(|i| i.name).collect();
    assert_eq!(names.len(), ITEMS.len());
    let grid = Align {
        to_grid: true,
        ..Default::default()
    };
    assert_eq!(ITEMS.last().unwrap().align, grid);
    assert!(ITEMS.iter().all(|i| i.align.to_grid
        || i.align.horizontal != Axis::Keep
        || i.align.vertical != Axis::Keep));
}

/// Records of the connections below (10 mil units): a port 500…560 with a wire at its right end, two wires that cross
/// at a junction the user placed, a third one that ends on the second with a junction there, a bus entry between a
/// bus and a wire.
const JOINED: [&str; 10] = [
    "|RECORD=18|Location.X=500|Location.Y=300|Width=60|Name=PP|IOType=1|Style=3|Color=128",
    "|RECORD=27|LocationCount=2|X1=560|Y1=300|X2=620|Y2=300|Color=8388608",
    "|RECORD=27|LocationCount=2|X1=500|Y1=600|X2=700|Y2=600|Color=8388608",
    "|RECORD=27|LocationCount=2|X1=600|Y1=500|X2=600|Y2=700|Color=8388608",
    "|RECORD=29|Location.X=600|Location.Y=600|Color=128|Locked=T",
    "|RECORD=27|LocationCount=2|X1=600|Y1=660|X2=700|Y2=660|Color=8388608",
    "|RECORD=29|Location.X=600|Location.Y=660|Color=128|Locked=T",
    "|RECORD=37|Location.X=800|Location.Y=300|Corner.X=810|Corner.Y=310|Color=8388608",
    "|RECORD=27|LocationCount=2|X1=810|Y1=310|X2=850|Y2=310|Color=8388608",
    "|RECORD=26|LocationCount=2|X1=800|Y1=200|X2=800|Y2=400|Color=8388608",
];

/// Review of Q-407: a port connects at both ends, a crossing by its junction, a bus entry at both ends – moving one
/// side of any of them is told, moving it back tells of the new connection.
#[test]
fn a_port_end_a_junction_and_a_bus_entry_that_come_apart_are_told() {
    let mut h = sheet_with("joined", &JOINED);
    let ids =
        |h: &mut H, k: SchKind| -> Vec<SchId> { ed(h).sheet.of_kind(k).map(|o| o.id).collect() };
    // wire 0 is the one of `sheet`
    let w = ids(&mut h, SchKind::Wire);
    let j = ids(&mut h, SchKind::Junction);
    let one = "1 connection point";
    for (what, id, points) in [
        ("port", ids(&mut h, SchKind::Port)[0], one),
        ("wire at the port", w[1], one),
        ("crossing wire", w[2], one),
        ("junction of the crossing", j[0], one),
        ("wire with both junctions", w[3], "2 connection points"),
        // the end of wire 4 stays on wire 3
        ("junction of the T", j[1], ""),
        (
            "bus entry",
            ids(&mut h, SchKind::BusEntry)[0],
            "2 connection points",
        ),
        ("wire at the bus entry", w[5], one),
    ] {
        let p = h.state_mut().project.as_mut().unwrap();
        p.selection.insert(DOC.into(), vec![id]);
        h.run();
        for (y, told) in [("-2000", "came apart"), ("2000", "came about")] {
            move_by(&mut h, "0", y);
            let m = last(&h);
            match points {
                "" => assert_eq!(m, format!("{MOVE_NAME}: 1 object moved"), "{what} {y}"),
                n => assert!(
                    m.contains(&format!(
                        "{} {told}",
                        if y == "2000" {
                            n.replace("connection", "new connection")
                        } else {
                            n.into()
                        }
                    )),
                    "{what} {y}: {m}"
                ),
            }
        }
    }
    // a port read from a KiCad sheet connects at one point only
    let port = ids(&mut h, SchKind::Port)[0];
    ed(&mut h).modify(port, "single", |o| o.props.set("SinglePoint", "T"));
    let p = h.state_mut().project.as_mut().unwrap();
    p.selection.insert(DOC.into(), vec![port]);
    h.run();
    move_by(&mut h, "0", "-2000");
    assert_eq!(last(&h), format!("{MOVE_NAME}: 1 object moved"));
}
