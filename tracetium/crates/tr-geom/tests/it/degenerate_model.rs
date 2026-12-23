//! Degenerate model objects through the whole pipeline (DESIGN.md §6l):
//! `from_model` → `PourCache::pour_all` → `check_all` / `OnlineCheck` with
//! zero-length and zero-width tracks, zero-radius / zero-sweep / full-circle
//! arcs, vias with diameter = hole, zero-size fills and pads, flat regions,
//! coincident vias and objects on tile lines, under random degenerate edits;
//! also with every pour checked for necks, and with a negative GND plane
//! (plane necks at 8 mil).
//!
//! After every edit: no panic; the online report = `check_all` (exactly);
//! no clearance or board-edge finding involves pour / plane copper (run
//! 24: degenerate outlines and cut-outs too); `check_all` is deterministic.
//! Every few edits: = a fresh pipeline (same findings, distances within a
//! few nm).

use std::collections::BTreeMap;
use tr_geom::check::{check_all, CheckOpts, Finding, FindingKind, OnlineCheck};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::plane::is_plane_id;
use tr_geom::shape::{MM, NM, UM};
use tr_geom::synth::Rng;
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;
const S: Coord = 30 * MM;

/// Often exactly on a mm (= tile) line.
fn pt(r: &mut Rng) -> Point {
    let c = |r: &mut Rng| {
        if r.chance(0.5) {
            r.range(0, S / MM) * MM
        } else {
            r.range(0, S)
        }
    };
    Point::new(c(r), c(r))
}

fn add_degen(b: &mut BoardBuilder, r: &mut Rng, nets: &[Option<NetId>]) -> ObjectId {
    let net = nets[r.range(0, nets.len() as i64 - 1) as usize];
    let l = Layer::Copper(r.range(0, 1) as u8);
    let p = pt(r);
    match r.range(0, 9) {
        0 => b.add_track(l, p, p, r.range(5, 30) * MIL, net).into(),
        1 => b.add_track(l, p, pt(r), 0, net).into(),
        2 => b
            .add_track(l, p, Point::new(p.x + 1, p.y), r.range(5, 30) * MIL, net)
            .into(),
        3 => {
            let st = [0.0, 90.0, 33.0][r.range(0, 2) as usize];
            let sw = [0.0, 1e-3, 0.5, 360.0, 359.999][r.range(0, 4) as usize];
            let rad = [0, 1, 10 * UM, 2 * MM][r.range(0, 3) as usize];
            b.add_arc(
                l,
                p,
                rad,
                st,
                st + sw,
                [0, 10 * MIL][r.range(0, 1) as usize],
                net,
            )
            .into()
        }
        4 => {
            let hole = r.range(2, 5) * MM / 10;
            let dia = if r.chance(0.5) { hole } else { hole + MM / 10 };
            b.add_via(p, dia, hole, net).into()
        }
        5 => {
            let q = if r.chance(0.5) {
                p
            } else {
                Point::new(p.x + r.range(1, 3) * MM, p.y)
            };
            b.add_fill(l, p, q, [0.0, 45.0][r.range(0, 1) as usize], net)
                .into()
        }
        6 => {
            let s = r.range(1, 3) * MM;
            let pts = if r.chance(0.5) {
                vec![p, Point::new(p.x + s, p.y), Point::new(p.x + 2 * s, p.y)]
            } else {
                vec![
                    p,
                    Point::new(p.x + s, p.y),
                    Point::new(p.x + s, p.y + s),
                    Point::new(p.x + s, p.y + s),
                    p,
                ]
            };
            b.add_region(
                l,
                tr_model::Shape::new(Contour::from_points(pts)),
                RegionKind::Copper,
                net,
            )
            .into()
        }
        7 => {
            let (x, y) = (
                [0, 1, MM][r.range(0, 2) as usize],
                [0, MM][r.range(0, 1) as usize],
            );
            let shp = PadShape::Simple {
                kind: [
                    PadShapeKind::Round,
                    PadShapeKind::Rect,
                    PadShapeKind::Octagon,
                ][r.range(0, 2) as usize],
                size_x: x,
                size_y: y,
                offset: Point::ORIGIN,
            };
            b.add_smd_pad(None, "1", p, Layer::Copper(0), shp, net)
                .into()
        }
        _ => {
            // coincident via stack
            let id = b.add_via(p, 6 * MM / 10, 3 * MM / 10, net);
            let net2 = nets[r.range(0, nets.len() as i64 - 1) as usize];
            b.add_via(p, r.range(4, 8) * MM / 10, 3 * MM / 10, net2);
            id.into()
        }
    }
}

/// 2 copper layers, or 4 with a negative GND plane on layer 2 (`plane`):
/// every via, the coincident stacks and the diameter = hole ones, crosses it.
fn board(r: &mut Rng, plane: bool) -> (BoardBuilder, Vec<Option<NetId>>) {
    let mut b = Board::builder(if plane { 4 } else { 2 }, 16 * MM / 10);
    if r.chance(0.5) {
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(S, S)));
    } else {
        // degenerate outline (run 24): repeated vertex, collinear vertex, a
        // 3 mm zero-width slit into the board from the bottom edge
        let x = r.range(5, 25) * MM;
        b.outline(Contour::from_points(vec![
            Point::new(0, 0),
            Point::new(x, 0),
            Point::new(x, 3 * MM),
            Point::new(x, 0),
            Point::new(S, 0),
            Point::new(S, S / 2),
            Point::new(S, S),
            Point::new(0, S),
            Point::new(0, S),
        ]));
    }
    // degenerate cut-outs: flat rectangle, collinear triangle, tiny circle
    for _ in 0..r.range(0, 2) {
        let c = Point::new(r.range(3, 25) * MM, r.range(3, 25) * MM);
        match r.range(0, 2) {
            0 => b.add_cutout(Contour::rect(Rect::new(c, Point::new(c.x + 3 * MM, c.y)))),
            1 => b.add_cutout(Contour::from_points(vec![
                c,
                Point::new(c.x + MM, c.y + MM),
                Point::new(c.x + 2 * MM, c.y + 2 * MM),
            ])),
            _ => b.add_cutout(Contour::circle(c, 10 * UM)),
        };
    }
    if r.chance(0.5) {
        b.add_rule(
            "EDGE",
            1,
            Scope::All,
            Scope::All,
            RuleKind::BoardOutlineClearance {
                gap: r.range(0, 20) * MIL,
            },
        );
    }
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
    let ids: Vec<NetId> = ["GND", "VCC", "A"].iter().map(|n| b.net(n)).collect();
    b.add_rule(
        "C",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance {
            gap: r.range(6, 12) * MIL,
        },
    );
    let mut nets: Vec<Option<NetId>> = ids.iter().map(|n| Some(*n)).collect();
    nets.push(None);
    for _ in 0..r.range(20, 50) {
        add_degen(&mut b, r, &nets);
    }
    for (i, l) in [0u8, 1].iter().enumerate() {
        let z = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(S - MM, S - MM)));
        let s = PourSettings {
            remove_dead_copper: r.chance(0.7),
            pour_over_same_net: r.chance(0.5),
            fill: if r.chance(0.2) {
                PourFill::Hatched {
                    track_width: 10 * MIL,
                    grid: 40 * MIL,
                    hatch_45: r.chance(0.5),
                    lines: Default::default(),
                }
            } else {
                PourFill::Solid
            },
            ..PourSettings::default()
        };
        b.add_polygon(&format!("P{i}"), Layer::Copper(*l), z, Some(ids[0]), s);
    }
    b.take_changes();
    (b, nets)
}

/// Same findings in the same order; `planes_by_layer`: plane piece ids (per
/// build) compared as "a plane piece" only (fresh pipelines).
fn same(got: &[Finding], want: &[Finding], tol: f64, planes_by_layer: bool) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{} findings vs {}", got.len(), want.len()));
    }
    let objs = |f: &Finding| -> Vec<u64> {
        f.objs
            .iter()
            .map(|&o| {
                if planes_by_layer && is_plane_id(o) {
                    u64::MAX
                } else {
                    o
                }
            })
            .collect()
    };
    let mut got: Vec<&Finding> = got.iter().collect();
    let mut want: Vec<&Finding> = want.iter().collect();
    if planes_by_layer {
        let k = |f: &&Finding| {
            (
                f.kind,
                f.layer,
                objs(f),
                f.required,
                f.at.x / (10 * UM),
                f.at.y / (10 * UM),
            )
        };
        got.sort_by_key(k);
        want.sort_by_key(k);
    }
    for (x, y) in got.iter().zip(&want) {
        if !(x.kind == y.kind
            && x.layer == y.layer
            && objs(x) == objs(y)
            && x.required == y.required
            && (x.actual - y.actual).abs() <= tol)
        {
            return Err(format!("{x:?}\nvs {y:?}"));
        }
    }
    Ok(())
}

#[test]
fn degenerate_model_objects_through_the_pipeline() {
    run(0xDE60, 4, 0, false);
}

/// With a negative GND plane every via crosses (plane reliefs / clearances
/// of coincident and diameter = hole vias), plane necks at 8 mil.
#[test]
fn degenerate_model_objects_with_a_plane() {
    run(0xDE62, 3, 0, true);
}

/// The same with every pour checked for necks at 8 mil (live block-wise
/// neck sites = `check_all` after every edit).
#[test]
fn degenerate_model_objects_with_necks() {
    run(0xDE61, 2, 8 * MIL, false);
}

fn run(base: u64, boards: usize, neck_width: Coord, plane: bool) {
    let seed: u64 = std::env::var("DEGEN_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let x: usize = std::env::var("DEGEN_X")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let mut r = Rng::new(base + seed);
    let opts = CheckOpts {
        parallel: false,
        neck_width,
        plane_neck_width: if plane { 8 * MIL } else { 0 },
        ..CheckOpts::default()
    };
    let mut kinds: BTreeMap<FindingKind, usize> = BTreeMap::new();
    for bi in 0..boards * x {
        let (mut b, nets) = board(&mut r, plane);
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let tile = [MM, 2 * MM, 5 * MM][r.range(0, 2) as usize];
        let mut cache = PourCache::new(tile);
        cache.pour_all(&mut g, &mut b, &rule);
        b.take_changes();
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        for step in 0..15 {
            let copper: Vec<ObjectId> = {
                let bd = b.board();
                let mut v: Vec<ObjectId> = Vec::new();
                v.extend(bd.tracks().iter().map(|t| ObjectId::from(t.id)));
                v.extend(bd.arcs().iter().map(|t| ObjectId::from(t.id)));
                v.extend(bd.vias().iter().map(|t| ObjectId::from(t.id)));
                v.extend(bd.pads().iter().map(|t| ObjectId::from(t.id)));
                v.extend(bd.fills().iter().map(|t| ObjectId::from(t.id)));
                v.extend(bd.regions().iter().map(|t| ObjectId::from(t.id)));
                v
            };
            match r.range(0, 2) {
                0 if !copper.is_empty() => {
                    // move onto a tile line / by 1 unit / by a tile
                    let id = copper[r.range(0, copper.len() as i64 - 1) as usize];
                    let d = [
                        Point::new(1, 0),
                        Point::new(0, tile),
                        Point::new(tile, -tile),
                        Point::new(MM, MM / 2),
                    ][r.range(0, 3) as usize];
                    b.translate(id, d);
                }
                1 if !copper.is_empty() => {
                    let id = copper[r.range(0, copper.len() as i64 - 1) as usize];
                    b.remove(id);
                }
                _ => {
                    add_degen(&mut b, &mut r, &nets);
                }
            }
            let applied = cache.apply(&mut g, &mut b, &rule);
            assert!(
                !applied.needs_rebuild(&rule, b.board()),
                "geometry edits need no rule rebuild"
            );
            oc.update(&g, b.board(), &rule, Some(&cache), &applied);
            let want = check_all(&g, b.board(), Some(&cache), &opts);
            assert_eq!(
                want,
                check_all(&g, b.board(), Some(&cache), &opts),
                "board {bi} step {step}: check_all not deterministic"
            );
            if let Err(e) = same(&oc.findings(), &want, 1e-6, false) {
                panic!("board {bi} step {step}: online vs check_all: {e}");
            }
            for f in &want {
                *kinds.entry(f.kind).or_default() += 1;
                if f.kind == FindingKind::Clearance || f.kind == FindingKind::BoardEdge {
                    let pour = f
                        .objs
                        .iter()
                        .filter(|&&o| {
                            o != tr_geom::model::OUTLINE_ID
                                && !(f.kind == FindingKind::BoardEdge && o != f.objs[0])
                        })
                        .any(|&o| {
                            is_plane_id(o)
                                || g.get(o)
                                    .is_some_and(|x| x.kind == tr_geom::board::Kind::Pour)
                        });
                    assert!(
                        !pour,
                        "board {bi} step {step}: pour copper in a {:?} finding {f:?}",
                        f.kind
                    );
                }
            }
            if step % 5 == 4 {
                let mut fb = BoardBuilder::from_board(b.board().clone());
                let frule = ModelClearance::new(fb.board());
                let mut fg = from_model(fb.board());
                let mut fc = PourCache::new(tile);
                fc.pour_all(&mut fg, &mut fb, &frule);
                let fresh = check_all(&fg, fb.board(), Some(&fc), &opts);
                if let Err(e) = same(&want, &fresh, 10.0 * NM as f64, plane) {
                    panic!("board {bi} step {step}: incremental vs fresh pipeline: {e}");
                }
            }
        }
    }
    println!("degenerate model: findings by kind {kinds:?}");
    assert!(
        kinds.get(&FindingKind::Clearance).copied().unwrap_or(0) > 10,
        "{kinds:?}"
    );
}
