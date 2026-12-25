//! A thermal spoke is whole or not there (Q-449): 8 synthetic boards of 12 lands poured by RefEDA, read from the stored
//! copper. The expected answers are the measured ones; the copper is asked point by point.

use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::shape::{Poly, Pt, Shape as Geo};
use tr_model::*;

/// A land of 40 mil at the origin, spokes of `spoke` mil at 0, 90, 180 and 270°, air gap 10 mil, clearance 10 mil, and
/// what else stands on the board.
struct Case {
    spoke: f64,
    /// Neck limit in mil, 0 = necks stay.
    neck: f64,
    round: bool,
    /// A track of another net in mil: ends and width.
    track: ((f64, f64), (f64, f64), f64),
    net: Option<&'static str>,
    /// Number of spokes and the angle of the first one.
    spokes: (u8, f64),
    /// The right edge of the polygon in mil.
    edge: f64,
    /// Pour over tracks of the same net (the choice of a polygon drawn by hand).
    pour_over: bool,
    /// A rectangle cut out of the polygon: x0, y0, x1, y1 in mil.
    cutout: Option<[f64; 4]>,
}

impl Default for Case {
    /// Four spokes at 0, 90, 180 and 270° and nothing near them.
    fn default() -> Self {
        Case {
            spoke: 10.0,
            neck: 5.0,
            round: false,
            track: across(false, 60.0),
            net: Some("SIG"),
            spokes: (4, 0.0),
            edge: 400.0,
            pour_over: false,
            cutout: None,
        }
    }
}

const HALF: f64 = 20.0;
const GAP: f64 = 10.0;
/// Where the hole around the track of 6 mil ends, from its axis: 13 mil / cos(180°/16), as measured. All distances to
/// a spoke count from there.
const SIDE: f64 = 13.2547;

/// The outer edge of the gap on the axis of a spoke; a round one has 24 corners, one on the axis.
fn gap_end(round: bool) -> f64 {
    if round {
        30.2588
    } else {
        HALF + GAP
    }
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(500.0 + x), mil(500.0 + y))
}

/// Relief connect: spoke width, their number, the angle and the air gap (mil).
fn relief_rule(spoke: f64, n: u8, angle: u8, gap: f64) -> Vec<(String, String)> {
    let rule = format!(
        "RULEKIND=PolygonConnect|NAME=pc|PRIORITY=1|CONNECTSTYLE=Relief|RELIEFCONDUCTORWIDTH={spoke}mil|\
         RELIEFENTRIES={n}|POLYGONRELIEFANGLE={angle} Angle|AIRGAPWIDTH={gap}mil",
    );
    let pairs = rule.split('|').map(|e| {
        let (k, v) = e.split_once('=').unwrap();
        (k.to_string(), v.to_string())
    });
    pairs.collect()
}

fn board(case: &Case) -> (BoardBuilder, PolygonId, TrackId) {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(
        Point::ORIGIN,
        Point::new(mil(1000.0), mil(1000.0)),
    ));
    let gnd = b.net("GND");
    let angle = if case.spokes.1 == 45.0 { 45 } else { 90 };
    b.add_rule_record(None, relief_rule(case.spoke, case.spokes.0, angle, GAP));
    let gap = RuleKind::Clearance { gap: mil(10.0) };
    b.add_rule("Clearance", 1, Scope::All, Scope::All, gap);
    let size = mil(2.0 * HALF);
    let land = if case.round {
        PadShape::round(size)
    } else {
        PadShape::rect(size, size)
    };
    b.add_smd_pad(None, "1", at(0.0, 0.0), Layer::Copper(0), land, Some(gnd));
    let net = case.net.map(|n| b.net(n));
    let ((x0, y0), (x1, y1), w) = case.track;
    let t = b.add_track(Layer::Copper(0), at(x0, y0), at(x1, y1), mil(w), net);
    let area = Contour::rect(Rect::new(at(-400.0, -400.0), at(case.edge, 400.0)));
    let settings = PourSettings {
        min_neck: mil(case.neck),
        pour_over_same_net: case.pour_over,
        ..PourSettings::default()
    };
    if let Some([x0, y0, x1, y1]) = case.cutout {
        let hole = Contour::rect(Rect::new(at(x0, y0), at(x1, y1)));
        let hole = Shape {
            outer: hole,
            holes: Vec::new(),
        };
        b.add_region(Layer::Copper(0), hole, RegionKind::PolygonCutout, None);
    }
    let id = b.add_polygon("P", Layer::Copper(0), area, Some(gnd), settings);
    (b, id, t)
}

fn copper(fill: &[Shape], x: f64, y: f64) -> bool {
    let p = at(x, y);
    fill.iter().any(|s| {
        let ring = |c: &Contour| c.flatten(mil(0.01));
        let area = Poly {
            outer: ring(&s.outer),
            holes: s.holes.iter().map(ring).collect(),
        };
        tr_geom::dist::contains_point(&Geo::Polygon(area), Pt::new(p.x, p.y))
    })
}

/// Which spokes are there, from the first one on (for the four usual ones: right, up, left, down). Every spoke must be
/// whole or gone: nine points of the gap agree.
fn spokes(fill: &[Shape], case: &Case, what: &str) -> Vec<bool> {
    let (n, first) = case.spokes;
    let one = |k: u8| {
        let (uy, ux) = (first + 360.0 * f64::from(k) / f64::from(n))
            .to_radians()
            .sin_cos();
        let half = case.spoke / 2.0 - 0.3;
        // a round gap ends nearer to the land beside the axis
        let bow = |s: f64| match case.round {
            true => HALF + GAP - ((HALF + GAP).powi(2) - s * s).sqrt(),
            false => 0.0,
        };
        let points = [0.5, GAP / 2.0, GAP - 0.5].map(|d| {
            [-half, 0.0, half].map(|s| {
                let along = HALF + d - bow(s);
                copper(fill, along * ux - s * uy, along * uy + s * ux)
            })
        });
        let there = points.iter().flatten().filter(|c| **c).count();
        assert!(there == 0 || there == 9, "{what}: spoke {k}: {points:?}");
        there == 9
    };
    (0..n).map(one).collect()
}

fn pour(case: &Case, what: &str) -> Vec<bool> {
    let (b, id, _) = board(case);
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    // the same copper whatever the tiles
    let answers = [2000.0, 130.0, 47.0].map(|tile| {
        let mut cache = PourCache::new(mil(tile));
        let fill = cache.pour(&g, b.board(), id, &rule).unwrap();
        let found = spokes(&fill, case, what);
        let report = cache.thermal_report(&g, id);
        let connected = found.iter().filter(|s| **s).count();
        assert_eq!(usize::from(report[0].connected), connected, "{what}");
        found
    });
    assert!(
        answers.iter().all(|a| *a == answers[0]),
        "{what}: {answers:?}"
    );
    answers[0].clone()
}

/// A track along the upper side of the right spoke, its isolation `into` mil inside the spoke.
fn beside(spoke: f64, into: f64) -> ((f64, f64), (f64, f64), f64) {
    let y = spoke / 2.0 - into + SIDE;
    ((HALF + 5.0, y), (HALF + 100.0, y), 6.0)
}

/// A track across the right spoke that leaves a strip of copper of `strip` mil behind the gap.
fn across(round: bool, strip: f64) -> ((f64, f64), (f64, f64), f64) {
    let x = gap_end(round) + strip + SIDE;
    ((x, -150.0), (x, 150.0), 6.0)
}

const ALL: [bool; 4] = [true; 4];
const RIGHT_GONE: [bool; 4] = [false, true, true, true];

#[test]
fn an_isolation_that_reaches_into_a_spoke_removes_all_of_it() {
    for round in [false, true] {
        for neck in [0.0, 5.0] {
            for net in [Some("SIG"), Some("GND"), None] {
                for (into, want) in [
                    (-0.21, ALL),
                    (0.01, RIGHT_GONE),
                    (1.0, RIGHT_GONE),
                    (4.0, RIGHT_GONE),
                    (9.0, RIGHT_GONE),
                ] {
                    let case = Case {
                        neck,
                        round,
                        track: beside(10.0, into),
                        net,
                        ..Case::default()
                    };
                    let what = format!("round {round}, neck {neck}, {net:?}, {into} mil inside");
                    assert_eq!(pour(&case, &what), want, "{what}");
                }
            }
        }
    }
}

#[test]
fn a_spoke_goes_when_the_copper_behind_the_gap_is_a_removed_neck() {
    for round in [false, true] {
        for (spoke, neck, strip, want) in [
            (10.0, 5.0, 4.9, RIGHT_GONE),
            (10.0, 5.0, 5.1, ALL),
            (10.0, 8.0, 7.9, RIGHT_GONE),
            (10.0, 8.0, 8.1, ALL),
            (6.0, 5.0, 4.9, RIGHT_GONE),
            (6.0, 5.0, 5.1, ALL),
            (10.0, 0.0, 4.9, ALL),
            // wide spokes: copper need not go on for half the width, but it has to start on every line along them
            (14.0, 5.0, 4.5, RIGHT_GONE),
            (14.0, 5.0, 4.9, RIGHT_GONE),
            (14.0, 5.0, 5.1, ALL),
            (14.0, 5.0, 5.5, ALL),
            (14.0, 5.0, 10.0, ALL),
            (14.0, 0.0, 4.5, ALL),
        ] {
            let case = Case {
                spoke,
                neck,
                round,
                track: across(round, strip),
                ..Case::default()
            };
            let what = format!("round {round}, spoke {spoke}, neck {neck}, strip {strip}");
            assert_eq!(pour(&case, &what), want, "{what}");
        }
    }
}

/// A track that moves towards the spoke and away again: the pour kept up to date is the fresh pour at every step.
#[test]
fn an_edit_that_takes_or_gives_a_spoke_repours_all_of_it() {
    let case = Case::default();
    let (mut b, id, t) = board(&case);
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let mut cache = PourCache::new(mil(47.0));
    cache.pour(&g, b.board(), id, &rule).unwrap();
    for strip in [5.1, 4.9, 60.0, 4.9, 5.1, 2.0, 60.0] {
        let old = g.get(t.0).unwrap().bbox();
        let ((x0, y0), (x1, y1), _) = across(false, strip);
        let tr = b.track_mut(t).unwrap();
        (tr.start, tr.end) = (at(x0, y0), at(x1, y1));
        g = from_model(b.board());
        let new = g.get(t.0).unwrap().bbox();
        cache.update(&mut g, &mut b, &rule, &[old, new]);
        let live = b.board().polygon(id).unwrap().fill.clone().unwrap();
        let fresh = PourCache::new(mil(47.0))
            .pour(&g, b.board(), id, &rule)
            .unwrap();
        assert_eq!(live, fresh, "strip {strip}");
        let want = if strip < 5.0 { RIGHT_GONE } else { ALL };
        assert_eq!(spokes(&fresh, &case, "edit"), want, "strip {strip}");
    }
}

#[test]
fn the_edge_of_the_polygon_counts_like_an_isolation() {
    for round in [false, true] {
        for (behind, want) in [
            (-5.0, RIGHT_GONE),
            (4.9, RIGHT_GONE),
            (5.1, ALL),
            (30.0, ALL),
            // the edge deep in the gap, farther from its end than the neck limit
            (-9.0, RIGHT_GONE),
            (-9.9, RIGHT_GONE),
        ] {
            let case = Case {
                round,
                edge: gap_end(round) + behind,
                ..Case::default()
            };
            let what = format!("round {round}, {behind} mil behind the gap");
            assert_eq!(pour(&case, &what), want, "{what}");
        }
    }
}

/// Spokes at 45°, and two spokes: only the one that is hit goes, and no other comes instead.
#[test]
fn other_spokes_follow_the_same_rule() {
    for (strip, first) in [(4.5, false), (5.5, true)] {
        // a track square to the first spoke
        let d = (gap_end(true) + strip + SIDE) * std::f64::consts::FRAC_1_SQRT_2;
        let case = Case {
            round: true,
            track: ((d - 80.0, d + 80.0), (d + 80.0, d - 80.0), 6.0),
            spokes: (4, 45.0),
            ..Case::default()
        };
        let what = format!("45 degrees, strip {strip}");
        assert_eq!(pour(&case, &what), [first, true, true, true], "{what}");
        let case = Case {
            track: across(false, strip),
            spokes: (2, 0.0),
            ..Case::default()
        };
        let what = format!("two spokes, strip {strip}");
        assert_eq!(pour(&case, &what), [first, true], "{what}");
    }
}

/// The land's own track over a spoke, and a track of the net across the copper behind one: poured over they change
/// nothing, else they are cleared like another net and the spoke goes.
#[test]
fn a_track_of_the_same_net_takes_a_spoke_only_when_the_pour_avoids_it() {
    for track in [((0.0, 0.0), (120.0, 0.0), 6.0), across(false, 2.0)] {
        for (pour_over, want) in [(true, ALL), (false, RIGHT_GONE)] {
            let case = Case {
                track,
                net: Some("GND"),
                pour_over,
                ..Case::default()
            };
            let (b, id, _) = board(&case);
            let g = from_model(b.board());
            let rule = ModelClearance::new(b.board());
            let fill = PourCache::new(mil(130.0)).pour(&g, b.board(), id, &rule);
            let what = format!("pour over {pour_over}, {track:?}");
            assert_eq!(spokes(&fill.unwrap(), &case, &what), want, "{what}");
        }
    }
}

/// The edge of a cut-out counts itself, without a clearance.
#[test]
fn a_cut_out_of_the_polygon_takes_whole_spokes() {
    for round in [false, true] {
        let end = gap_end(round);
        for (what, cutout, want) in [
            (
                "4.9 mil behind",
                [end + 4.9, -40.0, end + 60.0, 40.0],
                RIGHT_GONE,
            ),
            ("5.1 mil behind", [end + 5.1, -40.0, end + 60.0, 40.0], ALL),
            ("0.21 mil beside", [HALF + 1.0, 5.21, end + 1.0, 14.0], ALL),
            (
                "0.01 mil inside",
                [HALF + 3.0, 4.99, end - 3.0, 14.0],
                RIGHT_GONE,
            ),
            (
                "a slot in the middle",
                [HALF + 4.0, -1.0, HALF + 6.0, 1.0],
                RIGHT_GONE,
            ),
        ] {
            let case = Case {
                round,
                cutout: Some(cutout),
                ..Case::default()
            };
            let what = format!("round {round}, {what}");
            assert_eq!(pour(&case, &what), want, "{what}");
        }
    }
}

/// The hole of a track beside a spoke of a round land leaves a sharp corner at the gap. The neck removal cuts it, and
/// the spoke stands as its side still meets copper within half its width behind the gap.
#[test]
fn a_cut_corner_beside_a_spoke_leaves_it_whole() {
    for (neck, free) in [
        (5.0, 0.05),
        (5.0, 0.21),
        (5.0, 1.0),
        (5.0, 2.0),
        (5.0, 3.9),
        (8.0, 2.0),
        (8.0, 2.6),
        (8.0, 3.8),
    ] {
        let case = Case {
            neck,
            round: true,
            track: beside(10.0, -free),
            ..Case::default()
        };
        let what = format!("neck {neck}, {free} mil beside");
        assert_eq!(pour(&case, &what), ALL, "{what}");
    }
}

/// Random lands, tracks and polygon edges: a spoke is never narrowed or cut short, the tiles agree, the report counts
/// what is there, and a pour kept up to date is the fresh one.
/// Measured along the edge of an isolation that lies 0 to 3.9 mil above a spoke of 10 mil behind a round gap: a corner
/// between two short edges is cut farther out than the neck limit, so the spoke stands in two separate ranges.
#[test]
fn the_cut_of_a_sharp_corner_behind_a_round_gap_decides_as_measured() {
    let mut wrong = Vec::new();
    for (neck, stands) in [
        (8.0, [(1.05, 2.85), (3.05, 4.0)]),
        (10.0, [(2.55, 2.85), (9.0, 9.0)]),
    ] {
        for step in 0..40 {
            let above = f64::from(step) / 10.0;
            let y = 5.0 + above + SIDE;
            let case = Case {
                neck,
                round: true,
                track: ((-100.0, y), (100.0, y), 6.0),
                ..Case::default()
            };
            let want = stands.iter().any(|&(a, b)| above > a && above < b);
            let got = pour(&case, &format!("neck {neck}, {above} above the spoke"));
            // right, up, left, down
            if got != [want, false, want, true] {
                wrong.push((neck, above, got));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn random_boards_have_whole_spokes_only() {
    let mut s = 12345u64;
    let mut r = move |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s % n) as f64
    };
    let (mut gone, mut there) = (0, 0);
    for seed in 0..100 {
        let mut b = Board::builder(2, mm(1.6));
        b.outline_rect(Rect::new(
            Point::ORIGIN,
            Point::new(mil(1000.0), mil(1000.0)),
        ));
        let (gnd, sig) = (b.net("GND"), b.net("SIG"));
        let clear = RuleKind::Clearance {
            gap: mil(6.0 + r(8)),
        };
        b.add_rule("Clearance", 1, Scope::All, Scope::All, clear);
        let (w, gap) = (6.0 + r(8), 6.0 + r(8));
        b.add_rule_record(None, relief_rule(w, 4, 90, gap));
        let mut pads = Vec::new();
        let places = [
            (-150.0, -150.0),
            (150.0, -150.0),
            (0.0, 0.0),
            (-150.0, 150.0),
            (150.0, 150.0),
        ];
        for (x, y) in places {
            let (hx, hy) = (15.0 + r(15), 15.0 + r(15));
            let round = r(2) == 0.0;
            let hy = if round { hx } else { hy };
            let land = if round {
                PadShape::round(mil(2.0 * hx))
            } else {
                PadShape::rect(mil(2.0 * hx), mil(2.0 * hy))
            };
            b.add_smd_pad(None, "1", at(x, y), Layer::Copper(0), land, Some(gnd));
            pads.push((x, y, hx, hy));
        }
        let mut tracks = Vec::new();
        for _ in 0..8 {
            let (x, y) = (r(500) - 250.0, r(500) - 250.0);
            let (dx, dy) =
                [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, -1.0), (0.3, 1.0)][r(5) as usize];
            let l = 20.0 + r(120);
            let to = at(x + dx * l, y + dy * l);
            tracks.push(b.add_track(Layer::Copper(0), at(x, y), to, mil(6.0), Some(sig)));
        }
        let edge = 260.0 - r(110);
        let area = Contour::rect(Rect::new(at(-300.0, -300.0), at(edge, 300.0)));
        let settings = PourSettings {
            min_neck: mil(5.0),
            ..PourSettings::default()
        };
        let id = b.add_polygon("P", Layer::Copper(0), area, Some(gnd), settings);
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        // points of copper per spoke, of nine
        let look = |fill: &[Shape]| -> Vec<usize> {
            let mut out = Vec::new();
            for (x, y, hx, hy) in &pads {
                for (ux, uy, h) in [
                    (1.0, 0.0, hx),
                    (0.0, 1.0, hy),
                    (-1.0, 0.0, hx),
                    (0.0, -1.0, hy),
                ] {
                    let q = w / 2.0 - 0.8;
                    let points = [0.8, gap / 2.0, gap - 0.8].into_iter();
                    let points = points.flat_map(|d| [-q, 0.0, q].map(|s| (h + d, s)));
                    out.push(
                        points
                            .filter(|(d, s)| copper(fill, x + d * ux - s * uy, y + d * uy + s * ux))
                            .count(),
                    );
                }
            }
            out
        };
        let mut first: Option<Vec<usize>> = None;
        for tile in [3000.0, 130.0, 47.0] {
            let what = format!("board {seed} tile {tile}");
            let mut c = PourCache::new(mil(tile));
            let found = look(&c.pour(&g, b.board(), id, &rule).unwrap());
            assert!(
                found.iter().all(|n| [0, 9].contains(n)),
                "{what}: {found:?}"
            );
            let report = c.thermal_report(&g, id);
            let connected: usize = report.iter().map(|t| usize::from(t.connected)).sum();
            let whole = found.iter().filter(|n| **n == 9).count();
            assert_eq!(connected, whole, "{what}: {found:?}");
            assert_eq!(first.get_or_insert(found.clone()), &found, "{what}");
            there += whole;
            gone += found.len() - whole;
        }
        let mut c = PourCache::new(mil(47.0));
        let f = c.pour(&g, b.board(), id, &rule);
        b.polygon_mut(id).unwrap().fill = f;
        for step in 0..4 {
            let t = tracks[r(8) as usize];
            let old = g.get(t.0).unwrap().bbox();
            let d = Point::new(mil(r(81) - 40.0), mil(r(81) - 40.0));
            let tr = b.track_mut(t).unwrap();
            (tr.start, tr.end) = (tr.start + d, tr.end + d);
            g = from_model(b.board());
            let new = g.get(t.0).unwrap().bbox();
            c.update(&mut g, &mut b, &rule, &[old, new]);
            let live = b.board().polygon(id).unwrap().fill.clone().unwrap();
            let fresh = PourCache::new(mil(47.0)).pour(&g, b.board(), id, &rule);
            assert!(live == fresh.unwrap(), "board {seed} step {step}");
        }
    }
    assert!(gone > 300 && there > 3000, "{gone} gone, {there} there");
}
