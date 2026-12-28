//! A component taken from a board FILE as a footprint that can be placed on another board. The PcbDoc writer stores an
//! added component from the records it was placed from ([`tr_model::FootprintRecords`]); a component copied from
//! another board has none, so the board it is pasted on could not be saved. Here those records are made from the
//! component's own ones: a board file with nothing but this component, moved to the origin, turned to 0° and put on
//! the top side by the PcbDoc writer itself.
//!
//! Lengths are rounded to the file's grid (1e-4 mil) in that file. The parts to place are therefore taken from it
//! too: turned and moved back they are within [`GRID_ERROR`] of the original, and exactly what the writer expects.
//!
//! Licence: MIT OR Apache-2.0.

use crate::pcbdoc::{read_pcbdoc_mapped, Rec};
use crate::pcbwrite::{snap_component_to_file_grid, write_pcbdoc};
use std::collections::BTreeSet;
use std::sync::Arc;
use tr_model::shape::Contour;
use tr_model::units::{norm_deg, FILE_UNIT_REFEDA};
use tr_model::{
    Board, BoardBuilder, BodyModel, Component, ComponentId, ComponentParts, Coord,
    FootprintRecords, Point, Side, TextId, TextRole,
};

/// The largest shift of a primitive that went through the footprint, on each axis: two steps of the file's grid
/// (1e-4 mil). A part turned by an odd angle was rounded when it was turned, is rounded again on the way back to 0° and
/// once more at its new place; parts turned by 90° do not move at all.
pub const GRID_ERROR: Coord = 2 * FILE_UNIT_REFEDA;

/// How far from the origin a component and its parts may lie to be taken: within it the turns and moves of [`take`]
/// cannot overflow. A file can state any number and the reader saturates what does not fit (review PR 229 r1-1).
const REACH: Coord = 1 << 50;

/// The error when component `id` of `board`, or a place of one of its parts, lies further than [`REACH`] from the
/// origin.
fn within_reach(board: &Board, id: ComponentId) -> crate::Result<()> {
    let Some(c) = board.component(id) else {
        return Ok(());
    };
    let p = board.component_parts(id);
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
    let far = |q: &Point| q.x.unsigned_abs().max(q.y.unsigned_abs()) > REACH.unsigned_abs();
    if at.iter().any(far) {
        return Err(err(format!(
            "component {}: it lies too far from the origin to be taken to another board",
            c.designator
        )));
    }
    Ok(())
}

fn err(m: impl Into<String>) -> crate::Error {
    crate::Error::Format(m.into())
}

/// A component to add to another board: its parts (at their places on the source board, nets of the source board) and
/// the records the writer needs.
#[derive(Debug, Clone)]
pub struct TakenComponent {
    pub id: ComponentId,
    pub parts: ComponentParts,
    pub records: Arc<FootprintRecords>,
}

/// The components `ids` of `edited`, a board read from the file `template` and edited since.
pub fn take_components(
    edited: &Board,
    template: &[u8],
    ids: &[ComponentId],
) -> crate::Result<Vec<TakenComponent>> {
    let mut out: Vec<TakenComponent> = Vec::new();
    // placed from a library and not saved since: the records are there
    let known = |id: &ComponentId| edited.footprint_records(*id);
    let wanted: Vec<ComponentId> = ids.iter().filter(|c| known(c).is_none()).copied().collect();
    for id in &wanted {
        within_reach(edited, *id)?;
    }
    let mut made = made(edited, template, &wanted)?.into_iter();
    for id in ids {
        out.push(match known(id) {
            Some(r) => TakenComponent {
                id: *id,
                parts: edited.component_parts(*id),
                records: r.clone(),
            },
            None => made
                .next()
                .ok_or_else(|| err("a component was not taken"))?,
        });
    }
    Ok(out)
}

fn made(
    edited: &Board,
    template: &[u8],
    ids: &[ComponentId],
) -> crate::Result<Vec<TakenComponent>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    // one pass over the whole file, then every component from the small one
    let small = written(&only(edited, ids), &without_board_data(template)?)?;
    let small = without_layer_pairs(&small)?;
    let (board, _, _) = read_pcbdoc_mapped(edited.name(), &small)?;
    let places: Vec<ComponentId> = board.components().iter().map(|c| c.id).collect();
    // the file keeps the order of the board
    let order: Vec<ComponentId> = (edited.components().iter())
        .map(|c| c.id)
        .filter(|c| ids.contains(c))
        .collect();
    if places.len() != order.len() {
        return Err(err("the components of the reduced file differ"));
    }
    let mut kinds: Vec<(Arc<FootprintRecords>, ComponentParts)> = Vec::new();
    let mut out = Vec::new();
    for id in ids {
        let at = order.iter().position(|c| c == id);
        let at = at.ok_or_else(|| err("the component is not on the board"))?;
        out.push(take(edited, *id, &board, places[at], &small, &mut kinds)?);
    }
    Ok(out)
}

/// `b` with nothing but the components `keep` and what belongs to them.
fn only(b: &Board, keep: &[ComponentId]) -> Board {
    let keep: BTreeSet<ComponentId> = keep.iter().copied().collect();
    let kept = |c: Option<ComponentId>| c.is_some_and(|c| keep.contains(&c));
    let mut o = BoardBuilder::from_board(b.clone());
    while !o.board().dimensions().is_empty() {
        o.remove_dimension(0);
    }
    for p in b.polygons().iter() {
        o.remove(p.id);
    }
    for c in b.components().iter().filter(|c| !keep.contains(&c.id)) {
        o.remove(c.id);
    }
    macro_rules! free {
        ($($s:ident),*) => {$(
            for x in b.$s().iter().filter(|x| x.component.is_none()) {
                o.remove(x.id);
            }
        )*};
    }
    free!(pads, tracks, arcs, vias, fills, texts, bodies);
    for r in b.regions().iter().filter(|r| !kept(r.component)) {
        let pad = r.pad.and_then(|p| b.pad(p));
        if !kept(pad.and_then(|p| p.component)) {
            o.remove(r.id);
        }
    }
    o.build()
}

/// The bytes the PcbDoc writer makes of `b`. It writes files, so this goes through one in the temporary folder.
fn written(b: &Board, template: &[u8]) -> crate::Result<Vec<u8>> {
    let name = format!("tracetium-part-{}", std::process::id());
    let file = crate::temp::Temp::beside(&std::env::temp_dir().join(name), "PcbDoc")?;
    write_pcbdoc(b, template, file.path())?;
    Ok(std::fs::read(file.path())?)
}

/// `file` with nothing in the streams that say something about the whole board and nothing about a component: unrouted
/// connections, dimensions, texts of coordinates, embedded boards … The writer removes nothing from a file while their
/// layout is unknown or a dimension is attached to what goes.
fn without_board_data(file: &[u8]) -> crate::Result<Vec<u8>> {
    const BOARD_DATA: [&str; 7] = [
        "Connections6",
        "Coordinates6",
        "Dimensions6",
        "EmbeddedBoards6",
        "FromTos6",
        "PinPairsSection",
        "WaivedViolations",
    ];
    let mut streams = crate::pcbwrite_remove::read_streams(file)?;
    let mut any = false;
    for (name, d) in &mut streams {
        let (storage, part) = name
            .trim_start_matches('/')
            .split_once('/')
            .unwrap_or_default();
        if !BOARD_DATA.contains(&storage) {
            continue;
        }
        if part == "Header" {
            // the number of records
            any |= d.iter().any(|b| *b != 0);
            d.iter_mut().for_each(|b| *b = 0);
        } else {
            any |= !d.is_empty();
            d.clear();
        }
    }
    if !any {
        return Ok(file.to_vec());
    }
    crate::records::compound_like_bytes(Some(file), &streams)
}

/// `file` without the pairs of mechanical layers: a flip would move objects to the partner layer, and the writer
/// places a footprint without knowing the pairs. Only the key names change, not their length.
fn without_layer_pairs(file: &[u8]) -> crate::Result<Vec<u8>> {
    const KEY: &[u8] = b"|MECHPAIR";
    let mut streams = crate::pcbwrite_remove::read_streams(file)?;
    let board = |n: &str| n.trim_start_matches('/') == "Board6/Data";
    for (_, d) in streams.iter_mut().filter(|(n, _)| board(n)) {
        for at in 0..d.len().saturating_sub(KEY.len()) {
            if d[at..].starts_with(KEY) {
                d[at + 5] = b'X';
            }
        }
    }
    crate::records::compound_like_bytes(Some(file), &streams)
}

/// An angle as the text of a 3D body record keeps it: three decimals.
fn file_angle(a: f64) -> f64 {
    norm_deg((a * 1000.0).round() / 1000.0)
}

/// The angle an upright component of the top side has after a flip.
fn flipped_angle() -> f64 {
    let mut b = BoardBuilder::new(2, 0);
    let c = b.add_component("", "", Point::ORIGIN, 0.0, Side::Top);
    b.flip_component(c, 0);
    b.board().component(c).map_or(0.0, |c| c.rotation)
}

/// Component `c` of `board` (the content of `file`) for component `id` of `source`. `kinds` = the footprints made so
/// far: equal ones share their records.
fn take(
    source: &Board,
    id: ComponentId,
    board: &Board,
    c: ComponentId,
    file: &[u8],
    kinds: &mut Vec<(Arc<FootprintRecords>, ComponentParts)>,
) -> crate::Result<TakenComponent> {
    let from = source.component(id);
    let from = from.ok_or_else(|| err("the component is not on the board"))?;
    let was = source.component_parts(id);
    let name = (&from.footprint, &from.library);
    for (records, parts) in kinds.iter() {
        if (&records.name, &records.library) == name {
            if let Ok(parts) = placed(source, from, &was, parts) {
                let records = records.clone();
                return Ok(TakenComponent { id, parts, records });
            }
        }
    }
    // turned back and put on the top side in this order: the opposite of how a footprint gets to its place. The writer
    // stores one of the two at a time (a 3D body of the bottom side turns the other way round)
    let mut alone = only(board, &[c]);
    let mut file = file.to_vec();
    let place = |b: &Board| b.component(c).map_or(Point::ORIGIN, |c| c.position);
    let upright = match from.side {
        Side::Top => 0.0,
        Side::Bottom => flipped_angle(),
    };
    let turn = norm_deg(upright - from.rotation);
    if turn != 0.0 {
        let mut b = BoardBuilder::from_board(alone);
        b.rotate_component(c, place(b.board()), turn);
        snap_component_to_file_grid(&mut b, c);
        file = written(&b.build(), &file)?;
        alone = read_pcbdoc_mapped(board.name(), &file)?.0;
    }
    let mut b = BoardBuilder::from_board(alone);
    let Some(c) = b.board().components().iter().next().map(|c| c.id) else {
        return Err(err("the component is not in the reduced file"));
    };
    if from.side == Side::Bottom {
        let x = b.board().component(c).map_or(0, |c| c.position.x);
        b.flip_component(c, x);
    }
    let at = b.board().component(c).map_or(Point::ORIGIN, |c| c.position);
    b.translate(c, Point::ORIGIN - at);
    let data = footprint_only(&written(&b.build(), &file)?, &from.designator)?;
    let (fp, _) = crate::pcbdoc::read_pcbdoc_bytes(&from.footprint, &data)?;
    let Some(only) = fp.components().iter().next() else {
        return Err(err("the footprint has no component"));
    };
    let parts = fp.component_parts(only.id);
    let records = Arc::new(FootprintRecords {
        library: from.library.clone(),
        name: from.footprint.clone(),
        format: "refeda-pcbdoc".into(),
        data,
    });
    let at_place = placed(source, from, &was, &parts).map_err(|what| {
        err(format!(
            "component {}: its {what} cannot be taken to another board",
            from.designator
        ))
    })?;
    kinds.push((records.clone(), parts));
    Ok(TakenComponent {
        id,
        parts: at_place,
        records,
    })
}

/// The footprint `parts` at the place of `c`, a component of `source`, with its nets and its own strings; the error
/// names what is not as on the board. The steps are those the writer checks an added component with.
fn placed(
    source: &Board,
    c: &Component,
    was: &ComponentParts,
    parts: &ComponentParts,
) -> Result<ComponentParts, &'static str> {
    let mut b = BoardBuilder::new(source.copper_count().max(2), 0);
    let mut t = c.clone();
    (t.position, t.rotation, t.side) = (Point::ORIGIN, 0.0, Side::Top);
    let id = b.add_component_copy(&t, parts);
    if c.side == Side::Bottom {
        b.flip_component(id, 0);
    }
    let rot = b.board().component(id).map_or(0.0, |x| x.rotation);
    let turn = norm_deg(c.rotation - rot);
    if turn != 0.0 {
        b.rotate_component(id, Point::ORIGIN, turn);
        snap_component_to_file_grid(&mut b, id);
    }
    b.translate(id, c.position);
    let mut out = b.board().component_parts(id);
    // the writer compares the saved board to the last bit: a board with such a part could not be saved
    if (out.bodies.iter().flat_map(|x| x.rotation)).any(|a| file_angle(a) != a) {
        return Err("3D body angle");
    }
    let own = |t: &tr_model::Text| t.role != TextRole::Free && !t.text.starts_with('.');
    let mut was = was.clone();
    let (mut strings, rest): (Vec<_>, _) = was.texts.into_iter().partition(own);
    was.texts = rest;
    same_but_for_the_grid(&out, &was)?;
    macro_rules! nets {
        ($($s:ident),*) => {$(
            for (a, b) in out.$s.iter_mut().zip(&was.$s) {
                a.net = b.net;
            }
        )*};
    }
    nets!(pads, tracks, arcs, fills, regions, vias);
    // their ids are those of the source board: numbered behind the others, each string has an id of its own and the
    // note that it was placed by hand stays with the right one
    let next = out.texts.iter().map(|t| t.id.0 + 1).max().unwrap_or(0);
    for (t, n) in strings.iter_mut().zip(next..) {
        if was.hand_placed.contains(&t.id) {
            out.hand_placed.insert(TextId(n));
        }
        t.id = TextId(n);
    }
    out.texts.extend(strings);
    Ok(out)
}

/// Whether `a` is `b` but for ids, nets, unions and [`GRID_ERROR`]; the error names the first kind that is not.
fn same_but_for_the_grid(a: &ComponentParts, b: &ComponentParts) -> Result<(), &'static str> {
    // a place or an angle of `b`, where that of `a` is as good as the same
    let at = |a: Point, b: Point| {
        let near = a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= GRID_ERROR.unsigned_abs();
        if near {
            b
        } else {
            a
        }
    };
    let turn = |a: f64, b: f64| {
        let d = norm_deg(a - b);
        if d.min(360.0 - d) < 1e-6 {
            b
        } else {
            a
        }
    };
    let ring = |a: &mut Contour, b: &Contour| {
        for (x, y) in a.vertices.iter_mut().zip(&b.vertices) {
            x.p = at(x.p, y.p);
            if let (Some(p), Some(q)) = (&mut x.arc, &y.arc) {
                p.center = at(p.center, q.center);
            }
        }
    };
    macro_rules! same {
        ($s:ident, $what:literal, |$x:ident, $y:ident| $fit:block) => {
            let same = a.$s.len() == b.$s.len()
                && a.$s.iter().zip(&b.$s).all(|(x, $y)| {
                    let mut $x = x.clone();
                    ($x.id, $x.component) = ($y.id, $y.component);
                    $fit
                    $x == *$y
                });
            if !same {
                return Err($what);
            }
        };
    }
    same!(pads, "pads", |x, y| {
        x.net = y.net;
        x.position = at(x.position, y.position);
        x.rotation = turn(x.rotation, y.rotation);
        // two ways to say the same
        if x.mask_sides() == y.mask_sides() {
            x.read_sides = y.read_sides;
        }
    });
    same!(tracks, "tracks", |x, y| {
        (x.net, x.union_index) = (y.net, y.union_index);
        (x.start, x.end) = (at(x.start, y.start), at(x.end, y.end));
    });
    same!(arcs, "arcs", |x, y| {
        (x.net, x.union_index) = (y.net, y.union_index);
        x.center = at(x.center, y.center);
        x.start_angle = turn(x.start_angle, y.start_angle);
        x.end_angle = turn(x.end_angle, y.end_angle);
    });
    same!(fills, "fills", |x, y| {
        x.net = y.net;
        x.corner1 = at(x.corner1, y.corner1);
        x.corner2 = at(x.corner2, y.corner2);
        x.rotation = turn(x.rotation, y.rotation);
    });
    same!(regions, "regions", |x, y| {
        let of = |r: &tr_model::Region, p: &ComponentParts| {
            r.pad.map(|q| p.pads.iter().position(|x| x.id == q))
        };
        if of(&x, a) == of(y, b) {
            x.pad = y.pad;
        }
        x.net = y.net;
        ring(&mut x.shape.outer, &y.shape.outer);
        for (h, g) in x.shape.holes.iter_mut().zip(&y.shape.holes) {
            ring(h, g);
        }
    });
    same!(vias, "vias", |x, y| {
        x.net = y.net;
        x.position = at(x.position, y.position);
        // by the rules of the board, not a property of the via
        if y.solder_mask == tr_model::Expansion::FromRules {
            (x.tented_top, x.tented_bottom) = (y.tented_top, y.tented_bottom);
        }
    });
    same!(texts, "strings", |x, y| {
        x.position = at(x.position, y.position);
        x.rotation = turn(x.rotation, y.rotation);
    });
    same!(bodies, "3D bodies", |x, y| {
        x.position = at(x.position, y.position);
        for k in 0..3 {
            x.rotation[k] = turn(x.rotation[k], y.rotation[k]);
        }
        ring(&mut x.outline, &y.outline);
    });
    Ok(())
}

fn u32_at(d: &[u8], at: usize) -> Option<usize> {
    let b = d.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
}

/// `file` (one component) without the component's designator and comment strings, which are not the footprint's, and
/// without the 3D models of other components.
fn footprint_only(file: &[u8], designator: &str) -> crate::Result<Vec<u8>> {
    let bad = || {
        err(format!(
            "component {designator}: its records cannot be read"
        ))
    };
    let (board, _, map) = read_pcbdoc_mapped("part", file)?;
    let own: BTreeSet<usize> = (board.texts().iter())
        .filter(|t| t.role != TextRole::Free && !t.text.starts_with('.'))
        .filter_map(|t| map.recs.get(&t.id.0))
        .filter(|(r, _)| *r == Rec::Texts)
        .map(|(_, ix)| *ix)
        .collect();
    let used: BTreeSet<&str> = (board.bodies().iter())
        .filter_map(|b| match &b.model {
            BodyModel::Step { model_id } => Some(model_id.as_str()),
            BodyModel::Extruded => None,
        })
        .collect();
    let mut streams = crate::pcbwrite_remove::read_streams(file)?;
    let mut models: Vec<(String, String)> = Vec::new();
    let mut n_models = 0u32;
    for (name, d) in &mut streams {
        match name.trim_start_matches('/') {
            // a string: kind byte, two blocks with their length in front
            "Texts6/Data" => {
                let (mut out, mut at, mut ix) = (Vec::new(), 0, 0);
                while at < d.len() {
                    let first = u32_at(d, at + 1).ok_or_else(bad)?;
                    let second = at.checked_add(5 + first).ok_or_else(bad)?;
                    let len = u32_at(d, second).ok_or_else(bad)?;
                    let end = second.checked_add(4 + len).ok_or_else(bad)?;
                    let rec = d.get(at..end).ok_or_else(bad)?;
                    if !own.contains(&ix) {
                        out.extend_from_slice(rec);
                    }
                    (at, ix) = (end, ix + 1);
                }
                *d = out;
            }
            // one text record per model; the reader's list has the same order
            "Models/Data" => {
                let (mut out, mut at) = (Vec::new(), 0);
                for m in board.embedded_models() {
                    let len = u32_at(d, at).ok_or_else(bad)?;
                    let end = at.checked_add(4 + len).ok_or_else(bad)?;
                    let rec = d.get(at..end).ok_or_else(bad)?;
                    if used.contains(m.id.as_str()) {
                        out.extend_from_slice(rec);
                        if let Some(k) = m.stream {
                            models.push((format!("Models/{k}"), format!("/Models/{n_models}")));
                        }
                        n_models += 1;
                    }
                    at = end;
                }
                *d = out;
            }
            _ => {}
        }
    }
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, mut d) in streams {
        let key = name.trim_start_matches('/');
        let number = key
            .strip_prefix("Models/")
            .map(|n| n.parse::<u32>().is_ok());
        if number == Some(true) {
            for (_, new) in models.iter().filter(|(old, _)| old == key) {
                out.push((new.clone(), d.clone()));
            }
            continue;
        }
        if key == "Models/Header" && d.len() >= 4 {
            d[..4].copy_from_slice(&n_models.to_le_bytes());
        }
        out.push((name, d));
    }
    crate::records::compound_like_bytes(Some(file), &out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mil;
    use tr_model::Layer;

    const PAIRED: (u16, u16) = (13, 14);

    /// A board file with `n` parts of one library footprint, every second one on the bottom side, all turned by another
    /// angle. Its mechanical layers 13 and 14 belong together: the lines of a top part are on 13, of a bottom part on 14.
    fn board(tag: &str, n: usize) -> (Board, Vec<u8>) {
        let layers = [PAIRED.0, PAIRED.1].map(|m| (m, format!("Mechanical {m}")));
        let blank = crate::blank::blank_pcbdoc_bytes_of((3000.0, 3000.0), &[], &layers).unwrap();
        let read = |d: &[u8]| crate::pcbdoc::read_pcbdoc_bytes("x", d).unwrap().0;
        let lib =
            std::env::temp_dir().join(format!("tr-taken-{tag}-{}.PcbLib", std::process::id()));
        crate::sample::write_sample_body_pcblib(&lib).unwrap();
        let fp = crate::pcblib::read_pcblib(&lib).unwrap();
        std::fs::remove_file(&lib).unwrap();
        let fp = fp.iter().find(|f| f.name == "C0603M").unwrap();
        let fp = fp.placed("Body");
        let mut o = BoardBuilder::from_board(read(&blank));
        for k in 0..n {
            let mut c = fp.component.clone();
            c.designator = format!("C{k}");
            c.source = Some(tr_model::SourceLink {
                footprint_library: "Body".into(),
                ..Default::default()
            });
            let id = o.add_component_copy(&c, &fp.parts);
            o.set_footprint_records(id, fp.records.clone());
            o.translate(id, Point::new(mil(100.0 + k as f64), mil(100.0)));
        }
        let file = written(&o.build(), &blank).unwrap();
        let b = read(&file);
        let mut o = BoardBuilder::from_board(b.clone());
        for (k, c) in b.components().iter().enumerate() {
            if k % 2 == 1 {
                o.flip_component(c.id, c.position.x);
            }
            o.rotate_component(c.id, c.position, 7.3 * (k % 4) as f64);
            snap_component_to_file_grid(&mut o, c.id);
        }
        let file = written(&o.build(), &file).unwrap();
        let mut streams = crate::pcbwrite_remove::read_streams(&file).unwrap();
        for (name, d) in &mut streams {
            if name.ends_with("Tracks6/Data") {
                // kind, u32 length, then the layer; the component is 7 bytes behind it
                let mut at = 0;
                while at < d.len() {
                    let layer = [PAIRED.0, PAIRED.1][usize::from(d[at + 12] % 2)];
                    d[at + 5] = 56 + layer as u8;
                    at += 5 + u32_at(d, at + 1).unwrap();
                }
            } else if name.ends_with("Board6/Data") {
                let pair = b"|MECHPAIR0L1=MECHANICAL13|MECHPAIR0L2=MECHANICAL14";
                d.splice(4..4, pair.iter().copied());
                let len = (d.len() - 4) as u32;
                d[..4].copy_from_slice(&len.to_le_bytes());
            }
        }
        let file = crate::records::compound_like_bytes(Some(&file), &streams).unwrap();
        let b = read(&file);
        assert_eq!(b.stackup().mechanical_pairs, [PAIRED]);
        (b, file)
    }

    #[test]
    fn a_part_of_the_bottom_side_keeps_its_mechanical_layer() {
        let (b, file) = board("side", 4);
        let ids: Vec<ComponentId> = b.components().iter().map(|c| c.id).collect();
        let taken = take_components(&b, &file, &ids).unwrap();
        for (k, t) in taken.iter().enumerate() {
            let layer = [PAIRED.0, PAIRED.1][k % 2];
            let on: Vec<Layer> = t.parts.tracks.iter().map(|x| x.layer).collect();
            assert!(!on.is_empty());
            assert!(on.iter().all(|l| *l == Layer::Mechanical(layer)), "{on:?}");
        }
        // the parts of one side share their records, whatever their angle
        assert!(Arc::ptr_eq(&taken[0].records, &taken[2].records));
        assert!(Arc::ptr_eq(&taken[1].records, &taken[3].records));
    }

    /// The first component's designator is moved by hand and the board not saved; both components then go to a board
    /// whose components place their designators themselves.
    #[test]
    fn a_designator_moved_by_hand_and_not_saved_stays_placed_by_hand() {
        let (b, file) = board("string", 2);
        let ids: Vec<ComponentId> = b.components().iter().map(|c| c.id).collect();
        let name = |b: &Board, c: ComponentId| {
            let own = b.texts().iter().find(|t| t.component == Some(c));
            own.unwrap().clone()
        };
        let mut o = BoardBuilder::from_board(b.clone());
        // as little as the rounding of turns: the place alone does not tell
        o.translate(name(&b, ids[0]).id, Point::new(mil(0.001), 0));
        let edited = o.build();
        let taken = take_components(&edited, &file, &ids).unwrap();
        for (k, t) in taken.iter().enumerate() {
            let own = name(&edited, ids[k]);
            let parts = &t.parts;
            let strings: Vec<_> = (parts.texts.iter())
                .filter(|x| x.text == own.text)
                .collect();
            assert_eq!(strings.len(), 1);
            assert_eq!(strings[0].position, own.position);
            let noted: Vec<TextId> = parts.hand_placed.iter().copied().collect();
            assert_eq!(noted, [strings[0].id][k..], "component {k}");
            let numbers: BTreeSet<TextId> = parts.texts.iter().map(|x| x.id).collect();
            assert_eq!(numbers.len(), parts.texts.len());
        }

        let mut streams = crate::pcbwrite_remove::read_streams(&file).unwrap();
        let key = b"|NAMEAUTOPOSITION=";
        let automatic = |d: &[u8]| -> Vec<u8> {
            let at = d.windows(key.len() + 1).filter(|w| w.starts_with(key));
            at.map(|w| w[key.len()]).collect()
        };
        for (_, d) in (streams.iter_mut()).filter(|(n, _)| n.ends_with("Components6/Data")) {
            for at in 0..d.len() - key.len() {
                if d[at..].starts_with(key) {
                    d[at + key.len()] = b'3';
                }
            }
        }
        let file = crate::records::compound_like_bytes(Some(&file), &streams).unwrap();
        let mut o = BoardBuilder::from_board(read_pcbdoc_mapped("x", &file).unwrap().0);
        for (t, id) in taken.iter().zip(&ids) {
            let mut c = b.component(*id).unwrap().clone();
            c.designator = format!("N{}", c.designator);
            let mut parts = t.parts.clone();
            for x in parts.texts.iter_mut() {
                if x.role == TextRole::Designator {
                    x.text = c.designator.clone();
                }
            }
            let new = o.add_component_copy(&c, &parts);
            o.set_footprint_records(new, t.records.clone());
            o.translate(new, Point::new(mil(500.0), 0));
        }
        let saved = written(&o.build(), &file).unwrap();
        let streams = crate::pcbwrite_remove::read_streams(&saved).unwrap();
        let (_, d) = (streams.iter())
            .find(|(n, _)| n.ends_with("Components6/Data"))
            .unwrap();
        assert_eq!(automatic(d), b"3303");
    }

    /// The writer removes nothing from such a file, but a component can be taken from it.
    #[test]
    fn connections_and_attached_dimensions_do_not_stand_in_the_way() {
        let (b, file) = board("data", 2);
        let mut streams = crate::pcbwrite_remove::read_streams(&file).unwrap();
        let mut put = |name: &str, data: Vec<u8>| {
            streams.retain(|(n, _)| n.trim_start_matches('/') != name);
            streams.push((format!("/{name}"), data));
        };
        put("Connections6/Header", vec![1, 0, 0, 0]);
        put("Connections6/Data", vec![7; 40]);
        // attached to the first pad, which is not of the component that is taken
        let text = b"|DIMENSIONKIND=1|REFERENCES_COUNT=1|REFERENCE0OBJECTID=2|REFERENCE0PRIM=0\0";
        let mut record = vec![1, 0];
        record.extend_from_slice(&(text.len() as u32).to_le_bytes());
        record.extend_from_slice(text);
        put("Dimensions6/Header", vec![1, 0, 0, 0]);
        put("Dimensions6/Data", record);
        let file = crate::records::compound_like_bytes(Some(&file), &streams).unwrap();
        let id = b.components().iter().last().unwrap().id;
        assert!(written(&only(&b, &[id]), &file).is_err());
        assert_eq!(take_components(&b, &file, &[id]).unwrap().len(), 1);
    }

    #[test]
    fn a_part_that_is_not_as_in_its_records_is_noticed() {
        let (b, file) = board("same", 1);
        let c = b.components().iter().next().unwrap();
        let t = take_components(&b, &file, &[c.id]).unwrap().remove(0);
        let was = b.component_parts(c.id);
        assert_eq!(same_but_for_the_grid(&t.parts, &was), Ok(()));
        let mut o = t.parts.clone();
        o.pads[0].position.x += GRID_ERROR + 1;
        assert!(same_but_for_the_grid(&o, &was).is_err());
        let mut o = t.parts.clone();
        o.pads[0].solder_mask = tr_model::Expansion::Manual(123);
        assert_eq!(same_but_for_the_grid(&o, &was), Err("pads"));
        let mut o = t.parts;
        o.bodies[0].dz += 1;
        assert_eq!(same_but_for_the_grid(&o, &was), Err("3D bodies"));
    }
}
