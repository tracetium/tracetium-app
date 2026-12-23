//! QUEUE Q-074 (Q-041 leftovers): the report options "Report Broken Planes" and "Report Dead Copper larger than".
//! A pour island that touches no other copper is dead copper from the option's area on; free copper without a net
//! is always listed; a plane split into pieces lists every piece but the largest that still holds a pad or via
//! (broken plane) and every island without one (dead copper); every piece of a plane without a net is copper
//! without a net (Q-287). Both need Un-Routed Net ticked for batch.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_model::{
    Board, BoardBuilder, Contour, CopperKind, Layer, PourSettings, Rect, RuleType, Shape,
    StackEntry,
};

const TOP: Layer = Layer::Copper(0);

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Contour {
    Contour::rect(Rect::new(p(x0, y0), p(x1, y1)))
}

fn sq_mil() -> f64 {
    let m = tr_model::units::mil(1.0) as f64;
    m * m
}

fn run(b: &Board, o: BatchOptions) -> tr_check::BatchResult {
    run_batch(b, &o, &AtomicBool::new(false), &mut |_| {})
}

fn rows(r: &tr_check::BatchResult, k: ViolationKind) -> Vec<String> {
    r.violations
        .iter()
        .filter(|v| v.detail == k)
        .map(|v| v.message.clone())
        .collect()
}

fn opts(dead: Option<f64>, broken: bool) -> BatchOptions {
    BatchOptions {
        types: [RuleType::UnRoutedNet].into(),
        polygon_necks: false,
        dead_copper: dead,
        broken_planes: broken,
        ..BatchOptions::default()
    }
}

/// Polygon GND on top whose stored copper has three pieces: one under via V1 (GND), one 2 × 2 mm island and one
/// 0.2 × 0.2 mm island (62 sq mil – below the default 100 sq mil); a no-net track, a no-net via; a track of net A
/// that touches nothing (has a net: never dead copper).
fn pour_board() -> BoardBuilder {
    let mut b = empty_board();
    let gnd = b.net("GND");
    let a = b.net("A");
    let poly = b.add_polygon(
        "GND_TOP",
        TOP,
        rect(1_000, 1_000, 30_000, 20_000),
        Some(gnd),
        PourSettings::default(),
    );
    b.polygon_mut(poly).unwrap().fill = Some(vec![
        Shape::new(rect(1_000, 1_000, 10_000, 10_000)),
        Shape::new(rect(15_000, 1_000, 17_000, 3_000)),
        Shape::new(rect(20_000, 1_000, 20_200, 1_200)),
    ]);
    b.add_via(p(5_000, 5_000), 600 * UM, 300 * UM, Some(gnd));
    b.add_track(TOP, p(40_000, 5_000), p(45_000, 5_000), 250 * UM, None);
    b.add_via(p(40_000, 20_000), 600 * UM, 300 * UM, None);
    b.add_track(TOP, p(40_000, 30_000), p(45_000, 30_000), 250 * UM, Some(a));
    b
}

#[test]
fn dead_copper_lists_pour_islands_from_the_area_on_and_every_copper_without_a_net() {
    let b = pour_board().build();
    // off: nothing
    let r = run(&b, opts(None, false));
    assert!(rows(&r, ViolationKind::DeadCopper).is_empty());
    // 100 sq mil (the default): the 2 × 2 mm island, the no-net track and via
    let r = run(&b, opts(Some(100.0 * sq_mil()), false));
    let dead = rows(&r, ViolationKind::DeadCopper);
    assert_eq!(dead.len(), 3, "{dead:#?}");
    assert!(
        dead.iter()
            .any(|m| m.starts_with("Dead copper: an island of Polygon")
                && m.contains("GND_TOP")
                && m.contains("4.000 mm²")
                && m.contains("on Top Layer")
                && m.ends_with("touches no other copper")),
        "{dead:#?}"
    );
    assert_eq!(
        dead.iter()
            .filter(|m| m.starts_with("Dead copper – net not assigned: "))
            .count(),
        2,
        "{dead:#?}"
    );
    // the island row points at the polygon
    let island = r
        .violations
        .iter()
        .find(|v| v.message.starts_with("Dead copper: an island"))
        .unwrap();
    assert_eq!(island.objects.len(), 1);
    assert_eq!(
        b.kind_of(island.objects[0]),
        Some(tr_model::ObjKind::Polygon)
    );
    // 50 sq mil: the small island too
    let r = run(&b, opts(Some(50.0 * sq_mil()), false));
    assert_eq!(rows(&r, ViolationKind::DeadCopper).len(), 4);
    // counted as a report option
    let o: std::collections::BTreeMap<_, _> = r.report_options.iter().cloned().collect();
    assert_eq!(o.get("Dead copper"), Some(&4));
}

#[test]
fn without_un_routed_net_ticked_nothing_is_looked_at_and_a_warning_says_so() {
    let b = pour_board().build();
    let r = run(
        &b,
        BatchOptions {
            types: Default::default(),
            ..opts(Some(0.0), true)
        },
    );
    assert!(rows(&r, ViolationKind::DeadCopper).is_empty());
    assert!(r
        .warnings
        .iter()
        .any(|w| w.starts_with("Report Broken Planes / Report Dead Copper: not looked at")));
}

/// 4 layers, layer 1 a GND plane cut in three by two no-net split tracks across the whole board: the left piece
/// holds vias V1 + V2 (largest), the middle piece via V3, the right piece no via.
fn plane_board() -> Board {
    let mut e = Board::builder(4, 1600 * UM);
    e.outline_rect(Rect::new(p(0, 0), p(60_000, 30_000)));
    let mut st = e.board().stackup().clone();
    for x in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net,
            ..
        } = x
        {
            if *index == 1 {
                *kind = CopperKind::Plane;
                *plane_net = Some("GND".to_string());
            }
        }
    }
    e.stackup(st);
    let gnd = e.net("GND");
    let plane = Layer::Copper(1);
    // split lines (voids on the plane), from edge to edge
    e.add_track(plane, p(30_000, -1_000), p(30_000, 31_000), 500 * UM, None);
    e.add_track(plane, p(45_000, -1_000), p(45_000, 31_000), 500 * UM, None);
    e.add_via(p(10_000, 10_000), 600 * UM, 300 * UM, Some(gnd));
    e.add_via(p(20_000, 20_000), 600 * UM, 300 * UM, Some(gnd));
    e.add_via(p(37_000, 15_000), 600 * UM, 300 * UM, Some(gnd));
    e.build()
}

#[test]
fn a_split_plane_lists_the_cut_off_piece_with_connections_and_the_dead_island() {
    let b = plane_board();
    assert_ne!(tr_geom::plane::plane_mask(&b), 0);
    let r = run(&b, opts(Some(100.0 * sq_mil()), true));
    let broken = rows(&r, ViolationKind::BrokenPlane);
    assert_eq!(broken.len(), 1, "{broken:#?}");
    assert!(
        broken[0].starts_with("Broken plane: a piece of plane GND")
            && broken[0].contains("with 1 connection(s)")
            && broken[0].ends_with("is cut off from the rest of the plane"),
        "{}",
        broken[0]
    );
    let dead: Vec<String> = rows(&r, ViolationKind::DeadCopper)
        .into_iter()
        .filter(|m| m.contains("island of plane"))
        .collect();
    assert_eq!(dead.len(), 1, "{dead:#?}");
    assert!(dead[0].ends_with("holds no pad or via"), "{}", dead[0]);
    // the split tracks are voids of the plane, not copper: never "copper without a net"
    assert_eq!(
        rows(&r, ViolationKind::DeadCopper)
            .iter()
            .filter(|m| m.starts_with("Dead copper – net not assigned: "))
            .count(),
        0
    );
    // broken planes only
    let r = run(&b, opts(None, true));
    assert_eq!(rows(&r, ViolationKind::BrokenPlane).len(), 1);
    assert!(rows(&r, ViolationKind::DeadCopper).is_empty());
}

#[test]
fn the_netted_plane_board_keeps_its_rows_with_any_area() {
    let b = plane_board();
    for dead in [Some(100.0 * sq_mil()), Some(0.0)] {
        let r = run(&b, opts(dead, true));
        assert_eq!(rows(&r, ViolationKind::BrokenPlane).len(), 1);
        let dead_rows = rows(&r, ViolationKind::DeadCopper);
        assert_eq!(dead_rows.len(), 1, "{dead_rows:#?}");
        assert!(dead_rows[0].contains("island of plane GND"));
    }
}

/// 4 layers, layer 1 a plane whose plane net is `plane_net` (None, or a name no net of the board has), cut by
/// `splits` no-net split tracks from edge to edge; no via, no pad.
fn netless_plane_board(plane_net: Option<&str>, splits: &[i64]) -> Board {
    let mut e = Board::builder(4, 1600 * UM);
    e.outline_rect(Rect::new(p(0, 0), p(60_000, 30_000)));
    let mut st = e.board().stackup().clone();
    for x in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net: pn,
            ..
        } = x
        {
            if *index == 1 {
                *kind = CopperKind::Plane;
                *pn = plane_net.map(str::to_string);
            }
        }
    }
    e.stackup(st);
    e.net("GND");
    for x in splits {
        e.add_track(
            Layer::Copper(1),
            p(*x, -1_000),
            p(*x, 31_000),
            500 * UM,
            None,
        );
    }
    e.build()
}

fn netless_plane_rows(r: &tr_check::BatchResult) -> Vec<&tr_check::Violation> {
    r.violations
        .iter()
        .filter(|v| {
            v.detail == ViolationKind::DeadCopper
                && v.message
                    .starts_with("Dead copper – net not assigned: plane piece (")
        })
        .collect()
}

#[test]
fn a_plane_without_a_net_lists_each_piece_as_copper_without_a_net() {
    let plane = Some(Layer::Copper(1));
    // (a) not split: one row on the plane layer, no net, any area
    let b = netless_plane_board(None, &[]);
    let r = run(&b, opts(Some(100.0 * sq_mil()), true));
    let v = netless_plane_rows(&r);
    assert_eq!(v.len(), 1, "{:#?}", rows(&r, ViolationKind::DeadCopper));
    assert_eq!(v[0].layer, plane);
    assert!(v[0].nets.is_empty());
    assert!(v[0].message.contains(" mm²) on "), "{}", v[0].message);
    assert!(rows(&r, ViolationKind::BrokenPlane).is_empty());
    assert_eq!(rows(&r, ViolationKind::DeadCopper).len(), 1);
    // (b) split once: two rows
    let b = netless_plane_board(None, &[30_000]);
    let r = run(&b, opts(Some(0.0), true));
    let v = netless_plane_rows(&r);
    assert_eq!(v.len(), 2, "{:#?}", rows(&r, ViolationKind::DeadCopper));
    assert!(v.iter().all(|v| v.layer == plane && v.nets.is_empty()));
    assert!(rows(&r, ViolationKind::BrokenPlane).is_empty());
    // (c) Dead Copper off, Broken Planes on: no row
    let r = run(&b, opts(None, true));
    assert!(r.violations.is_empty(), "{:#?}", r.violations);
    // (d) a plane net that names no net of the board counts as no net
    let b = netless_plane_board(Some("NOPE"), &[]);
    let r = run(&b, opts(Some(100.0 * sq_mil()), true));
    let v = netless_plane_rows(&r);
    assert_eq!(v.len(), 1, "{:#?}", rows(&r, ViolationKind::DeadCopper));
    assert_eq!(v[0].layer, plane);
}

#[test]
fn the_board_options_switch_both_on_with_the_stored_area() {
    let b = pour_board().build();
    let mut o = tr_model::DrcOptions::from_record(vec![
        ("MAXVIOLATIONCOUNT".into(), "500".into()),
        ("RULESETTOCHECK".into(), "16".into()),
        ("REPORTBROKENPLANES".into(), "TRUE".into()),
        ("REPORTDEADCOPPER".into(), "TRUE".into()),
        // 50 sq mil in square RefEDA units
        ("DEADCOPPERMINAREA".into(), "5000000000.000000".into()),
    ]);
    o.set_flag(tr_model::DrcFlag::ReportStarvedThermals, false);
    let mut bb = BoardBuilder::from_board(b);
    bb.set_drc_options(o);
    let b = bb.build();
    let bo = BatchOptions::for_board(&b);
    assert!(bo.broken_planes);
    let area = bo.dead_copper.expect("dead copper on");
    assert!((area / sq_mil() - 50.0).abs() < 1e-6);
    let r = run(
        &b,
        BatchOptions {
            polygon_necks: false,
            ..bo
        },
    );
    assert_eq!(rows(&r, ViolationKind::DeadCopper).len(), 4);
}
