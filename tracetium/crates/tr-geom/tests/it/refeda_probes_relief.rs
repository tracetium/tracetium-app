//! RefEDA probes L2 / L3 / L3b (`lanes/lgeo/REFEDA_CHECKS.md`, run 51): the
//! open relief questions kept answerable by one constant each, like P3 / P5
//! / P6 (runs 49–50). Each test runs both answers and checks that the
//! default model path equals the constant's choice.
//!
//! * L2 – spoke angle of a plane relief whose rule stores none
//!   (`model::PLANE_RELIEF_ANGLE`, 45° since it was measured, Q-438).
//! * L3 – a plane relief with conductor width 0
//!   (`model::PLANE_ZERO_WIDTH_RELIEF`, isolated today).
//! * L3b – the same for a pour's polygon-connect relief
//!   (`model::POUR_ZERO_WIDTH_RELIEF`, isolated today).
//! * L1 – does the board-edge rule pull plane copper back and does the
//!   board-edge DRC check plane pieces (`model::PLANE_EDGE_RULE`, yes today;
//!   run 52).

use tr_geom::board::GeomBoard;
use tr_geom::boolean::{self, area, Shapes};
use tr_geom::conn::touch_on;
use tr_geom::dist::contains_point;
use tr_geom::model::{from_model, from_model_planes, ModelClearance};
use tr_geom::plane::{PlaneCache, PlaneOpts};
use tr_geom::pour::ZeroWidthRelief;
use tr_geom::shape::{MM, UM};
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

/// 4 layers, 20 × 20 mm, L1 = GND plane, one GND via (pad 0.6 / hole 0.3)
/// at (10, 10) mm and a plane-connect rule with `relief`, `angle`.
fn plane_board(relief: ConnectStyle, angle: Option<f64>) -> (BoardBuilder, ViaId, Point) {
    let mut b = Board::builder(4, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(20 * MM, 20 * MM)));
    let gnd = b.net("GND");
    let mut st = b.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            *kind = CopperKind::Plane;
            *plane_net = Some("GND".into());
        }
    }
    b.stackup(st);
    let c = Point::new(10 * MM, 10 * MM);
    let v = b.add_via(c, 6 * MM / 10, 3 * MM / 10, Some(gnd));
    let kind = RuleKind::PlaneConnectFull {
        pad: relief,
        via: relief,
        pad_expansion: 20 * MIL,
        via_expansion: 20 * MIL,
        relief_angle: angle,
    };
    b.add_rule("PC", 1, Scope::All, Scope::All, kind);
    (b, v, c)
}

/// Plane copper on L1 at angle `deg`, radius `r` from `c` (a 10 µm probe disk).
fn copper_at(cu: &Shapes, c: Point, r: Coord, deg: f64) -> bool {
    let (s, k) = deg.to_radians().sin_cos();
    let p = Point::new(c.x + (r as f64 * k) as Coord, c.y + (r as f64 * s) as Coord);
    let sq: Shapes = vec![vec![boolean::convex_round(
        &[p],
        (UM * 10) as f64,
        UM,
        false,
    )
    .into_iter()
    .map(boolean::ip)
    .collect()]];
    area(&boolean::intersection(
        &boolean::union_all(std::iter::once(cu)),
        &sq,
    )) > 0.0
}

fn plane_copper(b: &Board, opts: PlaneOpts) -> Shapes {
    PlaneCache::build(b, opts).layer(1).unwrap().copper()
}

/// Probe L2: a relief rule with 4 entries and no angle. The spokes run at
/// `opts.relief_angle + k·90°`; 0° (today) puts them on the board axes,
/// 45° on the diagonals. The default options use `PLANE_RELIEF_ANGLE`.
#[test]
fn probe_l2_plane_relief_angle_both_answers() {
    let relief = ConnectStyle::Relief {
        conductor_width: 10 * MIL,
        entries: 4,
        air_gap: 10 * MIL,
    };
    let (b, _, c) = plane_board(relief, None);
    // middle of the air gap: hole radius + expansion + gap / 2
    let r = 15 * MM / 100 + 25 * MIL;
    let axes = |cu: &Shapes| {
        [0.0, 90.0, 180.0, 270.0]
            .iter()
            .all(|a| copper_at(cu, c, r, *a))
    };
    let diag = |cu: &Shapes| {
        [45.0, 135.0, 225.0, 315.0]
            .iter()
            .all(|a| copper_at(cu, c, r, *a))
    };
    let none_diag = |cu: &Shapes| {
        [45.0, 135.0, 225.0, 315.0]
            .iter()
            .all(|a| !copper_at(cu, c, r, *a))
    };
    let none_axes = |cu: &Shapes| {
        [0.0, 90.0, 180.0, 270.0]
            .iter()
            .all(|a| !copper_at(cu, c, r, *a))
    };
    let at0 = plane_copper(
        b.board(),
        PlaneOpts {
            relief_angle: 0.0,
            ..PlaneOpts::default()
        },
    );
    assert!(
        axes(&at0) && none_diag(&at0),
        "0°: spokes on the axes, air gap on the diagonals"
    );
    let at45 = plane_copper(
        b.board(),
        PlaneOpts {
            relief_angle: 45.0,
            ..PlaneOpts::default()
        },
    );
    assert!(
        diag(&at45) && none_axes(&at45),
        "45°: spokes on the diagonals, air gap on the axes"
    );
    // a stored angle wins over the option
    let (b2, _, _) = plane_board(relief, Some(45.0));
    let stored = plane_copper(
        b2.board(),
        PlaneOpts {
            relief_angle: 0.0,
            ..PlaneOpts::default()
        },
    );
    assert!(
        diag(&stored) && none_axes(&stored),
        "rule angle 45° beats the 0° default"
    );
    // the default = the constant
    assert_eq!(
        PlaneOpts::default().relief_angle,
        tr_geom::model::PLANE_RELIEF_ANGLE
    );
    let dflt = plane_copper(b.board(), PlaneOpts::default());
    let want_axes = tr_geom::model::PLANE_RELIEF_ANGLE.rem_euclid(90.0) == 0.0;
    assert_eq!(axes(&dflt), want_axes);
}

/// The via touches the main plane piece (bbox wider than 10 mm – not the
/// copper island inside a closed relief ring).
fn plane_touch(g: &GeomBoard, id: u64) -> bool {
    g.plane_objs()
        .filter(|o| o.part_on(1).is_some() && o.bbox().max.x - o.bbox().min.x > 10 * MM)
        .any(|p| touch_on(g, 1, id, p.id))
}

/// Probe L3: plane relief with conductor width 0, 4 entries. `Isolated`
/// (today): a closed ring, the via is not on the plane, the relief report
/// has it 0 of 4 (a starved-relief finding). `Direct`: no ring, the via
/// touches the plane, no relief entry. The default options and
/// `from_model` follow `PLANE_ZERO_WIDTH_RELIEF`.
#[test]
fn probe_l3_zero_width_plane_relief_both_answers() {
    let relief = ConnectStyle::Relief {
        conductor_width: 0,
        entries: 4,
        air_gap: 10 * MIL,
    };
    let (b, v, c) = plane_board(relief, None);
    let r = 15 * MM / 100 + 25 * MIL;
    let mut seen = Vec::new();
    for zw in [ZeroWidthRelief::Isolated, ZeroWidthRelief::Direct] {
        let opts = PlaneOpts {
            zero_width: zw,
            ..PlaneOpts::default()
        };
        let cu = plane_copper(b.board(), opts.clone());
        let gap_free = [0.0, 45.0, 90.0, 180.0, 270.0]
            .iter()
            .all(|a| copper_at(&cu, c, r, *a));
        let gap_clear = [0.0, 45.0, 90.0, 180.0, 270.0]
            .iter()
            .all(|a| !copper_at(&cu, c, r, *a));
        let pc = PlaneCache::build(b.board(), opts.clone());
        let rep: Vec<(u64, u8, u8)> = pc
            .relief_report()
            .iter()
            .map(|x| (x.id, x.connected, x.expected))
            .collect();
        let (g, _) = from_model_planes(b.board(), opts);
        let touch = plane_touch(&g, v.0);
        match zw {
            ZeroWidthRelief::Isolated => {
                assert!(gap_clear, "isolated: a closed air-gap ring");
                assert_eq!(rep, vec![(v.0, 0, 4)], "starved 0 of 4");
                assert!(!touch, "via off the plane");
            }
            ZeroWidthRelief::Direct => {
                assert!(gap_free, "direct: plane copper right up to the via");
                assert!(rep.is_empty(), "{rep:?}");
                assert!(touch, "via on the plane");
            }
        }
        seen.push((zw, touch));
    }
    // default path = the constant
    let g = from_model(b.board());
    let want = seen
        .iter()
        .find(|(z, _)| *z == tr_geom::model::PLANE_ZERO_WIDTH_RELIEF)
        .unwrap()
        .1;
    assert_eq!(plane_touch(&g, v.0), want);
    assert_eq!(
        PlaneOpts::default().zero_width,
        tr_geom::model::PLANE_ZERO_WIDTH_RELIEF
    );
}

fn inside(fill: &[tr_model::Shape], p: Point) -> bool {
    fill.iter().any(|s| {
        contains_point(
            &tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, UM)),
            p,
        )
    })
}

/// Probe L3b: a GND pour on Top (30 × 30 zone) with a polygon-connect
/// relief of conductor width 0, gap 0.3 mm, 4 entries; a GND SMD pad
/// 1.5 × 0.8 mm in its middle. `Isolated` (today): the relief ring is
/// closed in every direction and the starved-thermal check has it 0 of 4.
/// `Direct`: copper right up to the pad, no thermal entry. Untiled = tiled
/// pour at the probe points; the model pour options carry
/// `POUR_ZERO_WIDTH_RELIEF`.
#[test]
fn probe_l3b_zero_width_pour_relief_both_answers() {
    use tr_geom::tiled::TiledPour;
    let mut b = Board::builder(2, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 40 * MM)));
    let gnd = b.net("GND");
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 250 * UM },
    );
    let relief = ConnectStyle::Relief {
        conductor_width: 0,
        entries: 4,
        air_gap: 300 * UM,
    };
    b.add_rule(
        "PC",
        1,
        Scope::All,
        Scope::All,
        RuleKind::PolygonConnect { style: relief },
    );
    let zone = Contour::rect(Rect::new(
        Point::new(5 * MM, 5 * MM),
        Point::new(35 * MM, 35 * MM),
    ));
    let poly = b.add_polygon(
        "GND",
        Layer::Copper(0),
        zone,
        Some(gnd),
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    );
    let c = Point::new(20 * MM, 20 * MM);
    let pad = b.add_smd_pad(
        None,
        "1",
        c,
        Layer::Copper(0),
        PadShape::rect(1500 * UM, 800 * UM),
        Some(gnd),
    );
    let _ = b.take_changes();
    let bd = b.board();
    let g = from_model(bd);
    let rule = ModelClearance::new(bd);
    let p = bd.polygon(poly).unwrap();
    // middle of the gap on each side (spoke directions at 45° default) and on the diagonals
    let pts = [
        Point::new(c.x + 750 * UM + 150 * UM, c.y),
        Point::new(c.x - 750 * UM - 150 * UM, c.y),
        Point::new(c.x, c.y + 400 * UM + 150 * UM),
        Point::new(c.x, c.y - 400 * UM - 150 * UM),
        Point::new(c.x + 750 * UM + 100 * UM, c.y + 400 * UM + 100 * UM),
    ];
    let base = tr_geom::model::pour_opts(bd, p);
    assert_eq!(base.zero_width, tr_geom::model::POUR_ZERO_WIDTH_RELIEF);
    for zw in [ZeroWidthRelief::Isolated, ZeroWidthRelief::Direct] {
        let mut opts = base.clone();
        opts.zero_width = zw;
        let zone = tr_geom::model::zone_of(bd, p, opts.tol);
        let plain = tr_geom::model::to_model_shapes(
            &tr_geom::pour::pour(&g, 0, p.net, &zone, &rule, &opts).copper,
        );
        let tp = TiledPour::new(&g, 0, p.net, &zone, &rule, &opts, 2 * MM);
        let tiled = tr_geom::model::to_model_shapes(&tp.merged());
        let want = zw == ZeroWidthRelief::Direct;
        for fill in [&plain, &tiled] {
            for q in pts {
                assert_eq!(
                    inside(fill, q),
                    want,
                    "{zw:?}: copper in the relief gap at {q:?}"
                );
            }
            assert!(
                inside(fill, Point::new(c.x + 2 * MM, c.y)),
                "{zw:?}: pour around the pad"
            );
        }
        let rep: Vec<_> = tp
            .thermal_report(&g)
            .into_iter()
            .map(|t| (t.id, t.connected, t.expected))
            .collect();
        if want {
            assert!(rep.is_empty(), "{rep:?}");
        } else {
            assert_eq!(rep, vec![(pad.0, 0, 4)]);
        }
    }
}

/// Probe L1: GND plane, pull-back 20 mil, `BoardOutlineClearance` 1 mm.
/// Rule on (today): the plane is pulled back to the rule and the board-edge
/// DRC, which measures plane pieces against it, finds nothing. Rule off: the
/// bare pull-back, and only a checker that skips plane pieces finds nothing –
/// the rule-on checker reports every plane edge, so the two halves must flip
/// together (one constant). Defaults = the constant.
#[test]
fn probe_l1_plane_edge_rule_both_answers() {
    use tr_geom::model::{EdgeChecker, PLANE_EDGE_RULE};
    use tr_geom::plane::{is_plane_id, plane_edge_distance, plane_edge_distance_rule};
    let (mut b, _, _) = plane_board(ConnectStyle::Direct, None);
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: MM },
    );
    let bd = b.board();
    let tol = PlaneOpts::default().tol;
    let (d_on, d_off) = (
        plane_edge_distance_rule(bd, 1, tol, true),
        plane_edge_distance_rule(bd, 1, tol, false),
    );
    assert!((MM..MM + 5 * UM).contains(&d_on), "rule on: {d_on}");
    assert_eq!(d_off, 20 * MIL, "rule off: bare pull-back");
    assert_eq!(
        plane_edge_distance(bd, 1, tol),
        if PLANE_EDGE_RULE { d_on } else { d_off }
    );
    let mm2 = (MM as f64) * (MM as f64);
    let side = |d: Coord| 20.0 - 2.0 * d as f64 / MM as f64;
    let edge_hits = |g: &GeomBoard, ec: &mut EdgeChecker| {
        let mut v = Vec::new();
        for o in g.iter().filter(|o| is_plane_id(o.id)) {
            ec.check_obj(bd, g.n_layers, o, &mut v);
        }
        v.len()
    };
    for on in [true, false] {
        let opts = PlaneOpts {
            edge_rule: on,
            ..PlaneOpts::default()
        };
        let cu = plane_copper(bd, opts.clone());
        let a = area(&boolean::union_all(std::iter::once(&cu))) / mm2;
        // the via's direct connection adds no area; its hole is not cut (copper over a via)
        let w = side(if on { d_on } else { d_off });
        assert!((a - w * w).abs() < 0.05, "rule {on}: area {a} vs {}", w * w);
        let (g, _) = from_model_planes(bd, opts);
        assert_eq!(
            edge_hits(&g, &mut EdgeChecker::with_plane_edge_rule(bd, on)),
            0,
            "rule {on}: matching checker is clean"
        );
        let wrong = edge_hits(&g, &mut EdgeChecker::with_plane_edge_rule(bd, !on));
        if on {
            assert_eq!(wrong, 0, "a skipping checker never reports plane pieces");
        } else {
            assert!(
                wrong > 0,
                "the rule-on checker reports the pulled-back-only plane"
            );
        }
    }
    assert_eq!(PlaneOpts::default().edge_rule, PLANE_EDGE_RULE);
    // the live / full checks use the constant through EdgeChecker::new
    let (g, _) = from_model_planes(bd, PlaneOpts::default());
    assert_eq!(
        edge_hits(&g, &mut EdgeChecker::new(bd)),
        0,
        "default plane + default checker"
    );
}
