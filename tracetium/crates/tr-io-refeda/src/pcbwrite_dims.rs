//! Attached dimensions in the writer: their references name objects by record index, and what they show follows from
//! the objects.

use crate::pcbdoc::{dimension_lines, names_an_object, Rec};
use crate::pcbdoc_follow::detach_reference;
use crate::pcbwrite::{mil_text, Structure};
use crate::records::parse_props;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::sch::Props;
use tr_model::{Board, BoardBuilder, ObjectId, Point};

fn err(why: &str) -> crate::Error {
    crate::Error::Format(why.into())
}

/// Stream and record index of the object of every reference, by the record index of the dimension.
pub(crate) type Numbers = HashMap<usize, Vec<Option<(Rec, usize)>>>;

/// The [`Numbers`] of the dimensions of a board as it was read. A number in the file can name another object than the
/// one that the point of the reference is on.
pub(crate) fn numbers(orig: &Board, recs: &HashMap<u64, (Rec, usize)>) -> Numbers {
    let record = |(k, d): (usize, &tr_model::Dimension)| {
        let of = |id: &Option<ObjectId>| recs.get(&(*id)?.0).copied();
        let source = orig.dimension_source(k)?;
        Some((source as usize, d.measured.iter().map(of).collect()))
    };
    let dimensions = orig.dimensions().iter().enumerate();
    dimensions.filter_map(record).collect()
}

/// Record indices that leave the file, for the object kinds a dimension can be attached to.
pub(crate) struct Gone<'a> {
    pub numbers: &'a Numbers,
    pub arcs: &'a BTreeSet<usize>,
    pub pads: &'a BTreeSet<usize>,
    pub tracks: &'a BTreeSet<usize>,
    pub vias: &'a BTreeSet<usize>,
}

impl Gone<'_> {
    pub fn is_empty(&self) -> bool {
        [self.arcs, self.pads, self.tracks, self.vias]
            .iter()
            .all(|s| s.is_empty())
    }

    fn of_stream(&self, rec: Rec) -> Option<&BTreeSet<usize>> {
        Some(match rec {
            Rec::Arcs => self.arcs,
            Rec::Pads => self.pads,
            Rec::Tracks => self.tracks,
            Rec::Vias => self.vias,
            _ => return None,
        })
    }

    fn of_object(&self, id: &str) -> Option<&BTreeSet<usize>> {
        Some(match id.trim() {
            "1" => self.arcs,
            "2" => self.pads,
            "3" => self.vias,
            "4" => self.tracks,
            _ => return None,
        })
    }
}

const REFERENCE_KEYS: [&str; 4] = ["OBJECTSTRING", "OBJECTID", "PRIM", "ANCHOR"];

/// Writes the record index of the objects `measured` into their references: the record of an edited dimension can hold
/// the index of an object from before other edits. An object added in the editor keeps the index it was given.
pub(crate) fn number_references(
    keys: &mut [(String, String)],
    measured: &[Option<ObjectId>],
    recs: &HashMap<u64, (Rec, usize)>,
    gone: &Gone,
) {
    for (n, id) in measured.iter().enumerate() {
        let Some((rec, index)) = id.and_then(|id| recs.get(&id.0)) else {
            continue;
        };
        let Some(removed) = gone.of_stream(*rec) else {
            continue;
        };
        let key = format!("REFERENCE{n}PRIM");
        let kept = !removed.contains(index);
        if let Some(e) = keys.iter_mut().find(|(k, _)| kept && *k == key) {
            e.1 = (index - removed.range(..*index).count()).to_string();
        }
    }
}

/// The numbers of the references that `keys` hold, with their record index.
fn reference_indices(keys: &[(String, String)]) -> Vec<(usize, String)> {
    keys.iter()
        .filter_map(|(k, v)| {
            let n = k.strip_prefix("REFERENCE")?.strip_suffix("PRIM")?;
            Some((n.parse().ok()?, v.trim().to_string()))
        })
        .collect()
}

fn value<'a>(keys: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let found = keys.iter().find(|(k, _)| k == key);
    found.map(|(_, v)| v.trim())
}

/// `keys` of the record `record` after the records `gone` left the file: a reference gets the index its object has now,
/// one to a removed object becomes a free point. The object is the one the reader found, for one it did not find the
/// index in the file counts.
fn renumbered(keys: &[(String, String)], record: usize, gone: &Gone) -> Vec<(String, String)> {
    let mut out = keys.to_vec();
    let measured = gone.numbers.get(&record).map_or(&[][..], Vec::as_slice);
    for (n, index) in reference_indices(keys) {
        let named = || {
            let set = gone.of_object(value(keys, &format!("REFERENCE{n}OBJECTID"))?)?;
            Some((set, index.parse::<usize>().ok()?))
        };
        let known = measured.get(n).copied().flatten();
        let known = known.and_then(|(rec, index)| Some((gone.of_stream(rec)?, index)));
        let Some((set, was)) = known.or_else(named) else {
            continue;
        };
        if set.contains(&was) {
            detach_reference(&mut out, n);
            continue;
        }
        let new = (was - set.range(..was).count()).to_string();
        let key = format!("REFERENCE{n}PRIM");
        if let Some(e) = out.iter_mut().find(|(k, _)| *k == key && new != index) {
            e.1 = new;
        }
    }
    out
}

/// A record body with the references of [`renumbered`], its other bytes unchanged; `None` when no reference changes.
pub(crate) fn renumbered_body(body: &[u8], record: usize, gone: &Gone) -> Option<Vec<u8>> {
    let keys = parse_props(body).0;
    let new = renumbered(&keys, record, gone);
    let mut changed = keys.iter().zip(&new).filter(|(a, b)| a != b).peekable();
    changed.peek()?;
    let changed: HashMap<&[u8], &str> = changed
        .map(|(_, (k, v))| (k.as_bytes(), v.as_str()))
        .collect();
    let end = body.iter().position(|b| *b == 0).unwrap_or(body.len());
    let mut out = Vec::with_capacity(body.len() + 16);
    for (n, part) in body[..end].split(|b| *b == b'|').enumerate() {
        if n > 0 {
            out.push(b'|');
        }
        let key = part.split(|b| *b == b'=').next().unwrap_or(&[]);
        match changed.get(key) {
            Some(v) => {
                out.extend_from_slice(key);
                out.push(b'=');
                out.extend_from_slice(v.as_bytes());
            }
            None => out.extend_from_slice(part),
        }
    }
    out.extend_from_slice(&body[end..]);
    Some(out)
}

/// The edited record `keys` with the references that were not edited (the same in `old`, the record as it was read)
/// taken from `now`, the record as the file will hold it: other records may have left the file since.
fn with_references(
    keys: &[(String, String)],
    old: &[(String, String)],
    now: &[(String, String)],
) -> Vec<(String, String)> {
    let mut out = keys.to_vec();
    for (n, _) in reference_indices(keys) {
        let names = REFERENCE_KEYS.map(|k| format!("REFERENCE{n}{k}"));
        if names.iter().any(|k| value(keys, k) != value(old, k)) {
            continue;
        }
        for name in names {
            let new = now.iter().find(|(k, _)| *k == name);
            if let (Some(e), Some((_, v))) = (out.iter_mut().find(|(k, _)| *k == name), new) {
                e.1.clone_from(v);
            }
        }
    }
    out
}

/// `orig`, a board as it was read, with the dimensions that `edited` still shows although their records `undrawn` make
/// no picture any more: the lines of an angle became parallel, or an arc is gone. After such a save the window keeps the
/// last picture, and the file keeps the record. Without them the next save would find a dimension that is not in the
/// file.
pub(crate) fn with_undrawn(orig: Board, edited: &Board, undrawn: &KeptRecords) -> Board {
    let shown: Vec<_> = (0..edited.dimensions().len())
        .filter_map(|k| Some((k, undrawn.get_key_value(&edited.dimension_source(k)?)?)))
        .collect();
    if shown.is_empty() {
        return orig;
    }
    let mut all = BTreeMap::new();
    for j in 0..orig.dimensions().len() {
        if let (Some(source), Some(keys)) =
            (orig.dimension_source(j), orig.dimension_file_record(j))
        {
            all.insert(source, (orig.dimensions()[j].clone(), keys));
        }
    }
    for (k, (source, keys)) in shown {
        all.insert(*source, (edited.dimensions()[k].clone(), keys.as_slice()));
    }
    let mut b = BoardBuilder::from_board(orig.clone());
    while b.remove_dimension(0).is_some() {}
    for (k, (source, (dimension, keys))) in all.into_iter().enumerate() {
        b.push_dimension_from_file(dimension, source, names_an_object(keys));
        b.set_dimension_file_record(k, keys.to_vec());
    }
    b.build()
}

/// What a file with the objects of `edited` and the records `written` shows for its dimensions: each attached one drawn
/// again from its record. One that makes no picture is not drawn, its record stays in the file. `None` when nothing differs
/// from `edited`.
pub(crate) fn as_read_back(
    edited: &Board,
    copper: &HashMap<u8, u8>,
    written: &KeptRecords,
) -> Option<Board> {
    let mut b = BoardBuilder::from_board(edited.clone());
    let mut changed = false;
    for k in (0..edited.dimensions().len()).rev() {
        // a radius or a diameter is never free in the file: without its arc it has no length
        let of_arc = matches!(edited.dimensions()[k].kind, 3 | 9 | 10);
        let follows = of_arc || edited.dimension_is_associative(k);
        let kept = edited.dimension_source(k).and_then(|s| written.get(&s));
        let record = kept.map(|r| r.as_slice());
        let record = record.or_else(|| edited.dimension_record(k));
        let Some(keys) = record.or_else(|| edited.dimension_file_record(k)) else {
            continue;
        };
        let keys = keys.to_vec();
        let d = &edited.dimensions()[k];
        match dimension_lines(&Props(keys.clone()), copper, edited, &d.measured) {
            Some(new) if !follows || new == *d => {}
            Some(new) => {
                b.replace_dimension(k, new, keys);
                changed = true;
            }
            None => {
                b.remove_dimension(k);
                changed = true;
            }
        }
    }
    changed.then(|| b.build())
}

/// The records of the dimensions of a board as it was read, for [`as_read_back`].
pub(crate) fn records_read(board: &Board) -> KeptRecords {
    let record = |k| {
        let keys = board.dimension_file_record(k)?;
        Some((board.dimension_source(k)?, keys.to_vec()))
    };
    (0..board.dimensions().len()).filter_map(record).collect()
}

/// Edited file dimensions: `Dimensions6` record index → (index into `Board::dimensions`, edited record) – QUEUE Q-024.
pub(crate) type DimEdits = BTreeMap<usize, (usize, Vec<(String, String)>)>;

/// Records of a `Dimensions6/Data` stream: `u16 tag | u32 len | |K=V|…\0` (tag = the kind of the dimension).
pub(crate) fn dimension_frames(data: &[u8]) -> usize {
    let mut i = 0usize;
    let mut n = 0usize;
    while i + 6 <= data.len() {
        let len = u32::from_le_bytes([data[i + 2], data[i + 3], data[i + 4], data[i + 5]]) as usize;
        i = (i + 6 + len).min(data.len());
        n += 1;
    }
    n
}

/// `b` = `a` moved by some vector (lines, text position; everything else equal) → that vector.
pub(crate) fn dimension_translation(
    a: &tr_model::Dimension,
    b: &tr_model::Dimension,
) -> Option<Point> {
    let d = b.first_point()? - a.first_point()?;
    let mut m = a.clone();
    m.shift(d);
    m.measured.clone_from(&b.measured);
    (&m == b && d != Point::ORIGIN).then_some(d)
}

/// Axis of a `Dimensions6` coordinate key: 0 = x, 1 = y (X1 / Y1 / X2 / Y2, LX / LY / HX / HY, TEXTX / TEXTY,
/// TEXTnX / TEXTnY, REFERENCEnPOINTX / Y); `None` for every other key.
fn dimension_coord_axis(k: &str) -> Option<usize> {
    let axis = |c: char| match c {
        'X' => Some(0),
        'Y' => Some(1),
        _ => None,
    };
    match k {
        "X1" | "X2" | "LX" | "HX" => return Some(0),
        "Y1" | "Y2" | "LY" | "HY" => return Some(1),
        _ => {}
    }
    // the line of each distance of a baseline dimension: TEXTLOCATIONSXn, TEXTLOCATIONSYn
    if let Some(r) = k.strip_prefix("TEXTLOCATIONS") {
        let n = r.trim_start_matches(['X', 'Y']);
        let one_axis = r.len() == n.len() + 1 && !n.is_empty();
        return (one_axis && n.chars().all(|c| c.is_ascii_digit()))
            .then(|| axis(r.chars().next()?))
            .flatten();
    }
    let name = k.strip_suffix(['X', 'Y'])?;
    let digits = |n: &str| n.chars().all(|c| c.is_ascii_digit());
    let reference = |n: &str| {
        Some(
            n.strip_prefix("REFERENCE")?
                .strip_suffix("POINT")?
                .to_string(),
        )
    };
    let text = name.strip_prefix("TEXT").is_some_and(digits);
    let point = reference(name).is_some_and(|n| !n.is_empty() && digits(&n));
    (text || point).then(|| axis(k.chars().last()?)).flatten()
}

/// Shift every coordinate key of a dimension record by `d` (values written like the file: `1234.5678mil`).
pub(crate) fn shift_dimension_kv(kv: &mut [(String, String)], d: Point) {
    for (k, v) in kv.iter_mut() {
        if let Some(a) = dimension_coord_axis(k) {
            let c = crate::pcbdoc::length(v) + if a == 0 { d.x } else { d.y };
            *v = mil_text(c);
        }
    }
}

/// Shift every coordinate key of a `Dimensions6` record (key / value pairs, e.g. [`tr_model::Board::dimension_record`]
/// or [`tr_model::Board::dimension_file_record`]) by `d` – the record of a pasted copy (UX baseline gap 8e slice 3).
/// `d` should lie on the file's 1e-4 mil grid.
pub fn shift_dimension_record(kv: &mut [(String, String)], d: Point) {
    shift_dimension_kv(kv, d);
}

/// A `Dimensions6` record body (`|K=V|…\0`) with every coordinate key shifted by `d`; other bytes unchanged.
fn shift_dimension_body(body: &[u8], d: Point) -> Vec<u8> {
    let nul = body.last() == Some(&0);
    let text: String = body[..body.len() - usize::from(nul)]
        .iter()
        .map(|&b| b as char)
        .collect();
    let segs: Vec<String> = text
        .split('|')
        .map(|seg| match seg.split_once('=') {
            Some((k, v)) if dimension_coord_axis(k).is_some() => {
                let mut kv = [(k.to_string(), v.to_string())];
                shift_dimension_kv(&mut kv, d);
                format!("{k}={}", kv[0].1)
            }
            _ => seg.to_string(),
        })
        .collect();
    let mut out: Vec<u8> = segs.join("|").chars().map(|c| c as u32 as u8).collect();
    if nul {
        out.push(0);
    }
    out
}

/// The records a written file keeps, by their index in the file before: keys and values as written.
pub(crate) type KeptRecords = BTreeMap<u32, Vec<(String, String)>>;

/// A `Dimensions6/Data` stream without the records at `del` (record indices); every kept record whose
/// `VINDEXFORSAVE` equals its old index gets its new index (RefEDA writes the record index there).
pub(crate) fn drop_dimension_records(
    data: &[u8],
    plan: &Structure,
    gone: &Gone,
    orig: &Board,
    edited: &Board,
    recs: &HashMap<u64, (Rec, usize)>,
) -> crate::Result<(Vec<u8>, KeptRecords)> {
    let (del, moves, edits) = (&plan.del_dims, &plan.move_dims, &plan.edit_dims);
    let mut out = Vec::with_capacity(data.len());
    let mut records = KeptRecords::new();
    let (mut i, mut k, mut kept) = (0usize, 0usize, 0usize);
    while i + 6 <= data.len() {
        let len = u32::from_le_bytes([data[i + 2], data[i + 3], data[i + 4], data[i + 5]]) as usize;
        let end = i + 6 + len;
        if end > data.len() {
            return Err(err("Dimensions6: truncated record"));
        }
        if let Some((d, rec)) = edits.get(&k).filter(|_| !del.contains(&k)) {
            // an edited record (QUEUE Q-024): written from its key / value pairs, the frame tag kept
            let now = renumbered(&parse_props(&data[i + 6..end]).0, k, gone);
            let old = (0..orig.dimensions().len())
                .find(|j| orig.dimension_source(*j) == Some(k as u32))
                .and_then(|j| orig.dimension_file_record(j));
            let mut rec = with_references(rec, old.unwrap_or(&[]), &now);
            number_references(&mut rec, &edited.dimensions()[*d].measured, recs, gone);
            let mut f = new_dimension_record(&rec, kept)?;
            records.insert(k as u32, rec);
            f[..2].copy_from_slice(&data[i..i + 2]);
            out.extend_from_slice(&f);
            kept += 1;
        } else if !del.contains(&k) {
            // a moved record: coordinate keys shifted (gap 8e slice 2)
            let shifted = moves
                .get(&k)
                .map(|d| shift_dimension_body(&data[i + 6..end], *d));
            let body: &[u8] = shifted.as_deref().unwrap_or(&data[i + 6..end]);
            let numbered = renumbered_body(body, k, gone);
            let shifted = numbered.or_else(|| shifted.clone());
            let body: &[u8] = shifted.as_deref().unwrap_or(body);
            records.insert(k as u32, parse_props(body).0);
            let old = format!("|VINDEXFORSAVE={k}|");
            let pos = body.windows(old.len()).position(|w| w == old.as_bytes());
            match pos {
                Some(p) if kept != k => {
                    let mut b = body[..p].to_vec();
                    b.extend_from_slice(format!("|VINDEXFORSAVE={kept}|").as_bytes());
                    b.extend_from_slice(&body[p + old.len()..]);
                    out.extend_from_slice(&data[i..i + 2]);
                    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
                    out.extend_from_slice(&b);
                }
                _ if shifted.is_some() => {
                    out.extend_from_slice(&data[i..i + 2]);
                    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
                    out.extend_from_slice(body);
                }
                _ => out.extend_from_slice(&data[i..end]),
            }
            kept += 1;
        }
        i = end;
        k += 1;
    }
    out.extend_from_slice(&data[i..]);
    Ok((out, records))
}

/// One `Dimensions6` record of a dimension added in the editor: tag = its kind, length, `|K=V|…` with `VINDEXFORSAVE`
/// = its index in the stream, NUL-terminated (corpus form).
pub(crate) fn new_dimension_record(
    rec: &[(String, String)],
    index: usize,
) -> crate::Result<Vec<u8>> {
    let mut body = String::new();
    for (k, v) in rec {
        if k.contains(['|', '=']) || v.contains('|') || v.contains('\0') {
            return Err(err("a dimension property may not contain '|' or NUL"));
        }
        let v = if k == "VINDEXFORSAVE" {
            index.to_string()
        } else {
            v.clone()
        };
        body.push('|');
        body.push_str(k);
        body.push('=');
        body.push_str(&v);
    }
    let mut b: Vec<u8> = body
        .chars()
        .map(|c| u8::try_from(c as u32).unwrap_or(b'?'))
        .collect();
    b.push(0);
    // RefEDA takes the kind from the number in front of the record, not from the key
    let kind = rec.iter().find(|(k, _)| k == "DIMENSIONKIND");
    let kind: u16 = kind.and_then(|(_, v)| v.trim().parse().ok()).unwrap_or(1);
    let mut out = kind.to_le_bytes().to_vec();
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(&b);
    Ok(out)
}
