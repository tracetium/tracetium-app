//! Q-188: bounded model-outline and drill properties; synthetic inputs only.
use crate::copper_gen;
use tr_geom::boolean::{self, Shapes, GRID};
use tr_geom::holes::*;
use tr_geom::outline_ops::{self as op, Cut};
use tr_geom::shape::{Coord, Pt, Shape, MM, UM};
use tr_geom::synth::Rng;
use tr_model::{Board, Contour, Hole, HoleKind, Layer, PadShape, RuleKind, Scope};
const SEED: u64 = 188;
const TOL: Coord = UM;
fn rect(x: Coord, y: Coord, w: Coord, h: Coord) -> Contour {
    Contour::from_points([
        Pt::new(x, y),
        Pt::new(x + w, y),
        Pt::new(x + w, y + h),
        Pt::new(x, y + h),
    ])
}
fn shapes(c: &Contour) -> Shapes {
    boolean::normalize(vec![vec![c
        .flatten(TOL)
        .into_iter()
        .map(boolean::ip)
        .collect()]])
}
fn filled(c: &Cut) -> Shapes {
    boolean::union_all(
        c.pieces
            .iter()
            .map(|p| {
                boolean::difference(
                    &shapes(&p.outer),
                    &boolean::union_all(p.holes.iter().map(shapes).collect::<Vec<_>>().iter()),
                )
            })
            .collect::<Vec<_>>()
            .iter(),
    )
}
// Area uncertainty in model units squared: a boundary strip of width
// 2*(chord tolerance + grid rounding), plus one 1 um² sliver per contour.
// The factor two covers both operands; the perimeter includes the closing edge.
fn slack(cs: &[&Contour]) -> f64 {
    let p: f64 = cs.iter().map(|c| copper_gen::perimeter(&shapes(c))).sum();
    2.0 * (TOL + GRID) as f64 * p + cs.len() as f64 * op::SLIVER_AREA
}
fn valid(c: &Contour, ctx: &str) {
    let p = c.flatten(TOL);
    assert!(
        p.len() >= 3 && c.is_simple(TOL) && c.signed_area2() > 0,
        "{ctx}: invalid {c:?}"
    );
    assert!(
        p.iter()
            .enumerate()
            .all(|(i, a)| *a != p[(i + 1) % p.len()]),
        "{ctx}: closing/duplicate edge {c:?}"
    );
    assert!(op::area(c, TOL) > 0.0, "{ctx}: zero area {c:?}");
}
fn piece(outer: &Contour, holes: &[Contour], ctx: &str) {
    valid(outer, ctx);
    for h in holes {
        valid(h, ctx);
        // Whole hole geometry must be contained, not merely its centroid.
        assert!(
            boolean::area(&boolean::difference(&shapes(h), &shapes(outer))) <= slack(&[outer, h]),
            "{ctx}: outside hole {h:?}"
        );
    }
    assert!(
        holes.iter().map(|h| op::area(h, TOL)).sum::<f64>()
            <= op::area(outer, TOL) + slack(&[outer]),
        "{ctx}: hole area"
    );
}
fn cut_valid(c: &Cut, ctx: &str) {
    for p in &c.pieces {
        piece(&p.outer, &p.holes, ctx);
        let net = op::area(&p.outer, TOL) - p.holes.iter().map(|h| op::area(h, TOL)).sum::<f64>();
        let mut cs = vec![&p.outer];
        cs.extend(p.holes.iter());
        assert!((net - p.area).abs() <= slack(&cs), "{ctx}: net area {p:?}");
    }
    assert!(
        c.pieces.windows(2).all(|w| w[0].area >= w[1].area),
        "{ctx}: ordering {c:?}"
    );
}
#[test]
fn seeded_model_outlines() {
    let mut rng = Rng::new(SEED);
    for case in 0..128 {
        let n = rng.range(2, 6) as usize;
        let raw = copper_gen::copper(&mut rng, n, 4_000_000);
        let mut cs: Vec<Contour> = raw
            .iter()
            .flatten()
            .map(|r| Contour::from_points(r.iter().copied().map(boolean::pt)))
            .collect();
        assert!(
            !cs.is_empty() && cs.len() <= 8,
            "seed {SEED} case {case}: generator {raw:?}"
        );
        for c in &cs {
            assert!(
                c.len() <= 32 && c.is_simple(TOL) && op::area(c, TOL) > 0.0,
                "seed {SEED} case {case}: generator {raw:?}"
            );
        }
        cs.push(rect(0, 0, rng.range(1, 4) * MM, rng.range(1, 4) * MM));
        cs.push(Contour::from_points([
            Pt::new(0, 0),
            Pt::new(3 * MM, 0),
            Pt::new(3 * MM, MM),
            Pt::new(MM, MM),
            Pt::new(MM, 3 * MM),
            Pt::new(0, 3 * MM),
        ]));
        for (k, orig) in cs.iter().enumerate() {
            let a = if case % 2 == 0 {
                orig.clone()
            } else {
                orig.reversed()
            };
            let b = rect(MM, MM, 2 * MM, 2 * MM);
            let ctx = format!("seed {SEED} case {case}/{k}: a={a:?} b={b:?}");
            let eps = slack(&[&a, &b]);
            let aa = op::area(&a, TOL);
            assert_eq!(
                op::common_area(&a, &b, TOL),
                op::common_area(&b, &a, TOL),
                "{ctx}"
            );
            assert_eq!(op::common_area(&a, &a, TOL), aa, "{ctx}");
            let g = op::union_groups(&[a.clone(), b.clone()], TOL);
            assert_eq!(
                g,
                op::union_groups(&[a.clone(), b.clone()], TOL),
                "{ctx}: union order"
            );
            let mut members: Vec<_> = g.iter().flat_map(|x| x.members.clone()).collect();
            members.sort_unstable();
            assert_eq!(members, vec![0, 1], "{ctx}: partition");
            for x in &g {
                piece(&x.outer, &x.holes, &ctx);
            }
            let identical = op::union_groups(&[a.clone(), a.clone()], TOL);
            assert_eq!(identical.len(), 1, "{ctx}");
            assert!(
                boolean::area(&boolean::xor(&shapes(&a), &shapes(&identical[0].outer))) <= eps,
                "{ctx}: union idempotence"
            );
            let d = op::subtract(&a, std::slice::from_ref(&b), TOL);
            assert_eq!(
                d,
                op::subtract(&a, std::slice::from_ref(&b), TOL),
                "{ctx}: subtract order"
            );
            cut_valid(&d, &ctx);
            assert!(
                d.pieces.iter().map(|p| p.area).sum::<f64>() <= aa + eps,
                "{ctx}: subtract adds area"
            );
            let repeated: Vec<_> = d
                .pieces
                .iter()
                .flat_map(|p| {
                    let mut cuts = p.holes.clone();
                    cuts.push(b.clone());
                    op::subtract(&p.outer, &cuts, TOL).pieces
                })
                .collect();
            assert!(
                boolean::area(&boolean::xor(
                    &filled(&d),
                    &filled(&Cut {
                        pieces: repeated,
                        slivers: 0
                    })
                )) <= eps,
                "{ctx}: subtract idempotence"
            );
            let path = [Pt::new(-MM, 2 * MM), Pt::new(6 * MM, 2 * MM)];
            let s = op::slice(&a, &path, 100 * UM, TOL);
            cut_valid(&s, &ctx);
            assert_eq!(s, op::slice(&a, &path, 100 * UM, TOL), "{ctx}: slice order");
            assert!(
                s.pieces.iter().map(|p| p.area).sum::<f64>() <= aa + eps,
                "{ctx}: slice adds area"
            );
            for delta in [10 * UM, 200 * UM] {
                let out = op::grown(&a, delta, TOL);
                let inside = op::grown(&a, -delta, TOL);
                assert_eq!(out, op::grown(&a, delta, TOL), "{ctx}: growth order");
                assert_eq!(inside, op::grown(&a, -delta, TOL), "{ctx}: shrink order");
                for c in out.iter().chain(&inside) {
                    valid(c, &ctx);
                }
                assert!(
                    out.iter().map(|c| op::area(c, TOL)).sum::<f64>() + eps >= aa,
                    "{ctx}: outward"
                );
                assert!(
                    inside.iter().map(|c| op::area(c, TOL)).sum::<f64>() <= aa + eps,
                    "{ctx}: inward"
                );
            }
        }
    }
}
#[test]
fn exact_contacts_nested_holes_and_paths() {
    let a = rect(0, 0, 4 * MM, 4 * MM);
    let unit = (MM as f64).powi(2);
    assert_eq!(op::area(&a, TOL), 16.0 * unit);
    for (x, y, groups, overlap) in [(2, 0, 1, 8), (4, 0, 1, 0), (4, 4, 2, 0), (5, 0, 2, 0)] {
        let b = rect(x * MM, y * MM, 4 * MM, 4 * MM);
        assert_eq!(op::common_area(&a, &b, TOL), overlap as f64 * unit);
        assert_eq!(op::union_groups(&[a.clone(), b], TOL).len(), groups);
    }
    let d = op::subtract(&a, &[rect(MM, MM, 2 * MM, 2 * MM)], TOL);
    cut_valid(&d, "nested exact");
    assert_eq!(d.pieces.len(), 1);
    assert_eq!(d.pieces[0].holes.len(), 1);
    assert_eq!(d.pieces[0].area, 12.0 * unit);
    assert!(op::subtract(&a, std::slice::from_ref(&a), TOL)
        .pieces
        .is_empty());
    assert!(op::path_band(&[Pt::new(0, 0), Pt::new(0, 0)], 100 * UM, TOL).is_empty());
    let mut b = Board::builder(2, MM);
    let corners = [
        Pt::new(0, 0),
        Pt::new(4 * MM, 0),
        Pt::new(4 * MM, 4 * MM),
        Pt::new(0, 4 * MM),
        Pt::new(0, 0),
    ];
    for ab in corners.windows(2) {
        b.add_track(Layer::Copper(0), ab[0], ab[1], 100 * UM, None);
    }
    let board = b.build();
    let tracks: Vec<_> = board.tracks().iter().collect();
    let frame = op::outer_edge(&tracks, &[], TOL);
    assert_eq!(frame, op::outer_edge(&tracks, &[], TOL));
    assert_eq!(frame.len(), 1);
    valid(&frame[0], "frame");
    assert!(op::area(&frame[0], TOL) > 16.0 * unit);
    let band = op::path_band(&corners, 100 * UM, TOL);
    assert!(boolean::area(&band) < 2.0 * unit);
    let mut b = Board::builder(2, MM);
    b.add_track(
        Layer::Copper(0),
        Pt::new(0, 0),
        Pt::new(0, 0),
        200 * UM,
        None,
    );
    b.add_arc(
        Layer::Copper(0),
        Pt::new(2 * MM, 0),
        MM,
        0.0,
        180.0,
        100 * UM,
        None,
    );
    let board = b.build();
    let tracks: Vec<_> = board.tracks().iter().collect();
    let arcs: Vec<_> = board.arcs().iter().collect();
    let out = op::outer_edge(&tracks, &arcs, TOL);
    assert_eq!(out.len(), 2);
    assert_eq!(out, op::outer_edge(&tracks, &arcs, TOL));
    for c in &out {
        valid(c, "arc/zero track");
        assert!(c.has_arcs());
    }
}
#[test]
fn seeded_drills_geometry_spans_and_rules() {
    let mut rng = Rng::new(SEED + 1);
    for case in 0..64 {
        let mut b = Board::builder(4, MM);
        let mut expected = Vec::new();
        b.add_rule(
            "holes",
            1,
            Scope::All,
            Scope::All,
            RuleKind::HoleToHoleClearance { gap: 100 * UM },
        );
        b.add_rule(
            "ring",
            1,
            Scope::All,
            Scope::All,
            RuleKind::MinAnnularRing { ring: 100 * UM },
        );
        for i in 0..rng.range(2, 8) {
            let c = Pt::new(i * MM, case * UM);
            let d = rng.range(100, 300) * UM;
            if i % 4 == 3 {
                let from = rng.range(0, 2) as u8;
                let id = b.add_via_span(c, d + 400 * UM, d, from, from + 1, None);
                expected.push((
                    id.0,
                    Shape::Circle { c, r: d / 2 },
                    true,
                    true,
                    from,
                    from + 1,
                ));
            } else {
                let mut hole = Hole::round(d, i % 2 == 0);
                hole.offset = Pt::new(50 * UM, -20 * UM);
                hole.kind = match i % 3 {
                    0 => HoleKind::Round,
                    1 => HoleKind::Square,
                    _ => HoleKind::Slot {
                        length: d + 200 * UM,
                        rotation: 90.0,
                    },
                };
                let hc = c + hole.offset;
                let want = match i % 3 {
                    0 => Shape::Circle { c: hc, r: d / 2 },
                    1 => Shape::Rect {
                        c: hc,
                        hx: d / 2,
                        hy: d / 2,
                        rot_deg: 0.0,
                        corner: tr_geom::shape::Corner::Sharp,
                    },
                    _ => Shape::Capsule {
                        a: hc - Pt::new(0, 100 * UM),
                        b: hc + Pt::new(0, 100 * UM),
                        hw: d / 2,
                    },
                };
                let id = b.add_th_pad(None, "1", c, PadShape::round(2 * MM), hole, None);
                assert_eq!(
                    format!("{:?}", hole_shape(&hole.kind, hc, d, 0.0)),
                    format!("{want:?}"),
                    "seed {} case {case} hole {hole:?}",
                    SEED + 1
                );
                expected.push((id.0, want, hole.plated, false, 0, 3));
            }
        }
        let board = b.build();
        let drills = drills_of(&board);
        let ctx = format!("seed {} case {case}: {drills:?}", SEED + 1);
        assert_eq!(drills.len(), expected.len(), "{ctx}");
        assert!(drills.windows(2).all(|w| w[0].id < w[1].id), "{ctx}");
        for (d, (id, s, plated, via, from, to)) in drills.iter().zip(expected) {
            assert_eq!(
                (d.id, d.plated, d.via, d.from, d.to),
                (id, plated, via, from, to),
                "{ctx}"
            );
            assert_eq!(format!("{:?}", d.shape), format!("{s:?}"), "{ctx}");
            let area = boolean::area(&boolean::to_polys(&d.shape, TOL, false));
            assert!(area > 0.0 && area < (MM as f64).powi(2), "{ctx}");
            for other in &drills {
                assert_eq!(
                    d.overlaps_in_z(other),
                    (d.from..d.to).any(|l| (other.from..other.to).contains(&l)),
                    "{ctx}"
                );
            }
        }
        let mut rule = HoleRule::new(&board);
        assert_eq!(rule.max_rule(), 100 * UM);
        for _ in 0..2 {
            assert_eq!(rule.gap(None, None), Some(100 * UM));
            assert_eq!(
                rule.gap_kinds((None, "Via", None), (None, "Pad", None)),
                Some(100 * UM)
            );
        }
        assert!(check_annular_ring(&board).is_empty(), "{ctx}");
        assert!(check_hole_to_hole(&board).is_empty(), "{ctx}");
        assert_eq!(
            format!("{drills:?}"),
            format!("{:?}", drills_of(&board)),
            "{ctx}"
        );
    }
    // Independent rotation vectors, including a slot's intrinsic rotation.
    let c = Pt::new(MM, MM);
    let slot = hole_shape(
        &HoleKind::Slot {
            length: 600 * UM,
            rotation: 90.0,
        },
        c,
        200 * UM,
        90.0,
    );
    assert_eq!(
        format!("{slot:?}"),
        format!(
            "{:?}",
            Shape::Capsule {
                a: c + Pt::new(200 * UM, 0),
                b: c - Pt::new(200 * UM, 0),
                hw: 100 * UM
            }
        )
    );
}
#[test]
fn diagnostic_witnesses_and_no_rule_controls() {
    for enabled in [false, true] {
        let mut b = Board::builder(2, MM);
        if enabled {
            b.add_rule(
                "h",
                1,
                Scope::All,
                Scope::All,
                RuleKind::HoleToHoleClearance { gap: 100 * UM },
            );
            b.add_rule(
                "r",
                1,
                Scope::All,
                Scope::All,
                RuleKind::MinAnnularRing { ring: 100 * UM },
            );
        }
        let a = b.add_via(Pt::new(0, 0), 240 * UM, 200 * UM, None);
        let z = b.add_via(Pt::new(250 * UM, 0), 240 * UM, 200 * UM, None);
        let board = b.build();
        let ds = drills_of(&board);
        let ids = [a.0, z.0];
        let mut r = HoleRule::new(&board);
        assert_eq!(r.max_rule(), if enabled { 100 * UM } else { 0 });
        assert_eq!(r.gap(None, None), enabled.then_some(100 * UM));
        let h = check_hole_to_hole(&board);
        let ring = check_annular_ring(&board);
        assert_eq!(h.len(), usize::from(enabled));
        assert_eq!(ring.len(), if enabled { 4 } else { 0 });
        if enabled {
            assert_eq!(h[0].required, 100 * UM);
            assert!((h[0].actual - (50 * UM) as f64).abs() < 1.0);
            assert_eq!((h[0].a, h[0].b), (a.0, z.0));
        }
        for _ in 0..2 {
            assert_eq!(
                format!("{h:?}"),
                format!("{:?}", check_hole_to_hole_of(&board, &ds, &ids))
            );
            assert_eq!(
                format!("{ring:?}"),
                format!("{:?}", check_annular_ring_of(&board, &ds, &ids))
            );
            assert_eq!(
                format!("{h:?}"),
                format!("{:?}", check_hole_to_hole(&board))
            );
            assert_eq!(
                format!("{ring:?}"),
                format!("{:?}", check_annular_ring(&board))
            );
        }
    }
}

#[test]
fn rotated_pad_offsets_disabled_rules_and_breakout() {
    for kind in [
        HoleKind::Round,
        HoleKind::Square,
        HoleKind::Slot {
            length: 600 * UM,
            rotation: 0.0,
        },
    ] {
        let mut b = Board::builder(2, MM);
        let mut h = Hole::round(200 * UM, true);
        h.kind = kind;
        h.offset = Pt::new(100 * UM, 0);
        let id = b.add_th_pad(None, "1", Pt::new(MM, MM), PadShape::round(2 * MM), h, None);
        b.pad_mut(id).unwrap().rotation = 90.0;
        let rule = b.add_rule(
            "disabled",
            1,
            Scope::All,
            Scope::All,
            RuleKind::HoleToHoleClearance { gap: MM },
        );
        b.rule_mut(rule).unwrap().enabled = false;
        let board = b.build();
        let ds = drills_of(&board);
        let d = &ds[0];
        let c = Pt::new(MM, MM + 100 * UM);
        let expected = match kind {
            HoleKind::Round => Shape::Circle { c, r: 100 * UM },
            HoleKind::Square => Shape::Rect {
                c,
                hx: 100 * UM,
                hy: 100 * UM,
                rot_deg: 90.0,
                corner: tr_geom::shape::Corner::Sharp,
            },
            HoleKind::Slot { .. } => Shape::Capsule {
                a: c - Pt::new(0, 200 * UM),
                b: c + Pt::new(0, 200 * UM),
                hw: 100 * UM,
            },
        };
        assert_eq!(
            format!("{:?}", d.shape),
            format!("{expected:?}"),
            "rotation {kind:?}"
        );
        let polys = boolean::to_polys(&d.shape, TOL, false);
        // The entire drill is within a radius 1 mm land at (1,1) mm.
        let land = boolean::to_polys(
            &Shape::Circle {
                c: Pt::new(MM, MM),
                r: MM,
            },
            TOL,
            false,
        );
        assert_eq!(
            boolean::area(&boolean::difference(&polys, &land)),
            0.0,
            "containment {kind:?}"
        );
        let mut rules = HoleRule::new(&board);
        assert_eq!(rules.max_rule(), 0);
        assert_eq!(rules.gap(None, None), None);
        assert_eq!(
            rules.gap_kinds((None, "Via", None), (None, "Pad", None)),
            None
        );
        assert!(check_hole_to_hole(&board).is_empty());
    }
    // Deliberate outside hole: ring must report zero, not a positive land width.
    let mut b = Board::builder(2, MM);
    let mut h = Hole::round(200 * UM, true);
    h.offset = Pt::new(MM, 0);
    let id = b.add_th_pad(None, "1", Pt::new(0, 0), PadShape::round(400 * UM), h, None);
    b.add_rule(
        "ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    let board = b.build();
    let got = check_annular_ring(&board);
    assert_eq!(got.len(), 2);
    for (layer, v) in got.iter().enumerate() {
        assert_eq!(
            (v.a, v.b, v.layer, v.required),
            (id.0, id.0, layer as u8, 100 * UM)
        );
        assert_eq!(v.actual, 0.0);
        assert_eq!(v.at, Pt::new(MM, 0));
    }
}
