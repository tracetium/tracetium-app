//! Hatched pours as measured on RefEDA 26 (Q-438, Q-485, Q-449): closed outlines, the grid, two hatched pours of one
//! net over each other, and the spokes of thermal reliefs. All lengths are in mil, the expected values are the
//! measured ones.

use tr_geom::dist::contains_point;
use tr_geom::model::*;
use tr_geom::shape::{Coord, MM, UM};
use tr_model::*;

const TOP: Layer = Layer::Copper(0);

fn mil(v: f64) -> Coord {
    (v * 25.4 * UM as f64).round() as Coord
}

fn at(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn rect(r: [f64; 4]) -> Contour {
    Contour::rect(Rect::new(at(r[0], r[1]), at(r[2], r[3])))
}

/// A 3000 × 3000 board with the rule gap 12 (10 wide spokes along the axes over a gap of 10).
fn board() -> (BoardBuilder, NetId, NetId) {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(at(-1000.0, -1000.0), at(2000.0, 2000.0)));
    let gap = RuleKind::Clearance { gap: mil(12.0) };
    b.add_rule("gap", 1, Scope::All, Scope::All, gap);
    let relief = ConnectStyle::Relief {
        conductor_width: mil(10.0),
        entries: 4,
        air_gap: mil(10.0),
    };
    let connect = RuleKind::PolygonConnectFull {
        th_pad: relief,
        smd_pad: relief,
        via: relief,
        th_pad_angle: 90.0,
        smd_pad_angle: 90.0,
        via_angle: 90.0,
        th_pad_auto: None,
        smd_pad_auto: None,
        via_auto: None,
    };
    b.add_rule("connect", 1, Scope::All, Scope::All, connect);
    let (gnd, other) = (b.net("GND"), b.net("OTHER"));
    (b, gnd, other)
}

#[derive(Clone, Copy)]
struct Style {
    line: f64,
    pitch: f64,
    diagonal: bool,
    dead: bool,
}

const GRID: Style = Style {
    line: 8.0,
    pitch: 20.0,
    diagonal: false,
    dead: false,
};

/// A pour that gives way to its own net, the `n`-th in the pour order; `None`: solid.
fn pour(b: &mut BoardBuilder, net: NetId, r: [f64; 4], style: Option<Style>, n: u32) -> PolygonId {
    let mut s = PourSettings {
        priority: n,
        remove_dead_copper: style.is_some_and(|s| s.dead),
        min_neck: mil(5.0),
        ..PourSettings::default()
    };
    if let Some(h) = style {
        s.fill = PourFill::Hatched {
            track_width: mil(h.line),
            grid: mil(h.pitch),
            hatch_45: h.diagonal,
            lines: HatchLines::Both,
        };
    }
    s.set_pour_over(PourOver::Nothing);
    b.add_polygon(&format!("P{n}"), TOP, rect(r), Some(net), s)
}

fn repour(b: &mut BoardBuilder) {
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    pour_all(&mut g, b, &rule);
}

fn copper(b: &BoardBuilder, id: PolygonId, x: f64, y: f64) -> bool {
    let fill = b.board().polygon(id).unwrap().fill.as_deref();
    fill.unwrap_or(&[])
        .iter()
        .any(|s| contains_point(&tr_geom::shape::Shape::Polygon(poly_of(s, UM)), at(x, y)))
}

/// Where the copper of `id` starts and ends on the line `y` between `x0` and `x1`, to 0.05 mil.
fn runs(b: &BoardBuilder, id: PolygonId, x0: f64, x1: f64, y: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut on = false;
    for i in 0..=((x1 - x0) / 0.05) as i64 {
        let x = x0 + i as f64 * 0.05;
        let c = copper(b, id, x, y);
        match (c, on) {
            (true, false) => out.push((x, x)),
            (true, true) => out.last_mut().unwrap().1 = x,
            _ => {}
        }
        on = c;
    }
    out
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.11
}

/// The copper of `id` on `y` that covers `x`.
fn run_at(b: &BoardBuilder, id: PolygonId, x: f64, y: f64) -> (f64, f64) {
    let r = runs(b, id, x - 60.0, x + 60.0, y);
    *r.iter()
        .find(|r| r.0 <= x && x <= r.1)
        .unwrap_or_else(|| panic!("no copper at {x}, {y}: {r:?}"))
}

#[test]
fn a_hatched_pour_has_closed_outlines_and_grid_lines_on_whole_multiples_of_the_pitch() {
    let (mut b, gnd, other) = board();
    // corners off the grid
    let p = pour(&mut b, gnd, [7.0, 5.0, 407.0, 305.0], Some(GRID), 0);
    b.add_track(
        TOP,
        at(150.0, 150.0),
        at(250.0, 150.0),
        mil(10.0),
        Some(other),
    );
    repour(&mut b);
    // the outline runs on the polygon edge
    let r = runs(&b, p, 0.0, 110.0, 30.0);
    let want = [
        (3.0, 11.0),
        (16.0, 24.0),
        (36.0, 44.0),
        (56.0, 64.0),
        (76.0, 84.0),
        (96.0, 104.0),
    ];
    assert_eq!(r.len(), want.len(), "{r:?}");
    for (r, w) in r.iter().zip(want) {
        assert!(near(r.0, w.0) && near(r.1, w.1), "{r:?} {w:?}");
    }
    // along a cell the closed outline around the track shows alone: axis 5 + 12 + 4 from its axis
    for y in [150.0 - 21.0, 150.0 + 21.0] {
        for x in 150..=250 {
            let x = x as f64;
            assert!(
                copper(&b, p, x, y - 3.8) && copper(&b, p, x, y + 3.8),
                "{x}"
            );
        }
        let gap = if y < 150.0 { y + 4.2 } else { y - 4.2 };
        assert!(!copper(&b, p, 190.0, gap));
    }
}

#[test]
fn diagonal_grid_lines_are_the_pitch_apart_across_the_lines() {
    let (mut b, gnd, _) = board();
    let style = Style {
        diagonal: true,
        ..GRID
    };
    let p = pour(&mut b, gnd, [7.0, 5.0, 407.0, 305.0], Some(style), 0);
    repour(&mut b);
    let q = 20.0 * std::f64::consts::SQRT_2;
    for (i, j) in [(6, 1), (7, 0), (8, 2), (9, -3)] {
        // the crossing of x + y = i·q and x − y = j·q, and the middle of the cell beside it
        let (x, y) = ((i + j) as f64 * q / 2.0, (i - j) as f64 * q / 2.0);
        assert!(copper(&b, p, x, y));
        assert!(!copper(&b, p, x + q / 2.0, y));
        assert!(!copper(&b, p, x, y + q / 2.0));
    }
}

/// Two pours: `first` 400 × 300, the second over its right edge by 100.
fn two(first: Option<Style>, second: Option<Style>) -> (BoardBuilder, [PolygonId; 2]) {
    let (mut b, gnd, _) = board();
    let p = pour(&mut b, gnd, [0.0, 0.0, 400.0, 300.0], first, 0);
    let q = pour(&mut b, gnd, [300.0, 100.0, 700.0, 200.0], second, 1);
    b.add_via(at(63.0, 47.0), mil(30.0), mil(15.0), Some(gnd));
    b.add_via(at(603.0, 147.0), mil(30.0), mil(15.0), Some(gnd));
    repour(&mut b);
    (b, [p, q])
}

#[test]
fn a_second_hatched_pour_keeps_clear_of_the_outlines_only() {
    // line of A, line of B, axes of the outlines of B
    for (a, b, inside, outside) in [
        (8.0, 8.0, 380.0, 420.0),
        (8.0, 12.0, 378.0, 422.0),
        (12.0, 8.0, 378.0, 422.0),
        (20.0, 20.0, 368.0, 432.0),
    ] {
        for (pitch, diagonal) in [(20.0, false), (40.0, false), (50.0, false), (40.0, true)] {
            let style = |line| {
                Some(Style {
                    line,
                    pitch,
                    diagonal,
                    dead: false,
                })
            };
            let (bd, [p, q]) = two(style(a), style(b));
            for y in [113.0, 131.0, 150.0, 169.0, 187.0] {
                let r = runs(&bd, q, 340.0, 460.0, y);
                let k = r.iter().position(|r| r.0 > 400.0).unwrap();
                assert!(
                    near(r[k - 1].1, inside + b / 2.0) && near(r[k].0, outside - b / 2.0),
                    "{a} {b} {pitch} {diagonal}: {r:?}"
                );
                // both outlines are closed
                for x in [inside, outside] {
                    assert!(copper(&bd, q, x - b / 2.0 + 0.2, y));
                    assert!(copper(&bd, q, x + b / 2.0 - 0.2, y));
                }
            }
            // the first pour is what it would be alone
            assert!(near(run_at(&bd, p, 400.0, 150.0).1, 400.0 + a / 2.0));
        }
    }
}

#[test]
fn a_foreign_track_in_the_overlap_pushes_the_second_pour_behind_the_outline_of_the_first() {
    let (mut b, gnd, other) = board();
    let p = pour(&mut b, gnd, [0.0, 0.0, 400.0, 300.0], Some(GRID), 0);
    let q = pour(&mut b, gnd, [100.0, 50.0, 700.0, 250.0], Some(GRID), 1);
    b.add_track(
        TOP,
        at(250.0, 30.0),
        at(250.0, 270.0),
        mil(10.0),
        Some(other),
    );
    repour(&mut b);
    for y in [90.0, 131.0, 150.0] {
        for s in [-1.0, 1.0] {
            // the axes 21 and 41 from the track
            for (id, axis) in [(p, 21.0), (q, 41.0)] {
                let (edge, out) = (axis - 4.0, axis + 4.0);
                assert!(!copper(&b, id, 250.0 + s * (edge - 0.1), y));
                assert!(copper(&b, id, 250.0 + s * (edge + 0.1), y));
                assert!(copper(&b, id, 250.0 + s * (out - 0.1), y));
            }
        }
    }
}

#[test]
fn next_to_a_solid_pour_a_hatched_one_stays_outside() {
    for (first, second) in [(None, Some(GRID)), (Some(GRID), None)] {
        let (b, [_, q]) = two(first, second);
        for y in [115.0, 150.0, 185.0] {
            let r = runs(&b, q, 290.0, 440.0, y);
            // the solid polygon ends on its edge, the hatched one half a line behind it
            let start = if first.is_none() { 412.0 } else { 416.0 };
            assert!(near(r[0].0, start), "{r:?}");
        }
    }
}

#[test]
fn a_hatched_pour_of_another_net_stays_outside() {
    let (mut b, gnd, other) = board();
    pour(&mut b, gnd, [0.0, 0.0, 400.0, 300.0], Some(GRID), 0);
    let q = pour(&mut b, other, [300.0, 100.0, 700.0, 200.0], Some(GRID), 1);
    repour(&mut b);
    let r = runs(&b, q, 290.0, 440.0, 150.0);
    assert!(near(r[0].0, 416.0), "{r:?}");
}

#[test]
fn remove_dead_copper_takes_the_piece_inside_the_first_pour() {
    for dead in [false, true] {
        let style = Some(Style { dead, ..GRID });
        let (b, [p, q]) = two(style, style);
        assert!(copper(&b, p, 400.0, 150.0) && copper(&b, q, 420.0, 150.0));
        assert_eq!(copper(&b, q, 380.0, 150.0), !dead);
        // a narrow overlap keeps a strip with its axes 15 apart
        let (mut b, gnd, _) = board();
        pour(&mut b, gnd, [0.0, 0.0, 400.0, 300.0], style, 0);
        let q = pour(&mut b, gnd, [355.0, 100.0, 700.0, 200.0], style, 1);
        b.add_via(at(63.0, 47.0), mil(30.0), mil(15.0), Some(gnd));
        b.add_via(at(603.0, 147.0), mil(30.0), mil(15.0), Some(gnd));
        repour(&mut b);
        assert_eq!(copper(&b, q, 355.0, 150.0), !dead);
        assert_eq!(copper(&b, q, 380.0, 150.0), !dead);
        // without a pad or via of the net both pours go
        let (mut b, gnd, _) = board();
        let p = pour(&mut b, gnd, [0.0, 0.0, 400.0, 300.0], style, 0);
        let q = pour(&mut b, gnd, [300.0, 100.0, 700.0, 200.0], style, 1);
        repour(&mut b);
        assert_eq!(copper(&b, p, 400.0, 150.0), !dead);
        assert_eq!(copper(&b, q, 420.0, 150.0), !dead);
    }
}

#[test]
fn a_pour_inside_the_first_and_three_pours() {
    let (mut b, gnd, _) = board();
    let ids = [
        pour(&mut b, gnd, [0.0, 0.0, 400.0, 300.0], Some(GRID), 0),
        pour(&mut b, gnd, [200.0, 100.0, 600.0, 400.0], Some(GRID), 1),
        pour(&mut b, gnd, [100.0, 150.0, 900.0, 250.0], Some(GRID), 2),
    ];
    repour(&mut b);
    // the third keeps clear of the edges of both (x = 200, 400 and 600), of the outlines the second has beside the
    // edge of the first (axes at 380 and 420), and has copper between them
    let axes = [180.0, 220.0, 360.0, 440.0, 580.0, 620.0];
    for k in 0..3 {
        let (l, r) = (axes[2 * k], axes[2 * k + 1]);
        for y in [163.0, 175.0, 191.0] {
            assert!(near(run_at(&b, ids[2], l, y).1, l + 4.0), "{l}");
            assert!(near(run_at(&b, ids[2], r, y).0, r - 4.0), "{r}");
            assert!(runs(&b, ids[2], l + 4.2, r - 4.2, y).is_empty());
        }
    }
    // a pour that lies wholly in the grid of the first one
    let (mut b, gnd, _) = board();
    pour(&mut b, gnd, [0.0, 0.0, 400.0, 300.0], Some(GRID), 0);
    let q = pour(&mut b, gnd, [100.0, 100.0, 300.0, 200.0], Some(GRID), 1);
    repour(&mut b);
    assert!(near(run_at(&b, q, 100.0, 150.0).0, 96.0));
    assert!(near(run_at(&b, q, 300.0, 150.0).1, 304.0));
}

/// One square pad of 40 with the foreign track `t` (10 wide) near its right spoke.
fn spokes(line: f64, t: Option<(Point, Point)>) -> [bool; 4] {
    let (mut b, gnd, other) = board();
    let style = Style { line, ..GRID };
    let p = pour(&mut b, gnd, [-307.0, -313.0, 311.0, 317.0], Some(style), 0);
    let shape = PadShape::rect(mil(40.0), mil(40.0));
    b.add_smd_pad(None, "1", at(0.0, 0.0), TOP, shape, Some(gnd));
    if let Some((s, e)) = t {
        b.add_track(TOP, s, e, mil(10.0), Some(other));
    }
    repour(&mut b);
    [(25.0, 0.0), (0.0, 25.0), (-25.0, 0.0), (0.0, -25.0)].map(|(x, y)| {
        let on = |s: f64| {
            let (dx, dy) = if x == 0.0 { (s, 0.0) } else { (0.0, s) };
            copper(&b, p, x + dx, y + dy)
        };
        let whole = on(0.0);
        assert!(on(4.8) == whole && on(-4.8) == whole, "a narrowed spoke");
        assert!(!on(5.2) && !on(-5.2));
        whole
    })
}

#[test]
fn a_spoke_stands_while_the_outlines_touch_and_goes_whole() {
    assert_eq!(spokes(8.0, None), [true; 4]);
    for x in [50.0, 53.0, 54.0, 55.0, 56.0] {
        let t = (at(x, -100.0), at(x, 100.0));
        assert_eq!(
            spokes(8.0, Some(t)),
            [x >= 55.0, true, true, true],
            "track {x}"
        );
    }
}

/// The end of a track 50 from the middle of the pad, beside the axis of the spoke.
#[test]
fn a_track_end_beside_a_spoke_removes_it_up_to_the_measured_distance() {
    for (line, gone, stands) in [(8.0, 9.0, 9.5), (16.0, 11.5, 12.0)] {
        for (d, want) in [(0.0, false), (gone, false), (stands, true), (30.0, true)] {
            for s in [-1.0, 1.0] {
                let t = (at(50.0, s * d), at(50.0, s * 200.0));
                let got = spokes(line, Some(t));
                assert_eq!(got, [want, true, true, true], "line {line}, {d}");
            }
        }
    }
}

/// The application pours in tiles and re-pours what an edit touches: the same copper as poured in one go.
#[test]
fn tiles_and_edits_give_the_same_strokes() {
    for diagonal in [false, true] {
        let style = Some(Style { diagonal, ..GRID });
        let (mut b, gnd, other) = board();
        let ids = [
            pour(&mut b, gnd, [0.0, 0.0, 900.0, 800.0], style, 0),
            pour(&mut b, gnd, [500.0, 300.0, 1500.0, 1200.0], style, 1),
        ];
        for i in 0..12 {
            let (x, y) = (90.0 + 113.0 * i as f64, 170.0 + 71.0 * i as f64);
            let net = if i % 3 == 0 { other } else { gnd };
            b.add_via(at(x, y), mil(40.0), mil(20.0), Some(net));
        }
        let t = b.add_track(
            TOP,
            at(650.0, 350.0),
            at(790.0, 660.0),
            mil(10.0),
            Some(other),
        );
        let mut whole = BoardBuilder::from_board(b.board().clone());
        repour(&mut whole);
        let mut g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        let mut cache = PourCache::new(2 * MM);
        cache.pour_all(&mut g, &mut b, &rule);
        same_copper(&b, &whole, ids);
        // move the track and back again
        let _ = b.take_changes();
        for d in [60.0, 0.0] {
            b.track_mut(t).unwrap().end = at(790.0 + d, 660.0);
            cache.apply(&mut g, &mut b, &rule);
        }
        same_copper(&b, &whole, ids);
        // the first pour solid and hatched again: the second one follows
        let hatch = b.board().polygon(ids[0]).unwrap().settings.fill;
        for fill in [PourFill::Solid, hatch] {
            b.polygon_mut(ids[0]).unwrap().settings.fill = fill;
            cache.apply(&mut g, &mut b, &rule);
            let mut whole = BoardBuilder::from_board(b.board().clone());
            repour(&mut whole);
            same_copper(&b, &whole, ids);
        }
    }
}

/// The strokes a pour is saved and exploded as cover its copper and nothing else: closed outlines, grid lines and the
/// spokes; only the lands inside the reliefs are left.
#[test]
fn the_strokes_of_a_pour_draw_its_copper() {
    use tr_geom::boolean as bo;
    for diagonal in [false, true] {
        let style = Style { diagonal, ..GRID };
        let (mut b, gnd, other) = board();
        let p = pour(&mut b, gnd, [7.0, 5.0, 507.0, 405.0], Some(style), 0);
        let land = PadShape::rect(mil(40.0), mil(40.0));
        b.add_smd_pad(None, "1", at(150.0, 150.0), TOP, land, Some(gnd));
        b.add_via(at(330.0, 250.0), mil(40.0), mil(20.0), Some(gnd));
        b.add_via(at(230.0, 70.0), mil(40.0), mil(20.0), Some(other));
        // one spoke of the pad is gone
        b.add_track(
            TOP,
            at(200.0, 100.0),
            at(200.0, 200.0),
            mil(10.0),
            Some(other),
        );
        repour(&mut b);
        let fill = shapes(&b, p);
        let s = tr_geom::hatch::strokes(b.board(), b.board().polygon(p).unwrap(), &fill);
        assert_eq!(s.spokes.len(), 7);
        assert!(s.spokes.iter().all(|s| s.2 == mil(10.0)));
        // the polygon edge, the relief of the via, and one around the pad, the track and the via of the other net:
        // no line fits between these
        assert_eq!(s.outlines.len(), 3);
        let w = mil(GRID.line);
        let closed = |r: &Vec<Point>| -> Vec<(Point, Point, Coord)> {
            (0..r.len())
                .map(|i| (r[i], r[(i + 1) % r.len()], w))
                .collect()
        };
        let drawn: Vec<bo::Shapes> = s
            .outlines
            .iter()
            .flat_map(closed)
            .chain(s.grid.iter().map(|g| (g.0, g.1, w)))
            .chain(s.spokes)
            .map(|(a, b, w)| {
                let shape = tr_geom::shape::Shape::Capsule { a, b, hw: w / 2 };
                bo::to_polys(&shape, UM, false)
            })
            .collect();
        let drawn = bo::union_all(drawn.iter());
        let wide = |d: bo::Shapes| bo::offset(&d, -2 * UM, bo::Join::Miter(0.5));
        let over: Vec<(f64, f64)> = wide(bo::difference(&drawn, &fill))
            .iter()
            .flatten()
            .flatten()
            .map(|p| bo::pt(*p))
            .map(|p| (p.x as f64 / mil(1.0) as f64, p.y as f64 / mil(1.0) as f64))
            .collect();
        assert!(over.is_empty(), "{over:.2?}");
        let left = wide(bo::difference(&fill, &drawn));
        for ring in left.iter().flatten().flatten() {
            let q = bo::pt(*ring);
            let on = |x: f64, y: f64| (q - at(x, y)).len() < mil(20.0 * 1.42) as f64;
            assert!(on(150.0, 150.0) || on(330.0, 250.0), "{q:?}");
        }
    }
}

fn shapes(b: &BoardBuilder, id: PolygonId) -> tr_geom::boolean::Shapes {
    use tr_geom::boolean as bo;
    let fill = b.board().polygon(id).unwrap().fill.clone().unwrap();
    let ring = |c: &Contour| c.flatten(UM).into_iter().map(bo::ip).collect::<Vec<_>>();
    let s = fill.iter().map(|s| {
        std::iter::once(ring(&s.outer))
            .chain(s.holes.iter().map(ring))
            .collect()
    });
    bo::normalize(s.collect())
}

fn same_copper(a: &BoardBuilder, b: &BoardBuilder, ids: [PolygonId; 2]) {
    use tr_geom::boolean as bo;
    for id in ids {
        let (x, y) = (shapes(a, id), shapes(b, id));
        for d in [bo::difference(&x, &y), bo::difference(&y, &x)] {
            // nothing wider than 1 µm differs
            let d = bo::offset(&d, -UM / 2, bo::Join::Miter(0.5));
            assert!(d.is_empty(), "{} differences: {:?}", d.len(), d.first());
        }
    }
}

/// A spoke and its land are one piece also at a round land and with a neck width that opens every crack.
#[test]
fn a_spoke_joins_a_round_land_without_a_crack() {
    let (mut b, gnd, _) = board();
    let p = pour(&mut b, gnd, [7.0, 5.0, 507.0, 405.0], Some(GRID), 0);
    b.add_via(at(330.3, 250.2), mil(41.0), mil(20.0), Some(gnd));
    repour(&mut b);
    for i in 0..=400 {
        let x = 295.0 + 0.1 * i as f64;
        assert!(copper(&b, p, x, 250.2), "{x}");
    }
}
