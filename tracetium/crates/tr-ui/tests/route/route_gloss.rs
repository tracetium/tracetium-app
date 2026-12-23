//! Q-051 spec §5: Tools › Gloss Selected / Retrace Selected. A detour of five free tracks is placed on the sample
//! board (40 × 30 mm; the area x 27 … 38, y 24 … 28 mm is free); Gloss Selected (Ctrl+Alt+G) makes it the straight track between its two ends – one undo step, the new
//! track selected, Messages says what was saved, the board has no new violation and the result survives save +
//! reopen. With only the three middle tracks selected the two outer ones do not move. Retrace Selected sets the rule
//! width and reports where it does not fit.
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mm, to_refeda, Point};
use tr_ui::route::SetWidth;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(g(mm(x)), g(mm(y)))
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-gloss-{tag}-{}", std::process::id()));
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

/// Free tracks through `pts` (mm) of net SIG, width `w` mm; returns their ids in order.
fn add_run(
    h: &mut Harness<'static, TracetiumApp>,
    pts: &[(f64, f64)],
    w: f64,
) -> Vec<tr_model::TrackId> {
    add_run_of(h, "SIG", pts, w)
}

fn add_run_of(
    h: &mut Harness<'static, TracetiumApp>,
    net: &str,
    pts: &[(f64, f64)],
    w: f64,
) -> Vec<tr_model::TrackId> {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let sig = ed.board.net_by_name(net).map(|n| n.id);
    let segs: Vec<_> = pts
        .windows(2)
        .map(|s| {
            (
                tr_model::Layer::Copper(0),
                pt(s[0].0, s[0].1),
                pt(s[1].0, s[1].1),
                g(mm(w)),
                sig,
            )
        })
        .collect();
    ed.add_tracks(&segs, "Place Track")
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[tr_model::TrackId]) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection
        .insert(DOC.to_string(), ids.iter().map(|t| (*t).into()).collect());
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

fn drc(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut().design_rule_check(DOC);
    h.state().messages[0]
        .split(" (")
        .next()
        .unwrap()
        .to_string()
}

const DETOUR: [(f64, f64); 6] = [
    (27.0, 28.0),
    (29.0, 28.0),
    (31.0, 26.0),
    (34.0, 26.0),
    (36.0, 28.0),
    (38.0, 28.0),
];

#[test]
fn gloss_selected_straightens_a_detour_in_one_undo_step() {
    let (mut h, dir) = harness("detour");
    let ids = add_run(&mut h, &DETOUR, 0.254);
    assert_eq!(ids.len(), 5);
    h.run();
    let before = board(&h);
    let clean = drc(&mut h);
    let d0 = depth(&h);
    // nothing selected: the command says what it needs and changes nothing
    select(&mut h, &[]);
    let rep = h.state_mut().gloss_selected(DOC);
    assert_eq!(rep.changed, 0);
    assert_eq!(
        rep.summary,
        "Gloss Selected: select the tracks of a route first"
    );
    assert_eq!(depth(&h), d0);
    // the three middle tracks: the ends (29, 28) and (36, 28) are fixed, the outer tracks stay
    select(&mut h, &ids[1..4]);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::ALT, egui::Key::G);
    h.run();
    let after = board(&h);
    assert_eq!(depth(&h), d0 + 1, "one undo step: {:?}", h.state().messages);
    assert_eq!(after.tracks().len(), before.tracks().len() - 2);
    assert_eq!(after.track(ids[0]), before.track(ids[0]));
    assert_eq!(after.track(ids[4]), before.track(ids[4]));
    let sel = selection(&h);
    assert_eq!(sel.len(), 1, "the new track is selected");
    let new = after.track(tr_model::TrackId(sel[0].0)).expect("a track");
    let ends = [new.start, new.end];
    assert!(ends.contains(&pt(29.0, 28.0)) && ends.contains(&pt(36.0, 28.0)));
    assert_eq!(new.width, g(mm(0.254)));
    assert_eq!(new.net, before.track(ids[1]).unwrap().net);
    let msg = h.state().messages.last().unwrap().clone();
    // the detour is 2 × 2.828 + 3 = 8.657 mm, the straight track 7 mm
    assert_eq!(
        msg,
        "Gloss Selected: 1 section shorter by 1.657 mm, 2 corners fewer"
    );
    assert_eq!(drc(&mut h), clean, "no new violation");
    // Edit › Undo brings the detour back, Redo the straight track
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        assert_eq!(ed.undo_label(), Some("Gloss Selected"));
        assert!(ed.undo());
        assert_eq!(ed.board.tracks().len(), before.tracks().len());
        assert!(ed.redo());
    }
    h.run();
    // a second gloss of the same selection finds nothing: no undo step
    let d1 = depth(&h);
    let rep = h.state_mut().gloss_selected(DOC);
    assert_eq!(rep.changed, 0);
    assert_eq!(
        rep.summary,
        "Gloss Selected: 0 sections shorter by 0.000 mm, 0 corners fewer, 1 already clean"
    );
    assert_eq!(depth(&h), d1);
    // saved and read again: the straight track is in the file
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(
        back.tracks().iter().any(|t| {
            let e = [t.start, t.end];
            e.contains(&pt(29.0, 28.0)) && e.contains(&pt(36.0, 28.0))
        }),
        "the glossed track was saved: {:?}",
        h.state().messages
    );
    assert_eq!(back.tracks().len(), after.tracks().len());
}

#[test]
fn gloss_goes_around_copper_in_the_pocket_with_either_effort() {
    let (mut h, _dir) = harness("pocket");
    let ids = add_run(&mut h, &DETOUR, 0.254);
    // a short track of another net inside the pocket of the detour
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        let gnd = ed.board.net_by_name("GND").map(|n| n.id);
        ed.add_tracks(
            &[(
                tr_model::Layer::Copper(0),
                pt(32.0, 27.5),
                pt(33.0, 27.5),
                g(mm(0.254)),
                gnd,
            )],
            "Place Track",
        );
    }
    h.run();
    let clean = drc(&mut h);
    let before = board(&h);
    let sig = before.track(ids[0]).unwrap().net;
    let len = |b: &tr_model::Board| -> f64 {
        b.tracks()
            .iter()
            .filter(|t| t.net == sig && t.start.x >= g(mm(26.9)) && t.end.x >= g(mm(26.9)))
            .map(|t| {
                let (dx, dy) = ((t.end.x - t.start.x) as f64, (t.end.y - t.start.y) as f64);
                (dx * dx + dy * dy).sqrt()
            })
            .sum()
    };
    // Weak effort cuts corners along the old path; it is undone again to compare with Strong
    select(&mut h, &ids);
    h.state_mut().board_defaults.gloss.weak = true;
    let rep = h.state_mut().gloss_selected(DOC);
    let weak_len = len(&board(&h));
    assert!(weak_len <= len(&before));
    assert_eq!(drc(&mut h), clean, "weak effort: no new violation");
    if rep.changed > 0 {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(DOC).unwrap().undo());
    }
    assert_eq!(board(&h).tracks().len(), before.tracks().len());
    select(&mut h, &ids);
    h.state_mut().board_defaults.gloss.weak = false;
    let rep = h.state_mut().gloss_selected(DOC);
    assert_eq!(rep.changed, 1, "{rep:?}");
    assert!(rep
        .summary
        .starts_with("Gloss Selected: 1 section shorter by "));
    let after = board(&h);
    assert!(len(&after) < len(&before) && len(&after) <= weak_len + 1.0);
    // the straight track at y = 28 would pass the GND track (y = 27.5) closer than the clearance: the route leaves
    // the line, but by far less than the old 2 mm plateau
    let ys: Vec<i64> = after
        .tracks()
        .iter()
        .filter(|t| t.net == sig && t.start.x >= g(mm(26.9)))
        .flat_map(|t| [t.start.y, t.end.y])
        .collect();
    let (lo, hi) = (*ys.iter().min().unwrap(), *ys.iter().max().unwrap());
    assert!(lo > g(mm(26.5)) && hi < g(mm(29.0)), "y {lo} … {hi}");
    assert!(
        lo < g(mm(28.0)) || hi > g(mm(28.0)),
        "not the straight line"
    );
    assert_eq!(drc(&mut h), clean, "no new violation");
    // every new track is selected
    assert!(selection(&h)
        .iter()
        .all(|o| after.track(tr_model::TrackId(o.0)).is_some()));
}

#[test]
fn retrace_selected_sets_the_rule_width_where_it_fits() {
    let (mut h, _dir) = harness("retrace");
    // a free route 0.2 mm wide, and one squeezed between two neighbours
    let free = add_run(&mut h, &[(27.0, 28.0), (32.0, 28.0), (34.0, 26.0)], 0.2);
    // (GND: its Width rule is 0.254 … 0.508 mm; the rule of the other nets allows 0.254 mm only)
    let mid = add_run_of(&mut h, "GND", &[(30.0, 25.0), (38.0, 25.0)], 0.254);
    for y in [24.45, 25.55] {
        add_run(&mut h, &[(30.0, y), (38.0, y)], 0.2);
    }
    h.run();
    let clean = drc(&mut h);
    let b0 = board(&h);
    let sig = b0.track(free[0]).unwrap().net;
    let rule = b0.width_rule(sig, tr_model::Layer::Copper(0));
    assert!(
        rule.preferred > g(mm(0.2)),
        "the sample rule is wider than 0.2 mm: {rule:?}"
    );
    // free route → the preferred width, both tracks, one undo step
    select(&mut h, &free);
    let d0 = depth(&h);
    let rep = h.state_mut().retrace_selected(DOC);
    assert_eq!(rep.changed, 1, "{rep:?}");
    assert_eq!(depth(&h), d0 + 1);
    let b1 = board(&h);
    let sel = selection(&h);
    assert_eq!(sel.len(), 2);
    for o in &sel {
        let t = b1.track(tr_model::TrackId(o.0)).unwrap();
        assert_eq!(t.width, rule.preferred);
    }
    assert_eq!(
        rep.summary,
        format!(
            "Retrace Selected: 1 section set to {:.3} mm",
            tr_model::units::to_mm(rule.preferred)
        )
    );
    // the path did not move
    let pts = |b: &tr_model::Board, ids: &[tr_model::ObjectId]| {
        let mut v: Vec<_> = ids
            .iter()
            .map(|o| {
                let t = b.track(tr_model::TrackId(o.0)).unwrap();
                (t.start, t.end)
            })
            .collect();
        v.sort();
        v
    };
    let old: Vec<tr_model::ObjectId> = free.iter().map(|t| (*t).into()).collect();
    assert_eq!(pts(&b1, &sel), pts(&b0, &old));
    // squeezed GND route, Set Width › Rule Maximum: the largest width that keeps the clearance to both neighbours
    h.state_mut().board_defaults.gloss.set_width = SetWidth::Max;
    select(&mut h, &mid);
    let rep = h.state_mut().retrace_selected(DOC);
    let b2 = board(&h);
    let gnd = b2.net_by_name("GND").map(|n| n.id);
    let gnd_rule = b2.width_rule(gnd, tr_model::Layer::Copper(0));
    assert_eq!(
        (gnd_rule.min, gnd_rule.max),
        (g(mm(0.254)), g(mm(0.508))),
        "the sample's GND width rule"
    );
    let cl = b2.clearance(sig, gnd, tr_model::Layer::Copper(0));
    // centre distance 0.55 mm, neighbour half width 0.1 mm → room for w ≤ 2 × (0.55 − 0.1 − clearance) = 0.392 mm
    let room = 2 * (pt(30.0, 25.55).y - pt(30.0, 25.0).y - g(mm(0.2)) / 2 - cl);
    assert!(room > gnd_rule.min && room < gnd_rule.max);
    let got = b2
        .track(tr_model::TrackId(selection(&h)[0].0))
        .unwrap()
        .width;
    assert!(
        got <= room && got > room - mm(0.002),
        "width {got}, room {room}: {rep:?}"
    );
    assert_eq!(rep.changed, 1);
    assert_eq!(
        rep.notes,
        [format!(
            "[Warning] Retrace Selected: GND – no room for the rule width, {:.3} mm used",
            tr_model::units::to_mm(got)
        )]
    );
    // a SIG neighbour is 0.2 mm wide – under its rule's minimum – and has no room for 0.254 mm: kept, said
    let narrow: Vec<tr_model::TrackId> = b2
        .tracks()
        .iter()
        .filter(|t| t.start.y == pt(30.0, 25.55).y && t.end.y == pt(30.0, 25.55).y)
        .map(|t| t.id)
        .collect();
    assert_eq!(narrow.len(), 1);
    h.state_mut().board_defaults.gloss.set_width = SetWidth::Preferred;
    select(&mut h, &narrow);
    let d = depth(&h);
    let rep = h.state_mut().retrace_selected(DOC);
    assert_eq!(rep.changed, 0);
    assert_eq!(depth(&h), d, "no undo step");
    assert_eq!(
        rep.notes,
        ["[Warning] Retrace Selected: SIG – pre-existing Min Width violation (0.200 mm); no room for the rule width (width kept)"]
    );
    assert_eq!(drc(&mut h), clean, "no new violation");
    let retraced: Vec<tr_model::TrackId> = board(&h)
        .tracks()
        .iter()
        .filter(|t| t.net == gnd && t.start.y == pt(30.0, 25.0).y && t.end.y == pt(30.0, 25.0).y)
        .map(|t| t.id)
        .collect();
    select(&mut h, &retraced);
    // Current: nothing to do, no undo step
    h.state_mut().board_defaults.gloss.set_width = SetWidth::Current;
    let d1 = depth(&h);
    let rep = h.state_mut().retrace_selected(DOC);
    assert_eq!(rep.changed, 0);
    assert_eq!(depth(&h), d1);
    assert_eq!(rep.summary, "Retrace Selected: 0 sections, 1 unchanged");
}
