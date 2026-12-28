//! Q-051 spec §6: Tools › Equalize Net Lengths… and Tools › Automatic Length Tuning…. A board without length rules
//! says so (nothing is invented); with a Matched Lengths rule over SIG and GND the short net gets a pattern until it
//! is inside the window – one undo step, the window shows the result, Messages has the summary, the report page is
//! written. Automatic Length Tuning works on the nets of the selection: to a typed length and to the longest net.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_model::rules::{RuleKind, Scope};
use tr_model::units::{from_refeda, mil, mm, to_refeda, Point};
use tr_route::autotune::NetState;
use tr_ui::route::{AutoMode, AutoTarget};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir =
        std::env::temp_dir().join(format!("tr-ui-route-autotune-{tag}-{}", std::process::id()));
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

fn edit(h: &mut Harness<'static, TracetiumApp>, f: impl FnOnce(&mut tr_model::BoardBuilder)) {
    let p = h.state_mut().project.as_mut().unwrap();
    let lb = p.boards.get_mut(DOC).unwrap().as_mut().unwrap();
    lb.ed.edit_with("Test Setup", f);
    h.run();
}

fn labels_with(h: &Harness<'static, TracetiumApp>, t: &str) -> usize {
    h.query_all(By::new().label_contains(t)).count()
}

fn routed(b: &tr_model::Board, n: tr_model::NetId) -> f64 {
    tr_route::model::routed_length(b, n)
}

fn drc(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut().design_rule_check(DOC);
    h.state().messages[0]
        .split(" (")
        .next()
        .unwrap()
        .to_string()
}

fn menu(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
    h.run();
}

#[test]
fn equalize_on_a_board_without_length_rules_says_so_and_changes_nothing() {
    let (mut h, _dir) = harness("norules");
    let d0 = depth(&h);
    menu(&mut h, "Equalize Net Lengths…");
    let w = h.state().autotune.as_ref().expect("the window is open");
    assert_eq!(w.mode, AutoMode::Equalize);
    assert!(w.rows.is_empty());
    assert!(labels_with(&h, "Equalize Net Lengths – Demo.PcbDoc") >= 1);
    assert!(labels_with(&h, "This board has no readable length rules") >= 1);
    let rep = h.state_mut().auto_tune_run().unwrap();
    assert_eq!(rep.tuned, 0);
    assert_eq!(
        rep.summary,
        "Equalize Net Lengths: no net with a length target"
    );
    assert_eq!(depth(&h), d0, "no undo step");
    // Esc closes the window
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.state().autotune.is_none());
}

#[test]
fn equalize_brings_the_short_net_of_a_matched_group_into_its_window() {
    let (mut h, dir) = harness("group");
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
        let rule = b.add_rule(
            "Match_BUS",
            1,
            Scope::NetClass("BUS".into()),
            Scope::All,
            RuleKind::MatchedLengths { tolerance: mm(0.5) },
        );
        // with its file record, as every rule made in the app has: a rule without one cannot be saved (Q-281)
        let record = tr_model::rule_factory::FACTORY_RULES
            .iter()
            .map(|(_, r)| *r)
            .find(|r| tr_model::rule_factory::factory_kind(r) == Some("MatchedLengths"))
            .unwrap();
        let mut raw: Vec<(String, String)> = record
            .split('|')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        for (k, v) in [
            ("NAME", "Match_BUS"),
            ("SCOPE1EXPRESSION", "InNetClass('BUS')"),
            ("PRIORITY", "1"),
            ("TOLERANCE", "0.5mm"),
        ] {
            tr_model::rule_record::set_key(&mut raw, k, v);
        }
        assert!(b.set_rule_record(rule, raw));
    });
    let clean = drc(&mut h);
    let b1 = board(&h);
    let (ls, lg) = (routed(&b1, sig), routed(&b1, gnd));
    assert!(ls < lg - mm(0.5) as f64);
    let d0 = depth(&h);
    menu(&mut h, "Equalize Net Lengths…");
    {
        let w = h.state().autotune.as_ref().unwrap();
        let names: Vec<&str> = w.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["GND", "SIG"]);
        assert!(w
            .rows
            .iter()
            .all(|r| r.group == "Match_BUS" && r.note.is_none()));
        assert_eq!(w.rows[1].window, Some((lg - mm(0.5) as f64, lg)));
    }
    assert!(labels_with(&h, "Match_BUS") >= 2);
    // the Tune button runs it
    h.get_by_label("Tune").click();
    h.run();
    h.run();
    let b2 = board(&h);
    assert_eq!(depth(&h), d0 + 1, "one undo step: {:?}", h.state().messages);
    let ls2 = routed(&b2, sig);
    assert!(
        ls2 >= lg - mm(0.5) as f64 - 100.0 && ls2 <= lg + 100.0,
        "SIG {ls2} is inside {} … {lg}",
        lg - mm(0.5) as f64
    );
    assert_eq!(routed(&b2, gnd), lg, "the longest net is not touched");
    {
        let w = h.state().autotune.as_ref().expect("the window stays open");
        let (after, state) = w.rows[1].result.expect("SIG has a result");
        assert_eq!(state, NetState::Inside);
        assert!(
            (after - ls2).abs() < mm(0.01) as f64,
            "reported {after}, on the board {ls2}"
        );
        assert_eq!(w.rows[0].result.map(|r| r.1), Some(NetState::Inside));
    }
    let summary =
        "Equalize Net Lengths: 1 net(s) got a pattern; 2 inside the window, 0 short, 0 long";
    assert!(
        h.state().messages.iter().any(|m| m == summary),
        "{:?}",
        h.state().messages
    );
    assert!(labels_with(&h, "– inside") >= 2);
    // the report page
    let report = dir
        .join("Project Outputs for Demo")
        .join("Length Tuning Report - Demo.html");
    let html = std::fs::read_to_string(&report).expect("the report page was written");
    assert!(html.contains("Match_BUS") && html.contains("<td>SIG</td>") && html.contains("inside"));
    assert_eq!(drc(&mut h), clean, "no new violation");
    // Edit › Undo takes the patterns out again
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        assert_eq!(ed.undo_label(), Some("Equalize Net Lengths"));
        assert!(ed.undo());
        assert_eq!(routed(&ed.board, sig), ls);
        assert!(ed.redo());
    }
    h.run();
    // saved and read again: the same lengths
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let sig_back = back.net_by_name("SIG").unwrap().id;
    assert!((routed(&back, sig_back) - ls2).abs() < mm(0.001) as f64);
}

#[test]
fn automatic_tuning_matches_the_nets_of_the_selection() {
    let (mut h, _dir) = harness("selection");
    let b0 = board(&h);
    let sig = b0.net_by_name("SIG").unwrap().id;
    let gnd = b0.net_by_name("GND").unwrap().id;
    // nothing selected: the window says what it needs
    h.state_mut().open_auto_tune(DOC);
    h.run();
    h.run();
    assert!(
        labels_with(
            &h,
            "Select tracks, pads or components of the nets to tune first"
        ) >= 1
    );
    h.state_mut().autotune = None;
    // a GND track of 7 mm in the free corner of the board, selected
    let t = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        ed.add_tracks(
            &[(
                tr_model::Layer::Copper(0),
                Point::new(g(mm(30.0)), g(mm(26.0))),
                Point::new(g(mm(37.0)), g(mm(26.0))),
                g(mm(0.254)),
                Some(gnd),
            )],
            "Place Track",
        )[0]
    };
    h.run();
    let clean = drc(&mut h);
    let l0 = routed(&board(&h), gnd);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection.insert(DOC.to_string(), vec![t.into()]);
    }
    // Manual length 12 mm ± 0.5 mm
    {
        let a = &mut h.state_mut().board_defaults.autotune;
        a.target = AutoTarget::Manual;
        a.manual = Some(mm(12.0));
        a.tolerance = mm(0.5);
    }
    h.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::ALT, egui::Key::T);
    h.run();
    h.run();
    {
        let w = h
            .state()
            .autotune
            .as_ref()
            .expect("Ctrl+Alt+T opens the window");
        assert_eq!(w.mode, AutoMode::Selected);
        assert_eq!(w.nets, vec![gnd]);
        assert_eq!(w.rows[0].window, Some((mm(11.5) as f64, mm(12.5) as f64)));
        assert_eq!(w.rows[0].length, l0);
    }
    assert!(labels_with(&h, "Automatic Length Tuning – Demo.PcbDoc") >= 1);
    let d0 = depth(&h);
    let rep = h.state_mut().auto_tune_run().unwrap();
    assert_eq!(rep.tuned, 1, "{rep:?}");
    assert_eq!(
        rep.summary,
        "Automatic Length Tuning: 1 net(s) got a pattern; 1 inside the window, 0 short, 0 long"
    );
    assert_eq!(depth(&h), d0 + 1);
    let l1 = routed(&board(&h), gnd);
    assert!(l1 >= mm(11.5) as f64 && l1 <= mm(12.5) as f64, "GND {l1}");
    assert_eq!(drc(&mut h), clean, "no new violation");
    // a target the net is already longer than: said, nothing placed
    h.state_mut().board_defaults.autotune.manual = Some(mm(5.0));
    h.run();
    h.run();
    let d1 = depth(&h);
    // (the selection still names the replaced track: take the net's first track)
    let first = board(&h)
        .tracks()
        .iter()
        .find(|x| x.net == Some(gnd))
        .unwrap()
        .id;
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection
            .insert(DOC.to_string(), vec![first.into()]);
    }
    h.state_mut().open_auto_tune(DOC);
    let rep = h.state_mut().auto_tune_run().unwrap();
    assert_eq!(rep.tuned, 0);
    assert_eq!(depth(&h), d1, "no undo step");
    assert!(
        rep.notes.iter().any(
            |n| n.starts_with("[Warning] Automatic Length Tuning: GND is ")
                && n.ends_with("– tuning only adds length")
        ),
        "{rep:?}"
    );
    // Longest selected net: SIG (pad → via, 9.398 mm) against GND (longer now): SIG is brought up to it
    let lg = routed(&board(&h), gnd);
    let sig_track = board(&h)
        .tracks()
        .iter()
        .find(|x| x.net == Some(sig))
        .unwrap()
        .id;
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection
            .insert(DOC.to_string(), vec![first.into(), sig_track.into()]);
        let a = &mut h.state_mut().board_defaults.autotune;
        a.target = AutoTarget::Longest;
        a.tolerance = mm(0.5);
    }
    h.state_mut().open_auto_tune(DOC);
    {
        let w = h.state().autotune.as_ref().unwrap();
        let names: Vec<&str> = w.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["GND", "SIG"]);
        assert_eq!(w.rows[1].window, Some((lg - mm(0.5) as f64, lg)));
    }
    let rep = h.state_mut().auto_tune_run().unwrap();
    assert_eq!(rep.tuned, 1, "{rep:?}");
    let ls = routed(&board(&h), sig);
    assert!(
        ls >= lg - mm(0.5) as f64 - 100.0 && ls <= lg + 100.0,
        "SIG {ls}, GND {lg}"
    );
    assert_eq!(drc(&mut h), clean, "no new violation");
    // members of a differential pair are skipped unless the switch is on
    let dp = board(&h).net_by_name("DP_P").unwrap().id;
    let pad = board(&h)
        .pads()
        .iter()
        .find(|p| p.net == Some(dp))
        .unwrap()
        .id;
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection.insert(DOC.to_string(), vec![pad.into()]);
    }
    h.state_mut().open_auto_tune(DOC);
    {
        let w = h.state().autotune.as_ref().unwrap();
        assert_eq!(w.rows.len(), 1);
        assert!(w.rows[0]
            .note
            .as_deref()
            .unwrap()
            .starts_with("member of a differential pair"));
        assert_eq!(w.rows[0].window, None);
    }
}
