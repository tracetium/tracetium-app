//! Q-142 in the app: the sample's differential pair DP drawn as the user does it with Place › Line (each member from its
//! left pad; DP_P ends on pad P2, DP_N ends 1.5 mm further right on no pad – staggered ends, mismatch 1.83 mm), both members
//! selected, Tools › Gloss Selected: the pair is glossed AS A PAIR – ends kept, only 45° directions, the mismatch down to
//! at most one 45° bend-pair residue (RefEDA Item 6g: 16.568 mil = 0.421 mm), one undo step; a second Gloss changes
//! nothing. The same geometry is the installed ui-script `q142gloss`.
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mm, to_refeda, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
/// DP_P: pad P1 (6.4, 8.2) → (7.4, 8.2) → (7.7, 7.9) → (32.0, 7.9) → (32.3, 8.2) → pad P2 (33.0, 8.2) mm.
pub const Q142_P: [(f64, f64); 6] = [
    (6.4, 8.2),
    (7.4, 8.2),
    (7.7, 7.9),
    (32.0, 7.9),
    (32.3, 8.2),
    (33.0, 8.2),
];
/// DP_N: pad N1 (6.4, 6.6) → (7.4, 6.6) → (8.1, 7.3) → (33.6, 7.3) → free end (34.5, 6.6) mm.
pub const Q142_N: [(f64, f64); 5] = [(6.4, 6.6), (7.4, 6.6), (8.1, 7.3), (33.8, 7.3), (34.5, 6.6)];

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(g(mm(x)), g(mm(y)))
}

fn add(
    h: &mut Harness<'static, TracetiumApp>,
    net: &str,
    pts: &[(f64, f64)],
) -> Vec<tr_model::TrackId> {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let n = ed.board.net_by_name(net).map(|n| n.id);
    let segs: Vec<_> = pts
        .windows(2)
        .map(|s| {
            (
                tr_model::Layer::Copper(0),
                pt(s[0].0, s[0].1),
                pt(s[1].0, s[1].1),
                g(mm(0.254)),
                n,
            )
        })
        .collect();
    ed.add_tracks(&segs, "Place Line")
}

/// (length mm, all segments on 45° directions, end points) of the tracks of `net`.
fn member(b: &tr_model::Board, net: &str) -> (f64, bool, Vec<Point>) {
    let id = b.net_by_name(net).unwrap().id;
    let mut len = 0.0;
    let mut ok45 = true;
    let mut ends: Vec<Point> = Vec::new();
    for t in b.tracks().iter().filter(|t| t.net == Some(id)) {
        let (dx, dy) = ((t.end.x - t.start.x) as f64, (t.end.y - t.start.y) as f64);
        len += dx.hypot(dy) / tr_model::units::UNITS_PER_MM as f64;
        let k = dy.atan2(dx) / std::f64::consts::FRAC_PI_4;
        ok45 &= (k - k.round()).abs() < 1e-3;
        for p in [t.start, t.end] {
            if let Some(i) = ends.iter().position(|q| *q == p) {
                ends.remove(i);
            } else {
                ends.push(p);
            }
        }
    }
    ends.sort_by_key(|p| (p.x, p.y));
    (len, ok45, ends)
}

#[test]
fn place_line_pair_with_staggered_ends_is_glossed_as_a_pair() {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-q142-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let mut ids = add(&mut h, "DP_P", &Q142_P);
    ids.extend(add(&mut h, "DP_N", &Q142_N));
    h.run();
    let b0 = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone();
    let (p0, _, pe0) = member(&b0, "DP_P");
    let (n0, _, ne0) = member(&b0, "DP_N");
    eprintln!(
        "before P {p0:.4} N {n0:.4} mismatch {:.4} mm",
        (p0 - n0).abs()
    );
    {
        let p = h.state_mut().project.as_mut().unwrap();
        p.board_selection
            .insert(DOC.to_string(), ids.iter().map(|t| (*t).into()).collect());
    }
    let rep = h.state_mut().gloss_selected(DOC);
    eprintln!("summary: {}\nnotes: {:?}", rep.summary, rep.notes);
    h.run();
    let b1 = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone();
    let (p1, a1, pe1) = member(&b1, "DP_P");
    let (n1, b45, ne1) = member(&b1, "DP_N");
    let m = (p1 - n1).abs();
    eprintln!("after P {p1:.4} N {n1:.4} mismatch {m:.4} mm; 45 {a1} {b45}");
    for t in b1.tracks().iter() {
        eprintln!("  {:?} {:?} -> {:?}", t.net, t.start, t.end);
    }
    assert!(rep.changed > 0, "{}", rep.summary);
    assert_eq!((pe1, ne1), (pe0, ne0), "ends kept");
    assert!(a1 && b45, "only 45° directions");
    assert!(m <= 0.4208 + 0.001, "mismatch {m} mm");
    // a second Gloss changes nothing (RefEDA: stable)
    let rep2 = h.state_mut().gloss_selected(DOC);
    assert_eq!(rep2.changed, 0, "{}", rep2.summary);
}
