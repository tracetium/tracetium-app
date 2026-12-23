//! Per object-kind clearances (tr-model 0.12 `RuleKind::ClearanceObjects`)
//! and drill holes as their own object kind (DESIGN.md §6v) – main's R3
//! RefEDA DRC findings 2 and 3 on an engine repour:
//! * a pour keeps the rule's "Poly–Hole" gap from a non-plated hole, not the
//!   plain rule gap;
//! * a plated barrel on a layer without a land is a hole too: a pour of the
//!   pad's own net keeps clear of it (no thermal / direct connection there);
//! * the DRC uses the same table (track ↔ hole, SMD pad ↔ track).

use tr_geom::board::Kind;
use tr_geom::dist::contains_point;
use tr_geom::drc::{check_board, ClearanceRule};
use tr_geom::model::{from_model, gid, pour_all, ModelClearance};
use tr_geom::shape::*;
use tr_model::*;

const RULE: Coord = 150 * UM;
const POLY_HOLE: Coord = 250 * UM;
const TRACK_HOLE: Coord = 250 * UM;
const SMD_TRACK: Coord = 300 * UM;
const NPTH_D: Coord = 3 * MM;
const BARREL_D: Coord = 800 * UM;

struct Fixture {
    b: BoardBuilder,
    npth: PadId,
    barrel: PadId,
    smd: PadId,
    near_track: TrackId,
}

fn board(with_table: bool) -> Fixture {
    let mut b = Board::builder(4, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    let n2 = b.net("N2");
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: RULE },
    );
    if with_table {
        let pairs = vec![
            ("Poly".to_string(), "Hole".to_string(), POLY_HOLE),
            ("Hole".to_string(), "Track".to_string(), TRACK_HOLE),
            ("SMDPad".to_string(), "Track".to_string(), SMD_TRACK),
            ("Poly".to_string(), "Track".to_string(), RULE),
        ];
        b.add_rule(
            "all",
            1,
            Scope::All,
            Scope::All,
            RuleKind::ClearanceObjects { pairs },
        );
    }
    // non-plated mounting hole, no land on any layer
    let npth = b.add_th_pad(
        None,
        "M",
        Point::new(10 * MM, 10 * MM),
        PadShape::round(0),
        Hole::round(NPTH_D, false),
        None,
    );
    // GND through-hole pad with lands on the outer layers only
    let barrel = b.add_th_pad(
        None,
        "1",
        Point::new(20 * MM, 10 * MM),
        PadShape::round(1600 * UM),
        Hole::round(BARREL_D, true),
        Some(gnd),
    );
    if let PadStack::Through { mid, .. } = &mut b.pad_mut(barrel).unwrap().stack {
        *mid = PadShape::round(0);
    }
    // top layer: an SMD pad of N2 and a SIG track 0.2 mm from the mounting hole
    let smd = b.add_smd_pad(
        None,
        "2",
        Point::new(20 * MM, 25 * MM),
        Layer::Copper(0),
        PadShape::rect(MM, MM),
        Some(n2),
    );
    let y = 10 * MM + NPTH_D / 2 + 200 * UM + 100 * UM;
    let near_track = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y),
        Point::new(15 * MM, y),
        200 * UM,
        Some(sig),
    );
    // SIG track 0.25 mm from the SMD pad edge: fine for 0.15, not for 0.3
    let ty = 25 * MM - MM / 2 - 250 * UM - 100 * UM;
    b.add_track(
        Layer::Copper(0),
        Point::new(17 * MM, ty),
        Point::new(23 * MM, ty),
        200 * UM,
        Some(sig),
    );
    // a GND via anchors the inner pours (the landless barrel must not)
    b.add_via(Point::new(25 * MM, 20 * MM), 600 * UM, 300 * UM, Some(gnd));
    for l in 1..3u8 {
        let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(29 * MM, 29 * MM)));
        b.add_polygon(
            "GND",
            Layer::Copper(l),
            zone,
            Some(gnd),
            PourSettings::default(),
        );
    }
    let _ = b.take_changes();
    Fixture {
        b,
        npth,
        barrel,
        smd,
        near_track,
    }
}

fn fill_has(b: &Board, layer: u8, p: Pt) -> bool {
    b.polygons()
        .iter()
        .filter(|x| x.layer == Layer::Copper(layer))
        .any(|x| {
            x.fill.iter().flatten().any(|s| {
                let shape = tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, 1));
                contains_point(&shape, p)
            })
        })
}

fn ring(c: Pt, r: Coord, n: usize) -> impl Iterator<Item = Pt> {
    (0..n).map(move |k| {
        let a = std::f64::consts::TAU * k as f64 / n as f64;
        Pt::new(
            c.x + (r as f64 * a.cos()) as Coord,
            c.y + (r as f64 * a.sin()) as Coord,
        )
    })
}

#[test]
fn table_gaps_reach_required_and_required_hole() {
    let f = board(true);
    let g = from_model(f.b.board());
    let rule = ModelClearance::new(f.b.board());
    assert!(rule.has_kind_tables());
    assert!(rule.max_rule() >= SMD_TRACK);
    let smd = g.get(gid(f.smd)).unwrap();
    let trk = g.get(gid(f.near_track)).unwrap();
    let npth = g.get(gid(f.npth)).unwrap();
    assert!(npth.part_on(0).unwrap().hole && npth.part_on(0).unwrap().npth);
    let barrel = g.get(gid(f.barrel)).unwrap();
    assert!(!barrel.part_on(0).unwrap().hole, "outer land is copper");
    assert!(
        barrel.part_on(1).unwrap().hole && !barrel.part_on(1).unwrap().npth,
        "inner barrel is a plated hole"
    );
    assert_eq!(rule.required(smd, trk, 0), Some(SMD_TRACK));
    assert_eq!(rule.required(trk, smd, 0), Some(SMD_TRACK));
    assert_eq!(rule.required_hole(npth, trk, 0), Some(TRACK_HOLE));
    // a pair the table does not list keeps the rule gap
    assert_eq!(rule.required(npth, trk, 0), Some(RULE));
    let no_table = board(false);
    let r0 = ModelClearance::new(no_table.b.board());
    assert!(!r0.has_kind_tables());
    let g0 = from_model(no_table.b.board());
    assert_eq!(
        r0.required(
            g0.get(gid(no_table.smd)).unwrap(),
            g0.get(gid(no_table.near_track)).unwrap(),
            0
        ),
        Some(RULE)
    );
    assert_eq!(
        r0.required_hole(
            g0.get(gid(no_table.npth)).unwrap(),
            g0.get(gid(no_table.near_track)).unwrap(),
            0
        ),
        Some(RULE)
    );
}

#[test]
fn pour_keeps_the_hole_gap_from_npth_and_landless_barrels() {
    let mut f = board(true);
    let rule = ModelClearance::new(f.b.board());
    let mut g = from_model(f.b.board());
    pour_all(&mut g, &mut f.b, &rule);
    let b = f.b.board();
    let npth_c = Pt::new(10 * MM, 10 * MM);
    let bar_c = Pt::new(20 * MM, 10 * MM);
    for l in 1..3u8 {
        for p in ring(npth_c, NPTH_D / 2 + POLY_HOLE - 10 * UM, 96) {
            assert!(
                !fill_has(b, l, p),
                "layer {l}: pour within the Poly–Hole gap of the NPTH at {p:?}"
            );
        }
        for p in ring(npth_c, NPTH_D / 2 + POLY_HOLE + 100 * UM, 96) {
            assert!(
                fill_has(b, l, p),
                "layer {l}: no pour just outside the NPTH gap at {p:?}"
            );
        }
        // same-net barrel without land: no spokes, no direct connection
        for p in ring(bar_c, BARREL_D / 2 + POLY_HOLE - 10 * UM, 96) {
            assert!(
                !fill_has(b, l, p),
                "layer {l}: pour reaches the landless GND barrel at {p:?}"
            );
        }
        for p in ring(bar_c, BARREL_D / 2 + POLY_HOLE + 100 * UM, 96) {
            assert!(
                fill_has(b, l, p),
                "layer {l}: no pour just outside the barrel gap at {p:?}"
            );
        }
    }
    // DRC on the poured board: only the two planted top-layer violations
    let v = check_board(&g, &rule);
    let mut got: Vec<(u8, Coord)> = v.iter().map(|x| (x.layer, x.required)).collect();
    got.sort_unstable();
    assert_eq!(got, vec![(0, TRACK_HOLE), (0, SMD_TRACK)], "{v:?}");
    let hole_v = v.iter().find(|x| x.required == TRACK_HOLE).unwrap();
    assert!(
        (hole_v.actual - 200.0 * UM as f64).abs() < UM as f64,
        "actual {}",
        hole_v.actual
    );
    assert!(v
        .iter()
        .all(|x| g.get(x.a).unwrap().kind != Kind::Pour && g.get(x.b).unwrap().kind != Kind::Pour));
}

#[test]
fn without_table_the_pour_keeps_the_plain_gap_from_holes() {
    let mut f = board(false);
    let rule = ModelClearance::new(f.b.board());
    let mut g = from_model(f.b.board());
    pour_all(&mut g, &mut f.b, &rule);
    let b = f.b.board();
    let npth_c = Pt::new(10 * MM, 10 * MM);
    for p in ring(npth_c, NPTH_D / 2 + RULE - 10 * UM, 96) {
        assert!(!fill_has(b, 1, p));
    }
    for p in ring(npth_c, NPTH_D / 2 + RULE + 60 * UM, 96) {
        assert!(fill_has(b, 1, p), "plain gap only: pour at {p:?}");
    }
    assert!(check_board(&g, &rule).iter().all(|x| x.layer == 0));
}

/// Run 36, for LRT (its report says the tr-geom oracle knows no kind tables –
/// it does since run 34): the routed kinds Via ↔ Track / Arc and Via ↔ Via
/// take their table entries in `check_board` via `ModelClearance`.
#[test]
fn routed_kind_entries_are_used_by_check_board() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    let a = b.net("A");
    let c = b.net("C");
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: RULE },
    );
    let pairs = vec![
        ("Via".to_string(), "Track".to_string(), 300 * UM),
        ("Via".to_string(), "Via".to_string(), 400 * UM),
    ];
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ClearanceObjects { pairs },
    );
    // via of A, a C track 250 µm from its land (> 150 rule, < 300 table)
    let v = b.add_via(Point::new(10 * MM, 10 * MM), 600 * UM, 300 * UM, Some(a));
    let y = 10 * MM + 300 * UM + 250 * UM + 100 * UM;
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y),
        Point::new(15 * MM, y),
        200 * UM,
        Some(c),
    );
    // two vias 350 µm apart edge to edge (< 400 table)
    let v1 = b.add_via(Point::new(20 * MM, 10 * MM), 600 * UM, 300 * UM, Some(a));
    let v2 = b.add_via(
        Point::new(20 * MM + 950 * UM, 10 * MM),
        600 * UM,
        300 * UM,
        Some(c),
    );
    // an A track 200 µm from a C track: table has no Track–Track entry -> rule gap, clean
    b.add_track(
        Layer::Copper(1),
        Point::new(5 * MM, 20 * MM),
        Point::new(15 * MM, 20 * MM),
        200 * UM,
        Some(a),
    );
    b.add_track(
        Layer::Copper(1),
        Point::new(5 * MM, 20 * MM + 400 * UM),
        Point::new(15 * MM, 20 * MM + 400 * UM),
        200 * UM,
        Some(c),
    );
    let board = b.build();
    let g = from_model(&board);
    let rule = ModelClearance::new(&board);
    assert!(rule.has_kind_tables());
    let mut got: Vec<(u8, u64, u64, Coord)> = check_board(&g, &rule)
        .into_iter()
        .map(|x| (x.layer, x.a, x.b, x.required))
        .collect();
    got.sort_unstable();
    let (va, tb) = (gid(v), gid(t));
    let (p, q) = (gid(v1), gid(v2));
    let mut want = vec![(0, va.min(tb), va.max(tb), 300 * UM)];
    for l in 0..2 {
        want.push((l, p.min(q), p.max(q), 400 * UM));
    }
    want.sort_unstable();
    assert_eq!(got, want);
}
