//! Component flips (tr-model 0.11.0 `BoardBuilder::flip_component`, DESIGN.md
//! §6n, run 25) through the live pipeline on the routed board with GND pours:
//! the flip mirrors a component and everything it owns in X and moves it to
//! the other side (SMD pads / owned tracks, arcs, fills, regions change copper
//! layer; through-hole stacks swap top / bottom and reverse their per-layer
//! table). After every flip the live report (`OnlineCheck`) must equal
//! `check_all`, and a fresh pipeline every few flips; flipping a component
//! twice about the same axis restores the board's findings exactly.
//!
//! `FLIP_SEED` / `FLIP_X` run longer sweeps.

use std::collections::BTreeMap;
use tr_geom::check::{check_all, CheckOpts, Finding, OnlineCheck};
use tr_geom::model::{from_model, gid, ModelClearance, PourCache};
use tr_geom::routed::{generate_routed, RoutedSpec};
use tr_geom::shape::*;
use tr_geom::synth::Rng;
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

fn same(got: &[Finding], want: &[Finding], tol: f64) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{} findings vs {}", got.len(), want.len()));
    }
    for (x, y) in got.iter().zip(want) {
        if !(x.kind == y.kind
            && x.layer == y.layer
            && x.objs == y.objs
            && x.required == y.required
            && (x.actual - y.actual).abs() <= tol)
        {
            return Err(format!("{x:?}\nvs {y:?}"));
        }
    }
    Ok(())
}

/// Give some components owned copper (a track, an arc, a fill, a region) on
/// the component's side, so the flip moves primitives of every kind.
fn add_owned(b: &mut BoardBuilder, r: &mut Rng) {
    let comps: Vec<_> = b
        .board()
        .components()
        .iter()
        .map(|c| (c.id, c.position, c.side))
        .collect();
    let n = b.board().copper_count();
    let nets: Vec<_> = b.board().nets().iter().map(|n| n.id).collect();
    for (k, (cid, p, side)) in comps.into_iter().enumerate() {
        if k % 3 != 0 {
            continue;
        }
        let l = Layer::Copper(if side == Side::Top { 0 } else { n - 1 });
        let net = if r.chance(0.3) {
            None
        } else {
            Some(nets[r.range(0, nets.len() as i64 - 1) as usize])
        };
        let d = |r: &mut Rng| r.range(-3 * MM, 3 * MM);
        let q = Point::new(p.x + d(r), p.y + d(r));
        let ids: Vec<ObjectId> = match k / 3 % 4 {
            0 => vec![b
                .add_track(
                    l,
                    q,
                    Point::new(q.x + MM, q.y + r.range(0, MM)),
                    6 * MIL,
                    net,
                )
                .into()],
            1 => {
                let st = r.range(0, 359) as f64;
                vec![b
                    .add_arc(
                        l,
                        q,
                        r.range(MM / 2, 2 * MM),
                        st,
                        st + r.range(10, 270) as f64,
                        8 * MIL,
                        net,
                    )
                    .into()]
            }
            2 => vec![b
                .add_fill(
                    l,
                    q,
                    Point::new(q.x + MM, q.y + MM / 2),
                    [0.0, 30.0][r.range(0, 1) as usize],
                    net,
                )
                .into()],
            _ => {
                let pts = vec![
                    q,
                    Point::new(q.x + 2 * MM, q.y),
                    Point::new(q.x + MM, q.y + MM),
                ];
                vec![b
                    .add_region(
                        l,
                        tr_model::Shape::new(Contour::from_points(pts)),
                        RegionKind::Copper,
                        net,
                    )
                    .into()]
            }
        };
        for id in ids {
            match b.board().kind_of(id) {
                Some(ObjKind::Track) => b.track_mut(TrackId(id.0)).unwrap().component = Some(cid),
                Some(ObjKind::Arc) => b.arc_mut(ArcId(id.0)).unwrap().component = Some(cid),
                Some(ObjKind::Fill) => b.fill_mut(FillId(id.0)).unwrap().component = Some(cid),
                Some(ObjKind::Region) => {
                    b.region_mut(RegionId(id.0)).unwrap().component = Some(cid)
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn flips_live_equal_check_all_and_double_flip_restores() {
    let seed: u64 = std::env::var("FLIP_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let x: usize = std::env::var("FLIP_X")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let mut r = Rng::new(0xF11B + seed);
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut flips = 0usize;
    let mut restored = 0usize;
    for bi in 0..x {
        let spec = RoutedSpec {
            size: 40 * MM,
            pads: 200,
            seed: 77 + seed + bi as u64,
            ..RoutedSpec::budget()
        };
        let (s, _) = generate_routed(&spec);
        let mut b = BoardBuilder::from_board(s.board);
        add_owned(&mut b, &mut r);
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let tile = [MM, 5 * MM][r.range(0, 1) as usize];
        let mut cache = PourCache::new(tile);
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let opts = CheckOpts {
            parallel: false,
            neck_width: if r.chance(0.5) { 8 * MIL } else { 0 },
            ..CheckOpts::default()
        };
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        assert!(
            same(
                &oc.findings(),
                &check_all(&g, b.board(), Some(&cache), &opts),
                1e-6
            )
            .is_ok(),
            "initial"
        );
        for step in 0..12 {
            let comps: Vec<_> = b
                .board()
                .components()
                .iter()
                .map(|c| (c.id, c.position))
                .collect();
            let (cid, p) = comps[r.range(0, comps.len() as i64 - 1) as usize];
            // about its own position (in place, RefEDA `L` while dragging), or an axis nearby
            let axis = if r.chance(0.6) {
                p.x
            } else {
                p.x + r.range(-2 * MM, 2 * MM)
            };
            let before = oc.findings();
            for half in 0..2 {
                assert!(b.flip_component(cid, axis));
                flips += 1;
                let applied = cache.apply(&mut g, &mut b, &rule);
                oc.update(&g, b.board(), &rule, Some(&cache), &applied);
                let want = check_all(&g, b.board(), Some(&cache), &opts);
                if let Err(e) = same(&oc.findings(), &want, 1e-6) {
                    panic!("board {bi} step {step} flip {half}: online vs check_all: {e}");
                }
                if half == 0 && step % 4 == 3 {
                    let mut fb = BoardBuilder::from_board(b.board().clone());
                    let frule = ModelClearance::new(fb.board());
                    let mut fg = from_model(fb.board());
                    let mut fc = PourCache::new(tile);
                    fc.pour_all(&mut fg, &mut fb, &frule);
                    let fresh = check_all(&fg, fb.board(), Some(&fc), &opts);
                    if let Err(e) = same(&want, &fresh, 10.0 * NM as f64) {
                        panic!("board {bi} step {step}: incremental vs fresh pipeline after a flip: {e}");
                    }
                    for f in &want {
                        *kinds.entry(format!("{:?}", f.kind)).or_default() += 1;
                    }
                }
                if half == 1 {
                    // pours are re-poured incrementally; the board itself is restored exactly
                    if let Err(e) = same(&oc.findings(), &before, 10.0 * NM as f64) {
                        panic!(
                            "board {bi} step {step}: double flip did not restore the findings: {e}"
                        );
                    }
                    restored += 1;
                }
            }
        }
    }
    println!("flips {flips}, restored {restored}; findings after single flips (sampled) {kinds:?}");
    assert!(kinds.values().sum::<usize>() > 0);
}

/// One SMD component flipped to the bottom: its pads land on the bottom
/// copper layer at mirrored positions, so a bottom-layer track of another net
/// under the mirrored footprint becomes a clearance finding and the top-layer
/// one it used to violate is clear.
#[test]
fn flipped_smd_pads_change_layer_for_the_check() {
    let mut b = BoardBuilder::new(2, 1600 * UM);
    b.outline(Contour::from_points([
        Point::new(0, 0),
        Point::new(20 * MM, 0),
        Point::new(20 * MM, 20 * MM),
        Point::new(0, 20 * MM),
    ]));
    let a = b.net("A");
    let c = b.net("B");
    let cid = b.add_component("U1", "SYN", Point::new(10 * MM, 10 * MM), 0.0, Side::Top);
    let pad = b.add_smd_pad(
        Some(cid),
        "1",
        Point::new(12 * MM, 10 * MM),
        Layer::Copper(0),
        PadShape::rect(MM, MM),
        Some(a),
    );
    // top track 0.1 mm (< 8 mil) from the pad's right edge; bottom track under its mirror image (x = 8 mm)
    let xt = 12 * MM + MM / 2 + 100 * UM + 5 * MIL;
    let top = b.add_track(
        Layer::Copper(0),
        Point::new(xt, 5 * MM),
        Point::new(xt, 15 * MM),
        10 * MIL,
        Some(c),
    );
    let bot = b.add_track(
        Layer::Copper(1),
        Point::new(8 * MM, 5 * MM),
        Point::new(8 * MM, 15 * MM),
        10 * MIL,
        Some(c),
    );
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 8 * MIL },
    );
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts {
        parallel: false,
        ..CheckOpts::default()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let pair = |f: &Finding, o: ObjectId| f.objs.contains(&gid(pad)) && f.objs.contains(&o.0);
    assert!(oc.findings().iter().any(|f| pair(f, top.into())));
    assert!(!oc.findings().iter().any(|f| pair(f, bot.into())));
    assert!(b.flip_component(cid, 10 * MM));
    let applied = cache.apply(&mut g, &mut b, &rule);
    oc.update(&g, b.board(), &rule, Some(&cache), &applied);
    let f = oc.findings();
    assert!(!f.iter().any(|f| pair(f, top.into())), "{f:?}");
    assert!(f.iter().any(|f| pair(f, bot.into())), "{f:?}");
    assert!(same(&f, &check_all(&g, b.board(), Some(&cache), &opts), 1e-6).is_ok());
}

/// Copper of a pad as tr-geom sees it (all layers' parts), probed by distance.
fn probe(b: &Board, pad: PadId, layer: u8, q: Point) -> f64 {
    let g = from_model(b);
    let o = g.get(gid(pad)).expect("pad");
    let part = o.part_on(layer as _).expect("land");
    tr_geom::dist::distance(&part.shape, &tr_geom::shape::Shape::Circle { c: q, r: 0 })
}

/// Largest |d(before, q) − d(after, mirror(q))| over probe points around the
/// pad: 0 when the flipped land is the mirror image of the original.
fn flip_error(shape: PadShape, rotation: f64) -> f64 {
    let mut b = BoardBuilder::new(2, 1600 * UM);
    b.outline(Contour::rect(Rect::new(
        Point::new(0, 0),
        Point::new(20 * MM, 20 * MM),
    )));
    let cid = b.add_component("U1", "SYN", Point::new(10 * MM, 10 * MM), 0.0, Side::Top);
    let c = Point::new(10 * MM + 700 * UM, 10 * MM - 300 * UM);
    let pad = b.add_smd_pad(Some(cid), "1", c, Layer::Copper(0), shape, None);
    b.pad_mut(pad).unwrap().rotation = rotation;
    let before = b.board().clone();
    let axis = 10 * MM;
    assert!(b.flip_component(cid, axis));
    let after = b.board().clone();
    let mut worst = 0.0f64;
    for i in -6..=6 {
        for j in -6..=6 {
            let q = Point::new(c.x + i * 400 * UM, c.y + j * 400 * UM);
            let d0 = probe(&before, pad, 0, q);
            let d1 = probe(&after, pad, 1, q.mirrored_x(axis));
            worst = worst.max((d0 - d1).abs());
        }
    }
    worst
}

/// Symmetric lands (centred rect / rounded rect / round, any rotation) flip
/// into their mirror image with tr-model 0.11.0.
#[test]
fn flipped_symmetric_pad_is_the_mirror_image() {
    for rot in [0.0, 30.0, 90.0, 217.5] {
        for s in [PadShape::rect(2 * MM, MM), PadShape::round(MM)] {
            let e = flip_error(s.clone(), rot);
            assert!(e < 2.0 * NM as f64, "{s:?} at {rot}°: {e}");
        }
    }
}

/// Asymmetric lands – an offset land, a custom L-shaped land – must flip into
/// their mirror image too (MODEL_REQUESTS #21, answered by tr-model 0.12.0:
/// `flip_component` mirrors the pad-local frame – offsets, custom contours,
/// chamfer corners, hole offset / slot rotation).
#[test]
fn flipped_asymmetric_pad_is_the_mirror_image() {
    let off = PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: MM,
        size_y: MM,
        offset: Point::new(MM, 300 * UM),
    };
    let l = PadShape::Custom {
        shape: tr_model::Shape::new(Contour::from_points([
            Point::new(0, 0),
            Point::new(2 * MM, 0),
            Point::new(2 * MM, MM / 2),
            Point::new(MM / 2, MM / 2),
            Point::new(MM / 2, 2 * MM),
            Point::new(0, 2 * MM),
        ])),
    };
    for rot in [0.0, 90.0, 30.0] {
        for s in [off.clone(), l.clone()] {
            let e = flip_error(s.clone(), rot);
            assert!(
                e < 2.0 * NM as f64,
                "{s:?} at {rot}°: off by up to {e} units"
            );
        }
    }
}

/// Component edits mixed (RefEDA drag with `L` / space): translate, rotate
/// about the component or a nearby point, flip – multi-object journal entries
/// every step. Live report = `check_all` after every edit, = fresh pipeline
/// every 5.
#[test]
fn component_moves_rotations_flips_live_equal_check_all() {
    let seed: u64 = std::env::var("FLIP_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let x: usize = std::env::var("FLIP_X")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let mut r = Rng::new(0xC0A7 + seed);
    let mut edits: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ms: Vec<f64> = Vec::new();
    for bi in 0..x {
        let spec = RoutedSpec {
            size: 40 * MM,
            pads: 200,
            seed: 501 + seed + bi as u64,
            ..RoutedSpec::budget()
        };
        let (s, _) = generate_routed(&spec);
        let mut b = BoardBuilder::from_board(s.board);
        add_owned(&mut b, &mut r);
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let tile = [MM, 5 * MM][r.range(0, 1) as usize];
        let mut cache = PourCache::new(tile);
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let opts = CheckOpts {
            parallel: false,
            neck_width: if r.chance(0.5) { 8 * MIL } else { 0 },
            ..CheckOpts::default()
        };
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        for step in 0..20 {
            let comps: Vec<_> = b
                .board()
                .components()
                .iter()
                .map(|c| (c.id, c.position))
                .collect();
            let (cid, p) = comps[r.range(0, comps.len() as i64 - 1) as usize];
            let what = match r.range(0, 3) {
                0 => {
                    // small nudges (contacts appear / vanish) or a long drag
                    let k = if r.chance(0.7) { 300 * UM } else { 6 * MM };
                    assert!(b.translate(cid, Point::new(r.range(-k, k), r.range(-k, k))));
                    "translate"
                }
                1 => {
                    let c = if r.chance(0.6) {
                        p
                    } else {
                        Point::new(p.x + r.range(-MM, MM), p.y + r.range(-MM, MM))
                    };
                    let deg = [90.0, 180.0, 270.0, 45.0, 13.0][r.range(0, 4) as usize];
                    assert!(b.rotate_component(cid, c, deg));
                    "rotate"
                }
                _ => {
                    assert!(b.flip_component(
                        cid,
                        p.x + if r.chance(0.5) { 0 } else { r.range(-MM, MM) }
                    ));
                    "flip"
                }
            };
            *edits.entry(what).or_default() += 1;
            let t0 = std::time::Instant::now();
            let applied = cache.apply(&mut g, &mut b, &rule);
            oc.update(&g, b.board(), &rule, Some(&cache), &applied);
            ms.push(t0.elapsed().as_secs_f64() * 1e3);
            let want = check_all(&g, b.board(), Some(&cache), &opts);
            if let Err(e) = same(&oc.findings(), &want, 1e-6) {
                panic!("board {bi} step {step} ({what}): online vs check_all: {e}");
            }
            if step % 5 == 4 {
                let mut fb = BoardBuilder::from_board(b.board().clone());
                let frule = ModelClearance::new(fb.board());
                let mut fg = from_model(fb.board());
                let mut fc = PourCache::new(tile);
                fc.pour_all(&mut fg, &mut fb, &frule);
                let fresh = check_all(&fg, fb.board(), Some(&fc), &opts);
                if let Err(e) = same(&want, &fresh, 10.0 * NM as f64) {
                    panic!("board {bi} step {step} ({what}): incremental vs fresh pipeline: {e}");
                }
            }
        }
    }
    ms.sort_by(f64::total_cmp);
    println!("component edits {edits:?}; apply + live update per edit median {:.2} ms, worst {:.2} ms (40 mm routed board, 200 pads, GND pours)", ms[ms.len() / 2], ms[ms.len() - 1]);
}

/// Run 30: `PourCache::apply` hands each pour only the edits on its own layer.
/// Flipping a part with SMD pads only (top ↔ bottom) on a 4-layer board with a
/// GND pour on every layer re-pours tiles of the outer pours only, and every
/// fill equals a fresh `pour_all` of the flipped board.
#[test]
fn flip_of_smd_part_repours_outer_layers_only() {
    let mut b = BoardBuilder::new(4, 1600 * UM);
    b.outline(Contour::from_points([
        Point::new(0, 0),
        Point::new(30 * MM, 0),
        Point::new(30 * MM, 30 * MM),
        Point::new(0, 30 * MM),
    ]));
    let gnd = b.net("GND");
    let sig = b.net("S");
    let cid = b.add_component("U1", "SYN", Point::new(15 * MM, 15 * MM), 0.0, Side::Top);
    for k in 0..4i64 {
        let net = if k % 2 == 0 { Some(gnd) } else { Some(sig) };
        b.add_smd_pad(
            Some(cid),
            &format!("{}", k + 1),
            Point::new(13 * MM + k * MM, 15 * MM),
            Layer::Copper(0),
            PadShape::rect(MM / 2, 3 * MM / 2),
            net,
        );
    }
    b.add_track(
        Layer::Copper(1),
        Point::new(5 * MM, 5 * MM),
        Point::new(25 * MM, 25 * MM),
        10 * MIL,
        Some(sig),
    );
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 10 * MIL },
    );
    let zone = Contour::from_points([
        Point::new(MM, MM),
        Point::new(29 * MM, MM),
        Point::new(29 * MM, 29 * MM),
        Point::new(MM, 29 * MM),
    ]);
    let polys: Vec<PolygonId> = (0..4u8)
        .map(|l| {
            b.add_polygon(
                "GND",
                Layer::Copper(l),
                zone.clone(),
                Some(gnd),
                PourSettings::default(),
            )
        })
        .collect();
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    assert!(b.flip_component(cid, 15 * MM));
    cache.apply(&mut g, &mut b, &rule);
    let retiled: BTreeMap<PolygonId, usize> = cache.retiled().iter().copied().collect();
    assert!(
        retiled.contains_key(&polys[0]) && retiled.contains_key(&polys[3]),
        "{retiled:?}"
    );
    assert!(
        !retiled.contains_key(&polys[1]) && !retiled.contains_key(&polys[2]),
        "{retiled:?}"
    );
    // the same board poured from scratch
    let mut fb = BoardBuilder::from_board(b.board().clone());
    let frule = ModelClearance::new(fb.board());
    let mut fg = from_model(fb.board());
    let mut fc = PourCache::new(5 * MM);
    fc.pour_all(&mut fg, &mut fb, &frule);
    for p in &polys {
        assert_eq!(
            b.board().polygon(*p).unwrap().fill,
            fb.board().polygon(*p).unwrap().fill,
            "polygon {p:?}"
        );
    }
}
