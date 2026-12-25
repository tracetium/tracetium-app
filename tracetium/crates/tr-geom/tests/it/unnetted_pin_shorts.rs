//! Shorts between touching pads with a missing net (Q-285) and of other copper without a net (Q-520): the measured cases,
//! and random boards. The expected pairs come from [`expected`]: every pair of copper pieces of the MODEL, an exact integer distance test of axis-parallel rectangles and circles, and the pin
//! matrix written out in [`is_short`] – no call into the production predicate, index or distance code. Compared with
//! it: the fresh connectivity, the online graph and report after every edit, and `check_all` with the clearance check
//! on / off, serial / parallel.

use std::collections::BTreeSet;
use tr_geom::check::{check_all, CheckOpts, Finding, FindingKind, OnlineCheck};
use tr_geom::conn::{Connectivity, OnlineConn};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::shape::{Coord, MM, UM};
use tr_geom::synth::Rng;
use tr_model::*;

const TOP: Layer = Layer::Copper(0);
const LAYERS: u8 = 2;

type Pair = (u8, u64, u64);

// ---- the independent oracle -----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Form {
    /// Centre and half sizes.
    Rect(Point, Coord, Coord),
    /// Centre and radius.
    Circle(Point, Coord),
}

struct Copper {
    id: u64,
    layers: Vec<u8>,
    form: Form,
    net: Option<NetId>,
    /// The surface-mount pad the copper belongs to.
    pin: Option<Owner>,
}

struct Owner {
    pad: PadId,
    comp: Option<ComponentId>,
}

/// Contact included (distance 0 = touching).
fn touches(a: Form, b: Form) -> bool {
    let sq = |x: i64| i128::from(x) * i128::from(x);
    match (a, b) {
        (Form::Rect(p, hx, hy), Form::Rect(q, kx, ky)) => {
            (p.x - q.x).abs() <= hx + kx && (p.y - q.y).abs() <= hy + ky
        }
        (Form::Circle(p, r), Form::Circle(q, s)) => sq(p.x - q.x) + sq(p.y - q.y) <= sq(r + s),
        (Form::Rect(p, hx, hy), Form::Circle(q, r)) => {
            let dx = ((p.x - q.x).abs() - hx).max(0);
            let dy = ((p.y - q.y).abs() - hy).max(0);
            sq(dx) + sq(dy) <= sq(r)
        }
        (Form::Circle(..), Form::Rect(..)) => touches(b, a),
    }
}

/// The measured policy, spelled out per case.
fn is_short(a: &Copper, b: &Copper) -> bool {
    match (a.net, b.net, &a.pin, &b.pin) {
        (Some(x), Some(y), ..) => x != y,
        (None, None, Some(p), Some(q)) => match (p.comp, q.comp) {
            (Some(c), Some(d)) => c != d,
            (None, None) => false,
            _ => true,
        },
        (_, _, Some(p), Some(q)) => p.pad != q.pad,
        // other copper without a net is a net of its own, and nothing to other copper without one
        (None, None, ..) => false,
        _ => true,
    }
}

fn owner_of(p: &Pad) -> Option<Owner> {
    p.hole.is_none().then_some(Owner {
        pad: p.id,
        comp: p.component,
    })
}

fn form_of(s: &PadShape, at: Point) -> Form {
    match s {
        PadShape::Simple {
            kind: PadShapeKind::Rect,
            size_x,
            size_y,
            ..
        } => Form::Rect(at, size_x / 2, size_y / 2),
        PadShape::Simple {
            kind: PadShapeKind::Round,
            size_x,
            ..
        } => Form::Circle(at, size_x / 2),
        other => panic!("shape outside the oracle: {other:?}"),
    }
}

fn copper(b: &Board) -> Vec<Copper> {
    let mut v = Vec::new();
    for p in b.pads() {
        let layers: Vec<u8> = (0..LAYERS)
            .filter(|l| p.shape_on(*l, LAYERS).is_some())
            .collect();
        let shape = p.shape_on(layers[0], LAYERS).expect("land");
        v.push(Copper {
            id: p.id.0,
            layers,
            form: form_of(shape, p.position),
            net: p.net,
            pin: owner_of(p),
        });
    }
    for x in b.vias() {
        v.push(Copper {
            id: x.id.0,
            layers: (0..LAYERS).collect(),
            form: Form::Circle(x.position, x.diameter / 2),
            net: x.net,
            pin: None,
        });
    }
    for r in b.regions() {
        let Layer::Copper(l) = r.layer else { continue };
        let bb = r.shape.outer.bbox();
        let pad = r.pad.and_then(|p| b.pad(p));
        v.push(Copper {
            id: r.id.0,
            layers: vec![l],
            form: Form::Rect(
                bb.center(),
                (bb.max.x - bb.min.x) / 2,
                (bb.max.y - bb.min.y) / 2,
            ),
            net: r.net.or(pad.and_then(|p| p.net)),
            pin: pad.and_then(owner_of),
        });
    }
    v
}

fn expected(b: &Board) -> Vec<Pair> {
    let c = copper(b);
    let mut out = BTreeSet::new();
    for (i, x) in c.iter().enumerate() {
        for y in &c[i + 1..] {
            if is_short(x, y) && touches(x.form, y.form) {
                for l in x.layers.iter().filter(|l| y.layers.contains(l)) {
                    out.insert((*l, x.id.min(y.id), x.id.max(y.id)));
                }
            }
        }
    }
    sorted(out)
}

fn sorted(v: impl IntoIterator<Item = Pair>) -> Vec<Pair> {
    let mut v: Vec<Pair> = v.into_iter().collect();
    v.sort_by_key(|p| (p.1, p.2, p.0));
    v
}

// ---- the paths under test -------------------------------------------------------------------------------------

fn short_rows(b: &Board, f: &[Finding]) -> Vec<Pair> {
    let net = |id: u64| copper(b).into_iter().find(|c| c.id == id).unwrap().net;
    sorted(f.iter().filter(|f| f.kind == FindingKind::Short).map(|f| {
        let mut nets: Vec<NetId> = f.objs.iter().filter_map(|i| net(*i)).collect();
        nets.sort_unstable();
        assert_eq!(f.nets, nets, "the row names the nets that exist: {f:?}");
        (f.layer.expect("layer"), f.objs[0], f.objs[1])
    }))
}

fn opts(clearance: bool, parallel: bool) -> CheckOpts {
    CheckOpts {
        clearance,
        parallel,
        shorts: true,
        ..CheckOpts::none()
    }
}

/// Every from-scratch path gives the expected pairs; returns them.
fn fresh(b: &Board, ctx: &str) -> Vec<Pair> {
    let want = expected(b);
    let g = from_model(b);
    let (_, got) = Connectivity::build_with_shorts(&g);
    assert_eq!(got, want, "{ctx}: fresh connectivity");
    assert_eq!(
        OnlineConn::full(&g).short_pairs(),
        want,
        "{ctx}: online graph from scratch"
    );
    let mut clearance_rows = Vec::new();
    for parallel in [false, true] {
        for clearance in [false, true] {
            let f = check_all(&g, b, None, &opts(clearance, parallel));
            assert_eq!(
                short_rows(b, &f),
                want,
                "{ctx}: check_all clearance {clearance} parallel {parallel}"
            );
            if clearance {
                clearance_rows.push(
                    f.iter()
                        .filter(|f| f.kind == FindingKind::Clearance)
                        .count(),
                );
            }
        }
    }
    assert_eq!(clearance_rows[0], clearance_rows[1], "{ctx}");
    want
}

// ---- boards ---------------------------------------------------------------------------------------------------

fn at(x_um: i64, y_um: i64) -> Point {
    Point::new(x_um * UM, y_um * UM)
}

fn board() -> BoardBuilder {
    let mut b = Board::builder(LAYERS, 1600 * UM);
    b.outline_rect(Rect::new(at(0, 0), at(20_000, 20_000)));
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    b
}

fn smd(
    b: &mut BoardBuilder,
    c: Option<ComponentId>,
    name: &str,
    x_um: i64,
    net: Option<NetId>,
) -> PadId {
    b.add_smd_pad(c, name, at(x_um, 5_000), TOP, PadShape::rect(MM, MM), net)
}

fn comp(b: &mut BoardBuilder, name: &str) -> ComponentId {
    b.add_component(name, "FP", at(5_000, 5_000), 0.0, Side::Top)
}

fn square(b: &mut BoardBuilder, x_um: i64, y_um: i64, pad: Option<PadId>) -> RegionId {
    let r = b.add_region(
        TOP,
        Shape::new(Contour::rect(Rect::new(
            at(x_um - 500, y_um - 500),
            at(x_um + 500, y_um + 500),
        ))),
        RegionKind::Copper,
        None,
    );
    b.region_mut(r).unwrap().pad = pad;
    r
}

// ---- directed cases -------------------------------------------------------------------------------------------

/// The measured cases (synthetic board, 60 x 60 mil surface-mount pads, Short-Circuit on All / All, 10 mil clearance;
/// batch and online check alike): owners and names of the two pads, their nets, short or not. An overlap of 20 mil
/// and exact edge contact gave the same answer in every case, a gap of 5 mil never a short.
#[test]
fn measured_cases() {
    type Side_ = (Option<&'static str>, &'static str, Option<&'static str>);
    let none = |c, n| (c, n, None);
    let cases: [(Side_, Side_, bool); 14] = [
        (none(Some("A01"), "1"), none(Some("A02"), "1"), true),
        (none(Some("B01"), "1"), none(Some("B01"), "2"), false),
        (none(Some("C01"), "1"), none(Some("C01"), "1"), false),
        (none(Some("D01"), ""), none(Some("D01"), ""), false),
        (none(Some("E01"), ""), none(Some("E02"), ""), true),
        (none(None, "1"), none(Some("F01"), "1"), true),
        (none(None, "1"), none(None, "2"), false),
        (
            (Some("G01"), "1", Some("N1")),
            (Some("G02"), "1", Some("N2")),
            true,
        ),
        (
            (Some("H01"), "1", Some("N1")),
            (Some("H01"), "2", Some("N2")),
            true,
        ),
        (
            (Some("I01"), "1", Some("N1")),
            (Some("I01"), "1", Some("N2")),
            true,
        ),
        ((Some("J01"), "1", Some("N1")), none(Some("J02"), "1"), true),
        ((Some("K01"), "1", Some("N1")), none(Some("K01"), "2"), true),
        (none(Some("K01"), "2"), (Some("K01"), "1", Some("N1")), true),
        (
            (Some("L01"), "1", Some("N1")),
            (Some("L02"), "1", Some("N1")),
            false,
        ),
    ];
    const MIL: i64 = 254 * UM / 10;
    for (x, y, short) in cases {
        for (dx, contact) in [(40, true), (60, true), (65, false)] {
            let mut b = board();
            let mut owners = std::collections::BTreeMap::new();
            for (k, (c, name, net)) in [x, y].into_iter().enumerate() {
                let c = c.map(|c| *owners.entry(c).or_insert_with(|| comp(&mut b, c)));
                let net = net.map(|n| b.net(n));
                let q = Point::new(300 * MIL + k as i64 * dx * MIL, 300 * MIL);
                b.add_smd_pad(c, name, q, TOP, PadShape::rect(60 * MIL, 60 * MIL), net);
            }
            let ctx = format!("{x:?} {y:?} {dx} mil apart");
            assert_eq!(
                fresh(b.board(), &ctx).len(),
                usize::from(short && contact),
                "{ctx}"
            );
        }
    }
}

/// Copper without a net over copper with one is a short, over other copper without one it is none (measured in RefEDA:
/// track, arc, via, fill, drilled pad and region, also a region of a component). Exact edge contact counts.
#[test]
fn copper_without_a_net_shorts_every_net_and_no_other_copper() {
    type Place = fn(&mut BoardBuilder, Option<NetId>, i64);
    let kinds: [(&str, Place); 7] = [
        ("track", |b, n, x| {
            b.add_track(TOP, at(x, 4_000), at(x, 6_000), 200 * UM, n);
        }),
        ("arc", |b, n, x| {
            b.add_arc(TOP, at(x - 800, 5_000), 800 * UM, -45.0, 45.0, 200 * UM, n);
        }),
        ("via", |b, n, x| {
            b.add_via(at(x - 200, 5_000), 600 * UM, 300 * UM, n);
        }),
        ("fill", |b, n, x| {
            b.add_fill(TOP, at(x - 900, 4_600), at(x + 100, 5_400), 0.0, n);
        }),
        ("drilled pad", |b, n, x| {
            let hole = Hole::round(500 * UM, true);
            b.add_th_pad(
                None,
                "1",
                at(x - 400, 5_000),
                PadShape::rect(MM, MM),
                hole,
                n,
            );
        }),
        ("region", |b, n, x| {
            let r = square(b, x - 400, 5_000, None);
            b.region_mut(r).unwrap().net = n;
        }),
        ("region of U1", |b, n, x| {
            let c = comp(b, "U1");
            let r = square(b, x - 400, 5_000, None);
            let r = b.region_mut(r).unwrap();
            (r.net, r.component) = (n, Some(c));
        }),
    ];
    // the right edge of every object is at x + 100 µm, the left edge of the track at 9 900 µm
    for (x, contact) in [(9_900, true), (9_800, true), (9_700, false)] {
        for (name, place) in &kinds {
            for (mine, other) in [(false, true), (true, false), (false, false)] {
                let mut b = board();
                let n = b.net("N1");
                place(&mut b, mine.then_some(n), x);
                b.add_track(
                    TOP,
                    at(10_000, 4_000),
                    at(10_000, 6_000),
                    200 * UM,
                    other.then_some(n),
                );
                let g = from_model(b.board());
                let (_, pairs) = Connectivity::build_with_shorts(&g);
                let want = usize::from(contact && (mine || other));
                assert_eq!(pairs.len(), want, "{name} {mine} on a track {other}, x {x}");
            }
        }
    }
}

/// Copper without a net that is no pin joins a pin: no short.
#[test]
fn a_track_a_via_and_a_region_without_a_net_do_not_short_a_pin() {
    let mut b = board();
    let c = comp(&mut b, "U1");
    smd(&mut b, Some(c), "1", 5_000, None);
    b.add_via(at(5_000, 5_400), 600 * UM, 300 * UM, None);
    square(&mut b, 5_600, 5_000, None);
    assert_eq!(fresh(b.board(), "via, region").len(), 0);
    b.add_track(TOP, at(5_000, 5_000), at(9_000, 5_000), 200 * UM, None);
    let g = from_model(b.board());
    assert_eq!(Connectivity::build_with_shorts(&g).1, vec![]);
}

/// Drilled pads short nothing else without a net. Surface-mount pads on opposite sides never meet.
#[test]
fn drilled_pads_and_opposite_sides_do_not_short() {
    let mut b = board();
    for (n, x) in [("J1", 5_000), ("J2", 5_900)] {
        let c = comp(&mut b, n);
        let h = Hole::round(400 * UM, true);
        b.add_th_pad(Some(c), "1", at(x, 5_000), PadShape::round(MM), h, None);
    }
    let (c, d) = (comp(&mut b, "R1"), comp(&mut b, "R2"));
    smd(&mut b, Some(c), "1", 6_700, None);
    let bottom = Layer::Copper(1);
    b.add_smd_pad(
        Some(d),
        "1",
        at(7_500, 5_000),
        bottom,
        PadShape::rect(MM, MM),
        None,
    );
    assert_eq!(fresh(b.board(), "drilled, opposite sides"), vec![]);
}

/// The anchor and the shape regions of one custom pad are one pad, with a net on a part of it or without; each region
/// that meets a pad of another component is a row of its own.
#[test]
fn custom_pad_shapes_are_their_own_pad() {
    for netted in [false, true] {
        let mut b = board();
        let c = comp(&mut b, "U1");
        let p = b.add_smd_pad(
            Some(c),
            "1",
            at(5_000, 5_000),
            TOP,
            PadShape::round(20 * UM),
            None,
        );
        square(&mut b, 5_000, 5_000, Some(p));
        let arm = square(&mut b, 5_800, 5_000, Some(p));
        assert_eq!(fresh(b.board(), "own shapes"), vec![]);
        if netted {
            // a shape with a net on an anchor without one
            let n = b.net("A");
            b.region_mut(arm).unwrap().net = Some(n);
            assert_eq!(fresh(b.board(), "own shape with a net"), vec![]);
        }
        let d = comp(&mut b, "U2");
        let other = smd(&mut b, Some(d), "2", 6_800, None);
        assert_eq!(
            fresh(b.board(), "arm on the pad of U2"),
            vec![(0, arm.0.min(other.0), arm.0.max(other.0))]
        );
        // unlinked, the region is plain copper: with a net it shorts the pad of U2 and the other shape
        b.region_mut(arm).unwrap().pad = None;
        let rows = if netted { 2 } else { 0 };
        assert_eq!(fresh(b.board(), "arm unlinked").len(), rows);
    }
}

// ---- random boards and edits ----------------------------------------------------------------------------------

const NAMES: [&str; 4] = ["", "1", "2", "1 "];

struct Pick {
    comps: Vec<ComponentId>,
    nets: Vec<NetId>,
}

impl Pick {
    /// Mostly no net, so that most contacts are the new case.
    fn net(&self, r: &mut Rng) -> Option<NetId> {
        r.chance(0.25)
            .then(|| self.nets[r.range(0, self.nets.len() as i64 - 1) as usize])
    }
    fn comp(&self, r: &mut Rng) -> Option<ComponentId> {
        let i = r.range(0, self.comps.len() as i64) as usize;
        self.comps.get(i).copied()
    }
}

fn spot(r: &mut Rng) -> Point {
    at(r.range(10, 70) * 100, r.range(10, 70) * 100)
}

fn add_random(b: &mut BoardBuilder, r: &mut Rng, k: &Pick) {
    let (c, net, name) = (k.comp(r), k.net(r), NAMES[r.range(0, 3) as usize]);
    let d = r.range(3, 6) * 200 * UM;
    let shape = if r.chance(0.5) {
        PadShape::rect(d, r.range(3, 6) * 200 * UM)
    } else {
        PadShape::round(d)
    };
    match r.range(0, 9) {
        0..=4 => {
            let l = Layer::Copper(r.range(0, 1) as u8);
            b.add_smd_pad(c, name, spot(r), l, shape, net);
        }
        5 | 6 => {
            let h = Hole::round(200 * UM, true);
            b.add_th_pad(c, name, spot(r), shape, h, net);
        }
        7 => {
            b.add_via(spot(r), 600 * UM, 300 * UM, net);
        }
        _ => {
            let pads: Vec<PadId> = b.board().pads().iter().map(|p| p.id).collect();
            let pad = (!pads.is_empty() && r.chance(0.8))
                .then(|| pads[r.range(0, pads.len() as i64 - 1) as usize]);
            let q = pad.map_or_else(|| spot(r), |p| b.board().pad(p).unwrap().position);
            square(b, q.x / UM, q.y / UM, pad);
        }
    }
}

fn edit(b: &mut BoardBuilder, r: &mut Rng, k: &Pick, step: usize) -> &'static str {
    let pads: Vec<PadId> = b.board().pads().iter().map(|p| p.id).collect();
    let regions: Vec<RegionId> = b.board().regions().iter().map(|p| p.id).collect();
    if pads.len() < 5 || regions.is_empty() {
        add_random(b, r, k);
        return "add";
    }
    let id = pads[r.range(0, pads.len() as i64 - 1) as usize];
    let reg = regions[r.range(0, regions.len() as i64 - 1) as usize];
    match step % 9 {
        0 => {
            b.pad_mut(id).unwrap().position = spot(r);
            "move pad"
        }
        1 => {
            b.pad_mut(id).unwrap().name = NAMES[r.range(0, 3) as usize].into();
            "rename pad"
        }
        2 => {
            b.pad_mut(id).unwrap().component = k.comp(r);
            "pad to another component"
        }
        3 => {
            b.pad_mut(id).unwrap().net = k.net(r);
            "net of pad"
        }
        4 => {
            b.remove(id);
            "remove pad"
        }
        5 => {
            b.region_mut(reg).unwrap().pad = Some(id);
            "link region"
        }
        6 => {
            b.region_mut(reg).unwrap().pad = None;
            "unlink region"
        }
        7 => {
            b.remove(reg);
            "remove region"
        }
        _ => {
            add_random(b, r, k);
            add_random(b, r, k);
            "add"
        }
    }
}

#[test]
fn random_boards_and_edits_match_the_pair_enumeration() {
    let (mut unnetted, mut netted) = (0usize, 0usize);
    for seed in 1..=6u64 {
        let mut b = board();
        let mut r = Rng::new(seed * 7_919);
        let k = Pick {
            comps: vec![comp(&mut b, "U1"), comp(&mut b, "U2")],
            nets: vec![b.net("A"), b.net("B")],
        };
        for _ in 0..45 {
            add_random(&mut b, &mut r, &k);
        }
        let _ = b.take_changes();
        fresh(b.board(), &format!("seed {seed}"));
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(5 * MM);
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let mut oc = OnlineConn::full(&g);
        let mut live: Vec<OnlineCheck> = [false, true]
            .map(|c| OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts(c, false)))
            .into();
        for step in 0..90 {
            let what = edit(&mut b, &mut r, &k, step);
            let ctx = format!("seed {seed} step {step} ({what})");
            let applied = cache.apply(&mut g, &mut b, &rule);
            oc.update(&g, &applied.synced);
            let want = if step % 10 == 9 {
                fresh(b.board(), &ctx)
            } else {
                expected(b.board())
            };
            assert_eq!(oc.short_pairs(), want, "{ctx}: online graph");
            for (i, l) in live.iter_mut().enumerate() {
                l.update(&g, b.board(), &rule, Some(&cache), &applied);
                assert_eq!(
                    short_rows(b.board(), &l.findings()),
                    want,
                    "{ctx}: online report {i}"
                );
            }
            let c = copper(b.board());
            let has_net = |id: u64| c.iter().any(|x| x.id == id && x.net.is_some());
            let n = want.iter().filter(|p| has_net(p.1)).count();
            netted += n;
            unnetted += want.len() - n;
        }
    }
    assert!(
        unnetted > 300 && netted > 50,
        "the edits cross both cases: {unnetted} unnetted, {netted} netted"
    );
}

/// Apart and back again gives the first report again.
#[test]
fn apart_and_back_restores_the_short() {
    let mut b = board();
    let (c, d) = (comp(&mut b, "R1"), comp(&mut b, "R2"));
    smd(&mut b, Some(c), "1", 5_000, None);
    let p = smd(&mut b, Some(d), "1", 5_800, None);
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts(true, false));
    let first = oc.findings();
    assert_eq!(short_rows(b.board(), &first).len(), 1);
    for (dx, n) in [(2_000, 0), (-2_000, 1)] {
        let q = &mut b.pad_mut(p).unwrap().position;
        q.x += dx * UM;
        let applied = cache.apply(&mut g, &mut b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        assert_eq!(short_rows(b.board(), &oc.findings()).len(), n, "dx {dx}");
    }
    assert_eq!(oc.findings(), first);
}
