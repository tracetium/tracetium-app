//! Batch DRC correctness on small synthetic boards: annular ring of small pads and of bare inner layers, shorts
//! between unnetted pins, slot outlines in hole clearance, pads on the edge of a custom pad shape, class-scoped
//! clearance, connections through fills / regions / micro-vias, a plane without a net, and a track exactly at the
//! rule width. Every board is built in code (no private data).
use crate::common;

use common::*;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, BatchResult, ViolationKind};
use tr_model::{
    Board, BoardBuilder, Contour, CopperKind, Hole, HoleKind, Layer, PadShape, Point, Range3, Rect,
    RegionKind, RuleKind, RuleType, Scope, Shape, Side, StackEntry,
};

const TOP: Layer = Layer::Copper(0);

fn run(b: &Board, o: &BatchOptions) -> BatchResult {
    run_batch(b, o, &AtomicBool::new(false), &mut |_| {})
}

fn only(types: &[RuleType]) -> BatchOptions {
    BatchOptions {
        types: types.iter().cloned().collect(),
        polygon_necks: false,
        ..BatchOptions::default()
    }
}

fn of_kind(r: &BatchResult, k: ViolationKind) -> Vec<String> {
    r.violations
        .iter()
        .filter(|v| v.detail == k)
        .map(|v| v.message.clone())
        .collect()
}

fn counts(r: &BatchResult) -> BTreeMap<ViolationKind, usize> {
    let mut m = BTreeMap::new();
    for v in &r.violations {
        *m.entry(v.detail).or_default() += 1;
    }
    m
}

fn rule(b: &mut BoardBuilder, name: &str, prio: u32, a: Scope, c: Scope, k: RuleKind) {
    b.add_rule(name, prio, a, c, k);
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Contour {
    Contour::rect(Rect::new(p(x0, y0), p(x1, y1)))
}

fn four_layers() -> BoardBuilder {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(60_000, 40_000)));
    b
}

// ---- annular ring ---------------------------------------------------------------------------------------------

#[test]
fn a_pad_smaller_than_its_hole_breaks_the_annular_ring_rule() {
    let mut b = empty_board();
    rule(
        &mut b,
        "Ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    let n = b.net("A");
    // land 0.8 mm round, hole 1.0 mm: no ring at all
    b.add_th_pad(
        None,
        "1",
        p(10_000, 10_000),
        PadShape::round(800 * UM),
        Hole::round(1000 * UM, true),
        Some(n),
    );
    // a healthy pad next to it: land 1.6 mm, hole 0.8 mm (ring 0.4 mm)
    b.add_th_pad(
        None,
        "2",
        p(20_000, 10_000),
        PadShape::round(1600 * UM),
        Hole::round(800 * UM, true),
        Some(n),
    );
    let r = run(&b.build(), &only(&[RuleType::MinimumAnnularRing]));
    let rows = of_kind(&r, ViolationKind::AnnularRing);
    assert!(!rows.is_empty(), "no annular-ring violation: {rows:#?}");
    assert!(
        r.violations
            .iter()
            .filter(|v| v.detail == ViolationKind::AnnularRing)
            .all(|v| v.at.x < p(15_000, 0).x),
        "the healthy pad must not be listed: {rows:#?}"
    );
}

#[test]
fn an_inner_layer_with_a_connection_but_no_ring_breaks_the_annular_ring_rule() {
    let mut b = four_layers();
    rule(
        &mut b,
        "Ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    let n = b.net("A");
    let hole = 800 * UM;
    let pad = b.add_th_pad(
        None,
        "1",
        p(10_000, 10_000),
        PadShape::round(1600 * UM),
        Hole::round(hole, true),
        Some(n),
    );
    // inner layer 1: the land is exactly the hole (ring 0) while a track of the net connects there
    if let tr_model::PadStack::Through { per_layer, .. } = &mut b.pad_mut(pad).unwrap().stack {
        per_layer.insert(1, PadShape::round(hole));
    }
    b.add_track(
        Layer::Copper(1),
        p(10_000, 10_000),
        p(20_000, 10_000),
        250 * UM,
        Some(n),
    );
    let r = run(&b.build(), &only(&[RuleType::MinimumAnnularRing]));
    let on_inner: Vec<_> = r
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::AnnularRing && v.layer == Some(Layer::Copper(1)))
        .collect();
    assert_eq!(
        on_inner.len(),
        1,
        "{:#?}",
        of_kind(&r, ViolationKind::AnnularRing)
    );
}

// ---- shorts between unnetted pins -----------------------------------------------------------------------------

/// Two 1 mm pads without a net whose edges overlap by 0.2 mm, each with its owner; `allowed` = the Short-Circuit rule.
fn unnetted_pair(owners: [Option<&str>; 2], allowed: bool) -> Vec<String> {
    let mut b = empty_board();
    rule(
        &mut b,
        "Short",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ShortCircuit { allowed },
    );
    let mut ids = BTreeMap::new();
    for (k, o) in owners.into_iter().enumerate() {
        let c = o.map(|o| {
            *ids.entry(o)
                .or_insert_with(|| b.add_component(o, "R", p(10_000, 10_000), 0.0, Side::Top))
        });
        b.add_smd_pad(
            c,
            if k == 0 { "1" } else { "2" },
            p(10_000 + 800 * k as i64, 10_000),
            TOP,
            PadShape::rect(MM, MM),
            None,
        );
    }
    let r = run(&b.build(), &only(&[RuleType::ShortCircuit]));
    of_kind(&r, ViolationKind::Short)
}

#[test]
fn touching_pins_of_two_components_without_a_net_are_a_short() {
    let rows = unnetted_pair([Some("R1"), Some("R2")], false);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].contains("Pad R1-1") && rows[0].contains("Pad R2-2"),
        "{rows:?}"
    );
    assert_eq!(unnetted_pair([None, Some("R1")], false).len(), 1);
    assert!(unnetted_pair([Some("R1"), Some("R2")], true).is_empty());
}

/// Measured: the reference reports no short here, whatever the pin numbers.
#[test]
fn touching_pins_of_one_component_without_a_net_are_no_short() {
    assert!(unnetted_pair([Some("U1"), Some("U1")], false).is_empty());
    assert!(unnetted_pair([None, None], false).is_empty());
}

// ---- slot outlines --------------------------------------------------------------------------------------------

fn slot(width: i64, length: i64, rotation: f64) -> Hole {
    Hole {
        kind: HoleKind::Slot { length, rotation },
        ..Hole::round(width, true)
    }
}

/// Two slotted pads of one net, 1 mm wide and 4 mm long slots, centres `dx`, `dy` µm apart, slots turned by
/// `rot` degrees; hole-to-hole rule 0.5 mm.
fn two_slots(dx: i64, dy: i64, rot: f64) -> BatchResult {
    let mut b = empty_board();
    rule(
        &mut b,
        "HoleToHole",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleToHoleClearance { gap: 500 * UM },
    );
    let n = b.net("A");
    let land = PadShape::Simple {
        kind: tr_model::PadShapeKind::Round,
        size_x: 5 * MM,
        size_y: 2 * MM,
        offset: Point::ORIGIN,
    };
    for (i, (x, y)) in [(20_000, 20_000), (20_000 + dx, 20_000 + dy)]
        .into_iter()
        .enumerate()
    {
        let id = b.add_th_pad(
            None,
            &format!("{}", i + 1),
            p(x, y),
            land.clone(),
            slot(MM, 4 * MM, 0.0),
            Some(n),
        );
        b.pad_mut(id).unwrap().rotation = rot;
    }
    run(&b.build(), &only(&[RuleType::HoleToHoleClearance]))
}

#[test]
fn hole_to_hole_clearance_uses_the_slot_outline_length_width_and_rotation() {
    // slots end to end along their length: centres 4.2 mm apart, slot ends 0.2 mm apart (< 0.5 mm); the hole
    // diameters alone would be 3.2 mm apart
    assert_eq!(
        of_kind(&two_slots(4_200, 0, 0.0), ViolationKind::HoleToHole).len(),
        1
    );
    // side by side across their width: centres 3 mm apart, edges 2 mm apart: no violation
    assert!(of_kind(&two_slots(0, 3_000, 0.0), ViolationKind::HoleToHole).is_empty());
    // the same two pads turned 90°: now the slots run toward each other (ends overlap by 1 mm)
    assert_eq!(
        of_kind(&two_slots(0, 3_000, 90.0), ViolationKind::HoleToHole).len(),
        1
    );
    // turned 90° and placed side by side along x: 3 mm apart, edges 2 mm apart: no violation
    assert!(of_kind(&two_slots(3_000, 0, 90.0), ViolationKind::HoleToHole).is_empty());
}

#[test]
fn a_pad_whose_slot_is_longer_than_the_pad_is_checked_without_panic() {
    let mut b = empty_board();
    zoo_rules(&mut b);
    let n = b.net("A");
    // 1.2 mm round land, 0.8 × 3 mm slot: the slot leaves the land on both ends
    b.add_th_pad(
        None,
        "1",
        p(20_000, 20_000),
        PadShape::round(1200 * UM),
        slot(800 * UM, 3 * MM, 30.0),
        Some(n),
    );
    let r = run(&b.build(), &BatchOptions::default());
    assert!(!r.cancelled);
    // the ring is broken where the slot leaves the land
    assert!(
        !of_kind(&r, ViolationKind::AnnularRing).is_empty(),
        "{:#?}",
        counts(&r)
    );
}

// ---- custom pad shapes ----------------------------------------------------------------------------------------

/// An L-shaped custom pad of net A (outer 4 × 4 mm, notch 2 × 2 mm in the top-right corner) at (20, 20) mm.
fn l_pad(b: &mut BoardBuilder, net: tr_model::NetId) -> tr_model::PadId {
    let um = |x: i64, y: i64| Point::new(x * UM, y * UM);
    let l = Contour::from_points(vec![
        um(-2_000, -2_000),
        um(2_000, -2_000),
        um(2_000, 0),
        um(0, 0),
        um(0, 2_000),
        um(-2_000, 2_000),
    ]);
    b.add_smd_pad(
        None,
        "EP",
        p(20_000, 20_000),
        TOP,
        PadShape::Custom {
            shape: Shape::new(l),
        },
        Some(net),
    )
}

fn clearance_rules(b: &mut BoardBuilder) {
    rule(
        b,
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    rule(
        b,
        "Short",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ShortCircuit { allowed: false },
    );
}

#[test]
fn a_same_net_pad_centred_on_the_edge_of_a_custom_pad_is_no_clearance_violation() {
    let mut b = empty_board();
    clearance_rules(&mut b);
    let a = b.net("A");
    l_pad(&mut b, a);
    // 0.6 mm round pad of net A centred on the left edge and one centred on the inner (notch) edge
    b.add_smd_pad(
        None,
        "1",
        p(18_000, 19_000),
        TOP,
        PadShape::round(600 * UM),
        Some(a),
    );
    b.add_smd_pad(
        None,
        "2",
        p(21_000, 20_000),
        TOP,
        PadShape::round(600 * UM),
        Some(a),
    );
    let r = run(
        &b.build(),
        &only(&[RuleType::Clearance, RuleType::ShortCircuit]),
    );
    assert_eq!(r.total, 0, "{:#?}", counts(&r));
}

#[test]
fn a_pad_in_the_notch_of_a_custom_pad_is_measured_to_the_shape_not_its_box() {
    let mut b = empty_board();
    clearance_rules(&mut b);
    let (a, c) = (b.net("A"), b.net("C"));
    l_pad(&mut b, a);
    // 1 mm pad of net C in the notch, 0.5 mm from both inner edges (rule 0.2 mm): inside the bounding box only
    b.add_smd_pad(
        None,
        "1",
        p(21_000, 21_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(c),
    );
    let ok = b.build();
    let r = run(&ok, &only(&[RuleType::Clearance, RuleType::ShortCircuit]));
    assert_eq!(r.total, 0, "{:#?}", counts(&r));
    // moved 0.4 mm toward the corner: 0.1 mm from both edges: a real violation
    let mut b = empty_board();
    clearance_rules(&mut b);
    let (a, c) = (b.net("A"), b.net("C"));
    l_pad(&mut b, a);
    b.add_smd_pad(
        None,
        "1",
        p(20_600, 20_600),
        TOP,
        PadShape::rect(MM, MM),
        Some(c),
    );
    let r = run(
        &b.build(),
        &only(&[RuleType::Clearance, RuleType::ShortCircuit]),
    );
    assert_eq!(
        of_kind(&r, ViolationKind::Clearance).len(),
        1,
        "{:#?}",
        counts(&r)
    );
}

// ---- class-scoped clearance -----------------------------------------------------------------------------------

#[test]
fn a_clearance_rule_scoped_class_to_class_reports_its_violations() {
    let mut b = empty_board();
    rule(
        &mut b,
        "General",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    rule(
        &mut b,
        "PowerToSignal",
        1,
        Scope::NetClass("POWER".into()),
        Scope::NetClass("SIGNAL".into()),
        RuleKind::Clearance { gap: 500 * UM },
    );
    let (pw, sg, other) = (b.net("VCC"), b.net("DATA"), b.net("OTHER"));
    b.add_net_class("POWER", vec![pw]);
    b.add_net_class("SIGNAL", vec![sg]);
    // VCC and DATA 0.3 mm apart (edge to edge): breaks the class rule only
    b.add_track(TOP, p(5_000, 5_000), p(15_000, 5_000), 200 * UM, Some(pw));
    b.add_track(TOP, p(5_000, 5_500), p(15_000, 5_500), 200 * UM, Some(sg));
    // VCC and OTHER 0.3 mm apart: the general rule applies, no violation
    b.add_track(TOP, p(5_000, 15_000), p(15_000, 15_000), 200 * UM, Some(pw));
    b.add_track(
        TOP,
        p(5_000, 15_500),
        p(15_000, 15_500),
        200 * UM,
        Some(other),
    );
    let r = run(&b.build(), &only(&[RuleType::Clearance]));
    let v: Vec<_> = r
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::Clearance)
        .collect();
    assert_eq!(v.len(), 1, "{:#?}", of_kind(&r, ViolationKind::Clearance));
    assert_eq!(v[0].rule_name, "PowerToSignal");
    assert_eq!(v[0].required, Some(500 * UM));
}

// ---- connections through copper areas and micro-vias ----------------------------------------------------------

fn unrouted_rules(b: &mut BoardBuilder) {
    rule(
        b,
        "UnRoutedNet",
        1,
        Scope::All,
        Scope::All,
        RuleKind::UnRoutedNet {
            check_bad_connections: true,
        },
    );
}

fn two_pads(b: &mut BoardBuilder, n: tr_model::NetId, y: i64) {
    for (name, x) in [("1", 10_000), ("2", 30_000)] {
        b.add_smd_pad(None, name, p(x, y), TOP, PadShape::rect(MM, MM), Some(n));
    }
}

#[test]
fn a_connection_through_a_fill_counts_as_routed() {
    let mut b = empty_board();
    unrouted_rules(&mut b);
    let n = b.net("A");
    two_pads(&mut b, n, 10_000);
    b.add_fill(TOP, p(10_000, 9_800), p(30_000, 10_200), 0.0, Some(n));
    let r = run(&b.build(), &only(&[RuleType::UnRoutedNet]));
    assert!(
        of_kind(&r, ViolationKind::UnroutedNet).is_empty(),
        "{:#?}",
        of_kind(&r, ViolationKind::UnroutedNet)
    );
}

#[test]
fn a_connection_through_a_solid_region_counts_as_routed() {
    let mut b = empty_board();
    unrouted_rules(&mut b);
    let n = b.net("A");
    two_pads(&mut b, n, 10_000);
    b.add_region(
        TOP,
        Shape::new(rect(10_000, 9_800, 30_000, 10_200)),
        RegionKind::Copper,
        Some(n),
    );
    let r = run(&b.build(), &only(&[RuleType::UnRoutedNet]));
    assert!(
        of_kind(&r, ViolationKind::UnroutedNet).is_empty(),
        "{:#?}",
        of_kind(&r, ViolationKind::UnroutedNet)
    );
}

#[test]
fn a_connection_through_micro_vias_counts_as_routed() {
    let mut b = four_layers();
    unrouted_rules(&mut b);
    let n = b.net("A");
    two_pads(&mut b, n, 10_000);
    // via-in-pad micro-vias top -> layer 1 under both pads, joined by a track on layer 1
    b.add_via_span(p(10_000, 10_000), 300 * UM, 100 * UM, 0, 1, Some(n));
    b.add_via_span(p(30_000, 10_000), 300 * UM, 100 * UM, 0, 1, Some(n));
    b.add_track(
        Layer::Copper(1),
        p(10_000, 10_000),
        p(30_000, 10_000),
        150 * UM,
        Some(n),
    );
    let r = run(&b.build(), &only(&[RuleType::UnRoutedNet]));
    assert!(
        of_kind(&r, ViolationKind::UnroutedNet).is_empty(),
        "{:#?}",
        of_kind(&r, ViolationKind::UnroutedNet)
    );
    // control: without the inner track the net is open
    let mut b = four_layers();
    unrouted_rules(&mut b);
    let n = b.net("A");
    two_pads(&mut b, n, 10_000);
    b.add_via_span(p(10_000, 10_000), 300 * UM, 100 * UM, 0, 1, Some(n));
    b.add_via_span(p(30_000, 10_000), 300 * UM, 100 * UM, 0, 1, Some(n));
    let r = run(&b.build(), &only(&[RuleType::UnRoutedNet]));
    assert_eq!(of_kind(&r, ViolationKind::UnroutedNet).len(), 1);
}

#[test]
fn a_split_plane_without_a_net_is_reported() {
    let mut b = four_layers();
    unrouted_rules(&mut b);
    let mut st = b.board().stackup().clone();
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
                *plane_net = None;
            }
        }
    }
    b.stackup(st);
    // one split line across the plane: two pieces, neither has a net
    b.add_track(
        Layer::Copper(1),
        p(30_000, -1_000),
        p(30_000, 41_000),
        500 * UM,
        None,
    );
    let o = BatchOptions {
        dead_copper: Some(0.0),
        broken_planes: true,
        ..only(&[RuleType::UnRoutedNet])
    };
    let r = run(&b.build(), &o);
    let on_plane: Vec<_> = r
        .violations
        .iter()
        .filter(|v| v.layer == Some(Layer::Copper(1)))
        .map(|v| v.message.clone())
        .collect();
    assert!(
        !on_plane.is_empty(),
        "a plane layer without a net gives no row: {:#?}",
        r.violations
            .iter()
            .map(|v| v.message.clone())
            .collect::<Vec<_>>()
    );
}

// ---- width exactly at the rule ----------------------------------------------------------------------------------

fn width_board(rule_w: Range3, track_w: i64) -> BatchResult {
    let mut b = empty_board();
    rule(
        &mut b,
        "Width",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Width { width: rule_w },
    );
    let n = b.net("A");
    b.add_track(TOP, p(5_000, 5_000), p(15_000, 5_000), track_w, Some(n));
    run(&b.build(), &only(&[RuleType::Width]))
}

#[test]
fn a_track_exactly_at_the_rule_width_is_no_violation() {
    let mil = |v: f64| tr_model::units::mil(v);
    // a fixed rule (min = preferred = max) and a track of that width, in mm and in mil
    for w in [250 * UM, mil(10.0), mil(8.0), 127 * UM] {
        let r = width_board(Range3::fixed(w), w);
        assert!(
            of_kind(&r, ViolationKind::Width).is_empty(),
            "fixed {w}: {:#?}",
            of_kind(&r, ViolationKind::Width)
        );
    }
    // the track at the minimum and at the maximum of a range
    let range = Range3 {
        min: mil(6.0),
        preferred: mil(10.0),
        max: mil(20.0),
    };
    for w in [range.min, range.preferred, range.max] {
        assert!(of_kind(&width_board(range, w), ViolationKind::Width).is_empty());
    }
    // 1 µm outside either end is a violation (the check allows only the file's rounding step)
    assert_eq!(
        of_kind(&width_board(range, range.min - UM), ViolationKind::Width).len(),
        1
    );
    assert_eq!(
        of_kind(&width_board(range, range.max + UM), ViolationKind::Width).len(),
        1
    );
}
