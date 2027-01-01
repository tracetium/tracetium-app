//! Clearance, Width, Minimum Annular Ring and Hole Size against an independent calculation: small random boards, every
//! pair of objects measured with plain segment distances and every rule chosen by the predicates below. Nothing here
//! uses the geometry, the query language or the rule look-ups the check itself uses.
use crate::common;

use common::*;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, BoardFacts, OnlineState, Violation, ViolationKind};
use tr_model::{
    Board, CopperKind, Hole, HoleKind, Layer, NetScope, ObjectId, PadShape, PadShapeKind, Point,
    Range3, Rect, RuleKind, RuleType, Scope, Side, StackEntry,
};

const LAYERS: u8 = 4;
const PLANE: u8 = 2;
/// Results this close to a limit are left out: the tolerance of the check has tests of its own.
const UNSURE: f64 = 3.0 * UM as f64;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
    fn um(&mut self, from: i64, to: i64) -> i64 {
        (from + self.below((to - from) as u64) as i64) * UM
    }
}

/// All points within `r` of the segment `a`–`b`.
#[derive(Clone, Copy, Debug)]
struct Rod {
    a: (f64, f64),
    b: (f64, f64),
    r: f64,
}

fn rod(a: Point, b: Point, width: i64) -> Rod {
    Rod {
        a: (a.x as f64, a.y as f64),
        b: (b.x as f64, b.y as f64),
        r: width as f64 / 2.0,
    }
}

fn point_to_rod(p: (f64, f64), s: &Rod) -> f64 {
    let (dx, dy) = (s.b.0 - s.a.0, s.b.1 - s.a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.0 - s.a.0) * dx + (p.1 - s.a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (p.0 - s.a.0 - t * dx).hypot(p.1 - s.a.1 - t * dy)
}

fn gap(x: &Rod, y: &Rod) -> f64 {
    let side =
        |p: (f64, f64), s: &Rod| (s.b.0 - s.a.0) * (p.1 - s.a.1) - (s.b.1 - s.a.1) * (p.0 - s.a.0);
    let crossing = side(x.a, y) * side(x.b, y) < 0.0 && side(y.a, x) * side(y.b, x) < 0.0;
    let axes = if crossing {
        0.0
    } else {
        point_to_rod(x.a, y)
            .min(point_to_rod(x.b, y))
            .min(point_to_rod(y.a, x))
            .min(point_to_rod(y.b, x))
    };
    (axes - x.r - y.r).max(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Track,
    Via,
    Pad,
    SmdPad,
}

/// One object as this test sees it.
#[derive(Debug)]
struct Item {
    id: ObjectId,
    what: What,
    net: Option<usize>,
    /// 0 = U1, 1 = U2.
    comp: Option<usize>,
    /// Copper layers it is on.
    layers: (u8, u8),
    land: Rod,
    hole: Option<Rod>,
    width: i64,
}

impl Item {
    /// The one layer a track or surface-mount pad is on; `None` = Multi-Layer (through-hole pads and vias).
    fn layer(&self) -> Option<u8> {
        matches!(self.what, What::Track | What::SmdPad).then_some(self.layers.0)
    }
}

type Predicate = fn(&Item) -> bool;

/// Scope texts and what they mean: nets 0 and 1 are the pair D1, nets 2 and 3 the class C1, component 0 is U1 with the
/// footprint QFN, component 1 is U2 of the class Power. A pad or via on several layers is on Multi-Layer, not on any of them.
const SCOPES: &[(&str, Predicate)] = &[
    ("All", |_| true),
    ("InNet('N2')", |i| i.net == Some(2)),
    ("InNetClass('C1')", |i| matches!(i.net, Some(2 | 3))),
    ("InDifferentialPair('D1')", |i| matches!(i.net, Some(0 | 1))),
    ("InAnyDifferentialPair", |i| matches!(i.net, Some(0 | 1))),
    ("InComponent('U1')", |i| i.comp == Some(0)),
    ("InAnyComponent", |i| i.comp.is_some()),
    ("HasFootprint('QFN')", |i| i.comp == Some(0)),
    ("InComponentClass('Power')", |i| i.comp == Some(1)),
    ("InComponentClass('All Components')", |i| i.comp.is_some()),
    ("InDifferentialPairClass('Fast')", |i| {
        matches!(i.net, Some(0 | 1))
    }),
    ("InDifferentialPairClass('Slow')", |_| false),
    ("InAnyComponent And IsVia", |i| {
        i.comp.is_some() && i.what == What::Via
    }),
    ("IsVia", |i| i.what == What::Via),
    ("IsPad", |i| matches!(i.what, What::Pad | What::SmdPad)),
    ("IsSMDPad Or IsTrack", |i| {
        matches!(i.what, What::SmdPad | What::Track)
    }),
    ("OnTopLayer", |i| i.layer() == Some(0)),
    ("OnLayer('Bottom Layer')", |i| i.layer() == Some(LAYERS - 1)),
    ("IsTrack And OnTopLayer", |i| {
        i.what == What::Track && i.layer() == Some(0)
    }),
    ("InNetClass('C1') And OnBottomLayer", |i| {
        matches!(i.net, Some(2 | 3)) && i.layer() == Some(LAYERS - 1)
    }),
    ("IsTrack And OnLayer('Core')", |i| {
        i.what == What::Track && i.layer() == Some(1)
    }),
    ("IsPad And Not OnTopLayer", |i| {
        matches!(i.what, What::Pad | What::SmdPad) && i.layer() != Some(0)
    }),
    ("OnMultiLayer", |i| i.layer().is_none()),
    ("IsPad And ExistsOnLayer('Core')", |i| i.what == What::Pad),
    ("Not IsVia And ExistsOnLayer('Bottom Layer')", |i| {
        i.what != What::Via && i.layers.1 == LAYERS - 1
    }),
    // the last ones only on boards without blind vias: there the layers of a via are not known
    ("ExistsOnLayer('Core')", |i| {
        i.layers.0 <= 1 && 1 <= i.layers.1
    }),
    ("InAnyNet And ExistsOnLayer('Bottom Layer')", |i| {
        i.net.is_some() && i.layers.1 == LAYERS - 1
    }),
];

/// A rule of the board: its name, scopes and limits (`max` only for ranges).
struct Limit {
    name: String,
    a: Predicate,
    b: Predicate,
    min: i64,
    max: i64,
}

struct Case {
    board: Board,
    items: Vec<Item>,
    clearance: Vec<Limit>,
    width: Vec<Limit>,
    ring: Vec<Limit>,
    hole: Vec<Limit>,
}

fn limits(
    b: &mut tr_model::BoardBuilder,
    r: &mut Rng,
    word: &str,
    pairs: bool,
    range: ((i64, i64), (i64, i64)),
    kind: fn(i64, i64) -> RuleKind,
) -> Vec<Limit> {
    let stack = b.board().stackup().clone();
    let count = r.below(4) + 1;
    let usable = SCOPES.len() - if b.board().vias_span_all() { 0 } else { 2 };
    (0..count)
        .map(|k| {
            let one = |r: &mut Rng| SCOPES[r.below(usable as u64) as usize];
            let first = one(r);
            let second = if pairs && r.below(3) == 0 {
                one(r)
            } else {
                SCOPES[0]
            };
            let min = r.um(range.0 .0, range.0 .1);
            let max = r.um(range.1 .0, range.1 .1);
            let name = format!("{word}{k}");
            let scope = |t: &str| tr_model::rule_record::parse_scope(t, &stack);
            b.add_rule(
                &name,
                k as u32 + 1,
                scope(first.0),
                scope(second.0),
                kind(min, max),
            );
            Limit {
                name,
                a: first.1,
                b: second.1,
                min,
                max,
            }
        })
        .collect()
}

fn case(seed: u64) -> Case {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut b = Board::builder(LAYERS, 1600 * UM);
    b.outline_rect(Rect::new(p(-50_000, -50_000), p(50_000, 50_000)));
    let nets: Vec<_> = (0..6).map(|k| b.net(&format!("N{k}"))).collect();
    let mut stack = b.board().stackup().clone();
    let with_plane = seed.is_multiple_of(3);
    for e in stack.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            name,
            plane_net,
            ..
        } = e
        {
            if *index == 1 {
                *name = "Core".into();
            }
            if *index == PLANE && with_plane {
                *kind = CopperKind::Plane;
                *plane_net = Some("N5".into());
            }
        }
    }
    b.stackup(stack);
    b.add_diff_pair("D1", nets[0], nets[1]);
    b.add_net_class("C1", vec![nets[2], nets[3]]);
    let comps = [
        b.add_component("U1", "QFN", p(0, 0), 0.0, Side::Top),
        b.add_component("U2", "SOT", p(0, 0), 0.0, Side::Top),
    ];
    b.add_component_class("All Components", vec![], true);
    b.add_component_class("Power", vec!["U2".into()], false);
    b.add_diff_pair_class("Fast", vec!["D1".into()], false);
    b.add_diff_pair_class("Slow", vec![], false);
    let mut items = Vec::new();
    for _ in 0..24 {
        let net = (r.below(8) != 0).then(|| r.below(6) as usize);
        let comp = (r.below(3) == 0).then(|| r.below(2) as usize);
        let at = Point::new(r.um(0, 6000), r.um(0, 6000));
        let n = net.map(|k| nets[k]);
        let c = comp.map(|k| comps[k]);
        items.push(match r.below(5) {
            0 | 1 => {
                let l = [0, 1, LAYERS - 1][r.below(3) as usize];
                let end = Point::new(at.x + r.um(-1500, 1500), at.y + r.um(-1500, 1500));
                let width = r.um(80, 400);
                let id = b.add_track(Layer::Copper(l), at, end, width, n);
                b.track_mut(id).expect("track").component = c;
                Item {
                    id: id.into(),
                    what: What::Track,
                    net,
                    comp,
                    layers: (l, l),
                    land: rod(at, end, width),
                    hole: None,
                    width,
                }
            }
            2 => {
                let hole = r.um(100, 500);
                let land = hole + r.um(20, 500);
                let (from, to) = [(0, LAYERS - 1), (0, 1)][r.below(1 + seed % 2) as usize];
                let id = b.add_via_span(at, land, hole, from, to, n);
                b.via_mut(id).expect("via").component = c;
                Item {
                    id: id.into(),
                    what: What::Via,
                    net,
                    comp,
                    layers: (from, to),
                    land: rod(at, at, land),
                    hole: Some(rod(at, at, hole)),
                    width: hole,
                }
            }
            3 => {
                // a slot along the longer side of an obround land, or a round hole in a round one
                let d = r.um(200, 600);
                let longer = if r.below(2) == 0 { 0 } else { r.um(100, 900) };
                let side = r.um(50, 400);
                let ends = |len: i64| {
                    let h = len / 2;
                    (Point::new(at.x - h, at.y), Point::new(at.x + h, at.y))
                };
                let shape = PadShape::Simple {
                    kind: PadShapeKind::Round,
                    size_x: d + longer + 2 * side,
                    size_y: d + 2 * side,
                    offset: Point::ORIGIN,
                };
                let mut hole = Hole::round(d, true);
                if longer > 0 {
                    hole.kind = HoleKind::Slot {
                        length: d + longer,
                        rotation: 0.0,
                    };
                }
                let id = b.add_th_pad(c, "1", at, shape, hole, n);
                let (e0, e1) = ends(longer);
                Item {
                    id: id.into(),
                    what: What::Pad,
                    net,
                    comp,
                    layers: (0, LAYERS - 1),
                    land: rod(e0, e1, d + 2 * side),
                    hole: Some(rod(e0, e1, d)),
                    width: d,
                }
            }
            _ => {
                let l = [0, LAYERS - 1][r.below(2) as usize];
                let d = r.um(200, 900);
                let id = b.add_smd_pad(c, "1", at, Layer::Copper(l), PadShape::round(d), n);
                Item {
                    id: id.into(),
                    what: What::SmdPad,
                    net,
                    comp,
                    layers: (l, l),
                    land: rod(at, at, d),
                    hole: None,
                    width: 0,
                }
            }
        });
    }
    let none = (0, 1);
    Case {
        clearance: limits(&mut b, &mut r, "C", true, ((50, 900), none), |min, _| {
            RuleKind::Clearance { gap: min }
        }),
        width: limits(
            &mut b,
            &mut r,
            "W",
            false,
            ((80, 250), (250, 400)),
            |min, max| RuleKind::Width {
                width: Range3 {
                    min,
                    preferred: min,
                    max,
                },
            },
        ),
        ring: limits(&mut b, &mut r, "R", false, ((20, 300), none), |min, _| {
            RuleKind::MinAnnularRing { ring: min }
        }),
        hole: limits(
            &mut b,
            &mut r,
            "H",
            false,
            ((100, 300), (300, 600)),
            |min, max| RuleKind::HoleSize { min, max },
        ),
        items,
        board: b.build(),
    }
}

/// (layer or 255, objects) → (rule name, limit); `None` = too close to the limit to say.
type Rows = BTreeMap<(u8, Vec<u64>), Option<(String, i64)>>;

fn first<'a>(rules: &'a [Limit], i: &Item) -> Option<&'a Limit> {
    rules.iter().find(|r| (r.a)(i))
}

fn put(rows: &mut Rows, key: (u8, Vec<u64>), actual: f64, rule: &Limit, limit: i64, over: bool) {
    let short = if over {
        actual - limit as f64
    } else {
        limit as f64 - actual
    };
    if short.abs() <= UNSURE {
        rows.insert(key, None);
    } else if short > 0.0 {
        rows.insert(key, Some((rule.name.clone(), limit)));
    }
}

/// What the four checks must list, by the definitions alone.
fn expected(c: &Case) -> [Rows; 4] {
    let [mut clearance, mut width, mut ring, mut hole] = [(); 4].map(|_| Rows::new());
    let plane = c.board.stackup().entries.iter().any(|e| {
        matches!(
            e,
            StackEntry::Copper {
                kind: CopperKind::Plane,
                ..
            }
        )
    });
    for (k, x) in c.items.iter().enumerate() {
        for y in &c.items[k + 1..] {
            if x.net.is_some() && x.net == y.net {
                continue;
            }
            for l in x.layers.0.max(y.layers.0)..=x.layers.1.min(y.layers.1) {
                // on a plane layer a pad or via is only its plated hole
                let on = |i: &Item| {
                    if plane && l == PLANE {
                        i.hole.unwrap_or(i.land)
                    } else {
                        i.land
                    }
                };
                let hit = |r: &&Limit| (r.a)(x) && (r.b)(y) || (r.a)(y) && (r.b)(x);
                let Some(rule) = c.clearance.iter().find(hit) else {
                    // no rule: the board's own default applies, which these boards do not test
                    clearance.insert((l, vec![x.id.0, y.id.0]), None);
                    continue;
                };
                let actual = gap(&on(x), &on(y));
                let key = (l, vec![x.id.0, y.id.0]);
                put(&mut clearance, key, actual, rule, rule.min, false);
            }
        }
        if x.what == What::Track {
            if let Some(rule) = first(&c.width, x) {
                let key = (x.layers.0, vec![x.id.0]);
                let over = x.width > rule.max;
                let limit = if over { rule.max } else { rule.min };
                put(&mut width, key, x.width as f64, rule, limit, over);
            }
        }
        if let Some(h) = &x.hole {
            if let Some(rule) = first(&c.hole, x) {
                let over = x.width > rule.max;
                let limit = if over { rule.max } else { rule.min };
                let key = (255, vec![x.id.0]);
                put(&mut hole, key, x.width as f64, rule, limit, over);
            }
            // the point of the hole farthest from the axis of the land is at one of its ends
            let reach = point_to_rod(h.a, &x.land).max(point_to_rod(h.b, &x.land)) + h.r;
            for l in x.layers.0..=x.layers.1 {
                if let Some(rule) = first(&c.ring, x) {
                    let key = (l, vec![x.id.0]);
                    put(&mut ring, key, x.land.r - reach, rule, rule.min, false);
                }
            }
        }
    }
    [clearance, width, ring, hole]
}

fn types() -> [(RuleType, ViolationKind); 4] {
    [
        (RuleType::Clearance, ViolationKind::Clearance),
        (RuleType::Width, ViolationKind::Width),
        (RuleType::MinimumAnnularRing, ViolationKind::AnnularRing),
        (RuleType::HoleSize, ViolationKind::HoleSize),
    ]
}

fn listed(found: &[Violation], kind: ViolationKind) -> Rows {
    found
        .iter()
        .filter(|v| v.detail == kind)
        .map(|v| {
            let layer = match v.layer {
                Some(Layer::Copper(l)) if kind != ViolationKind::HoleSize => l,
                _ => 255,
            };
            let mut ids: Vec<u64> = v.objects.iter().map(|o| o.0).collect();
            ids.sort_unstable();
            let limit = v.required.unwrap_or(0);
            ((layer, ids), Some((v.rule_name.clone(), limit)))
        })
        .collect()
}

fn compare(seed: u64, kind: ViolationKind, want: &Rows, got: &Rows) -> usize {
    for (key, w) in want {
        let Some(w) = w else { continue };
        assert_eq!(
            got.get(key),
            Some(&Some(w.clone())),
            "board {seed}: {kind:?} of {key:?}"
        );
    }
    for (key, g) in got {
        assert!(
            want.contains_key(key),
            "board {seed}: {kind:?} of {key:?} listed as {g:?}, but nothing is wrong there"
        );
    }
    want.values().flatten().count()
}

#[test]
fn random_boards_break_the_rules_an_independent_calculation_says() {
    let mut seen = [0usize; 4];
    for seed in 1..=400 {
        let c = case(seed);
        let options = BatchOptions {
            types: types().into_iter().map(|t| t.0).collect(),
            stop_after: 0,
            ..BatchOptions::default()
        };
        let batch = run_batch(&c.board, &options, &AtomicBool::new(false), &mut |_| {});
        let online = OnlineState::new(&c.board, &options.types).violations();
        for (k, want) in expected(&c).iter().enumerate() {
            let kind = types()[k].1;
            seen[k] += compare(seed, kind, want, &listed(&batch.violations, kind));
            compare(seed, kind, want, &listed(&online, kind));
        }
    }
    assert!(
        seen.iter().all(|n| *n > 500),
        "too few violations to mean anything: {seen:?}"
    );
}

/// Two tracks 0.2 mm apart on each outer layer of a two-layer board.
fn two_pairs() -> tr_model::BoardBuilder {
    let mut b = empty_board();
    let (x, y) = (b.net("A"), b.net("B"));
    for l in [0, 1] {
        for (k, net) in [x, y].into_iter().enumerate() {
            let at = 10_000 + 400 * k as i64;
            let (from, to) = (p(10_000, at), p(20_000, at));
            b.add_track(Layer::Copper(l), from, to, 200 * UM, Some(net));
        }
    }
    b
}

type Row = (Option<Layer>, i64, String);

fn both_layers(gap_um: i64, rule: &str) -> Vec<Row> {
    let row = |l| (Some(Layer::Copper(l)), gap_um * UM, rule.to_string());
    vec![row(0), row(1)]
}

/// Layer, required gap and rule name of every clearance violation, and the warnings of the check.
fn clearance_rows(b: &Board) -> (Vec<Row>, Vec<String>) {
    let options = BatchOptions {
        types: [RuleType::Clearance].into_iter().collect(),
        ..BatchOptions::default()
    };
    let r = run_batch(b, &options, &AtomicBool::new(false), &mut |_| {});
    let row = |v: &Violation| (v.layer, v.required.unwrap_or(0), v.rule_name.clone());
    (r.violations.iter().map(row).collect(), r.warnings)
}

#[test]
fn a_clearance_rule_for_the_tracks_of_one_layer_is_checked_on_that_layer() {
    for (text, layer) in [
        ("IsTrack And OnTopLayer", 0),
        ("IsTrack And OnBottomLayer", 1),
        ("IsTrack And OnLayer('Bottom Layer')", 1),
    ] {
        let mut b = two_pairs();
        let gap = |um: i64| RuleKind::Clearance { gap: um * UM };
        b.add_rule("One", 1, Scope::Query(text.into()), Scope::All, gap(500));
        b.add_rule("Rest", 2, Scope::All, Scope::All, gap(100));
        let (rows, _) = clearance_rows(&b.build());
        assert_eq!(
            rows,
            [(Some(Layer::Copper(layer)), 500 * UM, "One".into())],
            "{text}"
        );
    }
}

#[test]
fn the_general_clearance_rule_is_checked_after_a_hundred_special_ones() {
    let mut b = two_pairs();
    for k in 0..100 {
        let scope = Scope::Net(format!("NOT_ON_THE_BOARD_{k}"));
        let kind = RuleKind::Clearance { gap: 50 * UM };
        b.add_rule(&format!("Special {k}"), k + 1, scope, Scope::All, kind);
    }
    let kind = RuleKind::Clearance { gap: 500 * UM };
    b.add_rule("General", 101, Scope::All, Scope::All, kind);
    let (rows, warnings) = clearance_rows(&b.build());
    assert_eq!(rows, both_layers(500, "General"));
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn clearance_rules_past_the_limit_are_reported() {
    let mut b = two_pairs();
    for k in 0..130 {
        let kind = RuleKind::Clearance { gap: 50 * UM };
        b.add_rule(&format!("C{k}"), k + 1, Scope::All, Scope::All, kind);
    }
    let (_, warnings) = clearance_rows(&b.build());
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("130 rules are enabled, only the 128")),
        "{warnings:?}"
    );
}

#[test]
fn a_same_net_clearance_rule_does_not_hide_the_rule_for_different_nets() {
    let mut b = two_pairs();
    let gap = |um: i64| RuleKind::Clearance { gap: um * UM };
    let same = b.add_rule("Same net", 1, Scope::All, Scope::All, gap(50));
    b.rule_mut(same).expect("rule").net_scope = NetScope::SameNet;
    b.add_rule("General", 2, Scope::All, Scope::All, gap(500));
    let (rows, warnings) = clearance_rows(&b.build());
    assert_eq!(rows, both_layers(500, "General"));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("\"Same net\" is for objects of the same net")),
        "{warnings:?}"
    );
}

#[test]
fn a_class_without_a_list_of_members_is_reported_instead_of_guessed() {
    let mut b = two_pairs();
    let c = b.add_component("U1", "QFN", p(0, 0), 0.0, Side::Top);
    let track = b.board().tracks().iter().next().expect("track").id;
    b.track_mut(track).expect("track").component = Some(c);
    b.add_component_class("Inside Board Components", vec![], true);
    let scope = Scope::Query("InComponentClass('Inside Board Components')".into());
    let kind = RuleKind::Clearance { gap: 500 * UM };
    b.add_rule("Inside", 1, scope, Scope::All, kind);
    let (_, warnings) = clearance_rows(&b.build());
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("\"Inside\", scope 1: not evaluated for 2 of")),
        "{warnings:?}"
    );
}

#[test]
fn unlisted_classes_do_not_hide_rules_for_the_other_class_kind() {
    for component_unknown in [true, false] {
        for pattern in ["Inside Board", "Inside*", "*"] {
            for object_scope in [false, true] {
                let mut b = two_pairs();
                let (x, y) = (b.net("A"), b.net("B"));
                b.add_diff_pair("D1", x, y);
                let c = b.add_component("U1", "QFN", p(0, 0), 0.0, Side::Top);
                let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
                for id in &tracks {
                    b.track_mut(*id).expect("track").component = Some(c);
                }
                let function = if component_unknown {
                    b.add_component_class("Inside Board", vec![], true);
                    "InDifferentialPairClass"
                } else {
                    b.add_diff_pair_class("Inside Board", vec![], true);
                    "InComponentClass"
                };
                let prefix = if object_scope { "IsTrack And " } else { "" };
                let text = format!("{prefix}Not {function}('{pattern}')");
                let scope = Scope::Query(text.clone());
                b.add_rule(
                    "Other class kind",
                    1,
                    scope,
                    Scope::All,
                    RuleKind::Clearance { gap: 500 * UM },
                );
                b.add_rule(
                    "Rest",
                    2,
                    Scope::All,
                    Scope::All,
                    RuleKind::Clearance { gap: 100 * UM },
                );
                let board = b.build();
                // The tracks have no classes of the queried kind. Their edge gap is 400 - 200 = 200 um.
                let (rows, warnings) = clearance_rows(&board);
                assert_eq!(rows, both_layers(500, "Other class kind"), "{text}");
                assert!(warnings.is_empty(), "{text}: {warnings:?}");
                let types = [RuleType::Clearance].into_iter().collect();
                let online = OnlineState::new(&board, &types).violations();
                let rows: Vec<_> = online
                    .iter()
                    .map(|v| (v.layer, v.required.unwrap(), v.rule_name.clone()))
                    .collect();
                assert_eq!(rows, both_layers(500, "Other class kind"), "online: {text}");
                for (layer, pair) in tracks.chunks_exact(2).enumerate() {
                    assert_eq!(
                        board.clearance_between(
                            pair[0].into(),
                            pair[1].into(),
                            Layer::Copper(layer as u8)
                        ),
                        500 * UM,
                        "board: {text}"
                    );
                }
            }
        }
    }
}

#[test]
fn acute_angle_rules_use_differential_pair_classes_of_the_net() {
    for scope in [
        Scope::DiffPairClass("Fast".into()),
        Scope::Query("InDifferentialPairClass('Fast')".into()),
        Scope::Query("InDifferentialPairClass('F*')".into()),
        Scope::Query("InDifferentialPairClass('All Differential Pairs')".into()),
    ] {
        let mut b = empty_board();
        let nets = [b.net("P"), b.net("N"), b.net("SPARE")];
        b.add_diff_pair("D1", nets[0], nets[1]);
        b.add_diff_pair_class("Fast", vec!["D1".into()], false);
        b.add_diff_pair_class("All Differential Pairs", vec![], true);
        b.add_component_class("Inside Board", vec![], true);
        b.add_rule(
            "Pair acute",
            1,
            scope.clone(),
            Scope::All,
            RuleKind::AcuteAngle {
                min_angle_deg: 90.0,
                tracks_only: true,
            },
        );
        b.add_rule(
            "Rest",
            2,
            Scope::All,
            Scope::All,
            RuleKind::AcuteAngle {
                min_angle_deg: 30.0,
                tracks_only: true,
            },
        );
        let mut expected = Vec::new();
        for (k, net) in nets.into_iter().enumerate() {
            let x = 10_000 + 20_000 * k as i64;
            let a = b.add_track(
                Layer::Copper(0),
                p(x, 10_000),
                p(x + 10_000, 10_000),
                200 * UM,
                Some(net),
            );
            let z = b.add_track(
                Layer::Copper(0),
                p(x, 10_000),
                p(x + 7_000, 17_000),
                200 * UM,
                Some(net),
            );
            if k < 2 {
                expected.push(vec![ObjectId::from(a), ObjectId::from(z)]);
            }
        }
        let board = b.build();
        let options = BatchOptions {
            types: [RuleType::AcuteAngle].into(),
            ..BatchOptions::default()
        };
        let result = run_batch(&board, &options, &AtomicBool::new(false), &mut |_| {});
        // Vectors (10, 0) and (7, 7) meet at 45 degrees: only the pair's 90-degree rule is broken.
        assert_eq!(result.violations.len(), 2, "{scope:?}: {result:?}");
        assert!(
            result.warnings.is_empty(),
            "{scope:?}: {:?}",
            result.warnings
        );
        for v in &result.violations {
            assert_eq!(v.detail, ViolationKind::AcuteAngle);
            assert_eq!(v.rule_name, "Pair acute");
            assert!(v.message.contains("45.0° < 90.0°"), "{}", v.message);
            assert!(expected.contains(&v.objects), "{:?}", v.objects);
        }
    }
}

#[test]
fn unlisted_pair_classes_remain_unknown_when_evaluating_a_net() {
    let mut b = empty_board();
    let (pos, neg, spare) = (b.net("P"), b.net("N"), b.net("SPARE"));
    b.add_diff_pair("D1", pos, neg);
    b.add_diff_pair_class("Inside Board", vec![], true);
    let facts = BoardFacts::build(b.board());
    for text in [
        "InDifferentialPairClass('Inside Board')",
        "InDifferentialPairClass('Inside*')",
        "Not InDifferentialPairClass('*')",
    ] {
        let expr = tr_model::query::parse(text).expect("valid query");
        for net in [pos, neg] {
            assert_eq!(
                facts.with_net_facts(net, |f| expr.matches(f)),
                None,
                "{text}"
            );
        }
    }
    let expr = tr_model::query::parse("InDifferentialPairClass('*')").expect("valid query");
    assert_eq!(
        facts.with_net_facts(spare, |f| expr.matches(f)),
        Some(false)
    );
    b.add_diff_pair_class("Fast", vec!["D1".into()], false);
    let facts = BoardFacts::build(b.board());
    assert_eq!(facts.with_net_facts(pos, |f| expr.matches(f)), Some(true));
}

/// A through-hole pad of net A 0.2 mm from a track of net B.
#[test]
fn a_rule_for_one_layer_does_not_take_a_pad_on_all_layers() {
    for (text, applies) in [
        ("InNet('A') And OnLayer('Top Layer')", false),
        ("OnLayer('Top Layer') And IsPad", false),
        ("InNet('A') And ExistsOnLayer('Top Layer')", true),
    ] {
        let mut b = empty_board();
        let (x, y) = (b.net("A"), b.net("B"));
        let hole = Hole::round(400 * UM, true);
        let shape = PadShape::round(800 * UM);
        b.add_th_pad(None, "1", p(10_000, 10_000), shape, hole, Some(x));
        let (from, to) = (p(10_700, 5_000), p(10_700, 15_000));
        b.add_track(Layer::Copper(1), from, to, 200 * UM, Some(y));
        let gap = |um: i64| RuleKind::Clearance { gap: um * UM };
        b.add_rule("One", 1, Scope::Query(text.into()), Scope::All, gap(500));
        b.add_rule("Rest", 2, Scope::All, Scope::All, gap(100));
        let (rows, _) = clearance_rows(&b.build());
        assert_eq!(rows.len(), usize::from(applies), "{text}: {rows:?}");
    }
}

/// A blind via elsewhere on the board does not change which layers a through-hole pad is on.
#[test]
fn a_blind_via_does_not_switch_off_the_layer_rules_of_through_hole_pads() {
    for text in [
        "ExistsOnLayer('Top Layer')",
        "IsPad And ExistsOnLayer('Top Layer')",
    ] {
        let mut b = Board::builder(LAYERS, 1600 * UM);
        b.outline_rect(Rect::new(p(0, 0), p(50_000, 50_000)));
        let (x, y) = (b.net("A"), b.net("B"));
        let hole = Hole::round(400 * UM, true);
        let shape = PadShape::round(800 * UM);
        let pad = b.add_th_pad(None, "1", p(10_000, 10_000), shape, hole, Some(x));
        let (from, to) = (p(10_700, 5_000), p(10_700, 15_000));
        let track = b.add_track(Layer::Copper(1), from, to, 200 * UM, Some(y));
        let far = p(30_000, 30_000);
        b.add_via_span(far, 500 * UM, 200 * UM, 0, 1, Some(x));
        let gap = |um: i64| RuleKind::Clearance { gap: um * UM };
        b.add_rule("One", 1, Scope::Query(text.into()), Scope::All, gap(500));
        b.add_rule("Rest", 2, Scope::All, Scope::All, gap(100));
        let board = b.build();
        assert!(!board.vias_span_all());
        let asked = board.clearance_between(pad.into(), track.into(), Layer::Copper(1));
        assert_eq!(asked, 500 * UM, "{text}");
        let (rows, _) = clearance_rows(&board);
        assert_eq!(rows.len(), 1, "{text}: {rows:?}");
    }
}

#[test]
fn the_online_check_follows_a_changed_footprint() {
    let mut b = two_pairs();
    let c = b.add_component("U1", "SOT", p(0, 0), 0.0, Side::Top);
    let track = b.board().tracks().iter().next().expect("track").id;
    b.track_mut(track).expect("track").component = Some(c);
    let gap = |um: i64| RuleKind::Clearance { gap: um * UM };
    let scope = Scope::Query("HasFootprint('QFN')".into());
    b.add_rule("QFN", 1, scope, Scope::All, gap(500));
    b.add_rule("Rest", 2, Scope::All, Scope::All, gap(100));
    b.take_changes();
    let types = [RuleType::Clearance].into_iter().collect();
    let mut online = OnlineState::new(b.board(), &types);
    assert_eq!(online.len(), 0);
    b.component_mut(c).expect("component").footprint = "QFN".into();
    let changes = b.take_changes();
    online.update(b.board(), Some(&changes), &types);
    assert_eq!(online.len(), 1);
}

#[test]
fn the_online_check_follows_changed_classes() {
    for text in [
        "InComponentClass('Power')",
        "InDifferentialPairClass('Fast')",
    ] {
        let mut b = two_pairs();
        let c = b.add_component("U1", "SOT", p(0, 0), 0.0, Side::Top);
        let track = b.board().tracks().iter().next().expect("track").id;
        b.track_mut(track).expect("track").component = Some(c);
        let (x, spare) = (b.net("A"), b.net("SPARE"));
        b.add_diff_pair("D1", x, spare);
        let gap = |um: i64| RuleKind::Clearance { gap: um * UM };
        b.add_rule("One", 1, Scope::Query(text.into()), Scope::All, gap(500));
        b.add_rule("Rest", 2, Scope::All, Scope::All, gap(100));
        b.take_changes();
        let types = [RuleType::Clearance].into_iter().collect();
        let mut online = OnlineState::new(b.board(), &types);
        assert_eq!(online.len(), 0, "{text}");
        b.add_component_class("Power", vec!["U1".into()], false);
        b.add_diff_pair_class("Fast", vec!["D1".into()], false);
        let changes = b.take_changes();
        online.update(b.board(), Some(&changes), &types);
        assert_ne!(online.len(), 0, "{text}");
    }
}

/// A board with a through via of 0.8 mm (hole 0.4 mm) and one of the same size 1 mm beside it, a blind via far away
/// if `blind`.
fn board_of_vias(blind: bool) -> tr_model::BoardBuilder {
    let mut b = Board::builder(LAYERS, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(50_000, 50_000)));
    let net = b.net("A");
    for x in [10_000, 11_000] {
        b.add_via_span(p(x, 10_000), 800 * UM, 400 * UM, 0, 3, Some(net));
    }
    if blind {
        b.add_via_span(p(40_000, 40_000), 1000 * UM, 200 * UM, 0, 1, Some(net));
    }
    b
}

fn checked(b: &Board, types: &[RuleType]) -> (usize, Vec<String>) {
    let options = BatchOptions {
        types: types.iter().cloned().collect(),
        ..BatchOptions::default()
    };
    let r = run_batch(b, &options, &AtomicBool::new(false), &mut |_| {});
    let asks = |w: &String| w.contains("ExistsOnLayer is not evaluated");
    let said = r.warnings.into_iter().filter(asks);
    (r.violations.len(), said.collect())
}

/// With a blind via the rule for vias on one layer is not evaluated: every check that would use it says so, whatever
/// else is ticked, and says it once.
#[test]
fn a_via_rule_that_is_not_evaluated_is_named_by_each_check_that_uses_it() {
    let on = |q: &str| Scope::Query(q.into());
    let strict = "IsVia And ExistsOnLayer('Bottom Layer')";
    let ring = |um: i64| RuleKind::MinAnnularRing { ring: um * UM };
    let holes = |um: i64| RuleKind::HoleToHoleClearance { gap: um * UM };
    let (rings, spacing) = (RuleType::MinimumAnnularRing, RuleType::HoleToHoleClearance);
    for blind in [false, true] {
        let mut b = board_of_vias(blind);
        b.add_rule("Ring strict", 1, on(strict), Scope::All, ring(500));
        b.add_rule("Ring", 2, Scope::All, Scope::All, ring(50));
        // the via is the second object of the pair
        b.add_rule("Holes strict", 1, Scope::All, on(strict), holes(900));
        b.add_rule("Holes", 2, Scope::All, Scope::All, holes(100));
        let gap = RuleKind::Clearance { gap: 100 * UM };
        b.add_rule("Copper", 1, on(strict), Scope::All, gap);
        // never a via: known without its layers
        let pads = on("IsPad And ExistsOnLayer('Bottom Layer')");
        b.add_rule("Pads", 3, pads, Scope::All, ring(700));
        let b = b.build();
        let named = |types: &[RuleType], names: &[&str], found: usize| {
            let (n, said) = checked(&b, types);
            let names = if blind { names } else { &[] };
            assert_eq!(said.len(), names.len(), "{types:?} blind={blind}: {said:?}");
            for name in names {
                let quoted = format!("\"{name}\"");
                assert!(said.iter().any(|w| w.contains(&quoted)), "{said:?}");
            }
            assert_eq!(n, if blind { 0 } else { found }, "{types:?} blind={blind}");
        };
        // two vias on four layers; one pair of holes
        named(std::slice::from_ref(&rings), &["Ring strict"], 8);
        named(std::slice::from_ref(&spacing), &["Holes strict"], 1);
        let both = [RuleType::Clearance, RuleType::MinimumAnnularRing];
        named(&both, &["Copper", "Ring strict"], 8);
        named(&[RuleType::HoleSize], &[], 0);
    }
}

#[test]
fn a_mask_rule_that_is_not_evaluated_for_vias_is_named_by_the_mask_checks() {
    let mut b = board_of_vias(true);
    let scope = Scope::Query("ExistsOnLayer('Bottom Layer')".into());
    let kind = RuleKind::SolderMaskExpansion {
        expansion: 100 * UM,
    };
    b.add_rule("Mask", 1, scope, Scope::All, kind);
    let b = b.build();
    let sliver = RuleType::MinimumSolderMaskSliver;
    assert_eq!(checked(&b, &[sliver]).1.len(), 1);
    assert!(checked(&b, &[RuleType::MinimumAnnularRing]).1.is_empty());
}
