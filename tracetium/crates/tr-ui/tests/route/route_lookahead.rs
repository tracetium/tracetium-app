//! Q-042 step 3 (spec §4): look-ahead mode of Interactive Routing and Interactive Differential Pair Routing. Key `1`
//! toggles it (kept in the placement defaults, shown in the heads-up display); while it is on the last straight piece
//! of the previewed route is only shown – a click places the previewed copper up to the corner before it (one undo
//! step) and the route goes on from that corner; a route of one piece is placed whole; Backspace takes the last click
//! back. Synthetic sample project.
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-lookahead-{}-{:?}",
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
    h
}

fn press(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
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

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    press(h, at);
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

fn labels_with(h: &Harness<'static, TracetiumApp>, t: &str) -> usize {
    use egui_kittest::kittest::{By, Queryable};
    h.query_all(By::new().label_contains(t)).count()
}

fn len(a: Point, b: Point) -> f64 {
    ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
}

#[test]
fn look_ahead_places_all_but_the_last_piece_and_backspace_returns_it() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let b0 = board(&h);
    h.hover_at(at(570.0, 600.0));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    click(&mut h, at(570.0, 600.0));
    let start = h.state().route.as_ref().unwrap().start.unwrap();
    // off by default: nothing of the preview is a look-ahead piece
    assert!(!h.state().board_defaults.route_lookahead);
    h.hover_at(at(770.0, 900.0));
    h.run();
    h.run();
    let rs = h.state().route.as_ref().unwrap();
    assert!(
        rs.preview.len() >= 2,
        "a head with a corner: {:?}",
        rs.preview
    );
    assert!(rs.ahead.iter().all(|a| !a));
    assert_eq!(labels_with(&h, "Look-ahead on"), 0);
    // key 1: on – kept in the placement defaults, named in the heads-up display and the status bar
    h.key_press(egui::Key::Num1);
    h.run();
    h.run();
    assert!(h.state().board_defaults.route_lookahead);
    assert!(h.state().place_defaults().board.route_lookahead);
    assert!(labels_with(&h, "Look-ahead on") >= 1);
    // the routing panel in Properties shows the same switch; a click on it switches the mode off and on again
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Leave the last piece unplaced (1)").click();
        h.run();
        assert!(!h.state().board_defaults.route_lookahead);
        h.get_by_label("Leave the last piece unplaced (1)").click();
        h.run();
        assert!(h.state().board_defaults.route_lookahead);
        h.hover_at(at(770.0, 900.0));
        h.run();
        h.run();
    }
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("look-ahead on")),
        "{:?}",
        h.state().messages
    );
    let rs = h.state().route.as_ref().unwrap();
    let head = rs.preview.clone();
    let ahead = rs.ahead.clone();
    assert_eq!(ahead.len(), head.len());
    let n_placed = ahead.iter().filter(|a| !**a).count();
    assert!(
        n_placed >= 1 && n_placed < head.len(),
        "a placed part and a look-ahead piece: {ahead:?}"
    );
    // the look-ahead piece is the END of the head, one straight run
    assert!(ahead.windows(2).all(|w| !w[0] || w[1]), "{ahead:?}");
    let corner = head[n_placed - 1].1;
    assert_eq!(head[n_placed].0, corner);
    // a click places exactly the previewed part before the corner: ONE undo step, the head goes on from the corner
    let depth = undo_depth(&h);
    press(&mut h, at(770.0, 900.0));
    let b1 = board(&h);
    assert_eq!(
        b1.tracks().len(),
        b0.tracks().len() + n_placed,
        "{:?}",
        h.state().messages
    );
    assert_eq!(undo_depth(&h), depth + 1, "one undo step");
    let new: Vec<tr_model::Track> = b1
        .tracks()
        .iter()
        .skip(b0.tracks().len())
        .cloned()
        .collect();
    for (t, s) in new.iter().zip(&head) {
        assert!(
            len(t.start, s.0) < 200.0 && len(t.end, s.1) < 200.0,
            "placed {:?} → {:?}, previewed {:?} → {:?}",
            t.start,
            t.end,
            s.0,
            s.1
        );
    }
    let rs = h.state().route.as_ref().unwrap();
    let now = rs.start.unwrap();
    assert!(len(now.0, corner) < 200.0, "goes on from the corner");
    assert_eq!(
        now.0,
        new.last().unwrap().end,
        "exactly from the placed end"
    );
    assert_eq!(rs.placed.len(), 1);
    // the look-ahead piece is still only a preview: the head from the corner to the cursor
    h.run();
    let rs = h.state().route.as_ref().unwrap();
    assert!(!rs.preview.is_empty());
    let near_cursor = |p: Point| len(p, Point::new(mil(770.0), mil(900.0))) < mil(5.0) as f64;
    assert!(near_cursor(rs.preview.last().unwrap().1));
    // a head of ONE piece has no look-ahead piece: nothing hollow, and a click would place it whole
    assert!(
        rs.preview.len() > 1 || rs.ahead.iter().all(|a| !a),
        "{:?} {:?}",
        rs.preview,
        rs.ahead
    );
    // Backspace: the click is taken back (the editor's undo), the head starts where it started before
    h.key_press(egui::Key::Backspace);
    h.run();
    assert_eq!(
        board(&h).tracks().len(),
        b0.tracks().len(),
        "{:?}",
        h.state().messages
    );
    assert_eq!(undo_depth(&h), depth);
    let rs = h.state().route.as_ref().unwrap();
    assert_eq!(rs.start, Some(start));
    assert!(rs.placed.is_empty());
    assert_eq!(rs.routed, 0);
    // nothing left to take back: a second Backspace changes nothing
    h.key_press(egui::Key::Backspace);
    h.run();
    assert_eq!(board(&h).tracks().len(), b0.tracks().len());
    assert_eq!(h.state().route.as_ref().unwrap().start, Some(start));
    // key 1 again: off – the same click places everything up to the cursor
    h.key_press(egui::Key::Num1);
    h.run();
    h.run();
    assert!(!h.state().board_defaults.route_lookahead);
    assert_eq!(labels_with(&h, "Look-ahead on"), 0);
    let rs = h.state().route.as_ref().unwrap();
    assert!(rs.ahead.iter().all(|a| !a));
    let whole = rs.preview.len();
    assert_eq!(whole, head.len());
    press(&mut h, at(770.0, 900.0));
    assert_eq!(board(&h).tracks().len(), b0.tracks().len() + whole);
    let now = h.state().route.as_ref().unwrap().start.unwrap();
    assert!(near_cursor(now.0));
}

/// A head of one straight piece is placed whole in look-ahead mode (there is no corner to stop at).
#[test]
fn look_ahead_places_a_one_piece_head_whole() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    // a start on free board (no pad to snap to), the cursor straight below it on the same grid line
    let at = |x: f64, y: f64| view.to_screen(Point::new(mm(x), mm(y)));
    let n0 = board(&h).tracks().len();
    h.hover_at(at(16.0, 18.0));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    h.key_press(egui::Key::Num1);
    h.run();
    assert!(h.state().board_defaults.route_lookahead);
    click(&mut h, at(16.0, 18.0));
    let start = h.state().route.as_ref().unwrap().start.unwrap();
    h.hover_at(at(16.0, 21.0));
    h.run();
    h.run();
    let rs = h.state().route.as_ref().unwrap();
    assert_eq!(rs.preview.len(), 1, "{:?} from {start:?}", rs.preview);
    assert_eq!(rs.ahead, vec![false]);
    let end = rs.preview[0].1;
    press(&mut h, at(16.0, 21.0));
    assert_eq!(board(&h).tracks().len(), n0 + 1, "{:?}", h.state().messages);
    let now = h.state().route.as_ref().unwrap().start.unwrap();
    assert!(len(now.0, end) < 200.0);
}

/// The pair: with look-ahead on a click places both members up to the corner before the last leg – cut side by
/// side – and the pair goes on from there; Backspace takes it back.
#[test]
fn pair_look_ahead_places_the_legs_before_the_last_corner() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    let pad_p = b0.pads().iter().find(|p| p.name == "P1").unwrap().position;
    let pad_n = b0.pads().iter().find(|p| p.name == "N1").unwrap().position;
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Place").click();
        h.run();
        h.get_by_label("Interactive Differential Pair Routing")
            .click();
        h.run();
    }
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardPairRoute));
    click(&mut h, view.to_screen(pad_p));
    assert_eq!(
        h.state().pair.as_ref().unwrap().start.map(|s| (s.0, s.1)),
        Some((pad_p, pad_n)),
        "{:?}",
        h.state().messages
    );
    // along the pair, then up: a route with a corner
    let cursor = view.to_screen(Point::new(mm(30.0), mm(11.0)));
    h.hover_at(cursor);
    h.run();
    h.run_steps(5);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(
        !ps.preview.is_empty() && ps.clean,
        "{:?}",
        h.state().messages
    );
    assert!(ps.placed_part.is_none(), "look-ahead is off");
    let whole = ps.preview.clone();
    h.key_press(egui::Key::Num1);
    h.run();
    h.run();
    assert!(labels_with(&h, "Look-ahead on") >= 1);
    // paused by Tab, Properties shows the switch; Tab again continues
    h.key_press(egui::Key::Tab);
    h.run();
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Leave the last piece unplaced (1)");
    }
    h.key_press(egui::Key::Tab);
    h.run();
    h.hover_at(cursor);
    h.run();
    h.run_steps(5);
    let ps = h.state().pair.as_ref().unwrap();
    let part = ps
        .placed_part
        .clone()
        .expect("a route with a corner has a look-ahead leg");
    assert!(!part.is_empty(), "the members can be cut at the corner");
    let total = |v: &[(Point, Point, i64, u8)]| v.iter().map(|s| len(s.0, s.1)).sum::<f64>();
    assert!(
        total(&part) < total(&whole) - mm(1.0) as f64,
        "the last leg is not part of what a click places: {} of {}",
        total(&part),
        total(&whole)
    );
    let depth = undo_depth(&h);
    press(&mut h, cursor);
    let b1 = board(&h);
    let on = |b: &tr_model::Board, n| -> Vec<tr_model::Track> {
        b.tracks()
            .iter()
            .filter(|t| t.net == Some(n))
            .cloned()
            .collect()
    };
    let (tp, tn) = (on(&b1, dp.positive), on(&b1, dp.negative));
    assert!(!tp.is_empty() && !tn.is_empty(), "{:?}", h.state().messages);
    assert_eq!(
        b1.tracks().len() - b0.tracks().len(),
        part.len(),
        "exactly the previewed part"
    );
    assert_eq!(undo_depth(&h), depth + 1, "one undo step");
    let placed: f64 = tp.iter().chain(&tn).map(|t| len(t.start, t.end)).sum();
    assert!(
        (placed - total(&part)).abs() < 1000.0,
        "{placed} vs {}",
        total(&part)
    );
    // the pair goes on from the members' ends, which lie side by side one pitch apart
    let ps = h.state().pair.as_ref().unwrap();
    let (sp, sn, layer, id) = ps.start.expect("the route goes on");
    assert_eq!((layer, id), (0, dp.id));
    assert!(
        tp.iter().any(|t| t.end == sp),
        "the positive member ends at the new start"
    );
    assert!(
        tn.iter().any(|t| t.end == sn),
        "the negative member ends at the new start"
    );
    let style = tr_route::diffpair::PairStyle::from_rules(&b1, &dp, 0);
    assert!(
        (len(sp, sn) - style.pitch() as f64).abs() < 1000.0,
        "ends {} apart, pitch {}",
        len(sp, sn),
        style.pitch()
    );
    // Backspace: taken back, the pair starts at the pads again
    h.key_press(egui::Key::Backspace);
    h.run();
    assert_eq!(
        board(&h).tracks().len(),
        b0.tracks().len(),
        "{:?}",
        h.state().messages
    );
    assert_eq!(undo_depth(&h), depth);
    assert_eq!(
        h.state().pair.as_ref().unwrap().start.map(|s| (s.0, s.1)),
        Some((pad_p, pad_n))
    );
}
