//! QUEUE Q-397: a click where several board objects lie on top of each other opens the overlap chooser with one row per
//! object (kind, designator or net, layer); one object is picked as before.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_model::{Layer, ObjKind, ObjectId};
use tr_ui::TracetiumApp;

const PCB: &str = "Demo.PcbDoc";
/// Bare board: the bottom pour only.
const AT: (f64, f64) = (1150.0, 700.0);

fn at(dx: f64, dy: f64) -> Point {
    Point::new(mil(AT.0 + dx), mil(AT.1 + dy))
}

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-picklist-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(PCB);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

/// Two tracks of different nets crossing at [`AT`], on the top and on the bottom layer.
fn two_tracks(h: &mut Harness<'static, TracetiumApp>) -> [ObjectId; 2] {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(PCB).unwrap();
    let nets: Vec<_> = ed.board.nets().iter().map(|n| n.id).take(2).collect();
    let (top, bottom) = (Layer::Copper(0), Layer::Copper(1));
    let ids = ed.add_tracks(
        &[
            (top, at(-80.0, 0.0), at(80.0, 0.0), mil(20.0), Some(nets[0])),
            (
                bottom,
                at(0.0, -80.0),
                at(0.0, 80.0),
                mil(10.0),
                Some(nets[1]),
            ),
        ],
        "test",
    );
    h.run();
    [ids[0].into(), ids[1].into()]
}

fn screen(h: &Harness<'static, TracetiumApp>, p: Point) -> egui::Pos2 {
    let view = h.state().project.as_ref().unwrap().views[PCB];
    view.to_screen(p)
}

fn press(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, down: bool, m: egui::Modifiers) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: m,
    });
}

/// A single click, long after the one before it (no double-click).
fn click_with(h: &mut Harness<'static, TracetiumApp>, p: Point, m: egui::Modifiers) {
    let pos = screen(h, p);
    h.event(egui::Event::ModifiersChanged(m));
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    press(h, pos, true, m);
    press(h, pos, false, m);
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, p: Point) {
    click_with(h, p, egui::Modifiers::NONE);
}

fn sel(h: &Harness<'static, TracetiumApp>) -> Vec<ObjectId> {
    let p = h.state().project.as_ref().unwrap();
    p.board_selection.get(PCB).cloned().unwrap_or_default()
}

fn rows(h: &Harness<'static, TracetiumApp>) -> Vec<(u64, String)> {
    let list = h.state().pick_choice.as_ref();
    assert_eq!(
        list.is_some(),
        h.query_by_label("Choose an object").is_some()
    );
    list.map(|c| c.items.clone()).unwrap_or_default()
}

fn choose(h: &mut Harness<'static, TracetiumApp>, row: &str) {
    h.get_by_label(row).click();
    h.run();
    assert!(rows(h).is_empty(), "the choice closes the list");
}

#[test]
fn two_objects_open_the_list_and_the_row_is_the_clicked_one() {
    let mut h = harness("two");
    let [top, bottom] = two_tracks(&mut h);
    click(&mut h, at(0.0, 0.0));
    let r = rows(&h);
    assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>(), [top.0, bottom.0]);
    let board = h.state().project.as_ref().unwrap().boards[PCB]
        .as_ref()
        .unwrap();
    for (k, (_, text)) in r.iter().enumerate() {
        let net = board
            .board()
            .net_name(Some(board.board().nets().iter().nth(k).unwrap().id));
        let layer = ["Top Layer", "Bottom Layer"][k];
        assert_eq!(*text, format!("Track {} ({layer})", net.unwrap()));
    }
    assert!(sel(&h).is_empty(), "nothing is selected before the choice");
    choose(&mut h, &r[1].1);
    assert_eq!(sel(&h), [bottom]);
    // Shift + click: the chosen object joins the selection, chosen again it leaves it
    click_with(&mut h, at(0.0, 0.0), egui::Modifiers::SHIFT);
    choose(&mut h, &r[0].1);
    assert_eq!(sel(&h), [bottom, top]);
    click_with(&mut h, at(0.0, 0.0), egui::Modifiers::SHIFT);
    choose(&mut h, &r[1].1);
    assert_eq!(sel(&h), [top]);
    // Tools › PCB Preferences › Pick List For Overlapping Objects off
    h.state_mut().board_defaults.no_pick_list = true;
    click(&mut h, at(0.0, 0.0));
    assert!(rows(&h).is_empty(), "the preference switches the list off");
    assert_eq!(sel(&h), [top], "then the click takes the topmost object");
}

#[test]
fn five_objects_are_listed_in_the_order_of_a_click_every_time() {
    let mut h = harness("five");
    let [top, bottom] = two_tracks(&mut h);
    let (via, text, fill) = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        let net = ed.board.nets().iter().next().unwrap().id;
        let via = ed.add_via(at(0.0, 0.0), mil(40.0), mil(20.0), Some(net), "test");
        let over = Layer::Overlay(tr_model::Side::Top);
        let text = ed.add_text(over, at(-30.0, -20.0), mil(60.0), mil(6.0), "HELLO", "test");
        let fill = ed.add_fill(Layer::Copper(0), at(-50.0, -50.0), at(50.0, 50.0), "test");
        (
            ObjectId::from(via),
            ObjectId::from(text),
            ObjectId::from(fill),
        )
    };
    h.run();
    // the string is drawn over the copper, so it is the first one
    let want = [text, via, top, bottom, fill].map(|x| x.0);
    for _ in 0..3 {
        click(&mut h, at(0.0, 0.0));
        let r = rows(&h);
        assert_eq!(r.iter().map(|x| x.0).collect::<Vec<_>>(), want, "{r:?}");
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(rows(&h).is_empty());
    }
    click(&mut h, at(0.0, 0.0));
    let last = rows(&h)[0].1.clone();
    assert_eq!(last, "Text HELLO (Top Overlay)");
    choose(&mut h, &last);
    assert_eq!(sel(&h), [text]);
}

#[test]
fn one_object_is_picked_at_once_and_escape_leaves_the_selection() {
    let mut h = harness("one");
    let [top, _] = two_tracks(&mut h);
    click(&mut h, at(-60.0, 0.0));
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h), [top]);
    // Esc closes the list, nothing is chosen
    click(&mut h, at(0.0, 0.0));
    assert_eq!(rows(&h).len(), 2);
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h), [top]);
    // a click beside the open list only closes it
    click(&mut h, at(0.0, 0.0));
    assert_eq!(rows(&h).len(), 2);
    click(&mut h, at(0.0, 60.0));
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h), [top]);
    // a hidden layer is not offered
    let p = h.state_mut().project.as_mut().unwrap();
    p.layers
        .get_mut(PCB)
        .unwrap()
        .hidden
        .insert(Layer::Copper(0));
    h.run();
    click(&mut h, at(0.0, 0.0));
    assert!(rows(&h).is_empty(), "{:?}", rows(&h));
    assert_ne!(sel(&h), [top]);
}

#[test]
fn a_drag_and_a_double_click_do_not_open_the_list() {
    let mut h = harness("drag");
    let [top, _] = two_tracks(&mut h);
    let undo = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        p.boards[PCB].as_ref().unwrap().ed.undo_depth()
    };
    let before = undo(&h);
    let (a, b) = (screen(&h, at(0.0, 0.0)), screen(&h, at(0.0, 40.0)));
    h.hover_at(a);
    h.run();
    press(&mut h, a, true, egui::Modifiers::NONE);
    h.run();
    for k in 1..=5 {
        h.hover_at(a.lerp(b, k as f32 / 5.0));
        h.run();
        assert!(rows(&h).is_empty(), "no list while dragging");
    }
    press(&mut h, b, false, egui::Modifiers::NONE);
    h.run();
    assert!(rows(&h).is_empty(), "no list after the drag");
    assert!(undo(&h) > before, "the drag moved the track");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_editor(PCB).unwrap().undo();
    }
    h.run();
    // the second click of a double-click takes the topmost object, as without the list
    let pos = screen(&h, at(0.0, 0.0));
    h.hover_at(pos);
    h.run_steps(150);
    for down in [true, false, true, false] {
        press(&mut h, pos, down, egui::Modifiers::NONE);
        h.step();
    }
    h.run();
    assert!(rows(&h).is_empty());
    let kinds: Vec<ObjKind> = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        sel(&h).iter().filter_map(|id| b.kind_of(*id)).collect()
    };
    assert_eq!(kinds, [ObjKind::Track], "{top:?}");
}

/// Pours cover most of a board: the first click takes the smallest one as before, a click on the selected pour offers
/// the pours below it.
#[test]
fn a_click_on_the_selected_pour_offers_the_pours_under_it() {
    let mut h = harness("pour");
    let (small, big) = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        let g = ed.board.polygons().iter().next().unwrap().clone();
        let pts = [
            at(-90.0, -90.0),
            at(90.0, -90.0),
            at(90.0, 90.0),
            at(-90.0, 90.0),
        ];
        let id = ed.add_polygon(g.layer, &pts, None, "SMALL", |_, _| None, "test");
        (ObjectId::from(id), ObjectId::from(g.id))
    };
    h.run();
    click(&mut h, at(0.0, 0.0));
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h), [small]);
    click(&mut h, at(0.0, 0.0));
    let r = rows(&h);
    assert_eq!(
        r.iter().map(|x| x.0).collect::<Vec<_>>(),
        [small.0, big.0],
        "{r:?}"
    );
    choose(&mut h, &r[1].1);
    assert_eq!(sel(&h), [big]);
    // a snap guide across the selected pour is taken before the pours, as without the list
    let guide = tr_model::SnapGuide::new(tr_model::GuideKind::Vertical, at(0.0, 0.0));
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(PCB).unwrap().edit_with("test", |b| {
        b.set_guides(vec![guide]);
    });
    h.run();
    click(&mut h, at(0.0, 0.0));
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h), []);
    assert_eq!(tr_ui::grids::guide_selection(&h.ctx, PCB), [0]);
}

/// Found by the installed-app script q142gloss: zoomed out, a track 2 px beside the clicked one is within the pick
/// tolerance, but it does not overlap it. The click takes the object under the pointer without a list.
#[test]
fn a_close_neighbour_that_is_not_under_the_pointer_opens_no_list() {
    let mut h = harness("near");
    let [top, _] = two_tracks(&mut h);
    let px = (screen(&h, at(100.0, 0.0)).x - screen(&h, at(0.0, 0.0)).x) as f64 / 100.0;
    click(&mut h, at(5.0 + 2.0 / px, 0.0));
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h), [top]);
}

/// A free 3D body (no part) whose outline covers [`AT`]: 200 × 160 mil on Mechanical 1.
fn free_body(h: &mut Harness<'static, TracetiumApp>) -> ObjectId {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(PCB).unwrap();
    let mut b = tr_model::BoardBuilder::from_board(ed.board.clone());
    let side = tr_model::layer::Side::Top;
    let model = tr_model::BodyModel::Extruded;
    let id = b.add_body(
        None,
        Layer::Mechanical(1),
        side,
        model,
        at(0.0, 0.0),
        [0.0; 3],
        0,
    );
    let r = tr_model::Rect::new(at(-100.0, -80.0), at(100.0, 80.0));
    b.body_mut(id).unwrap().outline = tr_model::Contour::rect(r);
    ed.board = b.build();
    h.run();
    id.into()
}

/// QUEUE Q-473: a click in the 2D board view selects a free 3D body by its area or edge; the pick list has a row for it
/// where another object lies on its edge.
#[test]
fn a_click_selects_a_free_3d_body_also_from_the_list() {
    let mut h = harness("body");
    let body = free_body(&mut h);
    assert_eq!(
        h.state().project.as_ref().unwrap().boards[PCB]
            .as_ref()
            .unwrap()
            .board()
            .kind_of(body),
        Some(ObjKind::Body)
    );
    // inside the outline, away from anything else: the body at once, no list
    click(&mut h, at(60.0, 50.0));
    assert!(rows(&h).is_empty(), "one object opens no list");
    assert_eq!(sel(&h), [body]);
    click(&mut h, at(400.0, 0.0));
    assert!(
        sel(&h).is_empty(),
        "a click beside the body selects nothing"
    );
    // tracks on the body are taken without a question
    let [_, bottom] = two_tracks(&mut h);
    click(&mut h, at(-40.0, 0.0));
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h).len(), 1);
    assert_ne!(sel(&h), [body]);
    // where a track crosses the edge of the body, the list offers both
    click(&mut h, at(0.0, 80.0));
    let r = rows(&h);
    let ids: Vec<u64> = r.iter().map(|x| x.0).collect();
    assert_eq!(ids, [bottom.0, body.0]);
    let row = r[1].1.clone();
    assert!(row.starts_with("3D Body ("), "{row}");
    choose(&mut h, &row);
    assert_eq!(sel(&h), [body]);
}

/// A free body like an enclosure: it covers the whole board.
fn enclosure(h: &mut Harness<'static, TracetiumApp>) -> ObjectId {
    let id = free_body(h);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(PCB).unwrap();
    let all = ed.board.outline().bbox();
    let mut b = tr_model::BoardBuilder::from_board(ed.board.clone());
    b.body_mut(tr_model::BodyId(id.0)).unwrap().outline = tr_model::Contour::rect(all);
    ed.board = b.build();
    h.run();
    id
}

fn drag(h: &mut Harness<'static, TracetiumApp>, from: Point, to: Point) {
    let (a, b) = (screen(h, from), screen(h, to));
    h.hover_at(a);
    h.run();
    h.run_steps(150);
    press(h, a, true, egui::Modifiers::NONE);
    h.run();
    for k in 1..=5 {
        h.hover_at(a + (b - a) * (k as f32 / 5.0));
        h.run();
    }
    press(h, b, false, egui::Modifiers::NONE);
    h.run();
}

/// An enclosure over the whole board stays out of the way of what lies in it: a part, a track and a pour are selected
/// with one click as before, and a drag from bare board draws the selection frame instead of moving the enclosure.
#[test]
fn a_body_over_the_whole_board_hides_nothing_in_it() {
    let mut h = harness("enclosure");
    let find = |h: &Harness<'static, TracetiumApp>, at: Point| {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        tr_render::board_pick::polygons_at(b, at, &|_| true)
            .first()
            .map(|g| ObjectId::from(*g))
            .unwrap()
    };
    let pour = find(&h, at(0.0, 0.0));
    let body = enclosure(&mut h);
    let r1 = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[PCB].as_ref().unwrap().board();
        let c = b.component_by_designator("R1").unwrap();
        (ObjectId::from(c.id), c.position)
    };
    click(&mut h, r1.1);
    assert!(rows(&h).is_empty(), "no list for a part in an enclosure");
    assert_eq!(sel(&h), [r1.0]);
    click(&mut h, at(0.0, 0.0));
    assert!(rows(&h).is_empty());
    assert_eq!(sel(&h), [pour], "the smaller area first");
    // a click on the selected pour offers both areas
    click(&mut h, at(0.0, 0.0));
    let ids: Vec<u64> = rows(&h).iter().map(|x| x.0).collect();
    assert_eq!(ids, [pour.0, body.0]);
    h.key_press(egui::Key::Escape);
    h.run();
    // a frame around the two tracks from bare board
    let [top, bottom] = two_tracks(&mut h);
    click(&mut h, r1.1);
    let steps = |h: &mut Harness<'static, TracetiumApp>| {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_editor(PCB).unwrap().undo_depth()
    };
    let before = steps(&mut h);
    drag(&mut h, at(-120.0, 120.0), at(120.0, -120.0));
    assert_eq!(steps(&mut h), before, "nothing moved");
    let mut got = sel(&h);
    got.sort_by_key(|i| i.0);
    assert_eq!(got, [top, bottom]);
    // the selected enclosure dragged with a track: the track moves, the enclosure stays and Messages says so (the
    // writer cannot save a moved free body)
    let place = |h: &mut Harness<'static, TracetiumApp>| {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(PCB).unwrap();
        ed.board
            .bodies()
            .get(tr_model::BodyId(body.0))
            .unwrap()
            .outline
            .bbox()
    };
    let home = place(&mut h);
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(PCB.into(), vec![body, bottom]);
    h.run();
    drag(&mut h, at(0.0, 60.0), at(60.0, 60.0));
    assert_eq!(place(&mut h), home);
    assert_eq!(steps(&mut h), before + 1);
    let said = h.state().messages.join("\n");
    assert!(said.contains("1 free 3D body not moved"), "{said}");
}

/// Where no pour lies under the pointer a click on bare board selects the enclosure; a frame drawn from there still
/// selects what it surrounds.
#[test]
fn a_frame_can_be_drawn_inside_a_selected_enclosure() {
    let mut h = harness("frame");
    let body = enclosure(&mut h);
    let tracks = two_tracks(&mut h);
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(PCB).unwrap().edit_with("test", |b| {
        let pours: Vec<_> = b.board().polygons().iter().map(|g| g.id).collect();
        for g in pours {
            b.remove(g).unwrap();
        }
    });
    h.run();
    let steps = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        p.boards[PCB].as_ref().unwrap().ed.undo_depth()
    };
    let before = steps(&h);
    click(&mut h, at(-120.0, 120.0));
    assert_eq!(sel(&h), [body]);
    drag(&mut h, at(-120.0, 120.0), at(120.0, -120.0));
    let mut got = sel(&h);
    got.sort_by_key(|i| i.0);
    assert_eq!(got, tracks);
    assert_eq!(steps(&h), before, "nothing moved");
    let said = h.state().messages.join("\n");
    assert!(!said.contains("not moved"), "{said}");
}
