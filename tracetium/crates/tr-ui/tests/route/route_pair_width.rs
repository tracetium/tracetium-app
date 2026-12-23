//! Q-027 (UX baseline, Q-010 leftovers): Interactive Differential Pair Routing paused by Tab – Properties edits the
//! member Width and Gap. "From Rule" = the preferred values of the Differential Pairs Routing rule; a typed value is
//! used by the preview and the placed tracks, kept inside the rule's minimum … maximum, stored with the placement
//! defaults, and "Width / Gap From Rule" goes back to the rule. Synthetic sample project.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-pair-width-{}-{:?}",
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

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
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

fn settle(h: &mut Harness<'static, TracetiumApp>, cursor: egui::Pos2) {
    h.hover_at(cursor);
    h.run();
    h.run_steps(5);
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

/// Replace the text of the n-th field showing `now` and press Enter.
fn set_field(h: &mut Harness<'static, TracetiumApp>, now: &str, nth: usize, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .filter(|n| n.value().as_deref() == Some(now))
        .nth(nth)
        .unwrap_or_else(|| panic!("field {nth} showing {now:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..now.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn fields_showing(h: &Harness<'static, TracetiumApp>, v: &str) -> usize {
    h.query_all(by().role(Role::TextInput))
        .filter(|n| n.value().as_deref() == Some(v))
        .count()
}

/// The value a typed `v` becomes inside the rule range `r` (no rule = as typed).
fn fit(v: i64, r: Option<tr_model::Range3>) -> i64 {
    match r {
        Some(r) if r.min <= r.max => v.clamp(r.min, r.max),
        _ => v,
    }
}

#[test]
fn paused_pair_routing_edits_width_and_gap_inside_the_rule() {
    let mut h = harness();
    let b0 = board(&h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    let rule = b0.diff_pair_rule(&dp).and_then(|r| match &r.kind {
        tr_model::RuleKind::DiffPair { width, gap, .. } => Some((*width, *gap)),
        _ => None,
    });
    let from_rule = tr_route::diffpair::PairStyle::from_rules(&b0, &dp, 0);
    // typed: 0.31 mm width (kept inside the rule) and a gap far above any maximum (clamped to it)
    let want_w = fit(mm(0.31), rule.map(|r| r.0));
    let want_g = fit(mm(9.0), rule.map(|r| r.1));
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pad_p = b0.pads().iter().find(|p| p.name == "P1").unwrap().position;
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Interactive Differential Pair Routing")
        .click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardPairRoute));

    // Tab pauses: Properties shows Width and Gap "From Rule"
    h.key_press(egui::Key::Tab);
    h.run();
    h.run();
    assert!(h.state().placement_paused);
    h.get_by_label("Width");
    h.get_by_label("Gap");
    assert_eq!(fields_showing(&h, "From Rule"), 2);
    set_field(&mut h, "From Rule", 0, "0.31mm");
    set_field(&mut h, "From Rule", 0, "9mm");
    let pp = h.state().board_defaults.pair;
    assert_eq!(
        (pp.width, pp.gap),
        (Some(mm(0.31)), Some(mm(9.0))),
        "stored as typed"
    );
    assert_eq!(fields_showing(&h, "0.31mm"), 1);
    h.get_by_label("Width / Gap From Rule");
    // invalid text changes nothing
    set_field(&mut h, "0.31mm", 0, "abc");
    assert_eq!(h.state().board_defaults.pair.width, Some(mm(0.31)));

    // Tab resumes; the preview and the placed tracks use the typed values inside the rule
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, view.to_screen(pad_p));
    assert!(
        h.state().pair.as_ref().unwrap().start.is_some(),
        "{:?}",
        h.state().messages
    );
    let cursor = view.to_screen(Point::new(mm(30.0), mm(11.0)));
    settle(&mut h, cursor);
    let style = h.state().board_defaults.pair.style(&b0, &dp, 0);
    assert_eq!((style.width, style.gap), (want_w, want_g));
    let ps = h.state().pair.as_ref().unwrap();
    assert!(!ps.preview.is_empty(), "{:?}", h.state().messages);
    // the placed tracks are snapped to the file grid (2.54 nm)
    let near = |v: i64| (v - want_w).abs() <= 254;
    assert!(
        ps.preview.iter().all(|s| near(s.2)),
        "preview widths {:?} vs {want_w}",
        ps.preview.iter().map(|s| s.2).collect::<Vec<_>>()
    );
    if ps.clean {
        let before: Vec<_> = board(&h).tracks().iter().map(|t| t.id).collect();
        click(&mut h, cursor);
        let b1 = board(&h);
        let new: Vec<_> = b1
            .tracks()
            .iter()
            .filter(|t| !before.contains(&t.id))
            .cloned()
            .collect();
        assert!(!new.is_empty(), "{:?}", h.state().messages);
        assert!(
            new.iter().all(|t| near(t.width)),
            "placed widths {:?} vs {want_w}, rule {rule:?}",
            new.iter().map(|t| (t.width, t.net)).collect::<Vec<_>>()
        );
    }

    // back to the rule
    h.key_press(egui::Key::Tab);
    h.run();
    h.get_by_label("Width / Gap From Rule").click();
    h.run();
    h.run();
    let pp = h.state().board_defaults.pair;
    assert_eq!((pp.width, pp.gap), (None, None));
    assert_eq!(fields_showing(&h, "From Rule"), 2);
    let style = pp.style(&b0, &dp, 0);
    assert_eq!((style.width, style.gap), (from_rule.width, from_rule.gap));
}
