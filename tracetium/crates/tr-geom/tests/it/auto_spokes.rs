//! Conductors Auto and Min Distance of a polygon connect rule, and the fixed spokes that were measured with them
//! (Q-438): 557 reliefs of synthetic boards poured by RefEDA, read from the stored copper. The numbers below are the
//! measured ones (mil, land frame), not calculated by the code under test.

use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::shape::Pt;
use tr_model::*;

const MIL: Coord = 25_400 * tr_geom::shape::NM;

#[derive(Clone, Copy, PartialEq)]
enum Land {
    Pad,
    Smd,
    Via,
}

/// Pours one land of 10 mil air gap under `rule` and returns the points (mil, land frame) of `probes` that are
/// copper, with the spokes expected and found by the starved-thermal check.
fn relief(
    land: Land,
    shape: &PadShape,
    rot: f64,
    rule: &str,
    probes: &[(f64, f64)],
) -> (Vec<(f64, f64)>, u8, u8) {
    let at = Point::new(500 * MIL, 500 * MIL);
    let mut b = Board::builder(2, 1_600_000 * tr_geom::shape::NM);
    b.outline_rect(Rect::new(
        Point::new(0, 0),
        Point::new(1000 * MIL, 1000 * MIL),
    ));
    let gnd = b.net("GND");
    b.add_rule_record(None, pc_record(rule));
    let id: ObjectId = match land {
        Land::Pad => {
            let hole = Hole::round(4 * MIL, true);
            let p = b.add_th_pad(None, "1", at, shape.clone(), hole, Some(gnd));
            b.pad_mut(p).unwrap().rotation = rot;
            p.into()
        }
        Land::Smd => {
            let p = b.add_smd_pad(None, "1", at, Layer::Copper(0), shape.clone(), Some(gnd));
            b.pad_mut(p).unwrap().rotation = rot;
            p.into()
        }
        Land::Via => {
            let PadShape::Simple { size_x, .. } = shape else {
                panic!("a via is round");
            };
            b.add_via(at, *size_x, 4 * MIL, Some(gnd)).into()
        }
    };
    let area = Contour::rect(Rect::new(
        Point::new(100 * MIL, 100 * MIL),
        Point::new(900 * MIL, 900 * MIL),
    ));
    let settings = PourSettings {
        min_neck: 0,
        remove_dead_copper: false,
        ..PourSettings::default()
    };
    let poly = b.add_polygon("P", Layer::Copper(0), area, Some(gnd), settings);
    let g = from_model(b.board());
    let clearance = ModelClearance::new(b.board());
    let mut cache = PourCache::new(200 * MIL);
    let fill = cache.pour(&g, b.board(), poly, &clearance).unwrap();
    let copper = |&(x, y): &(f64, f64)| {
        let (s, c) = rot.to_radians().sin_cos();
        let mil = |v: f64| (v * MIL as f64).round() as Coord;
        let p = Pt::new(at.x + mil(x * c - y * s), at.y + mil(x * s + y * c));
        fill.iter().any(|s| {
            let area = tr_geom::model::poly_of(s, 1000 * tr_geom::shape::NM);
            tr_geom::dist::contains_point(&tr_geom::shape::Shape::Polygon(area), p)
        })
    };
    let checks = cache.thermal_report(&g, poly);
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].id, id.0);
    let hit = probes.iter().filter(|p| copper(p)).copied().collect();
    (hit, checks[0].expected, checks[0].connected)
}

/// A polygon connect rule record with the keys of `text` (`KEY=value|…`).
fn pc_record(text: &str) -> Vec<(String, String)> {
    let text = format!("RULEKIND=PolygonConnect|NAME=pc|PRIORITY=1|{text}");
    text.split('|')
        .map(|e| {
            let (k, v) = e.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect()
}

fn mil(v: f64) -> Coord {
    (v * MIL as f64).round() as Coord
}

fn simple(kind: PadShapeKind, x: f64, y: f64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mil(x),
        size_y: mil(y),
        offset: Point::new(0, 0),
    }
}

fn auto(width: f64, min_distance: f64) -> String {
    let on = if min_distance > 0.0 { "TRUE" } else { "FALSE" };
    format!(
        "CONNECTSTYLE=Relief|RELIEFCONDUCTORWIDTH={width}mil|RELIEFENTRIES=4|POLYGONRELIEFANGLE=90 Angle|AIRGAPWIDTH=10mil|CONDUCTORBYPADEDGE=TRUE|MINDISTANCE={min_distance}mil|ENABLEMINDISTANCE={on}"
    )
}

fn fixed(entries: u8, angle: u16) -> String {
    format!(
        "CONNECTSTYLE=Relief|RELIEFCONDUCTORWIDTH=10mil|RELIEFENTRIES={entries}|POLYGONRELIEFANGLE={angle} Angle|AIRGAPWIDTH=10mil"
    )
}

type Four = [(f64, f64); 4];

/// The middle of the air gap in the middle of every side and of every corner of an `x` × `y` land; `diagonal` = how
/// far the outline is from (±(x − y) / 2, 0) under 45°.
fn sides_and_corners(x: f64, y: f64, diagonal: f64) -> (Four, Four) {
    let (hx, hy) = (x / 2.0 + 5.0, y / 2.0 + 5.0);
    let d = (diagonal + 5.0) * std::f64::consts::FRAC_1_SQRT_2;
    let cx = (x - y) / 2.0;
    (
        [(hx, 0.0), (0.0, hy), (-hx, 0.0), (0.0, -hy)],
        [(cx + d, d), (-cx - d, d), (-cx - d, -d), (cx + d, -d)],
    )
}

#[test]
fn auto_puts_one_spoke_in_the_middle_of_every_edge_of_the_land() {
    use PadShapeKind::*;
    let octagon = Chamfered {
        chamfer_pct: 50,
        corners: 15,
    };
    let sq2 = std::f64::consts::SQRT_2;
    // (shape, x, y, outline from the diagonal's start, spokes on right / top / left / bottom, on the corners)
    let cases = [
        (Rect, 60.0, 60.0, 30.0 * sq2, [true; 4], false),
        (Rect, 80.0, 40.0, 20.0 * sq2, [true; 4], false),
        (Round, 60.0, 60.0, 30.0, [false; 4], true),
        (Round, 80.0, 40.0, 20.0, [false, true, false, true], true),
        (octagon, 80.0, 80.0, 30.0 * sq2, [true; 4], true),
        (
            RoundedRect { radius_pct: 50 },
            80.0,
            40.0,
            10.0 * sq2 + 10.0,
            [true; 4],
            true,
        ),
    ];
    for (kind, x, y, diagonal, on_side, on_corner) in cases {
        let (sides, corners) = sides_and_corners(x, y, diagonal);
        let mut want: Vec<(f64, f64)> = sides
            .into_iter()
            .zip(on_side)
            .filter_map(|(p, on)| on.then_some(p))
            .collect();
        if on_corner {
            want.extend(corners);
        }
        let probes: Vec<_> = sides.into_iter().chain(corners).collect();
        for land in [Land::Pad, Land::Smd, Land::Via] {
            if land == Land::Via && (kind != Round || x != y) {
                continue;
            }
            for rot in [0.0, 30.0, 45.0, 90.0, 180.0] {
                if land == Land::Via && rot != 0.0 {
                    continue;
                }
                let shape = simple(kind, x, y);
                let (got, expected, connected) =
                    relief(land, &shape, rot, &auto(10.0, 0.0), &probes);
                let what = format!("{kind:?} {x} x {y} at {rot}°");
                assert_eq!(got, want, "{what}");
                let n = want.len() as u8;
                assert_eq!((expected, connected), (n, n), "{what}");
            }
        }
    }
}

#[test]
fn an_edge_shorter_than_the_conductor_gets_no_spoke() {
    use PadShapeKind::*;
    let count = |shape: PadShape| {
        let (_, _, connected) = relief(Land::Smd, &shape, 0.0, &auto(10.0, 0.0), &[]);
        connected
    };
    assert_eq!(count(simple(Rect, 60.0, 9.9)), 2);
    assert_eq!(count(simple(Rect, 60.0, 10.0)), 4);
    // corner arcs 9.74 and 10.05 mil long
    let rounded = |r: f64| {
        let radius_pct = 20;
        let short = r * 2.0 * 100.0 / f64::from(radius_pct);
        simple(RoundedRect { radius_pct }, short + 20.0, short)
    };
    assert_eq!(count(rounded(6.2)), 4);
    assert_eq!(count(rounded(6.4)), 8);
    // small round lands
    for (diameter, spokes) in [(12.6, 0), (12.9, 2), (15.4, 2), (15.8, 4)] {
        assert_eq!(
            count(simple(Round, diameter, diameter)),
            spokes,
            "{diameter}"
        );
    }
}

#[test]
fn a_land_without_a_long_enough_edge_is_reported_as_not_connected() {
    let shape = simple(PadShapeKind::Round, 12.0, 12.0);
    let (_, expected, connected) = relief(Land::Smd, &shape, 0.0, &auto(10.0, 0.0), &[]);
    assert_eq!((expected, connected), (1, 0));
}

#[test]
fn min_distance_keeps_the_longest_edges_that_are_far_enough_apart() {
    use PadShapeKind::*;
    let octagon = simple(
        Chamfered {
            chamfer_pct: 50,
            corners: 15,
        },
        80.0,
        80.0,
    );
    let (square, via) = (simple(Rect, 60.0, 60.0), simple(Round, 40.0, 40.0));
    let count = |land, shape: &PadShape, width, min| {
        let (_, _, connected) = relief(land, shape, 0.0, &auto(width, min), &[]);
        connected
    };
    for (land, shape, width, all, fewer, counts) in [
        (Land::Via, &via, 10.0, 21.3, 21.5, (4, 2)),
        (Land::Via, &via, 5.0, 26.3, 26.5, (4, 2)),
        (Land::Smd, &square, 10.0, 50.0, 50.1, (4, 2)),
        (Land::Smd, &square, 20.0, 39.9, 40.1, (4, 2)),
        (Land::Smd, &octagon, 10.0, 24.0, 24.3, (8, 4)),
    ] {
        assert_eq!(count(land, shape, width, all), counts.0, "{all} mil");
        assert_eq!(count(land, shape, width, fewer), counts.1, "{fewer} mil");
    }
    // one is left when not even two fit
    assert_eq!(count(Land::Via, &via, 10.0, 60.0), 1);
    // which ones stay: the long sides, else the first of equally long edges and what is far enough from it
    let which = |shape: &PadShape, x: f64, y: f64, diagonal: f64, min: f64| {
        let (sides, corners) = sides_and_corners(x, y, diagonal);
        let probes: Vec<_> = sides.into_iter().chain(corners).collect();
        relief(Land::Smd, shape, 0.0, &auto(10.0, min), &probes).0
    };
    let sq2 = std::f64::consts::SQRT_2;
    let wide = simple(Rect, 80.0, 40.0);
    assert_eq!(
        which(&wide, 80.0, 40.0, 20.0 * sq2, 60.0),
        [(0.0, 25.0), (0.0, -25.0)]
    );
    assert_eq!(
        which(&square, 60.0, 60.0, 30.0 * sq2, 60.0),
        [(35.0, 0.0), (-35.0, 0.0)]
    );
    assert_eq!(
        which(&octagon, 80.0, 80.0, 30.0 * sq2, 60.0),
        [(0.0, 45.0), (0.0, -45.0)]
    );
    let round = simple(Round, 40.0, 40.0);
    let (_, corners) = sides_and_corners(40.0, 40.0, 20.0);
    assert_eq!(
        which(&round, 40.0, 40.0, 20.0, 30.0),
        [corners[0], corners[2]]
    );
}

#[test]
fn fixed_spokes_sit_where_they_were_measured() {
    use PadShapeKind::*;
    for (kind, x, y, diagonal) in [
        (Round, 60.0, 60.0, 30.0),
        (Round, 80.0, 40.0, 20.0),
        (Rect, 60.0, 60.0, 30.0 * std::f64::consts::SQRT_2),
        (Rect, 80.0, 40.0, 20.0 * std::f64::consts::SQRT_2),
    ] {
        let (sides, corners) = sides_and_corners(x, y, diagonal);
        let probes: Vec<_> = sides.into_iter().chain(corners).collect();
        for (entries, angle, want) in [
            (4, 90, sides.to_vec()),
            (4, 45, corners.to_vec()),
            (2, 90, vec![sides[0], sides[2]]),
            (2, 45, vec![corners[0], corners[2]]),
        ] {
            for rot in [0.0, 30.0] {
                let shape = simple(kind, x, y);
                let (got, ..) = relief(Land::Smd, &shape, rot, &fixed(entries, angle), &probes);
                assert_eq!(
                    got, want,
                    "{kind:?} {x} x {y}: {entries} at {angle}°, land at {rot}°"
                );
            }
        }
    }
}

/// Both edges of every 45° spoke, so a spoke beside its place by a mil is found: the round ends of a slightly oval
/// land are close together, and its turned axis is known only as well as their rounded centres.
#[test]
fn diagonal_spokes_of_a_slightly_oval_land_start_in_its_round_ends() {
    for x in [80.0, 50.0, 45.0, 41.0] {
        let (_, corners) = sides_and_corners(x, 40.0, 20.0);
        let edge = 4.8 * std::f64::consts::FRAC_1_SQRT_2;
        let probes: Vec<_> = corners
            .iter()
            .flat_map(|&(x, y)| {
                let (dx, dy) = (-edge * y.signum(), edge * x.signum());
                [(x + dx, y + dy), (x - dx, y - dy)]
            })
            .collect();
        for rot in [0.0, 10.0, 17.0, 30.0, 33.3, 45.0, 61.0, 123.4] {
            let shape = simple(PadShapeKind::Round, x, 40.0);
            let (got, ..) = relief(Land::Smd, &shape, rot, &fixed(4, 45), &probes);
            assert_eq!(got, probes, "{x} x 40 at {rot}°");
        }
    }
}
