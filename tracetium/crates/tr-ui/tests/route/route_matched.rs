//! Q-042 step 7 (spec §6): Tools › Matched Lengths… – the groups of the Matched Lengths rules with their nets, the
//! longest net, the distance of every net to the length its rules allow and a status; a net's Tune button (or a
//! double-click) shows the net and starts Interactive Length Tuning with the target From Rules. A board without a
//! readable rule says so. Synthetic sample project; the rules are added in the model (their file keys are UNVERIFIED).
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-matched-{}-{:?}",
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

fn labels_with(h: &Harness<'static, TracetiumApp>, t: &str) -> usize {
    use egui_kittest::kittest::{By, Queryable};
    h.query_all(By::new().label_contains(t)).count()
}

use tr_model::rules::{RuleKind, Scope};
use tr_ui::route::{matched_groups, MatchState};

fn routed(b: &tr_model::Board, n: tr_model::NetId) -> f64 {
    tr_route::model::routed_length(b, n)
}

fn edit(h: &mut Harness<'static, TracetiumApp>, f: impl FnOnce(&mut tr_model::BoardBuilder)) {
    let p = h.state_mut().project.as_mut().unwrap();
    let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
    lb.ed.edit_with("Test Setup", f);
    h.run();
}

fn open_window(h: &mut Harness<'static, TracetiumApp>) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Matched Lengths…").click();
    h.run();
    h.run();
}

#[test]
fn a_board_without_matched_rules_says_so() {
    let mut h = harness();
    assert!(matched_groups(&board(&h)).is_empty());
    open_window(&mut h);
    assert!(h.state().matched.is_some());
    assert!(labels_with(&h, "Matched Lengths – Demo.PcbDoc") >= 1);
    assert!(labels_with(&h, "This board has no readable length rules") >= 1);
    assert_eq!(labels_with(&h, "Tune "), 0, "no net is offered for tuning");
}

#[test]
fn the_window_lists_the_group_and_starts_tuning_from_the_rules() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    let b0 = board(&h);
    let sig = b0.net_by_name("SIG").unwrap().id;
    let gnd = b0.net_by_name("GND").unwrap().id;
    // GND gets a 13.716 mm track; SIG has the sample's 9.398 mm; one Matched Lengths rule over the class of both
    edit(&mut h, |b| {
        b.add_track(
            tr_model::Layer::Copper(0),
            Point::new(mil(1000.0), mil(1150.0)),
            Point::new(mil(1540.0), mil(1150.0)),
            mm(0.254),
            Some(gnd),
        );
        b.add_net_class("BUS", vec![sig, gnd]);
        b.add_rule(
            "Match_BUS",
            1,
            Scope::NetClass("BUS".into()),
            Scope::All,
            RuleKind::MatchedLengths { tolerance: mm(0.5) },
        );
    });
    let b1 = board(&h);
    let (ls, lg) = (routed(&b1, sig), routed(&b1, gnd));
    let groups = matched_groups(&b1);
    assert_eq!(groups.len(), 1);
    let g = &groups[0];
    assert_eq!((g.rule.as_str(), g.tolerance), ("Match_BUS", mm(0.5)));
    assert_eq!(g.longest, lg);
    assert_eq!(
        g.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["GND", "SIG"],
        "the nets of the rule, by name"
    );
    let (rg, rs) = (&g.rows[0], &g.rows[1]);
    assert!(rg.longest && !rs.longest);
    assert_eq!((rg.state, rg.delta), (MatchState::Pass, 0.0));
    assert_eq!(rs.state, MatchState::Short);
    let lo = lg - mm(0.5) as f64;
    assert_eq!(rs.window, Some((lo, lg)));
    assert!((rs.delta - (ls - lo)).abs() < 1.0 && rs.delta < 0.0);

    open_window(&mut h);
    assert!(labels_with(&h, "Match_BUS · tolerance 0.500 mm · longest 13.716 mm") >= 1);
    assert!(labels_with(&h, "GND (longest)") >= 1);
    assert!(
        labels_with(&h, "13.216 mm … 13.716 mm") >= 1,
        "the allowed window"
    );
    assert!(labels_with(&h, "−3.818 mm") >= 1, "SIG is 3.818 mm short");
    assert!(labels_with(&h, "short") >= 1 && labels_with(&h, "pass") >= 1);

    // Tune SIG: the net is selected, Interactive Length Tuning runs with the target From Rules
    h.get_by_label("Tune SIG").click();
    h.run();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardTune));
    assert_eq!(
        h.state().board_defaults.tune.target,
        tr_ui::TargetMode::FromRules
    );
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("target From Rules – click a track of SIG")));
    // the view was zoomed onto the net: take the view as it is now
    h.run_steps(5);
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let grab = view.to_screen(Point::new(mil(680.0), mil(600.0)));
    let end = view.to_screen(Point::new(mil(980.0), mil(600.0)));
    click(&mut h, grab);
    let ts = h.state().tune.as_ref().unwrap();
    assert!(ts.start.is_some(), "{}", ts.status);
    h.hover_at(end);
    h.run();
    h.run_steps(20);
    let ts = h.state().tune.as_ref().unwrap();
    let n = ts
        .numbers
        .clone()
        .unwrap_or_else(|| panic!("{}", ts.status));
    assert_eq!(n.window, Some((lo, lg)));
    assert_eq!(n.target, (lo + lg) / 2.0, "the middle of the window");
    assert!(ts.status.contains("target reached"), "{}", ts.status);
    press(&mut h, end);
    let b2 = board(&h);
    let ls2 = routed(&b2, sig);
    assert!(
        ls2 >= lo && ls2 <= lg,
        "SIG {ls2} inside {lo} … {lg} after tuning"
    );
    // the window follows the board: SIG passes now
    h.run();
    h.run();
    let w = h
        .state()
        .matched
        .as_ref()
        .expect("the window is still open");
    let row = w.groups[0].rows.iter().find(|r| r.name == "SIG").unwrap();
    assert_eq!((row.state, row.delta), (MatchState::Pass, 0.0));
    assert!((row.length - ls2).abs() < 1.0);
    assert_eq!(labels_with(&h, "short"), 0);

    // a Length rule that the longest net breaks: long (re-route, tuning cannot shorten)
    edit(&mut h, |b| {
        b.add_rule(
            "Length_GND",
            1,
            Scope::Net("GND".into()),
            Scope::All,
            RuleKind::Length {
                min: mm(5.0),
                max: mm(13.5),
            },
        );
    });
    let g = matched_groups(&board(&h));
    let rg = g[0].rows.iter().find(|r| r.name == "GND").unwrap();
    assert_eq!(rg.state, MatchState::Long);
    assert!((rg.delta - (lg - mm(13.5) as f64)).abs() < 1.0);
    h.run();
    h.run();
    assert!(labels_with(&h, "long") >= 1);
}
