//! R-Q-115 (review of Q-115, S1-1): lengths typed for placement go onto the board file's own grid and are NOT rounded
//! to 0.1 mm (Place › Via size / hole, Place › Arc width, Place › String height / stroke); a track width typed on a
//! KiCad board (whole nanometres) is put on a PcbDoc's 1e-4 mil grid when a track is placed there, so the board still
//! saves; the rules editor's summary describes every rule kind (no empty Attributes cell). Synthetic sample project.
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_ui::{Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-rq115-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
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

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = view.to_screen(Point::new(mm(x), mm(y)));
    h.hover_at(at);
    h.run();
    h.run_steps(20);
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

fn near(a: i64, b: i64) -> bool {
    (a - b).abs() < 254
}

/// Place › Via with 0.65 / 0.35 mm typed (Properties while paused): the via is 0.65 / 0.35 mm (before: 0.7 / 0.4 mm,
/// rounded to the 0.1 mm step); Place › Arc with 0.25 mm width typed: 0.25 mm (before 0.3 mm); Place › String with
/// height 1.27 mm and stroke 0.13 mm: kept (before 1.3 / 0.1 mm).
#[test]
fn typed_placement_lengths_are_not_rounded_to_a_tenth_millimetre() {
    let (mut h, _dir) = harness("lengths");
    {
        let s = h.state_mut();
        s.board_defaults.via_diameter = Some(mm(0.65));
        s.board_defaults.via_hole = Some(mm(0.35));
        s.board_defaults.arc_width = Some(mm(0.25));
        s.string_defaults.height = mm(1.27);
        s.string_defaults.stroke_width = mm(0.13);
    }
    let vias0 = board(&h).vias().len();
    h.state_mut().tool = Some(Tool::BoardVia);
    click(&mut h, 30.0, 25.0);
    let b = board(&h);
    assert_eq!(b.vias().len(), vias0 + 1, "a via placed");
    let v = b.vias().iter().last().unwrap();
    assert!(
        near(v.diameter, mm(0.65)) && near(v.hole, mm(0.35)),
        "via {} / {} units",
        v.diameter,
        v.hole
    );

    let arcs0 = board(&h).arcs().len();
    h.state_mut().tool = Some(Tool::BoardArc(None, None));
    click(&mut h, 30.0, 10.0);
    click(&mut h, 32.0, 10.0);
    click(&mut h, 30.0, 12.0);
    let b = board(&h);
    assert_eq!(b.arcs().len(), arcs0 + 1, "an arc placed");
    let a = b.arcs().iter().last().unwrap();
    assert!(near(a.width, mm(0.25)), "arc width {} units", a.width);

    let strings0 = board(&h).texts().len();
    h.state_mut().tool = Some(Tool::BoardString(0.0, false, None));
    click(&mut h, 25.0, 5.0);
    let b = board(&h);
    assert_eq!(b.texts().len(), strings0 + 1, "a string placed");
    let t = b.texts().iter().last().unwrap();
    assert!(
        near(t.height, mm(1.27)) && near(t.stroke_width, mm(0.13)),
        "string {} / {} units",
        t.height,
        t.stroke_width
    );
}

/// The hole stays below the diameter after both are on the length grid: with a 0.1 mm grid 0.24 / 0.16 mm would both
/// become 0.2 mm (before: hole == diameter).
#[test]
fn via_hole_stays_below_the_diameter_after_the_snap() {
    let (mut h, _dir) = harness("hole");
    let tenth = |v: i64| (v as f64 / mm(0.1) as f64).round() as i64 * mm(0.1);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let id = tr_ui::place::via(
        ed,
        Point::new(mm(30.0), mm(25.0)),
        None,
        Some(mm(0.24)),
        Some(mm(0.16)),
        tenth,
    );
    let v = ed.board.vias().get(id).unwrap();
    assert_eq!(v.diameter, mm(0.2));
    assert!(
        v.hole < v.diameter,
        "hole {} diameter {}",
        v.hole,
        v.diameter
    );
    assert_eq!(
        v.hole,
        mm(0.1),
        "the largest grid length below the diameter"
    );
}

/// A track width typed on a KiCad board is a whole number of nanometres (0.25 mm = 25 000 000, no whole number of
/// 1e-4 mil); Place › Line on the PcbDoc with that default puts the track on the file grid, and File › Save writes the
/// board (before: the writer's self-check refused the width – "file not replaced").
#[test]
fn a_track_width_from_a_kicad_board_is_put_on_the_pcbdoc_grid() {
    let (mut h, dir) = harness("width");
    assert_ne!(mm(0.25) % 254, 0);
    h.state_mut().board_defaults.track_width = Some(mm(0.25));
    let tracks0 = board(&h).tracks().len();
    h.state_mut().tool = Some(Tool::BoardTrack(Vec::new(), None));
    click(&mut h, 25.0, 3.0);
    click(&mut h, 35.0, 3.0);
    h.key_press(egui::Key::Escape);
    h.run();
    let b = board(&h);
    assert!(b.tracks().len() > tracks0, "a track placed");
    let t = b.tracks().iter().last().unwrap();
    assert_eq!(
        t.width % 254,
        0,
        "width {} is on the 1e-4 mil grid",
        t.width
    );
    assert!(near(t.width, mm(0.25)));
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    assert!(
        !h.state()
            .messages
            .iter()
            .any(|m| m.contains("self-check") || m.contains("not replaced")),
        "{:?}",
        h.state().messages
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert!(
        back.tracks().iter().any(|x| x.width == t.width),
        "the track is in the saved file"
    );
}

/// The rules editor's summary describes rule kinds that have no editable value fields (before: an empty Attributes
/// cell) with the same sentence MCP get_rules gives.
#[test]
fn rules_editor_summary_describes_every_rule_kind() {
    use tr_model::RuleType;
    use tr_ui::rules_editor::WorkRule;
    let rec = |kind: &str, extra: &[(&str, &str)]| -> Vec<(String, String)> {
        let mut r = vec![
            ("RULEKIND".to_string(), kind.to_string()),
            ("NAME".to_string(), kind.to_string()),
        ];
        r.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        r
    };
    for (kind, extra) in [
        ("UnConnectedPin", vec![]),
        ("ModifiedPolygon", vec![]),
        ("SilkToBoardRegion", vec![]),
        ("Length", vec![("MINLIMIT", "1mm"), ("MAXLIMIT", "20mm")]),
        ("MatchedLengths", vec![("TOLERANCE", "1mm")]),
        ("SMDNeckDown", vec![("PERCENT", "50")]),
    ] {
        let raw = rec(kind, &extra);
        let w = WorkRule {
            key: 1,
            id: None,
            ty: RuleType::from_kind(kind),
            ordinal: None,
            raw: raw.clone(),
            original: None,
            deleted: false,
            fixed: None,
        };
        let got = w.attributes(false, &[]);
        assert!(!got.is_empty(), "{kind}: empty Attributes");
        let want = tr_ui::rule_value(&tr_model::rule_record::kind_of(&raw, &[]));
        assert!(
            got == want || !tr_model::rule_fields::fields(&w.ty).is_empty(),
            "{kind}: {got:?} vs {want:?}"
        );
    }
}
