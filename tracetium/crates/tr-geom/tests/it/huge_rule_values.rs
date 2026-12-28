//! A damaged rule may ask for a gap, conductor or clearance of any size a file can hold; the pour and the plane then
//! keep little or no copper, none of it outside the board, and they do not crash (Q-438).
use tr_geom::model::{from_model, pour_polygon, FillForm, ModelClearance, PourCache};
use tr_geom::plane::{PlaneCache, PlaneOpts};
use tr_geom::shape::{MM, UM};
use tr_model::units::mil;
use tr_model::*;

/// Everything about a board a case changes.
#[derive(Clone, Default)]
struct Case {
    rules: Vec<RuleKind>,
    own: Option<ConnectStyle>,
    pullback: Option<Coord>,
    neck_from_rule: bool,
    polygon_clearance: Option<Coord>,
    /// Keep-Out track, board cut-out, turned pads, an L-shaped region, an arc and a text.
    crowded: bool,
}

fn rules(rules: Vec<RuleKind>) -> Case {
    Case {
        rules,
        ..Case::default()
    }
}

/// `w` x 20 mm at (`off`, `off`), 4 layers: a GND pour on the top, layer 1 a GND plane, a GND via and one of another
/// net.
fn board(case: &Case, off: Coord, w: Coord) -> (Board, PolygonId) {
    let at = |x: Coord, y: Coord| Point::new(off + x, off + y);
    let mut b = Board::builder(4, 16 * MM / 10);
    let area = Rect::new(at(0, 0), at(w, 20 * MM));
    b.outline_rect(area);
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    let mut st = b.board().stackup().clone();
    for e in &mut st.entries {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            (*kind, *plane_net) = (CopperKind::Plane, Some("GND".into()));
        }
    }
    if let Some(p) = case.pullback {
        st.plane_pullback.insert(1, p);
    }
    b.stackup(st);
    for (x, net) in [(10, gnd), (20, sig)] {
        b.add_via(at(x * MM, 10 * MM), 600 * UM, 300 * UM, Some(net));
    }
    let top = Layer::Copper(0);
    if case.crowded {
        let (a, z) = (at(25 * MM, 3 * MM), at(27 * MM, 5 * MM));
        b.add_track(Layer::KeepOut, a, z, 200 * UM, None);
        let hole = Rect::new(at(14 * MM, 14 * MM), at(16 * MM, 16 * MM));
        b.add_cutout(Contour::rect(hole));
        b.pours_pass_edge(true);
        for (x, net) in [(5, gnd), (25, sig)] {
            let shape = PadShape::rect(2 * MM, MM);
            let pad = b.add_smd_pad(None, "1", at(x * MM, 15 * MM), top, shape, Some(net));
            b.pad_mut(pad).unwrap().rotation = 30.0;
        }
        let corner = [(1, 1), (4, 1), (4, 2), (2, 2), (2, 4), (1, 4)];
        let corner = corner.map(|(x, y)| at(x * MM, y * MM));
        let shape = Shape::new(Contour::from_points(corner));
        b.add_region(top, shape, RegionKind::Copper, Some(sig));
        b.add_arc(
            top,
            at(9 * MM, 5 * MM),
            2 * MM,
            20.0,
            200.0,
            200 * UM,
            Some(sig),
        );
        b.add_text(top, at(12 * MM, 3 * MM), MM, "A");
    }
    let settings = PourSettings {
        connect: case.own,
        neck_from_rule: case.neck_from_rule,
        clearance: case.polygon_clearance,
        ..PourSettings::default()
    };
    let poly = b.add_polygon("GND", top, Contour::rect(area), Some(gnd), settings);
    for k in &case.rules {
        b.add_rule("r", 1, Scope::All, Scope::All, k.clone());
    }
    (b.build(), poly)
}

/// Whether the pour and the plane have copper; checks that none of it leaves the board, that the pour in tiles agrees
/// and that the spoke checks run.
fn copper_at(case: &Case, off: Coord, w: Coord) -> (bool, bool) {
    let (b, poly) = &board(case, off, w);
    let rule = ModelClearance::new(b);
    let g = from_model(b);
    let fill = pour_polygon(&g, b, *poly, &rule).unwrap();
    let mut cache = PourCache::with_form(6 * MM, FillForm::Merged);
    let tiled = cache.pour(&g, b, *poly, &rule).unwrap();
    assert_eq!(fill.is_empty(), tiled.is_empty());
    let _ = cache.thermal_report(&g, *poly);
    let area = Rect::new(Point::new(off, off), Point::new(off + w, off + 20 * MM));
    for s in fill.iter().chain(&tiled) {
        let bb = s.bbox();
        assert!(area.contains(bb.min) && area.contains(bb.max), "{bb:?}");
    }
    let planes = PlaneCache::build(b, PlaneOpts::default());
    let _ = planes.relief_report();
    let plane = planes.layer(1).unwrap().copper();
    for p in plane.iter().flatten().flatten() {
        let p = tr_geom::boolean::pt(*p);
        assert!(area.contains(Point::new(p.x, p.y)), "{p:?}");
    }
    (!fill.is_empty(), !plane.is_empty())
}

/// [`copper_at`] of the board at zero; the same one far from zero must agree.
fn copper(case: Case) -> (bool, bool) {
    let mut crowded = case.clone();
    crowded.crowded = true;
    let here = copper_at(&case, 0, 30 * MM);
    for off in [700 * MM, -1000 * MM] {
        assert_eq!(copper_at(&case, off, 30 * MM), here, "moved by {off}");
    }
    for off in [0, 700 * MM] {
        copper_at(&crowded, off, 30 * MM);
    }
    here
}

fn relief(conductor_width: Coord, air_gap: Coord) -> ConnectStyle {
    ConnectStyle::Relief {
        conductor_width,
        entries: 4,
        air_gap,
    }
}

/// 9000 mil is below any limit but large; 214748 mil is the largest length the board file can hold.
const HUGE: [f64; 4] = [9_000.0, 40_000.0, 90_000.0, 214_748.0];

#[test]
fn huge_gaps_and_widths_do_not_crash_pours_and_planes() {
    let small = mil(10.0);
    assert_eq!(copper(Case::default()), (true, true));
    for huge in HUGE.map(mil).into_iter().chain([Coord::MAX / 8]) {
        // with a huge gap only the conductors of the via are left
        let pour = |style| rules(vec![RuleKind::PolygonConnect { style }]);
        assert_eq!(copper(pour(relief(small, huge))), (true, true));
        assert_eq!(copper(pour(relief(huge, small))), (true, true));
        let own = Case {
            own: Some(relief(small, huge)),
            ..Case::default()
        };
        assert_eq!(copper(own), (true, true));
        let gap = huge;
        assert!(!copper(rules(vec![RuleKind::Clearance { gap }])).0);
        let polygon = Case {
            polygon_clearance: Some(huge),
            ..Case::default()
        };
        assert!(!copper(polygon).0);
        let plane = rules(vec![RuleKind::PlaneClearance { gap }]);
        assert_eq!(copper(plane), (true, false));
        for (style, expansion) in [
            (relief(small, huge), small),
            (relief(huge, small), small),
            (relief(small, small), huge),
            (relief(huge, huge), huge),
        ] {
            let k = RuleKind::PlaneConnectFull {
                pad: style,
                via: style,
                pad_expansion: expansion,
                via_expansion: expansion,
                relief_angle: None,
            };
            assert!(copper(rules(vec![k])).0);
        }
    }
}

#[test]
fn a_huge_distance_from_the_board_edge_leaves_no_copper() {
    for huge in HUGE.map(mil).into_iter().chain([Coord::MAX / 8]) {
        let edge = rules(vec![RuleKind::BoardOutlineClearance { gap: huge }]);
        assert_eq!(copper(edge), (false, false));
        let pullback = Case {
            pullback: Some(huge),
            ..Case::default()
        };
        assert_eq!(copper(pullback), (true, false));
        let neck = Case {
            neck_from_rule: true,
            ..rules(vec![RuleKind::Width {
                width: Range3::fixed(huge),
            }])
        };
        assert!(!copper(neck).0);
    }
}

/// The distance counts in full on a long board too: 90 000 mil is 2286 mm, more than any board has.
#[test]
fn a_distance_longer_than_250_mm_is_kept_in_full() {
    let edge = |gap| rules(vec![RuleKind::BoardOutlineClearance { gap }]);
    let clear = |gap| rules(vec![RuleKind::PlaneClearance { gap }]);
    let wide = 900 * MM;
    assert_eq!(copper_at(&edge(mil(90_000.0)), 0, wide), (false, false));
    // the other net's via is 20 mm from the left side, so 300 mm leaves the right part and 1000 mm nothing
    assert!(copper_at(&clear(300 * MM), 0, wide).1);
    assert!(!copper_at(&clear(1000 * MM), 0, wide).1);
}

/// The plane of a board of 2 x 2 m with one via of its net at (-990, 990) mm, tied by two conductors (45 degrees and
/// the opposite one) of the width `conductor` behind an air gap that covers the whole board, read from a rule record.
fn plane_with_two_conductors(conductor: &str) -> tr_geom::boolean::Shapes {
    let mut b = Board::builder(4, 16 * MM / 10);
    let m = 1000 * MM;
    b.outline_rect(Rect::new(Point::new(-m, -m), Point::new(m, m)));
    let gnd = b.net("GND");
    let mut st = b.board().stackup().clone();
    for e in &mut st.entries {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            (*kind, *plane_net) = (CopperKind::Plane, Some("GND".into()));
        }
    }
    b.stackup(st);
    b.add_via(
        Point::new(-990 * MM, 990 * MM),
        600 * UM,
        300 * UM,
        Some(gnd),
    );
    let mut raw: Vec<(String, String)> = [
        ("RULEKIND", "PlaneConnect"),
        ("NAME", "wide"),
        ("ENABLED", "TRUE"),
        ("SCOPE1EXPRESSION", "All"),
        ("SCOPE2EXPRESSION", "All"),
    ]
    .map(|(k, v)| (k.into(), v.into()))
    .to_vec();
    for prefix in ["PAD", "VIA"] {
        for (k, v) in [
            ("PLANECONNECTSTYLE", "Relief"),
            ("RELIEFENTRIES", "2"),
            ("RELIEFCONDUCTORWIDTH", conductor),
            ("RELIEFAIRGAP", "214748.3647mil"),
            ("RELIEFEXPANSION", "10mil"),
        ] {
            raw.push((format!("{prefix}.{k}"), v.into()));
        }
    }
    b.add_rule_record(None, raw);
    let b = b.build();
    let opts = PlaneOpts {
        tile: m,
        ..PlaneOpts::default()
    };
    let planes = PlaneCache::build(&b, opts);
    let _ = planes.relief_report();
    planes.layer(1).unwrap().copper()
}

/// Whether `plane` has copper at (`x`, `y`) mm.
fn copper_at_mm(plane: &tr_geom::boolean::Shapes, x: Coord, y: Coord) -> bool {
    let dot = tr_geom::shape::Shape::Circle {
        c: tr_geom::shape::Pt::new(x * MM, y * MM),
        r: UM,
    };
    let dot = tr_geom::boolean::to_polys(&dot, UM, false);
    !tr_geom::boolean::intersection(plane, &dot).is_empty()
}

/// The widest conductor a file can hold reaches half its width, 2727.3 mm, to each side of its axis. Seen from the
/// via, (900, -900) mm lies across the axis at 1890 * sqrt(2) = 2672.9 mm: copper. (997, -997) mm lies at
/// 1987 * sqrt(2) = 2810.0 mm: in the air gap. A conductor of 150 000 mil reaches 1905 mm and leaves both bare
/// (review tracetium-app#145 r2-1: the width was cut like a distance and the first point lost its copper).
#[test]
fn a_conductor_wider_than_the_board_keeps_all_the_copper_it_covers() {
    let half = tr_model::units::to_mm(tr_model::units::MAX_REFEDA) / 2.0;
    let across = |d: f64| d * std::f64::consts::SQRT_2;
    assert!(across(1890.0) < half && half < across(1987.0));
    let widest = plane_with_two_conductors("214748.3647mil");
    assert!(copper_at_mm(&widest, 900, -900));
    assert!(!copper_at_mm(&widest, 997, -997));
    // along the axis the conductors cross the whole board
    assert!(copper_at_mm(&widest, 0, 0));
    let narrower = plane_with_two_conductors("150000mil");
    assert!(!copper_at_mm(&narrower, 900, -900));
    assert!(copper_at_mm(&narrower, 0, 0));
}

/// The pour and the plane of a 30 x 20 mm board whose pour outline is 5 mm larger than the board on every side.
fn copper_past_the_edge(case: &Case) -> (Vec<Shape>, tr_geom::boolean::Shapes) {
    let (b, _) = board(case, 0, 30 * MM);
    let mut b = BoardBuilder::from_board(b);
    let gnd = b.net("GND");
    let around = Rect::new(Point::new(-5 * MM, -5 * MM), Point::new(35 * MM, 25 * MM));
    let settings = PourSettings::default();
    let poly = b.add_polygon(
        "OVER",
        Layer::Copper(3),
        Contour::rect(around),
        Some(gnd),
        settings,
    );
    let b = b.build();
    let rule = ModelClearance::new(&b);
    let fill = pour_polygon(&from_model(&b), &b, poly, &rule).unwrap();
    let plane = PlaneCache::build(&b, PlaneOpts::default());
    (fill, plane.layer(1).unwrap().copper())
}

/// A negative distance from the board edge, of a rule or as the pull-back of a plane, counts as 0: the copper is the
/// one of a board that asks for no distance, all of it on the board (review tracetium-app#145 r2-2: the outline was
/// grown by the distance and the plane left the board by more than a metre).
#[test]
fn a_negative_distance_from_the_board_edge_counts_as_zero() {
    let case = |gap: Coord, pullback: Coord| Case {
        pullback: Some(pullback),
        ..rules(vec![RuleKind::BoardOutlineClearance { gap }])
    };
    let zero = copper_past_the_edge(&case(0, 0));
    assert!(!zero.0.is_empty() && !zero.1.is_empty());
    let area = Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM));
    let file = tr_model::units::MAX_REFEDA;
    for d in [-mil(1.0), -MM, -file, Coord::MIN / 8] {
        for (gap, pullback) in [(d, d), (d, 0), (0, d)] {
            let got = copper_past_the_edge(&case(gap, pullback));
            for s in &got.0 {
                let bb = s.bbox();
                assert!(
                    area.contains(bb.min) && area.contains(bb.max),
                    "{d}: {bb:?}"
                );
            }
            for p in got.1.iter().flatten().flatten() {
                let p = tr_geom::boolean::pt(*p);
                assert!(area.contains(Point::new(p.x, p.y)), "{d}: {p:?}");
            }
            assert!(got == zero, "rule {gap}, pull-back {pullback}");
            copper_at(&case(gap, pullback), 0, 30 * MM);
        }
    }
}
