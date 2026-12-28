//! Synthetic boards, one per kind of copper object. Expected areas come from closed formulas or from point sampling of
//! analytic shapes, never from the polygon engine under test.

use std::f64::consts::PI;

use tr_model::{
    mm, Board, BoardBuilder, Contour, CopperKind, Hole, HoleKind, Layer, NetId, PadShape,
    PadShapeKind, PadStack, Point, PourFill, PourSettings, Rect, RegionKind, Shape, Side,
    StackEntry,
};
use tr_pdn::{Assumption, DcProblem, LayerIndex, Limits, Material, MeshSettings, PdnError};
use tr_pdn_extract::{
    copper_layers, net_key, ExtractOptions, Extraction, Extractor, Finding, Plating,
};

const TOP: Layer = Layer::Copper(0);
const GIVEN: ExtractOptions = ExtractOptions {
    plating: Plating::Given(25e-6),
};

fn p(x: f64, y: f64) -> Point {
    Point::new(mm(x), mm(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(p(x0, y0), p(x1, y1)))
}

/// 60 × 40 mm board with `n` copper layers and the net VDD.
fn board(n: u8) -> (BoardBuilder, NetId) {
    let mut b = Board::builder(n, mm(1.6));
    b.outline(rect(0.0, 0.0, 60.0, 40.0));
    let net = b.net("VDD");
    (b, net)
}

fn extract(b: &Board, net: NetId) -> Extraction {
    let x = Extractor::new(b).unwrap();
    let e = x.extract(net, &GIVEN).unwrap();
    let problem = DcProblem {
        layers: x.layers().to_vec(),
        nets: vec![e.copper.clone()],
        devices: vec![],
        material: Material::annealed_copper(20.0),
        mesh: MeshSettings {
            max_edge_m: 1e-3,
            min_edge_m: 1e-4,
        },
        limits: Limits::default(),
    };
    // the solver must accept whatever the extraction hands over
    problem.validate().unwrap();
    e
}

/// Copper area of `layer` in mm².
fn area(e: &Extraction, layer: u32) -> f64 {
    e.copper
        .areas
        .iter()
        .filter(|a| a.layer.0 == layer)
        .flat_map(|a| &a.polys)
        .map(|q| q.area_m2() * 1e6)
        .sum()
}

fn assert_area(got: f64, want: f64) {
    assert!(
        (got / want - 1.0).abs() < 1e-3,
        "area {got} mm², expected {want} mm²"
    );
}

#[test]
fn a_track_is_a_strip_with_round_ends() {
    let (mut b, net) = board(2);
    b.add_track(TOP, p(10.0, 10.0), p(20.0, 17.0), mm(0.3), Some(net));
    let e = extract(&b.build(), net);
    let len = (100.0f64 + 49.0).sqrt();
    assert_area(area(&e, 0), len * 0.3 + PI * 0.15 * 0.15);
    assert_eq!(e.copper.areas.len(), 1);
    assert_eq!(e.copper.net, net_key(net));
}

#[test]
fn coordinates_are_metres_with_y_up() {
    let (mut b, net) = board(2);
    b.add_fill(TOP, p(10.0, 20.0), p(12.0, 25.0), 0.0, Some(net));
    let e = extract(&b.build(), net);
    let ring = &e.copper.areas[0].polys[0].outer;
    let max = |f: fn(&tr_pdn::Point) -> f64| ring.iter().map(f).fold(f64::MIN, f64::max);
    assert!((max(|q| q.x) - 0.012).abs() < 1e-9);
    assert!((max(|q| q.y) - 0.025).abs() < 1e-9);
}

#[test]
fn an_arc_is_a_bent_strip_and_a_full_circle_a_ring() {
    let (mut b, net) = board(2);
    b.add_arc(TOP, p(20.0, 20.0), mm(5.0), 30.0, 150.0, mm(0.5), Some(net));
    let e = extract(&b.build(), net);
    assert_area(
        area(&e, 0),
        5.0 * 0.5 * (120.0f64).to_radians() + PI * 0.0625,
    );

    let (mut b, net) = board(2);
    b.add_arc(TOP, p(20.0, 20.0), mm(5.0), 0.0, 360.0, mm(0.5), Some(net));
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 2.0 * PI * 5.0 * 0.5);
    assert_eq!(e.copper.areas[0].polys.len(), 1);
    assert_eq!(e.copper.areas[0].polys[0].holes.len(), 1);
}

#[test]
fn every_pad_shape_has_its_area_and_a_terminal() {
    let simple = |kind, x: f64, y: f64| PadShape::Simple {
        kind,
        size_x: mm(x),
        size_y: mm(y),
        offset: Point::ORIGIN,
    };
    let leg = 0.5 * (2.0 - 2f64.sqrt()); // regular octagon of width 1
    let cases = [
        (simple(PadShapeKind::Round, 0.4, 0.4), PI * 0.04),
        (simple(PadShapeKind::Round, 2.0, 1.0), 1.0 + PI * 0.25),
        (simple(PadShapeKind::Rect, 2.0, 1.0), 2.0),
        (
            simple(PadShapeKind::RoundedRect { radius_pct: 50 }, 2.0, 1.0),
            2.0 - (4.0 - PI) * 0.0625,
        ),
        (
            simple(PadShapeKind::Octagon, 1.0, 1.0),
            1.0 - 2.0 * leg * leg,
        ),
        (
            simple(
                PadShapeKind::Chamfered {
                    chamfer_pct: 50,
                    corners: 0b0001,
                },
                2.0,
                1.0,
            ),
            2.0 - 0.25 * 0.25 / 2.0,
        ),
    ];
    for (shape, want) in cases {
        let (mut b, net) = board(2);
        let u1 = b.add_component("U1", "QFN", p(20.0, 20.0), 0.0, Side::Top);
        let id = b.add_smd_pad(Some(u1), "7", p(20.0, 20.0), TOP, shape, Some(net));
        b.pad_mut(id).unwrap().rotation = 30.0;
        let e = extract(&b.build(), net);
        assert_area(area(&e, 0), want);
        let t = &e.copper.terminals[0];
        assert_eq!((t.pin.component.as_str(), t.pin.pin.as_str()), ("U1", "7"));
        assert_eq!(t.contacts.len(), 1);
        assert_area(t.contacts[0].poly.area_m2() * 1e6, want);
        assert!(e.findings.is_empty(), "{:?}", e.findings);
    }
}

#[test]
fn a_custom_pad_contacts_through_its_linked_region() {
    let (mut b, net) = board(2);
    let pad = b.add_smd_pad(
        None,
        "1",
        p(20.0, 20.0),
        TOP,
        PadShape::round(mm(0.1)),
        Some(net),
    );
    // the region carries no net of its own: it belongs to the pad
    let r = b.add_region(
        TOP,
        Shape::new(rect(19.0, 19.0, 23.0, 21.0)),
        RegionKind::Copper,
        None,
    );
    b.region_mut(r).unwrap().pad = Some(pad);
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 8.0);
    assert_eq!(e.copper.terminals.len(), 1);
    assert_area(e.copper.terminals[0].contacts[0].poly.area_m2() * 1e6, 8.0);
    assert!(e.findings.is_empty(), "{:?}", e.findings);
}

#[test]
fn a_via_has_a_drilled_land_per_layer_and_a_barrel() {
    let (mut b, net) = board(4);
    let v = b.add_via_span(p(20.0, 20.0), mm(0.6), mm(0.3), 0, 2, Some(net));
    let e = extract(&b.build(), net);
    let ring = PI * (0.09 - 0.0225);
    for l in 0..3 {
        assert_area(area(&e, l), ring);
    }
    assert_eq!(area(&e, 3), 0.0);
    let bar = &e.copper.barrels[0];
    assert_eq!(bar.id, format!("via:{}", v.0));
    assert_eq!((bar.from.0, bar.to.0), (0, 2));
    assert!((bar.drill_m - 0.3e-3).abs() < 1e-12);
    assert_eq!(bar.plating_m, 25e-6);
    assert!((bar.at.x - 0.02).abs() < 1e-12);
    // no pad: the via and its lands are one island over three layers
    assert!(matches!(&e.findings[..], [Finding::Island { pieces, .. }] if pieces.len() == 3));
    let codes: Vec<&str> = e.assumptions.iter().map(|a| a.code.as_str()).collect();
    assert_eq!(
        codes,
        ["hole-size-as-drilled", Assumption::ISLAND_WITHOUT_TERMINAL]
    );
}

#[test]
fn a_through_pad_contacts_every_layer_and_carries_a_barrel() {
    let (mut b, net) = board(3);
    let j1 = b.add_component("J1", "HDR", p(20.0, 20.0), 0.0, Side::Top);
    let pad = b.add_th_pad(
        Some(j1),
        "2",
        p(20.0, 20.0),
        PadShape::round(mm(1.8)),
        Hole::round(mm(1.0), true),
        Some(net),
    );
    let e = extract(&b.build(), net);
    let t = &e.copper.terminals[0];
    assert_eq!(t.pad_id, format!("pad:{}", pad.0));
    let layers: Vec<u32> = t.contacts.iter().map(|c| c.layer.0).collect();
    assert_eq!(layers, [0, 1, 2]);
    assert_area(t.contacts[1].poly.area_m2() * 1e6, PI * (0.81 - 0.25));
    assert_eq!(e.copper.barrels[0].id, format!("pad:{}", pad.0));
    assert!(e.findings.is_empty(), "{:?}", e.findings);
}

#[test]
fn a_lead_is_soldered_on_the_side_away_from_its_component_and_only_in_a_plated_hole() {
    // a top part on two and four layers: soldered on the bottom layer; a bottom part: on the top layer
    for (n, side, want) in [(2, Side::Top, 1), (4, Side::Top, 3), (4, Side::Bottom, 0)] {
        let (mut b, net) = board(n);
        let j1 = b.add_component("J1", "HDR", p(20.0, 20.0), 0.0, side);
        b.add_th_pad(
            Some(j1),
            "1",
            p(20.0, 20.0),
            PadShape::round(mm(1.8)),
            Hole::round(mm(1.0), true),
            Some(net),
        );
        let e = extract(&b.build(), net);
        let t = &e.copper.terminals[0];
        assert_eq!(t.soldered, Some(LayerIndex(want)), "{n} layers, {side:?}");
        assert!(
            e.assumptions
                .iter()
                .any(|a| a.code == "lead-soldered-opposite"),
            "{:?}",
            e.assumptions
        );
    }
    // an unplated hole with a lead: no plating to check, no soldered side, no assumption about it
    let (mut b, net) = board(2);
    let j1 = b.add_component("J1", "HDR", p(20.0, 20.0), 0.0, Side::Top);
    b.add_th_pad(
        Some(j1),
        "1",
        p(20.0, 20.0),
        PadShape::round(mm(1.8)),
        Hole::round(mm(1.0), false),
        Some(net),
    );
    // a plated via beside the round pad, inside the square around it but outside its land: still unplated
    b.add_via(p(20.85, 20.85), mm(0.3), mm(0.15), Some(net));
    let e = extract(&b.build(), net);
    assert!(e.copper.terminals.iter().all(|t| t.soldered.is_none()));
    assert!(
        e.assumptions
            .iter()
            .all(|a| a.code != "lead-soldered-opposite"),
        "{:?}",
        e.assumptions
    );
}

#[test]
fn a_through_pad_without_a_component_does_not_short_its_barrel() {
    let (mut b, net) = board(3);
    b.add_th_pad(
        None,
        "1",
        p(20.0, 20.0),
        PadShape::round(mm(1.8)),
        Hole::round(mm(1.0), true),
        Some(net),
    );
    let e = extract(&b.build(), net);
    let contacts = &e.copper.terminals[0].contacts;
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].layer.0, 0);
    assert_eq!(e.copper.areas.len(), 3);
    assert_eq!(e.copper.barrels.len(), 1);
    assert!(e.findings.is_empty(), "{:?}", e.findings);
}

#[test]
fn an_unused_inner_land_is_no_copper() {
    let (mut b, net) = board(4);
    let pad = b.add_th_pad(
        None,
        "1",
        p(20.0, 20.0),
        PadShape::round(mm(1.8)),
        Hole::round(mm(1.0), true),
        Some(net),
    );
    if let PadStack::Through {
        remove_unused_inner,
        ..
    } = &mut b.pad_mut(pad).unwrap().stack
    {
        *remove_unused_inner = true;
    }
    b.add_track(
        Layer::Copper(2),
        p(20.0, 20.0),
        p(30.0, 20.0),
        mm(0.5),
        Some(net),
    );
    let e = extract(&b.build(), net);
    assert_eq!(area(&e, 1), 0.0);
    assert!(area(&e, 2) > 5.0);
    assert!(e.findings.is_empty(), "{:?}", e.findings);
}

#[test]
fn fills_and_regions_keep_rotation_holes_and_arcs() {
    let (mut b, net) = board(2);
    b.add_fill(TOP, p(5.0, 5.0), p(9.0, 7.0), 33.0, Some(net));
    let mut s = Shape::new(rect(20.0, 10.0, 30.0, 20.0));
    s.holes.push(Contour::circle(p(25.0, 15.0), mm(2.0)));
    b.add_region(TOP, s, RegionKind::Copper, Some(net));
    // cut-out regions are instructions for pours, not copper
    b.add_region(
        TOP,
        Shape::new(rect(40.0, 10.0, 50.0, 20.0)),
        RegionKind::PolygonCutout,
        Some(net),
    );
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 8.0 + 100.0 - PI * 4.0);
}

#[test]
fn a_pour_is_its_stored_fill_not_its_outline() {
    let (mut b, net) = board(2);
    let id = b.add_polygon(
        "P1",
        TOP,
        rect(5.0, 5.0, 45.0, 35.0),
        Some(net),
        PourSettings::default(),
    );
    let mut a = Shape::new(rect(5.0, 5.0, 15.0, 15.0));
    a.holes.push(rect(8.0, 8.0, 10.0, 10.0));
    // overlaps the first piece by 1 mm: counted once, not cancelled
    let c = Shape::new(rect(14.0, 5.0, 24.0, 15.0));
    b.polygon_mut(id).unwrap().fill = Some(vec![a, c]);
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 19.0 * 10.0 - 4.0);
    assert_eq!(e.copper.areas[0].polys.len(), 1);
}

#[test]
fn an_unpoured_and_a_shelved_polygon_are_reported() {
    let (mut b, net) = board(2);
    b.add_track(TOP, p(10.0, 10.0), p(20.0, 10.0), mm(1.0), Some(net));
    let outline = rect(5.0, 5.0, 45.0, 35.0);
    let a = b.add_polygon(
        "OPEN",
        TOP,
        outline.clone(),
        Some(net),
        PourSettings::default(),
    );
    let s = b.add_polygon(
        "AWAY",
        Layer::Copper(1),
        outline,
        Some(net),
        PourSettings::default(),
    );
    b.polygon_mut(s).unwrap().shelved = true;
    let e = extract(&b.build(), net);
    let got: Vec<_> = e
        .findings
        .iter()
        .filter_map(|f| match f {
            Finding::NotPoured {
                polygon, shelved, ..
            } => Some((*polygon, *shelved)),
            _ => None,
        })
        .collect();
    assert_eq!(got, [(a, false), (s, true)]);
}

#[test]
fn a_hatched_pour_stored_as_tracks_is_not_reported_as_unpoured() {
    let (mut b, net) = board(2);
    let id = b.add_polygon(
        "HATCH",
        TOP,
        rect(5.0, 5.0, 45.0, 35.0),
        Some(net),
        PourSettings {
            fill: PourFill::None,
            ..PourSettings::default()
        },
    );
    let t = b.add_track(TOP, p(5.0, 5.0), p(45.0, 5.0), mm(0.5), Some(net));
    let t = b.track_mut(t).unwrap();
    t.pour = Some(id);
    t.flags.polygon_fill = true;
    let e = extract(&b.build(), net);
    assert!(!e
        .findings
        .iter()
        .any(|f| matches!(f, Finding::NotPoured { .. })));
    assert_area(area(&e, 0), 20.0 + PI * 0.0625);
}

#[test]
fn a_negative_plane_is_the_board_minus_pullback_and_antipads() {
    let (mut b, net) = board(4);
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
            *kind = CopperKind::Plane;
            *plane_net = Some("VDD".into());
        }
    }
    st.plane_pullback.insert(1, mm(1.0));
    b.stackup(st);
    b.add_smd_pad(
        None,
        "1",
        p(20.0, 20.0),
        TOP,
        PadShape::rect(mm(2.0), mm(2.0)),
        Some(net),
    );
    b.add_via(p(20.0, 20.0), mm(0.6), mm(0.3), Some(net));
    let only_own = area(&extract(&b.board().clone(), net), 1);
    b.add_via(p(40.0, 20.0), mm(0.6), mm(0.3), Some(gnd));
    let b = b.build();
    let e = extract(&b, net);
    // default plane clearance: 20 mil from the hole edge
    let antipad = PI * (0.15f64 + 0.508).powi(2);
    assert!((only_own - area(&e, 1) - antipad).abs() < 0.02 * antipad);
    assert_area(area(&e, 1), 58.0 * 38.0 - antipad);
    // the via joins pad, plane and bottom land; nothing floats
    assert!(e.findings.is_empty(), "{:?}", e.findings);
    // the other net owns only the lands of its via, none of the plane
    let g = extract(&b, gnd);
    assert_eq!(area(&g, 1), 0.0);
}

#[test]
fn overlapping_objects_count_once() {
    let (mut b, net) = board(2);
    b.add_track(TOP, p(10.0, 10.0), p(20.0, 10.0), mm(2.0), Some(net));
    b.add_track(TOP, p(15.0, 5.0), p(15.0, 16.0), mm(1.0), Some(net));
    b.add_via(p(20.0, 10.0), mm(3.0), mm(1.5), Some(net));
    b.add_fill(TOP, p(8.0, 8.0), p(12.0, 12.0), 0.0, Some(net));
    b.add_th_pad(
        None,
        "M",
        p(15.0, 14.0),
        PadShape::rect(mm(3.0), mm(3.0)),
        Hole::round(mm(2.0), false),
        Some(net),
    );
    let e = extract(&b.build(), net);
    let seg = |x: f64, y: f64, a: (f64, f64), c: (f64, f64)| {
        let (dx, dy) = (c.0 - a.0, c.1 - a.1);
        let t = ((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy);
        let t = t.clamp(0.0, 1.0);
        (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
    };
    let inside = |x: f64, y: f64| {
        let copper = seg(x, y, (10.0, 10.0), (20.0, 10.0)) <= 1.0
            || seg(x, y, (15.0, 5.0), (15.0, 16.0)) <= 0.5
            || (x - 20.0).hypot(y - 10.0) <= 1.5
            || ((8.0..=12.0).contains(&x) && (8.0..=12.0).contains(&y))
            || ((x - 15.0).abs() <= 1.5 && (y - 14.0).abs() <= 1.5);
        copper && (x - 20.0).hypot(y - 10.0) > 0.75 && (x - 15.0).hypot(y - 14.0) > 1.0
    };
    // midpoint sampling of the 18 × 16 mm window around the copper
    let step = 0.005;
    let mut n = 0u64;
    for i in 0..3600 {
        for j in 0..3200 {
            let (x, y) = (
                6.0 + (f64::from(i) + 0.5) * step,
                3.0 + (f64::from(j) + 0.5) * step,
            );
            n += u64::from(inside(x, y));
        }
    }
    assert_area(area(&e, 0), n as f64 * step * step);
}

#[test]
fn a_drill_without_plating_cuts_copper_but_is_no_barrel() {
    let (mut b, net) = board(2);
    b.add_track(TOP, p(10.0, 10.0), p(30.0, 10.0), mm(3.0), Some(net));
    b.add_th_pad(
        None,
        "H",
        p(20.0, 10.0),
        PadShape::round(mm(1.0)),
        Hole::round(mm(1.0), false),
        None,
    );
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 60.0 + PI * 2.25 - PI * 0.25);
    assert!(e.copper.barrels.is_empty());
}

#[test]
fn copper_beyond_the_board_edge_or_in_a_cutout_is_cut_and_reported() {
    let (mut b, net) = board(2);
    b.add_cutout(rect(20.0, 0.0, 22.0, 20.0));
    b.add_smd_pad(
        None,
        "1",
        p(0.0, 10.0),
        TOP,
        PadShape::rect(mm(4.0), mm(2.0)),
        Some(net),
    );
    b.add_fill(TOP, p(1.0, 9.5), p(30.0, 10.5), 0.0, Some(net));
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 4.0 + 28.0 - 2.0);
    assert_area(e.copper.terminals[0].contacts[0].poly.area_m2() * 1e6, 4.0);
    assert!(e.findings.iter().any(
        |f| matches!(f, Finding::OffBoard { area_m2, .. } if (area_m2 * 1e6 - 6.0).abs() < 0.01)
    ));
    // the cut-out separates the right end from the pad
    assert!(e
        .findings
        .iter()
        .any(|f| matches!(f, Finding::Island { .. })));
}

#[test]
fn islands_and_split_nets_are_reported_and_a_via_heals_them() {
    let (mut b, net) = board(2);
    let sq = || PadShape::rect(mm(1.0), mm(1.0));
    let a = b.add_smd_pad(None, "1", p(10.0, 10.0), TOP, sq(), Some(net));
    let bottom = Layer::Copper(1);
    let c = b.add_smd_pad(None, "2", p(10.0, 10.0), bottom, sq(), Some(net));
    b.add_fill(TOP, p(30.0, 30.0), p(32.0, 31.0), 0.0, Some(net));
    let e = extract(&b.board().clone(), net);
    assert_eq!(e.findings.len(), 2, "{:?}", e.findings);
    match &e.findings[0] {
        Finding::Island { pieces, .. } => {
            assert_eq!(pieces[0].0 .0, 0);
            assert_area(pieces[0].1 * 1e6, 2.0);
        }
        f => panic!("{f:?}"),
    }
    assert_eq!(
        e.findings[1],
        Finding::SplitNet {
            parts: vec![vec![a], vec![c]]
        }
    );
    // the island is still in the areas
    assert_area(area(&e, 0), 3.0);

    b.add_via(p(10.0, 10.0), mm(0.6), mm(0.3), Some(net));
    let e = extract(&b.build(), net);
    assert!(!e
        .findings
        .iter()
        .any(|f| matches!(f, Finding::SplitNet { .. })));
}

#[test]
fn a_barrel_without_a_land_joins_only_the_copper_it_touches() {
    let (mut b, net) = board(3);
    let sq = || PadShape::rect(mm(1.0), mm(1.0));
    b.add_smd_pad(None, "1", p(10.0, 10.0), TOP, sq(), Some(net));
    // a via without lands: diameter = drill
    b.add_via(p(10.0, 10.0), mm(0.3), mm(0.3), Some(net));
    let mid = Layer::Copper(1);
    b.add_track(mid, p(10.0, 10.0), p(20.0, 10.0), mm(0.2), Some(net));
    b.add_fill(mid, p(10.5, 11.0), p(12.0, 12.0), 0.0, Some(net));
    let e = extract(&b.build(), net);
    assert!(
        matches!(&e.findings[..], [Finding::Island { pieces, .. }] if pieces.len() == 1),
        "{:?}",
        e.findings
    );
}

#[test]
fn slots_become_round_barrels_of_the_same_wall_length() {
    let (mut b, net) = board(2);
    b.add_th_pad(
        None,
        "1",
        p(20.0, 20.0),
        PadShape::rect(mm(4.0), mm(2.0)),
        Hole {
            kind: HoleKind::Slot {
                length: mm(3.0),
                rotation: 0.0,
            },
            ..Hole::round(mm(1.0), true)
        },
        Some(net),
    );
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 8.0 - (2.0 + PI * 0.25));
    let want = (PI + 4.0) / PI * 1e-3;
    assert!((e.copper.barrels[0].drill_m / want - 1.0).abs() < 1e-9);
    assert_eq!(e.assumptions[0].code, Assumption::SLOT_AS_ROUND_BARREL);
}

#[test]
fn the_drilled_size_assumption_states_how_much_copper_it_can_hide() {
    let (mut b, net) = board(2);
    b.add_via(p(10.0, 10.0), mm(0.6), mm(0.3), Some(net));
    b.add_via(p(20.0, 10.0), mm(0.5), mm(0.2), Some(net));
    let e = extract(&b.build(), net);
    let a = e
        .assumptions
        .iter()
        .find(|a| a.code == "hole-size-as-drilled")
        .unwrap();
    // the smallest hole decides: (0.2 + 0.025) / (0.2 - 0.025) = 1.286
    assert!(a.detail.contains("29 %"), "{}", a.detail);
}

#[test]
fn plating_is_never_invented() {
    let (mut b, net) = board(2);
    b.add_via(p(10.0, 10.0), mm(0.4), mm(0.1), Some(net));
    let b = b.build();
    let x = Extractor::new(&b).unwrap();
    assert!(matches!(
        x.extract(net, &ExtractOptions::default()),
        Err(PdnError::MissingData { .. })
    ));
    let with = |plating| x.extract(net, &ExtractOptions { plating });
    assert!(matches!(
        with(Plating::Given(-1.0)),
        Err(PdnError::InvalidInput { .. })
    ));
    let codes = |e: &Extraction| {
        e.assumptions
            .iter()
            .map(|a| a.code.clone())
            .collect::<Vec<_>>()
    };
    let e = with(Plating::Assumed(20e-6)).unwrap();
    assert!(codes(&e).contains(&Assumption::PLATING_DEFAULT.to_string()));
    // thicker than half the hole: solid copper, not a negative bore
    let e = with(Plating::Given(80e-6)).unwrap();
    assert!((e.copper.barrels[0].plating_m - 50e-6).abs() < 1e-12);
    assert!(codes(&e).contains(&"plating-closes-hole".to_string()));
}

#[test]
fn layers_come_from_the_stackup() {
    let (b, _) = board(2);
    let l = copper_layers(b.board()).unwrap();
    assert_eq!((l[0].index.0, l[1].index.0), (0, 1));
    assert!((l[0].thickness_m - 35e-6).abs() < 1e-12);
    assert!((l[1].z_m - 17.5e-6).abs() < 1e-12);
    assert!((l[0].z_m - (1.6e-3 - 17.5e-6)).abs() < 1e-12);
}

#[test]
fn missing_thickness_is_an_error() {
    for copper in [true, false] {
        let (mut b, _) = board(2);
        let mut st = b.board().stackup().clone();
        for e in &mut st.entries {
            match e {
                StackEntry::Copper { thickness, .. } if copper => *thickness = 0,
                StackEntry::Dielectric { thickness, .. } if !copper => *thickness = 0,
                _ => {}
            }
        }
        b.stackup(st);
        assert!(matches!(
            copper_layers(b.board()),
            Err(PdnError::MissingData { .. })
        ));
    }
}

#[test]
fn copper_without_a_net_or_without_width_is_reported() {
    let (mut b, net) = board(2);
    b.add_track(TOP, p(10.0, 10.0), p(20.0, 10.0), mm(1.0), Some(net));
    let thin = b.add_track(TOP, p(10.0, 20.0), p(20.0, 20.0), 0, Some(net));
    let tie = b.add_fill(TOP, p(19.0, 9.0), p(25.0, 11.0), 0.0, None);
    b.add_fill(TOP, p(40.0, 9.0), p(45.0, 11.0), 0.0, None);
    let via = b.add_via(p(15.0, 10.0), mm(0.5), 0, Some(net));
    let e = extract(&b.build(), net);
    assert_area(area(&e, 0), 10.0 + PI * 0.25);
    let has = |f: Finding| assert!(e.findings.contains(&f), "{f:?} not in {:?}", e.findings);
    has(Finding::NoCopper {
        object: thin.into(),
    });
    has(Finding::UnnettedCopper { object: tie.into() });
    has(Finding::NoBarrel { object: via.into() });
    let loose = |f: &&Finding| matches!(f, Finding::UnnettedCopper { .. });
    assert_eq!(e.findings.iter().filter(loose).count(), 1);
}

#[test]
fn a_net_without_copper_and_an_unknown_net_are_errors() {
    let (mut b, _) = board(2);
    let empty = b.net("EMPTY");
    let b = b.build();
    let x = Extractor::new(&b).unwrap();
    for net in [empty, NetId(9999)] {
        assert!(matches!(
            x.extract(net, &GIVEN),
            Err(PdnError::MissingData { .. })
        ));
    }
}

#[test]
fn a_board_too_far_from_the_origin_is_refused_not_a_panic() {
    let (mut b, net) = board(2);
    b.add_track(TOP, p(0.0, 0.0), p(5000.0, 0.0), mm(1.0), Some(net));
    assert!(matches!(
        Extractor::new(&b.build()),
        Err(PdnError::InvalidInput { .. })
    ));
}

#[test]
fn the_same_board_gives_the_same_result() {
    let make = || {
        let (mut b, net) = board(4);
        for i in 0..40 {
            let x = 5.0 + f64::from(i);
            b.add_via(p(x, 20.0), mm(0.6), mm(0.3), Some(net));
            b.add_track(TOP, p(x, 20.0), p(x + 0.7, 25.0), mm(0.2), Some(net));
        }
        let b = b.build();
        format!("{:?}", extract(&b, net))
    };
    assert_eq!(make(), make());
}

/// Q-520: a named region is on no output, so it carries no current, though the rule check takes it as copper.
#[test]
fn a_named_region_is_no_copper() {
    let net_area = |kind: RegionKind| {
        let (mut b, net) = board(2);
        b.add_region(
            TOP,
            Shape::new(rect(5.0, 5.0, 9.0, 9.0)),
            RegionKind::Copper,
            Some(net),
        );
        b.add_region(TOP, Shape::new(rect(20.0, 5.0, 22.0, 9.0)), kind, Some(net));
        area(&extract(&b.build(), net), 0)
    };
    assert_area(net_area(RegionKind::Copper), 24.0);
    assert_area(net_area(RegionKind::Named), 16.0);
}
