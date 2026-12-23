//! Q-042 step 5 (spec §5): arc corners of Interactive Differential Pair Routing. Shift+Space switches the corner
//! style 45° ↔ 45° with arcs (kept in the placement defaults, named in the heads-up display), `,` / `.` change the
//! centreline radius by 10 % (Shift: two steps), Space starts the pair with its other piece. A click places tracks and
//! ARCS: the two members' arcs of a corner share one centre and their radii differ by the pitch, so the gap stays
//! the same through the corner. One undo step. Synthetic sample project.
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-pair-arcs-{}-{:?}",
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

/// Start the pair tool, click the pair's pad, move to a place that needs a corner. Returns the cursor position.
fn start_pair(h: &mut Harness<'static, TracetiumApp>) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let b0 = board(h);
    let pad_p = b0.pads().iter().find(|p| p.name == "P1").unwrap().position;
    {
        use egui_kittest::kittest::Queryable;
        h.get_by_label("Place").click();
        h.run();
        h.get_by_label("Interactive Differential Pair Routing")
            .click();
        h.run();
    }
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardPairRoute));
    click(h, view.to_screen(pad_p));
    assert!(
        h.state().pair.as_ref().unwrap().start.is_some(),
        "{:?}",
        h.state().messages
    );
    let cursor = view.to_screen(Point::new(mm(30.0), mm(11.0)));
    settle(h, cursor);
    cursor
}

fn settle(h: &mut Harness<'static, TracetiumApp>, cursor: egui::Pos2) {
    h.hover_at(cursor);
    h.run();
    h.run_steps(5);
}

#[test]
fn shift_space_rounds_the_pair_corners_and_a_click_places_concentric_arcs() {
    let mut h = harness();
    let b0 = board(&h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    let style = tr_route::diffpair::PairStyle::from_rules(&b0, &dp, 0);
    let pitch = style.pitch();
    let cursor = start_pair(&mut h);
    // 45° corners: a clean preview without arcs, the heads-up display names the style and the member lengths
    let ps = h.state().pair.as_ref().unwrap();
    assert!(
        !ps.preview.is_empty() && ps.clean,
        "{:?}",
        h.state().messages
    );
    assert_eq!((ps.arcs, ps.arc_corners), (false, 0));
    let sharp = ps.preview.clone();
    let sharp_len = ps.lengths.expect("lengths of the preview");
    assert!(labels_with(&h, "Corners 45°") >= 1);
    assert_eq!(labels_with(&h, "with arcs"), 0);
    assert!(labels_with(&h, "Length P ") >= 1, "member lengths + skew");
    assert!(!h.state().board_defaults.pair.arcs);

    // Shift+Space: 45° with arcs – kept in the placement defaults, radius = twice the pitch until it is changed
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    settle(&mut h, cursor);
    assert!(h.state().board_defaults.pair.arcs);
    assert_eq!(h.state().board_defaults.pair.arc_radius, None);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(ps.arcs && ps.clean, "{:?}", h.state().messages);
    assert_eq!(ps.radius, 2 * pitch);
    assert!(
        ps.arc_corners >= 2 && ps.arc_corners % 2 == 0,
        "every rounded corner has an arc on both members: {}",
        ps.arc_corners
    );
    assert!(
        ps.preview.len() > sharp.len(),
        "the preview carries the arcs as chords"
    );
    let round_len = ps.lengths.unwrap();
    assert!(
        round_len.0 < sharp_len.0 && round_len.1 < sharp_len.1,
        "a rounded corner is shorter than the sharp one: {round_len:?} vs {sharp_len:?}"
    );
    assert!(labels_with(&h, "Corners 45° with arcs · radius") >= 1);
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("corners 45° with arcs")));

    // `.` = +10 %, Shift+`,` = two steps of −10 %; the value is rounded to 1 µm and kept
    h.key_press(egui::Key::Period);
    h.run();
    let r1 = h.state().board_defaults.pair.arc_radius.expect("stored");
    assert!(
        (r1 as f64 - 2.2 * pitch as f64).abs() <= mm(0.001) as f64,
        "{r1} vs pitch {pitch}"
    );
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Comma);
    h.run();
    let r2 = h.state().board_defaults.pair.arc_radius.unwrap();
    assert!(
        (r2 as f64 - 0.81 * r1 as f64).abs() <= mm(0.001) as f64,
        "{r2} vs {r1}"
    );
    settle(&mut h, cursor);
    assert_eq!(h.state().pair.as_ref().unwrap().radius, r2);

    // Space: the pair starts with its other piece – another route to the same cursor
    let before = h.state().pair.as_ref().unwrap().preview.clone();
    h.key_press(egui::Key::Space);
    h.run();
    settle(&mut h, cursor);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(ps.diagonal_first);
    assert_ne!(ps.preview, before, "the start direction changed the route");
    assert!(labels_with(&h, "diagonal piece first") >= 1);
    assert_eq!(
        board(&h).arcs().len(),
        b0.arcs().len(),
        "Space did not rotate or change anything on the board"
    );
    h.key_press(egui::Key::Space);
    h.run();
    settle(&mut h, cursor);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(!ps.diagonal_first);
    assert_eq!(ps.preview, before, "and back");
    assert!(ps.clean && ps.arc_corners >= 2);
    let previewed_arcs = ps.arc_corners;
    let previewed_len = ps.lengths.unwrap();

    // a click places tracks and arcs as ONE undo step
    let depth = undo_depth(&h);
    press(&mut h, cursor);
    let b1 = board(&h);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    let arcs_of = |b: &tr_model::Board, n| -> Vec<tr_model::Arc> {
        b.arcs()
            .iter()
            .filter(|a| a.net == Some(n))
            .cloned()
            .collect()
    };
    let (ap, an) = (arcs_of(&b1, dp.positive), arcs_of(&b1, dp.negative));
    assert_eq!(
        b1.arcs().len() - b0.arcs().len(),
        previewed_arcs,
        "exactly the previewed arcs"
    );
    assert_eq!(ap.len(), an.len());
    assert!(!ap.is_empty());
    // every arc of the positive member has its partner: same centre, radii one pitch apart, same sweep
    let tol = mm(0.0005) as f64;
    for a in &ap {
        let partner = an
            .iter()
            .find(|b| len(a.center, b.center) <= tol)
            .unwrap_or_else(|| panic!("no arc of the negative member around {:?}", a.center));
        assert!(
            ((a.radius - partner.radius).abs() as f64 - pitch as f64).abs() <= tol,
            "radii {} and {} are not one pitch ({pitch}) apart",
            a.radius,
            partner.radius
        );
        let sweep = |x: &tr_model::Arc| (x.end_angle - x.start_angle).rem_euclid(360.0);
        assert!(
            (sweep(a) - sweep(partner)).abs() < 0.01,
            "sweeps {} and {}",
            sweep(a),
            sweep(partner)
        );
        assert!((sweep(a) - 45.0).abs() < 0.01, "a 45° corner: {}", sweep(a));
        assert_eq!((a.width, partner.width), (style.width, style.width));
        assert_eq!(a.layer, tr_model::Layer::Copper(0));
        // the centreline radius is the one in use
        let centre = (a.radius + partner.radius) as f64 / 2.0;
        assert!(
            (centre - r2 as f64).abs() <= tol
                || (centre - r2 as f64 / 2.0).abs() <= tol
                || (centre - r2 as f64 / 4.0).abs() <= tol,
            "centreline radius {centre}: the chosen {r2}, or its half / quarter where there was no room"
        );
    }
    // the chords of the preview became arcs: the placed copper has the previewed length
    let on = |b: &tr_model::Board, n| -> f64 {
        let t: f64 = b
            .tracks()
            .iter()
            .filter(|t| t.net == Some(n))
            .map(|t| len(t.start, t.end))
            .sum();
        let a: f64 = b
            .arcs()
            .iter()
            .filter(|a| a.net == Some(n))
            .map(|a| (a.end_angle - a.start_angle).rem_euclid(360.0).to_radians() * a.radius as f64)
            .sum();
        t + a
    };
    for (net, want) in [
        (dp.positive, previewed_len.0),
        (dp.negative, previewed_len.1),
    ] {
        let got = on(&b1, net) - on(&b0, net);
        assert!(
            (got - want).abs() < mm(0.001) as f64,
            "placed {got} vs previewed {want}"
        );
    }
    // undo takes tracks and arcs away together
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let b2 = board(&h);
    assert_eq!(b2.arcs().len(), b0.arcs().len());
    assert_eq!(b2.tracks().len(), b0.tracks().len());
    // redo, save, read the file again: the arcs are in the PcbDoc with their net, centre and radius
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert_eq!(board(&h).arcs().len(), b1.arcs().len(), "redo");
    let msg = h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    assert!(msg.starts_with("Saved"), "{msg}");
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-pair-arcs-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let bytes = std::fs::read(dir.join(DOC)).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(DOC, &bytes).unwrap();
    for (net, placed) in [(dp.positive, &ap), (dp.negative, &an)] {
        let name = b1.net_name(Some(net)).unwrap();
        let net_back = back.net_by_name(name).expect("the net is in the file");
        let got = arcs_of(&back, net_back.id);
        assert_eq!(got.len(), placed.len(), "arcs of {name} in the file");
        for a in placed {
            assert!(
                got.iter().any(|g| g.center == a.center
                    && g.radius == a.radius
                    && g.width == a.width
                    && (g.start_angle - a.start_angle).abs() < 1e-6
                    && (g.end_angle - a.end_angle).abs() < 1e-6),
                "{a:?} not in the file: {got:?}"
            );
        }
    }
}

/// Paused by Tab, Properties shows the corner switch and the radius; a typed radius is used by the next preview.
#[test]
fn paused_pair_tool_edits_the_corner_style_and_the_radius() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    let cursor = start_pair(&mut h);
    h.key_press(egui::Key::Tab);
    h.run();
    h.get_by_label("Round the corners with arcs (Shift+Space)")
        .click();
    h.run();
    assert!(h.state().board_defaults.pair.arcs);
    h.get_by_label("Arc Radius");
    // a comma typed while a text field has the keyboard is text, not the radius key
    h.state_mut().board_defaults.pair.arc_radius = Some(mm(1.5));
    h.key_press(egui::Key::Tab);
    h.run();
    settle(&mut h, cursor);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(ps.arcs && ps.clean, "{:?}", h.state().messages);
    assert_eq!(ps.radius, mm(1.5));
    assert!(ps.arc_corners >= 2);
    assert!(labels_with(&h, "radius 1.500 mm") >= 1);
    // Shift+F1 lists the pair's corner keys
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F1);
    h.run();
    h.run();
    for t in ["Shift+Space", "Space", ", (Shift+,)", ". (Shift+.)"] {
        assert!(labels_with(&h, t) >= 1, "{t}");
    }
    assert!(labels_with(&h, "45° ↔ 45° with arcs") >= 1);
}

#[test]
fn radius_steps_stay_inside_the_limits() {
    let dir = std::env::temp_dir().join(format!("tr-ui-pair-prefs-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let b = app.project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone();
    let dp = b.diff_pairs().iter().next().unwrap().clone();
    let style = tr_route::diffpair::PairStyle::from_rules(&b, &dp, 0);
    let mut p = tr_ui::PairPrefs::default();
    assert_eq!(p.label(), "45°");
    assert_eq!(p.radius(&style), 2 * style.pitch());
    let min = (2 * style.width + style.gap) / 2 + 100_000;
    assert_eq!(tr_ui::PairPrefs::min_radius(&style), min);
    p.arc_radius = Some(p.stepped(&style, -200));
    assert_eq!(
        p.radius(&style),
        min,
        "never below the inside member's half width"
    );
    p.arc_radius = Some(p.stepped(&style, 200));
    assert_eq!(p.radius(&style), 10_000_000_000);
    p.arc_radius = Some(mm(1.0));
    assert_eq!(p.stepped(&style, 1), mm(1.1));
    assert_eq!(p.stepped(&style, -1), mm(0.9));
    assert_eq!(p.stepped(&style, 2), mm(1.21));
    p.arcs = true;
    assert_eq!(p.label(), "45° with arcs");
}

#[test]
fn pair_radius_minimum_keeps_exactly_one_micrometre_of_margin() {
    // Odd sums pin our current integer-floor rounding, not a reference-format requirement.
    for (width, gap, expected) in [
        (20_000_000, 20_000_000, 30_100_000),
        (20_000_001, 20_000_000, 30_100_001),
        (20_000_000, 20_000_001, 30_100_000),
        (20_000_001, 20_000_001, 30_100_001),
    ] {
        let style = tr_route::diffpair::PairStyle {
            net_p: tr_route::item::NetId(1),
            net_n: tr_route::item::NetId(2),
            width,
            gap,
            layer: 0,
            max_uncoupled: 0,
        };
        let half_span = (2 * width + gap) / 2;
        assert_eq!(expected, half_span + 100_000);
        let actual = tr_ui::PairPrefs::min_radius(&style);
        assert_eq!(actual, expected, "width {width}, gap {gap}");
        // Omitting the margin or using 0.5 / 2 um must fail the same exact expectation.
        for wrong in [half_span, half_span + 50_000, half_span + 200_000] {
            assert_ne!(wrong, expected);
        }
        for (stored, clamped) in [
            (expected - 1, expected),
            (expected, expected),
            (expected + 1, expected + 1),
        ] {
            let p = tr_ui::PairPrefs {
                arc_radius: Some(stored),
                ..Default::default()
            };
            assert_eq!(p.radius(&style), clamped);
            assert_eq!(p.stepped(&style, -200), expected);
        }
    }
}

/// Arc corners and look-ahead together: a click places the pair up to the corner before the last leg – whole arc
/// corners only (each on both members) – and the pair goes on from the members' ends.
#[test]
fn look_ahead_click_with_arc_corners_places_whole_corners_and_goes_on() {
    let mut h = harness();
    let b0 = board(&h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    let cursor = start_pair(&mut h);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    h.key_press(egui::Key::Num1);
    h.run();
    settle(&mut h, cursor);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(ps.arcs && ps.lookahead && ps.clean);
    let part = ps.placed_part.clone().expect("a look-ahead leg");
    assert!(!part.is_empty(), "the members can be cut at the corner");
    let depth = undo_depth(&h);
    press(&mut h, cursor);
    assert_eq!(undo_depth(&h), depth + 1, "{:?}", h.state().messages);
    let b1 = board(&h);
    let n_arcs = |n| b1.arcs().iter().filter(|a| a.net == Some(n)).count();
    assert_eq!(n_arcs(dp.positive), n_arcs(dp.negative));
    assert!(b1.tracks().len() > b0.tracks().len());
    let ps = h.state().pair.as_ref().unwrap();
    let (sp, sn, _, _) = ps.start.expect("the route goes on");
    let style = tr_route::diffpair::PairStyle::from_rules(&b1, &dp, 0);
    assert!(
        (len(sp, sn) - style.pitch() as f64).abs() < 1000.0,
        "ends {} apart, pitch {}",
        len(sp, sn),
        style.pitch()
    );
    // the next preview from there is clean again and Backspace returns the click
    settle(&mut h, cursor);
    assert!(h.state().pair.as_ref().unwrap().clean);
    h.key_press(egui::Key::Backspace);
    h.run();
    let b2 = board(&h);
    assert_eq!(b2.tracks().len(), b0.tracks().len());
    assert_eq!(b2.arcs().len(), b0.arcs().len());
}
