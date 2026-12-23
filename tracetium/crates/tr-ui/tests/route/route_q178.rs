//! QUEUE Q-178 (regression test first): Interactive Routing never lays a new track over an existing track of the
//! same net on the same layer – a route that starts on a straight SIG track and runs along it, ends on it, runs back
//! over it or leaves it at a bend must leave the board without two same-net tracks lying on top of each other
//! (collinear and overlapping by more than a rounding step). Checked with loop removal on (the default) and off
//! (Shift+D).
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mm, to_refeda, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(g(mm(x)), g(mm(y)))
}

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-q178-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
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
    h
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

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

/// One straight SIG track on the top layer from (27, 28) to (38, 28) mm.
fn add_old(h: &mut Harness<'static, TracetiumApp>, width: f64) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let sig = ed.board.net_by_name("SIG").map(|n| n.id);
    ed.add_tracks(
        &[(
            tr_model::Layer::Copper(0),
            pt(27.0, 28.0),
            pt(38.0, 28.0),
            g(mm(width)),
            sig,
        )],
        "Place Track",
    );
    h.run();
}

fn start_routing(h: &mut Harness<'static, TracetiumApp>, keep_loops: bool) {
    h.state_mut().board_defaults.routing.keep_loops = keep_loops;
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(Point::new(mm(28.0), mm(28.0))));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
}

fn leave(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
}

/// Pairs of tracks of the same net on the same layer that lie on top of each other: both ends of one inside the
/// other's copper band (centre line distance at most half its width – a route on the snap grid next to the old
/// centre line counts) and overlapping along it by more than 10 µm. Returned as readable lines.
fn stacked(b: &tr_model::Board) -> Vec<String> {
    let t: Vec<&tr_model::Track> = b.tracks().iter().filter(|t| t.net.is_some()).collect();
    let mut out = Vec::new();
    let um = tr_model::units::UNITS_PER_UM as f64;
    let tol_len = 10.0 * um;
    let on_top = |p: &tr_model::Track, q: &tr_model::Track| -> Option<f64> {
        let (ax, ay) = (p.start.x as f64, p.start.y as f64);
        let (dx, dy) = (p.end.x as f64 - ax, p.end.y as f64 - ay);
        let len = (dx * dx + dy * dy).sqrt();
        if len < tol_len {
            return None;
        }
        let (ux, uy) = (dx / len, dy / len);
        let off = |x: i64, y: i64| ((x as f64 - ax) * uy - (y as f64 - ay) * ux).abs();
        let along = |x: i64, y: i64| (x as f64 - ax) * ux + (y as f64 - ay) * uy;
        let band = p.width as f64 / 2.0;
        if off(q.start.x, q.start.y) > band || off(q.end.x, q.end.y) > band {
            return None;
        }
        let (s, e) = (along(q.start.x, q.start.y), along(q.end.x, q.end.y));
        let overlap = s.max(e).min(len) - s.min(e).max(0.0);
        (overlap > tol_len).then_some(overlap)
    };
    for i in 0..t.len() {
        for j in i + 1..t.len() {
            let (p, q) = (t[i], t[j]);
            if p.net != q.net || p.layer != q.layer {
                continue;
            }
            if let Some(overlap) = on_top(p, q).or_else(|| on_top(q, p)) {
                let f = |v: i64| tr_model::units::to_mm(v);
                out.push(format!(
                    "({:.3},{:.3})-({:.3},{:.3}) and ({:.3},{:.3})-({:.3},{:.3}) overlap {:.3} mm",
                    f(p.start.x),
                    f(p.start.y),
                    f(p.end.x),
                    f(p.end.y),
                    f(q.start.x),
                    f(q.start.y),
                    f(q.end.x),
                    f(q.end.y),
                    overlap / tr_model::units::UNITS_PER_MM as f64
                ));
            }
        }
    }
    out
}

/// One route of clicks (the first starts the route) on the board with the old track (0.254 mm), then Esc Esc.
fn route(tag: &str, keep_loops: bool, clicks: &[(f64, f64)]) -> (tr_model::Board, Vec<String>) {
    let r = route_w(tag, keep_loops, clicks, 0.254);
    (r.0, r.1)
}

/// [`route`] with the old track `width` mm wide; also returns how many undo steps the route made.
fn route_w(
    tag: &str,
    keep_loops: bool,
    clicks: &[(f64, f64)],
    width: f64,
) -> (tr_model::Board, Vec<String>, usize) {
    let mut h = harness(tag);
    add_old(&mut h, width);
    let d0 = depth(&h);
    assert!(stacked(&board(&h)).is_empty(), "the sample starts clean");
    let n0 = board(&h).tracks().len();
    start_routing(&mut h, keep_loops);
    for (x, y) in clicks {
        click(&mut h, *x, *y);
    }
    leave(&mut h);
    let b = board(&h);
    assert!(
        b.tracks().len() >= n0.saturating_sub(1),
        "{tag}: copper did not vanish"
    );
    let msgs = h.state().messages.clone();
    let steps = depth(&h) - d0;
    (b, msgs, steps)
}

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth()
}

/// SIG tracks right of x = 26.9 mm as ((x0, y0), (x1, y1)) mm, rounded to µm, ends sorted.
fn sig(b: &tr_model::Board) -> Vec<((f64, f64), (f64, f64))> {
    let s = b.net_by_name("SIG").map(|n| n.id);
    let r = |v: i64| (tr_model::units::to_mm(v) * 1000.0).round() / 1000.0;
    let mut v: Vec<_> = b
        .tracks()
        .iter()
        .filter(|t| t.net == s && t.start.x.min(t.end.x) >= mm(26.9))
        .map(|t| {
            let (p, q) = ((r(t.start.x), r(t.start.y)), (r(t.end.x), r(t.end.y)));
            if p <= q {
                (p, q)
            } else {
                (q, p)
            }
        })
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

const CASES: [(&str, &[(f64, f64)]); 4] = [
    // starts on the track and runs along it to another point on it
    ("along", &[(28.0, 28.0), (36.0, 28.0)]),
    // starts on the track and runs back over it towards its start end
    ("back", &[(36.0, 28.0), (29.0, 28.0)]),
    // starts on the track; the 45° route to a point above it first runs along it, then turns up
    ("bend", &[(29.0, 28.0), (36.0, 30.0)]),
    // starts at the end of the track and goes along it past its other end
    ("past", &[(27.0, 28.0), (40.0, 28.0)]),
];

#[test]
fn a_route_along_an_existing_track_of_its_net_never_lies_on_top_of_it() {
    let mut bad = Vec::new();
    for (tag, clicks) in CASES {
        let (b, msgs) = route(tag, false, clicks);
        let s = stacked(&b);
        if !s.is_empty() {
            bad.push(format!("{tag}: stacked same-net tracks {s:?} {msgs:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn with_loop_removal_off_a_route_along_its_own_net_still_never_lies_on_top() {
    let mut bad = Vec::new();
    for (tag, clicks) in CASES {
        let (b, msgs) = route(&format!("keep-{tag}"), true, clicks);
        let s = stacked(&b);
        if !s.is_empty() {
            bad.push(format!(
                "{tag} (loops kept): stacked same-net tracks {s:?} {msgs:?}"
            ));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

fn diagonal(t: ((f64, f64), (f64, f64))) -> bool {
    let (dx, dy) = (t.1 .0 - t.0 .0, t.1 .1 - t.0 .1);
    dx > 1.0 && (dx - dy).abs() < 0.002
}

/// What is placed instead: the turn of a route that leaves the old track at a bend starts on it; a route past its
/// end continues from that end; a route that lies wholly on it places nothing and makes no undo step.
#[test]
fn what_remains_of_a_route_along_its_net_starts_where_the_old_track_ends() {
    let (b, _, steps) = route_w("rest-bend", true, &[(29.0, 28.0), (36.0, 30.0)], 0.254);
    assert_eq!(steps, 1);
    let v = sig(&b);
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!(v[0], ((27.0, 28.0), (38.0, 28.0)), "the old track whole");
    // the 45° turn starts on the old track (where the route's straight stretch along it ended) and heads for the
    // click (the head may stop short of it: the clearance band of other copper there)
    assert_eq!(v[1].0, (34.0, 28.0), "{v:?}");
    assert!(diagonal(v[1]), "{v:?}");
    let (b, _, steps) = route_w("rest-past", true, &[(27.0, 28.0), (40.0, 28.0)], 0.254);
    assert_eq!(steps, 1);
    let v = sig(&b);
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!(v[0], ((27.0, 28.0), (38.0, 28.0)));
    assert_eq!(
        v[1].0,
        (38.0, 28.0),
        "the new track continues from the old end: {v:?}"
    );
    let (b, msgs, steps) = route_w("rest-on", true, &[(28.0, 28.0), (36.0, 28.0)], 0.254);
    assert_eq!(steps, 0, "nothing placed, no undo step");
    assert_eq!(sig(&b), [((27.0, 28.0), (38.0, 28.0))]);
    assert!(
        msgs.iter().any(|m| m
            == "Interactive Routing: the route runs on copper of its net that is already there – nothing new placed"),
        "{msgs:?}"
    );
}

/// A new route WIDER than the old track keeps its width over the whole stretch: the old track is cut to what lies
/// outside it (one undo step), and still nothing lies on top of anything.
#[test]
fn a_wider_route_along_a_thin_track_of_its_net_cuts_the_thin_one() {
    let (b, msgs, steps) = route_w("wider", true, &[(29.0, 28.0), (36.0, 30.0)], 0.1);
    assert_eq!(steps, 1);
    let s = stacked(&b);
    assert!(s.is_empty(), "{s:?} {msgs:?}");
    let v = sig(&b);
    assert_eq!(v.len(), 4, "{v:?} {msgs:?}");
    assert_eq!(
        v[0],
        ((27.0, 28.0), (29.0, 28.0)),
        "old piece before the route: {v:?}"
    );
    assert_eq!(
        v[1],
        ((29.0, 28.0), (34.0, 28.0)),
        "the wide stretch: {v:?}"
    );
    assert_eq!(v[2].0, (34.0, 28.0), "the turn: {v:?}");
    assert!(diagonal(v[2]), "{v:?}");
    assert_eq!(
        v[3],
        ((34.0, 28.0), (38.0, 28.0)),
        "old piece after the route: {v:?}"
    );
    let thin = b
        .tracks()
        .iter()
        .filter(|t| tr_model::units::to_mm(t.width) < 0.11 && t.start.x.min(t.end.x) >= mm(26.9))
        .count();
    assert_eq!(thin, 2, "the old track's two outer pieces keep its width");
}

/// The sequence of the installed ui-script q178: loops kept (Shift+D); on the sample board's own SIG track
/// (630,600)–(1000,600) mil a route starts at (700,600) mil, is clicked at (900,600) mil (wholly on the track: nothing
/// new is placed) and then at (900,700) mil (the new stretch down from the track is placed) – nothing lies on top of the
/// old track.
#[test]
fn the_ui_script_sequence_on_the_sample_track_leaves_nothing_stacked() {
    let mut h = harness("sample-track");
    let mil = |v: f64| v * 0.0254;
    let d0 = depth(&h);
    start_routing(&mut h, true);
    click(&mut h, mil(700.0), mil(600.0));
    click(&mut h, mil(900.0), mil(600.0));
    assert_eq!(depth(&h), d0, "nothing placed by the click on the track");
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("nothing new placed")));
    click(&mut h, mil(900.0), mil(700.0));
    leave(&mut h);
    let b = board(&h);
    assert_eq!(depth(&h), d0 + 1, "one undo step: {:?}", h.state().messages);
    let s = stacked(&b);
    assert!(s.is_empty(), "{s:?}");
    let sig = b.net_by_name("SIG").map(|n| n.id);
    // (the clicks lie on the 0.1 mm snap grid: x 22.9 mm)
    let down = b
        .tracks()
        .iter()
        .filter(|t| t.net == sig && t.start.x == t.end.x && t.start.y.max(t.end.y) > mm(17.0))
        .count();
    assert_eq!(down, 1, "the stretch down from the track is placed");
}
