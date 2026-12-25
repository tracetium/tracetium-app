//! Hole To Hole, Board Outline Clearance, Silk To Solder Mask, Silk To Silk and Minimum Solder Mask Sliver against an
//! independent calculation: random boards, every pair of objects measured as convex outlines with round corners, every
//! rule chosen by the predicates below. Nothing here uses the geometry, the query language or the rule look-ups of the
//! check; only the strokes of a text come from the font of the outputs.
use crate::common;

use common::*;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineState, Violation, ViolationKind};
use tr_model::{
    Board, BoardBuilder, ComponentId, Contour, Expansion, Hole, HoleKind, Layer, NetId, ObjectId,
    PadShape, PadShapeKind, Point, RuleKind, RuleType, Scope, Side,
};

const LAYERS: u8 = 4;
/// Results this close to a limit are left out: the tolerances of the checks have tests of their own.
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
    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
    fn place(&mut self) -> Point {
        Point::new(self.um(0, 9000), self.um(0, 9000))
    }
    /// Half of the angles are multiples of 90 degrees.
    fn angle(&mut self) -> f64 {
        if self.one_in(2) {
            90.0 * self.below(4) as f64
        } else {
            self.below(360) as f64
        }
    }
}

type P = (f64, f64);

/// All points within `r` of a point, a segment or a convex polygon.
#[derive(Clone, Debug)]
struct Blob {
    corners: Vec<P>,
    r: f64,
}

impl Blob {
    fn new(points: &[Point], width: i64) -> Blob {
        Blob {
            corners: points.iter().map(|p| (p.x as f64, p.y as f64)).collect(),
            r: width as f64 / 2.0,
        }
    }
    /// A rectangle or an obround (`round`) of size `x` by `y` about `at`, turned by `turn` degrees.
    fn land(at: Point, (x, y): (i64, i64), turn: f64, round: bool) -> Blob {
        let short = if round { x.min(y) } else { 0 };
        let (hx, hy) = ((x - short) as f64 / 2.0, (y - short) as f64 / 2.0);
        let (s, c) = turn.to_radians().sin_cos();
        let corner = |(u, v): P| (at.x as f64 + u * c - v * s, at.y as f64 + u * s + v * c);
        let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)].map(corner);
        Blob {
            corners: corners.to_vec(),
            r: short as f64 / 2.0,
        }
    }
    fn grown(&self, by: i64) -> Blob {
        Blob {
            corners: self.corners.clone(),
            r: self.r + by as f64,
        }
    }
    fn sides(&self) -> impl Iterator<Item = (P, P)> + '_ {
        let n = self.corners.len();
        (0..n).map(move |k| (self.corners[k], self.corners[(k + 1) % n]))
    }
    fn holds(&self, p: P) -> bool {
        self.corners.len() > 2 && inside(p, self.sides())
    }
}

/// Even-odd: is `p` inside the closed line?
fn inside(p: P, line: impl Iterator<Item = (P, P)>) -> bool {
    line.filter(|(a, b)| {
        (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0)
    })
    .count()
        % 2
        == 1
}

fn point_to_side(p: P, (a, b): (P, P)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

fn side_to_side(x: (P, P), y: (P, P)) -> f64 {
    let turn = |p: P, (a, b): (P, P)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    if turn(x.0, y) * turn(x.1, y) < 0.0 && turn(y.0, x) * turn(y.1, x) < 0.0 {
        return 0.0;
    }
    point_to_side(x.0, y)
        .min(point_to_side(x.1, y))
        .min(point_to_side(y.0, x))
        .min(point_to_side(y.1, x))
}

/// The gap between two blobs, 0 when they touch.
fn gap(x: &Blob, y: &Blob) -> f64 {
    if x.holds(y.corners[0]) || y.holds(x.corners[0]) {
        return 0.0;
    }
    let sides = x.sides().flat_map(|a| y.sides().map(move |b| (a, b)));
    let nearest = sides
        .map(|(a, b)| side_to_side(a, b))
        .fold(f64::MAX, f64::min);
    (nearest - x.r - y.r).max(0.0)
}

fn gap_of_all(x: &[Blob], y: &[Blob]) -> f64 {
    let pairs = x.iter().flat_map(|a| y.iter().map(move |b| gap(a, b)));
    pairs.fold(f64::MAX, f64::min)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Track,
    Via,
    Pad,
    SmdPad,
    Fill,
    Text,
}

/// One object as this test sees it.
#[derive(Debug)]
struct Item {
    id: ObjectId,
    what: What,
    net: Option<usize>,
    /// 0 = U1, 1 = U2.
    comp: Option<usize>,
    /// Copper with the copper layers it is on.
    copper: Option<(Blob, u8, u8)>,
    /// Hole with the copper layers it goes through.
    hole: Option<(Blob, u8, u8)>,
    /// Ink on the silkscreen of a side.
    ink: Option<(Side, Vec<Blob>)>,
    /// Openings of the solder mask, each with the copper in it.
    open: Vec<(Side, Blob, Option<Blob>)>,
}

type Predicate = fn(&Item) -> bool;

/// Scope texts and what they mean: nets 0 and 1 are the pair D1, nets 2 and 3 the class C1, component 0 is U1 with the
/// footprint QFN.
const SCOPES: &[(&str, Predicate)] = &[
    ("All", |_| true),
    ("InNet('N2')", |i| i.net == Some(2)),
    ("InNetClass('C1')", |i| matches!(i.net, Some(2 | 3))),
    ("InDifferentialPair('D1')", |i| matches!(i.net, Some(0 | 1))),
    ("InAnyDifferentialPair", |i| matches!(i.net, Some(0 | 1))),
    ("InComponent('U1')", |i| i.comp == Some(0)),
    ("InAnyComponent", |i| i.comp.is_some()),
    ("HasFootprint('QFN')", |i| i.comp == Some(0)),
    ("IsVia", |i| i.what == What::Via),
    ("IsPad", |i| matches!(i.what, What::Pad | What::SmdPad)),
    ("IsTrack Or IsSMDPad", |i| {
        matches!(i.what, What::SmdPad | What::Track)
    }),
    ("InAnyComponent And Not IsPad", |i| {
        i.comp.is_some() && !matches!(i.what, What::Pad | What::SmdPad)
    }),
    ("InDifferentialPair('D1') And IsVia", |i| {
        matches!(i.net, Some(0 | 1)) && i.what == What::Via
    }),
];

struct Limit {
    name: String,
    a: Predicate,
    b: Predicate,
    min: i64,
    /// Silk To Solder Mask: measured to the copper in the opening.
    exposed: bool,
}

const TYPES: [(RuleType, ViolationKind); 5] = [
    (RuleType::HoleToHoleClearance, ViolationKind::HoleToHole),
    (RuleType::BoardOutlineClearance, ViolationKind::BoardEdge),
    (
        RuleType::SilkToSolderMaskClearance,
        ViolationKind::SilkToMask,
    ),
    (RuleType::SilkToSilkClearance, ViolationKind::SilkToSilk),
    (RuleType::MinimumSolderMaskSliver, ViolationKind::MaskSliver),
];

fn rule_kind(check: usize, gap: i64) -> RuleKind {
    match check {
        0 => RuleKind::HoleToHoleClearance { gap },
        1 => RuleKind::BoardOutlineClearance { gap },
        2 => RuleKind::SilkToSolderMask { gap },
        3 => RuleKind::SilkToSilk { gap },
        _ => RuleKind::MinSolderMaskSliver { width: gap },
    }
}

fn limits(b: &mut BoardBuilder, r: &mut Rng, check: usize) -> Vec<Limit> {
    let stack = b.board().stackup().clone();
    let (from, to) = [(100, 900), (100, 900), (50, 500), (50, 500), (50, 400)][check];
    (0..r.below(4) + 1)
        .map(|k| {
            let one = |r: &mut Rng| SCOPES[r.below(SCOPES.len() as u64) as usize];
            let first = one(r);
            // the board edge is no object: such a rule has one scope
            let second = if check != 1 && r.one_in(3) {
                one(r)
            } else {
                SCOPES[0]
            };
            let min = r.um(from, to);
            let name = format!("{}{k}", ["H", "E", "M", "S", "W"][check]);
            let scope = |t: &str| tr_model::rule_record::parse_scope(t, &stack);
            let kind = rule_kind(check, min);
            let id = b.add_rule(&name, k as u32 + 1, scope(first.0), scope(second.0), kind);
            let exposed = check == 2 && r.one_in(2);
            if exposed {
                let raw = ("CLEARANCETOEXPOSEDCOPPER".into(), "TRUE".into());
                b.rule_mut(id).expect("rule").raw.push(raw);
            }
            Limit {
                name,
                a: first.1,
                b: second.1,
                min,
                exposed,
            }
        })
        .collect()
}

struct Case {
    board: Board,
    items: Vec<Item>,
    outline: Vec<P>,
    cutout: Option<Blob>,
    rules: Vec<Vec<Limit>>,
}

fn copper_side(l: u8) -> Option<Side> {
    match l {
        0 => Some(Side::Top),
        l if l == LAYERS - 1 => Some(Side::Bottom),
        _ => None,
    }
}

/// Where a random object belongs: net and component, by number and as the board knows them.
struct Owner {
    net: Option<usize>,
    comp: Option<usize>,
    n: Option<NetId>,
    c: Option<ComponentId>,
}

fn blank(id: ObjectId, what: What, o: &Owner) -> Item {
    Item {
        id,
        what,
        net: o.net,
        comp: o.comp,
        copper: None,
        hole: None,
        ink: None,
        open: Vec::new(),
    }
}

/// A track or a fill on copper, on the silkscreen or on the solder mask.
fn drawn(b: &mut BoardBuilder, r: &mut Rng, o: &Owner) -> Item {
    let side = [Side::Top, Side::Bottom][r.below(2) as usize];
    let l = r.below(LAYERS as u64) as u8;
    let on = r.below(5);
    let layer = match on {
        0 | 1 => Layer::Copper(l),
        2 | 3 => Layer::Overlay(side),
        _ => Layer::SolderMask(side),
    };
    let n = o.n.filter(|_| on < 2);
    let at = r.place();
    let (mut item, blob) = if r.one_in(3) {
        let (x, y) = (r.um(200, 1500), r.um(200, 1500));
        let corner = Point::new(at.x + x, at.y + y);
        let turn = r.angle();
        let id = b.add_fill(layer, at, corner, turn, n);
        b.fill_mut(id).expect("fill").component = o.c;
        let middle = Point::new(at.x + x / 2, at.y + y / 2);
        let blob = Blob::land(middle, (x, y), turn, false);
        (blank(id.into(), What::Fill, o), blob)
    } else {
        let end = Point::new(at.x + r.um(-1500, 1500), at.y + r.um(-1500, 1500));
        let width = r.um(80, 400);
        let id = b.add_track(layer, at, end, width, n);
        b.track_mut(id).expect("track").component = o.c;
        let blob = Blob::new(&[at, end], width);
        (blank(id.into(), What::Track, o), blob)
    };
    match on {
        0 | 1 => item.copper = Some((blob, l, l)),
        2 | 3 => {
            item.ink = Some((side, vec![blob]));
            item.net = None;
        }
        _ => {
            item.open = vec![(side, blob, None)];
            item.net = None;
        }
    }
    item
}

fn text(b: &mut BoardBuilder, r: &mut Rng, o: &Owner) -> Item {
    let side = [Side::Top, Side::Bottom][r.below(2) as usize];
    let (at, height) = (r.place(), r.um(500, 1500));
    let id = b.add_text(Layer::Overlay(side), at, height, "R7");
    let t = b.text_mut(id).expect("text");
    t.component = o.c;
    t.rotation = r.angle();
    t.mirrored = side == Side::Bottom;
    let nm = |v: i64| v / tr_model::units::UNITS_PER_NM;
    let laid = tr_out::font::layout(
        "R7",
        tr_out::geom::Pt {
            x: nm(at.x),
            y: nm(at.y),
        },
        nm(height),
        nm(t.stroke_width),
        t.rotation,
        t.mirrored,
    );
    let um = tr_model::units::UNITS_PER_NM;
    let point = |p: &tr_out::geom::Pt| Point::new(p.x * um, p.y * um);
    let mut ink = Vec::new();
    for line in &laid.strokes {
        let points: Vec<Point> = line.iter().map(point).collect();
        ink.extend(points.windows(2).map(|w| Blob::new(w, t.stroke_width)));
    }
    let mut item = blank(id.into(), What::Text, o);
    item.net = None;
    item.ink = Some((side, ink));
    item
}

/// Mask setting of a land and the growth it means (`None` = closed).
fn mask(r: &mut Rng, by_rule: i64) -> (Expansion, Option<i64>) {
    match r.below(4) {
        0 => (Expansion::None, None),
        1 => {
            let v = r.um(0, 200);
            (Expansion::Manual(v), Some(v))
        }
        _ => (Expansion::FromRules, Some(by_rule)),
    }
}

fn via(b: &mut BoardBuilder, r: &mut Rng, o: &Owner, by_rule: i64) -> Item {
    let (at, hole) = (r.place(), r.um(100, 500));
    let land = hole + r.um(50, 500);
    let (from, to) = [(0, LAYERS - 1), (0, 1), (1, 2), (2, LAYERS - 1)][r.below(4) as usize];
    let id = b.add_via_span(at, land, hole, from, to, o.n);
    let (setting, grow) = mask(r, by_rule);
    let v = b.via_mut(id).expect("via");
    v.component = o.c;
    v.solder_mask = setting;
    let mut item = blank(id.into(), What::Via, o);
    let copper = Blob::new(&[at], land);
    for (l, side) in [(from, Side::Top), (to, Side::Bottom)] {
        if let (Some(grow), true) = (grow, copper_side(l) == Some(side)) {
            item.open
                .push((side, copper.grown(grow), Some(copper.clone())));
        }
    }
    item.copper = Some((copper, from, to));
    item.hole = Some((Blob::new(&[at], hole), from, to));
    item
}

fn pad(b: &mut BoardBuilder, r: &mut Rng, o: &Owner, by_rule: i64) -> Item {
    let (at, turn) = (r.place(), r.angle());
    let (d, longer, side) = (r.um(200, 600), r.um(0, 900), r.um(50, 400));
    let size = (d + longer + 2 * side, d + 2 * side);
    let round = r.one_in(2);
    let shape = PadShape::Simple {
        kind: [PadShapeKind::Rect, PadShapeKind::Round][usize::from(round)],
        size_x: size.0,
        size_y: size.1,
        offset: Point::ORIGIN,
    };
    let land = Blob::land(at, size, turn, round);
    let (setting, grow) = mask(r, by_rule);
    let surface = r.one_in(2).then(|| [0, LAYERS - 1][r.below(2) as usize]);
    let (id, mut item) = if let Some(l) = surface {
        let id = b.add_smd_pad(o.c, "1", at, Layer::Copper(l), shape, o.n);
        let mut item = blank(id.into(), What::SmdPad, o);
        item.copper = Some((land.clone(), l, l));
        (id, item)
    } else {
        let mut hole = Hole::round(d, !r.one_in(4));
        let bore = match r.below(3) {
            0 => {
                hole.kind = HoleKind::Slot {
                    length: d + longer,
                    rotation: 0.0,
                };
                Blob::land(at, (d + longer, d), turn, true)
            }
            1 => {
                hole.kind = HoleKind::Square;
                Blob::land(at, (d, d), turn, false)
            }
            _ => Blob::new(&[at], d),
        };
        let id = b.add_th_pad(o.c, "1", at, shape, hole, o.n);
        let mut item = blank(id.into(), What::Pad, o);
        item.copper = Some((land.clone(), 0, LAYERS - 1));
        item.hole = Some((bore, 0, LAYERS - 1));
        (id, item)
    };
    let p = b.pad_mut(id).expect("pad");
    p.rotation = turn;
    p.solder_mask = setting;
    let (_, from, to) = item.copper.clone().expect("land");
    for l in [from, to].into_iter().take(1 + usize::from(from != to)) {
        if let (Some(grow), Some(side)) = (grow, copper_side(l)) {
            item.open.push((side, land.grown(grow), Some(land.clone())));
        }
    }
    item
}

fn case(seed: u64) -> Case {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut b = Board::builder(LAYERS, 1600 * UM);
    // an L-shaped board: objects lie on it, across its edges and beside it
    let outline = [
        p(500, 500),
        p(8500, 700),
        p(8300, 5000),
        p(5000, 5200),
        p(4800, 8400),
        p(700, 8200),
    ];
    b.outline(Contour::from_points(outline));
    let cutout = r.one_in(2).then(|| {
        let at = p(2500, 2500);
        let (x, y) = (r.um(300, 1800), r.um(300, 1800));
        let points =
            [(-x, -y), (x, -y), (x, y), (-x, y)].map(|(u, v)| Point::new(at.x + u, at.y + v));
        b.add_cutout(Contour::from_points(points));
        Blob::new(&points, 0)
    });
    let nets: Vec<_> = (0..6).map(|k| b.net(&format!("N{k}"))).collect();
    b.add_diff_pair("D1", nets[0], nets[1]);
    b.add_net_class("C1", vec![nets[2], nets[3]]);
    let comps = [
        b.add_component("U1", "QFN", p(0, 0), 0.0, Side::Top),
        b.add_component("U2", "SOT", p(0, 0), 0.0, Side::Top),
    ];
    let by_rule = r.um(0, 150);
    let kind = RuleKind::SolderMaskExpansion { expansion: by_rule };
    b.add_rule("Mask", 1, Scope::All, Scope::All, kind);
    let mut items = Vec::new();
    for _ in 0..30 {
        let net = (!r.one_in(8)).then(|| r.below(6) as usize);
        let comp = r.one_in(3).then(|| r.below(2) as usize);
        let o = Owner {
            net,
            comp,
            n: net.map(|k| nets[k]),
            c: comp.map(|k| comps[k]),
        };
        items.push(match r.below(10) {
            0..=2 => drawn(&mut b, &mut r, &o),
            3..=5 => text(&mut b, &mut r, &o),
            6 | 7 => via(&mut b, &mut r, &o, by_rule),
            _ => pad(&mut b, &mut r, &o, by_rule),
        });
    }
    let rules = (0..TYPES.len())
        .map(|k| limits(&mut b, &mut r, k))
        .collect();
    Case {
        rules,
        outline: outline.iter().map(|q| (q.x as f64, q.y as f64)).collect(),
        cutout,
        items,
        board: b.build(),
    }
}

/// (where, objects) → (rule name, limit, distance); `None` = too close to the limit to say.
type Rows = BTreeMap<(String, Vec<u64>), Option<(String, i64, f64)>>;

fn put(rows: &mut Rows, key: (String, Vec<u64>), actual: f64, rule: &Limit) {
    let short = rule.min as f64 - actual;
    if short.abs() <= UNSURE {
        rows.insert(key, None);
    } else if short > 0.0 {
        rows.insert(key, Some((rule.name.clone(), rule.min, actual)));
    }
}

fn pair_rule<'a>(rules: &'a [Limit], x: &Item, y: &Item) -> Option<&'a Limit> {
    let hit = |r: &&Limit| (r.a)(x) && (r.b)(y) || (r.a)(y) && (r.b)(x);
    rules.iter().find(hit)
}

fn copper_name(l: u8) -> String {
    format!("{:?}", Some(Layer::Copper(l)))
}

fn hole_pair(c: &Case, x: &Item, y: &Item, rows: &mut Rows) {
    let (Some((hx, fx, tx)), Some((hy, fy, ty))) = (&x.hole, &y.hole) else {
        return;
    };
    // holes that share no insulation between two copper layers never meet
    if fx.max(fy) >= tx.min(ty) {
        return;
    }
    if let Some(rule) = pair_rule(&c.rules[0], x, y) {
        let key = (String::new(), vec![x.id.0, y.id.0]);
        put(rows, key, gap(hx, hy), rule);
    }
}

fn edges(c: &Case, x: &Item, rows: &mut Rows) {
    let Some((copper, from, to)) = &x.copper else {
        return;
    };
    let n = c.outline.len();
    let outline = || (0..n).map(|k| (c.outline[k], c.outline[(k + 1) % n]));
    let to_line = |(a, b): (P, P)| {
        let corners = vec![a, b];
        gap(copper, &Blob { corners, r: 0.0 })
    };
    let nearest = outline().map(to_line).fold(f64::MAX, f64::min);
    let from_outline = if inside(copper.corners[0], outline()) {
        nearest
    } else {
        0.0
    };
    let from_cutout = c.cutout.as_ref().map(|cut| gap(copper, cut));
    let rule = c.rules[1].iter().find(|r| (r.a)(x));
    for (word, d) in [("outline", Some(from_outline)), ("cut-out", from_cutout)] {
        let Some(d) = d else { continue };
        for l in *from..=*to {
            let key = (format!("{word} {}", copper_name(l)), vec![x.id.0]);
            match rule {
                Some(rule) => put(rows, key, d, rule),
                // copper across the edge is reported without a rule too, which these boards do not test
                None if d <= UNSURE => {
                    rows.insert(key, None);
                }
                None => {}
            }
        }
    }
}

fn silk_pair(c: &Case, x: &Item, y: &Item, rows: &mut [Rows; 5]) {
    for (s, o) in [(x, y), (y, x)] {
        let Some((side, ink)) = &s.ink else { continue };
        let Some(rule) = pair_rule(&c.rules[2], s, o) else {
            continue;
        };
        for (_, opening, copper) in o.open.iter().filter(|q| q.0 == *side) {
            let target = if rule.exposed {
                copper.as_ref()
            } else {
                Some(opening)
            };
            if let Some(target) = target {
                let key = (format!("{side:?}"), vec![s.id.0, o.id.0]);
                let d = gap_of_all(ink, std::slice::from_ref(target));
                put(&mut rows[2], key, d, rule);
            }
        }
    }
    if let (Some((sx, ix)), Some((sy, iy))) = (&x.ink, &y.ink) {
        let with_text = x.what == What::Text || y.what == What::Text;
        if let (true, true, Some(rule)) = (sx == sy, with_text, pair_rule(&c.rules[3], x, y)) {
            let key = (format!("{sx:?}"), vec![x.id.0, y.id.0]);
            put(&mut rows[3], key, gap_of_all(ix, iy), rule);
        }
    }
}

fn sliver_pair(c: &Case, x: &Item, y: &Item, rows: &mut Rows) {
    let Some(rule) = pair_rule(&c.rules[4], x, y) else {
        return;
    };
    for (side, a, _) in &x.open {
        for (_, b, _) in y.open.iter().filter(|q| q.0 == *side) {
            let key = (format!("{side:?}"), vec![x.id.0, y.id.0]);
            let d = gap(a, b);
            // openings that touch are one opening
            if d > UNSURE {
                put(rows, key, d, rule);
            } else if d > 0.0 {
                rows.insert(key, None);
            }
        }
    }
}

/// Does the strip of width `strip` between two openings belong to one joined opening (measured in RefEDA)? One of the
/// two objects is a pad or via, and a fill or track on the mask layer touches both; or it touches one and ends closer
/// to the other, where it has a row of its own in `rows`. `None` = too close to say.
fn joined(c: &Case, rows: &Rows, (side, ids): &(String, Vec<u64>), strip: f64) -> Option<bool> {
    let opening = |i: &Item| {
        let on = i.open.iter().find(|o| format!("{:?}", o.0) == *side);
        on.map(|o| o.1.clone())
    };
    let is_land = |i: &Item| matches!(i.what, What::Via | What::Pad | What::SmdPad);
    let pair = [0, 1].map(|k| c.items.iter().find(|i| i.id.0 == ids[k]).expect("item"));
    let ends = pair.map(|i| opening(i).expect("opening"));
    if !pair.iter().any(|i| is_land(i)) {
        return Some(false);
    }
    let mut answer = Some(false);
    let others = c
        .items
        .iter()
        .filter(|z| !is_land(z) && !ids.contains(&z.id.0));
    for (z, third) in others.filter_map(|z| Some((z, opening(z)?))) {
        for (k, l) in [(0, 1), (1, 0)] {
            let (near, far) = (gap(&third, &ends[k]), gap(&third, &ends[l]));
            if near > UNSURE || far >= strip + UNSURE {
                continue;
            }
            let row = rows.get(&(side.clone(), sorted(vec![z.id.0, ids[l]])));
            if near == 0.0 && (far == 0.0 || far < strip - UNSURE && matches!(row, Some(Some(_)))) {
                return Some(true);
            }
            if far <= UNSURE || row.is_some() {
                answer = None;
            }
        }
    }
    answer
}

/// What the checks must list, by the definitions alone.
fn expected(c: &Case) -> [Rows; 5] {
    let mut rows = [(); 5].map(|_| Rows::new());
    for (k, x) in c.items.iter().enumerate() {
        edges(c, x, &mut rows[1]);
        for y in &c.items[k + 1..] {
            hole_pair(c, x, y, &mut rows[0]);
            silk_pair(c, x, y, &mut rows);
            sliver_pair(c, x, y, &mut rows[4]);
        }
    }
    for r in &mut rows {
        *r = std::mem::take(r)
            .into_iter()
            .map(|((at, ids), v)| ((at, sorted(ids)), v))
            .collect();
    }
    let all = rows[4].clone();
    rows[4].retain(|key, row| {
        let strip = row.as_ref().map(|r| r.2);
        match strip.map_or(Some(false), |d| joined(c, &all, key, d)) {
            Some(joined) => !joined,
            None => {
                *row = None;
                true
            }
        }
    });
    rows
}

fn sorted(mut ids: Vec<u64>) -> Vec<u64> {
    ids.sort_unstable();
    ids
}

fn listed(found: &[Violation], kind: ViolationKind) -> Rows {
    let place = |v: &Violation| match (kind, v.layer) {
        (ViolationKind::HoleToHole, _) => String::new(),
        (ViolationKind::BoardEdge, l) => {
            let word = if v.message.contains("cut-out") {
                "cut-out"
            } else {
                "outline"
            };
            format!("{word} {l:?}")
        }
        (_, Some(Layer::Overlay(s) | Layer::SolderMask(s))) => format!("{s:?}"),
        (_, l) => format!("{l:?}"),
    };
    let row = |v: &Violation| {
        let ids = sorted(v.objects.iter().map(|o| o.0).collect());
        let limit = v.required.unwrap_or(0);
        let actual = v.actual.unwrap_or(-1) as f64;
        ((place(v), ids), Some((v.rule_name.clone(), limit, actual)))
    };
    found.iter().filter(|v| v.detail == kind).map(row).collect()
}

/// Differences between what is expected and what a check listed; and how many violations were expected.
fn compare(what: &str, want: &Rows, got: &Rows) -> (Vec<String>, usize) {
    let mut wrong = Vec::new();
    for (key, w) in want {
        let Some(w) = w else { continue };
        let same = |g: &(String, i64, f64)| g.0 == w.0 && g.1 == w.1 && (g.2 - w.2).abs() <= UNSURE;
        let g = got.get(key).and_then(Option::as_ref);
        if !g.is_some_and(same) {
            wrong.push(format!("{what} {key:?}: expected {w:?}, listed {g:?}"));
        }
    }
    for (key, g) in got.iter().filter(|(key, _)| !want.contains_key(*key)) {
        wrong.push(format!(
            "{what} {key:?}: {g:?} listed, but nothing is wrong there"
        ));
    }
    (wrong, want.values().flatten().count())
}

#[test]
fn random_boards_break_the_spacing_rules_an_independent_calculation_says() {
    let mut seen = [0usize; 5];
    let mut wrong = Vec::new();
    for seed in 1..=600 {
        let c = case(seed);
        let options = BatchOptions {
            types: TYPES.iter().map(|t| t.0.clone()).collect(),
            stop_after: 0,
            ..BatchOptions::default()
        };
        let batch = run_batch(&c.board, &options, &AtomicBool::new(false), &mut |_| {});
        let online = OnlineState::new(&c.board, &options.types).violations();
        for (k, want) in expected(&c).iter().enumerate() {
            let kind = TYPES[k].1;
            let what = format!("board {seed}: {kind:?}");
            let (w, n) = compare(&what, want, &listed(&batch.violations, kind));
            wrong.extend(w);
            seen[k] += n;
            // the sliver check is a batch check only
            if kind != ViolationKind::MaskSliver {
                let what = format!("online, {what}");
                wrong.extend(compare(&what, want, &listed(&online, kind)).0);
            }
        }
    }
    let first = wrong
        .iter()
        .take(20)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(wrong.is_empty(), "{} differences:\n{first}", wrong.len());
    assert!(
        seen.iter().all(|n| *n > 200),
        "too few violations to mean anything: {seen:?}"
    );
}

/// Pours ask for the edge clearance of their net: a rule for its differential pair is theirs too.
#[test]
fn a_board_edge_rule_for_a_pair_is_taken_by_the_pours_of_its_nets() {
    let mut b = empty_board();
    let [x, y, z] = ["A", "B", "C"].map(|n| b.net(n));
    b.add_diff_pair("D1", x, y);
    let scope = Scope::Query("InDifferentialPair('D1')".into());
    let gap = |um: i64| RuleKind::BoardOutlineClearance { gap: um * UM };
    b.add_rule("Pair", 1, scope, Scope::All, gap(700));
    b.add_rule("Rest", 2, Scope::All, Scope::All, gap(300));
    let board = b.build();
    let asked = [x, y, z].map(|n| {
        let layer = Layer::Copper(0);
        tr_geom::model::edge_clearance_for(&board, Some(n), layer, Some("Polygon"))
            .outline
            .map(|g| g / UM)
    });
    assert_eq!(asked, [700, 700, 300].map(Some));
}
