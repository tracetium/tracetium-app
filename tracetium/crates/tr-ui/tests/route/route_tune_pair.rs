//! Q-042 step 6 (spec §6): Tools › Interactive Differential Pair Length Tuning and Interactive Pair Skew Tuning,
//! the pattern form and the target model (Manual / From Net / From Rules) of the three tuning commands.
//! Synthetic sample project; the pair is routed first with Place › Interactive Differential Pair Routing.
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-tune-pair-{}-{:?}",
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

fn menu(h: &mut Harness<'static, TracetiumApp>, top: &str, item: &str) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label(top).click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

fn hover(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run();
    h.run_steps(8);
}

/// Route the sample's pair DP from its pads to `to` (mm) and leave the tool. Returns the pair.
fn route_pair(h: &mut Harness<'static, TracetiumApp>, to: (f64, f64)) -> tr_model::DiffPair {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    let pad_p = b0.pads().iter().find(|p| p.name == "P1").unwrap().position;
    menu(h, "Place", "Interactive Differential Pair Routing");
    click(h, view.to_screen(pad_p));
    let end = view.to_screen(Point::new(mm(to.0), mm(to.1)));
    hover(h, end);
    assert!(
        h.state().pair.as_ref().is_some_and(|p| p.clean),
        "{:?}",
        h.state().messages
    );
    press(h, end);
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    let b1 = board(h);
    assert!(routed(&b1, dp.positive) > mm(5.0) as f64);
    assert!(routed(&b1, dp.negative) > mm(5.0) as f64);
    dp
}

fn routed(b: &tr_model::Board, n: tr_model::NetId) -> f64 {
    tr_route::model::routed_length(b, n)
}

/// The middle of the longest track of `net`, and the point `along` mm further towards the track's end.
fn on_longest(b: &tr_model::Board, net: tr_model::NetId, along: f64) -> (Point, Point) {
    let t = b
        .tracks()
        .iter()
        .filter(|t| t.net == Some(net))
        .max_by(|a, b| len(a.start, a.end).total_cmp(&len(b.start, b.end)))
        .unwrap();
    let l = len(t.start, t.end);
    let at = |d: f64| {
        Point::new(
            t.start.x + ((t.end.x - t.start.x) as f64 * d / l) as i64,
            t.start.y + ((t.end.y - t.start.y) as f64 * d / l) as i64,
        )
    };
    (at(l * 0.3), at(l * 0.3 + mm(along) as f64))
}

#[test]
fn pair_tuning_meanders_both_members_to_the_manual_target() {
    let mut h = harness();
    let dp = route_pair(&mut h, (25.4, 7.3));
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b1 = board(&h);
    let (p0, n0) = (routed(&b1, dp.positive), routed(&b1, dp.negative));
    let mean0 = (p0 + n0) / 2.0;
    menu(
        &mut h,
        "Tools",
        "Interactive Differential Pair Length Tuning",
    );
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardPairTune));
    let (grab, end) = on_longest(&b1, dp.positive, 9.0);
    click(&mut h, view.to_screen(grab));
    let ts = h.state().tune.as_ref().unwrap();
    assert_eq!(ts.kind, tr_ui::TuneKind::Pair);
    assert!(ts.start.is_some(), "{}", ts.status);
    // proposed manual target: the mean member length + 2 mm, rounded up
    assert_eq!(
        ts.target_mm,
        (tr_model::units::to_mm(mean0 as i64) + 2.0).ceil()
    );
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Target length (mm)");
    }
    // a typed target: 3 mm more than now
    let target_mm = (tr_model::units::to_mm(mean0 as i64) + 3.0).round();
    {
        let ts = h.state_mut().tune.as_mut().unwrap();
        ts.target_mm = target_mm;
        ts.manual_set = true;
    }
    hover(&mut h, view.to_screen(end));
    h.run_steps(20);
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.status.contains("meanders"), "{}", ts.status);
    assert!(ts.status.contains("target reached"), "{}", ts.status);
    assert!(!ts.preview.is_empty());
    let n = ts.numbers.clone().expect("numbers of the preview");
    let (tp, tn) = n.members.expect("both members");
    assert!((n.now - mean0).abs() < 1.0);
    assert!((n.target - mm(target_mm) as f64).abs() < 1.0);
    assert!(
        ((tp + tn) / 2.0 - n.target).abs() <= n.tolerance + 1.0,
        "{n:?}"
    );
    assert!(labels_with(&h, "Members P ") >= 1, "heads-up display");
    assert!(labels_with(&h, "Gauge [") >= 1);
    assert!(labels_with(&h, "Accordion · max amplitude") >= 1);
    // a click places the pattern on BOTH members as one undo step
    let depth = undo_depth(&h);
    press(&mut h, view.to_screen(end));
    let b2 = board(&h);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    let (p1, n1) = (routed(&b2, dp.positive), routed(&b2, dp.negative));
    let tol = mm(0.01) as f64;
    assert!(
        ((p1 + n1) / 2.0 - mm(target_mm) as f64).abs() <= tol,
        "mean {} vs target {}",
        (p1 + n1) / 2.0,
        mm(target_mm)
    );
    assert!(
        ((p1 - n1) - (p0 - n0)).abs() <= tol,
        "both members grew by the same length: skew {} → {}",
        p0 - n0,
        p1 - n1
    );
    assert!(p1 > p0 + mm(2.5) as f64 && n1 > n0 + mm(2.5) as f64);
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Interactive Differential Pair Length Tuning: Pair")));
    // the manual target is remembered, the tool stays for the next pair
    assert_eq!(h.state().board_defaults.tune.recent_mm, vec![target_mm]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardPairTune));
    assert!(h.state().tune.as_ref().unwrap().start.is_none());
    // undo: both members are as before
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let b3 = board(&h);
    assert!((routed(&b3, dp.positive) - p0).abs() < 1.0);
    assert!((routed(&b3, dp.negative) - n0).abs() < 1.0);
}

#[test]
fn skew_tuning_puts_the_bumps_on_the_shorter_member() {
    let mut h = harness();
    // a route with a corner: the outside member is longer
    let dp = route_pair(&mut h, (30.0, 11.0));
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b1 = board(&h);
    let (p0, n0) = (routed(&b1, dp.positive), routed(&b1, dp.negative));
    let skew0 = (p0 - n0).abs();
    let tolerance = h.state().board_defaults.tune.skew_tolerance as f64;
    assert!(
        skew0 > 4.0 * tolerance,
        "the route has skew to tune: {skew0}"
    );
    let (short, long) = if p0 < n0 {
        (dp.positive, dp.negative)
    } else {
        (dp.negative, dp.positive)
    };
    menu(&mut h, "Tools", "Interactive Pair Skew Tuning");
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardSkewTune));
    // click the LONGER member: the tool takes the shorter one beside it
    let (grab, _) = on_longest(&b1, long, 6.0);
    let (_, end) = on_longest(&b1, short, 8.0);
    click(&mut h, view.to_screen(grab));
    let ts = h.state().tune.as_ref().unwrap();
    assert_eq!(ts.kind, tr_ui::TuneKind::Skew);
    let (item, _, _) = ts.start.unwrap_or_else(|| panic!("{}", ts.status));
    let picked = b1
        .tracks()
        .iter()
        .find(|t| tr_model::ObjectId::from(t.id).0 == item)
        .unwrap();
    assert_eq!(
        picked.net,
        Some(short),
        "the bumps go onto the shorter member"
    );
    hover(&mut h, view.to_screen(end));
    h.run_steps(20);
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.status.contains("skew"), "{}", ts.status);
    assert!(ts.status.contains("within the tolerance"), "{}", ts.status);
    assert!(!ts.preview.is_empty());
    assert!(labels_with(&h, "Shorter member ") >= 1, "heads-up display");
    let depth = undo_depth(&h);
    press(&mut h, view.to_screen(end));
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    let b2 = board(&h);
    let (p1, n1) = (routed(&b2, dp.positive), routed(&b2, dp.negative));
    assert!(
        (p1 - n1).abs() <= tolerance,
        "skew {} → {} (tolerance {tolerance})",
        skew0,
        (p1 - n1).abs()
    );
    // only the shorter member changed
    let (l0, l1) = if long == dp.positive {
        (p0, p1)
    } else {
        (n0, n1)
    };
    assert!((l1 - l0).abs() < 1.0, "the longer member is untouched");
    // again on the tuned pair: nothing to do, the status says so
    let (grab, _) = on_longest(&b2, long, 6.0);
    click(&mut h, view.to_screen(grab));
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.start.is_none());
    assert!(ts.status.contains("within the tolerance"), "{}", ts.status);
}

/// KB-0312: a pair with one routed member – the message names the pair and the missing net. A net outside a pair is
/// refused in words too.
#[test]
fn pair_tuning_says_which_member_is_missing() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(&h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    // one member only: a track of the positive net far from any partner copper
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
        lb.ed.add_tracks(
            &[(
                tr_model::Layer::Copper(0),
                Point::new(mil(1050.0), mil(1100.0)),
                Point::new(mil(1500.0), mil(1100.0)),
                mm(0.254),
                Some(dp.positive),
            )],
            "Place Track",
        );
    }
    h.run();
    menu(
        &mut h,
        "Tools",
        "Interactive Differential Pair Length Tuning",
    );
    click(&mut h, view.to_screen(Point::new(mil(1200.0), mil(1100.0))));
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.start.is_none());
    let partner = b0.net_name(Some(dp.negative)).unwrap();
    assert!(
        ts.status.contains(&format!("pair {}", dp.name)) && ts.status.contains(partner),
        "{}",
        ts.status
    );
    // the GND track of the sample is not in a pair
    click(&mut h, view.to_screen(Point::new(mil(680.0), mil(600.0))));
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.start.is_none());
    assert!(
        ts.status.contains("not part of a differential pair"),
        "{}",
        ts.status
    );
}

/// Space gives a pair round bends: both members run through one serpentine, their arcs share the centres, and the gap
/// stays what it was. The placed arcs have the length of the preview.
#[test]
fn space_gives_a_pair_one_round_pattern() {
    let mut h = harness();
    let dp = route_pair(&mut h, (25.4, 7.3));
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b1 = board(&h);
    menu(
        &mut h,
        "Tools",
        "Interactive Differential Pair Length Tuning",
    );
    let (grab, end) = on_longest(&b1, dp.positive, 9.0);
    click(&mut h, view.to_screen(grab));
    let target_mm = h.state().tune.as_ref().unwrap().target_mm;
    h.key_press(egui::Key::Space);
    h.run();
    assert!(h.state().board_defaults.tune.arcs);
    let said = "Interactive Differential Pair Length Tuning: corners arcs";
    assert!(h.state().messages.iter().any(|m| m.contains(said)));
    hover(&mut h, view.to_screen(end));
    h.run_steps(20);
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.status.contains("target reached"), "{}", ts.status);
    press(&mut h, view.to_screen(end));
    let b2 = board(&h);
    let arcs = |net| -> Vec<tr_model::Arc> {
        let all = b2.arcs().iter().filter(|a| a.net == Some(net));
        all.cloned().collect()
    };
    let (p, n) = (arcs(dp.positive), arcs(dp.negative));
    assert!(
        p.len() >= 4 && p.len() == n.len(),
        "{} {}",
        p.len(),
        n.len()
    );
    let grid = mm(0.001) as f64;
    for a in &p {
        let partner = n.iter().find(|b| len(a.center, b.center) <= grid);
        let b = partner.expect("an arc of the other member around the same centre");
        let pitch = (a.radius - b.radius).abs() as f64;
        assert!((pitch - mm(0.508) as f64).abs() <= 2.0 * grid, "{pitch}");
    }
    let (lp, ln) = (routed(&b2, dp.positive), routed(&b2, dp.negative));
    let tol = mm(0.01) as f64;
    assert!(
        ((lp + ln) / 2.0 - mm(target_mm) as f64).abs() <= tol,
        "{lp} {ln}"
    );
    assert!((lp - ln).abs() <= tol, "{lp} {ln}");
}

/// Where the round pattern does not fit (its bends are higher than the allowed amplitude), separate arcs would leave the
/// members 0.13 mm apart: the pair gets mitered corners, which add the same length to both, and the status says so.
#[test]
fn a_pair_without_room_for_arcs_gets_equal_members() {
    let mut h = harness();
    let dp = route_pair(&mut h, (25.4, 7.3));
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b1 = board(&h);
    let name = "Interactive Differential Pair Length Tuning";
    menu(&mut h, "Tools", name);
    let (grab, end) = on_longest(&b1, dp.positive, 9.0);
    click(&mut h, view.to_screen(grab));
    h.state_mut().board_defaults.tune.arcs = true;
    h.state_mut().board_defaults.tune.max_amplitude = Some(mm(1.05));
    {
        let ts = h.state_mut().tune.as_mut().unwrap();
        ts.target_mm = 23.5;
        ts.manual_set = true;
    }
    hover(&mut h, view.to_screen(end));
    h.run_steps(20);
    let ts = h.state().tune.as_ref().unwrap();
    let said = "target reached – corners mitered, no room for arcs";
    assert!(ts.status.ends_with(said), "{}", ts.status);
    let (tp, tn) = ts.numbers.clone().unwrap().members.unwrap();
    press(&mut h, view.to_screen(end));
    let b2 = board(&h);
    let (lp, ln) = (routed(&b2, dp.positive), routed(&b2, dp.negative));
    let tol = mm(0.01) as f64;
    for l in [tp, tn, lp, ln] {
        assert!((l - mm(23.5) as f64).abs() <= tol, "{tp} {tn} {lp} {ln}");
    }
    let messages = &h.state().messages;
    assert!(messages.iter().any(|m| m.ends_with(said)), "{messages:?}");
}
