//! Q-102 (Q-051 leftovers): Place › Line without nanometre jogs, clickable Gloss / Retrace lines, Hugging Style
//! Rounded, Retrace of arcs, Gloss / Retrace of a differential pair whose both members are selected, Edit Net ›
//! Remove Loops, Automatically Terminate Routing and follow mode of a pair – each on the synthetic sample board
//! (40 × 30 mm; nets GND, SIG, DP_P / DP_N = pair "DP" with pads P1 / N1 at x 6.4 mm and P2 / N2 at x 33 mm).
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mm, to_refeda, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(g(mm(x)), g(mm(y)))
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-q102-{tag}-{}", std::process::id()));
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

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth()
}

fn add_pts(
    h: &mut Harness<'static, TracetiumApp>,
    net: &str,
    pts: &[Point],
    w: i64,
) -> Vec<tr_model::TrackId> {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let n = ed.board.net_by_name(net).map(|n| n.id);
    let segs: Vec<_> = pts
        .windows(2)
        .map(|s| (tr_model::Layer::Copper(0), s[0], s[1], g(w), n))
        .collect();
    ed.add_tracks(&segs, "Place Track")
}

fn add_run(
    h: &mut Harness<'static, TracetiumApp>,
    net: &str,
    pts: &[(f64, f64)],
    w: f64,
) -> Vec<tr_model::TrackId> {
    let p: Vec<Point> = pts.iter().map(|q| pt(q.0, q.1)).collect();
    add_pts(h, net, &p, mm(w))
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[tr_model::ObjectId]) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.to_string(), ids.to_vec());
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = view.to_screen(Point::new(mm(x), mm(y)));
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn hover(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(Point::new(mm(x), mm(y))));
    h.run();
    h.run_steps(150);
    h.run();
}

fn tool(h: &mut Harness<'static, TracetiumApp>, key: egui::Key, at: (f64, f64)) {
    hover(h, at.0, at.1);
    h.key_press_modifiers(egui::Modifiers::CTRL, key);
    h.run();
    h.run();
}

fn drc(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut().design_rule_check(DOC);
    h.state().messages[0]
        .split(" (")
        .next()
        .unwrap()
        .to_string()
}

/// Place › Line: a click 3 nm off 45° (or off 0° / 90°) gets no corner – one straight track, never a piece of a few
/// nanometres.
#[test]
fn corner45_leaves_no_nanometre_jog() {
    let a = Point::new(0, 0);
    let nm = tr_model::units::UNITS_PER_NM;
    for b in [
        Point::new(mm(2.0), mm(2.0) + 3 * nm),
        Point::new(mm(2.0) - 254, mm(-2.0)),
        Point::new(mm(5.0), 4 * nm),
        Point::new(-7 * nm, mm(3.0)),
    ] {
        assert_eq!(tr_ui::corner45(a, b), a, "{b:?}");
    }
    // a real corner stays
    assert_eq!(
        tr_ui::corner45(a, Point::new(mm(5.0), mm(2.0))),
        Point::new(mm(3.0), 0)
    );
    assert_eq!(tr_ui::CORNER_JOG_TOL, 10 * nm);
}

/// Gloss Selected with a locked track in the selection: the [Info] line about it is a Messages row that jumps to
/// that track (selects it); Hugging Style Rounded turns the corner of a run gloss cannot shorten into an arc (one undo
/// step, saved as an arc, no new violation); the summary row jumps to the new copper.
#[test]
fn gloss_lines_jump_and_rounded_hugging_makes_arcs() {
    let (mut h, dir) = harness("rounded");
    // the selected middle (27,28) → (31,28) → (33,26) is already the shortest 45° path between its fixed ends:
    // only Rounded changes it
    let run = add_run(
        &mut h,
        "SIG",
        &[
            (25.0, 28.0),
            (27.0, 28.0),
            (31.0, 28.0),
            (33.0, 26.0),
            (35.0, 26.0),
        ],
        0.254,
    );
    let locked = add_run(&mut h, "SIG", &[(27.0, 24.0), (30.0, 24.0)], 0.254)[0];
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        ed.edit_with("Lock", |b| {
            if let Some(t) = b.track_mut(locked) {
                t.flags.locked = true;
            }
        });
    }
    h.run();
    let clean = drc(&mut h);
    let mut sel: Vec<tr_model::ObjectId> = run[1..3].iter().map(|t| (*t).into()).collect();
    sel.push(locked.into());
    select(&mut h, &sel);
    h.state_mut().board_defaults.gloss.rounded = true;
    let d0 = depth(&h);
    let arcs0 = board(&h).arcs().len();
    let n0 = h.state().messages.len();
    let rep = h.state_mut().gloss_selected(DOC);
    h.run();
    assert_eq!(depth(&h), d0 + 1, "one undo step");
    let b1 = board(&h);
    let made = b1.arcs().len() - arcs0;
    assert_eq!(made, 1, "the corner became an arc: {}", rep.summary);
    assert!(
        rep.summary.starts_with("Gloss Selected: 1 section")
            && rep.summary.contains("1 corner rounded, 1 skipped"),
        "{}",
        rep.summary
    );
    // the [Info] line about the locked track jumps to it
    let msgs = h.state().messages.clone();
    let info = (n0..msgs.len())
        .find(|i| msgs[*i].contains("skipped immovable track(s)"))
        .expect("the immovable line");
    assert!(h.state().message_target(info).is_some());
    assert!(h.state_mut().message_jump(info));
    h.run();
    let sel_now = h
        .state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap();
    assert_eq!(sel_now, vec![tr_model::ObjectId::from(locked)]);
    // the summary row has a target too (the new copper)
    let sum = (n0..msgs.len())
        .find(|i| msgs[*i].starts_with("Gloss Selected: 1 section"))
        .unwrap();
    assert!(h.state().message_target(sum).is_some());
    assert_eq!(drc(&mut h), clean, "no new violation");
    // saved and read again: the arcs are in the file
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.arcs().len(), arcs0 + made);
}

/// Retrace Selected on a selected arc: its width becomes the rule width (path kept, one undo step); Gloss leaves an
/// arc alone and says so (a row that jumps to it).
#[test]
fn retrace_sets_the_width_of_a_selected_arc() {
    let (mut h, _dir) = harness("arc");
    let arc = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        let sig = ed.board.net_by_name("SIG").map(|n| n.id);
        ed.add_arc(
            tr_model::Layer::Copper(0),
            pt(32.0, 26.0),
            g(mm(2.0)),
            0.0,
            90.0,
            g(mm(0.2)),
            sig,
            "Place Arc",
        )
    };
    h.run();
    select(&mut h, &[arc.into()]);
    let g0 = h.state_mut().gloss_selected(DOC);
    assert!(g0
        .notes
        .iter()
        .any(|n| n.contains("arcs are kept as they are (1 skipped)")));
    let d0 = depth(&h);
    h.state_mut().board_defaults.gloss.set_width = tr_ui::route::SetWidth::Max;
    let rule = board(&h).width_rule(
        board(&h).net_by_name("SIG").map(|n| n.id),
        tr_model::Layer::Copper(0),
    );
    let rep = h.state_mut().retrace_selected(DOC);
    h.run();
    assert_eq!(rep.changed, 1, "{rep:?}");
    assert_eq!(depth(&h), d0 + 1);
    let a = board(&h)
        .arc(arc)
        .cloned()
        .expect("the arc keeps its object");
    assert_eq!(a.width, rule.max);
    assert_eq!((a.radius, a.center), (g(mm(2.0)), pt(32.0, 26.0)));
}

/// Both members of the sample pair as a detour, selected together: Gloss Selected glosses them AS A PAIR (both
/// shorter, one undo step, no new violation); Retrace Selected with Set Diff Pair Gap Custom moves the members to the
/// new gap around the same centre line.
#[test]
fn a_selected_pair_is_glossed_and_retraced_as_a_pair() {
    let (mut h, _dir) = harness("pair");
    // a Differential Pairs Routing rule for DP: gap 0.254 (the board clearance – the DRC checks Clearance between the
    // members) … 0.40 mm
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        let w = ed.board.width_rule(None, tr_model::Layer::Copper(0));
        ed.edit_with("Add Rule", |b| {
            b.add_rule(
                "DP",
                1,
                tr_model::Scope::DiffPair("DP".into()),
                tr_model::Scope::All,
                tr_model::RuleKind::DiffPair {
                    width: tr_model::Range3 {
                        min: w.min,
                        preferred: w.preferred,
                        max: w.max,
                    },
                    gap: tr_model::Range3 {
                        min: g(mm(0.254)),
                        preferred: g(mm(0.254)),
                        max: g(mm(0.4)),
                    },
                    max_uncoupled: 0,
                },
            );
        });
    }
    h.run();
    let b0 = board(&h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    let st = tr_route::diffpair::PairStyle::from_rules(&b0, &dp, 0);
    let centre: Vec<Point> = [
        (24.0, 22.0),
        (26.0, 22.0),
        (28.0, 24.0),
        (32.0, 24.0),
        (34.0, 22.0),
        (36.0, 22.0),
    ]
    .iter()
    .map(|q| pt(q.0, q.1))
    .collect();
    let off = st.member_offset();
    let snap = |v: Vec<Point>| -> Vec<Point> {
        v.into_iter().map(|p| Point::new(g(p.x), g(p.y))).collect()
    };
    let p = add_pts(
        &mut h,
        "DP_P",
        &snap(tr_route::diffpair::offset_path(&centre, off)),
        st.width,
    );
    let n = add_pts(
        &mut h,
        "DP_N",
        &snap(tr_route::diffpair::offset_path(&centre, -off)),
        st.width,
    );
    h.run();
    let clean = drc(&mut h);
    let len = |b: &tr_model::Board, net: &str| -> f64 {
        let id = b.net_by_name(net).map(|n| n.id);
        b.tracks()
            .iter()
            .filter(|t| t.net == id)
            .map(|t| ((t.end.x - t.start.x) as f64).hypot((t.end.y - t.start.y) as f64))
            .sum()
    };
    let (lp, ln) = (len(&board(&h), "DP_P"), len(&board(&h), "DP_N"));
    let mut sel: Vec<tr_model::ObjectId> = p.iter().map(|t| (*t).into()).collect();
    sel.extend(n.iter().map(|t| tr_model::ObjectId::from(*t)));
    select(&mut h, &sel);
    let d0 = depth(&h);
    let rep = h.state_mut().gloss_selected(DOC);
    h.run();
    assert!(
        rep.summary.contains("(1 as differential pair(s))"),
        "{}",
        rep.summary
    );
    assert_eq!(depth(&h), d0 + 1);
    let b1 = board(&h);
    assert!(len(&b1, "DP_P") < lp - mm(1.0) as f64 && len(&b1, "DP_N") < ln - mm(1.0) as f64);
    assert_eq!(drc(&mut h), clean, "no new violation");
    // Retrace: the glossed members (selected) get a wider gap
    let gap = st.gap + mm(0.1);
    {
        let gp = &mut h.state_mut().board_defaults.gloss;
        gp.set_gap = tr_ui::route::SetWidth::Custom;
        gp.custom_gap = Some(gap);
        gp.set_width = tr_ui::route::SetWidth::Current;
    }
    let rep = h.state_mut().retrace_selected(DOC);
    h.run();
    // the custom gap (preferred + 0.1 mm) is inside the rule: the members move apart around the same centre line
    assert!(
        rep.summary
            .starts_with("Retrace Selected: 2 sections (1 as differential pair(s))"),
        "{} {:?}",
        rep.summary,
        rep.notes
    );
    let b2 = board(&h);
    let ys = |net: &str| -> Vec<i64> {
        let id = b2.net_by_name(net).map(|n| n.id);
        b2.tracks()
            .iter()
            .filter(|t| {
                t.net == id && t.start.y == t.end.y && (t.end.x - t.start.x).abs() > mm(4.0)
            })
            .map(|t| t.start.y)
            .collect()
    };
    let rule_gap = match b2.diff_pair_rule(&dp).map(|r| &r.kind) {
        Some(tr_model::RuleKind::DiffPair { gap: r, .. }) => gap.clamp(r.min, r.max),
        _ => st.gap,
    };
    let (yp, yn) = (ys("DP_P"), ys("DP_N"));
    assert!(
        yp.iter().any(|a| yn
            .iter()
            .any(|b| ((a - b).abs() - (st.width + rule_gap)).abs() <= 2000)),
        "{yp:?} {yn:?} {}",
        st.width + rule_gap
    );
    assert_eq!(drc(&mut h), clean, "no new violation after Retrace");
}

/// Edit Net › Remove Loops off for SIG: a re-route between two points of an old SIG route keeps the old route (the
/// board-wide switch stays on) and says why; the switch is one undo step and is saved with the board.
#[test]
fn edit_net_remove_loops_off_keeps_the_loop() {
    let (mut h, dir) = harness("editnet");
    add_run(
        &mut h,
        "SIG",
        &[
            (27.0, 28.0),
            (29.0, 28.0),
            (31.0, 26.0),
            (34.0, 26.0),
            (36.0, 28.0),
            (38.0, 28.0),
        ],
        0.254,
    );
    h.run();
    let sig = board(&h).net_by_name("SIG").unwrap().id;
    assert!(h.state_mut().open_edit_net(DOC, sig));
    h.run();
    {
        let w = h.state_mut().edit_net.as_mut().unwrap();
        assert!(w.remove_loops && !w.hide_connections);
        w.remove_loops = false;
    }
    let d0 = depth(&h);
    assert!(h.state_mut().edit_net_ok());
    assert!(h.state().edit_net.is_none());
    assert_eq!(depth(&h), d0 + 1);
    assert!(board(&h).net(sig).unwrap().keep_loops);
    h.state_mut().board_defaults.routing.keep_antennas = true;
    let n0 = board(&h).tracks().len();
    tool(&mut h, egui::Key::W, (28.0, 28.0));
    click(&mut h, 28.0, 28.0);
    click(&mut h, 37.0, 28.0);
    assert_eq!(board(&h).tracks().len(), n0 + 1, "nothing removed");
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("loop removal is off for net SIG (Edit Net › Remove Loops)")),
        "{:?}",
        h.state().messages
    );
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(back.net_by_name("SIG").unwrap().keep_loops);
    assert!(!back.net_by_name("GND").unwrap().keep_loops);
}

/// Automatically Terminate Routing: a GND route from the part's GND pad that ends on the free GND pad is finished –
/// the tool stays, no route is in progress; off, the route goes on from the pad.
#[test]
fn automatically_terminate_routing_ends_the_route_at_the_target_pad() {
    let (mut h, _dir) = harness("terminate");
    // Q-129: on by default (the reference's default)
    assert!(h.state().board_defaults.routing.auto_terminate());
    tool(&mut h, egui::Key::W, (14.478, 15.24));
    click(&mut h, 14.478, 15.24);
    assert!(h.state().route.as_ref().unwrap().start.is_some());
    click(&mut h, 7.62, 22.86);
    let rs = h.state().route.as_ref().unwrap();
    assert!(rs.start.is_none(), "the route is finished");
    assert_eq!(
        h.state().tool,
        Some(tr_ui::Tool::BoardRoute),
        "the tool stays"
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m
                .contains("reached pad 1 of its net – finished (Automatically Terminate Routing)")),
        "{:?}",
        h.state().messages
    );
    // switched off: the same route goes on from the target pad
    let (mut h, _dir) = harness("terminate_off");
    h.state_mut().board_defaults.routing.no_auto_terminate = true;
    tool(&mut h, egui::Key::W, (14.478, 15.24));
    click(&mut h, 14.478, 15.24);
    click(&mut h, 7.62, 22.86);
    assert!(
        h.state().route.as_ref().unwrap().start.is_some(),
        "off: routing goes on from the pad"
    );
}

/// Q-096 phase 7 (found by M1 step 11): a route that is ended with the cursor ON a pad of its net, beside the pad's
/// centre, ends at the centre – the hot spot the start click snaps to as well – and is finished there.
#[test]
fn a_route_ended_on_a_pad_of_its_net_ends_at_the_pad_centre() {
    let (mut h, _dir) = harness("padcentre");
    let centre = {
        let b = board(&h);
        let gnd = b.net_by_name("GND").map(|n| n.id);
        b.pads()
            .iter()
            .find(|p| p.component.is_none() && p.net == gnd)
            .map(|p| p.position)
            .expect("the free GND pad")
    };
    let tracks0 = board(&h).tracks().len();
    tool(&mut h, egui::Key::W, (14.478, 15.24));
    click(&mut h, 14.478, 15.24);
    // 0.3 mm right of and above the free GND pad's centre (7.62, 22.86) mm – still on the pad
    click(&mut h, 7.92, 23.16);
    let b = board(&h);
    assert!(b.tracks().len() > tracks0, "copper was placed");
    let ends: Vec<Point> = b.tracks().iter().skip(tracks0).map(|t| t.end).collect();
    assert_eq!(
        ends.last().copied(),
        Some(centre),
        "the route ends at the pad centre, not at the cursor: {ends:?}"
    );
    assert!(
        h.state().route.as_ref().unwrap().start.is_none(),
        "the route is finished on the pad"
    );
}

/// Q-096 phase 7 (found by M1 step 11): `*` while routing places a via and takes the route to the next copper layer –
/// that layer is the view's current layer from then on (the layer tab follows), so the next pick is made there.
#[test]
fn star_takes_the_current_layer_along_with_the_route() {
    let (mut h, _dir) = harness("starlayer");
    let cur = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().layers[DOC].current
    };
    let vias0 = board(&h).vias().len();
    tool(&mut h, egui::Key::W, (14.478, 15.24));
    assert_eq!(cur(&h), Some(tr_model::Layer::Copper(0)));
    click(&mut h, 14.478, 15.24);
    hover(&mut h, 14.478, 19.0);
    h.event(egui::Event::Text("*".into()));
    h.run();
    h.run();
    assert_eq!(board(&h).vias().len(), vias0 + 1, "a via was placed");
    assert_eq!(
        h.state().route.as_ref().unwrap().start.map(|s| s.1),
        Some(1),
        "the route goes on on the bottom layer"
    );
    assert_eq!(
        cur(&h),
        Some(tr_model::Layer::Copper(1)),
        "the current layer followed the route"
    );
}

/// Follow mode of a pair: Shift+F on a pair route in progress, a click on a SIG track picks it, a click places both
/// members along it at the rule clearance (one undo step); routing goes on from the members' ends.
#[test]
fn shift_f_follows_a_contour_with_a_pair() {
    let (mut h, _dir) = harness("pairfollow");
    let clean = drc(&mut h);
    add_run(&mut h, "SIG", &[(10.0, 11.5), (30.0, 11.5)], 0.254);
    h.run();
    let tracks0 = board(&h).tracks().len();
    hover(&mut h, 6.4, 8.2);
    h.state_mut().tool = Some(tr_ui::Tool::BoardPairRoute);
    h.run();
    click(&mut h, 6.4, 8.2);
    assert!(h.state().pair.as_ref().unwrap().start.is_some());
    hover(&mut h, 9.0, 8.0);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F);
    h.run();
    h.run();
    assert_eq!(
        h.state().pair.as_ref().unwrap().follow,
        Some(tr_ui::route::PairFollow::Armed)
    );
    click(&mut h, 20.0, 11.5);
    assert!(matches!(
        h.state().pair.as_ref().unwrap().follow,
        Some(tr_ui::route::PairFollow::On { .. })
    ));
    let d0 = depth(&h);
    hover(&mut h, 26.0, 10.0);
    {
        let ps = h.state().pair.as_ref().unwrap();
        assert!(
            ps.clean,
            "the pair fits along the track: {:?} {:?}",
            ps.follow, ps.preview
        );
    }
    click(&mut h, 26.0, 10.0);
    assert_eq!(depth(&h), d0 + 1, "both members in one undo step");
    let b = board(&h);
    assert!(b.tracks().len() > tracks0 + 2);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(ps.follow.is_none());
    let (ep, en, _, _) = ps.start.expect("routing goes on from the members' ends");
    assert!(ep.x > mm(20.0) && en.x > mm(20.0), "{ep:?} {en:?}");
    assert_eq!(drc(&mut h), clean, "no new violation");
}
