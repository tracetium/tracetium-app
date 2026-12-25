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
    /// Keep-Out track, board cut-out, turned pads, an L-shaped region and a text.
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
        for (x, net) in [(5, gnd), (25, sig)] {
            let shape = PadShape::rect(2 * MM, MM);
            let pad = b.add_smd_pad(None, "1", at(x * MM, 15 * MM), top, shape, Some(net));
            b.pad_mut(pad).unwrap().rotation = 30.0;
        }
        let corner = [(1, 1), (4, 1), (4, 2), (2, 2), (2, 4), (1, 4)];
        let corner = corner.map(|(x, y)| at(x * MM, y * MM));
        let shape = Shape::new(Contour::from_points(corner));
        b.add_region(top, shape, RegionKind::Copper, Some(sig));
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
