//! Design › Make PCB Library (QUEUE Q-493): a new footprint library from the components of a board file.
//!
//! The records of a component are taken as they are in the file. A small board with this component alone is written
//! through the PcbDoc writer, which moves it to the origin, turns it back to 0° and puts it on the top side – the
//! same code that saves a component moved, turned or flipped in the editor. What it writes, without component, net
//! and pour, are the records of the footprint.
//!
//! What the reference tool does with footprints that share a name and differ is UNVERIFIED: here every different one
//! is kept, the later ones as `NAME_2`, `NAME_3` … like the components of a schematic library made from sheets.
use super::*;
use crate::pcbwrite::{mil_text, set_or_add_key, snap_component_to_file_grid};
use std::path::Path;
use tr_model::pcb::PadStack;
use tr_model::shape::{Contour, Shape};
use tr_model::units::from_refeda;
use tr_model::{BoardBuilder, Component, ComponentId, ComponentParts, Point, Side};

/// The longest footprint name the library writer stores (see [`add_pcblib_footprint`]).
const MAX_NAME: usize = 31;

/// Points of two copies of a footprint may differ by this much and still be the same place: a component turned by an
/// odd angle has every point rounded to the file unit, once on the board and once when it is turned back.
const NEAR: Coord = from_refeda(3);

/// How far from the origin a component and its parts may lie to be taken: within it the flip, turn and move back to
/// the origin cannot overflow. A file can state any number and the reader saturates what does not fit (review PR 210
/// r1-1).
const REACH: Coord = 1 << 50;

/// The library of a board, not written yet, and what a user should know about it.
#[derive(Debug, Clone, Default)]
pub struct MadeLibrary {
    pub bytes: Vec<u8>,
    /// Footprint names in library order.
    pub footprints: Vec<String>,
    /// Components of the board the footprints were taken from.
    pub components: usize,
    /// Names given to footprints that differ from another one of the same name.
    pub other_look: Vec<String>,
    /// `NAME as OTHER`: names a library cannot hold.
    pub renamed: Vec<String>,
    /// Footprints whose components have different heights, descriptions or settings of their primitives that do not
    /// change the shape; those of one component were taken.
    pub values_differ: Vec<String>,
    /// `NAME (why)`: footprints that are not in the library.
    pub left_out: Vec<String>,
    /// Properties of the footprints that the library does not hold.
    pub lost: Vec<String>,
}

/// A different footprint of the board: its name there, its primitives at the origin, the components that have it.
struct Kind {
    name: String,
    parts: ComponentParts,
    of: Vec<ComponentId>,
    settings: Settings,
    /// Another component has other settings than the first.
    settings_differ: bool,
}

/// The footprints of the board file `doc`, each different one once. `target` = the library file they are meant for:
/// only temporary files are written beside it.
pub fn make_pcblib(doc: &[u8], target: &Path) -> crate::Result<MadeLibrary> {
    let (board, _, map) = crate::pcbdoc::read_pcbdoc_mapped("board", doc)?;
    let mut out = MadeLibrary::default();
    let source = Source::read(doc)?;
    let kinds = kinds_of(&board, &source, &map, &mut out.left_out);
    let names = names_of(&board, &kinds, &mut out);
    let mut lib = NewLibrary::default();
    for (k, name) in kinds.iter().zip(names) {
        match source.footprint(&board, &map, k, target) {
            Ok(data) => {
                for t in k.parts.texts.iter() {
                    // a text record holds 255 characters of one byte
                    if t.text.chars().any(|c| (c as u32) > 255) {
                        let line = format!("the string \"{}\" of {name}", t.text);
                        out.lost.push(line);
                    } else if t.text.chars().count() > 255 {
                        let head: String = t.text.chars().take(20).collect();
                        out.lost.push(format!(
                            "the string \"{head}…\" of {name} after 255 characters"
                        ));
                    }
                }
                out.lost.extend(source.models.missing(&data.models, &name));
                let mut heights = k.of.iter().filter_map(|c| board.component(*c));
                if k.settings_differ || heights.any(|c| c.height != data.height) {
                    out.values_differ.push(name.clone());
                }
                out.components += k.of.len();
                lib.footprints.push(Footprint { name, data });
            }
            Err(e) => out.left_out.push(format!("{} ({})", k.name, reason(&e))),
        }
    }
    if lib.footprints.is_empty() {
        return Err(err(match out.left_out.first() {
            Some(why) => format!("no footprint could be taken from the board: {why}"),
            None => "the board holds no component".into(),
        }));
    }
    out.footprints = lib.footprints.iter().map(|f| f.name.clone()).collect();
    let (bytes, hidden) = lib.bytes(&source.models)?;
    out.bytes = bytes;
    out.lost.extend(hidden);
    Ok(out)
}

/// The library of the board `board` as it would be saved now: `template` = the file it was read from. Only temporary
/// files are written, beside `target`.
pub fn make_pcblib_of(board: &Board, template: &[u8], target: &Path) -> crate::Result<MadeLibrary> {
    let doc = {
        let tmp = crate::temp::Temp::beside(target, "board.PcbDoc")?;
        crate::pcbwrite::write_pcbdoc(board, template, tmp.path())?;
        std::fs::read(tmp.path())?
    };
    make_pcblib(&doc, target)
}

impl MadeLibrary {
    /// Put the library in the place of the file at `path` in one step: the old file stays whole when the new one
    /// cannot be written.
    pub fn replace(&self, path: &Path) -> crate::Result<()> {
        let tmp = crate::temp::Temp::beside(path, "PcbLib")?;
        std::fs::write(tmp.path(), &self.bytes)?;
        tmp.replace(path)?;
        Ok(())
    }
}

/// Why a footprint is left out, without the records the writer's own check lists.
fn reason(e: &crate::Error) -> String {
    let e = e.to_string();
    if e.contains("self-check failed") {
        "its records cannot be put back to 0° on the top side".into()
    } else {
        e
    }
}

/// Names the file takes for one: it compares capital letters, so the micro sign and the Greek letter are the same.
fn same_name(a: &str, b: &str) -> bool {
    let big = |s: &str| s.chars().flat_map(char::to_uppercase).collect::<String>();
    big(a) == big(b)
}

/// The different footprints of the board, in the order of its components.
fn kinds_of(
    board: &Board,
    source: &Source,
    map: &crate::pcbdoc::SourceMap,
    left_out: &mut Vec<String>,
) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = Vec::new();
    for c in board.components().iter() {
        if c.footprint.trim().is_empty() {
            left_out.push(format!("{} (it has no footprint name)", c.designator));
            continue;
        }
        if !within_reach(c, &board.component_parts(c.id)) {
            let why = "it lies too far from the origin to be put back to 0° on the top side";
            left_out.push(format!("{} of {} ({why})", c.footprint, c.designator));
            continue;
        }
        let parts = unplaced(board, c, &without_own_texts(board.component_parts(c.id)));
        let index = map.recs.get(&tr_model::ObjectId::from(c.id).0);
        let settings = index.map_or_else(Settings::default, |(_, ix)| source.settings(*ix));
        let same = |k: &&mut Kind| {
            same_name(&k.name, &c.footprint)
                && k.settings.shapes == settings.shapes
                && same_footprint(&k.parts, &parts)
        };
        match kinds.iter_mut().find(same) {
            Some(k) => {
                k.of.push(c.id);
                k.settings_differ |= k.settings != settings;
            }
            None => kinds.push(Kind {
                name: c.footprint.clone(),
                parts,
                of: vec![c.id],
                settings,
                settings_differ: false,
            }),
        }
    }
    kinds
}

/// The names of the footprints in the library: a name that can stay as it is keeps it, whatever is made of the
/// others.
fn names_of(board: &Board, kinds: &[Kind], out: &mut MadeLibrary) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (i, k) in kinds.iter().enumerate() {
        let second = kinds[..i].iter().any(|b| same_name(&b.name, &k.name));
        let name = if !second && stored_name(&k.name) == k.name {
            k.name.clone()
        } else {
            let others = kinds.iter().enumerate().filter(|(j, _)| *j != i);
            let others: Vec<&String> = others.map(|(_, k)| &k.name).chain(&names).collect();
            let taken = |n: &str| others.iter().any(|t| same_name(t, n));
            free_name(&stored_name(&k.name), taken)
        };
        if second {
            out.other_look.push(name.clone());
        } else {
            let of = k.of.iter().filter_map(|c| board.component(*c));
            for c in of.filter(|c| c.footprint != name) {
                let line = format!("{} as {name}", c.footprint);
                if !out.renamed.contains(&line) {
                    out.renamed.push(line);
                }
            }
        }
        names.push(name);
    }
    names
}

/// `base`, or the first of `base_2`, `base_3` … that is not `taken`.
fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut free = base.to_string();
    let mut n = 2;
    while taken(&free) || is_reserved(&free) {
        let end = format!("_{n}");
        free = base.chars().take(MAX_NAME - end.len()).collect();
        free.push_str(&end);
        n += 1;
    }
    free
}

/// Storages of a library file that are no footprints.
fn is_reserved(name: &str) -> bool {
    let own = ["Library", "FileVersionInfo", "FileHeader"];
    own.iter().any(|r| r.eq_ignore_ascii_case(name))
}

/// The name a footprint can have in a library file; other characters become `_`.
fn stored_name(name: &str) -> String {
    let held = |c: char| {
        if (' '..='\u{ff}').contains(&c) {
            c
        } else {
            '_'
        }
    };
    let plain = name.trim().chars().map(|c| match c {
        '/' | '\\' | ':' | '!' | '|' => '_',
        '\u{3bc}' => '\u{b5}',
        c => held(c),
    });
    let cut: String = plain.take(MAX_NAME).collect();
    if cut.chars().all(|c| c == '.') {
        return "_".repeat(cut.len().max(1));
    }
    if is_reserved(&cut) {
        format!("{cut}_2")
    } else {
        cut
    }
}

/// The primitives without the strings that belong to the placed part, its designator and its comment. The special
/// strings `.Designator` / `.Comment` belong to the footprint.
fn without_own_texts(mut parts: ComponentParts) -> ComponentParts {
    parts
        .texts
        .retain(|t| t.role == tr_model::TextRole::Free || t.text.starts_with('.'));
    parts
}

/// Whether the place of component `c` and every place of its `parts` lie within [`REACH`] of the origin.
fn within_reach(c: &Component, p: &ComponentParts) -> bool {
    let ring = |r: &Contour| r.vertices.iter().map(|v| v.p).collect::<Vec<_>>();
    let mut at = vec![c.position];
    at.extend(p.pads.iter().map(|x| x.position));
    at.extend(p.vias.iter().map(|x| x.position));
    at.extend(p.texts.iter().map(|x| x.position));
    at.extend(p.arcs.iter().map(|x| x.center));
    at.extend(p.tracks.iter().flat_map(|x| [x.start, x.end]));
    at.extend(p.fills.iter().flat_map(|x| [x.corner1, x.corner2]));
    for r in &p.regions {
        at.extend(ring(&r.shape.outer));
        at.extend(r.shape.holes.iter().flat_map(ring));
    }
    for b in &p.bodies {
        at.push(b.position);
        at.extend(ring(&b.outline));
    }
    let reach = REACH.unsigned_abs();
    at.iter()
        .all(|q| q.x.unsigned_abs() <= reach && q.y.unsigned_abs() <= reach)
}

/// Component `c` with `parts` put back to the origin, 0° and the top side, on a board of its own.
fn unplaced(board: &Board, c: &Component, parts: &ComponentParts) -> ComponentParts {
    let mut b = BoardBuilder::new(board.copper_count(), 0);
    b.stackup(board.stackup().clone());
    let id = b.add_component_copy(c, parts);
    unplace(&mut b, id);
    b.board().component_parts(id)
}

/// Undo the placing of component `id`: the other side first, then the angle that is left, then the place.
fn unplace(b: &mut BoardBuilder, id: ComponentId) {
    let now = |b: &BoardBuilder| {
        let c = b.board().component(id);
        c.map_or((Point::ORIGIN, 0.0, Side::Top), |c| {
            (c.position, c.rotation, c.side)
        })
    };
    let (at, _, side) = now(b);
    if side == Side::Bottom {
        b.flip_component(id, at.x);
    }
    let (at, turned, _) = now(b);
    if turned != 0.0 {
        b.rotate_component(id, at, -turned);
        snap_component_to_file_grid(b, id);
    }
    b.translate(id, Point::ORIGIN - at);
    let bodies: Vec<_> = b.board().bodies_of(id).map(|x| x.id).collect();
    for x in bodies {
        if let Some(x) = b.body_mut(x) {
            // a body record holds three decimals
            x.rotation[2] = (x.rotation[2] * 1000.0).round() / 1000.0 % 360.0;
        }
    }
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= NEAR && (a.y - b.y).abs() <= NEAR
}

/// `b` becomes `a` when they are the same angle but for rounding.
fn settle_angle(a: f64, b: &mut f64) {
    let d = (a - *b).rem_euclid(360.0);
    if d.min(360.0 - d) < 1e-4 {
        *b = a;
    }
}

fn settle(a: Point, b: &mut Point) {
    if near(a, *b) {
        *b = a;
    }
}

fn settle_contour(a: &Contour, b: &mut Contour) {
    for (x, y) in a.vertices.iter().zip(&mut b.vertices) {
        settle(x.p, &mut y.p);
        if let (Some(x), Some(y)) = (&x.arc, &mut y.arc) {
            settle(x.center, &mut y.center);
        }
    }
}

fn settle_shape(a: &Shape, b: &mut Shape) {
    settle_contour(&a.outer, &mut b.outer);
    for (x, y) in a.holes.iter().zip(&mut b.holes) {
        settle_contour(x, y);
    }
}

/// What does not belong to a footprint – nets, ids, locks, unions, what the rules of the board say – at one value.
fn footprint_only(p: &mut ComponentParts) {
    let pads: BTreeMap<_, _> = p.pads.iter().enumerate().map(|(k, x)| (x.id, k)).collect();
    macro_rules! plain {
        ($($list:ident $Id:ident),*) => {$(
            for x in &mut p.$list {
                (x.id, x.component, x.net) = (tr_model::$Id(0), None, None);
                x.flags.locked = false;
            }
        )*};
    }
    plain!(pads PadId, tracks TrackId, arcs ArcId, fills FillId, regions RegionId, vias ViaId);
    for x in &mut p.pads {
        x.read_sides = x.mask_sides();
    }
    for x in &mut p.tracks {
        x.union_index = 0;
    }
    for x in &mut p.arcs {
        x.union_index = 0;
    }
    for x in &mut p.regions {
        let pad = x.pad.and_then(|q| pads.get(&q));
        x.pad = pad.map(|k| tr_model::PadId(*k as u64));
    }
    for x in &mut p.texts {
        (x.id, x.component) = (tr_model::TextId(0), None);
        x.flags.locked = false;
    }
    for x in &mut p.bodies {
        (x.id, x.component) = (tr_model::BodyId(0), None);
    }
    for x in &mut p.vias {
        if x.solder_mask == tr_model::Expansion::FromRules {
            (x.tented_top, x.tented_bottom) = (false, false);
        }
    }
}

/// Are these the primitives of the same footprint, both at the origin?
fn same_footprint(a: &ComponentParts, b: &ComponentParts) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let (mut a, mut b) = (a.clone(), b.clone());
    footprint_only(&mut a);
    footprint_only(&mut b);
    macro_rules! each {
        ($list:ident, |$x:ident, $y:ident| $do:block) => {
            for ($x, $y) in a.$list.iter().zip(&mut b.$list) {
                $do
            }
        };
    }
    each!(pads, |x, y| {
        settle(x.position, &mut y.position);
        settle_angle(x.rotation, &mut y.rotation);
    });
    each!(tracks, |x, y| {
        settle(x.start, &mut y.start);
        settle(x.end, &mut y.end);
    });
    each!(arcs, |x, y| {
        settle(x.center, &mut y.center);
        settle_angle(x.start_angle, &mut y.start_angle);
        settle_angle(x.end_angle, &mut y.end_angle);
    });
    each!(fills, |x, y| {
        settle(x.corner1, &mut y.corner1);
        settle(x.corner2, &mut y.corner2);
        settle_angle(x.rotation, &mut y.rotation);
    });
    each!(regions, |x, y| {
        settle_shape(&x.shape, &mut y.shape);
    });
    each!(texts, |x, y| {
        settle(x.position, &mut y.position);
        settle_angle(x.rotation, &mut y.rotation);
    });
    each!(bodies, |x, y| {
        settle(x.position, &mut y.position);
        for (x, y) in x.rotation.iter().zip(&mut y.rotation) {
            settle_angle(*x, y);
        }
        settle_contour(&x.outline, &mut y.outline);
        if x.outline == y.outline && x.extruded_origin().is_some() {
            // the outline says where it is: the origin of a cylinder is another one once its part was turned
            y.position = x.position;
        }
    });
    each!(vias, |x, y| {
        settle(x.position, &mut y.position);
    });
    a == b
}

impl LibModels {
    /// One line per model of `ids` that the file lists without its data, for the footprint `name`: its 3D body
    /// cannot be placed from the library (review PR 210 r1-2). A model the file does not list is not embedded and is
    /// not looked for here.
    fn missing(&self, ids: &[String], name: &str) -> Vec<String> {
        let mut out = Vec::new();
        for m in self.0.iter().filter(|m| m.stream.is_none()) {
            if m.id.is_empty() || !ids.contains(&m.id) {
                continue;
            }
            let named = parse_props(&m.record).get("NAME").map(str::to_string);
            let line = format!(
                "the 3D model {} of {name}: its data is not in the board file, the body cannot be placed",
                named.filter(|n| !n.is_empty()).unwrap_or_else(|| m.id.clone())
            );
            if !out.contains(&line) {
                out.push(line);
            }
        }
        out
    }
}

/// The streams of the board file the footprints are taken from.
struct Source {
    board6: Vec<u8>,
    components: Vec<Vec<u8>>,
    /// Records per kind byte, in file order.
    records: BTreeMap<u8, Vec<Vec<u8>>>,
    /// Places of the records of a component in `records`.
    owned: BTreeMap<usize, Vec<(u8, usize)>>,
    models: LibModels,
}

/// The records of one footprint.
struct Data {
    records: Vec<u8>,
    count: u32,
    models: Vec<String>,
    height: Coord,
    description: String,
    /// The primitives the records stand for.
    parts: ComponentParts,
}

/// What the records of a component say besides what the model knows, so that no difference is lost unseen.
#[derive(Debug, Default, PartialEq)]
struct Settings {
    /// Properties of regions and 3D bodies (colour, name, texture …): another value is another footprint.
    shapes: Vec<Vec<(String, String)>>,
    /// The other bytes of pads, vias, lines and texts. Their meaning is not all known, and some only repeat what a
    /// rule of the board gave, so another value is said and does not make another footprint.
    others: Vec<Vec<u8>>,
    description: String,
}

/// The properties of a region or body without its place, layer and ids.
fn shape_settings(p: tr_model::sch::Props) -> Vec<(String, String)> {
    let embedded = p.get("MODEL.MODELTYPE").map(str::trim) == Some("1");
    let place = |k: &str| {
        let ids = ["MODELID", "MODEL.CHECKSUM"];
        [
            "V7_LAYER",
            "MODEL.2D.X",
            "MODEL.2D.Y",
            "MODEL.3D.ROTZ",
            "BODYPROJECTION",
            "PADINDEX",
            "UNIONINDEX",
            "SUBPOLYINDEX",
            "UNIQUEID",
        ]
        .contains(&k)
            // the id of an extruded shape is made anew for every turn
            || (!embedded && ids.contains(&k))
    };
    let all = p.0.into_iter().map(|(k, v)| (k.to_uppercase(), v));
    all.filter(|(k, _)| !place(k)).collect()
}

/// A pad, via, line, fill or text record with everything blank that the model compares or that says where it is.
/// `at` = its head, see [`head_at`].
fn record_settings(kind: u8, r: &[u8], at: usize) -> Vec<u8> {
    use crate::smartunion::{ARC_UNION_OFFSET, TRACK_UNION_OFFSET};
    let mut r = r.to_vec();
    // locked, runs along a pour, tented on the top / bottom
    let known_flags = crate::pcbdoc::PRIM_UNLOCKED | 0x0002 | 0x0020 | 0x0040;
    let flags = u16::from_le_bytes([r[at + 1], r[at + 2]]) & !known_flags;
    let known: &[(usize, usize)] = match kind {
        // place, sizes, hole, shapes, angle; mask and paste; layer code
        2 => &[(13, 60), (86, 94), (101, 103), (114, 118)],
        3 => &[(13, 31), (54, 58), (66, 67)],
        4 => &[
            (13, 33),
            (41, 45),
            (TRACK_UNION_OFFSET, TRACK_UNION_OFFSET + 4),
        ],
        1 => &[(13, 45), (52, 56), (ARC_UNION_OFFSET, ARC_UNION_OFFSET + 4)],
        6 => &[(13, 37), (42, 46)],
        // place, height, angle, mirrored; number of the wide string; layer code
        5 => &[(13, 36), (115, 119), (226, 230)],
        _ => &[],
    };
    for (from, to) in [(0, 13)].iter().chain(known) {
        let end = (at + to).min(r.len());
        if let Some(b) = r.get_mut(at + from..end) {
            b.fill(0);
        }
    }
    if kind == 2 {
        // the angle of a slot against its pad, in the block after the geometry
        let per = u32_at(&r, at - 4).map(|n| at + n + 4 + 267);
        if let Some(b) = per.and_then(|p| r.get_mut(p..p + 8)) {
            b.fill(0);
        }
    }
    r.extend(flags.to_le_bytes());
    r
}

/// Kind bytes in the order the records go into a footprint.
const KINDS: [u8; 8] = [2, 3, 4, 1, 6, 11, 5, 12];

/// Offset of the common head (layer, flags, net, pour, component) in a record of `kind`.
fn head_at(kind: u8, r: &[u8]) -> crate::Result<usize> {
    let mut at = 1;
    if kind == 2 {
        for _ in 0..4 {
            at += 4 + u32_at(r, at).ok_or_else(|| err("pad record too short"))?;
        }
    }
    let at = at + 4;
    if r.len() < at + 13 {
        return Err(err(format!("record of kind {kind} too short")));
    }
    Ok(at)
}

/// Give the record to component `index` (`0xffff` = none), without net and pour. In a library nothing is locked.
fn set_owner(kind: u8, r: &mut [u8], index: u16) -> crate::Result<()> {
    let at = head_at(kind, r)?;
    let flags = u16::from_le_bytes([r[at + 1], r[at + 2]]) | crate::pcbdoc::PRIM_UNLOCKED;
    r[at + 1..at + 3].copy_from_slice(&flags.to_le_bytes());
    r[at + 3..at + 7].fill(0xff);
    r[at + 7..at + 9].copy_from_slice(&index.to_le_bytes());
    Ok(())
}

/// The property text of a region or 3D body record, as a range.
fn props_range(r: &[u8]) -> Option<std::ops::Range<usize>> {
    let from = 5 + 22;
    let range = from..from + u32_at(r, 5 + 18)?;
    r.get(range.clone()).map(|_| range)
}

/// The region of a custom pad shape names its pad by the place of the pad record, from 1.
fn set_pad_index(r: &mut Vec<u8>, at: usize) -> crate::Result<()> {
    let range = props_range(r).ok_or_else(|| err("region record too short"))?;
    let mut text = r[range.clone()].to_vec();
    set_or_add_key(&mut text, "PADINDEX", &at.to_string());
    let len = text.len() as u32;
    r.splice(range, text);
    r[5 + 18..5 + 22].copy_from_slice(&len.to_le_bytes());
    let whole = (r.len() - 5) as u32;
    r[1..5].copy_from_slice(&whole.to_le_bytes());
    Ok(())
}

impl Source {
    fn read(doc: &[u8]) -> crate::Result<Source> {
        let mut c = cfb::CompoundFile::open(std::io::Cursor::new(doc))
            .map_err(|e| err(format!("not a compound file: {e}")))?;
        let mut records = BTreeMap::new();
        let mut owned: BTreeMap<usize, Vec<(u8, usize)>> = BTreeMap::new();
        for kind in KINDS {
            let d = stream(&mut c, kind_stream(kind)).unwrap_or_default();
            let all: Vec<Vec<u8>> = kind_records(&d)?.into_iter().map(<[u8]>::to_vec).collect();
            for (ix, r) in all.iter().enumerate() {
                let at = head_at(kind, r)?;
                let owner = u16::from_le_bytes([r[at + 7], r[at + 8]]);
                owned.entry(owner.into()).or_default().push((kind, ix));
            }
            records.insert(kind, all);
        }
        let list = stream(&mut c, "/Components6/Data").unwrap_or_default();
        let mut components = Vec::new();
        let mut at = 0;
        while let Some(n) = u32_at(&list, at) {
            let end = (at + 4 + n).min(list.len());
            components.push(list[at..end].to_vec());
            at = end;
        }
        let data = stream(&mut c, "/Models/Data").unwrap_or_default();
        let mut models = LibModels::default();
        let mut at = 0;
        while let Some(record) = u32_at(&data, at).and_then(|n| data.get(at + 4..at + 4 + n)) {
            at += 4 + record.len();
            models.0.push(LibModel {
                id: parse_props(record).get("ID").unwrap_or("").to_string(),
                record: record.to_vec(),
                stream: stream(&mut c, &format!("/Models/{}", models.0.len())),
            });
        }
        Ok(Source {
            board6: stream(&mut c, "/Board6/Data").unwrap_or_default(),
            components,
            records,
            owned,
            models,
        })
    }

    /// What the records of the component `index` say beyond the places and shapes the model compares.
    fn settings(&self, index: usize) -> Settings {
        let mut out = Settings::default();
        let owned = self.owned.get(&index).map_or(&[][..], Vec::as_slice);
        for (kind, ix) in owned {
            let r = &self.records[kind][*ix];
            if matches!(kind, 11 | 12) {
                let p = parse_props(props_range(r).map_or(&[][..], |x| &r[x]));
                out.shapes.push(shape_settings(p));
            } else if let Ok(at) = head_at(*kind, r) {
                let own_text = *kind == 5 && [40, 41].iter().any(|k| r.get(at + k) == Some(&1));
                if !own_text {
                    out.others.push(record_settings(*kind, r, at));
                }
            }
        }
        let description = self.components.get(index).and_then(|r| {
            let p = parse_props(r.get(4..)?);
            p.get("FOOTPRINTDESCRIPTION").map(str::to_string)
        });
        out.description = description.unwrap_or_default();
        out
    }

    /// The records of the footprint `k`. The component needing the least work gives them: on the top side, not
    /// turned; when it cannot be written, the next one is tried.
    fn footprint(
        &self,
        board: &Board,
        map: &crate::pcbdoc::SourceMap,
        k: &Kind,
        target: &Path,
    ) -> crate::Result<Data> {
        let mut from: Vec<&Component> = k.of.iter().filter_map(|c| board.component(*c)).collect();
        from.sort_by_key(|c| {
            let odd = c.rotation.rem_euclid(90.0) != 0.0;
            (c.side == Side::Bottom, odd, c.rotation != 0.0)
        });
        let mut first = None;
        for c in from.into_iter().take(4) {
            match self.taken_from(board, map, c, target) {
                Ok(d) => return Ok(d),
                Err(e) => first = first.or(Some(e)),
            }
        }
        Err(first.unwrap_or_else(|| err("no component has it")))
    }

    fn taken_from(
        &self,
        board: &Board,
        map: &crate::pcbdoc::SourceMap,
        c: &Component,
        target: &Path,
    ) -> crate::Result<Data> {
        let (index, record) = (map.recs.get(&tr_model::ObjectId::from(c.id).0))
            .and_then(|(_, ix)| self.components.get(*ix).map(|r| (*ix, r)))
            .ok_or_else(|| err("its record cannot be found"))?;
        let small = self.alone(index, record, board.component_parts(c.id).len())?;
        let (placed, _, small_map) = crate::pcbdoc::read_pcbdoc_mapped("footprint", &small)?;
        let id = (placed.components().iter().next())
            .ok_or_else(|| err("its record cannot be read"))?
            .id;
        let mut b = BoardBuilder::from_board(placed);
        unplace(&mut b, id);
        let at_origin = b.build();
        let tmp = crate::temp::Temp::beside(target, "part.PcbDoc")?;
        crate::pcbwrite::write_pcbdoc(&at_origin, &small, tmp.path())?;
        let written = std::fs::read(tmp.path())?;
        drop(tmp);
        self.footprint_data(&written, &at_origin, &small_map, c, record)
    }

    /// The records of the written small board as those of a footprint.
    fn footprint_data(
        &self,
        written: &[u8],
        at_origin: &Board,
        map: &crate::pcbdoc::SourceMap,
        c: &Component,
        record: &[u8],
    ) -> crate::Result<Data> {
        let own: std::collections::BTreeSet<usize> = at_origin
            .texts()
            .iter()
            .filter(|t| t.role != tr_model::TextRole::Free && !t.text.starts_with('.'))
            .filter_map(|t| map.recs.get(&tr_model::ObjectId::from(t.id).0))
            .map(|(_, ix)| *ix)
            .collect();
        let mut comp = cfb::CompoundFile::open(std::io::Cursor::new(written))
            .map_err(|e| err(format!("written footprint: {e}")))?;
        let (mut records, mut count, mut models) = (Vec::new(), 0u32, Vec::new());
        for kind in KINDS {
            let d = stream(&mut comp, kind_stream(kind)).unwrap_or_default();
            for (ix, r) in kind_records(&d)?.into_iter().enumerate() {
                if kind == 5 && own.contains(&ix) {
                    continue;
                }
                let mut r = r.to_vec();
                set_owner(kind, &mut r, 0xffff)?;
                if kind == 5 {
                    // the library has no table of wide strings for it
                    if let Some(at) = r.get_mut(5 + 115..5 + 119) {
                        at.fill(0);
                    }
                }
                if kind == 12 {
                    let p = parse_props(props_range(&r).map_or(&[][..], |x| &r[x]));
                    models.extend(p.get("MODELID").map(str::to_string));
                }
                records.extend(r);
                count += 1;
            }
        }
        let parts = at_origin.components().iter().next();
        let parts = parts.map(|c| at_origin.component_parts(c.id));
        let record = parse_props(record.get(4..).unwrap_or(&[]));
        Ok(Data {
            records,
            count,
            models,
            height: c.height,
            description: record.get("FOOTPRINTDESCRIPTION").unwrap_or("").to_string(),
            parts: without_own_texts(parts.unwrap_or_default()),
        })
    }

    /// A board file with one component alone: its records as they are, without nets and pours. `expected` = the
    /// number of its objects on the board.
    fn alone(&self, index: usize, record: &[u8], expected: usize) -> crate::Result<Vec<u8>> {
        let index = u16::try_from(index).map_err(|_| err("too many components"))?;
        let mut mem = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new()))?;
        let mut put = |path: &str, d: &[u8]| -> crate::Result<()> {
            if let Some((dir, _)) = path.rsplit_once('/') {
                if !dir.is_empty() && !mem.exists(dir) {
                    mem.create_storage_all(dir)?;
                }
            }
            mem.create_stream(path)?.write_all(d)?;
            Ok(())
        };
        put("/Board6/Data", &self.board6)?;
        put("/Components6/Data", record)?;
        put("/Components6/Header", &1u32.to_le_bytes())?;
        let mut pads: Vec<usize> = Vec::new();
        for kind in KINDS {
            let mut out = Vec::new();
            let mut n = 0u32;
            for (ix, r) in self.records[&kind].iter().enumerate() {
                let at = head_at(kind, r)?;
                if r[at + 7..at + 9] != index.to_le_bytes() {
                    continue;
                }
                let mut r = r.clone();
                set_owner(kind, &mut r, 0)?;
                if kind == 2 {
                    pads.push(ix);
                }
                if kind == 11 {
                    let p = parse_props(props_range(&r).map_or(&[][..], |x| &r[x]));
                    if let Some(pad) = p.get_i64("PADINDEX").filter(|n| *n > 0) {
                        let pad = usize::try_from(pad - 1).ok();
                        let mine = pads.iter().position(|p| Some(*p) == pad);
                        let mine = mine.ok_or_else(|| {
                            err("a custom pad shape belongs to a pad of another component")
                        })?;
                        set_pad_index(&mut r, mine + 1)?;
                    }
                }
                out.extend(r);
                n += 1;
            }
            if n > 0 {
                let data = kind_stream(kind);
                put(data, &out)?;
                put(&data.replace("/Data", "/Header"), &n.to_le_bytes())?;
            }
        }
        mem.flush()?;
        let bytes = mem.into_inner().into_inner();
        let (small, _) = crate::pcbdoc::read_pcbdoc_bytes("footprint", &bytes)?;
        let got = small.components().iter().next().map(|c| c.id);
        let got = got.map_or(0, |c| small.component_parts(c).len());
        if got != expected {
            return Err(err(format!(
                "{got} of {expected} objects could be read alone"
            )));
        }
        Ok(bytes)
    }
}

struct Footprint {
    name: String,
    data: Data,
}

#[derive(Default)]
struct NewLibrary {
    footprints: Vec<Footprint>,
}

impl NewLibrary {
    /// The library file, read back before it is returned.
    fn bytes(&self, models: &LibModels) -> crate::Result<(Vec<u8>, Vec<String>)> {
        let template = empty_pcblib_bytes()?;
        let mut streams = lib_streams(&template)?;
        let list = streams
            .iter_mut()
            .find(|(n, _)| n == "/Library/Data")
            .ok_or_else(|| err("library without Library/Data"))?;
        let names: Vec<String> = self.footprints.iter().map(|f| f.name.clone()).collect();
        list.1 = with_list(&list.1, &names)?;
        let used = |m: &&LibModel| {
            m.stream.is_some()
                && self
                    .footprints
                    .iter()
                    .any(|f| f.data.models.contains(&m.id))
        };
        let used: Vec<&LibModel> = models.0.iter().filter(used).collect();
        if !used.is_empty() {
            let mut d = Vec::new();
            for (k, m) in used.iter().enumerate() {
                d.extend((m.record.len() as u32).to_le_bytes());
                d.extend_from_slice(&m.record);
                let packed = m.stream.clone().unwrap_or_default();
                streams.push((format!("/Library/Models/{k}"), packed));
            }
            let count = (used.len() as u32).to_le_bytes().to_vec();
            streams.push(("/Library/Models/Data".into(), d));
            streams.push(("/Library/Models/Header".into(), count));
            streams.push(("/Library/ModelsNoEmbed/Data".into(), Vec::new()));
            streams.push(("/Library/ModelsNoEmbed/Header".into(), vec![0; 4]));
        }
        for f in &self.footprints {
            let mut data = pascal_entry(&f.name);
            data.extend_from_slice(&f.data.records);
            let params = crate::records::write_text_record(&tr_model::sch::Props(vec![
                ("PATTERN".into(), f.name.clone()),
                ("HEIGHT".into(), mil_text(f.data.height)),
                ("DESCRIPTION".into(), f.data.description.clone()),
                ("ITEMGUID".into(), String::new()),
                ("REVISIONGUID".into(), String::new()),
            ]));
            for (leaf, d) in [
                ("Data", data),
                ("Header", f.data.count.to_le_bytes().to_vec()),
                ("Parameters", params),
                ("WideStrings", vec![1, 0, 0, 0, 0]),
            ] {
                streams.push((format!("/{}/{leaf}", f.name), d));
            }
        }
        let out = crate::records::compound_like_bytes(Some(&template), &streams)?;
        let hidden = self.check(&out)?;
        Ok((out, hidden))
    }

    /// Every footprint reads back with the primitives it was made of. Returns what the library view does not show.
    fn check(&self, bytes: &[u8]) -> crate::Result<Vec<String>> {
        let (back, notes) = read_pcblib_reported(bytes)?;
        if let Some(n) = notes.iter().find(|n| !is_limit(n)) {
            return Err(err(format!("the new library did not read back: {n}")));
        }
        for f in &self.footprints {
            let read = (back.iter().find(|b| b.name == f.name))
                .ok_or_else(|| err(format!("the new library reads back without {}", f.name)))?;
            if !same_footprint(&in_library(&f.data.parts), &in_library(&all_of(read))) {
                return Err(err(format!("{} did not read back as it was", f.name)));
            }
        }
        Ok(notes)
    }
}

/// Every primitive of a library footprint.
fn all_of(f: &LibFootprint) -> ComponentParts {
    macro_rules! all {
        ($($list:ident),*) => {
            ComponentParts {
                $($list: f.board.$list().iter().cloned().collect(),)*
                copper: f.board.copper_count(),
                hand_placed: Default::default(),
            }
        };
    }
    all!(pads, tracks, arcs, fills, regions, texts, bodies, vias)
}

/// The primitives counted on the two copper layers of a library.
fn in_library(p: &ComponentParts) -> ComponentParts {
    let mut p = p.clone();
    let bottom = p.copper.saturating_sub(1);
    // what stands on inner layers is in the records, but the library view has no place for it (said by a note)
    macro_rules! outer {
        ($($list:ident),*) => {$(
            p.$list.retain(|x| !matches!(x.layer, tr_model::Layer::Copper(k) if k > 0 && k < bottom));
        )*};
    }
    outer!(tracks, arcs, fills, regions, texts);
    macro_rules! layers {
        ($($list:ident),*) => {$(
            for x in &mut p.$list {
                if x.layer == tr_model::Layer::Copper(bottom) {
                    x.layer = tr_model::Layer::Copper(1);
                }
            }
        )*};
    }
    layers!(tracks, arcs, fills, regions, texts);
    for v in &mut p.vias {
        v.refit(p.copper, 2);
    }
    for x in &mut p.pads {
        match &mut x.stack {
            PadStack::Through { per_layer, .. } => per_layer.clear(),
            PadStack::Smd { layer, .. } if *layer == tr_model::Layer::Copper(bottom) => {
                *layer = tr_model::Layer::Copper(1);
            }
            PadStack::Smd { .. } => {}
        }
    }
    p.copper = 2;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_file_takes_for_one_are_one_name() {
        assert!(same_name("C10\u{b5}F", "c10\u{3bc}f"));
        assert_eq!(stored_name("C10\u{3bc}F"), "C10\u{b5}F");
        assert_eq!(stored_name("A/B:\u{3a9}"), "A_B__");
        assert_eq!(stored_name(".."), "__");
        assert_eq!(stored_name("library"), "library_2");
        let taken = |n: &str| ["A", "a_2"].iter().any(|t| same_name(t, n));
        assert_eq!(free_name("A", taken), "A_3");
    }
}
