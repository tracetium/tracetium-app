//! Q-042 step 6 (spec §6): the target model of the tuning commands – Manual (with the last values used), From Net,
//! From Rules (Length rule window, Matched Lengths group, both together; never an invented target) – and the pattern
//! form with its keys. Tools › Interactive Length Tuning on the sample's SIG track. Synthetic sample project.
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-tune-target-{}-{:?}",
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

use tr_model::rules::{RuleKind, Scope};
use tr_ui::{TargetMode, TunePattern};

fn routed(b: &tr_model::Board, n: tr_model::NetId) -> f64 {
    tr_route::model::routed_length(b, n)
}

fn net(b: &tr_model::Board, name: &str) -> tr_model::NetId {
    b.net_by_name(name).unwrap().id
}

fn edit(h: &mut Harness<'static, TracetiumApp>, f: impl FnOnce(&mut tr_model::BoardBuilder)) {
    let p = h.state_mut().project.as_mut().unwrap();
    let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
    lb.ed.edit_with("Test Setup", f);
    h.run();
}

fn start_tool(h: &mut Harness<'static, TracetiumApp>) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Interactive Length Tuning").click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardTune));
}

fn hover(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run();
    h.run_steps(20);
}

/// The sample's SIG track runs along y = 600 mil; grab at 680, sweep to 980.
fn grab_and_end(h: &Harness<'static, TracetiumApp>) -> (egui::Pos2, egui::Pos2) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    (
        view.to_screen(Point::new(mil(680.0), mil(600.0))),
        view.to_screen(Point::new(mil(980.0), mil(600.0))),
    )
}

#[test]
fn target_from_rules_is_the_tightest_window_and_never_invented() {
    let mut h = harness();
    let b0 = board(&h);
    let sig = net(&b0, "SIG");
    let len0 = routed(&b0, sig);
    // no length rule on the sample board: no target, said in words
    let e = tr_ui::route::target_from_rules(&b0, &[sig]).unwrap_err();
    assert!(e.contains("no readable length rules for SIG"), "{e}");
    h.state_mut().board_defaults.tune.target = TargetMode::FromRules;
    start_tool(&mut h);
    let (grab, end) = grab_and_end(&h);
    click(&mut h, grab);
    assert!(h.state().tune.as_ref().unwrap().start.is_some());
    hover(&mut h, end);
    let ts = h.state().tune.as_ref().unwrap();
    assert!(
        ts.status
            .contains("Target From Rules: this board has no readable length rules"),
        "{}",
        ts.status
    );
    assert!(ts.preview.is_empty() && ts.numbers.is_none());
    let depth = undo_depth(&h);
    press(&mut h, end);
    assert_eq!(undo_depth(&h), depth, "nothing is placed without a target");
    assert!((routed(&board(&h), sig) - len0).abs() < 1.0);
    h.key_press(egui::Key::Escape);
    h.run();

    // a Length rule: the window is the rule's, the tuner aims at its middle
    edit(&mut h, |b| {
        b.add_rule(
            "Length_SIG",
            1,
            Scope::Net("SIG".into()),
            Scope::All,
            RuleKind::Length {
                min: mm(13.0),
                max: mm(15.0),
            },
        );
    });
    let b1 = board(&h);
    let r = tr_ui::route::target_from_rules(&b1, &[sig]).unwrap();
    assert_eq!((r.lo, r.hi), (mm(13.0) as f64, mm(15.0) as f64));
    assert_eq!(r.aim(), mm(14.0) as f64);
    assert!(
        r.what.contains("Length 13.000 mm … 15.000 mm"),
        "{}",
        r.what
    );
    click(&mut h, grab);
    hover(&mut h, end);
    let ts = h.state().tune.as_ref().unwrap();
    let n = ts
        .numbers
        .clone()
        .unwrap_or_else(|| panic!("{}", ts.status));
    assert_eq!(n.target, mm(14.0) as f64);
    assert_eq!(n.window, Some((mm(13.0) as f64, mm(15.0) as f64)));
    assert!((n.now - len0).abs() < 1.0);
    assert!(ts.status.contains("target reached"), "{}", ts.status);
    assert!(labels_with(&h, "Rules allow 13.000 mm … 15.000 mm – inside") >= 1);
    assert!(
        labels_with(
            &h,
            "Length 9.398 mm → 14.000 mm · target 14.000 mm · tolerance ± 0.005 mm"
        ) >= 1
    );
    // paused, Properties names the window and the rule
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(labels_with(&h, "Allowed 13.000 mm … 15.000 mm") >= 1);
    assert!(labels_with(&h, "Length 13.000 mm … 15.000 mm") >= 1);
    h.key_press(egui::Key::Tab);
    h.run();
    hover(&mut h, end);
    press(&mut h, end);
    let b2 = board(&h);
    let len2 = routed(&b2, sig);
    assert!(
        (len2 - mm(14.0) as f64).abs() <= mm(0.01) as f64,
        "tuned to {len2}"
    );
    // From Rules targets are not "manual targets used"
    assert!(h.state().board_defaults.tune.recent_mm.is_empty());

    // a Matched Lengths rule over all nets joins in: [longest − tolerance, longest] ∩ [13, 15]
    edit(&mut h, |b| {
        b.add_rule(
            "Match_All",
            1,
            Scope::All,
            Scope::All,
            RuleKind::MatchedLengths { tolerance: mm(0.5) },
        );
    });
    let b3 = board(&h);
    let longest = b3
        .nets()
        .iter()
        .map(|n| routed(&b3, n.id))
        .fold(0.0f64, f64::max);
    assert!(
        (longest - len2).abs() < 1.0,
        "SIG is the longest routed net"
    );
    let r = tr_ui::route::target_from_rules(&b3, &[sig]).unwrap();
    assert_eq!(r.lo, (longest - mm(0.5) as f64).max(mm(13.0) as f64));
    assert_eq!(r.hi, longest.min(mm(15.0) as f64));
    assert!(r.what.contains("Matched Lengths Match_All"), "{}", r.what);
    // rules that leave no window are a refusal, not a guess: GND routed to 27.4 mm is now the group's longest net,
    // so the group asks SIG for 26.9 … 27.4 mm while its Length rule allows 13 … 15 mm
    let gnd = net(&b3, "GND");
    edit(&mut h, |b| {
        for y in [1100.0, 1150.0] {
            b.add_track(
                tr_model::Layer::Copper(0),
                Point::new(mil(1000.0), mil(y)),
                Point::new(mil(1540.0), mil(y)),
                mm(0.254),
                Some(gnd),
            );
        }
    });
    let b4 = board(&h);
    let e = tr_ui::route::target_from_rules(&b4, &[sig]).unwrap_err();
    assert!(e.contains("contradict"), "{e}");
    assert!(
        e.contains("Matched Lengths Match_All") && e.contains("Length 13.000 mm"),
        "{e}"
    );
}

#[test]
fn target_from_net_takes_the_clicked_nets_routed_length() {
    let mut h = harness();
    let b0 = board(&h);
    let (sig, gnd) = (net(&b0, "SIG"), net(&b0, "GND"));
    // a routed GND track of 540 mil = 13.716 mm in the free corner of the sample board
    edit(&mut h, |b| {
        b.add_track(
            tr_model::Layer::Copper(0),
            Point::new(mil(1000.0), mil(1150.0)),
            Point::new(mil(1540.0), mil(1150.0)),
            mm(0.254),
            Some(gnd),
        );
    });
    let want = routed(&board(&h), gnd);
    assert!((want - mil(540.0) as f64).abs() < 1.0);
    h.state_mut().board_defaults.tune.target = TargetMode::FromNet;
    start_tool(&mut h);
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let (grab, end) = grab_and_end(&h);
    // the first click names the target net – nothing is picked for tuning yet
    click(&mut h, view.to_screen(Point::new(mil(1200.0), mil(1150.0))));
    let ts = h.state().tune.as_ref().unwrap();
    assert_eq!(ts.from_net, Some(gnd));
    assert!(ts.start.is_none());
    assert!(
        ts.status
            .contains("Target = signal length of GND (13.716 mm)"),
        "{}",
        ts.status
    );
    // the second click picks the track to tune
    click(&mut h, grab);
    assert!(h.state().tune.as_ref().unwrap().start.is_some());
    hover(&mut h, end);
    let ts = h.state().tune.as_ref().unwrap();
    let n = ts
        .numbers
        .clone()
        .unwrap_or_else(|| panic!("{}", ts.status));
    assert!((n.target - want).abs() < 1.0);
    assert!(ts.status.contains("target reached"), "{}", ts.status);
    press(&mut h, end);
    let got = routed(&board(&h), sig);
    assert!((got - want).abs() <= mm(0.01) as f64, "{got} vs {want}");
    // paused: Properties names the net; "Pick another net" forgets it
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(labels_with(&h, "Target net GND – signal length 13.716 mm") >= 1);
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Pick another net").click();
    }
    h.run();
    assert_eq!(h.state().tune.as_ref().unwrap().from_net, None);
    h.key_press(egui::Key::Tab);
    h.run();
    // Esc steps back: target net (when one is named) → leave
    click(&mut h, view.to_screen(Point::new(mil(1200.0), mil(1150.0))));
    assert_eq!(h.state().tune.as_ref().unwrap().from_net, Some(gnd));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardTune));
    assert_eq!(h.state().tune.as_ref().unwrap().from_net, None);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
}

#[test]
fn pattern_keys_and_form_change_the_meanders() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    let b0 = board(&h);
    let sig = net(&b0, "SIG");
    start_tool(&mut h);
    let (grab, end) = grab_and_end(&h);
    click(&mut h, grab);
    hover(&mut h, end);
    let ts = h.state().tune.as_ref().unwrap();
    assert_eq!(
        ts.target_mm, 12.0,
        "proposed: length now + 2 mm, rounded up"
    );
    let ms0 = ts.settings.expect("settings in use");
    assert!(!ms0.arcs);
    assert_eq!(ms0.max_amplitude, 4 * ms0.spacing);
    assert!(labels_with(&h, "Gauge [") >= 1);
    // . = amplitude +10 %, 4 = space +10 %, 2 = miter +5, Space = arc corners; 3 does not switch to the 3D view
    h.key_press(egui::Key::Period);
    h.run();
    h.key_press(egui::Key::Num4);
    h.run();
    h.key_press(egui::Key::Num3);
    h.run();
    h.key_press(egui::Key::Num4);
    h.run();
    h.key_press(egui::Key::Num2);
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::G);
    h.run();
    hover(&mut h, end);
    let prefs = h.state().board_defaults.tune.clone();
    let um = mm(0.001) as f64;
    assert!(
        (prefs.max_amplitude.unwrap() as f64 - 1.1 * ms0.max_amplitude as f64).abs() <= um,
        "{prefs:?}"
    );
    // 4, 3, 4: +10 %, back down – never under the smallest space (width + clearance) –, +10 % again
    let space = prefs.space.unwrap() as f64;
    assert!(
        (space - 1.1 * ms0.spacing as f64).abs() <= um,
        "{space} from {}",
        ms0.spacing
    );
    assert_eq!(prefs.miter_pct, 38);
    assert!(prefs.arcs && !prefs.gauge);
    assert!(
        !h.state()
            .project
            .as_ref()
            .unwrap()
            .view3d
            .get(DOC)
            .is_some_and(|v| v.on),
        "key 3 belongs to the pattern while tuning"
    );
    let ts = h.state().tune.as_ref().unwrap();
    let ms1 = ts.settings.unwrap();
    assert!(ms1.arcs && ms1.spacing > ms0.spacing && ms1.max_amplitude > ms0.max_amplitude);
    assert_eq!(ms1.chamfer, ms1.spacing * 38 / 100);
    assert!(ts.status.contains("meanders"), "{}", ts.status);
    assert_eq!(labels_with(&h, "Gauge ["), 0, "Shift+G hid the gauge");
    assert!(labels_with(&h, "· arcs 38 %") >= 1);
    // Shift+F1 lists the pattern keys
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F1);
    h.run();
    h.run();
    assert!(labels_with(&h, "Largest bump height +10 %") >= 1);
    assert!(labels_with(&h, "Corners of the bumps: mitered ↔ arcs") >= 1);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F1);
    h.run();
    // paused: the form; Trombone chosen there
    h.key_press(egui::Key::Tab);
    h.run();
    for t in [
        "PATTERN",
        "TARGET",
        "Max Amplitude",
        "Space",
        "Miter",
        "Target Length",
    ] {
        assert!(labels_with(&h, t) >= 1, "{t}");
    }
    h.get_by_label("Arc corners (Space)");
    h.get_by_label("From Rules");
    h.get_by_label("Trombone").click();
    h.run();
    assert_eq!(h.state().board_defaults.tune.pattern, TunePattern::Trombone);
    h.get_by_label("Accordion").click();
    h.run();
    h.key_press(egui::Key::Tab);
    h.run();
    hover(&mut h, end);
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.status.contains("target reached"), "{}", ts.status);
    // the click places bumps with ARC corners; the manual target is remembered
    let arcs0 = board(&h).arcs().len();
    press(&mut h, end);
    let b1 = board(&h);
    assert!(b1.arcs().len() > arcs0, "{:?}", h.state().messages);
    assert!(
        (routed(&b1, sig) - mm(12.0) as f64).abs() <= mm(0.01) as f64,
        "{}",
        routed(&b1, sig)
    );
    assert_eq!(h.state().board_defaults.tune.recent_mm, vec![12.0]);
    // KB-0284: a placed pattern is plain copper (free tracks and arcs of the net, in no union) – move, align and
    // delete work on it like on any other track
    assert!(b1
        .tracks()
        .iter()
        .filter(|t| t.net == Some(sig))
        .all(|t| t.union_index == 0 && t.component.is_none()));
    assert!(b1
        .arcs()
        .iter()
        .filter(|a| a.net == Some(sig))
        .all(|a| a.union_index == 0 && a.component.is_none()));
    // the next pick does not propose a new target once one was typed or chosen; "Last used" offers it
    h.key_press(egui::Key::Tab);
    h.run();
    h.get_by_label("12 mm").click();
    h.run();
    assert!(h.state().tune.as_ref().unwrap().manual_set);
    h.key_press(egui::Key::Tab);
    h.run();
}

/// The switch beside the target: with it off the pattern fills the way to the cursor and passes the target, the gauge
/// says by how much; a pair has no such switch.
#[test]
fn the_clip_switch_lets_the_pattern_pass_the_target() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    let sig = net(&board(&h), "SIG");
    start_tool(&mut h);
    let (grab, end) = grab_and_end(&h);
    click(&mut h, grab);
    hover(&mut h, end);
    assert!(h.state().board_defaults.tune.clip, "clipped by default");
    assert!(labels_with(&h, "% · on target") >= 1);
    h.get_by_label("Clip to Target").click();
    h.run();
    assert!(!h.state().board_defaults.tune.clip);
    hover(&mut h, end);
    let ts = h.state().tune.as_ref().unwrap();
    let n = ts.numbers.clone().unwrap();
    assert!(n.tuned > n.target + mm(5.0) as f64, "{n:?}");
    assert!(ts.status.ends_with(" over the target"), "{}", ts.status);
    let over = format!(
        "{:.3} mm over",
        tr_model::units::to_mm((n.tuned - n.target) as i64)
    );
    let gauge = tr_ui::route::hud::gauge(&n);
    assert!(gauge.starts_with("Gauge [====================]") && gauge.ends_with(&over));
    press(&mut h, end);
    assert!((routed(&board(&h), sig) - n.tuned).abs() <= mm(0.01) as f64);
    h.state_mut().tool = Some(tr_ui::Tool::BoardPairTune);
    h.run();
    assert_eq!(labels_with(&h, "Clip to Target"), 0);
}
