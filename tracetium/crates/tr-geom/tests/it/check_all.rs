//! `check::check_all`: one finding of every kind on a small board, and the
//! report equals the individual checks.

use tr_geom::check::{check_all, CheckOpts, FindingKind};
use tr_geom::model::{from_model, gid, PourCache, OUTLINE_ID};
use tr_geom::shape::*;
use tr_model::*;

#[test]
fn every_kind_once() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let a = b.net("A");
    let c = b.net("C");
    let gnd = b.net("GND");
    b.add_rule(
        "cl",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    b.add_rule(
        "h2h",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleToHoleClearance { gap: 250 * UM },
    );
    b.add_rule(
        "ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 300 * UM },
    );
    // clearance: A and C tracks 100 µm apart on layer 1 (edge-to-edge)
    let t1 = b.add_track(
        Layer::Copper(1),
        Point::new(5 * MM, 5 * MM),
        Point::new(15 * MM, 5 * MM),
        200 * UM,
        Some(a),
    );
    let t2 = b.add_track(
        Layer::Copper(1),
        Point::new(5 * MM, 5 * MM + 300 * UM),
        Point::new(15 * MM, 5 * MM + 300 * UM),
        200 * UM,
        Some(c),
    );
    // short: A and C tracks crossing on layer 0
    let s1 = b.add_track(
        Layer::Copper(0),
        Point::new(20 * MM, 2 * MM),
        Point::new(20 * MM, 8 * MM),
        200 * UM,
        Some(a),
    );
    let s2 = b.add_track(
        Layer::Copper(0),
        Point::new(17 * MM, 5 * MM),
        Point::new(23 * MM, 5 * MM),
        200 * UM,
        Some(c),
    );
    // board edge: A track 0.1 mm from the left edge (layer 1)
    let e1 = b.add_track(
        Layer::Copper(1),
        Point::new(200 * UM, 12 * MM),
        Point::new(200 * UM, 14 * MM),
        200 * UM,
        Some(a),
    );
    // hole to hole + annular ring: two A vias, holes 0.2 mm apart, the second with a thin ring
    let v1 = b.add_via(Point::new(30 * MM, 20 * MM), 600 * UM, 300 * UM, Some(a));
    let v2 = b.add_via(
        Point::new(30 * MM + 500 * UM, 20 * MM),
        400 * UM,
        300 * UM,
        Some(a),
    );
    // GND pour on layer 0 with a GND pad: relief spokes cut by C tracks on both sides
    let pad = b.add_smd_pad(
        None,
        "1",
        Point::new(10 * MM, 20 * MM),
        Layer::Copper(0),
        PadShape::rect(MM, MM),
        Some(gnd),
    );
    let mut hems = Vec::new();
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        // C tracks crossing every spoke diagonal (45°) close to the pad
        let p = Point::new(10 * MM + dx * 900 * UM, 20 * MM + dy * 900 * UM);
        let q = Point::new(
            p.x + if dx == 0 { MM } else { 0 },
            p.y + if dy == 0 { MM } else { 0 },
        );
        hems.push(b.add_track(
            Layer::Copper(0),
            Point::new(2 * p.x - q.x, 2 * p.y - q.y),
            q,
            150 * UM,
            Some(c),
        ));
    }
    let full = Contour::rect(Rect::new(
        Point::new(0, 15 * MM),
        Point::new(20 * MM, 30 * MM),
    ));
    let poly = b.add_polygon(
        "G",
        Layer::Copper(0),
        full,
        Some(gnd),
        PourSettings::default(),
    );
    let _ = b.take_changes();
    let rule = tr_geom::model::ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let board = b.board();
    let f = check_all(&g, board, Some(&cache), &CheckOpts::default());
    let has = |k: FindingKind, objs: &[ObjectId]| {
        f.iter()
            .any(|x| x.kind == k && x.objs == objs.iter().map(|o| o.0).collect::<Vec<_>>())
    };
    assert!(
        has(FindingKind::Clearance, &[t1.into(), t2.into()]),
        "{f:#?}"
    );
    assert!(has(FindingKind::Short, &[s1.into(), s2.into()]), "{f:#?}");
    assert!(
        f.iter()
            .any(|x| x.kind == FindingKind::BoardEdge && x.objs == vec![gid(e1), OUTLINE_ID]),
        "{f:#?}"
    );
    assert!(has(FindingKind::HoleToHole, &[v1.into(), v2.into()]));
    assert!(has(FindingKind::AnnularRing, &[v2.into()]));
    assert!(
        has(FindingKind::StarvedThermal, &[pad.into(), poly.into()]),
        "{f:#?}"
    );
    // nets A (two islands at least: t1/e1 separate) and C open
    let open: Vec<_> = f
        .iter()
        .filter(|x| x.kind == FindingKind::Open)
        .flat_map(|x| x.nets.clone())
        .collect();
    assert!(open.contains(&a) && open.contains(&c), "{open:?}");
    // the short is located at the crossing
    let s = f.iter().find(|x| x.kind == FindingKind::Short).unwrap();
    assert_eq!(s.nets, vec![a, c]);
    assert!(
        (s.at.x - 20 * MM).abs() <= 100 * UM && (s.at.y - 5 * MM).abs() <= 100 * UM,
        "{:?}",
        s.at
    );
    // sorted, deterministic, serial == parallel
    let mut sorted = f.clone();
    sorted.sort_by(|x, y| (x.kind, x.layer, &x.objs).cmp(&(y.kind, y.layer, &y.objs)));
    assert_eq!(f, sorted);
    let serial = check_all(
        &g,
        board,
        Some(&cache),
        &CheckOpts {
            parallel: false,
            ..CheckOpts::default()
        },
    );
    assert_eq!(f, serial);
    // clearance findings = the plain check
    let plain = tr_geom::drc::check_board(&g, &rule);
    assert_eq!(
        f.iter()
            .filter(|x| x.kind == FindingKind::Clearance)
            .count(),
        plain.len()
    );
    // shorts derived from the clearance pass == shorts from the connectivity pass
    let sh = |f: &[tr_geom::check::Finding]| {
        f.iter()
            .filter(|x| x.kind == FindingKind::Short)
            .cloned()
            .collect::<Vec<_>>()
    };
    let only = check_all(
        &g,
        board,
        Some(&cache),
        &CheckOpts {
            clearance: false,
            ..CheckOpts::default()
        },
    );
    assert_eq!(sh(&f), sh(&only));
    assert!(!sh(&f).is_empty());
    let _ = hems;
}

#[test]
fn board_edge_outside_and_in_cutouts() {
    use tr_geom::model::check_board_edge;
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let a = b.net("A");
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 300 * UM },
    );
    let cut = b.add_cutout(Contour::rect(Rect::new(
        Point::new(20 * MM, 10 * MM),
        Point::new(30 * MM, 20 * MM),
    )));
    // entirely outside the board, far from it
    let t_out = b.add_track(
        Layer::Copper(0),
        Point::new(60 * MM, 5 * MM),
        Point::new(70 * MM, 5 * MM),
        200 * UM,
        Some(a),
    );
    // entirely inside the cut-out
    let t_in = b.add_track(
        Layer::Copper(0),
        Point::new(23 * MM, 15 * MM),
        Point::new(27 * MM, 15 * MM),
        200 * UM,
        Some(a),
    );
    // crossing the cut-out edge
    let t_x = b.add_track(
        Layer::Copper(1),
        Point::new(15 * MM, 12 * MM),
        Point::new(25 * MM, 12 * MM),
        200 * UM,
        Some(a),
    );
    // inside the board, 0.2 mm from the cut-out (edge to edge)
    let t_near = b.add_track(
        Layer::Copper(1),
        Point::new(5 * MM, 9 * MM + 700 * UM),
        Point::new(25 * MM, 9 * MM + 700 * UM),
        200 * UM,
        Some(a),
    );
    // fine: in the middle of nowhere
    b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, 25 * MM),
        Point::new(15 * MM, 25 * MM),
        200 * UM,
        Some(a),
    );
    let g = from_model(b.board());
    let v = check_board_edge(&g, b.board());
    let got: Vec<_> = v
        .iter()
        .map(|x| (x.layer, x.a, x.b, x.actual.round() as i64))
        .collect();
    let mut want = vec![
        (0, gid(t_out), OUTLINE_ID, 0),
        (0, gid(t_in), cut.0, 0),
        (1, gid(t_x), cut.0, 0),
        (1, gid(t_near), cut.0, 200 * UM),
    ];
    want.sort();
    assert_eq!(got, want, "{v:#?}");
}
