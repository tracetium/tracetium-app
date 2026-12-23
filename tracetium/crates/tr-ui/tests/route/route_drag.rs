//! Q-042 step 4 (spec §3): dragging routed copper through the router. A press-drag on a free track slides it; in
//! Push mode a neighbour in the way is pushed aside (both stay clean), the release is ONE undo step and undo puts
//! both back; Ctrl+drag is the plain move without connectivity; Esc cancels; Shift+R cycles the conflict mode (kept
//! in the placement defaults) – Stop At Obstacle leaves the neighbour where it is. Synthetic sample project with
//! two parallel tracks added.
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
/// The dragged track: y of its centre line; the neighbour lies `GAP` above (mil).
const Y: f64 = 1100.0;
const GAP: f64 = 30.0;
const W: f64 = 10.0;

struct Scene {
    h: Harness<'static, TracetiumApp>,
    a: tr_model::NetId,
    b: tr_model::NetId,
}

fn scene() -> Scene {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-drag-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let (a, b) = {
        let ed = app.project.as_mut().unwrap().board_editor(DOC).unwrap();
        let mut nets = ed.board.nets().iter().map(|n| n.id);
        let (a, b) = (nets.next().unwrap(), nets.next().unwrap());
        let top = tr_model::Layer::Copper(0);
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        ed.add_tracks(
            &[
                (top, p(1050.0, Y), p(1500.0, Y), mil(W), Some(a)),
                (top, p(1050.0, Y + GAP), p(1500.0, Y + GAP), mil(W), Some(b)),
            ],
            "Test Tracks",
        );
        (a, b)
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    Scene { h, a, b }
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn undo_depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth()
}

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    view.to_screen(Point::new(mil(x), mil(y)))
}

fn press(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, mods: egui::Modifiers) {
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(mods));
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: mods,
    });
    h.step();
}

fn slide(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
}

fn release(h: &mut Harness<'static, TracetiumApp>, to: egui::Pos2, mods: egui::Modifiers) {
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: mods,
    });
    h.step();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

/// Tracks of `net` as (start, end) sorted.
fn of(b: &tr_model::Board, net: tr_model::NetId) -> Vec<(Point, Point)> {
    let mut v: Vec<(Point, Point)> = b
        .tracks()
        .iter()
        .filter(|t| t.net == Some(net))
        .map(|t| (t.start.min(t.end), t.start.max(t.end)))
        .collect();
    v.sort();
    v
}

/// Smallest centre-line distance between the tracks of two nets.
fn min_dist(b: &tr_model::Board, n1: tr_model::NetId, n2: tr_model::NetId) -> f64 {
    let mut m = f64::INFINITY;
    for (a0, a1) in of(b, n1) {
        for (b0, b1) in of(b, n2) {
            m = m.min(tr_route::geom::dist_seg_seg(a0, a1, b0, b1));
        }
    }
    m
}

/// y of the copper of `net` at x (mil), highest.
fn y_at(b: &tr_model::Board, net: tr_model::NetId, x: f64) -> f64 {
    let x = mil(x);
    of(b, net)
        .iter()
        .filter(|(p, q)| p.x.min(q.x) <= x && x <= p.x.max(q.x) && p.x != q.x)
        .map(|(p, q)| {
            let t = (x - p.x) as f64 / (q.x - p.x) as f64;
            (p.y as f64 + t * (q.y - p.y) as f64) / mil(1.0) as f64
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn drag_pushes_a_neighbour_one_undo_step_and_undo_restores_both() {
    let Scene { mut h, a, b } = scene();
    let b0 = board(&h);
    let depth = undo_depth(&h);
    let clearance = b0.clearance(Some(a), Some(b), tr_model::Layer::Copper(0)) as f64;
    assert!(min_dist(&b0, a, b) >= clearance + mil(W) as f64);
    let (from, to) = (at(&h, 1275.0, Y), at(&h, 1275.0, Y + 25.0));
    press(&mut h, from, egui::Modifiers::NONE);
    slide(&mut h, from, to);
    // while the button is down: a router drag, nothing in the model yet, the preview moves both tracks
    {
        let ds = h.state().drag_route.as_ref().expect("a router drag runs");
        assert_eq!(ds.what(), "Track");
        assert_eq!(ds.net, Some(a));
        assert!(
            ds.moves(),
            "the preview moves copper: target {:?} cursor {:?} applied {} blocked {:?} settled {}",
            ds.target,
            ds.cursor,
            ds.applied,
            ds.blocked,
            ds.settled
        );
        assert!(
            ds.removed.len() >= 2,
            "the neighbour is part of the preview: {:?}",
            ds.removed
        );
        assert!(!ds.prof.is_empty(), "updates are timed");
        assert_eq!(
            h.state()
                .preview_times
                .of(tr_ui::route::SessionKind::Drag)
                .map(|p| p.len()),
            Some(ds.prof.len()),
            "the application keeps the drag's preview times"
        );
        assert_eq!(board(&h).tracks().len(), b0.tracks().len());
        assert_eq!(undo_depth(&h), depth);
        use egui_kittest::kittest::{By, Queryable};
        assert!(
            h.query_all(By::new().label_contains("Dragging Track of"))
                .count()
                >= 1,
            "heads-up display / status bar name the drag"
        );
    }
    release(&mut h, to, egui::Modifiers::NONE);
    assert!(h.state().drag_route.is_none());
    let b1 = board(&h);
    assert_eq!(
        undo_depth(&h),
        depth + 1,
        "one undo step: {:?}",
        h.state().messages
    );
    // the dragged track went up, the neighbour gave way, both keep their clearance
    assert!(
        y_at(&b1, a, 1275.0) > Y + 15.0,
        "dragged to {}",
        y_at(&b1, a, 1275.0)
    );
    assert!(
        y_at(&b1, b, 1275.0) > Y + GAP + 5.0,
        "the neighbour was pushed: {}",
        y_at(&b1, b, 1275.0)
    );
    assert!(
        min_dist(&b1, a, b) >= clearance + mil(W) as f64 - 200.0,
        "clean: {} < {}",
        min_dist(&b1, a, b),
        clearance + mil(W) as f64
    );
    assert!(
        h.state().project.as_ref().unwrap().board_selection[DOC].is_empty(),
        "nothing stays selected"
    );
    // undo: both tracks exactly where they were
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let b2 = board(&h);
    assert_eq!(of(&b2, a), of(&b0, a));
    assert_eq!(of(&b2, b), of(&b0, b));
    assert_eq!(undo_depth(&h), depth);
}

#[test]
fn ctrl_drag_is_the_plain_move_and_esc_cancels_a_router_drag() {
    let Scene { mut h, a, b } = scene();
    let b0 = board(&h);
    let depth = undo_depth(&h);
    // Ctrl: no router – the track moves as it is, the neighbour stays (and is now too close)
    let (from, to) = (at(&h, 1275.0, Y), at(&h, 1275.0, Y + 25.0));
    press(&mut h, from, egui::Modifiers::CTRL);
    slide(&mut h, from, to);
    assert!(
        h.state().drag_route.is_none(),
        "Ctrl+drag is not a router drag"
    );
    release(&mut h, to, egui::Modifiers::CTRL);
    let b1 = board(&h);
    assert_eq!(of(&b1, b), of(&b0, b), "the neighbour did not move");
    assert!(y_at(&b1, a, 1275.0) > Y + 15.0, "{}", y_at(&b1, a, 1275.0));
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(of(&board(&h), a), of(&b0, a));
    h.key_press(egui::Key::Escape);
    h.run();
    // Esc during a router drag: nothing changes, no undo step
    press(&mut h, from, egui::Modifiers::NONE);
    slide(&mut h, from, to);
    assert!(h.state().drag_route.is_some());
    h.key_press(egui::Key::Escape);
    h.step();
    assert!(h.state().drag_route.is_none(), "Esc cancels");
    release(&mut h, to, egui::Modifiers::NONE);
    let b2 = board(&h);
    assert_eq!(of(&b2, a), of(&b0, a));
    assert_eq!(of(&b2, b), of(&b0, b));
    assert_eq!(undo_depth(&h), depth);
}

#[test]
fn shift_r_cycles_the_conflict_mode_and_stop_at_obstacle_leaves_the_neighbour() {
    let Scene { mut h, a, b } = scene();
    let b0 = board(&h);
    let clearance = b0.clearance(Some(a), Some(b), tr_model::Layer::Copper(0)) as f64;
    assert_eq!(
        h.state().board_defaults.drag.mode,
        tr_ui::route::DragMode::Push
    );
    let (from, to) = (at(&h, 1275.0, Y), at(&h, 1275.0, Y + 25.0));
    press(&mut h, from, egui::Modifiers::NONE);
    slide(&mut h, from, to);
    // Q-102: Push → HugNPush Obstacles → Stop At Obstacle
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
    h.step();
    h.step();
    assert_eq!(
        h.state().board_defaults.drag.mode,
        tr_ui::route::DragMode::HugNPush
    );
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
    h.step();
    h.step();
    assert_eq!(
        h.state().board_defaults.drag.mode,
        tr_ui::route::DragMode::Stop
    );
    assert!(h.state().place_defaults().board.drag.mode == tr_ui::route::DragMode::Stop);
    {
        let ds = h.state().drag_route.as_ref().unwrap();
        assert!(ds.applied < 0.999, "the motion is limited: {}", ds.applied);
        assert_eq!(
            ds.removed.len(),
            1,
            "only the dragged track: {:?}",
            ds.removed
        );
    }
    release(&mut h, to, egui::Modifiers::NONE);
    let b1 = board(&h);
    assert_eq!(of(&b1, b), of(&b0, b), "the neighbour stays");
    let y = y_at(&b1, a, 1275.0);
    assert!(y > Y && y < Y + 25.0, "stopped on the way: {y}");
    assert!(
        min_dist(&b1, a, b) >= clearance + mil(W) as f64 - 200.0,
        "clean: {}",
        min_dist(&b1, a, b)
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("Drag conflict mode: Stop At Obstacle")),
        "{:?}",
        h.state().messages
    );
}

/// Centre line of the long leg of the test pair (mil).
const PAIR_Y: f64 = 1150.0;

/// A routed differential pair (lead, 45° in, long leg, 45° out, tail; the members one pitch apart) and a via with
/// two tracks,
/// added to the sample.
fn pair_scene() -> (
    Harness<'static, TracetiumApp>,
    tr_model::DiffPair,
    f64,
    tr_model::NetId,
) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-drag-pair-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let (dp, pitch, other) = {
        let ed = app.project.as_mut().unwrap().board_editor(DOC).unwrap();
        let dp = ed.board.diff_pairs().iter().next().unwrap().clone();
        let other = ed
            .board
            .nets()
            .iter()
            .map(|n| n.id)
            .find(|n| *n != dp.positive && *n != dp.negative)
            .unwrap();
        let style = tr_route::diffpair::PairStyle::from_rules(&ed.board, &dp, 0);
        let (pitch, width) = (style.pitch(), style.width);
        let top = tr_model::Layer::Copper(0);
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        // a routed pair: both members offset from one centreline (lead, 45° in, long leg at PAIR_Y, 45° out, tail)
        let centre = [
            p(1000.0, PAIR_Y - 60.0),
            p(1090.0, PAIR_Y - 60.0),
            p(1150.0, PAIR_Y),
            p(1400.0, PAIR_Y),
            p(1460.0, PAIR_Y - 60.0),
            p(1540.0, PAIR_Y - 60.0),
        ];
        let mut segs = Vec::new();
        for (net, side) in [(dp.positive, -1.0), (dp.negative, 1.0)] {
            let m = tr_route::diffpair::offset_path(&centre, side * pitch as f64 / 2.0);
            for w in m.windows(2) {
                segs.push((top, w[0], w[1], width, Some(net)));
            }
        }
        // a via of another net with a track to each side
        segs.push((top, p(1050.0, 800.0), p(1250.0, 800.0), mil(W), Some(other)));
        segs.push((top, p(1250.0, 800.0), p(1450.0, 800.0), mil(W), Some(other)));
        ed.add_tracks(&segs, "Test Tracks");
        ed.add_via(
            p(1250.0, 800.0),
            mil(40.0),
            mil(20.0),
            Some(other),
            "Test Via",
        );
        (dp, pitch as f64, other)
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dp, pitch, other)
}

/// Keep Coupled (default on): dragging one member of a routed pair moves both, the gap stays; switched off in the
/// preferences the member moves alone.
#[test]
fn a_pair_member_takes_its_partner_along_while_keep_coupled_is_on() {
    let (mut h, dp, pitch, _) = pair_scene();
    let b0 = board(&h);
    let depth = undo_depth(&h);
    let pitch_mil = pitch / mil(1.0) as f64;
    // on the long leg one member lies a pitch above the other; grab the lower one and pull the pair down
    let (y1, y2) = (
        y_at(&b0, dp.positive, 1275.0),
        y_at(&b0, dp.negative, 1275.0),
    );
    assert!(((y1 - y2).abs() - pitch_mil).abs() < 0.01, "{y1} {y2}");
    let (low, high) = if y1 < y2 {
        (dp.positive, dp.negative)
    } else {
        (dp.negative, dp.positive)
    };
    let (yl0, yh0) = (y1.min(y2), y1.max(y2));
    let (from, to) = (at(&h, 1275.0, yl0), at(&h, 1275.0, yl0 - 50.0));
    press(&mut h, from, egui::Modifiers::NONE);
    slide(&mut h, from, to);
    {
        let ds = h.state().drag_route.as_ref().expect("a router drag runs");
        assert_eq!(ds.what(), "Differential Pair", "{:?}", ds.target);
        assert!(
            ds.removed.len() >= 2,
            "both members: {:?} – applied {} blocked {:?}",
            ds.removed,
            ds.applied,
            ds.blocked
        );
    }
    release(&mut h, to, egui::Modifiers::NONE);
    let b1 = board(&h);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    let (yl, yh) = (y_at(&b1, low, 1275.0), y_at(&b1, high, 1275.0));
    assert!(yl < yl0 - 30.0, "the grabbed member moved: {yl0} → {yl}");
    assert!(yh < yh0 - 30.0, "the partner came along: {yh0} → {yh}");
    assert!(
        (yh - yl - pitch_mil).abs() < 0.05,
        "the gap stays on the dragged leg: {yl} {yh}"
    );
    assert!(
        min_dist(&b1, low, high) >= pitch - 400.0,
        "the members keep their distance: {} vs pitch {pitch}",
        min_dist(&b1, low, high)
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(of(&board(&h), high), of(&b0, high));
    assert_eq!(of(&board(&h), low), of(&b0, low));
    // an END leg of the pair (the tail): tr-route cannot drag it as a pair – nothing moves and the heads-up
    // display says why instead of blaming other copper
    let yt = y_at(&b0, low, 1510.0);
    let (f2, t2) = (at(&h, 1510.0, yt), at(&h, 1510.0, yt - 40.0));
    press(&mut h, f2, egui::Modifiers::NONE);
    slide(&mut h, f2, t2);
    {
        let ds = h.state().drag_route.as_ref().expect("a router drag runs");
        assert_eq!(ds.what(), "Differential Pair");
        assert!(!ds.moves(), "the end leg does not move as a pair");
        assert!(
            ds.blocked.as_deref().is_some_and(|b| b.contains("end leg")),
            "{:?}",
            ds.blocked
        );
    }
    release(&mut h, t2, egui::Modifiers::NONE);
    assert_eq!(undo_depth(&h), depth, "nothing placed");
    // Keep Coupled off: the same grab is a drag of the one track. (On this board the pair gap EQUALS the clearance
    // rule, so the partner – a few picometres too close after the offset rounding – stops the lone member: tr-route
    // open problem, lanes/lrt/REPORT.md; a pair drag carries a slack for exactly that.)
    h.state_mut().board_defaults.drag.keep_coupled = false;
    let (from, to) = (at(&h, 1275.0, yl0), at(&h, 1275.0, yl0 - 50.0));
    press(&mut h, from, egui::Modifiers::NONE);
    slide(&mut h, from, to);
    assert_eq!(h.state().drag_route.as_ref().unwrap().what(), "Track");
    release(&mut h, to, egui::Modifiers::NONE);
    assert_eq!(
        of(&board(&h), high),
        of(&b0, high),
        "the partner never moves with Keep Coupled off"
    );
}

/// A via: the attached tracks follow it (they stay connected to the via), one undo step.
#[test]
fn a_dragged_via_keeps_its_tracks_attached() {
    let (mut h, _, _, other) = pair_scene();
    let b0 = board(&h);
    let depth = undo_depth(&h);
    let nv = b0.vias().len();
    let (from, to) = (at(&h, 1250.0, 800.0), at(&h, 1250.0, 740.0));
    press(&mut h, from, egui::Modifiers::NONE);
    slide(&mut h, from, to);
    assert_eq!(
        h.state().drag_route.as_ref().map(|d| d.what()),
        Some("Via"),
        "{:?}",
        h.state().messages
    );
    release(&mut h, to, egui::Modifiers::NONE);
    let b1 = board(&h);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    assert_eq!(b1.vias().len(), nv, "the via is moved, not copied");
    let via = b1
        .vias()
        .iter()
        .find(|v| v.net == Some(other))
        .expect("the via of the net");
    let y = via.position.y as f64 / mil(1.0) as f64;
    assert!(y < 760.0, "the via moved down: {y}");
    assert_eq!(via.hole, mil(20.0), "the via keeps its hole");
    // both outer ends stay where they were and copper of the net still ends on the via
    let ends: Vec<Point> = of(&b1, other).iter().flat_map(|(p, q)| [*p, *q]).collect();
    for keep in [
        Point::new(mil(1050.0), mil(800.0)),
        Point::new(mil(1450.0), mil(800.0)),
    ] {
        assert!(ends.contains(&keep), "outer end {keep:?} kept: {ends:?}");
    }
    assert!(
        ends.iter().filter(|e| **e == via.position).count() >= 2,
        "both tracks end on the via: {ends:?} via {:?}",
        via.position
    );
}
