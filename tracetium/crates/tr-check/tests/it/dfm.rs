//! Manufacturability check (QUEUE Q-118): every check of phase 1 with a board over the limit and one at the
//! limit, the warning band, a missing key, the profile files and what the run must leave alone.

use crate::common;

use common::{empty_board, p, MM, UM};
use std::sync::atomic::AtomicBool;
use tr_check::dfm::{
    bundled_files, bundled_profiles, check_board, load_profiles, run, CheckState, DfmCheck,
    DfmResult, Limit, Limits, Number, Profile,
};
use tr_check::Severity;
use tr_model::{
    Board, BoardBuilder, Contour, Coord, Expansion, Hole, Layer, PadShape, Point, PourSettings,
    Range3, Rect, RuleKind, RuleType, Scope, Shape, Side,
};

const TOP: Layer = Layer::Copper(0);
const SILK: Layer = Layer::Overlay(Side::Top);

fn lim(min_um: i64) -> Option<Limit> {
    Some(Limit {
        min: min_um * UM,
        recommended: None,
        unverified: false,
    })
}

fn band(min_um: i64, rec_um: i64) -> Option<Limit> {
    Some(Limit {
        min: min_um * UM,
        recommended: Some(rec_um * UM),
        unverified: false,
    })
}

fn profile(limits: Limits) -> Profile {
    Profile {
        id: "test".into(),
        name: "Test maker".into(),
        process: "standard 2-layer".into(),
        copper_layers: vec![2],
        thickness_mm: vec![1.6],
        verified: Some("2026-11-17".into()),
        capability_page: None,
        note: String::new(),
        limits,
        user: false,
    }
}

fn check(b: &Board, limits: Limits) -> DfmResult {
    let r = run(b, &profile(limits), &AtomicBool::new(false), &mut |_| {});
    assert!(!r.cancelled);
    r
}

fn of(r: &DfmResult, c: DfmCheck) -> Vec<&tr_check::Violation> {
    r.findings
        .iter()
        .filter(|f| f.check == c)
        .map(|f| &f.violation)
        .collect()
}

/// Acceptance 1: one track under the limit = exactly one Error, on the track's layer, at the track.
#[test]
fn one_thin_track_is_exactly_one_error_on_its_layer_at_the_track() {
    let mut b = empty_board();
    let (a, n) = (b.net("A"), b.net("B"));
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
    let thin = b.add_track(
        Layer::Copper(1),
        p(5_000, 9_000),
        p(10_000, 9_000),
        100 * UM,
        Some(n),
    );
    let r = check(
        &b.build(),
        Limits {
            track_width: lim(127),
            ..Default::default()
        },
    );
    assert_eq!(r.findings.len(), 1, "{:?}", r.findings);
    let f = &r.findings[0];
    assert_eq!(f.check, DfmCheck::TrackWidth);
    let v = &f.violation;
    assert_eq!(v.severity, Severity::Error);
    assert_eq!(v.layer, Some(Layer::Copper(1)));
    assert_eq!(v.objects, vec![thin.into()]);
    assert_eq!((v.actual, v.required), (Some(100 * UM), Some(127 * UM)));
    assert!(
        (5_000 * UM..=10_000 * UM).contains(&v.at.x) && (v.at.y - 9_000 * UM).abs() <= 50 * UM,
        "{:?}",
        v.at
    );
    assert!(
        v.message
            .starts_with("Track width: 0.100 mm < 0.127 mm at "),
        "{}",
        v.message
    );
    assert_eq!(v.rule_name, "DFM Track width");
    assert_eq!((r.errors(), r.warnings()), (1, 0));
    // the summary: one row per check; only Track width ran
    assert_eq!(r.summary.len(), DfmCheck::ALL.len());
    let row = r
        .summary
        .iter()
        .find(|s| s.check == DfmCheck::TrackWidth)
        .unwrap();
    assert_eq!(
        (row.state, row.errors, row.warnings),
        (CheckState::Checked, 1, 0)
    );
    assert_eq!(row.limit.0, "0.127 mm");
    assert_eq!(r.checked_names(CheckState::Checked), vec!["Track width"]);
    assert_eq!(r.checked_names(CheckState::NoLimit).len(), 14);
    // at the limit: nothing
    let mut b = empty_board();
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 127 * UM, None);
    assert!(check(
        &b.build(),
        Limits {
            track_width: lim(127),
            ..Default::default()
        }
    )
    .findings
    .is_empty());
}

#[test]
fn between_minimum_and_recommended_is_a_warning_and_says_so() {
    let mut b = empty_board();
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 130 * UM, None);
    b.add_track(TOP, p(5_000, 9_000), p(10_000, 9_000), 100 * UM, None);
    b.add_track(TOP, p(5_000, 13_000), p(10_000, 13_000), 150 * UM, None);
    let r = check(
        &b.build(),
        Limits {
            track_width: band(127, 150),
            ..Default::default()
        },
    );
    let v = of(&r, DfmCheck::TrackWidth);
    assert_eq!(v.len(), 2);
    // errors first
    assert_eq!(v[0].severity, Severity::Error);
    assert_eq!(v[0].actual, Some(100 * UM));
    // an error names the minimum, not the recommended value the engine ran with
    assert_eq!(v[0].required, Some(127 * UM));
    assert!(
        v[0].message
            .starts_with("Track width: 0.100 mm < 0.127 mm at "),
        "{}",
        v[0].message
    );
    assert_eq!(v[1].severity, Severity::Warning);
    assert_eq!(v[1].actual, Some(130 * UM));
    assert!(
        v[1].message.contains("0.130 mm < 0.150 mm")
            && v[1].message.ends_with(
                "– the maker can build it (minimum 0.127 mm), below the recommended value"
            ),
        "{}",
        v[1].message
    );
    assert_eq!((r.errors(), r.warnings()), (1, 1));
    let row = &r.summary[0];
    assert_eq!(
        (row.limit.0.as_str(), row.limit.1.as_str()),
        ("0.127 mm", "0.150 mm")
    );
}

#[test]
fn copper_clearance_and_copper_to_the_board_edge() {
    let two = |gap_um: i64| {
        let mut b = empty_board();
        let (a, n) = (b.net("A"), b.net("B"));
        b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
        b.add_track(
            TOP,
            p(5_000, 5_200 + gap_um),
            p(10_000, 5_200 + gap_um),
            200 * UM,
            Some(n),
        );
        b.build()
    };
    let l = || Limits {
        clearance: lim(127),
        ..Default::default()
    };
    let r = check(&two(100), l());
    let v = of(&r, DfmCheck::Clearance);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].severity, Severity::Error);
    assert_eq!(v[0].layer, Some(TOP));
    assert_eq!(v[0].objects.len(), 2);
    assert!(
        v[0].message
            .starts_with("Copper clearance: 0.100 mm < 0.127 mm between "),
        "{}",
        v[0].message
    );
    assert!(check(&two(127), l()).findings.is_empty());
    // the same net is not a clearance finding
    let mut b = empty_board();
    let a = b.net("A");
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
    b.add_track(TOP, p(5_000, 5_250), p(10_000, 5_250), 200 * UM, Some(a));
    assert!(check(&b.build(), l()).findings.is_empty());

    // board edge: the outline is (0,0)-(60,40) mm; a track whose edge is 100 µm from it
    let edge = |y_um: i64| {
        let mut b = empty_board();
        b.add_track(TOP, p(25_000, y_um), p(30_000, y_um), 200 * UM, None);
        b.build()
    };
    let l = || Limits {
        copper_to_edge: lim(200),
        ..Default::default()
    };
    let r = check(&edge(200), l());
    let v = of(&r, DfmCheck::CopperToEdge);
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message
            .starts_with("Copper to board edge: 0.100 mm < 0.200 mm"),
        "{}",
        v[0].message
    );
    assert!(check(&edge(300), l()).findings.is_empty());
}

#[test]
fn copper_near_a_cut_out_is_a_board_edge_finding() {
    let mut b = empty_board();
    b.add_cutout(Contour::rect(Rect::new(
        p(20_000, 20_000),
        p(22_000, 26_000),
    )));
    b.add_track(TOP, p(18_000, 19_800), p(24_000, 19_800), 200 * UM, None);
    let r = check(
        &b.build(),
        Limits {
            copper_to_edge: lim(200),
            ..Default::default()
        },
    );
    assert_eq!(of(&r, DfmCheck::CopperToEdge).len(), 1, "{:?}", r.findings);
}

#[test]
fn drill_size_annular_ring_hole_to_hole_and_aspect_ratio() {
    let via = |dia_um: i64, hole_um: i64| {
        let mut b = empty_board();
        let a = b.net("A");
        b.add_via(p(10_000, 10_000), dia_um * UM, hole_um * UM, Some(a));
        b.build()
    };
    // drill: 0.2 mm hole under a 0.3 mm limit; 7 mm over the largest drill
    let l = || Limits {
        drill: lim(300),
        drill_max: Some(6300 * UM),
        ..Default::default()
    };
    let r = check(&via(800, 200), l());
    let v = of(&r, DfmCheck::Drill);
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message
            .starts_with("Drill size: 0.200 mm < 0.300 mm at "),
        "{}",
        v[0].message
    );
    assert_eq!(v[0].at, p(10_000, 10_000));
    assert!(check(&via(800, 300), l()).findings.is_empty());
    let r = check(&via(9_000, 7_000), l());
    let v = of(&r, DfmCheck::Drill);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].severity, Severity::Error);
    assert!(
        v[0].message.contains("7.000 mm > 6.300 mm"),
        "{}",
        v[0].message
    );
    assert_eq!(r.summary[3].limit.0, "0.300 mm … 6.300 mm");
    // a recommended drill: the hole between the two is a warning
    let r = check(
        &via(800, 250),
        Limits {
            drill: band(200, 300),
            ..Default::default()
        },
    );
    assert_eq!(of(&r, DfmCheck::Drill)[0].severity, Severity::Warning);

    // annular ring: (0.5 − 0.3) / 2 = 0.1 mm under 0.13 mm
    let l = || Limits {
        annular_ring: lim(130),
        ..Default::default()
    };
    let r = check(&via(500, 300), l());
    let v = of(&r, DfmCheck::AnnularRing);
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message
            .starts_with("Annular ring: 0.100 mm < 0.130 mm at "),
        "{}",
        v[0].message
    );
    assert!(check(&via(560, 300), l()).findings.is_empty());
    // a through pad counts too
    let mut b = empty_board();
    b.add_th_pad(
        None,
        "1",
        p(10_000, 10_000),
        PadShape::round(1_000 * UM),
        Hole::round(900 * UM, true),
        None,
    );
    assert_eq!(of(&check(&b.build(), l()), DfmCheck::AnnularRing).len(), 1);

    // hole to hole: two 0.3 mm holes 0.4 mm apart centre to centre = 0.1 mm wall to wall
    let pair = |dx_um: i64| {
        let mut b = empty_board();
        let a = b.net("A");
        b.add_via(p(10_000, 10_000), 600 * UM, 300 * UM, Some(a));
        b.add_via(p(10_000 + dx_um, 10_000), 600 * UM, 300 * UM, Some(a));
        b.build()
    };
    let l = || Limits {
        hole_to_hole: lim(254),
        ..Default::default()
    };
    let r = check(&pair(400), l());
    let v = of(&r, DfmCheck::HoleToHole);
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message
            .starts_with("Hole to hole: 0.100 mm < 0.254 mm"),
        "{}",
        v[0].message
    );
    // a hole is in every layer: no layer, no layer name in the text
    assert_eq!(v[0].layer, None);
    assert!(!v[0].message.contains(" on Top Layer"), "{}", v[0].message);
    assert!(check(&pair(560), l()).findings.is_empty());

    // aspect ratio: a 1.6 mm board; 10 : 1 allows 0.16 mm
    let l = || Limits {
        aspect_ratio: Some(Number {
            value: 10.0,
            unverified: false,
        }),
        ..Default::default()
    };
    let r = check(&via(500, 150), l());
    let v = of(&r, DfmCheck::AspectRatio);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].severity, Severity::Error);
    assert_eq!(v[0].layer, None);
    assert_eq!(
        v[0].message.split(" at ").next().unwrap(),
        "Hole aspect ratio: 10.7 : 1 (1.600 mm board ÷ 0.150 mm hole) > 10 : 1"
    );
    assert_eq!(
        (v[0].actual, v[0].required),
        (Some(150 * UM), Some(160 * UM))
    );
    assert!(check(&via(500, 160), l()).findings.is_empty());
    assert_eq!(r.summary[4].limit.0, "10 : 1 at most");
    // a plated pad hole counts, an unplated one and a blind via do not
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(60_000, 40_000)));
    b.add_th_pad(
        None,
        "1",
        p(10_000, 10_000),
        PadShape::round(1_000 * UM),
        Hole::round(100 * UM, true),
        None,
    );
    b.add_th_pad(
        None,
        "2",
        p(20_000, 10_000),
        PadShape::round(1_000 * UM),
        Hole::round(100 * UM, false),
        None,
    );
    b.add_via_span(p(30_000, 10_000), 500 * UM, 100 * UM, 0, 1, None);
    let mut pr = profile(l());
    pr.copper_layers = vec![4];
    let r = run(&b.build(), &pr, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(
        of(&r, DfmCheck::AspectRatio).len(),
        1,
        "{:?}",
        r.findings
            .iter()
            .map(|f| &f.violation.message)
            .collect::<Vec<_>>()
    );
}

/// Q-244: a via-specific annular ring limit splits the check: vias are measured against the via value, through
/// pads against the PTH value; the PTH warning band stays and two scoped rules raise no batch warning.
#[test]
fn via_annular_ring_limits_vias_apart_from_through_pads() {
    let l = || Limits {
        annular_ring: band(180, 250),
        via_annular_ring: band(50, 75),
        ..Default::default()
    };
    let via = |dia_um: i64, hole_um: i64| {
        let mut b = empty_board();
        let a = b.net("A");
        b.add_via(p(10_000, 10_000), dia_um * UM, hole_um * UM, Some(a));
        b.build()
    };
    // 0.45 / 0.30 via = 0.075 mm ring: at the via recommended value, not the PTH minimum – passes
    assert!(check(&via(450, 300), l()).findings.is_empty());
    // 0.42 / 0.30 via = 0.060 mm ring: buildable, but below the recommendation.
    let r = check(&via(420, 300), l());
    let v = of(&r, DfmCheck::AnnularRing);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Warning);
    assert_eq!(v[0].actual, Some(60 * UM));
    assert_eq!(v[0].required, Some(75 * UM));
    assert!(
        v[0].message
            .starts_with("Annular ring: 0.060 mm < 0.075 mm at ")
            && v[0].message.ends_with(
                "– the maker can build it (minimum 0.050 mm), below the recommended value"
            ),
        "{}",
        v[0].message
    );
    assert_eq!((r.errors(), r.warnings()), (0, 1));
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    // 0.24 / 0.15 via = 0.045 mm ring: under the via minimum, names 0.050 mm
    let r = check(&via(240, 150), l());
    let v = of(&r, DfmCheck::AnnularRing);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Error);
    assert!(
        v[0].message
            .starts_with("Annular ring: 0.045 mm < 0.050 mm at "),
        "{}",
        v[0].message
    );
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    // a 1.00 / 0.90 through pad = 0.05 mm ring: the PTH minimum, names 0.180 mm
    let mut b = empty_board();
    b.add_th_pad(
        None,
        "1",
        p(10_000, 10_000),
        PadShape::round(1_000 * UM),
        Hole::round(900 * UM, true),
        None,
    );
    let r = check(&b.build(), l());
    let v = of(&r, DfmCheck::AnnularRing);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Error);
    assert!(
        v[0].message
            .starts_with("Annular ring: 0.050 mm < 0.180 mm at "),
        "{}",
        v[0].message
    );
    // the PTH warning band stays: a 0.23 mm ring is a warning, not a via error
    let mut b = empty_board();
    b.add_th_pad(
        None,
        "1",
        p(10_000, 10_000),
        PadShape::round(1_360 * UM),
        Hole::round(900 * UM, true),
        None,
    );
    let r = check(&b.build(), l());
    let v = of(&r, DfmCheck::AnnularRing);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Warning);
    assert!(
        v[0].message.ends_with("below the recommended value"),
        "{}",
        v[0].message
    );
}

/// Q-261: with a pad and a via ring limit the Recommended text names every recommended value that is set, so the
/// via value behind the via Warning is shown too.
#[test]
fn annular_ring_texts_name_pad_and_via_recommended_values() {
    let texts = |pad: Option<Limit>, via: Option<Limit>| {
        Limits {
            annular_ring: pad,
            via_annular_ring: via,
            ..Default::default()
        }
        .texts(DfmCheck::AnnularRing)
    };
    let text = |min: &str, rec: &str| Some((min.to_string(), rec.to_string(), false));
    assert_eq!(
        texts(band(180, 250), band(50, 75)),
        text(
            "0.180 mm (pad) / 0.050 mm (via)",
            "0.250 mm (pad) / 0.075 mm (via)"
        )
    );
    assert_eq!(
        texts(band(180, 250), lim(50)),
        text("0.180 mm (pad) / 0.050 mm (via)", "0.250 mm (pad)")
    );
    assert_eq!(
        texts(lim(180), band(50, 75)),
        text("0.180 mm (pad) / 0.050 mm (via)", "0.075 mm (via)")
    );
    assert_eq!(
        texts(lim(180), lim(50)),
        text("0.180 mm (pad) / 0.050 mm (via)", "")
    );
}

/// Independent radial-geometry oracle: fixed expected severities at and around both source limits.
/// Run real bundled profiles so accidental profile or severity changes cannot hide behind test-only limits.
#[test]
fn bundled_via_rings_match_the_source_geometry_and_severity_boundaries() {
    for profile in bundled_profiles()
        .into_iter()
        .filter(|p| matches!(p.id.as_str(), "jlcpcb-2l" | "jlcpcb-4l"))
    {
        for (diameter_um, ring_um, expected) in [
            (380, 40, Some(Severity::Error)),
            (398, 49, Some(Severity::Error)),
            (400, 50, Some(Severity::Warning)),
            (420, 60, Some(Severity::Warning)),
            (448, 74, Some(Severity::Warning)),
            (450, 75, None),
            (600, 150, None),
        ] {
            // This oracle uses only the source diameter difference, not DFM classification helpers.
            assert_eq!((diameter_um - 300) / 2, ring_um);
            let mut b = empty_board();
            b.add_via(p(10_000, 10_000), diameter_um * UM, 300 * UM, None);
            let r = run(&b.build(), &profile, &AtomicBool::new(false), &mut |_| {});
            assert!(!r.cancelled);
            let v = of(&r, DfmCheck::AnnularRing);
            assert_eq!(
                v.len(),
                usize::from(expected.is_some()),
                "{}: {ring_um} um: {v:?}",
                profile.id
            );
            if let Some(severity) = expected {
                assert_eq!(v[0].severity, severity, "{}: {ring_um} um", profile.id);
                assert_eq!(v[0].actual, Some(ring_um * UM));
                assert_eq!(
                    v[0].required,
                    Some(if severity == Severity::Error { 50 } else { 75 } * UM)
                );
            }
        }
    }
}

fn poured(fill: Vec<Shape>, with_via: bool) -> Board {
    let mut b = empty_board();
    let gnd = b.net("GND");
    let outline = Contour::rect(Rect::new(p(1_000, 1_000), p(30_000, 20_000)));
    let poly = b.add_polygon("GND_TOP", TOP, outline, Some(gnd), PourSettings::default());
    b.polygon_mut(poly).unwrap().fill = Some(fill);
    if with_via {
        b.add_via(p(5_000, 5_000), 600 * UM, 300 * UM, Some(gnd));
    }
    b.build()
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Shape {
    Shape::new(Contour::rect(Rect::new(p(x0, y0), p(x1, y1))))
}

#[test]
fn copper_islands_are_poured_copper_that_touches_nothing() {
    let l = || Limits {
        copper_islands: true,
        ..Default::default()
    };
    // one piece holds the via of its net, the other touches nothing
    let b = poured(
        vec![
            rect(1_000, 1_000, 10_000, 10_000),
            rect(15_000, 1_000, 17_000, 3_000),
        ],
        true,
    );
    let r = check(&b, l());
    let v = of(&r, DfmCheck::CopperIsland);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Warning);
    assert_eq!(v[0].layer, Some(TOP));
    assert!(
        v[0].message.starts_with("Copper island: "),
        "{}",
        v[0].message
    );
    // nothing else is listed: the open net and copper without a net are not manufacturability findings
    assert_eq!(r.findings.len(), 1);
    let mut bb = BoardBuilder::from_board(b);
    bb.add_track(TOP, p(40_000, 5_000), p(45_000, 5_000), 250 * UM, None);
    assert_eq!(check(&bb.build(), l()).findings.len(), 1);
    // connected copper only: nothing
    let b = poured(vec![rect(1_000, 1_000, 10_000, 10_000)], true);
    assert!(check(&b, l()).findings.is_empty());
    // not asked for: not looked at
    let b = poured(vec![rect(15_000, 1_000, 17_000, 3_000)], false);
    assert!(check(&b, Limits::default()).findings.is_empty());
}

/// Two poured plates joined by a bridge `width` wide; the pour's arc tolerance is `arc_tolerance`.
fn bridged_plates(width: Coord, arc_tolerance: Coord) -> Board {
    let top = 3_000 * UM + width;
    let c = Contour::from_points([
        p(1_000, 1_000),
        p(5_000, 1_000),
        p(5_000, 3_000),
        p(7_000, 3_000),
        p(7_000, 1_000),
        p(11_000, 1_000),
        p(11_000, 6_000),
        p(7_000, 6_000),
        Point::new(7_000 * UM, top),
        Point::new(5_000 * UM, top),
        p(5_000, 6_000),
        p(1_000, 6_000),
    ]);
    let mut b = BoardBuilder::from_board(poured(vec![Shape::new(c)], false));
    let poly = b.board().polygons().iter().next().unwrap().id;
    b.polygon_mut(poly).unwrap().settings.arc_tolerance = arc_tolerance;
    b.build()
}

#[test]
fn copper_slivers_are_poured_copper_narrower_than_the_limit() {
    // 0.05 mm wide: well under the limit less the pour's arc tolerance
    let bridge = |w_um: i64| bridged_plates(w_um * UM, PourSettings::default().arc_tolerance);
    let l = || Limits {
        copper_sliver: lim(150),
        ..Default::default()
    };
    let r = check(&bridge(50), l());
    let v = of(&r, DfmCheck::CopperSliver);
    assert!(!v.is_empty(), "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Error);
    assert_eq!(v[0].layer, Some(TOP));
    assert!(
        v[0].message.starts_with("Copper sliver: "),
        "{}",
        v[0].message
    );
    assert!(check(&bridge(400), l()).findings.is_empty());
}

/// Q-421: the band the check accepts below the limit is twice the pour's arc tolerance in total, not per side.
#[test]
fn a_copper_sliver_is_reported_below_the_limit_less_twice_the_arc_tolerance() {
    let slivers = |width: Coord, arc_tolerance: Coord, limit_um: i64| {
        let l = Limits {
            copper_sliver: lim(limit_um),
            ..Default::default()
        };
        let r = check(&bridged_plates(width, arc_tolerance), l);
        of(&r, DfmCheck::CopperSliver)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    let default = PourSettings::default().arc_tolerance;
    assert_eq!(default, 127 * UM / 10);
    // (limit, arc tolerance): the default one, a finer and a coarser one, a limit near 3 mil
    for (limit_um, tol) in [(150, default), (150, 5 * UM), (250, 20 * UM), (77, default)] {
        let edge = limit_um * UM - 2 * tol;
        let v = slivers(edge - UM, tol, limit_um);
        assert_eq!(v.len(), 1, "limit {limit_um} µm, tolerance {tol}");
        assert_eq!(v[0].severity, Severity::Error);
        // the finding names the maker's limit and the width of the bridge
        assert_eq!(v[0].required, Some(limit_um * UM));
        // (the width of copper under four tolerances is not resolved, the report then names less)
        let (actual, width) = (v[0].actual.unwrap(), edge - UM);
        assert!(actual <= width + 2 * UM, "{:?}", v[0]);
        assert!(width < 4 * tol || actual >= width - 2 * UM, "{:?}", v[0]);
        assert!(
            slivers(edge + UM, tol, limit_um).is_empty(),
            "limit {limit_um} µm, tolerance {tol}"
        );
    }
    // the example of the specification: at 0.15 mm a 0.1 mm bridge is reported, a 0.13 mm one passes
    let v = slivers(100 * UM, default, 150);
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message.contains(" wide, minimum 0.150 mm"),
        "{}",
        v[0].message
    );
    assert!(slivers(130 * UM, default, 150).is_empty());
    // a limit the band would swallow still finds hair-thin copper and never copper as wide as the limit
    for limit_um in [20, 40, 60] {
        assert_eq!(slivers(limit_um * UM / 4, default, limit_um).len(), 1);
        assert!(slivers(limit_um * UM, default, limit_um).is_empty());
    }
}

/// Q-421: the arc tolerance comes from the file; an absurd one neither stops the run nor hides hair-thin copper.
#[test]
fn an_absurd_arc_tolerance_from_a_damaged_board_is_survived() {
    for tol in [
        i64::MAX,
        i64::MAX / 2,
        i64::MAX / 4,
        1_000 * MM,
        -1,
        i64::MIN,
    ] {
        for neck in [0, 150 * UM, i64::MAX] {
            let mut b = BoardBuilder::from_board(bridged_plates(30 * UM, tol));
            let poly = b.board().polygons().iter().next().unwrap().id;
            b.polygon_mut(poly).unwrap().settings.min_neck = neck;
            b.add_track(TOP, p(12_000, 1_000), p(12_000, 6_000), 200 * UM, None);
            let l = Limits {
                copper_sliver: lim(150),
                clearance: lim(150),
                copper_to_edge: lim(200),
                copper_islands: true,
                ..Default::default()
            };
            let r = check(&b.build(), l);
            assert_eq!(
                of(&r, DfmCheck::CopperSliver).len(),
                1,
                "tolerance {tol}, neck {neck}"
            );
        }
    }
}

/// A dense board of pseudo-random pads, vias and tracks of one net, poured with another at `settings`.
fn dense_pour(case: u64, settings: PourSettings) -> Board {
    use tr_geom::model::{from_model, ModelClearance, PourCache};
    let mut seed = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(case + 1) ^ 0x55;
    let mut r = |n: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as i64
    };
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(14_000, 14_000)));
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    let (gnd, other) = (b.net("GND"), b.net("A"));
    for _ in 0..70 {
        let (x, y) = (500 + r(13_000), 500 + r(13_000));
        match r(3) {
            0 => {
                b.add_via(p(x, y), (400 + r(500)) * UM, 200 * UM, Some(other));
            }
            1 => {
                let to = p(x + r(3_000) - 1_500, y + r(3_000) - 1_500);
                b.add_track(TOP, p(x, y), to, (150 + r(300)) * UM, Some(other));
            }
            _ => {
                let shape = PadShape::rect((300 + r(1_200)) * UM, (300 + r(1_200)) * UM);
                b.add_smd_pad(None, "1", p(x, y), TOP, shape, Some(other));
            }
        }
    }
    let area = Contour::rect(Rect::new(p(300, 300), p(13_700, 13_700)));
    b.add_polygon("GND_TOP", TOP, area, Some(gnd), settings);
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    cache.merge_fills(&mut g, &mut b);
    b.build()
}

/// Q-421: a pour that removes necks up to the maker's limit has no copper slivers, whether the threshold is typed or
/// comes from the Width rule; pouring again could not remove such a finding.
#[test]
fn copper_poured_with_the_limit_as_its_neck_threshold_is_not_a_sliver() {
    let slivers = |b: &Board| {
        let l = Limits {
            copper_sliver: lim(250),
            ..Default::default()
        };
        of(&check(b, l), DfmCheck::CopperSliver).len()
    };
    // boards whose pour left small pieces 0.1992 to 0.2246 mm wide before Q-432
    for case in [0, 13, 46] {
        let b = dense_pour(
            case,
            PourSettings {
                min_neck: 250 * UM,
                remove_dead_copper: false,
                ..PourSettings::default()
            },
        );
        assert_eq!(slivers(&b), 0, "board {case}");
        let poly = b.polygons().iter().next().unwrap().id;
        // because of the copper itself, not of what the polygon promises
        let mut bb = BoardBuilder::from_board(b);
        bb.polygon_mut(poly).unwrap().settings.min_neck = 249 * UM;
        assert_eq!(slivers(&bb.clone().build()), 0, "board {case}");
        // "Obey Rules": the threshold is the Min Width of the board's own Width rule
        bb.polygon_mut(poly).unwrap().settings.neck_from_rule = true;
        bb.add_rule(
            "Width",
            1,
            Scope::All,
            Scope::All,
            RuleKind::Width {
                width: Range3::fixed(250 * UM),
            },
        );
        assert_eq!(slivers(&bb.build()), 0, "board {case}");
    }
}

/// Q-421: an edit, an import or an older pour can leave a bridge in a polygon whose neck threshold is the limit; it is
/// reported at the same width as in any other polygon. The same goes for a piece on its own, long or small.
#[test]
fn a_sliver_in_a_polygon_that_removes_necks_at_the_limit_is_reported() {
    let tol = PourSettings::default().arc_tolerance;
    let slivers = |b: Board| {
        let mut b = BoardBuilder::from_board(b);
        let poly = b.board().polygons().iter().next().unwrap().id;
        b.polygon_mut(poly).unwrap().settings.min_neck = 150 * UM;
        let l = Limits {
            copper_sliver: lim(150),
            ..Default::default()
        };
        of(&check(&b.build(), l), DfmCheck::CopperSliver).len()
    };
    let edge = 150 * UM - 2 * tol;
    assert_eq!(slivers(bridged_plates(100 * UM, tol)), 1);
    assert_eq!(slivers(bridged_plates(edge - UM, tol)), 1);
    assert_eq!(slivers(bridged_plates(edge + UM, tol)), 0);
    // (a small piece is reported a little further up, to one tolerance below the limit: the neck search takes its
    // thin core for rounding noise)
    for (length_um, passes) in [(3_000, 130), (300, 140)] {
        let piece = |w_um: i64| {
            let area = rect(5_000, 5_000, 5_000 + length_um, 5_000 + w_um);
            poured(vec![area], false)
        };
        assert_eq!(slivers(piece(110)), 1, "{length_um} µm long");
        assert_eq!(slivers(piece(passes)), 0, "{length_um} µm long");
    }
}

#[test]
fn acid_traps_are_sharp_corners_and_only_warn() {
    let corner = |to: (i64, i64)| {
        let mut b = empty_board();
        let a = b.net("A");
        b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
        b.add_track(TOP, p(10_000, 5_000), p(to.0, to.1), 200 * UM, Some(a));
        b.build()
    };
    let l = || Limits {
        acute_angle_deg: Some(Number {
            value: 90.0,
            unverified: false,
        }),
        ..Default::default()
    };
    let r = check(&corner((7_000, 8_000)), l());
    let v = of(&r, DfmCheck::AcidTrap);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Warning);
    // the tip of the notch between the copper edges (Q-431)
    assert_eq!(v[0].at, tr_model::Point::new(975_857_864, 510_000_000));
    assert!(v[0].message.starts_with("Acid trap: "), "{}", v[0].message);
    assert!(check(&corner((10_000, 8_000)), l()).findings.is_empty());
    assert_eq!(r.summary[8].limit.0, "90° at least");
}

/// Right angles turned in steps of 1°, their ends rounded to the file grid: no acid trap (Q-431).
#[test]
fn turned_right_angles_on_the_file_grid_are_no_acid_traps() {
    let l = || Limits {
        acute_angle_deg: Some(Number {
            value: 90.0,
            unverified: false,
        }),
        ..Default::default()
    };
    let f = tr_model::units::file_len;
    for shape in ["corner", "tee", "pad"] {
        for deg in 0..360 {
            let (s, c) = f64::from(deg).to_radians().sin_cos();
            // `u` along the first track, `v` across it, in µm
            let at = |u: f64, v: f64| {
                let (x, y) = (20_000.0 + u * c - v * s, 20_000.0 + u * s + v * c);
                let um = |v: f64| f((v * UM as f64).round() as i64);
                tr_model::Point::new(um(x), um(y))
            };
            let mut b = empty_board();
            let a = b.net("A");
            let from = if shape == "tee" { -3_000.0 } else { 0.0 };
            b.add_track(TOP, at(from, 0.0), at(3_000.0, 0.0), 200 * UM, Some(a));
            if shape == "pad" {
                let side = tr_model::PadShape::rect(1_500 * UM, 600 * UM);
                let id = b.add_smd_pad(None, "1", at(0.0, 0.0), TOP, side, Some(a));
                b.pad_mut(id).unwrap().rotation = deg.into();
            } else {
                b.add_track(TOP, at(0.0, 0.0), at(0.0, 3_000.0), 200 * UM, Some(a));
            }
            let r = check(&b.build(), l());
            let v = of(&r, DfmCheck::AcidTrap);
            assert!(v.is_empty(), "{shape} at {deg}°: {}", v[0].message);
        }
    }
}

fn pads(gap_um: i64, expansion: Expansion) -> Board {
    let mut b = empty_board();
    b.add_rule(
        "Mask",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: 50 * UM },
    );
    let (a, n) = (b.net("A"), b.net("B"));
    let one = b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(a),
    );
    b.pad_mut(one).unwrap().solder_mask = expansion;
    b.add_smd_pad(
        None,
        "2",
        p(11_000 + gap_um, 10_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(n),
    );
    b.build()
}

#[test]
fn mask_bridge_and_mask_opening() {
    // pads 0.25 mm apart, each opening 0.05 mm larger: the web between the openings is 0.15 mm
    let l = |um: i64| Limits {
        mask_bridge: lim(um),
        ..Default::default()
    };
    let r = check(&pads(250, Expansion::FromRules), l(200));
    let v = of(&r, DfmCheck::MaskBridge);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].layer, Some(Layer::SolderMask(Side::Top)));
    assert!(
        v[0].message.starts_with("Solder mask bridge: ")
            && v[0].message.contains(" 0.150 mm < 0.200 mm"),
        "{}",
        v[0].message
    );
    assert!(check(&pads(250, Expansion::FromRules), l(150))
        .findings
        .is_empty());

    // opening: the board's own expansion rule (0.05 mm) is geometry and stays; a pad with 0.02 mm is under 0.05 mm
    let l = || Limits {
        mask_expansion: band(0, 50),
        ..Default::default()
    };
    assert!(check(&pads(2_000, Expansion::FromRules), l())
        .findings
        .is_empty());
    let r = check(&pads(2_000, Expansion::Manual(20 * UM)), l());
    let v = of(&r, DfmCheck::MaskOpening);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].severity, Severity::Warning);
    assert_eq!(v[0].layer, Some(Layer::SolderMask(Side::Top)));
    assert_eq!(v[0].at, p(10_000, 10_000));
    assert!(
        v[0].message.starts_with(
            "Solder mask opening: the opening grows the pad by 0.020 mm < 0.050 mm at "
        ),
        "{}",
        v[0].message
    );
    // mask on the pad is an error; a tented pad has no opening
    let r = check(&pads(2_000, Expansion::Manual(-20 * UM)), l());
    assert_eq!(of(&r, DfmCheck::MaskOpening)[0].severity, Severity::Error);
    assert!(check(&pads(2_000, Expansion::None), l())
        .findings
        .is_empty());
}

#[test]
fn silkscreen_over_a_pad_line_width_and_text_height() {
    // a silk line 0.2 mm above the opening of a pad
    let silk = |y_um: i64| {
        let mut b = BoardBuilder::from_board(pads(5_000, Expansion::FromRules));
        b.add_track(SILK, p(9_000, y_um), p(11_000, y_um), 100 * UM, None);
        b.build()
    };
    let l = || Limits {
        silk_to_pad: lim(150),
        ..Default::default()
    };
    // pad edge 10.5, opening edge 10.55; line centre 10.7, half width 0.05 → gap 0.1 mm
    let r = check(&silk(10_700), l());
    let v = of(&r, DfmCheck::SilkOverPad);
    assert_eq!(v.len(), 1, "{:?}", r.findings);
    assert_eq!(v[0].layer, Some(SILK));
    assert!(
        v[0].message.starts_with("Silkscreen over pad: ")
            && v[0].message.contains(" 0.100 mm < 0.150 mm"),
        "{}",
        v[0].message
    );
    assert!(check(&silk(11_000), l()).findings.is_empty());

    let mut b = empty_board();
    let thin = b.add_track(SILK, p(5_000, 5_000), p(9_000, 5_000), 100 * UM, None);
    b.add_track(SILK, p(5_000, 7_000), p(9_000, 7_000), 150 * UM, None);
    // copper of the same width is not silkscreen
    b.add_track(TOP, p(5_000, 9_000), p(9_000, 9_000), 100 * UM, None);
    let small = b.add_text(SILK, p(20_000, 5_000), 600 * UM, "R1");
    b.text_mut(small).unwrap().stroke_width = 100 * UM;
    let ok = b.add_text(SILK, p(20_000, 9_000), 1_000 * UM, "C1");
    b.text_mut(ok).unwrap().stroke_width = 150 * UM;
    let hidden = b.add_text(SILK, p(20_000, 13_000), 300 * UM, "hidden");
    b.text_mut(hidden).unwrap().hidden = true;
    let board = b.build();
    let r = check(
        &board,
        Limits {
            silk_line_width: lim(150),
            silk_text_height: band(600, 800),
            ..Default::default()
        },
    );
    let w = of(&r, DfmCheck::SilkLineWidth);
    assert_eq!(w.len(), 2, "{:?}", r.findings);
    assert!(w.iter().any(|v| v.objects == vec![thin.into()]
        && v.message
            .starts_with("Silkscreen line width: 0.100 mm < 0.150 mm at a silkscreen line")));
    assert!(w
        .iter()
        .any(|v| v.message.contains("the strokes of text \"R1\"")));
    let h = of(&r, DfmCheck::SilkTextHeight);
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].severity, Severity::Warning);
    assert_eq!(h[0].layer, Some(SILK));
    assert!(
        h[0].message
            .starts_with("Silkscreen text height: 0.600 mm < 0.800 mm at text \"R1\""),
        "{}",
        h[0].message
    );
}

/// Q-421: NextPCB states "> 6 mil" (0.1524 mm) and 30 mil (0.762 mm). The gap check accepts 1 µm below
/// its limit, so the stored 0.153 mm reports gaps under 0.152 mm.
#[test]
fn nextpcb_silkscreen_limits_follow_the_mil_values_of_the_page_within_the_check_tolerance() {
    for id in ["nextpcb-2l", "nextpcb-4l"] {
        let pr = bundled_profiles().into_iter().find(|p| p.id == id).unwrap();
        let found = |b: &Board, c: DfmCheck| {
            let r = run(b, &pr, &AtomicBool::new(false), &mut |_| {});
            of(&r, c).len()
        };
        // opening edge at 10.55 mm, half of the line 0.1 mm; the surface checks accept 1 µm below the limit
        let gap = |um: i64| {
            let mut b = BoardBuilder::from_board(pads(5_000, Expansion::FromRules));
            let y = 10_650 + um;
            b.add_track(SILK, p(9_000, y), p(11_000, y), 200 * UM, None);
            b.build()
        };
        assert_eq!(found(&gap(151), DfmCheck::SilkOverPad), 1, "{id}");
        assert_eq!(found(&gap(153), DfmCheck::SilkOverPad), 0, "{id}");
        let text = |um: i64| {
            let mut b = empty_board();
            let t = b.add_text(SILK, p(20_000, 5_000), um * UM, "R1");
            b.text_mut(t).unwrap().stroke_width = 150 * UM;
            b.build()
        };
        assert_eq!(found(&text(761), DfmCheck::SilkTextHeight), 1, "{id}");
        assert_eq!(found(&text(762), DfmCheck::SilkTextHeight), 0, "{id}");
    }
}

/// Q-426: NextPCB asks for a mask opening of at least 1.5 mil (0.0381 mm) around a pad
/// (<https://www.nextpcb.com/pcb-capabilities>). The check accepts only 3 nm of file rounding below the limit.
#[test]
fn nextpcb_mask_opening_accepts_exactly_the_stated_width_and_nothing_narrower() {
    for id in ["nextpcb-2l", "nextpcb-4l"] {
        let pr = bundled_profiles().into_iter().find(|p| p.id == id).unwrap();
        let messages = |opening_nm: i64| {
            let b = pads(5_000, Expansion::Manual(opening_nm * UM / 1_000));
            let r = run(&b, &pr, &AtomicBool::new(false), &mut |_| {});
            let found = of(&r, DfmCheck::MaskOpening);
            found.iter().map(|f| f.message.clone()).collect::<Vec<_>>()
        };
        assert!(messages(38_100).is_empty(), "{id}: 1.5 mil");
        assert!(messages(50_000).is_empty(), "{id}: wider");
        let narrow = messages(38_000);
        assert_eq!(narrow.len(), 1, "{id}: 0.1 um too narrow");
        assert!(narrow[0].contains("0.0380 mm < 0.0381 mm"), "{narrow:?}");
        assert_eq!(messages(25_400).len(), 1, "{id}: 1 mil");
    }
}

#[test]
fn the_boards_own_limits_are_replaced_and_its_other_rules_and_the_board_stay() {
    let mut b = empty_board();
    // the design allows 0.3 mm tracks only and has a mask rule; the maker builds 0.127 mm
    b.add_rule(
        "Width",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Width {
            width: Range3::fixed(300 * UM),
        },
    );
    b.add_rule(
        "Mask",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: 70 * UM },
    );
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 500 * UM },
    );
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, None);
    let board = b.build();
    let before = board.clone();
    let l = Limits {
        track_width: lim(127),
        ..Default::default()
    };
    let (cb, types) = check_board(&board, &l);
    assert_eq!(types.into_iter().collect::<Vec<_>>(), vec![RuleType::Width]);
    let names: Vec<&str> = cb.rules().iter().map(|r| r.name.as_str()).collect();
    // the design's Width and Clearance rules are gone (no board rule may act as a maker limit), Mask stays
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&"Mask") && names.contains(&"DFM Track width"));
    assert!(check(&board, l).findings.is_empty());
    assert_eq!(board, before);
}

#[test]
fn notes_say_what_limits_the_trust_and_cancel_stops_without_a_result() {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(60_000, 40_000)));
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 100 * UM, None);
    let board = b.build();
    let mut pr = profile(Limits {
        track_width: lim(127),
        ..Default::default()
    });
    let r = run(&board, &pr, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(
        r.notes,
        vec![
            "The profile \"Test maker – standard 2-layer\" is for 2-layer boards; this board has 4 copper layer(s) – the limits may not apply"
        ]
    );
    assert_eq!(r.errors(), 1);
    pr.verified = None;
    let r = run(&board, &pr, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(r.notes.len(), 2);
    assert_eq!(
        r.notes[1],
        "Test maker – standard 2-layer: limits NOT verified against the maker's current public page – check them before ordering"
    );
    // Q-160: with a capability page the note names it – where to check
    pr.capability_page = Some("https://maker.example/caps".into());
    let r = run(&board, &pr, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(
        r.notes[1],
        "Test maker – standard 2-layer: limits NOT verified against the maker's current public page – check them before ordering (https://maker.example/caps)"
    );
    pr.capability_page = None;
    // steps are announced in order, 1 … 9 of 9
    let mut steps = Vec::new();
    run(&board, &pr, &AtomicBool::new(false), &mut |p| {
        steps.push((p.step, p.steps))
    });
    assert_eq!(steps.first(), Some(&(1, 9)));
    assert_eq!(steps.last(), Some(&(9, 9)));
    assert!(steps.windows(2).all(|w| w[0].0 < w[1].0), "{steps:?}");
    // cancelled before it starts
    let r = run(&board, &pr, &AtomicBool::new(true), &mut |_| {});
    assert!(r.cancelled && r.findings.is_empty() && r.summary.is_empty());
}

/// Acceptance 3: the bundled profiles.
#[test]
fn the_eight_bundled_profiles_parse_and_name_the_source_of_each_checked_value() {
    for (name, text) in bundled_files() {
        let p = Profile::from_json(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(format!("{}.json", p.id), *name);
        // Q-161 (D-078) + Q-214 (N-068): every value was read on the maker's capability page (2026-11-18, the rest of
        // the standard table 2026-11-20) and the file keeps the page's words for it; nothing is left unverified
        let raw: serde_json::Value = serde_json::from_str(text).unwrap();
        let page = raw["capability_page"].as_str().unwrap();
        let mut checked = 0;
        for (key, v) in raw["limits"].as_object().unwrap() {
            let Some(v) = v.as_object() else {
                continue;
            };
            assert!(v.get("unverified").is_none(), "{name} {key}");
            checked += 1;
            assert_eq!(v["source"], page, "{name} {key}");
            assert!(
                v["checked"] == "2026-11-18"
                    || v["checked"] == "2026-11-20"
                    || v["checked"] == "2026-11-22"
                    || (key == "via_annular_ring"
                        && name.starts_with("jlcpcb")
                        && v["checked"] == "2026-11-27"),
                "{name} {key}"
            );
            assert!(!v["quote"].as_str().unwrap().is_empty(), "{name} {key}");
        }
        // PCBWay's standard table states 6 of the limits, the JLCPCB ones 12 (with the via ring), the rest 11
        let want = if name.starts_with("pcbway") {
            6
        } else if name.starts_with("jlcpcb") {
            12
        } else {
            11
        };
        assert_eq!(checked, want, "{name}: {checked} checked values");
        assert_eq!(p.verified.as_deref(), Some("2026-11-20"), "{name}");
    }
    let list = bundled_profiles();
    assert_eq!(list.len(), 8);
    let ids: std::collections::BTreeSet<&str> = list.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids.len(), 8);
    for p in &list {
        assert!(
            p.copper_layers.contains(&2) || p.copper_layers.contains(&4),
            "{}",
            p.id
        );
        assert!(!p.user);
        // N-068: only what the page states – no limit is unverified, so neither is the profile
        assert!(!p.unverified(), "{}", p.id);
        assert_eq!(
            p.trust_text(),
            "limits checked against the maker's public page on 2026-11-20"
        );
        // D-106: no page states a copper sliver, an acid-trap angle or an aspect ratio of the standard process, and
        // PCBWay's standard table no hole spacing, edge distance, mask or silk-to-pad value: those checks are not run
        let absent: &[DfmCheck] = if p.id.starts_with("pcbway") {
            &[
                DfmCheck::CopperSliver,
                DfmCheck::AcidTrap,
                DfmCheck::AspectRatio,
                DfmCheck::HoleToHole,
                DfmCheck::CopperToEdge,
                DfmCheck::MaskBridge,
                DfmCheck::MaskOpening,
                DfmCheck::SilkOverPad,
            ]
        } else {
            &[
                DfmCheck::CopperSliver,
                DfmCheck::AcidTrap,
                DfmCheck::AspectRatio,
            ]
        };
        for c in DfmCheck::ALL {
            let t = p.limits.texts(c);
            if absent.contains(&c) {
                assert!(t.is_none() && !p.limits.has(c), "{} {}", p.id, c.key());
            } else {
                assert!(p.limits.has(c), "{}: no limit for {}", p.id, c.key());
                assert!(t.is_none_or(|t| !t.2), "{} {}", p.id, c.key());
            }
        }
        // Q-160 (D-077): the real maker name, its capability page, and an id that starts with the maker
        let (name, page) = match p.id.split('-').next().unwrap() {
            "jlcpcb" => ("JLCPCB", "https://jlcpcb.com/capabilities/pcb-capabilities"),
            "pcbway" => ("PCBWay", "https://www.pcbway.com/capabilities.html"),
            "nextpcb" => ("NextPCB", "https://www.nextpcb.com/pcb-capabilities"),
            "aisler" if p.id.ends_with("-2l") => (
                "AISLER",
                "https://community.aisler.net/t/2-layer-1-6mm-hasl-design-rules/3735",
            ),
            "aisler" => (
                "AISLER",
                "https://community.aisler.net/t/4-layer-35-m-enig-design-rules/3733",
            ),
            other => panic!("unexpected bundled profile {other} ({})", p.id),
        };
        assert_eq!(p.name, name, "{}", p.id);
        assert_eq!(p.capability_page.as_deref(), Some(page), "{}", p.id);
        assert!(!p.note.contains("kind of maker"), "{}: {}", p.id, p.note);
        assert!(
            p.note.contains(
                "a check the page does not state for the standard process is not in the profile and is not run"
            ),
            "{}: {}",
            p.id,
            p.note
        );
        assert!(p.process == "standard 2-layer" || p.process == "standard 4-layer");
    }
    assert_eq!(list[0].title(), "JLCPCB – standard 2-layer");
    let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "jlcpcb-2l",
            "jlcpcb-4l",
            "pcbway-2l",
            "pcbway-4l",
            "nextpcb-2l",
            "nextpcb-4l",
            "aisler-2l",
            "aisler-4l"
        ]
    );
    // values the pages state (2026-11-18)
    let get = |id: &str| list.iter().find(|p| p.id == id).unwrap();
    assert_eq!(get("jlcpcb-2l").limits.track_width, lim(100));
    assert_eq!(get("jlcpcb-4l").limits.clearance, lim(90));
    assert_eq!(get("jlcpcb-2l").limits.drill, lim(150));
    assert_eq!(get("jlcpcb-2l").limits.drill_max, Some(6300 * UM));
    assert_eq!(get("pcbway-4l").limits.annular_ring, lim(150));
    assert_eq!(get("pcbway-2l").limits.silk_text_height, lim(800));
    assert_eq!(
        get("nextpcb-2l").limits.hole_to_hole.unwrap().min,
        3048 * UM / 10
    );
    assert_eq!(get("aisler-2l").limits.track_width, lim(200));
    assert_eq!(get("aisler-4l").limits.annular_ring, lim(100));
    assert_eq!(get("aisler-4l").limits.drill_max, Some(5600 * UM));
    // Q-214: the rest of the standard tables (2026-11-20)
    assert_eq!(get("jlcpcb-2l").limits.annular_ring, band(180, 250));
    assert_eq!(get("jlcpcb-4l").limits.annular_ring, band(150, 200));
    // Q-244: the via ring of the page (minimum via 0.25 / 0.15 = 0.05 mm, preferred 0.45 / 0.30 = 0.075 mm)
    assert_eq!(get("jlcpcb-2l").limits.via_annular_ring, band(50, 75));
    assert_eq!(get("jlcpcb-4l").limits.via_annular_ring, band(50, 75));
    // Q-261: the grid's Recommended text names the pad and the via value
    assert_eq!(
        get("jlcpcb-2l")
            .limits
            .texts(DfmCheck::AnnularRing)
            .map(|t| t.1),
        Some("0.250 mm (pad) / 0.075 mm (via)".to_string())
    );
    assert_eq!(get("jlcpcb-4l").limits.copper_to_edge, lim(200));
    assert_eq!(get("jlcpcb-2l").limits.silk_to_pad, lim(150));
    assert_eq!(get("jlcpcb-2l").limits.silk_text_height, lim(1000));
    assert_eq!(get("nextpcb-4l").limits.copper_to_edge, lim(200));
    assert_eq!(get("nextpcb-2l").limits.mask_bridge, lim(89));
    assert_eq!(get("nextpcb-2l").limits.silk_line_width, lim(127));
    // Q-426: 1.5 mil = 0.0381 mm exactly
    // Q-421: 6 mil = 0.1524 mm and 30 mil = 0.762 mm, never rounded below what the page asks for
    for id in ["nextpcb-2l", "nextpcb-4l"] {
        let opening = get(id).limits.mask_expansion.unwrap();
        assert_eq!(opening.min, 381 * UM / 10, "{id}");
        assert_eq!(get(id).limits.silk_to_pad, lim(153), "{id}");
        assert_eq!(get(id).limits.silk_text_height, lim(762), "{id}");
    }
    // 4 makers, each with both processes
    let makers: std::collections::BTreeSet<&str> = list.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(makers.len(), 4);
}

fn expected_bundled_limits() -> [(&'static str, Limits); 8] {
    // Independent expectations: Q-118 section 9b (pages read 2026-11-20), plus the retained page wording
    // for the JLCPCB multilayer drill, mask bridge and 1:1 mask expansion. No values are read from JSON here.
    // Via ring: the stated diameter excess 0.10 / 0.15 mm gives radial bands of 50 / 75 um.
    // Table rounding takes precedence over exact mil conversion in these cases:
    // field                    page wording   table / stored value (um)
    // NextPCB mask_bridge       3.5 mil        89
    // JLCPCB silk_text_height   40 mil         1000
    // Exact mil values elsewhere: 1.5 mil = 38.1 um, 3 mil = 76.2 um, 3.5 mil = 88.9 um, 12 mil = 304.8 um,
    // 5 mil = 127 um, 30 mil = 762 um. NextPCB silk_to_pad "> 6 mil" = 152.4 um is stored rounded up to 153 um.

    // Stored conditional / suggested values, pinned separately from unconditional capability expectations.
    // Conditional limit collapsed to its less strict branch - the stricter branch is NOT checked
    // (UNPROVEN), see follow-up: AISLER PTH ring 300 um, PTH drill min 500 um and via drill max 450 um;
    // JLCPCB pad hole spacing 450 um; NextPCB drill min 150 um only for board thickness <= 1.2 mm.
    // A profile/schema correction needs separate maintainer work; these assertions claim only stored values.
    let aisler_2l_via_ring_used_for_pth = lim(200);
    let aisler_4l_via_ring_used_for_pth = lim(100);
    let aisler_2l_via_drill_min = lim(300);
    let aisler_4l_via_drill_min = lim(250);
    let aisler_pth_drill_max_used_for_vias = Some(5600 * UM);
    let jlcpcb_via_spacing_used_for_pads = lim(200);
    let nextpcb_thin_board_drill_min = lim(150);
    let nextpcb_mask_opening = Some(Limit {
        min: 381 * UM / 10,
        recommended: None,
        unverified: false,
    });
    // Page says suggested / recommended only; stored as min = Error, not Warning.
    let aisler_suggested_mask_expansion = lim(50);
    let aisler_4l_recommended_mask_bridge = lim(100);

    [
        (
            "jlcpcb-2l",
            Limits {
                track_width: lim(100),
                clearance: lim(100),
                annular_ring: band(180, 250),
                via_annular_ring: band(50, 75),
                drill: lim(150),
                drill_max: Some(6300 * UM),
                aspect_ratio: None,
                hole_to_hole: jlcpcb_via_spacing_used_for_pads,
                copper_to_edge: lim(200),
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: lim(100),
                mask_expansion: lim(0),
                silk_to_pad: lim(150),
                silk_line_width: lim(150),
                silk_text_height: lim(1000),
            },
        ),
        (
            "jlcpcb-4l",
            Limits {
                track_width: lim(90),
                clearance: lim(90),
                annular_ring: band(150, 200),
                via_annular_ring: band(50, 75),
                drill: lim(150),
                drill_max: Some(6300 * UM),
                aspect_ratio: None,
                hole_to_hole: jlcpcb_via_spacing_used_for_pads,
                copper_to_edge: lim(200),
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: lim(100),
                mask_expansion: lim(0),
                silk_to_pad: lim(150),
                silk_line_width: lim(150),
                silk_text_height: lim(1000),
            },
        ),
        (
            "pcbway-2l",
            Limits {
                track_width: lim(100),
                clearance: lim(100),
                annular_ring: lim(150),
                via_annular_ring: None,
                drill: lim(150),
                drill_max: Some(6000 * UM),
                aspect_ratio: None,
                hole_to_hole: None,
                copper_to_edge: None,
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: None,
                mask_expansion: None,
                silk_to_pad: None,
                silk_line_width: lim(150),
                silk_text_height: lim(800),
            },
        ),
        (
            "pcbway-4l",
            Limits {
                track_width: lim(100),
                clearance: lim(100),
                annular_ring: lim(150),
                via_annular_ring: None,
                drill: lim(150),
                drill_max: Some(6000 * UM),
                aspect_ratio: None,
                hole_to_hole: None,
                copper_to_edge: None,
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: None,
                mask_expansion: None,
                silk_to_pad: None,
                silk_line_width: lim(150),
                silk_text_height: lim(800),
            },
        ),
        (
            "nextpcb-2l",
            Limits {
                track_width: Some(Limit {
                    min: 762 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                clearance: Some(Limit {
                    min: 762 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                annular_ring: Some(Limit {
                    min: 889 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                via_annular_ring: None,
                drill: nextpcb_thin_board_drill_min,
                drill_max: Some(6500 * UM),
                aspect_ratio: None,
                hole_to_hole: Some(Limit {
                    min: 3048 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                copper_to_edge: lim(200),
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: lim(89),
                mask_expansion: nextpcb_mask_opening,
                silk_to_pad: lim(153),
                silk_line_width: lim(127),
                silk_text_height: lim(762),
            },
        ),
        (
            "nextpcb-4l",
            Limits {
                track_width: Some(Limit {
                    min: 762 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                clearance: Some(Limit {
                    min: 762 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                annular_ring: Some(Limit {
                    min: 889 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                via_annular_ring: None,
                drill: nextpcb_thin_board_drill_min,
                drill_max: Some(6500 * UM),
                aspect_ratio: None,
                hole_to_hole: Some(Limit {
                    min: 3048 * UM / 10,
                    recommended: None,
                    unverified: false,
                }),
                copper_to_edge: lim(200),
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: lim(89),
                mask_expansion: nextpcb_mask_opening,
                silk_to_pad: lim(153),
                silk_line_width: lim(127),
                silk_text_height: lim(762),
            },
        ),
        (
            "aisler-2l",
            Limits {
                track_width: lim(200),
                clearance: lim(150),
                annular_ring: aisler_2l_via_ring_used_for_pth,
                via_annular_ring: None,
                drill: aisler_2l_via_drill_min,
                drill_max: aisler_pth_drill_max_used_for_vias,
                aspect_ratio: None,
                hole_to_hole: lim(300),
                copper_to_edge: lim(300),
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: lim(100),
                mask_expansion: aisler_suggested_mask_expansion,
                silk_to_pad: lim(125),
                silk_line_width: lim(150),
                silk_text_height: lim(800),
            },
        ),
        (
            "aisler-4l",
            Limits {
                track_width: lim(125),
                clearance: lim(125),
                annular_ring: aisler_4l_via_ring_used_for_pth,
                via_annular_ring: None,
                drill: aisler_4l_via_drill_min,
                drill_max: aisler_pth_drill_max_used_for_vias,
                aspect_ratio: None,
                hole_to_hole: lim(300),
                copper_to_edge: lim(300),
                copper_sliver: None,
                acute_angle_deg: None,
                copper_islands: true,
                mask_bridge: aisler_4l_recommended_mask_bridge,
                mask_expansion: aisler_suggested_mask_expansion,
                silk_to_pad: lim(125),
                silk_line_width: lim(150),
                silk_text_height: lim(800),
            },
        ),
    ]
}

#[test]
fn bundled_profiles_keep_every_standard_limit_and_explicit_absence() {
    let profiles = bundled_profiles();
    let expected = expected_bundled_limits();
    let actual_ids: std::collections::BTreeSet<_> =
        profiles.iter().map(|p| p.id.as_str()).collect();
    let expected_ids: std::collections::BTreeSet<_> = expected.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        profiles.len(),
        expected.len(),
        "no duplicate bundled profile IDs"
    );
    assert_eq!(actual_ids, expected_ids, "exact bundled profile ID set");
    for (id, limits) in expected {
        let actual = profiles.iter().find(|p| p.id == id).unwrap();
        assert_eq!(actual.limits, limits, "{id}: complete Limits fields");
    }
}

#[test]
fn a_profile_file_with_a_mistake_is_refused_with_the_reason() {
    let good = r#"{"id":"my-maker","name":"My maker","process":"2-layer","copper_layers":[2],
        "verified":"2026-11-01","limits":{"track_width":{"min":0.15,"recommended":0.2},"drill":{"min":0.3,"max":6.0},
        "aspect_ratio":{"max":8},"acute_angle_deg":{"min":60},"copper_islands":true}}"#;
    let p = Profile::from_json(good).unwrap();
    assert_eq!(p.limits.track_width, band(150, 200));
    assert_eq!(p.limits.drill_max, Some(6 * MM));
    assert!(!p.unverified());
    assert_eq!(
        p.trust_text(),
        "limits checked against the maker's public page on 2026-11-01"
    );
    assert!(p.limits.has(DfmCheck::CopperIsland) && !p.limits.has(DfmCheck::Clearance));
    let bad = |from: &str, to: &str| Profile::from_json(&good.replace(from, to)).unwrap_err();
    assert!(bad("\"min\":0.15", "\"min\":-1").contains("track_width.min = -1"));
    assert_eq!(
        bad("\"recommended\":0.2", "\"recommended\":0.1"),
        "track_width: \"recommended\" is smaller than \"min\""
    );
    assert!(bad("\"track_width\"", "\"trackwidth\"").contains("unknown field `trackwidth`"));
    assert_eq!(
        bad("{\"min\":0.15,", "{"),
        "track_width: \"min\" is missing"
    );
    assert!(bad("\"my-maker\"", "\"My Maker\"").contains("use lower-case letters"));
    assert!(bad("[2]", "[]").contains("copper_layers"));
    assert!(bad("2026-11-01", "last week").contains("expected a date YYYY-MM-DD"));
    assert!(bad("{\"max\":8}", "{\"min\":8}").contains("aspect_ratio"));
    // Q-160: the capability page is optional; when given it is a https:// address
    assert_eq!(p.capability_page, None);
    let with_page = |u: &str| {
        good.replace(
            "\"verified\"",
            &format!("\"capability_page\":{u},\"verified\""),
        )
    };
    assert_eq!(
        Profile::from_json(&with_page("\"https://maker.example/caps\""))
            .unwrap()
            .capability_page
            .as_deref(),
        Some("https://maker.example/caps")
    );
    assert_eq!(
        Profile::from_json(&with_page("null"))
            .unwrap()
            .capability_page,
        None
    );
    for u in [
        "\"http://maker.example\"",
        "\"https://\"",
        "\"https://a b\"",
        "\"maker.example\"",
    ] {
        let e = Profile::from_json(&with_page(u)).unwrap_err();
        assert!(
            e.contains("expected a web address starting with https://"),
            "{u}: {e}"
        );
    }
    assert!(Profile::from_json("{").is_err());
    // Q-161: a checked value names its page and date together; an unverified one names neither
    let src = |extra: &str| good.replace("\"min\":0.15,", &format!("\"min\":0.15,{extra}"));
    assert!(Profile::from_json(&src(
        r#""source":"https://maker.example/caps","checked":"2026-11-18","quote":"Min trace 0.15 mm","#
    ))
    .is_ok());
    assert_eq!(
        Profile::from_json(&src(r#""source":"https://maker.example/caps","#)).unwrap_err(),
        "track_width: \"source\" and \"checked\" are given together"
    );
    assert!(
        Profile::from_json(&src(r#""source":"maker.example","checked":"2026-11-18","#))
            .unwrap_err()
            .contains("track_width.source")
    );
    assert!(Profile::from_json(&src(
        r#""source":"https://maker.example","checked":"18.11.2026","#
    ))
    .unwrap_err()
    .contains("track_width.checked"));
    assert!(Profile::from_json(&src(
        r#""source":"https://maker.example","checked":"2026-11-18","unverified":true,"#
    ))
    .unwrap_err()
    .contains("an \"unverified\" value"));
}

#[test]
fn user_profiles_join_the_bundled_ones_and_a_broken_file_is_named() {
    let dir = std::env::temp_dir().join(format!("tr-dfm-profiles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = |id: &str| {
        format!(
            r#"{{"id":"{id}","name":"Mine","process":"2-layer","copper_layers":[2],"limits":{{"track_width":{{"min":0.2}}}}}}"#
        )
    };
    std::fs::write(dir.join("a.json"), text("my-own")).unwrap();
    std::fs::write(dir.join("b.json"), text("jlcpcb-2l")).unwrap();
    std::fs::write(dir.join("c.json"), "{ not json").unwrap();
    std::fs::write(dir.join("d.json"), text("my-own")).unwrap();
    std::fs::write(dir.join("readme.txt"), "ignored").unwrap();
    let (list, problems) = load_profiles(Some(&dir));
    assert_eq!(list.len(), 9);
    // a user file with a bundled id replaces the bundled profile in its place
    assert!(list[0].user && list[0].id == "jlcpcb-2l" && list[0].name == "Mine");
    assert!(list[8].user && list[8].id == "my-own");
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].contains("c.json: "));
    assert!(
        problems[1].contains("d.json")
            && problems[1].contains("\"my-own\" is used by another file")
    );
    // no folder, or a folder that does not exist: the bundled ones
    assert_eq!(load_profiles(None).0.len(), 8);
    assert_eq!(load_profiles(Some(&dir.join("nope"))).0.len(), 8);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The largest synthetic board checked against a bundled 4-layer profile: the check runs to its end.
fn check_the_budget_board() -> DfmResult {
    let s = tr_geom::synth::generate(&tr_geom::synth::GenSpec::budget());
    let profile = bundled_profiles()
        .into_iter()
        .find(|p| p.id == "jlcpcb-4l")
        .unwrap();
    run(&s.board, &profile, &AtomicBool::new(false), &mut |_| {})
}

#[test]
fn the_largest_synthetic_board_is_checked_to_the_end() {
    let r = check_the_budget_board();
    assert!(!r.cancelled);
    assert_eq!(r.summary.len(), DfmCheck::ALL.len());
}

/// Acceptance 8 (budget): the whole check of the repository's largest synthetic board – 4 layers, 100 × 100 mm,
/// 2 000 pads, 10 000 track segments, 500 vias – against a bundled 4-layer profile stays under 5 s in a release
/// build (a debug build only reports its time). The corpus boards are not in the repository: their time is
/// measured on a local PC, not here.
#[test]
fn timing_budget_the_largest_synthetic_board_is_checked_in_under_five_seconds() {
    let s = tr_geom::synth::generate(&tr_geom::synth::GenSpec::budget());
    let profile = bundled_profiles()
        .into_iter()
        .find(|p| p.id == "jlcpcb-4l")
        .unwrap();
    let t = std::time::Instant::now();
    let r = run(&s.board, &profile, &AtomicBool::new(false), &mut |_| {});
    let secs = t.elapsed().as_secs_f64();
    println!(
        "DFM budget board: {secs:.2} s, {} errors, {} warnings",
        r.errors(),
        r.warnings()
    );
    assert!(!r.cancelled);
    assert_eq!(r.summary.len(), DfmCheck::ALL.len());
    if !cfg!(debug_assertions) {
        assert!(secs < 5.0, "{secs:.2} s");
    }
}

/// Q-151: a blind or buried via is measured over the stack it spans, not the whole board.
#[test]
fn blind_and_buried_vias_have_the_aspect_ratio_of_their_span() {
    let mut b = BoardBuilder::new(4, 1_600 * UM);
    b.outline(Contour::rect(Rect::new(p(0, 0), p(20_000, 20_000))));
    let n = b.net("A");
    // a 0.1 mm blind via L1–L2 and a 0.1 mm buried via L2–L3, a 0.25 mm through via
    let blind = b.add_via_span(p(5_000, 5_000), 300 * UM, 100 * UM, 0, 1, Some(n));
    let buried = b.add_via_span(p(10_000, 5_000), 300 * UM, 100 * UM, 1, 2, Some(n));
    b.add_via(p(15_000, 5_000), 500 * UM, 250 * UM, Some(n));
    let board = b.build();
    let st = board.stackup();
    let d12 = tr_check::dfm::span_depth(st, 0, 1);
    let d23 = tr_check::dfm::span_depth(st, 1, 2);
    assert!(d12 > 0 && d12 < st.thickness() && d23 > 0, "{d12} {d23}");
    assert_eq!(tr_check::dfm::span_depth(st, 0, 3), st.thickness());
    let r = check(
        &board,
        Limits {
            aspect_ratio: Some(Number {
                value: 6.5,
                unverified: false,
            }),
            ..Default::default()
        },
    );
    // with 6.5 : 1 none of the three breaks it: the through via is 6.4, the short spans less
    assert!(of(&r, DfmCheck::AspectRatio).is_empty(), "{:?}", r.findings);
    // 1 : 1 – every via breaks it, each with the depth of its own span in the message
    let r = check(
        &board,
        Limits {
            aspect_ratio: Some(Number {
                value: 1.0,
                unverified: false,
            }),
            ..Default::default()
        },
    );
    let f = of(&r, DfmCheck::AspectRatio);
    assert_eq!(f.len(), 3, "{:?}", r.findings);
    let msg = |id: tr_model::ViaId| {
        f.iter()
            .find(|v| v.objects == vec![id.into()])
            .unwrap()
            .message
            .clone()
    };
    assert!(
        msg(blind).contains(&format!(
            "({} deep L1–L2 ÷ 0.100 mm hole)",
            tr_check::violation::mm_text(d12)
        )),
        "{}",
        msg(blind)
    );
    assert!(
        msg(buried).contains(&format!(
            "({} deep L2–L3 ÷ 0.100 mm hole)",
            tr_check::violation::mm_text(d23)
        )),
        "{}",
        msg(buried)
    );
    assert_eq!(
        f.iter()
            .find(|v| v.objects == vec![blind.into()])
            .unwrap()
            .required,
        Some(d12)
    );
}
