//! "Pour Over Same Net" as measured on RefEDA (Q-438): what each of the three
//! styles does with the copper of its own net, all nine pairs of overlapping
//! pours, and the pour order. The expected values are the measured ones.

use tr_geom::dist::contains_point;
use tr_geom::model::*;
use tr_geom::shape::{Coord, MM, UM};
use tr_model::*;

const TOP: Layer = Layer::Copper(0);
const GAP: Coord = 254 * UM;
const STYLES: [PourOver; 3] = [
    PourOver::Nothing,
    PourOver::AllSameNetObjects,
    PourOver::SameNetPolygonsOnly,
];
const RELIEF: ConnectStyle = ConnectStyle::Relief {
    conductor_width: 254 * UM,
    entries: 4,
    air_gap: 254 * UM,
};

fn at(x: Coord, y: Coord) -> Point {
    Point::new(x * 10 * UM, y * 10 * UM)
}

fn square(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Contour {
    Contour::rect(Rect::new(at(x0, y0), at(x1, y1)))
}

/// 40 × 30 mm, one clearance rule of 10 mil, thermal relief with spokes
/// along the axes.
fn board() -> (BoardBuilder, NetId, NetId) {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(at(0, 0), at(4000, 3000)));
    b.add_rule(
        "gap",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: GAP },
    );
    b.add_rule(
        "connect",
        1,
        Scope::All,
        Scope::All,
        RuleKind::PolygonConnectFull {
            th_pad: RELIEF,
            smd_pad: RELIEF,
            via: RELIEF,
            th_pad_angle: 90.0,
            smd_pad_angle: 90.0,
            via_angle: 90.0,
            th_pad_auto: None,
            smd_pad_auto: None,
            via_auto: None,
        },
    );
    let (gnd, vcc) = (b.net("GND"), b.net("VCC"));
    (b, gnd, vcc)
}

fn settings(over: PourOver, priority: u32) -> PourSettings {
    let mut s = PourSettings {
        priority,
        remove_dead_copper: false,
        ..PourSettings::default()
    };
    s.set_pour_over(over);
    s
}

fn copper(b: &Board, id: PolygonId, p: Point) -> bool {
    let fill = b.polygon(id).unwrap().fill.as_deref().unwrap_or(&[]);
    fill.iter()
        .any(|s| contains_point(&tr_geom::shape::Shape::Polygon(poly_of(s, UM)), p))
}

fn pour(b: &mut BoardBuilder) {
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    pour_all(&mut g, b, &rule);
}

#[test]
fn copper_of_the_same_net_under_the_three_styles() {
    for over in STYLES {
        let (mut b, gnd, _) = board();
        let net = Some(gnd);
        b.add_track(TOP, at(500, 500), at(500, 1000), 250 * UM, net);
        b.add_arc(TOP, at(1000, 700), 2 * MM, 0.0, 180.0, 250 * UM, net);
        b.add_fill(TOP, at(1500, 500), at(1800, 900), 0.0, net);
        let area = |x: Coord| tr_model::Shape::new(square(x, 500, x + 300, 900));
        b.add_region(TOP, area(2000), RegionKind::Copper, net);
        b.add_region(TOP, area(2500), RegionKind::Copper, None);
        b.add_smd_pad(None, "1", at(600, 2000), TOP, PadShape::rect(MM, MM), net);
        b.add_via(at(1200, 2000), MM, 500 * UM, net);
        // a pad and a via with their own track to the right
        b.add_smd_pad(None, "2", at(1800, 2000), TOP, PadShape::rect(MM, MM), net);
        b.add_track(TOP, at(1800, 2000), at(2100, 2000), 250 * UM, net);
        b.add_via(at(2600, 2000), MM, 500 * UM, net);
        b.add_track(TOP, at(2600, 2000), at(2900, 2000), 250 * UM, net);
        let set = settings(over, 0);
        let id = b.add_polygon("P", TOP, square(100, 100, 3900, 2900), net, set);
        pour(&mut b);
        let all = over == PourOver::AllSameNetObjects;
        let has = |x, y| copper(b.board(), id, at(x, y));

        // on the object, and half a clearance beside it
        for (what, on, beside, expected) in [
            ("track", (500, 700), (525, 700), all),
            ("arc", (1000, 900), (1000, 925), all),
            ("fill", (1650, 700), (1812, 700), all),
            ("region with the net", (2150, 700), (2312, 700), all),
            ("region without a net", (2650, 700), (2812, 700), false),
        ] {
            assert_eq!(has(on.0, on.1), expected, "{over:?}: on the {what}");
            assert_eq!(has(beside.0, beside.1), expected, "{over:?}: at the {what}");
        }
        // spokes right, left, up, down, and the gap between two of them
        for (what, x, right) in [
            ("pad", 600, true),
            ("via", 1200, true),
            ("pad with a track", 1800, all),
            ("via with a track", 2600, all),
        ] {
            let d = 62;
            let spokes = [(d, 0), (-d, 0), (0, d), (0, -d)].map(|(i, j)| has(x + i, 2000 + j));
            assert_eq!(spokes, [right, true, true, true], "{over:?}: {what}");
            assert!(!has(x + 52, 2052), "{over:?}: relief of the {what}");
        }
        assert!(has(3500, 1500), "{over:?}: free area");
    }
}

/// The pair on one net: `[first alone, first in the overlap, second in the
/// overlap, second alone]`, and that the one that gives way keeps the gap.
fn pair(first: PourOver, second: PourOver, cached: bool) -> ([bool; 4], BoardBuilder) {
    let (mut b, gnd, _) = board();
    let one = square(500, 500, 2000, 2000);
    let two = square(1500, 1000, 3000, 2500);
    // the record order is the reverse of the pour order: only the priority counts
    let q = b.add_polygon("SECOND", TOP, two, Some(gnd), settings(second, 7));
    let p = b.add_polygon("FIRST", TOP, one, Some(gnd), settings(first, 3));
    assert_eq!(pour_order(b.board()), vec![p, q]);
    if cached {
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        PourCache::new(PourCache::RECOMMENDED_TILE).pour_all(&mut g, &mut b, &rule);
    } else {
        pour(&mut b);
    }
    let has = |id, x, y| copper(b.board(), id, at(x, y));
    let seen = [
        has(p, 700, 700),
        has(p, 1750, 1500),
        has(q, 1750, 1500),
        has(q, 2800, 2300),
    ];
    // left edge of the second pour at x = 15 mm, right edge of the first at 20 mm
    if !seen[1] {
        assert!(
            !has(p, 1475, 1500) && has(p, 1473, 1500),
            "gap of the first"
        );
    }
    if !seen[2] {
        assert!(
            !has(q, 2025, 1500) && has(q, 2027, 1500),
            "gap of the second"
        );
    }
    (seen, b)
}

#[test]
fn nine_pairs_of_overlapping_pours_of_one_net() {
    use PourOver::Nothing;
    for cached in [false, true] {
        for first in STYLES {
            for second in STYLES {
                let expected = match (first == Nothing, second == Nothing) {
                    // the style without pouring over gives way whichever is first
                    (true, false) => [true, false, true, true],
                    (false, true) => [true, true, false, true],
                    // both: pour order
                    (true, true) => [true, true, false, true],
                    // neither: both whole, the copper overlaps
                    (false, false) => [true; 4],
                };
                let (seen, _) = pair(first, second, cached);
                assert_eq!(seen, expected, "{first:?} then {second:?}, {cached}");
            }
        }
    }
}

/// The way given does not change the order against other nets: a pour between
/// the two in the pour order still gives way to the first.
#[test]
fn a_foreign_pour_between_the_pair_keeps_its_place() {
    let (mut b, gnd, vcc) = board();
    let mut add = |name: &str, o, net, over, order| {
        b.add_polygon(name, TOP, o, Some(net), settings(over, order))
    };
    let p = add("P", square(500, 500, 2000, 2000), gnd, PourOver::Nothing, 0);
    let v = add("V", square(300, 300, 1000, 1000), vcc, STYLES[1], 1);
    let q = add("Q", square(1500, 1000, 3000, 2500), gnd, STYLES[1], 2);
    pour(&mut b);
    let has = |id, x, y| copper(b.board(), id, at(x, y));
    assert!(has(p, 700, 700) && !has(v, 700, 700) && has(v, 400, 400));
    assert!(!has(p, 1750, 1500) && has(q, 1750, 1500));
}

/// Repour All: ascending pour index; the old copper does not matter, and a
/// small pour of another net under a large one poured first gets no copper.
#[test]
fn pour_order_of_a_small_pour_inside_a_large_one() {
    for small_first in [false, true] {
        let (mut b, gnd, vcc) = board();
        let set = |order| settings(PourOver::AllSameNetObjects, order);
        let (s, l) = if small_first { (0, 1) } else { (1, 0) };
        let large = square(200, 200, 3800, 2800);
        let large = b.add_polygon("LARGE", TOP, large, Some(gnd), set(l));
        let small = square(1000, 1000, 1500, 1500);
        let small = b.add_polygon("SMALL", TOP, small, Some(vcc), set(s));
        for round in 0..2 {
            pour(&mut b);
            let has = |id, x, y| copper(b.board(), id, at(x, y));
            assert_eq!(has(small, 1250, 1250), small_first, "round {round}");
            assert_eq!(has(large, 1250, 1250), !small_first, "round {round}");
            assert_eq!(has(large, 1513, 1250), !small_first, "round {round}");
            assert!(has(large, 1530, 1250));
        }
        // the other order over the copper of this one
        b.polygon_mut(large).unwrap().settings.priority = s;
        b.polygon_mut(small).unwrap().settings.priority = l;
        pour(&mut b);
        assert_eq!(copper(b.board(), small, at(1250, 1250)), !small_first);
        assert_eq!(copper(b.board(), large, at(1250, 1250)), small_first);
    }
}

/// The incremental cache follows edits of the later pour: moved, removed,
/// changed to the style that gives way itself.
#[test]
fn the_cache_follows_the_later_pour() {
    let (_, mut b) = pair(PourOver::Nothing, PourOver::AllSameNetObjects, false);
    let id = |b: &BoardBuilder, name: &str| {
        let all = b.board().polygons();
        let found = all.iter().find(|p| p.name == name).unwrap();
        found.id
    };
    let (p, q) = (id(&b, "FIRST"), id(&b, "SECOND"));
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    let has = |b: &BoardBuilder, x, y| copper(b.board(), p, at(x, y));
    assert!(!has(&b, 1750, 1500));

    b.polygon_mut(q).unwrap().outline = square(1800, 1000, 3000, 2500);
    cache.apply(&mut g, &mut b, &rule);
    assert!(has(&b, 1750, 1500) && !has(&b, 1900, 1500), "moved");

    let nothing = settings(PourOver::Nothing, 7);
    b.polygon_mut(q).unwrap().settings = nothing;
    cache.apply(&mut g, &mut b, &rule);
    assert!(has(&b, 1900, 1500), "both give way: pour order");

    let over = settings(PourOver::SameNetPolygonsOnly, 7);
    b.polygon_mut(q).unwrap().settings = over;
    cache.apply(&mut g, &mut b, &rule);
    assert!(!has(&b, 1900, 1500));

    b.remove(q);
    cache.apply(&mut g, &mut b, &rule);
    assert!(has(&b, 1900, 1500), "removed");
}

/// A later pour that reaches to the edge of the coordinate range, and a
/// clearance from a damaged file.
#[test]
fn a_huge_later_pour_does_not_panic() {
    for (far, gap) in [
        (MM * 1000, GAP),
        (MM * 1000, MM * 20),
        (MM, MM * 40),
        (MM, MM * 5000),
        (MM, Coord::MAX / 4),
    ] {
        let (mut b, gnd, _) = board();
        let mut set = settings(PourOver::Nothing, 0);
        set.clearance = Some(gap);
        let one = square(500, 500, 2000, 2000);
        let p = b.add_polygon("P", TOP, one, Some(gnd), set);
        let huge = Rect::new(at(1500, 1000), Point::new(20 * MM + far, 20 * MM + far));
        let set = settings(PourOver::AllSameNetObjects, 1);
        b.add_polygon("Q", TOP, Contour::rect(huge), Some(gnd), set);
        let p = b.board().polygon(p).unwrap();
        let zone = zone_of(b.board(), p, UM);
        let has = |x, y| {
            let shapes = to_model_shapes(&zone.shapes);
            shapes
                .iter()
                .any(|s| contains_point(&tr_geom::shape::Shape::Polygon(poly_of(s, UM)), at(x, y)))
        };
        assert!(!has(1750, 1500));
        assert_eq!(has(700, 700), gap == GAP, "clearance {gap}");
    }
}
