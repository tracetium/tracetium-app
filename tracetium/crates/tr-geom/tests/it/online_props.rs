//! Property test of the live DRC report (`check::OnlineCheck`) on random
//! awkward boards: every copper object kind (SMD pads of every land shape,
//! rotated; through-hole pads with round / square / slotted holes; vias
//! through and blind; tracks, arcs, fills, copper regions), overlapping pours
//! of several nets and priorities (solid / hatched, same-net-over on / off,
//! dead copper on / off), an optional negative plane, net classes and
//! net / class-scoped clearance rules, hole-to-hole, annular-ring and edge
//! rules, cut-outs.
//!
//! Random edits of every kind (move, rotate, re-net, resize, remove and add
//! objects, pour outline / net / priority edits, rule add / remove / change,
//! class membership, cut-outs) run through `PourCache::apply` and
//! `OnlineCheck::update` (or `rebuild` when `Applied::needs_rebuild`). After
//! every edit:
//! * the online report = `check_all` on the same geometry (exactly);
//! * the delta-patched report = the online report;
//! * no clearance finding involves pour copper (pours keep clear of
//!   everything, the zone override included);
//! * every few edits: = a completely fresh pipeline (`from_model`, fresh
//!   `PourCache::pour_all`, `check_all`) – same findings, distances within
//!   a few nm (pour fills may differ by nm, see run 12).

use std::collections::{BTreeMap, BTreeSet};
use tr_geom::check::{check_all, CheckOpts, Finding, FindingKind, OnlineCheck};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::plane::is_plane_id;
use tr_geom::shape::{MM, NM};
use tr_geom::synth::Rng;
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;
const S: Coord = 40 * MM;

fn pt(r: &mut Rng) -> Point {
    Point::new(r.range(-MM, S + MM), r.range(-MM, S + MM))
}

fn land(r: &mut Rng, base: Coord) -> PadShape {
    let kind = match r.range(0, 4) {
        0 => PadShapeKind::Round,
        1 => PadShapeKind::Rect,
        2 => PadShapeKind::Octagon,
        _ => PadShapeKind::RoundedRect {
            radius_pct: r.range(10, 50) as u8,
        },
    };
    let (x, y) = (
        base + r.range(0, 10) * MM / 10,
        base + r.range(0, 5) * MM / 10,
    );
    PadShape::Simple {
        kind,
        size_x: x,
        size_y: y,
        offset: Point::ORIGIN,
    }
}

fn conn(r: &mut Rng) -> ConnectStyle {
    match r.range(0, 3) {
        0 => ConnectStyle::Direct,
        1 => ConnectStyle::NoConnect,
        _ => ConnectStyle::Relief {
            conductor_width: r.range(6, 15) * MIL,
            entries: [2, 4][r.range(0, 1) as usize],
            air_gap: r.range(6, 15) * MIL,
        },
    }
}

fn zone(r: &mut Rng) -> Contour {
    let (x, y) = (r.range(-2, 25) * MM, r.range(-2, 25) * MM);
    let (w, h) = (r.range(8, 30) * MM, r.range(8, 30) * MM);
    if r.chance(0.5) {
        Contour::rect(Rect::new(Point::new(x, y), Point::new(x + w, y + h)))
    } else {
        // L shape
        let (cx, cy) = (x + w / 2, y + h / 2);
        Contour::from_points([
            Point::new(x, y),
            Point::new(x + w, y),
            Point::new(x + w, cy),
            Point::new(cx, cy),
            Point::new(cx, y + h),
            Point::new(x, y + h),
        ])
    }
}

fn settings(r: &mut Rng) -> PourSettings {
    PourSettings {
        fill: if r.chance(0.2) {
            PourFill::Hatched {
                track_width: r.range(8, 20) * MIL,
                grid: r.range(30, 60) * MIL,
                hatch_45: r.chance(0.5),
                lines: Default::default(),
            }
        } else {
            PourFill::Solid
        },
        priority: r.range(0, 3) as u32,
        pour_over_same_net: r.chance(0.5),
        remove_dead_copper: r.chance(0.7),
        connect: if r.chance(0.3) { Some(conn(r)) } else { None },
        clearance: if r.chance(0.2) {
            Some(r.range(8, 25) * MIL)
        } else {
            None
        },
        min_neck: if r.chance(0.25) {
            r.range(4, 12) * MIL
        } else {
            0
        },
        ..PourSettings::default()
    }
}

fn add_random_object(b: &mut BoardBuilder, r: &mut Rng, nets: &[Option<NetId>]) -> ObjectId {
    let net = nets[r.range(0, nets.len() as i64 - 1) as usize];
    let l = Layer::Copper(r.range(0, 3) as u8);
    let p = pt(r);
    match r.range(0, 7) {
        0 | 1 => {
            let q = if r.chance(0.6) {
                // orthogonal / diagonal routing
                let d = r.range(1, 10) * MM;
                match r.range(0, 3) {
                    0 => Point::new(p.x + d, p.y),
                    1 => Point::new(p.x, p.y + d),
                    2 => Point::new(p.x + d, p.y + d),
                    _ => Point::new(p.x + d, p.y - d),
                }
            } else {
                pt(r)
            };
            b.add_track(l, p, q, r.range(5, 30) * MIL, net).into()
        }
        2 => {
            let st = r.range(0, 359) as f64;
            let (rad, sw, w) = (
                r.range(1, 8) * MM,
                r.range(20, 330) as f64,
                r.range(5, 25) * MIL,
            );
            b.add_arc(l, p, rad, st, st + sw, w, net).into()
        }
        3 => {
            let side = if r.chance(0.5) {
                Layer::Copper(0)
            } else {
                Layer::Copper(3)
            };
            let base = r.range(3, 15) * MM / 10;
            let shp = land(r, base);
            let id = b.add_smd_pad(None, "1", p, side, shp, net);
            b.pad_mut(id).unwrap().rotation = r.range(0, 359) as f64;
            id.into()
        }
        4 => {
            let d = r.range(4, 12) * MM / 10;
            let mut h = Hole::round(d, r.chance(0.9));
            if r.chance(0.3) {
                h.kind = if r.chance(0.5) {
                    HoleKind::Square
                } else {
                    HoleKind::Slot {
                        length: d + r.range(2, 15) * MM / 10,
                        rotation: r.range(0, 179) as f64,
                    }
                };
            }
            let l2 = d + r.range(2, 8) * MM / 10;
            let shp = land(r, l2);
            let id = b.add_th_pad(None, "1", p, shp, h, net);
            b.pad_mut(id).unwrap().rotation = r.range(0, 359) as f64;
            id.into()
        }
        5 => {
            let hole = r.range(2, 5) * MM / 10;
            let dia = hole + r.range(1, 4) * MM / 10;
            if r.chance(0.2) {
                b.add_via_span(p, dia, hole, 0, r.range(1, 2) as u8, net)
                    .into()
            } else {
                b.add_via(p, dia, hole, net).into()
            }
        }
        6 => {
            let q = Point::new(
                p.x + r.range(5, 40) * MM / 10,
                p.y + r.range(5, 40) * MM / 10,
            );
            b.add_fill(l, p, q, r.range(0, 89) as f64, net).into()
        }
        _ => {
            let k = r.range(3, 6) as usize;
            let pts: Vec<Point> = (0..k)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / k as f64;
                    let rr = r.range(5, 30) * MM / 10;
                    Point::new(
                        p.x + (rr as f64 * t.cos()) as Coord,
                        p.y + (rr as f64 * t.sin()) as Coord,
                    )
                })
                .collect();
            b.add_region(
                l,
                tr_model::Shape::new(Contour::from_points(pts)),
                RegionKind::Copper,
                net,
            )
            .into()
        }
    }
}

fn random_board(r: &mut Rng, plane: bool) -> BoardBuilder {
    let mut b = Board::builder(4, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(S, S)));
    if r.chance(0.4) {
        let c = Point::new(r.range(5, 35) * MM, r.range(5, 35) * MM);
        b.add_cutout(Contour::circle(c, r.range(10, 40) * MM / 10));
    }
    let names = ["GND", "VCC", "A", "B", "C", "D"];
    let ids: Vec<NetId> = names.iter().map(|n| b.net(n)).collect();
    b.add_net_class("SIGS", vec![ids[2], ids[3]]);
    if plane {
        let mut st = b.board().stackup().clone();
        for e in st.entries.iter_mut() {
            if let StackEntry::Copper {
                index: 2,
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
    }
    b.add_rule(
        "C",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance {
            gap: r.range(6, 12) * MIL,
        },
    );
    if r.chance(0.6) {
        b.add_rule(
            "C-SIGS",
            0,
            Scope::NetClass("SIGS".into()),
            Scope::All,
            RuleKind::Clearance {
                gap: r.range(10, 25) * MIL,
            },
        );
    }
    if r.chance(0.4) {
        b.add_rule(
            "C-VCC",
            0,
            Scope::Net("VCC".into()),
            Scope::Net("GND".into()),
            RuleKind::Clearance {
                gap: r.range(15, 30) * MIL,
            },
        );
    }
    if r.chance(0.5) {
        b.add_rule(
            "PC",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PolygonConnect { style: conn(r) },
        );
    }
    if r.chance(0.4) {
        b.add_rule(
            "h2h",
            1,
            Scope::All,
            Scope::All,
            RuleKind::HoleToHoleClearance {
                gap: r.range(5, 20) * MIL,
            },
        );
    }
    if r.chance(0.4) {
        b.add_rule(
            "ring",
            1,
            Scope::All,
            Scope::All,
            RuleKind::MinAnnularRing {
                ring: r.range(2, 8) * MIL,
            },
        );
    }
    if r.chance(0.5) {
        // the reference's own files scope it `IsElectrical or IsPoly` (run 15)
        let scope = if r.chance(0.5) {
            Scope::Query("IsElectrical or IsPoly".into())
        } else {
            Scope::All
        };
        b.add_rule(
            "edge",
            1,
            scope,
            Scope::All,
            RuleKind::BoardOutlineClearance {
                gap: r.range(5, 40) * MIL,
            },
        );
    }
    // width rules from a side stream (keeps the documented seeds' boards)
    let mut w = Rng::new(r.clone().next_u64() ^ 0x5717);
    if w.chance(0.5) {
        let scope = if w.chance(0.3) {
            Scope::Query("IsArc".into())
        } else {
            Scope::All
        };
        let max = if w.chance(0.5) {
            w.range(20, 28) * MIL
        } else {
            0
        };
        b.add_rule(
            "W",
            1,
            scope,
            Scope::All,
            RuleKind::Width {
                width: Range3 {
                    min: w.range(6, 12) * MIL,
                    preferred: 10 * MIL,
                    max,
                },
            },
        );
    }
    let mut nets: Vec<Option<NetId>> = ids.iter().map(|n| Some(*n)).collect();
    nets.push(None);
    for _ in 0..r.range(40, 120) {
        add_random_object(&mut b, r, &nets);
    }
    for i in 0..r.range(1, 4) {
        let l = Layer::Copper([0, 1, 3][r.range(0, 2) as usize]);
        let net = Some(ids[r.range(0, 2) as usize]);
        let z = zone(r);
        let s = settings(r);
        b.add_polygon(&format!("P{i}"), l, z, net, s);
    }
    b.take_changes();
    b
}

/// One random edit; returns its name.
fn edit(b: &mut BoardBuilder, r: &mut Rng, nets: &[Option<NetId>]) -> &'static str {
    let pick = |r: &mut Rng, n: usize| r.range(0, n as i64 - 1) as usize;
    let copper: Vec<ObjectId> = {
        let bd = b.board();
        let mut v: Vec<ObjectId> = Vec::new();
        v.extend(bd.tracks().iter().map(|x| ObjectId::from(x.id)));
        v.extend(bd.arcs().iter().map(|x| ObjectId::from(x.id)));
        v.extend(bd.pads().iter().map(|x| ObjectId::from(x.id)));
        v.extend(bd.vias().iter().map(|x| ObjectId::from(x.id)));
        v.extend(bd.fills().iter().map(|x| ObjectId::from(x.id)));
        v.extend(bd.regions().iter().map(|x| ObjectId::from(x.id)));
        v
    };
    let polys: Vec<PolygonId> = b.board().polygons().iter().map(|p| p.id).collect();
    let net = nets[pick(r, nets.len())];
    match r.range(0, 15) {
        0..=3 if !copper.is_empty() => {
            let id = copper[pick(r, copper.len())];
            let d = Point::new(r.range(-30, 30) * MM / 10, r.range(-30, 30) * MM / 10);
            b.translate(id, d);
            "move"
        }
        4 if !copper.is_empty() => {
            let id = copper[pick(r, copper.len())];
            match b.board().kind_of(id) {
                Some(ObjKind::Track) => b.track_mut(TrackId(id.0)).unwrap().net = net,
                Some(ObjKind::Arc) => b.arc_mut(ArcId(id.0)).unwrap().net = net,
                Some(ObjKind::Pad) => b.pad_mut(PadId(id.0)).unwrap().net = net,
                Some(ObjKind::Via) => b.via_mut(ViaId(id.0)).unwrap().net = net,
                Some(ObjKind::Fill) => b.fill_mut(FillId(id.0)).unwrap().net = net,
                Some(ObjKind::Region) => b.region_mut(RegionId(id.0)).unwrap().net = net,
                _ => {}
            }
            "re-net"
        }
        5 if !copper.is_empty() => {
            let id = copper[pick(r, copper.len())];
            match b.board().kind_of(id) {
                Some(ObjKind::Track) => {
                    b.track_mut(TrackId(id.0)).unwrap().width = r.range(5, 40) * MIL
                }
                Some(ObjKind::Arc) => b.arc_mut(ArcId(id.0)).unwrap().radius = r.range(1, 8) * MM,
                Some(ObjKind::Pad) => {
                    b.pad_mut(PadId(id.0)).unwrap().rotation = r.range(0, 359) as f64
                }
                Some(ObjKind::Via) => {
                    b.via_mut(ViaId(id.0)).unwrap().hole = r.range(2, 5) * MM / 10
                }
                Some(ObjKind::Fill) => {
                    b.fill_mut(FillId(id.0)).unwrap().rotation = r.range(0, 89) as f64
                }
                _ => {}
            }
            "resize / rotate"
        }
        6 | 7 if !copper.is_empty() => {
            b.remove(copper[pick(r, copper.len())]);
            "remove"
        }
        8 | 9 => {
            add_random_object(b, r, nets);
            "add"
        }
        10 if !polys.is_empty() => {
            let p = polys[pick(r, polys.len())];
            let z = zone(r);
            b.polygon_mut(p).unwrap().outline = z;
            "pour outline"
        }
        11 if !polys.is_empty() => {
            let p = polys[pick(r, polys.len())];
            let (n, pr) = (nets[pick(r, 2)], r.range(0, 3) as u32);
            let pm = b.polygon_mut(p).unwrap();
            pm.net = n;
            pm.settings.priority = pr;
            "pour net / priority"
        }
        12 => {
            let rules: Vec<RuleId> = b
                .board()
                .rules()
                .iter()
                .filter(|x| matches!(x.kind, RuleKind::Clearance { .. }))
                .map(|x| x.id)
                .collect();
            if r.chance(0.5) && rules.len() > 1 {
                b.remove(rules[pick(r, rules.len())]);
                "rule removed"
            } else if let Some(&id) = rules.first().filter(|_| r.chance(0.5)) {
                let g = r.range(6, 15) * MIL;
                b.rule_mut(id).unwrap().kind = RuleKind::Clearance { gap: g };
                "rule changed"
            } else {
                let g = r.range(10, 30) * MIL;
                b.add_rule(
                    "C-B",
                    0,
                    Scope::Net("B".into()),
                    Scope::All,
                    RuleKind::Clearance { gap: g },
                );
                "rule added"
            }
        }
        13 => {
            // class membership: move net C into / out of SIGS
            let c = b.board().net_by_name("C").unwrap().id;
            let cls: Vec<NetClassId> = b.board().net_classes().iter().map(|x| x.id).collect();
            if let Some(k) = cls.first() {
                let m = b.net_class_mut(*k).unwrap();
                if let Some(i) = m.nets.iter().position(|n| *n == c) {
                    m.nets.remove(i);
                } else {
                    m.nets.push(c);
                }
            }
            "class membership"
        }
        _ => {
            let cut: Vec<_> = b
                .board()
                .shape()
                .cutouts
                .iter()
                .map(|(id, _)| *id)
                .collect();
            if let Some(id) = cut.first().filter(|_| r.chance(0.5)) {
                b.remove(*id);
                "cut-out removed"
            } else {
                let c = Point::new(r.range(5, 35) * MM, r.range(5, 35) * MM);
                b.add_cutout(Contour::rect(Rect::new(
                    c,
                    Point::new(c.x + r.range(1, 5) * MM, c.y + r.range(1, 5) * MM),
                )));
                "cut-out added"
            }
        }
    }
}

type Key = (FindingKind, Option<u8>, Vec<u64>, Coord);

fn key(f: &Finding) -> Key {
    // plane piece ids are allocated per build – not comparable across pipelines
    let objs = f
        .objs
        .iter()
        .map(|&o| if is_plane_id(o) { u64::MAX } else { o })
        .collect();
    (f.kind, f.layer, objs, f.required)
}

fn same_exact(got: &[Finding], want: &[Finding]) -> Result<(), String> {
    if got.len() != want.len() {
        let only_a: Vec<_> = got.iter().filter(|x| !want.contains(x)).collect();
        let only_b: Vec<_> = want.iter().filter(|x| !got.contains(x)).collect();
        return Err(format!(
            "{} findings vs {}\nonly online {only_a:?}\nonly fresh {only_b:?}",
            got.len(),
            want.len()
        ));
    }
    for (x, y) in got.iter().zip(want) {
        if !(x.kind == y.kind
            && x.layer == y.layer
            && x.objs == y.objs
            && x.nets == y.nets
            && x.required == y.required
            && (x.actual - y.actual).abs() < 1e-6)
        {
            return Err(format!("online {x:?}\nfresh  {y:?}"));
        }
    }
    Ok(())
}

/// Same findings (by key, as multisets), distances within `tol`.
fn same_fuzzy(got: &[Finding], want: &[Finding], tol: f64) -> Result<(), String> {
    let group = |v: &[Finding]| {
        let mut m: BTreeMap<Key, Vec<f64>> = BTreeMap::new();
        for f in v {
            m.entry(key(f)).or_default().push(f.actual);
        }
        for v in m.values_mut() {
            v.sort_by(f64::total_cmp);
        }
        m
    };
    let (a, b) = (group(got), group(want));
    for (k, va) in &a {
        match b.get(k) {
            None => return Err(format!("only incremental: {k:?} {va:?}")),
            Some(vb) if vb.len() != va.len() => {
                return Err(format!("count differs {k:?}: {va:?} vs {vb:?}"))
            }
            Some(vb) => {
                for (x, y) in va.iter().zip(vb) {
                    if (x - y).abs() > tol {
                        return Err(format!("distance differs {k:?}: {x} vs {y}"));
                    }
                }
            }
        }
    }
    if let Some(k) = b.keys().find(|k| !a.contains_key(*k)) {
        return Err(format!("only fresh: {k:?} {:?}", b[k]));
    }
    Ok(())
}

fn run(seed: u64, boards: usize, steps: usize) {
    run_with(seed, boards, steps, 0)
}

/// `neck_width` > 0: every polygon checked at that width (pours without a
/// min neck have necks then – the live block-wise sites must equal the
/// fresh ones after every edit).
fn run_with(seed: u64, boards: usize, steps: usize, neck_width: Coord) {
    let mut r = Rng::new(seed);
    let opts = CheckOpts {
        parallel: false,
        neck_width,
        ..CheckOpts::default()
    };
    let mut kinds: BTreeSet<FindingKind> = BTreeSet::new();
    let mut what_seen: BTreeMap<&'static str, usize> = BTreeMap::new();
    let (mut rebuilds, mut fresh_checks, mut findings) = (0, 0, 0);
    for bi in 0..boards {
        let mut b = random_board(&mut r, bi % 2 == 1);
        let mut nets: Vec<Option<NetId>> = b.board().nets().iter().map(|n| Some(n.id)).collect();
        nets.push(None);
        let mut rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let tile = r.range(3, 12) * MM;
        let mut cache = PourCache::new(tile);
        cache.pour_all(&mut g, &mut b, &rule);
        b.take_changes();
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        let mut panel: BTreeMap<_, _> = oc.findings().into_iter().map(|f| (f.key(), f)).collect();
        for step in 0..steps {
            let what = edit(&mut b, &mut r, &nets);
            *what_seen.entry(what).or_default() += 1;
            let applied = cache.apply(&mut g, &mut b, &rule);
            let delta = if applied.needs_rebuild(&rule, b.board()) {
                rebuilds += 1;
                rule = ModelClearance::new(b.board());
                cache.pour_all(&mut g, &mut b, &rule);
                b.take_changes();
                oc.rebuild(&g, b.board(), &rule, Some(&cache))
            } else {
                oc.update(&g, b.board(), &rule, Some(&cache), &applied)
            };
            for k in &delta.removed {
                assert!(
                    panel.remove(k).is_some(),
                    "seed {seed} board {bi} step {step} ({what}): removed key not in the report"
                );
            }
            for f in delta.upserted {
                panel.insert(f.key(), f);
            }
            let want = check_all(&g, b.board(), Some(&cache), &opts);
            let got = oc.findings();
            if let Err(e) = same_exact(&got, &want) {
                panic!("seed {seed} board {bi} step {step} ({what}): online vs check_all: {e}");
            }
            let patched: Vec<Finding> = panel.values().cloned().collect();
            if let Err(e) = same_exact(&patched, &want) {
                panic!("seed {seed} board {bi} step {step} ({what}): delta-patched: {e}");
            }
            // pours keep clear of everything: a clearance finding on pour
            // copper is a pour defect; plane pieces keep clear of the board
            // edge (pull-back raised to the edge rule, run 14)
            for f in &want {
                let pour = |o: u64| {
                    g.get(o)
                        .is_some_and(|x| x.kind == tr_geom::board::Kind::Pour)
                };
                let bad = match f.kind {
                    FindingKind::Clearance => f.objs.iter().any(|&o| pour(o) && !is_plane_id(o)),
                    FindingKind::BoardEdge => f.objs.iter().any(|&o| pour(o)),
                    // poured with a min neck: the pour's opening leaves no neck
                    FindingKind::Neck => neck_width == 0,
                    _ => false,
                };
                if bad {
                    if std::env::var("ONLINE_PROPS_DEBUG").is_ok() {
                        let mut fb = BoardBuilder::from_board(b.board().clone());
                        let frule = ModelClearance::new(fb.board());
                        let mut fg = from_model(fb.board());
                        let mut fc = PourCache::new(tile);
                        fc.pour_all(&mut fg, &mut fb, &frule);
                        let fresh = check_all(&fg, fb.board(), Some(&fc), &opts);
                        let fhas = fresh
                            .iter()
                            .any(|x| x.kind == f.kind && x.layer == f.layer && x.objs == f.objs);
                        eprintln!("fresh pipeline has it: {fhas}; rebuilds so far {rebuilds}");
                        if let Ok(path) = std::env::var("ONLINE_PROPS_DUMP") {
                            std::fs::write(&path, serde_json::to_string(b.board()).unwrap())
                                .unwrap();
                            eprintln!("board written to {path}");
                        }
                        for p in b.board().polygons().iter() {
                            eprintln!(
                                "poly {:?} layer {:?} net {:?} prio {} settings {:?}",
                                p.id, p.layer, p.net, p.settings.priority, p.settings
                            );
                        }
                    }
                    if f.kind == FindingKind::Neck {
                        let p = b.board().polygon(PolygonId(f.objs[0])).unwrap();
                        eprintln!("polygon settings {:?}", p.settings);
                        for site in tr_geom::neck::polygon_necks(p, 0) {
                            eprintln!("  site {site:?}");
                        }
                    }
                    let k: Vec<_> = f.objs.iter().map(|&o| g.get(o).map(|x| x.kind)).collect();
                    panic!("seed {seed} board {bi} step {step} ({what}): pour clearance finding {f:?} kinds {k:?} tile {tile}");
                }
            }
            // the neck shortcut skips polygons poured with a min neck: check
            // their fills directly (none may have a neck)
            if step % 3 == 2 && neck_width == 0 {
                let nf = tr_geom::check::neck_findings(b.board(), None, 0, false);
                assert!(
                    nf.is_empty(),
                    "seed {seed} board {bi} step {step} ({what}): neck in a min-neck pour {nf:?}"
                );
            }
            kinds.extend(want.iter().map(|f| f.kind));
            findings += want.len();
            if step % 5 == 4 || step + 1 == steps {
                // completely fresh pipeline on a copy of the board
                let mut fb = BoardBuilder::from_board(b.board().clone());
                let frule = ModelClearance::new(fb.board());
                let mut fg = from_model(fb.board());
                // a different tile size (ONLINE_PROPS_FTILE, mm) also compares tiled pours
                let ftile = std::env::var("ONLINE_PROPS_FTILE")
                    .ok()
                    .and_then(|v| v.parse::<i64>().ok())
                    .map_or(tile, |t| t * MM);
                let mut fc = PourCache::new(ftile);
                fc.pour_all(&mut fg, &mut fb, &frule);
                let fresh = check_all(&fg, fb.board(), Some(&fc), &opts);
                if let Err(e) = same_fuzzy(&want, &fresh, 10.0 * NM as f64) {
                    panic!("seed {seed} board {bi} step {step} ({what}): incremental pipeline vs fresh pipeline: {e}");
                }
                fresh_checks += 1;
            }
        }
    }
    println!("online props seed {seed}: {boards} boards × {steps} edits, {rebuilds} rule rebuilds, {fresh_checks} fresh-pipeline comparisons, {findings} findings compared; kinds {kinds:?}; edits {what_seen:?}");
    use FindingKind::*;
    for k in [Clearance, Short, StarvedThermal, Width] {
        assert!(
            kinds.contains(&k),
            "edits must produce {k:?} findings ({kinds:?})"
        );
    }
}

#[test]
fn online_check_on_random_awkward_boards() {
    let seed: u64 = std::env::var("ONLINE_PROPS_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let boards: usize = std::env::var("ONLINE_PROPS_BOARDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    let steps: usize = std::env::var("ONLINE_PROPS_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    run(seed, boards, steps);
}

/// The live neck report on random edits (run 17): all polygons checked at
/// 8 mil, live = `check_all` after every edit, = a fresh pipeline every few.
#[test]
fn online_necks_on_random_awkward_boards() {
    let seed: u64 = std::env::var("ONLINE_NECK_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(9);
    let boards: usize = std::env::var("ONLINE_PROPS_BOARDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let steps: usize = std::env::var("ONLINE_PROPS_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    run_with(seed, boards, steps, 8 * MIL);
}
