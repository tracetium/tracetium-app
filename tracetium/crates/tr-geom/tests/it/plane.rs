//! `plane` – negative plane layers as positive copper.

use crate::perf;

use std::time::{Duration, Instant};
use tr_geom::board::GeomBoard;
use tr_geom::boolean::{self, area, Shapes};
use tr_geom::conn::{touch_on, Connectivity};
use tr_geom::dist::core_distance;
use tr_geom::model::{from_model, from_model_planes, sync};
use tr_geom::plane::{PlaneCache, PlaneOpts, DEFAULT_PLANE_CLEARANCE};
use tr_geom::shape::{MM, UM};
use tr_geom::synth::{generate, GenSpec, Rng};
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

/// Make copper `layer` a plane of net `net`.
fn make_plane(b: &mut BoardBuilder, layer: u8, net: &str) {
    let mut st = b.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net,
            ..
        } = e
        {
            if *index == layer {
                *kind = CopperKind::Plane;
                *plane_net = Some(net.to_string());
            }
        }
    }
    b.stackup(st);
}

/// Plane piece objects on `layer`.
fn pieces(g: &GeomBoard, layer: u8) -> Vec<u64> {
    g.plane_objs()
        .filter(|o| o.part_on(layer).is_some())
        .map(|o| o.id)
        .collect()
}

/// Some plane piece touches object `id` on `layer`.
fn touches_plane(g: &GeomBoard, layer: u8, id: u64) -> bool {
    pieces(g, layer)
        .into_iter()
        .any(|p| touch_on(g, layer, id, p))
}

/// Gap between object `id` and the plane copper on `layer`.
fn plane_gap(g: &GeomBoard, layer: u8, id: u64) -> f64 {
    let c = &g.get(id).unwrap().part_on(layer).unwrap().core;
    pieces(g, layer)
        .into_iter()
        .map(|p| core_distance(c, g.core(p, layer)))
        .fold(f64::INFINITY, f64::min)
}

fn rule(b: &mut BoardBuilder, name: &str, kind: RuleKind) {
    b.add_rule(name, 1, Scope::All, Scope::All, kind);
}

/// 4 layers, 20 × 20 mm, L1 = GND plane.
fn small() -> (BoardBuilder, NetId, NetId) {
    let mut b = Board::builder(4, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(20 * MM, 20 * MM)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    make_plane(&mut b, 1, "GND");
    (b, gnd, sig)
}

fn plane_area(b: &Board) -> f64 {
    let pc = PlaneCache::build(b, PlaneOpts::default());
    area(&boolean::union_all(std::iter::once(
        &pc.layer(1).unwrap().copper(),
    )))
}

fn mm2(a: f64) -> f64 {
    a / (MM as f64 * MM as f64)
}

#[test]
fn empty_plane_is_the_pulled_back_outline() {
    let (b, gnd, _) = small();
    let g = from_model(b.board());
    let ps = pieces(&g, 1);
    assert_eq!(ps.len(), 1);
    let o = g.get(ps[0]).expect("plane object");
    assert_eq!(o.net, Some(gnd));
    let w = 20.0 - 2.0 * (20 * MIL) as f64 / MM as f64;
    let a = mm2(plane_area(b.board()));
    // round inward offset of a rectangle keeps sharp corners
    assert!((a - w * w).abs() < 1e-3, "area {a} vs {}", w * w);
    let bb = o.bbox();
    assert!((bb.min.x - 20 * MIL).abs() <= 2 * UM, "{bb:?}");
    // no plane on the signal layers
    assert!(pieces(&g, 0).is_empty() && pieces(&g, 2).is_empty());
}

#[test]
fn other_net_via_gets_an_anti_pad_from_the_hole_edge() {
    let (mut b, _, sig) = small();
    let v = b.add_via(
        Point::new(10 * MM, 10 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    let g = from_model(b.board());
    // the via keeps only its barrel on the plane layer
    let part = g.get(v.0).unwrap().part_on(1).unwrap();
    assert_eq!(part.core.bbox().max.x - part.core.bbox().min.x, 3 * MM / 10);
    assert!(!touches_plane(&g, 1, v.0));
    let d = plane_gap(&g, 1, v.0);
    let want = DEFAULT_PLANE_CLEARANCE as f64;
    assert!(
        d >= want - 1.0 && d <= want + 2.0 * UM as f64,
        "gap {d} vs {want}"
    );
    // rule overrides the default
    rule(&mut b, "PC", RuleKind::PlaneClearance { gap: 10 * MIL });
    let g = from_model(b.board());
    let d = plane_gap(&g, 1, v.0);
    assert!(
        d >= (10 * MIL) as f64 - 1.0 && d <= (10 * MIL + 2 * UM) as f64,
        "gap {d}"
    );
}

#[test]
fn same_net_connections_direct_relief_and_no_connect() {
    let (mut b, gnd, _) = small();
    let v = b.add_via(
        Point::new(10 * MM, 10 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    let full = mm2(plane_area(&{
        let (e, _, _) = small();
        e.build()
    }));
    // default rule: relief 4 × 10 mil spokes, 10 mil gap, 20 mil expansion
    let g = from_model(b.board());
    assert!(
        touches_plane(&g, 1, v.0),
        "relief connects through its spokes"
    );
    let rin = (15 * MM / 100 + 20 * MIL) as f64;
    let rout = rin + (10 * MIL) as f64;
    let ring = std::f64::consts::PI * (rout * rout - rin * rin);
    let spokes = 4.0 * (10 * MIL) as f64 * (rout - rin);
    let cut = full - mm2(plane_area(b.board()));
    let want = mm2(ring - spokes);
    assert!(
        (cut - want).abs() / want < 0.03,
        "relief cut {cut} vs {want}"
    );
    // the inner island holds the barrel and is connected: one piece on the layer
    let pc = PlaneCache::build(b.board(), PlaneOpts::default());
    let u = boolean::union_all(std::iter::once(&pc.layer(1).unwrap().copper()));
    assert_eq!(u.len(), 1, "one plane piece");

    rule(
        &mut b,
        "Direct",
        RuleKind::PlaneConnect {
            style: ConnectStyle::Direct,
        },
    );
    let g = from_model(b.board());
    assert!(touches_plane(&g, 1, v.0));
    assert!(
        (mm2(plane_area(b.board())) - full).abs() < 1e-6,
        "direct cuts nothing"
    );

    rule(
        &mut b,
        "NC",
        RuleKind::PlaneConnectFull {
            pad: ConnectStyle::NoConnect,
            via: ConnectStyle::NoConnect,
            pad_expansion: 0,
            via_expansion: 0,
            relief_angle: None,
        },
    );
    // the Full rule (priority 1, added later) is consulted first
    let g = from_model(b.board());
    assert!(!touches_plane(&g, 1, v.0), "no connect = anti-pad");
}

#[test]
fn relief_spokes_follow_the_rule_angle_and_count() {
    let (mut b, gnd, _) = small();
    let c = Point::new(10 * MM, 10 * MM);
    b.add_via(c, 6 * MM / 10, 3 * MM / 10, Some(gnd));
    let relief = ConnectStyle::Relief {
        conductor_width: 10 * MIL,
        entries: 2,
        air_gap: 10 * MIL,
    };
    rule(
        &mut b,
        "R45",
        RuleKind::PlaneConnectFull {
            pad: relief,
            via: relief,
            pad_expansion: 20 * MIL,
            via_expansion: 20 * MIL,
            relief_angle: Some(45.0),
        },
    );
    let pc = PlaneCache::build(b.board(), PlaneOpts::default());
    let cu: Shapes = pc.layer(1).unwrap().copper();
    let probe = |deg: f64| {
        let r = (15 * MM / 100 + 25 * MIL) as f64; // middle of the air gap
        let (s, k) = deg.to_radians().sin_cos();
        let p = Point::new(c.x + (r * k) as Coord, c.y + (r * s) as Coord);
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
            &boolean::union_all(std::iter::once(&cu)),
            &sq,
        )) > 0.0
    };
    assert!(probe(45.0) && probe(225.0), "spokes at 45 / 225");
    assert!(
        !probe(135.0) && !probe(315.0) && !probe(0.0) && !probe(90.0),
        "air gap elsewhere"
    );
}

#[test]
fn split_line_divides_the_plane_and_npth_gets_an_anti_pad() {
    let (mut b, _, _) = small();
    b.add_track(
        Layer::Copper(1),
        Point::new(10 * MM, -MM),
        Point::new(10 * MM, 21 * MM),
        20 * MIL,
        None,
    );
    let p = b.add_th_pad(
        None,
        "M",
        Point::new(5 * MM, 5 * MM),
        PadShape::round(2 * MM),
        Hole::round(MM, false),
        None,
    );
    let g = from_model(b.board());
    // the split track is no copper object on the plane layer
    let pc = PlaneCache::build(b.board(), PlaneOpts::default());
    let u = boolean::union_all(std::iter::once(&pc.layer(1).unwrap().copper()));
    assert_eq!(u.len(), 2, "two plane halves");
    let o = g.get(p.0).unwrap().part_on(1).unwrap();
    assert!(o.npth, "npth drill on the plane layer");
    assert_eq!(pieces(&g, 1).len(), 2, "two plane objects");
    let d = plane_gap(&g, 1, p.0);
    assert!(d >= DEFAULT_PLANE_CLEARANCE as f64 - 1.0, "{d}");
}

#[test]
fn connectivity_runs_through_the_plane() {
    let (mut b, gnd, _) = small();
    let v1 = b.add_via(
        Point::new(3 * MM, 3 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    let v2 = b.add_via(
        Point::new(17 * MM, 17 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    let g = from_model(b.board());
    let c = Connectivity::build(&g);
    assert_eq!(c.component_of(v1.0), c.component_of(v2.0));
    assert!(c.opens().is_empty(), "{:?}", c.opens());
    // a split line between them opens the net
    b.add_track(
        Layer::Copper(1),
        Point::new(-MM, 10 * MM),
        Point::new(21 * MM, 10 * MM),
        20 * MIL,
        None,
    );
    let g = from_model(b.board());
    let c = Connectivity::build(&g);
    assert_ne!(c.component_of(v1.0), c.component_of(v2.0));
}

/// Budget board with L1 turned into a GND plane (its tracks removed).
fn budget_plane_board() -> (BoardBuilder, NetId) {
    let s = generate(&GenSpec::budget());
    let mut b = BoardBuilder::from_board(s.board);
    let l1: Vec<TrackId> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(1))
        .map(|t| t.id)
        .collect();
    for t in l1 {
        b.remove(t);
    }
    make_plane(&mut b, 1, "GND");
    b.take_changes();
    (b, s.gnd)
}

fn same_copper(a: &Shapes, b: &Shapes) -> f64 {
    let x = boolean::xor(
        &boolean::union_all(std::iter::once(a)),
        &boolean::union_all(std::iter::once(b)),
    );
    area(&x)
}

#[test]
fn incremental_update_equals_fresh_build() {
    let (mut b, gnd, _) = small();
    let mut r = Rng::new(7);
    let nets = [Some(gnd), b.board().net_by_name("SIG").map(|n| n.id), None];
    let mut vias = Vec::new();
    for i in 0..40 {
        let p = Point::new(r.range(MM, 19 * MM), r.range(MM, 19 * MM));
        vias.push(b.add_via(p, 6 * MM / 10, 3 * MM / 10, nets[i % 3]));
    }
    b.add_track(
        Layer::Copper(1),
        Point::new(MM, 7 * MM),
        Point::new(19 * MM, 9 * MM),
        20 * MIL,
        None,
    );
    b.take_changes();
    let opts = PlaneOpts {
        tile: 3 * MM,
        ..PlaneOpts::default()
    };
    let (mut g, mut pc) = from_model_planes(b.board(), opts.clone());
    for step in 0..60 {
        let v = vias[r.range(0, vias.len() as i64 - 1) as usize];
        match step % 4 {
            0 | 1 => {
                let vm = b.via_mut(v).unwrap();
                vm.position = Point::new(r.range(MM, 19 * MM), r.range(MM, 19 * MM));
            }
            2 => b.via_mut(v).unwrap().net = nets[r.range(0, 2) as usize],
            _ => {
                let t = b.add_track(
                    Layer::Copper(1),
                    Point::new(r.range(MM, 19 * MM), r.range(MM, 19 * MM)),
                    Point::new(r.range(MM, 19 * MM), r.range(MM, 19 * MM)),
                    10 * MIL,
                    None,
                );
                let ch = b.take_changes();
                let ids: Vec<ObjectId> = tr_geom::model::changed_ids(&ch)
                    .into_iter()
                    .map(|x| x.0)
                    .collect();
                for id in &ids {
                    sync(&mut g, b.board(), *id);
                }
                pc.update(&mut g, b.board(), &ids);
                b.remove(t);
            }
        }
        let ch = b.take_changes();
        let ids: Vec<ObjectId> = tr_geom::model::changed_ids(&ch)
            .into_iter()
            .map(|x| x.0)
            .collect();
        for id in &ids {
            sync(&mut g, b.board(), *id);
        }
        pc.update(&mut g, b.board(), &ids);
        let fresh = PlaneCache::build(b.board(), opts.clone());
        let d = same_copper(
            &pc.layer(1).unwrap().copper(),
            &fresh.layer(1).unwrap().copper(),
        );
        assert!(d < 1e-9 * (MM * MM) as f64, "step {step}: xor area {d}");
        // the geometry object follows
        let fg = from_model(b.board());
        let bbs = |g: &GeomBoard| {
            let mut v: Vec<_> = pieces(g, 1)
                .into_iter()
                .map(|id| g.get(id).unwrap().bbox())
                .map(|b| (b.min.x, b.min.y, b.max.x, b.max.y))
                .collect();
            v.sort();
            v
        };
        assert_eq!(bbs(&g), bbs(&fg), "step {step}");
        assert_eq!(pieces(&g, 1).len(), pc.layer(1).unwrap().pieces());
    }
}

#[test]
fn moved_update_equals_the_model_moved_and_back() {
    // Q-123: a drag shows vias moved before the model has them there – the plane copper of the shown place equals
    // a fresh build of the board with the vias really moved, and putting them back equals the start
    let (mut b, gnd, sig) = small();
    let v1 = b.add_via(
        Point::new(5 * MM, 5 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    let v2 = b.add_via(
        Point::new(7 * MM, 5 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    b.add_via(
        Point::new(15 * MM, 15 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    b.take_changes();
    let opts = PlaneOpts {
        tile: 3 * MM,
        ..PlaneOpts::default()
    };
    let start = PlaneCache::build(b.board(), opts.clone());
    let (mut g, mut pc) = from_model_planes(b.board(), opts.clone());
    let ids = [ObjectId(v1.0), ObjectId(v2.0)];
    let d = Point::new(4 * MM + 250 * UM, 3 * MM);
    pc.update_moved(&mut g, b.board(), &ids, d.x, d.y);
    assert!(
        !pc.changes().replaced.is_empty() || !pc.changes().regions.is_empty(),
        "plane pieces changed"
    );
    let mut moved = b.clone();
    for v in [v1, v2] {
        let vm = moved.via_mut(v).unwrap();
        vm.position = vm.position + d;
    }
    let fresh = PlaneCache::build(moved.board(), opts.clone());
    let x = same_copper(
        &pc.layer(1).unwrap().copper(),
        &fresh.layer(1).unwrap().copper(),
    );
    assert!(x < 1e-9 * (MM * MM) as f64, "moved: xor area {x}");
    assert_eq!(
        pc.layer(1).unwrap().pieces(),
        fresh.layer(1).unwrap().pieces()
    );
    // the relief of the GND via moved with it (the spoke check sees it at the new place)
    assert_eq!(pc.relief_report(), fresh.relief_report());
    // back (delta 0 = the model's place)
    pc.update_moved(&mut g, b.board(), &ids, 0, 0);
    let x = same_copper(
        &pc.layer(1).unwrap().copper(),
        &start.layer(1).unwrap().copper(),
    );
    assert!(x < 1e-9 * (MM * MM) as f64, "back: xor area {x}");
}

#[test]
fn timing_budget_plane_build_and_update() {
    let (mut b, _) = budget_plane_board();
    let t0 = Instant::now();
    let pc = PlaneCache::build(b.board(), PlaneOpts::default());
    let build = t0.elapsed();
    let l = pc.layer(1).unwrap();
    let cuts =
        b.board().pads().iter().filter(|p| p.hole.is_some()).count() + b.board().vias().len();
    let t1 = Instant::now();
    let (mut g, mut pc) = from_model_planes(b.board(), PlaneOpts::default());
    let fm = t1.elapsed();
    assert!(!pieces(&g, 1).is_empty());
    let _ = l;
    let vias: Vec<ViaId> = b.board().vias().iter().map(|v| v.id).collect();
    let mut times = Vec::new();
    let d = Point::new(450 * UM, -300 * UM);
    for i in 0..20 {
        let id = vias[(i * 7919 + 13) % vias.len()];
        {
            let v = b.via_mut(id).unwrap();
            v.position = v.position + d;
        }
        let t = Instant::now();
        let ids: Vec<ObjectId> = tr_geom::model::changed_ids(&b.take_changes())
            .into_iter()
            .map(|x| x.0)
            .collect();
        for id in &ids {
            sync(&mut g, b.board(), *id);
        }
        pc.update(&mut g, b.board(), &ids);
        times.push(t.elapsed());
    }
    times.sort();
    let m = times[times.len() / 2];
    println!(
        "BUDGET plane (L1 GND, {cuts} drills): build {:.1} ms, from_model_planes {:.1} ms, update per moved via median {:.2} ms worst {:.2} ms",
        build.as_secs_f64() * 1e3,
        fm.as_secs_f64() * 1e3,
        m.as_secs_f64() * 1e3,
        times.last().unwrap().as_secs_f64() * 1e3
    );
    assert!(
        build < perf::budget(Duration::from_millis(500)),
        "plane build {build:?}"
    );
    assert!(
        m < perf::budget(Duration::from_millis(50)),
        "plane update {m:?}"
    );
}

/// Routed board with L1 a negative GND plane (its pour removed); live report
/// through `PourCache::apply` + `OnlineCheck::update` equals a fresh
/// `check_all` after every edit (via moves / re-nets reshape the plane).
#[test]
fn online_check_with_plane_equals_check_all() {
    online_equals_check_all(true);
}

/// The same edits with L1 an ordinary signal layer (the L1 pour removed):
/// covers thermal verdicts for re-netted vias in pours whose copper did not
/// change (found by this test, fixed in `OnlineCheck::update`).
#[test]
fn online_check_without_plane_equals_check_all() {
    online_equals_check_all(false);
}

/// The same edits with plane necks checked (run 18): the live plane neck
/// finding (block-wise update over the recomputed plane tiles) equals the
/// fresh one after every edit, and plane necks occur.
#[test]
fn online_plane_necks_equal_check_all() {
    online_equals_check_all_with(true, 16 * MIL);
}

fn online_equals_check_all(plane: bool) {
    online_equals_check_all_with(plane, 0);
}

fn online_equals_check_all_with(plane: bool, plane_neck_width: Coord) {
    use tr_geom::check::{check_all, CheckOpts, OnlineCheck};
    use tr_geom::model::{ModelClearance, PourCache};
    use tr_geom::routed::{generate_routed, RoutedSpec, G};
    let spec = RoutedSpec {
        size: 40 * MM,
        pads: 250,
        seed: 5,
        ..RoutedSpec::budget()
    };
    let (s, _) = generate_routed(&spec);
    let mut b = BoardBuilder::from_board(s.board);
    let pl: Vec<PolygonId> = b
        .board()
        .polygons()
        .iter()
        .filter(|p| p.layer == Layer::Copper(1))
        .map(|p| p.id)
        .collect();
    for p in pl {
        b.remove(p);
    }
    if plane {
        make_plane(&mut b, 1, "GND");
    }
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    assert_eq!(cache.planes().is_some_and(|p| p.layer(1).is_some()), plane);
    let opts = CheckOpts {
        parallel: false,
        plane_neck_width,
        ..CheckOpts::default()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let key = |f: &tr_geom::check::Finding| {
        (
            f.kind,
            f.layer,
            f.objs.clone(),
            (f.actual * 1e3).round() as i64,
        )
    };
    let mut r = Rng::new(11);
    let gnd = b.board().net_by_name("GND").unwrap().id;
    let mut plane_reliefs_seen = 0;
    let mut plane_necks_seen = 0;
    // a fresh plane neck check costs ~1–2 s per step: fewer steps then
    let steps = if plane_neck_width > 0 { 24 } else { 60 };
    for step in 0..steps {
        let vias: Vec<ViaId> = b.board().vias().iter().map(|v| v.id).collect();
        let v = vias[r.range(0, vias.len() as i64 - 1) as usize];
        match step % 4 {
            0 | 1 => {
                let d = if r.chance(0.5) { G } else { -G };
                let vm = b.via_mut(v).unwrap();
                vm.position = vm.position + Point::new(d, d / 2);
            }
            2 => {
                let vm = b.via_mut(v).unwrap();
                vm.net = if vm.net == Some(gnd) { None } else { Some(gnd) };
            }
            _ => {
                b.add_track(
                    Layer::Copper(1),
                    Point::new(r.range(0, 40 * MM), r.range(0, 40 * MM)),
                    Point::new(r.range(0, 40 * MM), r.range(0, 40 * MM)),
                    20 * MIL,
                    None,
                );
            }
        }
        let applied = cache.apply(&mut g, &mut b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        let mut got: Vec<_> = oc.findings().iter().map(key).collect();
        let mut want: Vec<_> = check_all(&g, b.board(), Some(&cache), &opts)
            .iter()
            .map(key)
            .collect();
        got.sort();
        want.sort();
        assert_eq!(got, want, "step {step}");
        plane_reliefs_seen += want
            .iter()
            .filter(|k| k.0 == tr_geom::check::FindingKind::StarvedThermal && k.2.len() == 1)
            .count();
        plane_necks_seen += want
            .iter()
            .filter(|k| {
                k.0 == tr_geom::check::FindingKind::Neck
                    && k.2.iter().all(|id| tr_geom::plane::is_plane_id(*id))
            })
            .count();
        // and the plane in g is the fresh plane
        if !plane {
            continue;
        }
        let fresh = PlaneCache::build(b.board(), PlaneOpts::default());
        let d = same_copper(
            &cache.planes().unwrap().layer(1).unwrap().copper(),
            &fresh.layer(1).unwrap().copper(),
        );
        assert!(d < 1e-9 * (MM * MM) as f64, "step {step}: plane xor {d}");
    }
    println!("starved plane relief findings over the edits: {plane_reliefs_seen}, plane necks {plane_necks_seen}");
    assert_eq!(
        plane_reliefs_seen > 0,
        plane,
        "plane relief findings occur with a plane only"
    );
    assert_eq!(
        plane_necks_seen > 0,
        plane && plane_neck_width > 0,
        "plane necks occur when checked"
    );
}

/// Plane neck check (run 18): two other-net vias whose anti-pads leave a
/// thin web of plane copper between them give one `Neck` finding on the
/// plane layer, located between them, with the waist's opening width
/// (anti-pad = hole radius + plane clearance);
/// one via alone gives none; width 0 = unchecked.
#[test]
fn plane_web_between_anti_pads_is_a_neck() {
    use tr_geom::check::{plane_neck_findings, FindingKind};
    let (mut b, _, sig) = small();
    let (c, pitch) = (Point::new(10 * MM, 10 * MM), 15 * MM / 10);
    b.add_via(c, 6 * MM / 10, 3 * MM / 10, Some(sig));
    let (g, pc) = from_model_planes(b.board(), PlaneOpts::default());
    assert!(
        plane_neck_findings(&g, &pc, 12 * MIL).is_empty(),
        "one via: no neck"
    );
    b.add_via(
        Point::new(c.x + pitch, c.y),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    let (g, pc) = from_model_planes(b.board(), PlaneOpts::default());
    assert!(plane_neck_findings(&g, &pc, 0).is_empty());
    let f = plane_neck_findings(&g, &pc, 12 * MIL);
    assert_eq!(f.len(), 1, "{f:?}");
    let f = &f[0];
    // the check's width is the opening's (inscribed disk) width: between two
    // round voids of radius R at half pitch a a disk of radius r covers the
    // waist centre from off-axis while a² + r² ≥ (R + r)², so the waist is
    // reported at (a² − R²) / R – here ≈ 195 µm, above the shortest chord
    // 2 (a − R) ≈ 184 µm (DESIGN.md §6g)
    let (a, rr) = (
        (pitch / 2) as f64,
        (3 * MM / 20 + DEFAULT_PLANE_CLEARANCE) as f64,
    );
    let chord = 2.0 * (a - rr);
    let web = (a * a - rr * rr) / rr;
    assert!(web > chord);
    assert_eq!(
        (f.kind, f.layer, f.required),
        (FindingKind::Neck, Some(1), 12 * MIL)
    );
    assert!(tr_geom::plane::is_plane_id(f.objs[0]) && pieces(&g, 1).contains(&f.objs[0]));
    assert!(
        (f.actual - web).abs() < 6.0 * UM as f64,
        "web {} vs {web}",
        f.actual
    );
    // the marker lies in the web (its deepest residual point; may be on the web's edge)
    let half = (a - rr) as Coord + 2 * UM;
    assert!(
        (f.at.x - (c.x + pitch / 2)).abs() <= half && (f.at.y - c.y).abs() < 100 * UM,
        "{:?}",
        f.at
    );
    // a width below the web: nothing
    assert!(plane_neck_findings(&g, &pc, (web as Coord) - 10 * UM).is_empty());
}

/// Live plane necks on the budget board with an L1 GND plane: per moved via
/// `PourCache::apply` + `OnlineCheck::update` with plane necks at 8 mil
/// (block-wise update), median < 50 ms; fresh plane neck state for reference.
#[test]
fn timing_budget_plane_neck_online_per_edit() {
    use tr_geom::check::{plane_neck_state, CheckOpts, OnlineCheck};
    use tr_geom::model::{ModelClearance, PourCache};
    let (mut b, _) = budget_plane_board();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    let w = 8 * MIL;
    let t0 = Instant::now();
    let st = plane_neck_state(cache.planes().unwrap(), 1, w).unwrap();
    let fresh = t0.elapsed();
    let opts = CheckOpts {
        plane_neck_width: w,
        ..CheckOpts::none()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let vias: Vec<ViaId> = b.board().vias().iter().map(|v| v.id).collect();
    let mut times = Vec::new();
    for i in 0..20 {
        let id = vias[(i * 7919 + 13) % vias.len()];
        {
            let v = b.via_mut(id).unwrap();
            v.position = v.position + Point::new(450 * UM, -300 * UM);
        }
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        times.push(t.elapsed());
    }
    // live = fresh after the edits
    let again = plane_neck_state(cache.planes().unwrap(), 1, w).unwrap();
    let live = tr_geom::check::check_all(&g, b.board(), Some(&cache), &opts);
    assert_eq!(oc.findings(), live);
    times.sort();
    let m = times[times.len() / 2];
    println!(
        "BUDGET plane necks at 8 mil: fresh {:.0} ms ({} sites, thinnest {} um; after edits {} sites); per moved via apply + update median {:.2} ms worst {:.2} ms",
        fresh.as_secs_f64() * 1e3,
        st.blocks.sites.len(),
        st.blocks.sites.iter().map(|s| s.thickness).min().unwrap_or(0) / UM,
        again.blocks.sites.len(),
        m.as_secs_f64() * 1e3,
        times.last().unwrap().as_secs_f64() * 1e3
    );
    assert!(m < perf::budget(Duration::from_millis(50)), "{m:?}");
}

/// Plane copper is checked against the anti-pad gap (`PlaneClearance`), not
/// the ordinary clearance rule: a 30 mil clearance rule with the default
/// 20 mil plane clearance gives no plane findings; the rule look-up answers
/// the plane gap for the other object's net.
#[test]
fn plane_pairs_use_the_plane_clearance() {
    use tr_geom::check::{check_all, CheckOpts};
    use tr_geom::drc::ClearanceRule;
    use tr_geom::model::ModelClearance;
    let (mut b, gnd, sig) = small();
    let v = b.add_via(
        Point::new(10 * MM, 10 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    b.add_via(
        Point::new(5 * MM, 5 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    rule(&mut b, "C", RuleKind::Clearance { gap: 30 * MIL });
    b.add_rule(
        "PC-SIG",
        0,
        Scope::Net("SIG".into()),
        Scope::All,
        RuleKind::PlaneClearance { gap: 12 * MIL },
    );
    let g = from_model(b.board());
    let mc = ModelClearance::new(b.board());
    let p = g.get(pieces(&g, 1)[0]).unwrap();
    let via = g.get(v.0).unwrap();
    assert_eq!(mc.required(p, via, 1), Some(12 * MIL));
    assert_eq!(mc.required(via, p, 1), Some(12 * MIL));
    let d = plane_gap(&g, 1, v.0);
    assert!(d >= (12 * MIL) as f64 - 1.0 && d < (13 * MIL) as f64, "{d}");
    let f = check_all(
        &g,
        b.board(),
        None,
        &CheckOpts {
            parallel: false,
            ..CheckOpts::default()
        },
    );
    assert!(
        f.iter()
            .all(|f| !f.objs.iter().any(|id| tr_geom::plane::is_plane_id(*id))),
        "{f:?}"
    );
    assert!(mc.max_rule() >= 20 * MIL);
}

/// Output form: seamless shapes, one per connected piece, same area as the
/// tile form.
#[test]
fn plane_shapes_for_outputs_are_seamless() {
    let (mut b, gnd, sig) = small();
    for i in 0..6 {
        b.add_via(
            Point::new((3 + 3 * i) * MM, 7 * MM),
            6 * MM / 10,
            3 * MM / 10,
            Some(if i % 2 == 0 { gnd } else { sig }),
        );
    }
    b.add_track(
        Layer::Copper(1),
        Point::new(-MM, 12 * MM),
        Point::new(21 * MM, 12 * MM),
        20 * MIL,
        None,
    );
    let opts = PlaneOpts {
        tile: 4 * MM,
        ..PlaneOpts::default()
    };
    let pc = PlaneCache::build(b.board(), opts);
    let l = pc.layer(1).unwrap();
    let m = l.merged();
    assert_eq!(m.len(), l.pieces(), "one seamless shape per piece");
    assert_eq!(l.pieces(), 2);
    assert!((area(&m) - area(&l.copper())).abs() < 1e-6 * (MM * MM) as f64);
    let out = tr_geom::plane::plane_shapes(b.board());
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].0, out[0].1), (1, Some(gnd)));
    assert_eq!(out[0].2.len(), 2);
}

/// Seam-matched pieces == pieces of the unioned copper, on random planes cut
/// by random split lines and drills, with small tiles (many seams).
#[test]
fn seam_pieces_match_the_union() {
    let mut r = Rng::new(99);
    for case in 0..25 {
        let (mut b, gnd, sig) = small();
        for _ in 0..r.range(5, 30) {
            let p = Point::new(r.range(0, 20 * MM), r.range(0, 20 * MM));
            b.add_via(
                p,
                6 * MM / 10,
                r.range(2, 8) * MM / 10,
                if r.chance(0.5) { Some(gnd) } else { Some(sig) },
            );
        }
        for _ in 0..r.range(1, 6) {
            let a = Point::new(r.range(-MM, 21 * MM), r.range(-MM, 21 * MM));
            let c = Point::new(r.range(-MM, 21 * MM), r.range(-MM, 21 * MM));
            b.add_track(Layer::Copper(1), a, c, r.range(5, 40) * MIL, None);
        }
        let tile = r.range(12, 50) * MM / 10;
        let pc = PlaneCache::build(
            b.board(),
            PlaneOpts {
                tile,
                ..PlaneOpts::default()
            },
        );
        let l = pc.layer(1).unwrap();
        assert_eq!(l.pieces(), l.merged().len(), "case {case}, tile {tile}");
    }
}

/// Unused-land resolution keeps the plane layer land-free (only the barrel).
#[test]
fn unused_land_resolution_keeps_plane_layers_bare() {
    let (mut b, _, sig) = small();
    let p = b.add_th_pad(
        None,
        "1",
        Point::new(5 * MM, 5 * MM),
        PadShape::round(16 * MM / 10),
        Hole::round(8 * MM / 10, true),
        Some(sig),
    );
    if let Some(PadStack::Through {
        remove_unused_inner,
        ..
    }) = b.pad_mut(p).map(|p| &mut p.stack)
    {
        *remove_unused_inner = true;
    }
    let w = |g: &GeomBoard, l: u8| {
        let bb = g.get(p.0).unwrap().part_on(l).unwrap().core.bbox();
        bb.max.x - bb.min.x
    };
    for g in [
        from_model(b.board()),
        tr_geom::unused::from_model_resolved(b.board()),
    ] {
        assert_eq!(w(&g, 1), 8 * MM / 10, "plane layer: barrel only");
        assert_eq!(w(&g, 0), 16 * MM / 10);
    }
    let mut g = from_model(b.board());
    tr_geom::unused::refresh_unused(&mut g, b.board(), None);
    assert_eq!(w(&g, 1), 8 * MM / 10);
    assert_eq!(w(&g, 2), 8 * MM / 10, "unused inner signal land removed");
}

/// Relief spokes cut by a neighbouring anti-pad are reported (3 of 4).
#[test]
fn starved_plane_relief_is_reported() {
    let (mut b, gnd, sig) = small();
    let c = Point::new(10 * MM, 10 * MM);
    let v = b.add_via(c, 6 * MM / 10, 3 * MM / 10, Some(gnd));
    let free = b.add_via(
        Point::new(4 * MM, 4 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    b.add_via(
        // on the 45° spoke, 1.3 mm away
        Point::new(c.x + 92 * MM / 100, c.y + 92 * MM / 100),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    let pc = PlaneCache::build(b.board(), PlaneOpts::default());
    let rep = pc.relief_report();
    assert_eq!(rep.len(), 2, "{rep:?}");
    let get = |id: ViaId| *rep.iter().find(|r| r.id == id.0).unwrap();
    assert_eq!((get(free).expected, get(free).connected), (4, 4));
    assert_eq!((get(v).expected, get(v).connected), (4, 3));
    assert!(get(v).starved() && !get(free).starved());
}

/// Live report on the budget board with an L1 GND plane: per moved via
/// `PourCache::apply` (sync + plane update) + `OnlineCheck::update` (incl.
/// plane relief verdicts), median < 50 ms.
#[test]
fn timing_budget_plane_online_check_per_edit() {
    use tr_geom::check::{CheckOpts, OnlineCheck};
    use tr_geom::model::{ModelClearance, PourCache};
    let (mut b, _) = budget_plane_board();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    let t0 = Instant::now();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &CheckOpts::default());
    let full = t0.elapsed();
    let reliefs = cache.planes().unwrap().relief_report();
    let vias: Vec<ViaId> = b.board().vias().iter().map(|v| v.id).collect();
    let mut times = Vec::new();
    for i in 0..20 {
        let id = vias[(i * 7919 + 13) % vias.len()];
        {
            let v = b.via_mut(id).unwrap();
            v.position = v.position + Point::new(450 * UM, -300 * UM);
        }
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        times.push(t.elapsed());
    }
    times.sort();
    let m = times[times.len() / 2];
    println!(
        "BUDGET plane online check: full {:.1} ms ({} findings, {} plane reliefs, {} starved); per moved via apply + update median {:.2} ms worst {:.2} ms",
        full.as_secs_f64() * 1e3,
        oc.len(),
        reliefs.len(),
        reliefs.iter().filter(|r| r.starved()).count(),
        m.as_secs_f64() * 1e3,
        times.last().unwrap().as_secs_f64() * 1e3
    );
    assert!(m < perf::budget(Duration::from_millis(50)), "{m:?}");
}

/// An outer layer marked as a plane stays a signal layer (no plane copper,
/// SMD lands kept).
#[test]
fn outer_plane_marking_is_ignored() {
    let (mut b, gnd, _) = small();
    make_plane(&mut b, 0, "GND");
    let p = b.add_smd_pad(
        None,
        "1",
        Point::new(5 * MM, 5 * MM),
        Layer::Copper(0),
        PadShape::rect(MM, MM),
        Some(gnd),
    );
    let g = from_model(b.board());
    assert!(pieces(&g, 0).is_empty());
    assert!(g.get(p.0).is_some_and(|o| o.part_on(0).is_some()));
    assert_eq!(tr_geom::plane::plane_mask(b.board()), 0b10);
}

/// Random planes: every other-net / unnetted drill keeps at least the plane
/// clearance; a same-net relief drill with all spokes touches the plane, one
/// without any spoke does not touch the big plane piece; direct boards have
/// no reliefs.
#[test]
fn plane_rules_hold_on_random_boards() {
    let mut r = Rng::new(2024);
    for case in 0..12 {
        let (mut b, gnd, sig) = small();
        if case % 3 == 1 {
            rule(
                &mut b,
                "D",
                RuleKind::PlaneConnect {
                    style: ConnectStyle::Direct,
                },
            );
        }
        if case % 3 == 2 {
            rule(
                &mut b,
                "PC",
                RuleKind::PlaneClearance {
                    gap: r.range(5, 30) * MIL,
                },
            );
        }
        let mut vias = Vec::new();
        let mut holes: Vec<(Point, Coord)> = Vec::new();
        for _ in 0..r.range(10, 40) {
            let p = Point::new(r.range(MM, 19 * MM), r.range(MM, 19 * MM));
            let net = match r.range(0, 2) {
                0 => Some(gnd),
                1 => Some(sig),
                _ => None,
            };
            let hole = r.range(2, 6) * MM / 10;
            vias.push((b.add_via(p, 6 * MM / 10, hole, net), net));
            holes.push((p, hole));
        }
        let g = from_model(b.board());
        let pc = PlaneCache::build(b.board(), PlaneOpts::default());
        let reliefs = pc.relief_report();
        for (i, (v, net)) in vias.into_iter().enumerate() {
            // the relief ring of a close neighbour can run right through this drill (default relief: 20 mil
            // expansion, 10 mil air gap); how the rings combine then is not measured
            let ring_across = holes.iter().enumerate().any(|(k, (p, hole))| {
                let d = ((p.x - holes[i].0.x) as f64).hypot((p.y - holes[i].0.y) as f64);
                k != i && d < (hole / 2 + holes[i].1 / 2 + 30 * MIL) as f64
            });
            let gap = plane_gap(&g, 1, v.0);
            if net != Some(gnd) {
                let want = tr_geom::plane::plane_clearance(b.board(), net, 1) as f64;
                assert!(
                    gap >= want - 1.0,
                    "case {case}: via {} gap {gap} < {want}",
                    v.0
                );
            } else if case % 3 == 1 {
                assert!(reliefs.is_empty(), "direct connect makes no reliefs");
            } else if let Some(rl) = reliefs.iter().find(|x| x.id == v.0) {
                if !rl.starved() && !ring_across {
                    assert!(
                        touches_plane(&g, 1, v.0),
                        "case {case}: full relief of via {} not connected",
                        v.0
                    );
                }
                if rl.connected == 0 {
                    // no spoke: the island is cut off (or swallowed)
                    assert!(
                        !pieces(&g, 1).into_iter().any(|p| touch_on(&g, 1, v.0, p)
                            && g.get(p).unwrap().bbox().max.x - g.get(p).unwrap().bbox().min.x
                                > 5 * MM),
                        "case {case}: via {} without spokes touches the main plane",
                        v.0
                    );
                }
            }
        }
    }
}

/// Run 14: the plane keeps the larger of pull-back and the plane net's
/// `BoardOutlineClearance` rule from the outline and from circular cut-outs
/// (flattened contours), so the board-edge check never reports plane copper.
#[test]
fn plane_keeps_the_edge_rule_when_it_exceeds_the_pull_back() {
    use tr_geom::model::check_board_edge;
    use tr_geom::plane::plane_edge_distance;
    for (gap, cut) in [
        (10 * MIL, false),
        (20 * MIL, false),
        (35 * MIL, false),
        (35 * MIL, true),
        (20 * MIL, true),
    ] {
        let (mut b, _, _) = small();
        if cut {
            b.add_cutout(Contour::circle(
                Point::new(10 * MM, 10 * MM),
                2 * MM + 123 * UM,
            ));
        }
        rule(&mut b, "edge", RuleKind::BoardOutlineClearance { gap });
        let g = from_model(b.board());
        let found: Vec<_> = check_board_edge(&g, b.board())
            .into_iter()
            .filter(|v| tr_geom::plane::is_plane_id(v.a))
            .collect();
        assert!(found.is_empty(), "gap {gap} cut {cut}: {found:?}");
        let d = plane_edge_distance(b.board(), 1, PlaneOpts::default().tol);
        assert!(
            d >= gap.max(20 * MIL),
            "edge distance {d} < max(rule {gap}, pull-back)"
        );
        if gap < 20 * MIL {
            assert_eq!(d, 20 * MIL, "a smaller rule keeps the reference pull-back");
        }
        // plane copper really is that far from the outline: area check
        let w = 20.0 - 2.0 * d as f64 / MM as f64;
        if !cut {
            let a = mm2(plane_area(b.board()));
            assert!((a - w * w).abs() < 1e-3, "gap {gap}: area {a} vs {}", w * w);
        }
    }
}

/// Copper of a plane piece object as boolean shapes.
fn piece_shapes(g: &GeomBoard, id: u64) -> Shapes {
    let Some(o) = g.get(id) else {
        return Vec::new();
    };
    let mut out: Shapes = Vec::new();
    for p in &o.parts {
        if let tr_geom::shape::Shape::Polygon(poly) = &p.shape {
            let mut rings = vec![poly
                .outer
                .iter()
                .map(|q| boolean::ip(*q))
                .collect::<Vec<_>>()];
            rings.extend(
                poly.holes
                    .iter()
                    .map(|h| h.iter().map(|q| boolean::ip(*q)).collect::<Vec<_>>()),
            );
            out.push(rings);
        }
    }
    boolean::union_all(std::iter::once(&out))
}

/// Run 19: the boxes of a plane piece changed in place
/// (`PlaneChanges::regions`, now its own copper diff) cover where its copper
/// changed (old XOR new minus the boxes = nothing), and a piece in neither
/// `regions` nor `replaced` kept its copper exactly – on random via moves,
/// re-nets and removals over 4 small plane boards.
#[test]
fn plane_piece_regions_cover_their_copper_change() {
    use tr_geom::model::{ModelClearance, PourCache};
    use tr_geom::routed::{generate_routed, RoutedSpec, G};
    let mut regions_seen = 0;
    for seed in 0..4u64 {
        let spec = RoutedSpec {
            size: 30 * MM,
            pads: 150,
            seed: 20 + seed,
            ..RoutedSpec::budget()
        };
        let (s, _) = generate_routed(&spec);
        let mut b = BoardBuilder::from_board(s.board);
        let pl: Vec<PolygonId> = b
            .board()
            .polygons()
            .iter()
            .filter(|p| p.layer == Layer::Copper(1))
            .map(|p| p.id)
            .collect();
        for p in pl {
            b.remove(p);
        }
        make_plane(&mut b, 1, "GND");
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(4 * MM);
        cache.pour_all(&mut g, &mut b, &rule);
        b.take_changes();
        let gnd = b.board().net_by_name("GND").unwrap().id;
        let mut r = Rng::new(seed + 3);
        for step in 0..30 {
            let before: std::collections::BTreeMap<u64, Shapes> = g
                .plane_objs()
                .map(|o| o.id)
                .collect::<Vec<_>>()
                .into_iter()
                .map(|id| (id, piece_shapes(&g, id)))
                .collect();
            let vias: Vec<ViaId> = b.board().vias().iter().map(|v| v.id).collect();
            let v = vias[r.range(0, vias.len() as i64 - 1) as usize];
            match step % 5 {
                0..=2 => {
                    let d = r.range(-4, 4) * G;
                    let vm = b.via_mut(v).unwrap();
                    vm.position = vm.position + Point::new(d, r.range(-4, 4) * G);
                }
                3 => {
                    let vm = b.via_mut(v).unwrap();
                    vm.net = if vm.net == Some(gnd) { None } else { Some(gnd) };
                }
                _ => {
                    b.remove(v);
                }
            }
            cache.apply(&mut g, &mut b, &rule);
            let pc = cache.plane_changes();
            for (id, old) in &before {
                if pc.replaced.contains(id) {
                    continue;
                }
                let new = piece_shapes(&g, *id);
                let x = boolean::xor(old, &new);
                match pc.regions.iter().find(|(p, _)| p == id) {
                    None => assert!(area(&x) < 1.0, "seed {seed} step {step}: piece {id} changed outside regions/replaced (xor area {})", area(&x)),
                    Some((_, boxes)) => {
                        regions_seen += 1;
                        let rects: Shapes = boxes
                            .iter()
                            .map(|bb| vec![vec![boolean::ip(bb.min), boolean::ip(tr_geom::shape::Pt::new(bb.max.x, bb.min.y)), boolean::ip(bb.max), boolean::ip(tr_geom::shape::Pt::new(bb.min.x, bb.max.y))]])
                            .collect();
                        let outside = boolean::difference(&x, &boolean::union_all(std::iter::once(&rects)));
                        assert!(area(&outside) < 1.0, "seed {seed} step {step}: piece {id} copper changed outside its boxes (area {})", area(&outside));
                    }
                }
            }
        }
    }
    assert!(regions_seen > 20, "{regions_seen}");
}

/// `merge_overlapping`: chains of overlapping boxes become one union box,
/// separate boxes stay, output sorted.
#[test]
fn merge_overlapping_boxes() {
    use tr_geom::plane::merge_overlapping;
    use tr_geom::shape::{BBox, Pt};
    let bb = |a: i64, b: i64, c: i64, d: i64| BBox {
        min: Pt::new(a, b),
        max: Pt::new(c, d),
    };
    let v = vec![
        bb(50, 50, 60, 60),
        bb(0, 0, 10, 10),
        bb(20, 0, 30, 10),
        bb(9, 5, 21, 6),
    ];
    assert_eq!(
        merge_overlapping(v),
        vec![bb(0, 0, 30, 10), bb(50, 50, 60, 60)]
    );
    assert!(merge_overlapping(Vec::new()).is_empty());
}

/// `rings_near`: holes away from the box are dropped, the copper inside the
/// box is unchanged, and a shape whose outer ring misses the box is `None`.
#[test]
fn rings_near_keeps_copper_inside_box() {
    use tr_geom::shape::{BBox, Pt};
    let sq = |x0: i64, y0: i64, x1: i64, y1: i64, ccw: bool| {
        let mut r = vec![
            Pt::new(x0, y0),
            Pt::new(x1, y0),
            Pt::new(x1, y1),
            Pt::new(x0, y1),
        ];
        if !ccw {
            r.reverse();
        }
        r.into_iter().map(boolean::ip).collect::<Vec<_>>()
    };
    let shape = vec![
        sq(0, 0, 10 * MM, 10 * MM, true),
        sq(MM, MM, 2 * MM, 2 * MM, false),
        sq(7 * MM, 7 * MM, 8 * MM, 8 * MM, false),
    ];
    let bb = BBox {
        min: Pt::new(0, 0),
        max: Pt::new(3 * MM, 3 * MM),
    };
    let near = boolean::rings_near(&shape, &bb).unwrap();
    assert_eq!(near.len(), 2);
    let rect: Shapes = vec![vec![sq(0, 0, 3 * MM, 3 * MM, true)]];
    let a = area(&boolean::intersection(&vec![shape.clone()], &rect));
    let b = area(&boolean::intersection(&vec![near], &rect));
    assert!((a - b).abs() < 1.0, "{a} {b}");
    assert!(boolean::rings_near(
        &shape,
        &BBox {
            min: Pt::new(20 * MM, 0),
            max: Pt::new(21 * MM, MM)
        }
    )
    .is_none());
}

/// Q-438: the simple form of a plane connect rule stores `RELIEFEXPANSION` without a prefix; the reader took 20 mil
/// for it whatever the file said. The relief ring starts at the hole edge + expansion and is one air gap wide.
#[test]
fn relief_ring_follows_the_expansion_of_a_rule_in_simple_form() {
    let ring_of = |keys: &str| -> f64 {
        let (mut b, gnd, _) = small();
        let full = mm2(plane_area(b.board()));
        b.add_via(Point::new(10 * MM, 10 * MM), MM, MM / 2, Some(gnd));
        let text = format!("RULEKIND=PlaneConnect|NAME=pc|PRIORITY=1|{keys}");
        let record = text.split('|').map(|e| {
            let (k, v) = e.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        });
        b.add_rule_record(None, record.collect());
        full - mm2(plane_area(b.board()))
    };
    // the area cut out of the plane, by hand: a ring one gap wide less four spokes
    let by_hand = |expansion: Coord| {
        let inner = (MM / 4 + expansion) as f64;
        let outer = inner + (12 * MIL) as f64;
        let ring = std::f64::consts::PI * (outer * outer - inner * inner);
        mm2(ring - 4.0 * (10 * MIL) as f64 * (outer - inner))
    };
    let style = "STYLEKEY=Relief|RELIEFENTRIES=4|RELIEFCONDUCTORWIDTH=10mil|RELIEFAIRGAP=12mil";
    let style = style.replace("STYLEKEY", "PLANECONNECTSTYLE");
    for (keys, expansion) in [
        ("RELIEFEXPANSION=15mil", 15),
        ("RELIEFEXPANSION=30mil", 30),
        ("RELIEFEXPANSION=30mil|VIA.RELIEFEXPANSION=15mil", 15),
        ("PAD.RELIEFEXPANSION=30mil", 20), // nothing stored for vias: the default
    ] {
        let (got, want) = (
            ring_of(&format!("{style}|{keys}")),
            by_hand(expansion * MIL),
        );
        assert!((got - want).abs() < 0.03 * want, "{keys}: {got} vs {want}");
    }
}
