//! QUEUE Q-237: collisions of a multi-board assembly – found, shown red and named under the 3D view; a board that is
//! placed in Properties stops in front of another one.
use super::assembly_props::{two_boards, type_into};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::assembly_3d::COLLIDES;
use tr_ui::assembly_props::length_text;
use tr_ui::TracetiumApp;

type App = Harness<'static, TracetiumApp>;

fn wait_checked(h: &mut App, k: &str) {
    for _ in 0..600 {
        h.run_steps(2);
        let v = &h.state().assembly_docs[k].view3d;
        if v.scene().is_some() && !v.building() && v.collisions().1 {
            h.run_steps(2);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("still looking for collisions");
}

fn red(h: &App, k: &str) -> usize {
    let scene = h.state().assembly_docs[k].view3d.scene().unwrap();
    scene.tris.iter().filter(|t| t.color == COLLIDES).count()
}

fn origin(h: &App, k: &str, id: tr_model::our_id::OurId) -> [String; 3] {
    let d = &h.state().assembly_docs[k];
    d.assembly()
        .board(id)
        .unwrap()
        .transform
        .origin
        .map(length_text)
}

/// Both boards are 1.6 mm thick and lie at the same place; 0.1 mm count as touching, a stop is
/// exact to 0.01 mm.
#[test]
fn boards_that_run_into_each_other_are_shown_and_a_moved_board_stops() {
    let (mut app, k, _b1, b2) = two_boards("collide");
    app.assembly_docs.get_mut(&k).unwrap().select_board(b2);
    let mut h = super::assembly_connect::harness(app);
    h.get_by_label("3D").click();
    h.run_steps(3);
    wait_checked(&mut h, &k);
    assert!(h.query_by_label("1 collision").is_some());
    assert!(h.query_by_label("MB1 board – MB2 board").is_some());
    assert!(red(&h, &k) > 0);

    // a board that is in another one gets out, whatever the way is
    type_into(&mut h, "Placement Z", "20");
    wait_checked(&mut h, &k);
    assert_eq!(origin(&h, &k, b2)[2], "20mm");
    assert!(h.query_by_label("No collisions").is_some());
    assert_eq!(red(&h, &k), 0);

    // down onto the other board: it stops where the boards touch, one undo step
    type_into(&mut h, "Placement Z", "0.5");
    wait_checked(&mut h, &k);
    assert_eq!(origin(&h, &k, b2)[2], "1.51mm");
    let note = "Stopped at Z 1.51mm: MB2 board – MB1 board";
    assert!(
        h.query_by_label(note).is_some(),
        "{:?}",
        h.state().assembly_docs[&k].placement_note
    );
    assert!(h.query_by_label("No collisions").is_some());
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    assert_eq!(origin(&h, &k, b2)[2], "20mm");

    // through the other board to a free place
    type_into(&mut h, "Placement Z", "-20");
    wait_checked(&mut h, &k);
    assert_eq!(origin(&h, &k, b2)[2], "-20mm");
    assert!(h.query_by_label(note).is_none());

    // a turn into the other board is refused with the reason
    type_into(&mut h, "Placement Y", "-60");
    type_into(&mut h, "Placement Z", "60");
    wait_checked(&mut h, &k);
    let before = h.state().assembly_docs[&k]
        .assembly()
        .board(b2)
        .unwrap()
        .transform;
    h.get_by_label("Rotate +90° about X").click();
    h.run_steps(3);
    wait_checked(&mut h, &k);
    let after = h.state().assembly_docs[&k]
        .assembly()
        .board(b2)
        .unwrap()
        .transform;
    assert_eq!(before, after);
    assert!(h
        .query_by_label("Not turned, there is no room: MB2 board – MB1 board")
        .is_some());

    // switched off, the board goes where it is sent and the collision is shown
    h.get_by_label("Stop at Collisions").click();
    h.run_steps(2);
    type_into(&mut h, "Placement Y", "0");
    type_into(&mut h, "Placement Z", "0.5");
    wait_checked(&mut h, &k);
    assert_eq!(origin(&h, &k, b2)[2], "0.5mm");
    assert!(h.query_by_label("1 collision").is_some());
    h.get_by_label("MB1 board – MB2 board").click();
    h.run_steps(3);
    let cam = h.state().assembly_docs[&k].view3d.camera.unwrap();
    assert_eq!(
        cam.target,
        h.state().assembly_docs[&k].view3d.collisions().0[0].at
    );
}

/// The stop works while the tab shows the tables.
#[test]
fn a_board_stops_although_the_3d_view_was_never_shown() {
    let (mut app, k, _b1, b2) = two_boards("collide-tables");
    app.assembly_docs.get_mut(&k).unwrap().select_board(b2);
    let mut h = super::assembly_connect::harness(app);
    wait_checked(&mut h, &k);
    type_into(&mut h, "Placement Z", "20");
    type_into(&mut h, "Placement Z", "1");
    assert_eq!(origin(&h, &k, b2)[2], "1.51mm");
}

/// Before the shapes are known a board goes where it is sent, and Properties says that nobody looked.
#[test]
fn a_move_before_the_boards_are_read_says_so() {
    let (mut app, k, _b1, b2) = two_boards("collide-early");
    let d = app.assembly_docs.get_mut(&k).unwrap();
    d.select_board(b2);
    assert!(tr_ui::assembly_3d::Assembly3d::keep_ready(d));
    d.set_placement_text(
        b2,
        tr_ui::assembly_props::Field::Origin(tr_model::assembly::Axis::Z),
        "1",
    )
    .unwrap();
    let note = "Not checked for collisions: the boards are still being read";
    assert_eq!(d.placement_note(b2), Some(note));
    d.turn_board(b2, tr_model::assembly::Axis::Z, 2).unwrap();
    assert_eq!(d.placement_note(b2), Some(note));
    d.stop_at_collisions = false;
    d.turn_board(b2, tr_model::assembly::Axis::Z, 2).unwrap();
    assert_eq!(d.placement_note(b2), None);
}

/// A cable goes around everything by itself. Through a stored point inside a board there is no way: the cable and what
/// it runs into are listed and red, and a click selects its harness. It stops no board.
#[test]
fn a_cable_that_has_no_way_is_a_collision() {
    let (mut app, k, ends) = super::assembly_harness::joined("collide-cable");
    let d = app.assembly_docs.get_mut(&k).unwrap();
    d.sel_connectors = ends.to_vec();
    d.connect_with_harness().unwrap();
    let b2 = d.board_by_designator("MB2").unwrap();
    d.select_board(b2);
    let mut h = super::assembly_connect::harness(app);
    h.get_by_label("3D").click();
    h.run_steps(3);
    type_into(&mut h, "Placement Z", "40");
    wait_checked(&mut h, &k);
    let tube = h.state().assembly_docs[&k].view3d.tubes()[0].clone();
    assert!(tube.free);
    assert!(h.query_by_label("No collisions").is_some());

    // a point in the middle of the thickness of MB1, away from the pins of J1
    let [x, y] = [150.0, -70.0];
    let point = [x, y, 0.8].map(|v| (v * tr_model::units::UNITS_PER_MM as f64) as i64);
    let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let route = (tube.id.harness, tube.id.connectors, Some(vec![point]));
    d.ed.set_routes("Route Cables", vec![route]).unwrap();
    wait_checked(&mut h, &k);
    // straight down from its connector on MB2 to the point
    assert!(h.query_by_label("2 collisions").is_some());
    assert!(h.query_by_label("cable W1 – MB2 board").is_some());
    assert!(red(&h, &k) > 0);
    h.get_by_label("cable W1 – MB1 board").click();
    h.run_steps(3);
    let d = &h.state().assembly_docs[&k];
    assert_eq!(d.sel_harness.as_ref().unwrap().harness, tube.id.harness);

    // right under the end of the cable on MB1, inside the board; and out of MB2 with less room over it than it needs
    let ends = [tube.points[0], tube.points[tube.points.len() - 1]];
    let up_first = ends[0][2] > ends[1][2];
    let low = if up_first { ends[1] } else { ends[0] };
    let low = vec![[low[0], low[1], low[2] - 1.0]];
    let mut near = vec![
        [150.0, -70.0, 41.6 + tube.radius + 0.2],
        [200.0, -70.0, 50.0],
    ];
    if !up_first {
        near.reverse();
    }
    let texts = ["cable W1 – MB1 board", "cable W1 – no free way"];
    for (way, text) in [low, near].into_iter().zip(texts) {
        let units = |v: f64| (v * tr_model::units::UNITS_PER_MM as f64) as i64;
        let via = way.iter().map(|p| p.map(units)).collect();
        let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
        d.undo();
        let route = (tube.id.harness, tube.id.connectors, Some(via));
        d.ed.set_routes("Route Cables", vec![route]).unwrap();
        wait_checked(&mut h, &k);
        assert!(h.query_by_label(text).is_some(), "{text}");
        assert!(h.query_by_label("No collisions").is_none());
        assert!(red(&h, &k) > 0);
    }

    // the board goes where it is sent
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .select_board(b2);
    h.run_steps(2);
    type_into(&mut h, "Placement Z", "50");
    assert_eq!(origin(&h, &k, b2)[2], "50mm");

    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    wait_checked(&mut h, &k);
    assert!(h.query_by_label("No collisions").is_some());
    assert_eq!(red(&h, &k), 0);
}
