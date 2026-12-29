//! Component Rule Check (QUEUE Q-508): what is wrong with a symbol or a footprint of a library, before it is placed.
//!
//! Every check looks at one component and changes nothing. A symbol is a sheet with the component's records, a
//! footprint a board with its primitives; both may be the ones open in an editor. What the reference tool's reports
//! say in each case, and its limits, are UNVERIFIED: the definitions here are written at each check.
use crate::surface;
use std::collections::{BTreeMap, BTreeSet};
use tr_geom::dist::{core_dist, core_of, core_witness, Core};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, mm, to_mil, to_mm, UNITS_PER_UM};
use tr_model::{
    Board, BoardBuilder, Coord, Layer, ObjectId, PadShape, PadStack, Point, Rect, RuleKind,
    RuleType, Scope, Side,
};

/// The checks in report order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LibCheck {
    DuplicatePins,
    MissingPins,
    PinOffGrid,
    NoDesignator,
    NoPinName,
    NoDescription,
    NoFootprint,
    DuplicatePads,
    NoPadName,
    SilkOverPad,
    OriginOutside,
    NoOutline,
    NoBody,
    AnnularRing,
    PinWithoutPad,
    PadWithoutPin,
}

impl LibCheck {
    /// The checks of a symbol, as the window lists them.
    pub const SYMBOL: [LibCheck; 7] = [
        LibCheck::DuplicatePins,
        LibCheck::MissingPins,
        LibCheck::PinOffGrid,
        LibCheck::NoDesignator,
        LibCheck::NoPinName,
        LibCheck::NoDescription,
        LibCheck::NoFootprint,
    ];
    /// The checks of a footprint.
    pub const FOOTPRINT: [LibCheck; 7] = [
        LibCheck::DuplicatePads,
        LibCheck::NoPadName,
        LibCheck::SilkOverPad,
        LibCheck::OriginOutside,
        LibCheck::NoOutline,
        LibCheck::NoBody,
        LibCheck::AnnularRing,
    ];
    /// The checks of a symbol against its footprint.
    pub const PAIR: [LibCheck; 2] = [LibCheck::PinWithoutPad, LibCheck::PadWithoutPin];

    /// Name in the window and in the CSV file.
    pub fn name(self) -> &'static str {
        match self {
            LibCheck::DuplicatePins => "Duplicate pins",
            LibCheck::MissingPins => "Missing pins",
            LibCheck::PinOffGrid => "Pin off grid",
            LibCheck::NoDesignator => "Empty designator",
            LibCheck::NoPinName => "Empty pin name",
            LibCheck::NoDescription => "Empty description",
            LibCheck::NoFootprint => "No footprint",
            LibCheck::DuplicatePads => "Duplicate pads",
            LibCheck::NoPadName => "Pad without a name",
            LibCheck::SilkOverPad => "Silkscreen over pad",
            LibCheck::OriginOutside => "Origin outside the component",
            LibCheck::NoOutline => "No silkscreen outline",
            LibCheck::NoBody => "No 3D body",
            LibCheck::AnnularRing => "Annular ring",
            LibCheck::PinWithoutPad => "Pin without a pad",
            LibCheck::PadWithoutPin => "Pad without a pin",
        }
    }

    /// What the check looks at, one sentence.
    pub fn what(self) -> &'static str {
        match self {
            LibCheck::DuplicatePins => "two pins of a component with the same number",
            LibCheck::MissingPins => {
                "a gap in the pin numbers from 1 up (only when all of them are plain numbers)"
            }
            LibCheck::PinOffGrid => "a pin whose connection end is not on the pin grid",
            LibCheck::NoDesignator => "a component without a designator, or a pin without a number",
            LibCheck::NoPinName => "a pin with a number and no name",
            LibCheck::NoDescription => "a component without a description",
            LibCheck::NoFootprint => "a component without a footprint model",
            LibCheck::DuplicatePads => "two pads of a footprint with the same name",
            LibCheck::NoPadName => {
                "a pad with copper and no name (a hole without plating is a mounting hole, not counted)"
            }
            LibCheck::SilkOverPad => "silkscreen lines and texts on the copper of a pad",
            LibCheck::OriginOutside => {
                "an origin that is not within the box around pads, silkscreen and 3D bodies"
            }
            LibCheck::NoOutline => "a footprint without any line or shape on the silkscreen",
            LibCheck::NoBody => "a footprint without a 3D body",
            LibCheck::AnnularRing => {
                "the copper left around a plated hole, narrower than the limit"
            }
            LibCheck::PinWithoutPad => "a pin of the symbol that its footprint has no pad for",
            LibCheck::PadWithoutPin => {
                "a named pad of the footprint that belongs to no pin of the symbol"
            }
        }
    }
}

/// The two limits a user can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub pin_grid: Coord,
    pub ring: Coord,
}

impl Default for Limits {
    /// OUR defaults: the 100 mil grid of the sheets, and 0.15 mm of copper around a hole.
    fn default() -> Self {
        Limits {
            pin_grid: mil(100.0),
            ring: mm(0.15),
        }
    }
}

/// Where a finding is: objects of the symbol, or a place and objects of the footprint.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// The component as a whole.
    Component,
    Symbol(Vec<SchId>),
    /// Of a pad that has no pin too: the footprint is then the one the symbol names, not the checked component.
    Footprint {
        objects: Vec<ObjectId>,
        at: Point,
    },
}

/// One thing a check found: which check, the sentence for the user, and where to look.
#[derive(Debug, Clone, PartialEq)]
pub struct LibFinding {
    pub check: LibCheck,
    pub text: String,
    pub place: Place,
}

fn finding(check: LibCheck, text: impl Into<String>, place: Place) -> LibFinding {
    LibFinding {
        check,
        text: text.into(),
        place,
    }
}

/// The live pins of a symbol. The number of a pin is its text.
fn pins(s: &Sheet) -> impl Iterator<Item = &SchObject> {
    let all = s.objects.iter().filter(|o| !o.deleted);
    all.filter(|o| o.kind == SchKind::Pin)
}

fn number(p: &SchObject) -> &str {
    p.text.trim()
}

/// Checks a symbol. `footprint` = the name of its current footprint model, empty when it has none.
pub fn check_symbol(s: &Sheet, description: &str, footprint: &str, l: &Limits) -> Vec<LibFinding> {
    let mut out = Vec::new();
    duplicate_pins(s, &mut out);
    missing_pins(s, &mut out);
    pins_off_grid(s, l.pin_grid, &mut out);
    let is_designator = |o: &&SchObject| !o.deleted && o.kind == SchKind::Designator;
    let designator = s.objects.iter().find(is_designator);
    // the `?` alone is no designator: the letters in front of it are missing
    if designator.is_none_or(|d| d.text.trim().trim_matches('?').is_empty()) {
        out.push(finding(
            LibCheck::NoDesignator,
            "the component has no designator",
            designator.map_or(Place::Component, |d| Place::Symbol(vec![d.id])),
        ));
    }
    for p in pins(s).filter(|p| number(p).is_empty()) {
        out.push(finding(
            LibCheck::NoDesignator,
            format!("pin \"{}\" has no number", p.name),
            Place::Symbol(vec![p.id]),
        ));
    }
    let unnamed = |p: &&SchObject| !number(p).is_empty() && p.name.trim().is_empty();
    for p in pins(s).filter(unnamed) {
        out.push(finding(
            LibCheck::NoPinName,
            format!("pin {} has no name", number(p)),
            Place::Symbol(vec![p.id]),
        ));
    }
    if description.trim().is_empty() {
        out.push(finding(
            LibCheck::NoDescription,
            "the component has no description",
            Place::Component,
        ));
    }
    if footprint.trim().is_empty() {
        out.push(finding(
            LibCheck::NoFootprint,
            "the component names no footprint",
            Place::Component,
        ));
    }
    out
}

/// Pins with one number, in all parts together. The other drawings (display modes) of a component repeat its pins,
/// so each drawing is looked at alone.
fn duplicate_pins(s: &Sheet, out: &mut Vec<LibFinding>) {
    let mut by: BTreeMap<(i32, &str), Vec<SchId>> = BTreeMap::new();
    for p in pins(s).filter(|p| !number(p).is_empty()) {
        let key = (p.owner_display_mode, number(p));
        by.entry(key).or_default().push(p.id);
    }
    for ((_, n), ids) in by.into_iter().filter(|(_, ids)| ids.len() > 1) {
        out.push(finding(
            LibCheck::DuplicatePins,
            format!("{} pins have the number {n}", ids.len()),
            Place::Symbol(ids),
        ));
    }
}

/// Gaps in the pin numbers, each drawing (display mode) alone as in [`duplicate_pins`]: the pins of one drawing
/// neither fill the gap of another nor, with names that are no numbers, switch its check off.
fn missing_pins(s: &Sheet, out: &mut Vec<LibFinding>) {
    let mut drawings: BTreeMap<i32, Vec<&str>> = BTreeMap::new();
    for p in pins(s) {
        let of = drawings.entry(p.owner_display_mode).or_default();
        of.push(number(p));
    }
    for (mode, numbers) in drawings {
        let Some(gaps) = missing_numbers(&numbers) else {
            continue;
        };
        let text = match mode {
            0 => format!("no pin {gaps}"),
            _ => format!("no pin {gaps} in the alternate drawing {mode}"),
        };
        out.push(finding(LibCheck::MissingPins, text, Place::Component));
    }
}

/// The numbers missing between 1 and the highest one, as `3, 5-8`. `None` = none missing, or not all are numbers.
fn missing_numbers(names: &[&str]) -> Option<String> {
    let numbers: Result<BTreeSet<u32>, _> = (names.iter())
        .filter(|n| !n.is_empty())
        .map(|n| n.parse::<u32>())
        .collect();
    let mut gaps = Vec::new();
    let mut last = 0u32;
    for n in numbers.ok()? {
        match n.saturating_sub(last) {
            0 | 1 => {}
            2 => gaps.push((last + 1).to_string()),
            _ => gaps.push(format!("{}-{}", last + 1, n - 1)),
        }
        last = n;
    }
    (!gaps.is_empty()).then(|| short_list(&gaps))
}

/// The first ten of a list and how many more there are.
pub fn short_list(list: &[String]) -> String {
    const SHOWN: usize = 10;
    let head: Vec<&str> = list.iter().take(SHOWN).map(String::as_str).collect();
    let head = head.join(", ");
    match list.len().saturating_sub(SHOWN) {
        0 => head,
        n => format!("{head} and {n} more"),
    }
}

fn pins_off_grid(s: &Sheet, grid: Coord, out: &mut Vec<LibFinding>) {
    if grid <= 0 {
        return;
    }
    for p in pins(s) {
        let text = match p.checked_pin_end() {
            Some(e) if e.x % grid == 0 && e.y % grid == 0 => continue,
            Some(e) => format!(
                "pin {} connects at {}, {} mil, not on the {} mil grid",
                number(p),
                short(to_mil(e.x)),
                short(to_mil(e.y)),
                short(to_mil(grid))
            ),
            None => format!("pin {} ends outside the drawing range", number(p)),
        };
        out.push(finding(
            LibCheck::PinOffGrid,
            text,
            Place::Symbol(vec![p.id]),
        ));
    }
}

/// A number with at most three decimals and no zeros behind them.
fn short(v: f64) -> String {
    let t = format!("{v:.3}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0" } else { t }.to_string()
}

/// Checks a footprint.
pub fn check_footprint(b: &Board, l: &Limits) -> Vec<LibFinding> {
    let mut out = Vec::new();
    duplicate_pads(b, &mut out);
    unnamed_pads(b, &mut out);
    for side in [Side::Top, Side::Bottom] {
        silk_over_pads(b, side, &mut out);
    }
    if let Some(bb) = extent(b).filter(|bb| !bb.contains(Point::ORIGIN)) {
        let mm = |v| short(to_mm(v));
        out.push(finding(
            LibCheck::OriginOutside,
            format!(
                "the origin is outside the component, which spans {}, {} to {}, {} mm",
                mm(bb.min.x),
                mm(bb.min.y),
                mm(bb.max.x),
                mm(bb.max.y)
            ),
            Place::Footprint {
                objects: Vec::new(),
                at: Point::ORIGIN,
            },
        ));
    }
    let outline = [Side::Top, Side::Bottom]
        .iter()
        .any(|s| !surface::drawn(b, Layer::Overlay(*s)).is_empty());
    if !outline {
        out.push(finding(
            LibCheck::NoOutline,
            "the footprint has no outline on the silkscreen",
            Place::Component,
        ));
    }
    if b.bodies().is_empty() {
        out.push(finding(
            LibCheck::NoBody,
            "the footprint has no 3D body",
            Place::Component,
        ));
    }
    thin_rings(b, l.ring, &mut out);
    out
}

/// Pads of one name. Pads without a name (mounting holes, thermal copper) are no duplicates.
fn duplicate_pads(b: &Board, out: &mut Vec<LibFinding>) {
    let mut by: BTreeMap<&str, Vec<&tr_model::Pad>> = BTreeMap::new();
    for p in b.pads().iter().filter(|p| !p.name.trim().is_empty()) {
        by.entry(p.name.trim()).or_default().push(p);
    }
    for (name, pads) in by.into_iter().filter(|(_, p)| p.len() > 1) {
        out.push(finding(
            LibCheck::DuplicatePads,
            format!("{} pads have the name {name}", pads.len()),
            Place::Footprint {
                objects: pads.iter().map(|p| p.id.into()).collect(),
                at: pads[0].position,
            },
        ));
    }
}

/// Pads with copper and no name. OUR definition, UNVERIFIED: a pad whose hole is not plated is a mounting hole and
/// needs no name; any other pad without one (thermal copper too) is listed, and the check can be switched off.
fn unnamed_pads(b: &Board, out: &mut Vec<LibFinding>) {
    let mounting = |p: &tr_model::Pad| p.hole.as_ref().is_some_and(|h| !h.plated);
    let unnamed = b.pads().iter().filter(|p| p.name.trim().is_empty());
    for p in unnamed.filter(|p| !mounting(p)) {
        let mm = |v| short(to_mm(v));
        out.push(finding(
            LibCheck::NoPadName,
            format!(
                "the pad at {}, {} mm has no name",
                mm(p.position.x),
                mm(p.position.y)
            ),
            Place::Footprint {
                objects: vec![p.id.into()],
                at: p.position,
            },
        ));
    }
}

/// Silkscreen on the copper of a pad: the ink reaches more than 1 µm into it. The designator and comment strings are
/// not counted, they get their place on the board.
fn silk_over_pads(b: &Board, side: Side, out: &mut Vec<LibFinding>) {
    let layer = Layer::Overlay(side);
    let mut ink = surface::drawn(b, layer);
    let own = |t: &tr_model::Text| {
        t.role != tr_model::TextRole::Free
            || [".designator", ".comment"].contains(&t.text.trim().to_lowercase().as_str())
    };
    for t in b.texts().iter().filter(|t| !own(t)) {
        ink.extend(surface::text_items(b, t, layer));
    }
    if ink.is_empty() {
        return;
    }
    for p in b.pads().iter() {
        for land in lands(b, p, side) {
            let bb = land.bbox();
            let hit: Vec<&surface::Item> = (ink.iter())
                .filter(|i| {
                    let apart = i.bb.min.x > bb.max.x
                        || i.bb.max.x < bb.min.x
                        || i.bb.min.y > bb.max.y
                        || i.bb.max.y < bb.min.y;
                    !apart && over(&land, &i.core)
                })
                .collect();
            let Some(first) = hit.first() else {
                continue;
            };
            let mut objects: Vec<ObjectId> = vec![p.id.into()];
            let ids: BTreeSet<u64> = hit.iter().map(|i| i.id).collect();
            objects.extend(ids.into_iter().map(ObjectId));
            let what = if p.name.trim().is_empty() {
                "a pad without a name".to_string()
            } else {
                format!("pad {}", p.name)
            };
            out.push(finding(
                LibCheck::SilkOverPad,
                format!("silkscreen over {what}"),
                Place::Footprint {
                    objects,
                    at: core_witness(&land, &first.core),
                },
            ));
            break;
        }
    }
}

fn over(land: &Core, ink: &Core) -> bool {
    let d = core_dist(land, ink);
    d == 0.0 || d - land.r - ink.r < -(UNITS_PER_UM as f64)
}

/// The copper of a pad on one side: its own shape and the regions that are its custom shape.
fn lands(b: &Board, p: &tr_model::Pad, side: Side) -> Vec<Core> {
    let n = b.copper_count().max(1);
    let index = if side == Side::Top { 0 } else { n - 1 };
    let tol = tr_geom::model::CONTOUR_TOL;
    let on_side = match &p.stack {
        PadStack::Smd { layer, .. } => *layer == Layer::Copper(index),
        PadStack::Through { .. } => true,
    };
    let shape = p.shape_on(index, n).filter(|_| on_side);
    let shape = shape.map(|s| tr_geom::model::pad_shape(s, p.position, p.rotation));
    let mut out: Vec<Core> = shape.iter().map(|s| core_of(s, tol)).collect();
    let custom = b.regions().iter().filter(|r| r.pad == Some(p.id));
    for r in custom.filter(|r| r.layer == Layer::Copper(index)) {
        out.push(surface::region_item(r).core);
    }
    out
}

/// The box around pads, silkscreen (without texts) and 3D bodies; `None` when there is none of them.
fn extent(b: &Board) -> Option<Rect> {
    let mut bb = Rect::EMPTY;
    for p in b.pads().iter() {
        bb = bb.union(p.bbox());
    }
    for side in [Side::Top, Side::Bottom] {
        for i in surface::drawn(b, Layer::Overlay(side)) {
            bb = bb.union(Rect::new(i.bb.min, i.bb.max));
        }
    }
    for x in b.bodies().iter() {
        bb = bb.union(x.outline.bbox());
    }
    (!bb.is_empty()).then_some(bb)
}

/// The copper around plated holes, measured by the annular ring check of the boards. That check skips a layer where
/// the pad has no copper; a plated hole with copper on no layer at all is listed here, whatever the limit.
fn thin_rings(b: &Board, ring: Coord, out: &mut Vec<LibFinding>) {
    let mut with_rule = BoardBuilder::from_board(b.clone());
    let own = b.rules().iter();
    let own = own.filter(|r| r.rule_type() == RuleType::MinimumAnnularRing);
    for id in own.map(|r| r.id).collect::<Vec<_>>() {
        with_rule.remove_rule(id);
    }
    let kind = RuleKind::MinAnnularRing { ring };
    with_rule.add_rule("Component Rule Check", 1, Scope::All, Scope::All, kind);
    let mut thinnest: BTreeMap<u64, (f64, Point)> = BTreeMap::new();
    for v in tr_geom::holes::check_annular_ring(&with_rule.build()) {
        let e = thinnest.entry(v.a).or_insert((v.actual, v.at));
        if v.actual < e.0 {
            *e = (v.actual, v.at);
        }
    }
    for (id, (actual, at)) in thinnest {
        let what = match b.pad(tr_model::PadId(id)) {
            Some(p) if p.name.trim().is_empty() => "a pad without a name".to_string(),
            Some(p) => format!("pad {}", p.name),
            None => "a via".to_string(),
        };
        out.push(finding(
            LibCheck::AnnularRing,
            format!(
                "{what} has {} mm of copper around its hole, less than {} mm",
                short(to_mm(actual as Coord)),
                short(to_mm(ring))
            ),
            Place::Footprint {
                objects: vec![ObjectId(id)],
                at,
            },
        ));
    }
    let n = b.copper_count().max(1);
    let empty = |s: &PadShape| matches!(s, PadShape::Simple { size_x, size_y, .. } if *size_x <= 0 || *size_y <= 0);
    for p in b.pads().iter() {
        let plated = p.hole.as_ref().is_some_and(|h| h.plated);
        let land = (0..n).filter_map(|l| p.shape_on(l, n)).any(|s| !empty(s));
        if !plated || land || b.regions().iter().any(|r| r.pad == Some(p.id)) {
            continue;
        }
        let what = match p.name.trim() {
            "" => "a pad without a name".to_string(),
            name => format!("pad {name}"),
        };
        out.push(finding(
            LibCheck::AnnularRing,
            format!("{what} has a plated hole and no copper around it"),
            Place::Footprint {
                objects: vec![p.id.into()],
                at: p.position,
            },
        ));
    }
}

/// Compares the pin numbers of a symbol with the pad names of its footprint. `map` = the pads of the pins that the
/// model sends to pads of another name. A pad without a pin is a place in the footprint `b`, its pads the objects.
pub fn check_pair(
    s: &Sheet,
    map: &BTreeMap<String, Vec<String>>,
    footprint: &str,
    b: &Board,
) -> Vec<LibFinding> {
    let pads: BTreeSet<&str> = b.pads().iter().map(|p| p.name.trim()).collect();
    let mut used: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for p in pins(s) {
        let n = number(p);
        if n.is_empty() || !seen.insert(n) {
            continue;
        }
        let wanted: Vec<&str> = match map.get(n) {
            Some(to) => to.iter().map(|t| t.trim()).collect(),
            None => vec![n],
        };
        for w in wanted {
            used.insert(w);
            if !pads.contains(w) {
                let through = if w == n {
                    String::new()
                } else {
                    format!(" (pad {w})")
                };
                out.push(finding(
                    LibCheck::PinWithoutPad,
                    format!("pin {n}{through} has no pad in {footprint}"),
                    Place::Symbol(vec![p.id]),
                ));
            }
        }
    }
    for pad in pads.iter().filter(|p| !p.is_empty() && !used.contains(*p)) {
        let same: Vec<&tr_model::Pad> = (b.pads().iter())
            .filter(|p| p.name.trim() == *pad)
            .collect();
        out.push(finding(
            LibCheck::PadWithoutPin,
            format!("pad {pad} of {footprint} has no pin"),
            Place::Footprint {
                objects: same.iter().map(|p| p.id.into()).collect(),
                at: same.first().map_or(Point::ORIGIN, |p| p.position),
            },
        ));
    }
    out
}

/// One line of the CSV file: the component, the check and what was found.
pub fn csv(rows: &[(String, LibFinding)]) -> String {
    let mut out = String::from("Component,Check,Finding\r\n");
    for (component, f) in rows {
        for (i, field) in [component, f.check.name(), &f.text].into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            tr_out::assembly::csv_field(&mut out, field);
        }
        out.push_str("\r\n");
    }
    out
}
