//! Q-095 (Q-042 leftovers): Route menu accelerators U, T / U, I / U, R / U, P / U, S; keys 3 / 4 cycle the width /
//! via size of the rules and Shift+B the pair's width / gap; the centre handle of a selected track breaks it and drags
//! the new corner (Space: vertex action Keep 45° ↔ Deform); locked copper that stops a push gets a lock mark; the
//! heads-up display names the rule that blocks the head (clearance to an object, board outline clearance at the edge);
//! clearance boundaries (Ctrl+W while routing). Synthetic sample project with test tracks added.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";
const Y: f64 = 1100.0;
const GAP: f64 = 30.0;
const W: f64 = 10.0;

struct Scene {
    h: Harness<'static, TracetiumApp>,
    a: tr_model::NetId,
    b: tr_model::NetId,
    /// The neighbour track (net `b`).
    nb: tr_model::TrackId,
}

fn scene(tag: &str) -> Scene {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-q095-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let (a, b, nb) = {
        let ed = app.project.as_mut().unwrap().board_editor(DOC).unwrap();
        let mut nets = ed.board.nets().iter().map(|n| n.id);
        let (a, b) = (nets.next().unwrap(), nets.next().unwrap());
        let top = tr_model::Layer::Copper(0);
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        let before: Vec<tr_model::TrackId> = ed.board.tracks().iter().map(|t| t.id).collect();
        ed.add_tracks(
            &[
                (top, p(1050.0, Y), p(1500.0, Y), mil(W), Some(a)),
                (top, p(1050.0, Y + GAP), p(1500.0, Y + GAP), mil(W), Some(b)),
            ],
            "Test Tracks",
        );
        let nb = ed
            .board
            .tracks()
            .iter()
            .find(|t| !before.contains(&t.id) && t.net == Some(b))
            .unwrap()
            .id;
        (a, b, nb)
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    Scene { h, a, b, nb }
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

fn press(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2) {
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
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

fn release(h: &mut Harness<'static, TracetiumApp>, to: egui::Pos2) {
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, p: egui::Pos2) {
    press(h, p);
    release(h, p);
}

/// Tracks of `net` as (start, end), each end-ordered, sorted.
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

fn said(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.state().messages.iter().any(|m| m.contains(t))
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

#[test]
fn u_accelerators_start_the_route_menu_commands_and_3_4_cycle_the_rule_values() {
    let Scene { mut h, .. } = scene("keys");
    h.hover_at(at(&h, 1275.0, 900.0));
    h.run();
    for (k, tool) in [
        (egui::Key::T, Tool::BoardRoute),
        (egui::Key::I, Tool::BoardPairRoute),
        (egui::Key::R, Tool::BoardTune),
        (egui::Key::P, Tool::BoardPairTune),
        (egui::Key::S, Tool::BoardSkewTune),
    ] {
        key(&mut h, egui::Key::U);
        key(&mut h, k);
        assert_eq!(h.state().tool.as_ref(), Some(&tool), "U, {k:?}");
        key(&mut h, egui::Key::Escape);
        key(&mut h, egui::Key::Escape);
        assert_eq!(h.state().tool, None, "Esc leaves {tool:?}");
    }
    // the menu shows the accelerators
    // routing: 3 = next width of the Width rule, 4 = next via size; the 3D view does not open
    key(&mut h, egui::Key::U);
    key(&mut h, egui::Key::T);
    let b = board(&h);
    let r = b.width_rule(None, tr_model::Layer::Copper(0));
    let (vd, vh) = b.via_style(None);
    key(&mut h, egui::Key::Num3);
    assert!(
        said(&h, "Interactive Routing: width"),
        "{:?}",
        h.state().messages
    );
    assert!(
        said(
            &h,
            &format!(
                "width {:.3} mm (Max of the Width rule)",
                tr_model::units::to_mm(r.max)
            )
        ),
        "{:?}",
        h.state().messages
    );
    key(&mut h, egui::Key::Num3);
    assert!(said(
        &h,
        &format!(
            "width {:.3} mm (Min of the Width rule)",
            tr_model::units::to_mm(r.min)
        )
    ));
    key(&mut h, egui::Key::Num4);
    assert!(
        said(
            &h,
            &format!(
                "via {:.3} / {:.3} mm (Max of the Routing Via Style rule)",
                tr_model::units::to_mm(vd.max),
                tr_model::units::to_mm(vh.max)
            )
        ),
        "{:?}",
        h.state().messages
    );
    assert!(
        !h.state()
            .project
            .as_ref()
            .unwrap()
            .view3d
            .get(DOC)
            .is_some_and(|v| v.on),
        "3 does not switch to the 3D view while routing"
    );
    let rs = h.state().route.as_ref().expect("route session");
    assert_eq!(rs.width_pick_now(), tr_ui::route::RulePick::Min);
    assert_eq!(rs.via_pick_now(), tr_ui::route::RulePick::Max);
    assert!(
        h.query_all(By::new().label_contains("(Min, 3)")).count() >= 1,
        "the heads-up display names the pick"
    );
}

#[test]
fn width_and_via_picks_cycle_through_the_typed_value() {
    use tr_ui::route::{RouteSession, RulePick};
    let Scene { h, a, .. } = scene("picks");
    let b = board(&h);
    let r = b.width_rule(Some(a), tr_model::Layer::Copper(0));
    let mut rs = RouteSession::new(DOC, &b, 0);
    assert_eq!(rs.width_pick_now(), RulePick::Preferred);
    assert_eq!(rs.next_width(&b, Some(a), 0), RulePick::Max);
    assert_eq!(rs.width, Some(r.max));
    assert_eq!(rs.next_width(&b, Some(a), 0), RulePick::Min);
    assert_eq!(rs.next_width(&b, Some(a), 0), RulePick::Preferred);
    assert_eq!(rs.width, None, "Preferred follows the rule");
    rs.type_width(mil(13.0));
    assert_eq!(rs.width_pick_now(), RulePick::User);
    assert_eq!(rs.next_width(&b, Some(a), 0), RulePick::Min);
    rs.next_width(&b, Some(a), 0);
    rs.next_width(&b, Some(a), 0);
    assert_eq!(rs.next_width(&b, Some(a), 0), RulePick::User);
    assert_eq!(rs.width, Some(mil(13.0)), "the typed width comes back");
    let (d, hole) = b.via_style(Some(a));
    assert_eq!(rs.next_via(&b, Some(a)), RulePick::Max);
    assert_eq!(rs.via, (Some(d.max), Some(hole.max)));
    rs.type_via(Some(mil(30.0)), None);
    assert_eq!(rs.next_via(&b, Some(a)), RulePick::Min);
    rs.next_via(&b, Some(a));
    rs.next_via(&b, Some(a));
    assert_eq!(rs.next_via(&b, Some(a)), RulePick::User);
    assert_eq!(rs.via, (Some(mil(30.0)), Some(hole.preferred)));
}

/// Min and Max of an earlier route are those of the net routed now; a typed size stays what was typed.
#[test]
fn min_and_max_follow_the_rule_of_the_net_being_routed() {
    use tr_model::rules::{Range3, RuleKind, Scope};
    use tr_ui::route::{RouteSession, RulePick};
    let range = |min: f64, preferred: f64, max: f64| Range3 {
        min: mil(min),
        preferred: mil(preferred),
        max: mil(max),
    };
    let mut b = tr_model::BoardBuilder::new(2, 0);
    let power = b.net("PWR");
    let mut rule = |name: &str, scope: Scope, kind: RuleKind| {
        b.add_rule(
            name,
            if name.ends_with('P') { 1 } else { 2 },
            scope,
            Scope::All,
            kind,
        );
    };
    let of_power = || Scope::Net("PWR".into());
    let width = |width: Range3| RuleKind::Width { width };
    let via = |diameter: Range3, hole: Range3| RuleKind::ViaStyle { diameter, hole };
    rule("W_P", of_power(), width(range(40.0, 50.0, 60.0)));
    rule("W", Scope::All, width(range(6.0, 10.0, 20.0)));
    let vias = (range(50.0, 60.0, 70.0), range(25.0, 30.0, 35.0));
    rule("V_P", of_power(), via(vias.0, vias.1));
    let vias = (range(18.0, 24.0, 30.0), range(8.0, 12.0, 15.0));
    rule("V", Scope::All, via(vias.0, vias.1));
    let b = b.build();
    let mut first = RouteSession::new(DOC, &b, 0);
    while first.next_width(&b, None, 0) != RulePick::Min {}
    while first.next_via(&b, None) != RulePick::Max {}
    let mut next = RouteSession::new(DOC, &b, 0);
    next.take_sizes(first.sizes());
    let sizes = |rs: &RouteSession, net| {
        let s = rs.settings(&b, net, 0);
        (s.width, s.via_diameter, s.via_hole)
    };
    assert_eq!(sizes(&next, Some(power)), (mil(40.0), mil(70.0), mil(35.0)));
    assert_eq!(sizes(&next, None), (mil(6.0), mil(30.0), mil(15.0)));
    // typed ones are numbers; the hole nobody typed follows the rule
    next.type_width(mil(13.0));
    next.type_via(Some(mil(55.0)), None);
    assert_eq!(sizes(&next, Some(power)), (mil(13.0), mil(55.0), mil(30.0)));
    assert_eq!(sizes(&next, None), (mil(13.0), mil(55.0), mil(12.0)));
}

#[test]
fn pair_width_gap_picks_follow_the_pair_rule() {
    use tr_model::rules::{Range3, RuleKind, Scope};
    use tr_ui::route::{PairPrefs, RulePick};
    let mut bb = tr_model::Board::builder(2, mil(62.0));
    let p = bb.net("D_P");
    let n = bb.net("D_N");
    let id = bb.add_diff_pair("D", p, n);
    let r3 = |a: f64, b: f64, c: f64| Range3 {
        min: mil(a),
        preferred: mil(b),
        max: mil(c),
    };
    bb.add_rule(
        "DiffPairsRouting",
        1,
        Scope::All,
        Scope::All,
        RuleKind::DiffPair {
            width: r3(6.0, 8.0, 10.0),
            gap: r3(5.0, 7.0, 9.0),
            max_uncoupled: 0,
        },
    );
    let b = bb.build();
    let dp = b.diff_pairs().get(id).unwrap().clone();
    let mut pp = PairPrefs::default();
    assert_eq!(pp.next_pick(), RulePick::Max);
    pp.pick = Some(RulePick::Max);
    let st = pp.style(&b, &dp, 0);
    assert_eq!((st.width, st.gap), (mil(10.0), mil(9.0)));
    pp.pick = Some(pp.next_pick());
    assert_eq!(pp.pick, Some(RulePick::Min), "no typed values: Max → Min");
    let st = pp.style(&b, &dp, 0);
    assert_eq!((st.width, st.gap), (mil(6.0), mil(5.0)));
    pp.width = Some(mil(9.0));
    pp.pick = Some(RulePick::Max);
    assert_eq!(pp.next_pick(), RulePick::User);
    pp.pick = Some(RulePick::User);
    assert_eq!(pp.style(&b, &dp, 0).width, mil(9.0), "the typed width");
    assert_eq!(
        pp.style(&b, &dp, 0).gap,
        mil(7.0),
        "no typed gap: preferred"
    );
}

#[test]
fn centre_handle_breaks_the_selected_track_and_space_deforms_the_corner() {
    let Scene { mut h, a, .. } = scene("break");
    let b0 = board(&h);
    let depth = undo_depth(&h);
    // select the track (a click), then its centre handle
    let sel_at = at(&h, 1150.0, Y);
    click(&mut h, sel_at);
    assert_eq!(
        h.state().project.as_ref().unwrap().board_selection[DOC].len(),
        1
    );
    let ty = Y - 120.0;
    let (from, to) = (at(&h, 1275.0, Y), at(&h, 1275.0, ty));
    press(&mut h, from);
    slide(&mut h, from, to);
    {
        let ds = h.state().drag_route.as_ref().expect("a break drag runs");
        assert!(ds.broken);
        assert_eq!(ds.what(), "Track (Break)");
        assert!(ds.moves(), "{:?} {:?}", ds.blocked, ds.applied);
        assert!(
            h.query_all(By::new().label_contains("Vertex action Keep 45°"))
                .count()
                >= 1
        );
    }
    release(&mut h, to);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    let b1 = board(&h);
    let t1 = of(&b1, a);
    assert!(t1.len() >= 3, "45° legs: {t1:?}");
    // the pieces keep the track's width (Q-125: they lost twice the arc chord tolerance)
    assert!(
        b1.tracks()
            .iter()
            .filter(|t| t.net == Some(a))
            .all(|t| t.width == mil(W)),
        "width kept"
    );
    // the ends stay, the new corner went up
    let ends: Vec<Point> = t1.iter().flat_map(|(p, q)| [*p, *q]).collect();
    assert!(ends.contains(&Point::new(mil(1050.0), mil(Y))));
    assert!(ends.contains(&Point::new(mil(1500.0), mil(Y))));
    assert!(
        ends.iter().any(|p| (p.y - mil(ty)).abs() < mil(2.0)),
        "{t1:?}"
    );
    // Edit › Undo names the break
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(of(&board(&h), a), of(&b0, a));
    // again with Space during the drag: Deform – two straight legs to the corner
    click(&mut h, sel_at);
    press(&mut h, from);
    slide(&mut h, from, to);
    h.key_press(egui::Key::Space);
    h.step();
    h.step();
    assert_eq!(
        h.state().board_defaults.drag.vertex,
        tr_ui::route::VertexAction::Deform
    );
    assert!(said(&h, "Drag: vertex action Deform"));
    slide(&mut h, to, to);
    release(&mut h, to);
    let t2 = of(&board(&h), a);
    assert_eq!(t2.len(), 2, "two straight legs: {t2:?}");
    assert!(
        t2.iter().all(|(p, q)| p.y != q.y && p.x != q.x),
        "any-angle legs: {t2:?}"
    );
    assert_eq!(undo_depth(&h), depth + 1);
    // Space once more (Q-125): Smooth – the corners of the re-shaped legs get tangent arcs
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(of(&board(&h), a), of(&b0, a));
    let arcs0 = board(&h).arcs().iter().filter(|x| x.net == Some(a)).count();
    click(&mut h, sel_at);
    press(&mut h, from);
    slide(&mut h, from, to);
    h.key_press(egui::Key::Space);
    h.step();
    h.step();
    assert_eq!(
        h.state().board_defaults.drag.vertex,
        tr_ui::route::VertexAction::Smooth
    );
    assert!(said(&h, "Drag: vertex action Smooth"));
    slide(&mut h, to, to);
    assert!(
        h.query_all(By::new().label_contains("Vertex action Smooth"))
            .count()
            >= 1
    );
    assert!(
        h.query_all(By::new().label_contains("arc(s) at the corners"))
            .count()
            >= 1,
        "the heads-up display counts the arcs"
    );
    release(&mut h, to);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    assert!(said(
        &h,
        "arc(s) inserted at the corners (vertex action Smooth)"
    ));
    let b3 = board(&h);
    let arcs: Vec<&tr_model::Arc> = b3.arcs().iter().filter(|x| x.net == Some(a)).collect();
    assert!(arcs.len() >= arcs0 + 2, "arcs at the corners: {arcs:?}");
    assert!(
        arcs.iter()
            .all(|x| x.radius <= mil(2.0 * W) + 10 && x.width == mil(W)),
        "radius ≤ twice the width: {arcs:?}"
    );
    // the ends stay
    let ends: Vec<Point> = of(&b3, a).iter().flat_map(|(p, q)| [*p, *q]).collect();
    assert!(ends.contains(&Point::new(mil(1050.0), mil(Y))));
    assert!(ends.contains(&Point::new(mil(1500.0), mil(Y))));
    // Space wraps round to Keep 45°
    assert_eq!(
        tr_ui::route::VertexAction::Smooth.next(),
        tr_ui::route::VertexAction::Keep45
    );
}

/// Q-125: the end handles of the one selected track – a press-drag on one moves that end (the last leg re-shaped with
/// 45° pieces, the other end stays), ONE undo step "Drag Track End".
#[test]
fn an_end_handle_moves_the_end_of_the_selected_track() {
    let Scene { mut h, a, .. } = scene("endh");
    let b0 = board(&h);
    let depth = undo_depth(&h);
    let sel_at = at(&h, 1150.0, Y);
    click(&mut h, sel_at);
    let (from, to) = (at(&h, 1500.0, Y), at(&h, 1560.0, Y - 80.0));
    press(&mut h, from);
    slide(&mut h, from, to);
    {
        let ds = h.state().drag_route.as_ref().expect("an end drag runs");
        assert_eq!(ds.what(), "Track End");
        assert!(ds.moves(), "{:?} {:?}", ds.blocked, ds.applied);
    }
    release(&mut h, to);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    let t1 = of(&board(&h), a);
    let ends: Vec<Point> = t1.iter().flat_map(|(p, q)| [*p, *q]).collect();
    assert!(ends.contains(&Point::new(mil(1050.0), mil(Y))), "{t1:?}");
    assert!(!ends.contains(&Point::new(mil(1500.0), mil(Y))), "{t1:?}");
    assert!(
        ends.iter()
            .any(|p| (p.x - mil(1560.0)).abs() < mil(2.0) && (p.y - mil(Y - 80.0)).abs() < mil(2.0)),
        "the end went to the cursor: {t1:?}"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(of(&board(&h), a), of(&b0, a));
    assert_eq!(undo_depth(&h), depth);
}

#[test]
fn a_locked_track_that_stops_a_push_gets_the_lock_mark() {
    let Scene { mut h, b, nb, .. } = scene("lock");
    let _ = b;
    {
        let lb = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .boards
            .get_mut(DOC)
            .unwrap();
        let lb = lb.as_mut().unwrap();
        lb.ed.edit_with("Lock", |bb| {
            bb.track_mut(nb).unwrap().flags.locked = true;
        });
    }
    h.run();
    let (from, to) = (at(&h, 1275.0, Y), at(&h, 1275.0, Y + 25.0));
    press(&mut h, from);
    slide(&mut h, from, to);
    {
        let ds = h.state().drag_route.as_ref().expect("a router drag runs");
        let at = ds.locked_at.expect("the lock mark");
        assert!(
            (at.y - mil(Y + GAP)).abs() < mil(1.0),
            "on the locked track: {at:?}"
        );
        assert!(
            ds.blocked
                .as_deref()
                .is_some_and(|t| t.contains("locked copper")),
            "{:?}",
            ds.blocked
        );
    }
    assert!(
        h.query_all(By::new().label_contains("Stopped by locked copper"))
            .count()
            >= 1
    );
    key(&mut h, egui::Key::Escape);
    release(&mut h, to);
}

#[test]
fn the_blocking_rule_is_named_for_copper_and_for_the_board_edge() {
    let Scene { h, a, b, .. } = scene("block");
    let board = board(&h);
    let world = tr_route::model::import(&board);
    let rules = tr_route::model::BoardRules::with_overrides(&board, &world);
    // from between the two tracks across the neighbour: its clearance stops a track of net a
    let t = tr_ui::route::blocking::blocking_rule(
        &board,
        &world,
        &rules,
        Some(a),
        0,
        mil(W),
        Point::new(mil(1275.0), mil(Y + 12.0)),
        Point::new(mil(1275.0), mil(Y + GAP + 10.0)),
    )
    .expect("something is in the way");
    let other = board.net_name(Some(b)).unwrap();
    assert!(t.starts_with("Blocked by"), "{t}");
    assert!(t.contains("track of"), "{t}");
    assert!(
        t.contains(other) || t.contains("pad") || t.contains("via"),
        "{t}"
    );
    // out over the board edge
    let bb = board.bbox();
    let c = Point::new((bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2);
    let far = Point::new(bb.max.x + mil(200.0), mil(150.0).max(bb.min.y + mil(150.0)));
    let near_edge = Point::new(bb.max.x - mil(100.0), far.y);
    let e = tr_ui::route::blocking::blocking_rule(
        &board,
        &world,
        &rules,
        Some(a),
        0,
        mil(W),
        near_edge,
        far,
    )
    .expect("the edge is in the way");
    assert!(e.contains("board edge"), "{e}");
    assert!(e.contains("Board Outline Clearance"), "{e}");
    let _ = c;
}

#[test]
fn a_stopped_head_names_its_rule_and_ctrl_w_draws_clearance_boundaries() {
    let Scene { mut h, a, .. } = scene("hud");
    h.hover_at(at(&h, 1275.0, 900.0));
    h.run();
    key(&mut h, egui::Key::U);
    key(&mut h, egui::Key::T);
    assert_eq!(h.state().tool.as_ref(), Some(&Tool::BoardRoute));
    // start on the track of net a, Stop At First Obstacle, pointer beyond the neighbour
    let s = at(&h, 1100.0, Y);
    click(&mut h, s);
    assert_eq!(
        h.state().route.as_ref().unwrap().start.map(|x| x.2),
        Some(Some(a))
    );
    h.state_mut().route.as_mut().unwrap().mode = tr_ui::route::RouteUiMode::StopAtFirst;
    let beyond = at(&h, 1100.0, Y + GAP + 60.0);
    h.hover_at(beyond);
    h.run();
    h.run_steps(20);
    {
        let rs = h.state().route.as_ref().unwrap();
        assert!(!rs.reached);
        let b = rs.blocked_by.as_deref().expect("the blocking rule");
        assert!(b.starts_with("Blocked by"), "{b}");
    }
    assert!(
        h.query_all(By::new().label_contains("Blocked by")).count() >= 1,
        "the heads-up display / status bar names it"
    );
    // Ctrl+W: clearance boundaries of the copper near the cursor
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    assert!(h.state().board_defaults.route_boundaries);
    assert!(said(&h, "Interactive Routing: clearance boundaries shown"));
    h.run_steps(3);
    let n: usize = h
        .ctx
        .data(|d| d.get_temp(egui::Id::new(("route_boundaries", DOC))))
        .unwrap_or(0);
    assert!(n >= 1, "boundaries drawn: {n}");
    assert_eq!(
        h.state().tool.as_ref(),
        Some(&Tool::BoardRoute),
        "Ctrl+W keeps the tool"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    assert!(!h.state().board_defaults.route_boundaries);
}

/// Found by the routekeys ui-script: a track placed in this session and then locked (Properties › Locked) was
/// refused by the writer's self-check – new records were always written unlocked. Now the lock is saved.
#[test]
fn a_new_track_that_was_locked_is_saved_locked() {
    let Scene { mut h, nb, .. } = scene("locksave");
    let (start, end) = {
        let lb = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .boards
            .get_mut(DOC)
            .unwrap();
        let lb = lb.as_mut().unwrap();
        lb.ed.edit_with("Lock Track", |bb| {
            bb.track_mut(nb).unwrap().flags.locked = true;
        });
        let t = lb.board().track(nb).unwrap();
        (t.start, t.end)
    };
    h.run();
    h.hover_at(at(&h, 1275.0, 900.0));
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    assert!(said(&h, "Saved "), "{:?}", h.state().messages);
    let path = h.state().project.as_ref().unwrap().dir.join(DOC);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let t = back
        .tracks()
        .iter()
        .find(|t| t.start == start && t.end == end)
        .expect("the new track is in the file");
    assert!(t.flags.locked, "saved locked");
}
