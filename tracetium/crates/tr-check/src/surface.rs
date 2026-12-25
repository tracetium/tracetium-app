//! More batch checks (spec Q-052 phase 2): the board-surface family – Silk To Solder Mask Clearance, Silk To Silk
//! Clearance, Minimum Solder Mask Sliver, the silkscreen and texts in Board Outline Clearance – and Component Clearance.
//!
//! Silkscreen objects, solder-mask openings and component bodies become distance cores of tr-geom
//! ([`tr_geom::dist::Core`]) on a coarse grid; every check is a scan over near pairs. What each check measures is
//! written at its function. The definitions come from the reference documentation text only (no oracle run): parity
//! of the thresholds is UNVERIFIED.
//!
//! Text ink: what the outputs draw – the stroke font of tr-out ([`tr_out::font`]) for a stroke text, the glyph
//! outlines of the installed face ([`tr_out::ttfont`]) for a TrueType text (the stroke glyphs when the face is not
//! installed); a barcode text is not measured, an inverted text's knock-out box is not ink.

use crate::batch::Ctx;
use crate::copper_text::BoardTexts;
use crate::violation::{mm_pair, Violation, ViolationKind};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_geom::check::EDGE_SLACK;
use tr_geom::dist::{core_distance, core_of, core_witness, Core, CoreKind};
use tr_geom::model::{EdgeChecker, TextGeom, TextGeometry};
use tr_geom::shape::{BBox, Pt, Shape};
use tr_model::edge_clearance::{edge_gaps, has_edge_matrix};
use tr_model::{
    Board, ComponentId, Coord, Layer, ObjKind, ObjectId, PadShape, PadShapeKind, RuleKind,
    RuleType, Side,
};

const TOL: Coord = tr_model::units::UNITS_PER_UM;
const CELL: Coord = 2 * tr_model::units::UNITS_PER_MM;
const BIG: i64 = 256;

/// The geometry of board objects on a coarse grid, per object id: which objects are near a box. Objects can be
/// taken out and put back, so the online check keeps one of these current edit by edit.
#[derive(Default)]
pub(crate) struct Set {
    items: BTreeMap<u64, Vec<Item>>,
    cells: HashMap<(i64, i64), Vec<u64>>,
    /// Objects with an item that covers too many cells: always candidates.
    big: BTreeSet<u64>,
}

fn cells_of(bb: BBox) -> Option<impl Iterator<Item = (i64, i64)>> {
    let (x0, x1) = (bb.min.x.div_euclid(CELL), bb.max.x.div_euclid(CELL));
    let (y0, y1) = (bb.min.y.div_euclid(CELL), bb.max.y.div_euclid(CELL));
    ((x1 - x0 + 1) * (y1 - y0 + 1) <= BIG)
        .then(move || (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y))))
}

impl Set {
    fn insert(&mut self, it: Item) {
        match cells_of(it.bb) {
            None => drop(self.big.insert(it.id)),
            Some(cells) => {
                for c in cells {
                    let v = self.cells.entry(c).or_default();
                    if !v.contains(&it.id) {
                        v.push(it.id);
                    }
                }
            }
        }
        self.items.entry(it.id).or_default().push(it);
    }
    fn extend(&mut self, items: impl IntoIterator<Item = Item>) {
        for it in items {
            self.insert(it);
        }
    }
    fn remove(&mut self, id: u64) {
        for it in self.items.remove(&id).into_iter().flatten() {
            for c in cells_of(it.bb).into_iter().flatten() {
                if let Some(v) = self.cells.get_mut(&c) {
                    v.retain(|x| *x != id);
                    if v.is_empty() {
                        self.cells.remove(&c);
                    }
                }
            }
        }
        self.big.remove(&id);
    }
    /// The objects with an item near the box.
    fn near(&self, bb: BBox) -> BTreeSet<u64> {
        let mut out = self.big.clone();
        let xs = bb.min.x.div_euclid(CELL)..=bb.max.x.div_euclid(CELL);
        let ys = bb.min.y.div_euclid(CELL)..=bb.max.y.div_euclid(CELL);
        // a box over more cells than are filled (a limit as large as the board): the filled ones alone
        if (xs.end() - xs.start() + 1) * (ys.end() - ys.start() + 1) > self.cells.len() as i64 {
            for ((x, y), v) in &self.cells {
                if xs.contains(x) && ys.contains(y) {
                    out.extend(v);
                }
            }
            return out;
        }
        for x in xs {
            for y in ys.clone() {
                out.extend(self.cells.get(&(x, y)).into_iter().flatten());
            }
        }
        out
    }
    fn of(&self, id: u64) -> &[Item] {
        self.items.get(&id).map_or(&[], Vec::as_slice)
    }
    /// The objects to start a scan from: all of them, or those of `focus` that are here.
    fn ids<'a>(&'a self, focus: Option<&'a BTreeSet<u64>>) -> Box<dyn Iterator<Item = u64> + 'a> {
        match focus {
            None => Box::new(self.items.keys().copied()),
            Some(f) => Box::new(f.iter().copied().filter(|id| self.items.contains_key(id))),
        }
    }
}

/// One piece of geometry of a board object (a text has one item per stroke, a component one per body).
pub(crate) struct Item {
    pub(crate) id: u64,
    pub(crate) core: Core,
    pub(crate) bb: BBox,
    /// The object is a text.
    text: bool,
    /// Mask openings: the copper that shows through the opening (`None`: an opening drawn on the mask layer).
    exposed: Option<Core>,
    /// Component bodies: the heights the body spans above the board.
    z: (Coord, Coord),
}

fn item(id: u64, core: Core) -> Item {
    let bb = core.bbox();
    Item {
        id,
        core,
        bb,
        text: false,
        exposed: None,
        z: (0, 0),
    }
}

fn tol() -> Coord {
    tr_geom::model::CONTOUR_TOL
}

fn arc_shape(a: &tr_model::Arc) -> Shape {
    let mut sweep = tr_model::units::norm_deg(a.end_angle - a.start_angle);
    if sweep == 0.0 {
        sweep = 360.0;
    }
    Shape::Arc {
        c: a.center,
        radius: a.radius,
        start_deg: a.start_angle,
        sweep_deg: sweep,
        hw: a.width / 2,
    }
}

fn track_item(t: &tr_model::Track) -> Item {
    let s = Shape::Capsule {
        a: t.start,
        b: t.end,
        hw: t.width / 2,
    };
    item(t.id.0, core_of(&s, tol()))
}

fn fill_item(f: &tr_model::Fill) -> Option<Item> {
    let ring = tr_geom::model::ring_of(&f.contour(), tol());
    Core::area_chunked(vec![vec![ring]]).map(|core| item(f.id.0, core))
}

pub(crate) fn region_item(r: &tr_model::Region) -> Item {
    let p = tr_geom::model::poly_of(&r.shape, tol());
    item(r.id.0, core_of(&Shape::Polygon(p), tol()))
}

/// The drawn primitives (tracks, arcs, fills, regions) of `layer` as items.
pub(crate) fn drawn(b: &Board, layer: Layer) -> Vec<Item> {
    let mut out = Vec::new();
    for t in b
        .tracks()
        .iter()
        .filter(|t| t.layer == layer && !t.flags.keepout)
    {
        out.push(track_item(t));
    }
    for a in b
        .arcs()
        .iter()
        .filter(|a| a.layer == layer && !a.flags.keepout)
    {
        out.push(item(a.id.0, core_of(&arc_shape(a), tol())));
    }
    for f in b
        .fills()
        .iter()
        .filter(|f| f.layer == layer && !f.flags.keepout)
    {
        out.extend(fill_item(f));
    }
    for r in b.regions().iter() {
        if r.layer == layer && !r.flags.keepout && r.kind == tr_model::RegionKind::Copper {
            out.push(region_item(r));
        }
    }
    out
}

/// The drawn primitive `id` as an item when it is on `layer` (what [`drawn`] makes of it).
fn drawn_one(b: &Board, id: u64, layer: Layer) -> Option<Item> {
    match b.kind_of(ObjectId(id))? {
        ObjKind::Track => b
            .track(tr_model::TrackId(id))
            .filter(|t| t.layer == layer && !t.flags.keepout)
            .map(track_item),
        ObjKind::Arc => b
            .arc(tr_model::ArcId(id))
            .filter(|a| a.layer == layer && !a.flags.keepout)
            .map(|a| item(a.id.0, core_of(&arc_shape(a), tol()))),
        ObjKind::Fill => b
            .fill(tr_model::FillId(id))
            .filter(|f| f.layer == layer && !f.flags.keepout)
            .and_then(fill_item),
        ObjKind::Region => b
            .region(tr_model::RegionId(id))
            .filter(|r| {
                r.layer == layer && !r.flags.keepout && r.kind == tr_model::RegionKind::Copper
            })
            .map(region_item),
        _ => None,
    }
}

/// The ink of a silkscreen text of `layer` (nothing for a hidden or a barcode text, or a text of another layer).
pub(crate) fn text_items(b: &Board, t: &tr_model::Text, layer: Layer) -> Vec<Item> {
    let mut out = Vec::new();
    if t.layer != layer || t.hidden || matches!(t.font, tr_model::Font::Barcode { .. }) {
        return out;
    }
    let mut add = |kind, r| {
        let mut it = item(t.id.0, Core::new(kind, r));
        it.text = true;
        out.push(it);
    };
    match BoardTexts::of(b).geometry(b, t) {
        None => {}
        Some(TextGeom::Areas(areas)) => {
            for a in areas {
                let rings = std::iter::once(a.outer).chain(a.holes).collect();
                add(CoreKind::Area(rings), 0.0);
            }
        }
        Some(TextGeom::Strokes { lines, width }) => {
            for line in lines {
                let kind = match line.as_slice() {
                    [] => continue,
                    [p] => CoreKind::Point(*p),
                    _ => CoreKind::Polyline(line),
                };
                add(kind, width as f64 / 2.0);
            }
        }
    }
    out
}

/// The ink of the texts on the copper layer `l`.
fn copper_texts(b: &Board, l: u8) -> Vec<Item> {
    let layer = Layer::Copper(l);
    let texts = b.texts().iter();
    texts.flat_map(|t| text_items(b, t, layer)).collect()
}

/// The silkscreen of one side: drawn primitives and the ink of every shown text.
fn silk(b: &Board, side: Side) -> Vec<Item> {
    let layer = Layer::Overlay(side);
    let mut out = drawn(b, layer);
    for t in b.texts().iter() {
        out.extend(text_items(b, t, layer));
    }
    out
}

/// What the object `id` puts on the silkscreen of `side` (what [`silk`] makes of it).
fn silk_one(b: &Board, id: u64, side: Side) -> Vec<Item> {
    let layer = Layer::Overlay(side);
    match b.kind_of(ObjectId(id)) {
        Some(ObjKind::Text) => b
            .texts()
            .get(tr_model::TextId(id))
            .map(|t| text_items(b, t, layer))
            .unwrap_or_default(),
        _ => drawn_one(b, id, layer).into_iter().collect(),
    }
}

fn outer_index(b: &Board, side: Side) -> u8 {
    match side {
        Side::Top => 0,
        Side::Bottom => b.copper_count().saturating_sub(1),
    }
}

/// The mask opening `open` of a pad or via, and the copper that shows through it: all of the `copper` when the opening
/// `covers` it (reaches past it on every side), else the opening itself stands for the copper in it.
fn opening(id: u64, open: Core, copper: Core, covers: bool) -> Item {
    let mut it = item(id, open);
    it.exposed = Some(if covers { copper } else { it.core.clone() });
    it
}

/// `land` of `pad` grown by `grow`; `None` = a negative value closes the opening. Straight edges move in as far as round
/// ones, except on lands with corners cut or shapes of their own, which keep their size.
fn grown_land(pad: &tr_model::Pad, land: &PadShape, grow: Coord) -> Option<Core> {
    let core = |s: &PadShape| {
        let s = tr_geom::model::pad_shape(s, pad.position, pad.rotation);
        core_of(&s, tol())
    };
    let (hx, hy, _) = land.half_extent();
    if hx.min(hy) + grow <= 0 {
        return None;
    }
    match land {
        PadShape::Simple {
            kind: kind @ (PadShapeKind::Rect | PadShapeKind::Round),
            size_x,
            size_y,
            offset,
        } if grow < 0 => Some(core(&PadShape::Simple {
            kind: *kind,
            size_x: size_x + 2 * grow,
            size_y: size_y + 2 * grow,
            offset: *offset,
        })),
        _ => {
            let mut c = core(land);
            c.r = (c.r + grow as f64).max(0.0);
            Some(c)
        }
    }
}

fn pad_opening(b: &Board, p: &tr_model::Pad, side: Side) -> Option<Item> {
    let (index, n) = (outer_index(b, side), b.copper_count());
    let shape = p.shape_on(index, n)?;
    let from = b.pad_mask_opening(p, side)?;
    let open = grown_land(&from.0, from.0.shape_on(index, n)?, from.1)?;
    let covers = b.mask_growth_past(p, side, &from) >= 0;
    let copper = tr_geom::model::pad_shape(shape, p.position, p.rotation);
    Some(opening(p.id.0, open, core_of(&copper, tol()), covers))
}

fn via_opening(b: &Board, v: &tr_model::Via, side: Side) -> Option<Item> {
    let d = v.diameter_on(outer_index(b, side))?.max(v.hole);
    let (land, exp) = b.via_mask_opening(v, side)?;
    let from = match land {
        std::borrow::Cow::Borrowed(_) => d,
        std::borrow::Cow::Owned(_) => v.hole,
    };
    let core = |r: Coord| core_of(&Shape::Circle { c: v.position, r }, tol());
    let r = from / 2 + exp;
    (r > 0).then(|| opening(v.id.0, core(r), core(d / 2), r >= d / 2))
}

/// The solder-mask openings of one side: pads (copper shape grown by the pad's mask expansion; a tented pad has
/// none), vias that are not tented, and primitives drawn on the mask layer.
fn openings(b: &Board, side: Side) -> Vec<Item> {
    let mut out = drawn(b, Layer::SolderMask(side));
    out.extend(b.pads().iter().filter_map(|p| pad_opening(b, p, side)));
    out.extend(b.vias().iter().filter_map(|v| via_opening(b, v, side)));
    out
}

/// The solder-mask opening the object `id` makes on `side` (what [`openings`] makes of it).
fn opening_one(b: &Board, id: u64, side: Side) -> Option<Item> {
    match b.kind_of(ObjectId(id))? {
        ObjKind::Pad => b
            .pad(tr_model::PadId(id))
            .and_then(|p| pad_opening(b, p, side)),
        ObjKind::Via => b
            .via(tr_model::ViaId(id))
            .and_then(|v| via_opening(b, v, side)),
        _ => drawn_one(b, id, Layer::SolderMask(side)),
    }
}

/// The rule of binary type `ty` for the object pair, from the rule set.
fn pair_rule<'a>(c: &'a Ctx, ty: &RuleType, a: u64, b: u64) -> Option<&'a tr_model::Rule> {
    let (ra, rb) = (
        c.facts.index_of(ObjectId(a))?,
        c.facts.index_of(ObjectId(b))?,
    );
    let found = c.rules.rule_for_pair(ty, ra, rb).rule?;
    c.board.rules().get(found.id)
}

/// The largest value `f` gives for an enabled rule of the type (how far apart a pair can be and still matter).
fn reach(c: &Ctx, ty: &RuleType, f: impl Fn(&RuleKind) -> Option<Coord>) -> Option<Coord> {
    c.rules
        .of_type(ty)
        .iter()
        .filter(|r| r.enabled)
        .filter_map(|r| c.board.rules().get(r.id))
        .filter_map(|r| f(&r.kind))
        .max()
}

/// `Text "R1"` for a text, the usual object words otherwise.
fn name(c: &Ctx, id: u64) -> String {
    match c.board.texts().get(tr_model::TextId(id)) {
        Some(t) if c.board.kind_of(ObjectId(id)) == Some(tr_model::ObjKind::Text) => {
            format!("Text \"{}\"", tr_out::font::resolve(c.board, t))
        }
        _ => c.text(id),
    }
}

/// Closest pair found so far per object pair: distance, where, the rule and its limit.
type Found<'a> = BTreeMap<(u64, u64), (f64, Pt, &'a tr_model::Rule, Coord)>;

/// Keep the closest item pair of an object pair; of equally close ones the one with the smaller witness point, so
/// the row does not depend on the order the items were looked at.
fn keep<'a>(
    found: &mut Found<'a>,
    key: (u64, u64),
    d: f64,
    at: impl FnOnce() -> Pt,
    rule: &'a tr_model::Rule,
    limit: Coord,
) {
    match found.get(&key) {
        Some(x) if d > x.0 => {}
        Some(x) if d == x.0 => {
            let p = at();
            if (p.x, p.y) < (x.1.x, x.1.y) {
                found.insert(key, (d, p, rule, limit));
            }
        }
        _ => drop(found.insert(key, (d, at(), rule, limit))),
    }
}

/// Identity of a row of this module: the check and the two objects.
pub(crate) type PairKey = (ViolationKind, u64, u64);

#[allow(clippy::too_many_arguments)]
fn rows(
    c: &Ctx,
    ty: RuleType,
    detail: ViolationKind,
    word: &str,
    layer: Option<Layer>,
    found: Found,
    out: &mut Vec<(PairKey, Violation)>,
) {
    for ((a, b), (d, at, rule, limit)) in found {
        let d = d.round() as Coord;
        let (d_s, lim_s) = mm_pair(d, limit);
        let message = format!(
            "{word}: {} to {} {d_s} < {lim_s}{}",
            name(c, a),
            name(c, b),
            c.layer_text(layer)
        );
        let mut v = c.violation(
            Some(ty.clone()),
            detail,
            layer,
            &[a, b],
            Some(d),
            Some(limit),
            at,
            Vec::new(),
            message,
        );
        v.rule = Some(rule.id);
        v.rule_name = rule.name.clone();
        out.push(((detail, a, b), v));
    }
}

/// The rule's "clearance to exposed copper" switch (file key `CLEARANCETOEXPOSEDCOPPER`; a rule made in code
/// without the key checks against the mask openings).
fn to_exposed_copper(rule: &tr_model::Rule) -> bool {
    rule.raw.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("CLEARANCETOEXPOSEDCOPPER") && v.eq_ignore_ascii_case("TRUE")
    })
}

fn silk_gap(k: &RuleKind) -> Option<Coord> {
    match k {
        RuleKind::SilkToSolderMask { gap } => Some(*gap),
        _ => None,
    }
}

fn silk_silk_gap(k: &RuleKind) -> Option<Coord> {
    match k {
        RuleKind::SilkToSilk { gap } => Some(*gap),
        _ => None,
    }
}

fn sliver_width(k: &RuleKind) -> Option<Coord> {
    match k {
        RuleKind::MinSolderMaskSliver { width } => Some(*width),
        _ => None,
    }
}

fn body_gap(k: &RuleKind) -> Option<Coord> {
    match k {
        RuleKind::ComponentClearance { gap, .. } => Some(*gap),
        _ => None,
    }
}

/// **Silk To Solder Mask Clearance**: every silkscreen object of a side (track, arc, fill, region, text ink) against
/// every solder-mask opening of that side – or, with the rule's Clearance To Exposed Copper, against the copper that
/// shows through an opening (the pad or via land, or the opening itself where the mask covers the land's edge;
/// openings drawn on the mask layer have no copper). Violation when the gap is smaller than the rule's value; ink
/// on an opening is a gap of 0. One row per silk object and opening (a text is one object).
///
/// `focus` = only the pairs with one of these objects in them (the online check after an edit); `None` = all.
fn silk_to_mask(
    c: &Ctx,
    side: Side,
    silk: &Set,
    open: &Set,
    focus: Option<&BTreeSet<u64>>,
    out: &mut Vec<(PairKey, Violation)>,
) {
    let ty = RuleType::SilkToSolderMaskClearance;
    let Some(max) = reach(c, &ty, silk_gap) else {
        return;
    };
    let mut found = Found::new();
    let mut pair = |s: &Item, o: &Item| {
        if !o.bb.intersects(&s.bb.inflate(max + TOL)) {
            return;
        }
        let Some(rule) = pair_rule(c, &ty, s.id, o.id) else {
            return;
        };
        let Some(gap) = silk_gap(&rule.kind) else {
            return;
        };
        let target = if to_exposed_copper(rule) {
            match &o.exposed {
                Some(e) => e,
                None => return,
            }
        } else {
            &o.core
        };
        let d = core_distance(&s.core, target);
        if d + (TOL as f64) < gap as f64 {
            keep(
                &mut found,
                (s.id, o.id),
                d,
                || core_witness(&s.core, target),
                rule,
                gap,
            );
        }
    };
    for sid in silk.ids(focus) {
        for s in silk.of(sid) {
            for oid in open.near(s.bb.inflate(max + TOL)) {
                for o in open.of(oid) {
                    pair(s, o);
                }
            }
        }
    }
    // the edited openings against the silkscreen that was not edited
    for oid in focus.map(|_| open.ids(focus)).into_iter().flatten() {
        for o in open.of(oid) {
            for sid in silk.near(o.bb.inflate(max + TOL)) {
                if focus.is_some_and(|f| f.contains(&sid)) {
                    continue;
                }
                for s in silk.of(sid) {
                    pair(s, o);
                }
            }
        }
    }
    rows(
        c,
        ty,
        ViolationKind::SilkToMask,
        "Silk To Solder Mask Clearance",
        Some(Layer::Overlay(side)),
        found,
        out,
    );
}

/// **Silk To Silk Clearance**: the ink of every silkscreen text against every other silkscreen object of the same
/// side (another text, a track, an arc, a fill, a region – also of its own component). Violation when the gap is
/// smaller than the rule's value; overlapping ink is a gap of 0. One row per pair.
///
/// `focus` as in [`silk_to_mask`].
fn silk_to_silk(
    c: &Ctx,
    side: Side,
    silk: &Set,
    focus: Option<&BTreeSet<u64>>,
    out: &mut Vec<(PairKey, Violation)>,
) {
    let ty = RuleType::SilkToSilkClearance;
    let Some(max) = reach(c, &ty, silk_silk_gap) else {
        return;
    };
    let mut found = Found::new();
    // `t` is ink of a text, `o` anything else on the silkscreen
    let mut pair = |t: &Item, o: &Item| {
        if !o.bb.intersects(&t.bb.inflate(max + TOL)) {
            return;
        }
        // a pair of texts is one row, named by the smaller id first
        let key = if o.text {
            (t.id.min(o.id), t.id.max(o.id))
        } else {
            (t.id, o.id)
        };
        let Some(rule) = pair_rule(c, &ty, key.0, key.1) else {
            return;
        };
        let Some(gap) = silk_silk_gap(&rule.kind) else {
            return;
        };
        let (a, b) = if key.0 == t.id { (t, o) } else { (o, t) };
        let d = core_distance(&a.core, &b.core);
        if d + (TOL as f64) < gap as f64 {
            keep(
                &mut found,
                key,
                d,
                || core_witness(&a.core, &b.core),
                rule,
                gap,
            );
        }
    };
    let in_focus = |id: u64| focus.is_some_and(|f| f.contains(&id));
    for tid in silk.ids(focus) {
        for t in silk.of(tid).iter().filter(|t| t.text) {
            for oid in silk.near(t.bb.inflate(max + TOL)) {
                // the text itself; a pair of texts is taken once – from the smaller id when both are scanned
                if oid == tid {
                    continue;
                }
                for o in silk.of(oid) {
                    if o.text && oid < tid && (focus.is_none() || in_focus(oid)) {
                        continue;
                    }
                    pair(t, o);
                }
            }
        }
    }
    // the edited objects against the texts that were not edited
    for xid in focus.map(|_| silk.ids(focus)).into_iter().flatten() {
        for x in silk.of(xid) {
            for tid in silk.near(x.bb.inflate(max + TOL)) {
                if tid == xid || in_focus(tid) {
                    continue;
                }
                for t in silk.of(tid).iter().filter(|t| t.text) {
                    pair(t, x);
                }
            }
        }
    }
    rows(
        c,
        ty,
        ViolationKind::SilkToSilk,
        "Silk To Silk Clearance",
        Some(Layer::Overlay(side)),
        found,
        out,
    );
}

/// **Board Outline Clearance** of the silkscreen and of copper texts: RefEDA checks both like other copper, with the
/// distances of the object's kind (measured; mechanical layers, solder mask, paste and keep-outs are not checked).
/// The rest of the copper is tr-geom's ([`tr_geom::model::check_board_edge`]), which has no texts. A rule without
/// values per object kind (another format, the manufacturing check) is for copper alone. `ink` = what is on `layer`.
fn ink_to_edge(
    c: &Ctx,
    layer: Layer,
    ink: &Set,
    rim: &EdgeChecker,
    focus: Option<&BTreeSet<u64>>,
    out: &mut Vec<(PairKey, Violation)>,
) {
    let copper = matches!(layer, Layer::Copper(_));
    let ty = RuleType::BoardOutlineClearance;
    let mut found = Found::new();
    for id in ink.ids(focus) {
        let row = c.facts.index_of(ObjectId(id));
        let rule = row.and_then(|r| c.rules.rule_for(&ty, r).rule);
        let rule = rule.and_then(|r| c.board.rules().get(r.id));
        let Some(rule) = rule.filter(|r| copper || has_edge_matrix(r)) else {
            continue;
        };
        let kind = match c.board.kind_of(ObjectId(id)) {
            Some(ObjKind::Track) => "Track",
            Some(ObjKind::Arc) => "Arc",
            Some(ObjKind::Fill) => "Fill",
            Some(ObjKind::Region) => "Region",
            Some(ObjKind::Text) => "Text",
            _ => continue,
        };
        let need = edge_gaps(rule, Some(kind));
        for it in ink.of(id) {
            for e in rim.short_edges(&it.core, it.text, need, || EDGE_SLACK) {
                let key = (id, e.edge);
                keep(&mut found, key, e.actual, || e.at, rule, e.required);
            }
        }
    }
    rows(
        c,
        ty,
        ViolationKind::BoardEdge,
        "Board Outline Clearance",
        Some(layer),
        found,
        out,
    );
}

/// The strip of width `d` between the openings of `pair` belongs to one joined opening (measured in RefEDA 26.10.1):
/// one of the two is a pad or via and a fill or track on the mask layer touches both, however much of the strip is
/// left; or it touches one, ends closer to the other than `d` and has a row of its own there. Regions and arcs on the
/// mask layer are not measured and hide nothing.
fn bridged(c: &Ctx, open: &Set, pair: (u64, u64), d: f64, found: &Found) -> bool {
    let kind = |id: u64| c.board.kind_of(ObjectId(id));
    let land = |id: u64| matches!(kind(id), Some(ObjKind::Pad | ObjKind::Via));
    if !land(pair.0) && !land(pair.1) {
        return false;
    }
    let gap = |x: u64, y: u64| {
        let (x, y) = (open.of(x), open.of(y));
        let pairs = x.iter().flat_map(|a| y.iter().map(move |b| (a, b)));
        pairs
            .map(|(a, b)| core_distance(&a.core, &b.core))
            .fold(f64::INFINITY, f64::min)
    };
    let touch = TOL as f64;
    let bridges = |z: u64| {
        let (a, b) = (gap(z, pair.0), gap(z, pair.1));
        let row = |x: u64| found.contains_key(&(x.min(z), x.max(z)));
        match (a <= touch, b <= touch) {
            (true, true) => true,
            (true, false) => b < d && row(pair.1),
            (false, true) => a < d && row(pair.0),
            _ => false,
        }
    };
    let near: BTreeSet<u64> = (open.of(pair.0).iter())
        .flat_map(|a| open.near(a.bb.inflate(d.ceil() as Coord + TOL)))
        .collect();
    near.into_iter()
        .filter(|z| *z != pair.0 && *z != pair.1)
        .filter(|z| matches!(kind(*z), Some(ObjKind::Fill | ObjKind::Track)))
        .any(bridges)
}

/// **Minimum Solder Mask Sliver**: every pair of different solder-mask openings of a side whose gap is more than 0
/// and less than the rule's width – the strip of mask between them is the sliver. Openings that touch or overlap
/// are one opening and leave no sliver; so do two of which one belongs to a pad or via when a fill or track bridges
/// them ([`bridged`]). (Batch only: there is no `focus`.)
fn mask_sliver(c: &Ctx, side: Side, open: &Set, out: &mut Vec<(PairKey, Violation)>) {
    let ty = RuleType::MinimumSolderMaskSliver;
    let Some(max) = reach(c, &ty, sliver_width) else {
        return;
    };
    let mut found = Found::new();
    for aid in open.ids(None) {
        for a in open.of(aid) {
            let reach = a.bb.inflate(max + TOL);
            for bid in open.near(reach) {
                if bid <= aid {
                    continue;
                }
                for b in open.of(bid).iter().filter(|b| b.bb.intersects(&reach)) {
                    let Some(rule) = pair_rule(c, &ty, aid, bid) else {
                        continue;
                    };
                    let Some(width) = sliver_width(&rule.kind) else {
                        continue;
                    };
                    let d = core_distance(&a.core, &b.core);
                    if d > TOL as f64 && d + (TOL as f64) < width as f64 {
                        keep(
                            &mut found,
                            (aid, bid),
                            d,
                            || core_witness(&a.core, &b.core),
                            rule,
                            width,
                        );
                    }
                }
            }
        }
    }
    let covered: Vec<(u64, u64)> = found
        .iter()
        .filter(|(pair, f)| bridged(c, open, **pair, f.0, &found))
        .map(|(pair, _)| *pair)
        .collect();
    for pair in covered {
        found.remove(&pair);
    }
    rows(
        c,
        ty,
        ViolationKind::MaskSliver,
        "Minimum Solder Mask Sliver",
        Some(Layer::SolderMask(side)),
        found,
        out,
    );
}

/// The box around the component's own silkscreen lines (tracks and arcs on an overlay layer).
fn own_silk_of(b: &Board, comp: ComponentId) -> tr_model::Rect {
    let mut r = tr_model::Rect::EMPTY;
    for t in b.tracks().iter() {
        if t.component == Some(comp) && matches!(t.layer, Layer::Overlay(_)) {
            r = r.union(t.bbox());
        }
    }
    for a in b.arcs().iter() {
        if a.component == Some(comp) && matches!(a.layer, Layer::Overlay(_)) {
            r = r.union(a.bbox());
        }
    }
    r
}

/// The bodies of one component for the clearance check: its 3D body outlines (standoff … overall height); a
/// component without a body outline gets its courtyard ([`Courtyards::rings`], QUEUE Q-122), else the box around its
/// pads and its own silkscreen lines (`own_silk`) – both with the component's Height. The items carry the
/// component's id.
fn bodies_of(
    b: &Board,
    comp: &tr_model::Component,
    own_silk: tr_model::Rect,
    court: &Courtyards,
) -> Vec<Item> {
    let mut out = Vec::new();
    for body in b.bodies_of(comp.id).filter(|x| !x.outline.is_empty()) {
        let ring = tr_geom::model::ring_of(&body.outline, tol());
        if let Some(core) = Core::area_chunked(vec![vec![ring]]) {
            let mut it = item(comp.id.0, core);
            it.z = (
                body.standoff.min(body.overall),
                body.overall.max(body.standoff),
            );
            out.push(it);
        }
    }
    if !out.is_empty() {
        return out;
    }
    // Q-122: the courtyard outline on the courtyard-type mechanical layer of the component's side
    let court = court.rings(comp.id);
    if !court.is_empty() {
        for ring in court {
            if let Some(core) = Core::area_chunked(vec![vec![ring]]) {
                let mut it = item(comp.id.0, core);
                it.z = (0, comp.height.max(0));
                out.push(it);
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    let r = b
        .pads_of(comp.id)
        .fold(tr_model::Rect::EMPTY, |r, p| r.union(p.bbox()))
        .union(own_silk);
    if r.is_empty() {
        return out;
    }
    let ring = vec![
        r.min,
        Pt::new(r.max.x, r.min.y),
        r.max,
        Pt::new(r.min.x, r.max.y),
    ];
    if let Some(core) = Core::area_chunked(vec![vec![ring]]) {
        let mut it = item(comp.id.0, core);
        it.z = (0, comp.height.max(0));
        out.push(it);
    }
    out
}

/// The courtyard-type mechanical layer of each board side ([`tr_model::Stackup::courtyard_layer`]); a board that
/// names no bottom courtyard layer takes the pair partner of the top one for the bottom side.
fn courtyard_layers(b: &Board) -> [Option<Layer>; 2] {
    let st = b.stackup();
    let top = st.courtyard_layer(Side::Top);
    let bottom = st.courtyard_layer(Side::Bottom).or_else(|| {
        let t = top?;
        st.mechanical_pairs
            .iter()
            .find_map(|&(x, y)| (x == t).then_some(y).or((y == t).then_some(x)))
    });
    [top.map(Layer::Mechanical), bottom.map(Layer::Mechanical)]
}

/// Courtyard pieces per component: centre-line polylines of tracks / arcs and region outlines, on the courtyard
/// layer of the component's side. One pass over the board's primitives (`only`: just these components).
#[derive(Default)]
pub(crate) struct Courtyards {
    pieces: HashMap<ComponentId, CourtyardPieces>,
}

/// Centre-line polylines (tracks / arcs) and region outlines of one component's courtyard.
type CourtyardPieces = (Vec<Vec<Pt>>, Vec<Vec<Pt>>);

impl Courtyards {
    pub(crate) fn collect(b: &Board, only: Option<&BTreeSet<u64>>) -> Courtyards {
        let layers = courtyard_layers(b);
        let mut out = Courtyards::default();
        if layers.iter().all(Option::is_none) {
            return out;
        }
        let side: HashMap<ComponentId, Side> = b
            .components()
            .iter()
            .filter(|c| only.is_none_or(|o| o.contains(&c.id.0)))
            .map(|c| (c.id, c.side))
            .collect();
        let on = |c: Option<ComponentId>, l: Layer| -> Option<ComponentId> {
            let c = c?;
            let s = side.get(&c)?;
            (layers[usize::from(*s == Side::Bottom)] == Some(l)).then_some(c)
        };
        for t in b.tracks().iter() {
            if let Some(c) = on(t.component, t.layer).filter(|_| t.start != t.end) {
                out.pieces
                    .entry(c)
                    .or_default()
                    .0
                    .push(vec![t.start, t.end]);
            }
        }
        for a in b.arcs().iter() {
            if let Some(c) = on(a.component, a.layer) {
                out.pieces.entry(c).or_default().0.push(arc_points(a));
            }
        }
        for r in b.regions().iter() {
            if let Some(c) = on(r.component, r.layer) {
                let ring = tr_geom::model::ring_of(&r.shape.outer, tol());
                if ring.len() >= 3 {
                    out.pieces.entry(c).or_default().1.push(ring);
                }
            }
        }
        out
    }

    /// The courtyard of a component (QUEUE Q-122, spec Q-052 §4.5): its own primitives on the courtyard-type
    /// mechanical layer of its side ([`courtyard_layers`]). Closed chains of track / arc CENTRE LINES (ends within
    /// 1 µm) are rings – two courtyards that touch are 0 apart; a region on the layer is its outline. Primitives
    /// that close no ring give the box around their centre lines (UNVERIFIED how the reference treats an open
    /// courtyard). Empty = the component has no courtyard.
    pub(crate) fn rings(&self, comp: ComponentId) -> Vec<Vec<Pt>> {
        let Some((segs, regions)) = self.pieces.get(&comp) else {
            return Vec::new();
        };
        let mut rings = regions.clone();
        let all: Vec<Pt> = segs.iter().flatten().copied().collect();
        rings.extend(chain_rings(segs.clone()));
        if rings.is_empty() && all.len() >= 2 {
            let r = all.iter().fold(tr_model::Rect::EMPTY, |r, p| {
                r.union(tr_model::Rect::new(*p, *p))
            });
            if r.max.x > r.min.x && r.max.y > r.min.y {
                rings.push(vec![
                    r.min,
                    Pt::new(r.max.x, r.min.y),
                    r.max,
                    Pt::new(r.min.x, r.max.y),
                ]);
            }
        }
        rings
    }
}

/// The centre line of an arc as a polyline (at most 5° per piece), its exact end points first and last.
fn arc_points(a: &tr_model::Arc) -> Vec<Pt> {
    let mut sweep = tr_model::units::norm_deg(a.end_angle - a.start_angle);
    if sweep == 0.0 {
        sweep = 360.0;
    }
    let n = ((sweep / 5.0).ceil() as usize).max(2);
    let mut v = vec![a.start_point()];
    for i in 1..n {
        v.push(a.point_at(a.start_angle + sweep * i as f64 / n as f64));
    }
    v.push(a.end_point());
    v
}

/// Closed rings out of polylines that meet end to end (1 µm). Pieces that close no ring are dropped.
fn chain_rings(mut segs: Vec<Vec<Pt>>) -> Vec<Vec<Pt>> {
    let near = |a: Pt, b: Pt| (a.x - b.x).abs() <= TOL && (a.y - b.y).abs() <= TOL;
    let mut out = Vec::new();
    while let Some(mut ring) = segs.pop() {
        loop {
            let (first, last) = (ring[0], *ring.last().expect("non-empty"));
            if ring.len() > 2 && near(first, last) {
                ring.pop();
                if ring.len() >= 3 {
                    out.push(ring);
                }
                break;
            }
            let Some(i) = segs
                .iter()
                .position(|s| near(s[0], last) || near(*s.last().expect("non-empty"), last))
            else {
                break;
            };
            let mut s = segs.swap_remove(i);
            if !near(s[0], last) {
                s.reverse();
            }
            ring.extend(s.into_iter().skip(1));
        }
    }
    out
}

/// **Component Clearance** (boundary and height model, no 3D meshes): every pair of components on the same board
/// side whose bodies ([`bodies_of`]) are closer in the board plane than the rule's horizontal gap. Bodies that touch
/// pass at gap 0. A negative gap switches the pair off. The rule's vertical mode (file value `COLLISIONCHECKMODE`,
/// meaning UNVERIFIED) is not evaluated: a pair whose heights are further apart than the vertical gap is still
/// listed, and the warning returned says how many such pairs there are. One row per component pair.
///
/// `focus` as in [`silk_to_mask`] (the warning is only counted for a full scan).
fn component_clearance(
    c: &Ctx,
    bodies: &Set,
    focus: Option<&BTreeSet<u64>>,
    out: &mut Vec<(PairKey, Violation)>,
    apart: &mut usize,
) {
    let ty = RuleType::ComponentClearance;
    let Some(max) = reach(c, &ty, body_gap) else {
        return;
    };
    let mut found = Found::new();
    // per listed pair: every body pair under the horizontal gap is further apart in height than the vertical gap
    let mut all_apart: BTreeMap<(u64, u64), bool> = BTreeMap::new();
    for aid in bodies.ids(focus) {
        for a in bodies.of(aid) {
            let reach = a.bb.inflate(max.max(0) + TOL);
            for bid in bodies.near(reach) {
                // a pair is taken once: from the smaller id when both components are scanned
                let both = focus.is_none_or(|f| f.contains(&bid));
                if bid == aid || (both && bid < aid) {
                    continue;
                }
                let key = (aid.min(bid), aid.max(bid));
                for b in bodies.of(bid).iter().filter(|b| b.bb.intersects(&reach)) {
                    let Some(rule) = pair_rule(c, &ty, key.0, key.1) else {
                        continue;
                    };
                    let RuleKind::ComponentClearance {
                        gap, vertical_gap, ..
                    } = rule.kind
                    else {
                        continue;
                    };
                    if gap < 0 {
                        continue;
                    }
                    let (x, y) = if aid < bid { (a, b) } else { (b, a) };
                    let d = core_distance(&x.core, &y.core);
                    if d + (TOL as f64) < gap as f64 {
                        let z = (y.z.0 - x.z.1).max(x.z.0 - y.z.1).max(0);
                        let far = vertical_gap >= 0 && z > vertical_gap;
                        let e = all_apart.entry(key).or_insert(true);
                        *e = *e && far;
                        keep(
                            &mut found,
                            key,
                            d,
                            || core_witness(&x.core, &y.core),
                            rule,
                            gap,
                        );
                    }
                }
            }
        }
    }
    *apart += all_apart.values().filter(|x| **x).count();
    let from = out.len();
    rows(
        c,
        ty,
        ViolationKind::ComponentClearance,
        "Component Clearance",
        None,
        found,
        out,
    );
    // "Show actual violation distances": the line between the closest points of the two bodies
    for (key, v) in out[from..].iter_mut() {
        let show = v
            .rule
            .and_then(|id| c.board.rules().get(id))
            .is_some_and(|r| {
                matches!(
                    r.kind,
                    RuleKind::ComponentClearance {
                        show_distances: true,
                        ..
                    }
                )
            });
        if !show || v.actual.unwrap_or(0) <= 0 {
            continue;
        }
        v.line = distance_line(bodies, key.1, key.2);
    }
}

/// The closest points of the bodies of components `a` and `b` (the marker's distance line).
fn distance_line(bodies: &Set, a: u64, b: u64) -> Option<(tr_model::Point, tr_model::Point)> {
    let mut best: Option<(f64, &Item, &Item)> = None;
    for x in bodies.of(a) {
        for y in bodies.of(b) {
            let d = core_distance(&x.core, &y.core);
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, x, y));
            }
        }
    }
    let (_, x, y) = best?;
    let (p, q) = tr_geom::dist::core_closest_points(&x.core, &y.core);
    Some((
        tr_model::Point::new(p.x, p.y),
        tr_model::Point::new(q.x, q.y),
    ))
}

/// Which checks of this module are asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Want {
    pub silk_to_mask: bool,
    pub silk_to_silk: bool,
    pub edge: bool,
    pub sliver: bool,
    pub components: bool,
}

impl Want {
    /// The ticked `types` that have an enabled rule on the board.
    pub(crate) fn of(c: &Ctx, types: &BTreeSet<RuleType>) -> Want {
        let has = |t: &RuleType| types.contains(t) && c.rules.of_type(t).iter().any(|r| r.enabled);
        Want {
            silk_to_mask: has(&RuleType::SilkToSolderMaskClearance),
            silk_to_silk: has(&RuleType::SilkToSilkClearance),
            edge: has(&RuleType::BoardOutlineClearance),
            sliver: has(&RuleType::MinimumSolderMaskSliver),
            components: has(&RuleType::ComponentClearance),
        }
    }
    pub(crate) fn any(&self) -> bool {
        self.silkscreen() || self.sliver || self.components
    }
    fn silkscreen(&self) -> bool {
        self.silk_to_mask || self.silk_to_silk || self.edge
    }
}

fn sides() -> [(usize, Side); 2] {
    [(0, Side::Top), (1, Side::Bottom)]
}

/// The surface geometry of a board for the checks of this module: silkscreen, solder-mask openings and component
/// bodies per side. The batch check builds it and scans it once; the online check keeps it and, after an edit,
/// swaps the edited objects ([`Surface::sync`]) and scans only around them.
pub(crate) struct Surface {
    want: Want,
    silk: [Set; 2],
    open: [Set; 2],
    bodies: [Set; 2],
    /// The texts on the copper layers, for the board edge.
    labels: Vec<Set>,
    /// The board edge silkscreen and texts are checked against (another edge is another [`Surface`]).
    rim: Option<EdgeChecker>,
}

impl Surface {
    pub(crate) fn build(b: &Board, want: Want) -> Surface {
        let mut s = Surface {
            want,
            silk: Default::default(),
            open: Default::default(),
            bodies: Default::default(),
            labels: Vec::new(),
            rim: want.edge.then(|| EdgeChecker::new(b)),
        };
        if want.edge {
            for l in 0..b.copper_count() {
                let mut set = Set::default();
                set.extend(copper_texts(b, l));
                s.labels.push(set);
            }
        }
        for (i, side) in sides() {
            if want.silkscreen() {
                s.silk[i].extend(silk(b, side));
            }
            if want.silk_to_mask || want.sliver {
                s.open[i].extend(openings(b, side));
            }
        }
        if want.components {
            let mut own: HashMap<ComponentId, tr_model::Rect> = HashMap::new();
            let mut grow = |c: Option<ComponentId>, layer: Layer, r: tr_model::Rect| {
                if let (Some(c), Layer::Overlay(_)) = (c, layer) {
                    let e = own.entry(c).or_insert(tr_model::Rect::EMPTY);
                    *e = e.union(r);
                }
            };
            for t in b.tracks().iter() {
                grow(t.component, t.layer, t.bbox());
            }
            for a in b.arcs().iter() {
                grow(a.component, a.layer, a.bbox());
            }
            let court = Courtyards::collect(b, None);
            for comp in b.components().iter() {
                let silk = own.get(&comp.id).copied().unwrap_or(tr_model::Rect::EMPTY);
                s.bodies[usize::from(comp.side == Side::Bottom)]
                    .extend(bodies_of(b, comp, silk, &court));
            }
        }
        s
    }

    /// Bring the geometry of the objects `ids` (any kind; what is no silkscreen or opening now is simply taken
    /// out) and of the components `comps` in line with the board.
    pub(crate) fn sync(&mut self, b: &Board, ids: &BTreeSet<u64>, comps: &BTreeSet<u64>) {
        for (i, side) in sides() {
            for id in ids {
                if self.want.silkscreen() {
                    self.silk[i].remove(*id);
                    self.silk[i].extend(silk_one(b, *id, side));
                }
                if self.want.silk_to_mask || self.want.sliver {
                    self.open[i].remove(*id);
                    self.open[i].extend(opening_one(b, *id, side));
                }
            }
        }
        for (l, set) in self.labels.iter_mut().enumerate() {
            for id in ids {
                set.remove(*id);
                if let Some(t) = b.texts().get(tr_model::TextId(*id)) {
                    set.extend(text_items(b, t, Layer::Copper(l as u8)));
                }
            }
        }
        if self.want.components {
            let court = Courtyards::collect(b, Some(comps));
            for id in comps {
                self.bodies[0].remove(*id);
                self.bodies[1].remove(*id);
                if let Some(comp) = b.component(ComponentId(*id)) {
                    let items = bodies_of(b, comp, own_silk_of(b, comp.id), &court);
                    self.bodies[usize::from(comp.side == Side::Bottom)].extend(items);
                }
            }
        }
    }

    /// Is the object a cut-out silkscreen and texts are checked against?
    pub(crate) fn is_edge(&self, id: u64) -> bool {
        self.rim.as_ref().is_some_and(|rim| rim.is_edge(id))
    }

    /// The objects that can be in a row with one of `focus`: everything within the largest gap of an enabled rule
    /// (the caller needs their facts before it can ask [`Surface::check`]).
    pub(crate) fn neighbours(&self, b: &Board, focus: &BTreeSet<u64>) -> BTreeSet<u64> {
        let max = b
            .rules()
            .iter()
            .filter(|r| r.enabled)
            .filter_map(|r| {
                silk_gap(&r.kind)
                    .or(silk_silk_gap(&r.kind))
                    .or(body_gap(&r.kind))
            })
            .max()
            .unwrap_or(0)
            .max(0);
        let mut out = BTreeSet::new();
        for i in 0..2 {
            for id in focus {
                for it in self.silk[i].of(*id) {
                    out.extend(self.silk[i].near(it.bb.inflate(max + TOL)));
                    out.extend(self.open[i].near(it.bb.inflate(max + TOL)));
                }
                for it in self.open[i].of(*id) {
                    out.extend(self.silk[i].near(it.bb.inflate(max + TOL)));
                }
                for it in self.bodies[i].of(*id) {
                    out.extend(self.bodies[i].near(it.bb.inflate(max + TOL)));
                }
            }
        }
        out
    }

    /// The rows of the wanted checks: all of them, or (`focus`) those with one of the objects `focus` in them.
    /// `apart` counts the component pairs of the vertical-mode warning (full scans only).
    pub(crate) fn check(
        &self,
        c: &Ctx,
        focus: Option<&BTreeSet<u64>>,
        apart: &mut usize,
    ) -> Vec<(PairKey, Violation)> {
        // a rule can have been switched on for the board since the build asked: only what both want
        let now = Want::of_rules(c);
        let mut out = Vec::new();
        for (i, side) in sides() {
            if self.want.silk_to_mask && now.silk_to_mask {
                silk_to_mask(c, side, &self.silk[i], &self.open[i], focus, &mut out);
            }
            if self.want.silk_to_silk && now.silk_to_silk {
                silk_to_silk(c, side, &self.silk[i], focus, &mut out);
            }
            if let Some(rim) = self.rim.as_ref().filter(|_| now.edge) {
                let layer = Layer::Overlay(side);
                ink_to_edge(c, layer, &self.silk[i], rim, focus, &mut out);
            }
            if self.want.sliver && now.sliver && focus.is_none() {
                mask_sliver(c, side, &self.open[i], &mut out);
            }
        }
        if let Some(rim) = self.rim.as_ref().filter(|_| now.edge) {
            for (l, set) in self.labels.iter().enumerate() {
                ink_to_edge(c, Layer::Copper(l as u8), set, rim, focus, &mut out);
            }
        }
        if self.want.components && now.components {
            for i in 0..2 {
                component_clearance(c, &self.bodies[i], focus, &mut out, apart);
            }
        }
        out
    }
}

impl Want {
    /// The types with an enabled rule in the rule set (whatever is ticked).
    fn of_rules(c: &Ctx) -> Want {
        let has = |t: &RuleType| c.rules.of_type(t).iter().any(|r| r.enabled);
        Want {
            silk_to_mask: has(&RuleType::SilkToSolderMaskClearance),
            silk_to_silk: has(&RuleType::SilkToSilkClearance),
            edge: has(&RuleType::BoardOutlineClearance),
            sliver: has(&RuleType::MinimumSolderMaskSliver),
            components: has(&RuleType::ComponentClearance),
        }
    }
}

/// The checks of this module for the ticked `types`.
pub(crate) fn surface_family(
    c: &Ctx,
    types: &BTreeSet<RuleType>,
    warnings: &mut Vec<String>,
) -> Vec<Violation> {
    let want = Want::of(c, types);
    if !want.any() {
        return Vec::new();
    }
    let s = Surface::build(c.board, want);
    let mut apart = 0;
    let out = s.check(c, None, &mut apart);
    if apart > 0 {
        warnings.push(format!(
            "Component Clearance: {apart} pair(s) are listed by the horizontal gap although their heights are further apart than the rule's vertical gap – the vertical mode of the rule is not evaluated in this version"
        ));
    }
    out.into_iter().map(|(_, v)| v).collect()
}
