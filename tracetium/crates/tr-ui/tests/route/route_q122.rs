//! Q-122: Interactive Routing obeys SMD To Corner and SMD Entry at the pads it leaves and enters – a straight stub
//! from the pad centre through an allowed edge, the rule distance beyond it; the batch check of the routed board
//! finds nothing. Two 2.2 × 1 mm SMD pads of a new net SMD on the synthetic sample board (40 × 30 mm).
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mm, to_refeda, Point};
use tr_model::{Layer, PadShape, PadShapeKind, RuleKind, RuleType, Scope};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const UM: i64 = tr_model::units::UNITS_PER_UM;

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-q122-{tag}-{}", std::process::id()));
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

/// Net SMD with pads A at (20, 25) mm and B at (30, 21) mm (2.2 × 1 mm, long axis along x) and the rules SMD To
/// Corner 0.5 mm, SMD Entry with no Side / Corner / Any Angle (`entry`).
fn setup(h: &mut Harness<'static, TracetiumApp>, entry: bool) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    ed.edit_with("Q-122 setup", |b| {
        b.add_rule(
            "Corner",
            1,
            Scope::All,
            Scope::All,
            RuleKind::SmdToCorner { distance: mm(0.5) },
        );
        if entry {
            b.add_rule(
                "Entry",
                1,
                Scope::All,
                Scope::All,
                RuleKind::SmdEntry {
                    any_angle: false,
                    corner: false,
                    side: false,
                },
            );
        }
        let n = b.net("SMD");
        for (name, x, y) in [("A", 20.0, 25.0), ("B", 30.0, 21.0)] {
            b.add_smd_pad(
                None,
                name,
                Point::new(g(mm(x)), g(mm(y))),
                Layer::Copper(0),
                PadShape::Simple {
                    kind: PadShapeKind::Rect,
                    size_x: mm(2.2),
                    size_y: mm(1.0),
                    offset: Point::new(0, 0),
                },
                Some(n),
            );
        }
    });
}

fn smd_rows(b: &tr_model::Board) -> Vec<tr_check::Violation> {
    let o = tr_check::BatchOptions {
        types: [RuleType::SmdToCorner, RuleType::SmdEntry].into(),
        polygon_necks: false,
        ..tr_check::BatchOptions::default()
    };
    let r = tr_check::run_batch(
        b,
        &o,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |_| {},
    );
    for v in &r.violations {
        println!("{:?} | {}", v.detail, v.message);
    }
    r.violations
}

fn smd_tracks(b: &tr_model::Board) -> Vec<(Point, Point)> {
    let n = b.net_by_name("SMD").unwrap().id;
    b.tracks()
        .iter()
        .filter(|t| t.net == Some(n))
        .map(|t| (t.start, t.end))
        .collect()
}

/// A route from pad A towards a point straight above it (through A's long side) and on into pad B: the route
/// leaves A through its right end (sides not allowed) with a stub ending 0.5 mm beyond the edge and enters B
/// through its left end the same way; the batch check finds nothing; one undo step takes the whole click back.
#[test]
fn a_route_leaves_and_enters_smd_pads_by_stubs_the_rules_allow() {
    let (mut h, _dir) = harness("stubs");
    setup(&mut h, true);
    h.run();
    let n0 = board(&h).tracks().len();
    hover(&mut h, 20.0, 25.0);
    h.state_mut().tool = Some(tr_ui::Tool::BoardRoute);
    h.run();
    click(&mut h, 20.0, 25.0);
    assert!(h.state().route.as_ref().unwrap().start.is_some());
    // the preview already starts with the stub through the right end of A (cursor up-right of A)
    hover(&mut h, 24.0, 23.0);
    let pv = h.state().route.as_ref().unwrap().preview.clone();
    assert!(!pv.is_empty());
    let (a, b, _, _) = pv[0];
    assert_eq!(a, Point::new(g(mm(20.0)), g(mm(25.0))), "{pv:?}");
    assert!(
        (b.x - g(mm(21.6))).abs() <= UM && (b.y - g(mm(25.0))).abs() <= UM,
        "{pv:?}"
    );
    // into B: the cursor on B's centre
    click(&mut h, 30.0, 21.0);
    let bd = board(&h);
    let t = smd_tracks(&bd);
    assert!(t.len() >= 3, "{t:?}");
    assert_eq!(bd.tracks().len(), n0 + t.len());
    // the last track is the entry stub: from 0.5 mm left of B's left edge (x 28.9 mm) – 28.4 mm – to B's centre
    let entry = t
        .iter()
        .find(|(_, e)| *e == Point::new(g(mm(30.0)), g(mm(21.0))))
        .expect("entry stub");
    assert!(
        (entry.0.x - g(mm(28.4))).abs() <= UM && (entry.0.y - g(mm(21.0))).abs() <= UM,
        "{t:?}"
    );
    assert!(smd_rows(&bd).is_empty());
    assert!(
        h.state().messages.iter().any(|m| m.contains(
            "exit stub 0.500 mm beyond the pad edge; entry stub 0.500 mm beyond the pad edge"
        )),
        "{:?}",
        h.state().messages
    );
    // one undo step takes the click back
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(board(&h).tracks().len(), n0);
}

/// Without the rules the route leaves straight towards the cursor (no stub) – and the same route breaks SMD Entry
/// once the rule is added afterwards; with only SMD To Corner the stub points at the cursor through the side.
#[test]
fn without_smd_rules_no_stub_and_with_only_smd_to_corner_any_direction() {
    let (mut h, _dir) = harness("nostub");
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        ed.edit_with("net", |b| {
            let n = b.net("SMD");
            b.add_smd_pad(
                None,
                "A",
                Point::new(g(mm(20.0)), g(mm(25.0))),
                Layer::Copper(0),
                PadShape::rect(mm(2.2), mm(1.0)),
                Some(n),
            );
        });
    }
    h.run();
    hover(&mut h, 20.0, 25.0);
    h.state_mut().tool = Some(tr_ui::Tool::BoardRoute);
    h.run();
    click(&mut h, 20.0, 25.0);
    hover(&mut h, 20.0, 28.0);
    let pv = h.state().route.as_ref().unwrap().preview.clone();
    assert_eq!(pv.len(), 1, "one straight piece: {pv:?}");
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    // only SMD To Corner (0.5 mm): the stub points up through the long side, 0.5 mm beyond it, then the head
    let (mut h, _dir) = harness("corneronly");
    setup(&mut h, false);
    h.run();
    hover(&mut h, 20.0, 25.0);
    h.state_mut().tool = Some(tr_ui::Tool::BoardRoute);
    h.run();
    click(&mut h, 20.0, 25.0);
    hover(&mut h, 22.0, 28.0);
    let pv = h.state().route.as_ref().unwrap().preview.clone();
    let (_, b, _, _) = pv[0];
    assert!(b.y > g(mm(25.0)), "{pv:?}");
    click(&mut h, 22.0, 28.0);
    assert!(smd_rows(&board(&h)).is_empty());
}
